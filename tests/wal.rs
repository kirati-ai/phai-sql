//! Writing in WAL mode: what phai-database writes, SQLite reads - through the frames and the
//! wal-index phai-database keeps - and the other way round, with checkpoints, restarts, the last
//! connection's cleanup, and a wal-index phai-database has to build itself.

use phai_database::{Database, Value};
use rusqlite::Connection;
use std::path::{Path, PathBuf};

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join("phai-database-tests");
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join(format!("{}-wal-{name}.db", std::process::id()));
    for ext in ["", "-wal", "-shm", "-journal"] {
        let _ = std::fs::remove_file(format!("{}{ext}", p.display()));
    }
    p
}

fn side(p: &Path, ext: &str) -> PathBuf {
    PathBuf::from(format!("{}{ext}", p.display()))
}

/// A new file in WAL mode, made by SQLite, with `page_size`.
fn wal_file(name: &str, page_size: u32) -> PathBuf {
    let p = temp(name);
    let c = Connection::open(&p).unwrap();
    c.execute_batch(&format!("PRAGMA page_size = {page_size}; CREATE TABLE t(id INTEGER PRIMARY KEY, k TEXT, v BLOB); CREATE INDEX t_k ON t(k); PRAGMA journal_mode = WAL;")).unwrap();
    p
}

fn integrity(c: &Connection) {
    let ok: String = c.query_row("PRAGMA integrity_check", [], |r| r.get(0)).unwrap();
    assert_eq!(ok, "ok");
}

/// Every row, as SQLite reads it (through the index on k as well, to use the index's pages).
fn sqlite_rows(c: &Connection) -> Vec<(i64, String, usize)> {
    let mut st = c.prepare("SELECT id, k, length(v) FROM t ORDER BY id").unwrap();
    let rows: Vec<_> = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get::<_, i64>(2)? as usize))).unwrap().map(|r| r.unwrap()).collect();
    let by_index: i64 = c.query_row("SELECT count(*) FROM t WHERE k >= ''", [], |r| r.get(0)).unwrap();
    assert_eq!(by_index as usize, rows.len(), "the index and the table disagree");
    rows
}

fn phai_rows(db: &Database) -> Vec<(i64, String, usize)> {
    db.query("SELECT id, k, length(v) FROM t ORDER BY id", &[])
        .unwrap()
        .rows
        .into_iter()
        .map(|r| match (&r[0], &r[1], &r[2]) {
            (Value::Integer(i), Value::Text(k), Value::Integer(n)) => (*i, k.clone(), *n as usize),
            other => panic!("{other:?}"),
        })
        .collect()
}

fn insert(db: &Database, from: i64, to: i64, size: usize) {
    db.execute("BEGIN", &[]).unwrap();
    for i in from..to {
        db.execute("INSERT INTO t(id, k, v) VALUES (?, ?, zeroblob(?))", &[Value::Integer(i), Value::Text(format!("ค่า{}", i * 7919 % 1000)), Value::Integer(size as i64)]).unwrap();
    }
    db.execute("COMMIT", &[]).unwrap();
}

#[test]
fn sqlite_reads_what_phai_database_writes() {
    let p = wal_file("both", 4096);
    let c = Connection::open(&p).unwrap();
    let db = Database::open_writable(&p).unwrap();
    db.set_wal_autocheckpoint(0);
    for round in 0..5 {
        insert(&db, round * 100, round * 100 + 100, 300);
        db.execute("UPDATE t SET k = k || 'x' WHERE id % 7 = ?", &[Value::Integer(round)]).unwrap();
        db.execute("DELETE FROM t WHERE id % 11 = ?", &[Value::Integer(round)]).unwrap();
        assert_eq!(sqlite_rows(&c), phai_rows(&db), "round {round}");
    }
    assert!(std::fs::metadata(side(&p, "-wal")).unwrap().len() > 0);
    // SQLite writes too, then copies the WAL into the file; phai-database goes on.
    c.execute_batch("INSERT INTO t(k, v) VALUES ('จาก sqlite', x'00'); PRAGMA wal_checkpoint(PASSIVE);").unwrap();
    insert(&db, 1000, 1050, 10);
    assert_eq!(sqlite_rows(&c), phai_rows(&db));
    integrity(&c);
    // phai-database's own checkpoint.
    let (frames, done) = db.checkpoint().unwrap();
    assert!(frames > 0 && done == frames, "{frames} {done}");
    insert(&db, 2000, 2010, 10);
    assert_eq!(sqlite_rows(&c), phai_rows(&db));
    integrity(&c);
    // SQLite is still open: closing phai-database leaves the WAL for it.
    let n = phai_rows(&db).len();
    drop(db);
    assert!(side(&p, "-wal").exists());
    assert_eq!(sqlite_rows(&c).len(), n);
    drop(c);
}

#[test]
fn a_transaction_bigger_than_a_wal_index_block() {
    // 1 KB pages and big rows: one transaction of more than 4,062 frames fills the first block of
    // the wal-index and goes on into the next.
    let p = wal_file("big", 1024);
    let db = Database::open_writable(&p).unwrap();
    db.set_wal_autocheckpoint(0);
    insert(&db, 0, 3000, 1500);
    let frames = std::fs::metadata(side(&p, "-wal")).unwrap().len() / 1048;
    assert!(frames > 4062, "the first transaction wrote only {frames} frames");
    insert(&db, 3000, 6000, 900);
    let c = Connection::open(&p).unwrap();
    assert!(c.query_row("SELECT count(*) FROM t", [], |r| r.get::<_, i64>(0)).unwrap() == 6000);
    assert_eq!(sqlite_rows(&c), phai_rows(&db));
    integrity(&c);
}

