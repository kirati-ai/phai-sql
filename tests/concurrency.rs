//! Stage 4's referee: SQLite and phai-database using one file at the same time. They take the same
//! locks, so a reader never sees half a transaction, two writers never write at once, and the file
//! stays whole.

use phai_database::{Database, Error, Value};
use rusqlite::Connection;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join("phai-database-tests");
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join(format!("{}-c-{name}.db", std::process::id()));
    for ext in ["", "-wal", "-shm", "-journal"] {
        let _ = std::fs::remove_file(format!("{}{ext}", p.display()));
    }
    p
}

fn integrity(path: &Path) {
    let c = Connection::open(path).unwrap();
    let ok: String = c.query_row("PRAGMA integrity_check", [], |r| r.get(0)).unwrap();
    assert_eq!(ok, "ok");
}

fn int(db: &Database, sql: &str) -> i64 {
    match &db.query(sql, &[]).unwrap().rows[0][0] {
        Value::Integer(i) => *i,
        v => panic!("{sql} gave {v:?}"),
    }
}

fn is_busy(e: &rusqlite::Error) -> bool {
    matches!(e, rusqlite::Error::SqliteFailure(f, _) if f.code == rusqlite::ErrorCode::DatabaseBusy)
}

#[test]
fn locks_as_sqlite_takes_them() {
    let p = temp("locks");
    let c = Connection::open(&p).unwrap();
    c.execute_batch("PRAGMA journal_mode = DELETE; CREATE TABLE t(id INTEGER PRIMARY KEY, x); INSERT INTO t(x) VALUES (1), (2), (3);").unwrap();
    let db = Database::open_writable(&p).unwrap();
    db.set_busy_timeout(50);
    assert_eq!(int(&db, "SELECT count(*) FROM t"), 3);

    // SQLite is writing (RESERVED): phai-database still reads, but can't write.
    c.execute_batch("BEGIN IMMEDIATE; INSERT INTO t(x) VALUES (4);").unwrap();
    assert_eq!(int(&db, "SELECT count(*) FROM t"), 3, "a reader sees only committed rows");
    assert!(matches!(db.execute("INSERT INTO t(x) VALUES (5)", &[]), Err(Error::Busy(_))));
    c.execute_batch("COMMIT").unwrap();
    // Its commit is noticed.
    assert_eq!(int(&db, "SELECT count(*) FROM t"), 4);
    db.execute("INSERT INTO t(x) VALUES (5)", &[]).unwrap();
    assert_eq!(c.query_row("SELECT count(*) FROM t", [], |r| r.get::<_, i64>(0)).unwrap(), 5);

    // SQLite holds EXCLUSIVE: phai-database can't even read.
    c.execute_batch("BEGIN EXCLUSIVE").unwrap();
    assert!(matches!(db.query("SELECT count(*) FROM t", &[]), Err(Error::Busy(_))));
    c.execute_batch("COMMIT").unwrap();

    // phai-database reading (a Rows not dropped yet holds SHARED): SQLite can't commit.
    c.busy_timeout(Duration::from_millis(50)).unwrap();
    {
        let mut rows = db.rows("t").unwrap();
        rows.next().unwrap().unwrap();
        let e = c.execute_batch("INSERT INTO t(x) VALUES (6)").unwrap_err();
        assert!(is_busy(&e), "{e}");
    }
    c.execute_batch("INSERT INTO t(x) VALUES (6)").unwrap();

    // phai-database writing inside BEGIN (RESERVED): SQLite reads, can't start writing.
    db.execute("BEGIN; INSERT INTO t(x) VALUES (7);", &[]).unwrap();
    assert_eq!(c.query_row("SELECT count(*) FROM t", [], |r| r.get::<_, i64>(0)).unwrap(), 6);
    assert!(is_busy(&c.execute_batch("BEGIN IMMEDIATE").unwrap_err()));
    // And a reader in the middle of a statement keeps the commit waiting, then busy...
    c.execute_batch("BEGIN; SELECT count(*) FROM t;").unwrap();
    let mut st = c.prepare("SELECT x FROM t").unwrap();
    let mut q = st.query([]).unwrap();
    q.next().unwrap();
    assert!(matches!(db.execute("COMMIT", &[]), Err(Error::Busy(_))));
    drop(q);
    drop(st);
    c.execute_batch("COMMIT").unwrap();
    // ... and the transaction is still there to commit once the reader has gone.
    db.execute("COMMIT", &[]).unwrap();
    assert_eq!(c.query_row("SELECT count(*) FROM t", [], |r| r.get::<_, i64>(0)).unwrap(), 7);

    // Another program's new table is seen.
    c.execute_batch("CREATE TABLE u(a); INSERT INTO u VALUES ('ใหม่');").unwrap();
    assert!(db.table("u").is_some());
    assert_eq!(db.query("SELECT a FROM u", &[]).unwrap().rows, vec![vec![Value::Text("ใหม่".into())]]);
    drop(db);
    drop(c);
    integrity(&p);
}

