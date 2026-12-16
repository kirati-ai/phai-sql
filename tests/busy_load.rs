//! Short check that a busy file is reported clearly and nothing hangs (the long measurement is
//! `examples/busy_load.rs`). Under 2 s.

use phai_sql::{Database, Error};
use std::time::{Duration, Instant};

fn temp(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join("phai-sql-tests");
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join(format!("{}-busy-{name}.phdb", std::process::id()));
    for ext in ["", "-wal", "-shm", "-journal"] {
        let _ = std::fs::remove_file(format!("{}{ext}", p.display()));
    }
    p
}

fn held_writer_gives_busy(wal: bool) {
    let p = temp(if wal { "wal" } else { "rollback" });
    let a = Database::create(&p).unwrap();
    if wal {
        a.execute("PRAGMA journal_mode = WAL", &[]).unwrap();
    }
    a.execute("CREATE TABLE t(x)", &[]).unwrap();
    a.execute("BEGIN", &[]).unwrap();
    a.execute("INSERT INTO t VALUES (1)", &[]).unwrap();

    // Another connection on another thread: it waits its busy timeout, then says Busy, clearly.
    let p2 = p.clone();
    let h = std::thread::spawn(move || {
        let b = Database::open_writable(&p2).unwrap();
        b.set_busy_timeout(150);
        let t0 = Instant::now();
        let r = b.execute("INSERT INTO t VALUES (2)", &[]);
        (r.map_err(|e| (matches!(e, Error::Busy(_)), e.to_string())), t0.elapsed())
    });
    let t0 = Instant::now();
    while !h.is_finished() {
        assert!(t0.elapsed() < Duration::from_secs(5), "the waiting writer hung");
        std::thread::sleep(Duration::from_millis(5));
    }
    let (r, took) = h.join().unwrap();
    let (is_busy, text) = r.expect_err("a second writer must not get in");
    assert!(is_busy, "{text}");
    assert!(text.starts_with("database is locked"), "{text}");
    assert!(took >= Duration::from_millis(140) && took < Duration::from_millis(1500), "waited {took:?}");

    // Readers are not stopped by the writer in WAL mode.
    if wal {
        let c = Database::open_writable(&p).unwrap();
        c.set_busy_timeout(0);
        assert!(c.query("SELECT count(*) FROM t", &[]).is_ok());
    }
    a.execute("COMMIT", &[]).unwrap();
    // Once the lock is gone the other side gets in.
    let b = Database::open_writable(&p).unwrap();
    b.execute("INSERT INTO t VALUES (2)", &[]).unwrap();
}

#[test]
fn a_held_write_lock_gives_busy_in_time_rollback() {
    held_writer_gives_busy(false);
}

#[test]
fn a_held_write_lock_gives_busy_in_time_wal() {
    held_writer_gives_busy(true);
}

/// Writers of one program take fair turns (src/turns.rs): 8 connections writing one file for about
/// a second each commit a fair share, none is starved and none gets Busy.
fn writers_take_fair_turns(wal: bool) {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    let p = temp(if wal { "fair-wal" } else { "fair-rollback" });
    {
        let a = Database::create(&p).unwrap();
        if wal {
            a.execute("PRAGMA journal_mode = WAL", &[]).unwrap();
        }
        a.execute("CREATE TABLE t(w, n)", &[]).unwrap();
    }
    let stop = Arc::new(AtomicBool::new(false));
    let hs: Vec<_> = (0..8i64)
        .map(|w| {
            let (p, stop) = (p.clone(), stop.clone());
            std::thread::spawn(move || {
                let db = Database::open_writable(&p).unwrap();
                let (mut ok, mut longest) = (0u64, Duration::ZERO);
                while !stop.load(Ordering::Relaxed) {
                    let t0 = Instant::now();
                    db.execute("BEGIN", &[]).unwrap();
                    db.execute("INSERT INTO t VALUES (?, ?)", &[w.into(), (ok as i64).into()]).unwrap();
                    db.execute("COMMIT", &[]).unwrap();
                    ok += 1;
                    longest = longest.max(t0.elapsed());
                }
                (ok, longest)
            })
        })
        .collect();
    std::thread::sleep(Duration::from_millis(1000));
    stop.store(true, Ordering::Relaxed);
    let got: Vec<(u64, Duration)> = hs.into_iter().map(|h| h.join().unwrap()).collect();
    let counts: Vec<u64> = got.iter().map(|g| g.0).collect();
    let total: u64 = counts.iter().sum();
    let least = *counts.iter().min().unwrap();
    let longest = got.iter().map(|g| g.1).max().unwrap();
    // A fair share each: at least a quarter of an even split (before the turns: 1 against thousands).
    assert!(least * 8 * 4 >= total, "starved ({}): {counts:?}", if wal { "WAL" } else { "rollback" });
    // No wait much longer than the 7 others' turns. Commits run one at a time, so one took about
    // a second over the total: on a busy machine whose disk is slow they take longer, and the
    // bound with them (before the turns: 3 s while others committed thousands).
    let bound = Duration::from_millis(500).max(Duration::from_millis(1000) * 8 * 8 / total.max(1) as u32);
    assert!(longest < bound, "a writer waited {longest:?} (bound {bound:?}): {counts:?}");
    let db = Database::open_writable(&p).unwrap();
    let r = db.query("SELECT count(*) FROM t", &[]).unwrap();
    assert_eq!(r.rows[0][0], phai_sql::Value::Integer(total as i64));
}