#[test]
fn checkpoints_restart_the_wal() {
    let p = wal_file("restart", 4096);
    let c = Connection::open(&p).unwrap();
    let db = Database::open_writable(&p).unwrap();
    db.set_wal_autocheckpoint(20);
    for round in 0..200 {
        insert(&db, round * 10, round * 10 + 10, 200);
    }
    // Copied into the file every 20 frames and started over when no reader was in the WAL: it
    // stays small instead of holding all 200 transactions.
    let wal = std::fs::metadata(side(&p, "-wal")).unwrap().len();
    assert!(wal < 200 * 4120, "the WAL grew to {wal} bytes");
    assert_eq!(sqlite_rows(&c).len(), 2000);
    assert_eq!(sqlite_rows(&c), phai_rows(&db));
    integrity(&c);
}

#[test]
fn the_last_to_close_copies_the_wal_in_and_deletes_it() {
    let p = wal_file("close", 4096);
    {
        let db = Database::open_writable(&p).unwrap();
        db.set_wal_autocheckpoint(0);
        insert(&db, 0, 300, 100);
        assert!(side(&p, "-wal").exists());
    }
    assert!(!side(&p, "-wal").exists(), "the -wal is still there");
    // The file alone holds every row.
    let copy = temp("close-copy");
    std::fs::copy(&p, &copy).unwrap();
    let c = Connection::open(&copy).unwrap();
    assert_eq!(sqlite_rows(&c).len(), 300);
    integrity(&c);
}

#[test]
fn writing_a_wal_nobody_indexed() {
    // SQLite's WAL with frames, copied with no -shm: phai-database builds the wal-index itself
    // before writing, and SQLite reads through it.
    let p = wal_file("noindex", 4096);
    let c = Connection::open(&p).unwrap();
    c.execute_batch("PRAGMA wal_autocheckpoint = 0").unwrap();
    for i in 0..50 {
        c.execute("INSERT INTO t(id, k, v) VALUES (?1, 'sqlite', zeroblob(500))", [i]).unwrap();
    }
    let q = temp("noindex-copy");
    std::fs::copy(&p, &q).unwrap();
    std::fs::copy(side(&p, "-wal"), side(&q, "-wal")).unwrap();
    drop(c);
    let db = Database::open_writable(&q).unwrap();
    db.set_wal_autocheckpoint(0);
    assert_eq!(phai_rows(&db).len(), 50);
    insert(&db, 100, 150, 500);
    let c = Connection::open(&q).unwrap();
    assert_eq!(sqlite_rows(&c), phai_rows(&db));
    integrity(&c);
}

/// The crash test of stage 3, in WAL mode: a power cut at every write (the cut write torn in
/// half), with checkpoints after every commit in the second round, so cuts land while frames are
/// copied into the file too. After each cut the file, opened again by SQLite or by phai-database,
/// holds the rows from before the transaction or after it, and integrity_check says ok.
#[test]
fn power_cut_at_every_write_in_wal_mode() {
    let base = wal_file("crash-base", 1024);
    {
        let db = Database::open_writable(&base).unwrap();
        insert(&db, 0, 400, 150);
    }
    assert!(!side(&base, "-wal").exists());
    let rows = |p: &Path| {
        let c = Connection::open(p).unwrap();
        integrity(&c);
        sqlite_rows(&c)
    };
    let before = rows(&base);
    let txn = "BEGIN;
        INSERT INTO t(k, v) SELECT k || 'ใหม่', v FROM t WHERE id % 3 = 0;
        UPDATE t SET k = 'แก้' || k WHERE id % 5 = 0;
        DELETE FROM t WHERE id % 7 = 0;
        COMMIT;";
    for autocheckpoint in [0, 1] {
        let full = temp("crash-full");
        std::fs::copy(&base, &full).unwrap();
        {
            let db = Database::open_writable(&full).unwrap();
            db.set_wal_autocheckpoint(autocheckpoint);
            db.execute(txn, &[]).unwrap();
        }
        let after = rows(&full);
        assert_ne!(before, after);
        let mut cuts = 0;
        for cut_at in 0.. {
            let p = temp("crash-run");
            std::fs::copy(&base, &p).unwrap();
            let db = Database::open_writable(&p).unwrap();
            db.set_wal_autocheckpoint(autocheckpoint);
            phai_database::testing::crash_after(Some(cut_at));
            let r = db.execute(txn, &[]);
            let crashed = phai_database::testing::has_crashed();
            // Gone with the power: no last checkpoint, no cleanup.
            drop(db);
            phai_database::testing::crash_after(None);
            if !crashed {
                r.unwrap();
                assert_eq!(rows(&p), after);
                break;
            }
            cuts += 1;
            // Every other time phai-database opens it first (and, closing last, copies the WAL in).
            if cut_at % 2 == 0 {
                let db = Database::open_writable(&p).unwrap();
                let got = phai_rows(&db);
                assert!(got == before || got == after, "phai-database after a cut at write {cut_at} (autocheckpoint {autocheckpoint})");
            }
            let got = rows(&p);
            assert!(got == before || got == after, "a cut at write {cut_at} (autocheckpoint {autocheckpoint}): neither the old rows nor the new");
        }
        assert!(cuts > 5, "only {cuts} cuts");
        eprintln!("autocheckpoint {autocheckpoint}: {cuts} cuts, all recovered");
    }
}