/// Each writer's transaction inserts a pair (+k, -k) or moves 1 from one row to another, so every
/// committed state has an even count and a sum of 0. Readers on both sides check that while two
/// writers - one SQLite, one phai-database - change the file as fast as they can.
#[test]
fn sqlite_and_phai_database_at_once() {
    together(false);
}

/// The same in WAL mode: both write frames, both keep the wal-index, checkpoints run on both sides.
#[test]
fn sqlite_and_phai_database_at_once_in_wal_mode() {
    together(true);
}

fn together(wal: bool) {
    let p = temp(if wal { "together-wal" } else { "together" });
    {
        let c = Connection::open(&p).unwrap();
        let mode = if wal { "WAL" } else { "DELETE" };
        c.execute_batch(&format!("PRAGMA page_size = 1024; PRAGMA journal_mode = {mode}; CREATE TABLE t(id INTEGER PRIMARY KEY, x INTEGER, who TEXT); CREATE INDEX t_x ON t(x);")).unwrap();
    }
    const TXNS: i64 = 150;
    let stop = Arc::new(AtomicBool::new(false));
    let deadline = Instant::now() + Duration::from_secs(60);

    let sqlite_writer = {
        let p = p.clone();
        std::thread::spawn(move || {
            let mut c = Connection::open(&p).unwrap();
            c.busy_timeout(Duration::from_secs(10)).unwrap();
            c.execute_batch("PRAGMA wal_autocheckpoint = 30").unwrap();
            for k in 1..=TXNS {
                loop {
                    let r = (|| -> rusqlite::Result<()> {
                        let tx = c.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
                        tx.execute("INSERT INTO t(x, who) VALUES (?1, 'sqlite'), (?2, 'sqlite')", [k * 1000, -k * 1000])?;
                        if k % 3 == 0 {
                            tx.execute("UPDATE t SET x = x + 1 WHERE id = (SELECT min(id) FROM t)", [])?;
                            tx.execute("UPDATE t SET x = x - 1 WHERE id = (SELECT max(id) FROM t)", [])?;
                        }
                        tx.commit()
                    })();
                    match r {
                        Ok(()) => break,
                        Err(e) if is_busy(&e) => continue,
                        Err(e) => panic!("SQLite writer: {e}"),
                    }
                }
            }
        })
    };
    let phai_writer = {
        let p = p.clone();
        std::thread::spawn(move || {
            let db = Database::open_writable(&p).unwrap();
            db.set_busy_timeout(10_000);
            db.set_wal_autocheckpoint(25);
            for k in 1..=TXNS {
                let mut sql = format!("BEGIN; INSERT INTO t(x, who) VALUES ({}, 'phai'), ({}, 'phai');", k * 7, -k * 7);
                if k % 4 == 0 {
                    sql += "UPDATE t SET x = x + 5 WHERE id = (SELECT max(id) FROM t WHERE x > 0);
                            UPDATE t SET x = x - 5 WHERE id = (SELECT min(id) FROM t WHERE x < 0);";
                }
                sql += "COMMIT;";
                loop {
                    match db.execute(&sql, &[]) {
                        Ok(_) => break,
                        Err(Error::Busy(_)) => {
                            let _ = db.execute("ROLLBACK", &[]);
                        }
                        Err(e) => panic!("phai-database writer: {e}"),
                    }
                }
            }
        })
    };
    let phai_reader = {
        let (p, stop) = (p.clone(), stop.clone());
        std::thread::spawn(move || {
            let db = Database::open(&p).unwrap();
            db.set_busy_timeout(10_000);
            let mut reads = 0;
            // At least one read even when the writers finish first.
            while !stop.load(Ordering::Relaxed) || reads == 0 {
                let r = db.query("SELECT count(*), total(x), (SELECT count(*) FROM t WHERE x BETWEEN -1000000000 AND 1000000000) FROM t", &[]).unwrap();
                let row = &r.rows[0];
                let (Value::Integer(n), Value::Real(sum), Value::Integer(by_index)) = (&row[0], &row[1], &row[2]) else { panic!("{row:?}") };
                assert!(n % 2 == 0 && *sum == 0.0 && n == by_index, "phai-database read half a transaction: {row:?}");
                reads += 1;
            }
            reads
        })
    };
    let sqlite_reader = {
        let (p, stop) = (p.clone(), stop.clone());
        std::thread::spawn(move || {
            let c = Connection::open(&p).unwrap();
            c.busy_timeout(Duration::from_secs(10)).unwrap();
            let mut reads = 0;
            // At least one read even when the writers finish first.
            while !stop.load(Ordering::Relaxed) || reads == 0 {
                let (n, sum, ok): (i64, i64, String) = c.query_row("SELECT count(*), coalesce(sum(x), 0), (SELECT group_concat(quick_check) FROM pragma_quick_check) FROM t", [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).unwrap();
                assert!(n % 2 == 0 && sum == 0 && ok == "ok", "SQLite read a bad state: {n} rows, sum {sum}, {ok}");
                reads += 1;
            }
            reads
        })
    };
    sqlite_writer.join().unwrap();
    phai_writer.join().unwrap();
    stop.store(true, Ordering::Relaxed);
    let (pr, sr) = (phai_reader.join().unwrap(), sqlite_reader.join().unwrap());
    assert!(Instant::now() < deadline, "took too long");
    assert!(pr > 0 && sr > 0);
    eprintln!("reads while writing ({}): phai-database {pr}, SQLite {sr}", if wal { "WAL" } else { "rollback" });

    integrity(&p);
    let c = Connection::open(&p).unwrap();
    let (n, sum): (i64, i64) = c.query_row("SELECT count(*), sum(x) FROM t", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
    assert_eq!((n, sum), (TXNS * 4, 0));
    let mine: i64 = c.query_row("SELECT count(*) FROM t WHERE who = 'phai'", [], |r| r.get(0)).unwrap();
    assert_eq!(mine, TXNS * 2);
}

/// A journal is hot only when its writer has gone: while SQLite is in the middle of a big
/// transaction (holding RESERVED, its journal already on disk), phai-database must not roll it back.
#[test]
fn a_live_journal_is_left_alone() {
    let p = temp("live-journal");
    let c = Connection::open(&p).unwrap();
    c.execute_batch("PRAGMA journal_mode = DELETE; PRAGMA cache_size = 10; CREATE TABLE t(x); INSERT INTO t SELECT randomblob(500) FROM generate_series(1, 300);").ok();
    if c.query_row("SELECT count(*) FROM t", [], |r| r.get::<_, i64>(0)).unwrap() == 0 {
        // No generate_series in this build: plain inserts.
        for _ in 0..300 {
            c.execute("INSERT INTO t VALUES (randomblob(500))", []).unwrap();
        }
    }
    // A small cache makes SQLite spill changed pages - and so write its journal - before COMMIT.
    c.execute_batch("BEGIN; UPDATE t SET x = randomblob(600);").unwrap();
    let j = PathBuf::from(format!("{}-journal", p.display()));
    assert!(std::fs::metadata(&j).is_ok_and(|m| m.len() > 0), "SQLite wrote no journal yet");
    let db = Database::open_writable(&p);
    match db {
        Ok(db) => {
            db.set_busy_timeout(50);
            // Reading waits for SQLite's EXCLUSIVE (it spilled pages into the file) or reads the
            // committed rows; it never plays the live journal back.
            let _ = db.query("SELECT count(*) FROM t", &[]);
        }
        Err(Error::Busy(_)) => {}
        Err(e) => panic!("{e}"),
    }
    assert!(std::fs::metadata(&j).is_ok(), "the journal of a live transaction was taken");
    c.execute_batch("COMMIT").unwrap();
    drop(c);
    integrity(&p);
    let db = Database::open(&p).unwrap();
    assert_eq!(int(&db, "SELECT count(*) FROM t WHERE length(x) = 600"), 300);
}

/// WAL mode: SQLite writes (with checkpoints every few pages, so frames are copied into the file
/// and the WAL starts over again and again) while phai-database reads through the -shm read locks.
/// Every read must see a whole transaction.
#[test]
fn reading_while_sqlite_writes_in_wal_mode() {
    let p = temp("wal-together");
    {
        let c = Connection::open(&p).unwrap();
        c.execute_batch("PRAGMA journal_mode = WAL; PRAGMA page_size = 1024; CREATE TABLE t(id INTEGER PRIMARY KEY, x INTEGER, pad TEXT); CREATE INDEX t_x ON t(x);").unwrap();
    }
    const TXNS: i64 = 1500;
    let stop = Arc::new(AtomicBool::new(false));
    // The writer starts once both readers are reading.
    let ready = Arc::new(std::sync::Barrier::new(3));
    let writer = {
        let (p, ready) = (p.clone(), ready.clone());
        std::thread::spawn(move || {
            ready.wait();
            let mut c = Connection::open(&p).unwrap();
            c.busy_timeout(Duration::from_secs(10)).unwrap();
            c.execute_batch("PRAGMA wal_autocheckpoint = 8").unwrap();
            for k in 1..=TXNS {
                let tx = c.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).unwrap();
                tx.execute("INSERT INTO t(x, pad) VALUES (?1, hex(randomblob(60))), (?2, hex(randomblob(60)))", [k, -k]).unwrap();
                if k % 5 == 0 {
                    tx.execute("UPDATE t SET x = x + 3 WHERE id = (SELECT min(id) FROM t)", []).unwrap();
                    tx.execute("UPDATE t SET x = x - 3 WHERE id = (SELECT max(id) FROM t)", []).unwrap();
                }
                if k % 37 == 0 {
                    // Two rows go, two come back that keep the sum at 0.
                    tx.execute("DELETE FROM t WHERE id IN (SELECT id FROM t ORDER BY id LIMIT 2)", []).unwrap();
                    tx.execute("INSERT INTO t(x, pad) VALUES ((SELECT coalesce(-sum(x), 0) FROM t), 'fix'), (0, 'fix')", []).unwrap();
                }
                tx.commit().unwrap();
                if k % 50 == 0 {
                    // RESTART waits for readers to leave the WAL; ours keep reading, so wait little.
                    c.busy_timeout(Duration::from_millis(20)).unwrap();
                    c.execute_batch("PRAGMA wal_checkpoint(RESTART)").ok();
                    c.busy_timeout(Duration::from_secs(10)).unwrap();
                }
            }
        })
    };
    let readers: Vec<_> = (0..2)
        .map(|_| {
            let (p, stop, ready) = (p.clone(), stop.clone(), ready.clone());
            std::thread::spawn(move || {
                let db = Database::open(&p).unwrap();
                db.set_busy_timeout(10_000);
                ready.wait();
                let mut reads = 0;
                while !stop.load(Ordering::Relaxed) {
                    let r = db.query("SELECT count(*), total(x), (SELECT count(*) FROM t WHERE x BETWEEN -1000000 AND 1000000) FROM t", &[]).unwrap();
                    let row = &r.rows[0];
                    let (Value::Integer(n), Value::Real(sum), Value::Integer(by_index)) = (&row[0], &row[1], &row[2]) else { panic!("{row:?}") };
                    assert!(n % 2 == 0 && *sum == 0.0 && n == by_index, "phai-database read half a WAL transaction: {row:?}");
                    reads += 1;
                }
                reads
            })
        })
        .collect();
    writer.join().unwrap();
    stop.store(true, Ordering::Relaxed);
    let reads: Vec<i32> = readers.into_iter().map(|r| r.join().unwrap()).collect();
    eprintln!("reads while SQLite wrote in WAL mode: {reads:?}");
    assert!(reads.iter().all(|&r| r > 0));
    // The last state, read by both.
    let c = Connection::open(&p).unwrap();
    let (n, sum): (i64, i64) = c.query_row("SELECT count(*), sum(x) FROM t", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
    let db = Database::open(&p).unwrap();
    assert_eq!(db.query("SELECT count(*), sum(x) FROM t", &[]).unwrap().rows[0], vec![Value::Integer(n), Value::Integer(sum)]);
    assert_eq!(sum, 0);
    drop(db);
    drop(c);
    integrity(&p);
}
