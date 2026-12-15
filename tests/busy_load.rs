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