#[test]
fn writers_take_fair_turns_rollback() {
    writers_take_fair_turns(false);
}

#[test]
fn writers_take_fair_turns_wal() {
    writers_take_fair_turns(true);
}

/// Readers and openers of one program get their turn beside a stream of writers (src/turns.rs): in
/// rollback mode a writer's PENDING/EXCLUSIVE keeps SHARED out, and writers handing the turn on at
/// once left a reader sleeping its back-off almost no moment to get in. 4 writers and 4 readers
/// (each read opens the file again, as a new connection does) for about a second: every reader
/// reads, and no read waits long.
#[test]
fn readers_and_openers_take_fair_turns_rollback() {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    let p = temp("fair-readers");
    {
        let a = Database::create(&p).unwrap();
        a.execute("CREATE TABLE t(w, n)", &[]).unwrap();
    }
    let stop = Arc::new(AtomicBool::new(false));
    let writers: Vec<_> = (0..4i64)
        .map(|w| {
            let (p, stop) = (p.clone(), stop.clone());
            std::thread::spawn(move || {
                let db = Database::open_writable(&p).unwrap();
                let mut n = 0i64;
                while !stop.load(Ordering::Relaxed) {
                    db.execute("INSERT INTO t VALUES (?, ?)", &[w.into(), n.into()]).unwrap();
                    n += 1;
                }
                n
            })
        })
        .collect();
    let readers: Vec<_> = (0..4)
        .map(|_| {
            let (p, stop) = (p.clone(), stop.clone());
            std::thread::spawn(move || {
                let (mut reads, mut longest) = (0u64, Duration::ZERO);
                while !stop.load(Ordering::Relaxed) {
                    let t0 = Instant::now();
                    let db = Database::open_writable(&p).unwrap();
                    db.query("SELECT count(*) FROM t", &[]).unwrap();
                    drop(db);
                    reads += 1;
                    longest = longest.max(t0.elapsed());
                }
                (reads, longest)
            })
        })
        .collect();
    std::thread::sleep(Duration::from_millis(1000));
    stop.store(true, Ordering::Relaxed);
    let written: i64 = writers.into_iter().map(|h| h.join().unwrap()).sum();
    let got: Vec<(u64, Duration)> = readers.into_iter().map(|h| h.join().unwrap()).collect();
    let reads: Vec<u64> = got.iter().map(|g| g.0).collect();
    let longest = got.iter().map(|g| g.1).max().unwrap();
    assert!(written > 0, "the writers wrote nothing");
    // Every reader read, and none waited much longer than the 4 writers' turns ahead of it
    // (commits run one at a time: one took about a second over `written`). On a busy machine the
    // bound grows with the commit time; before the readers' turns a read waited over a second
    // while writers committed hundreds of times.
    let bound = Duration::from_millis(500).max(Duration::from_millis(1000) * 8 * 4 / written as u32);
    assert!(reads.iter().all(|&r| r >= 1), "a reader starved: {reads:?}, longest {longest:?}");
    assert!(longest < bound, "a read waited {longest:?} (bound {bound:?}, {written} commits): {reads:?}");
}
