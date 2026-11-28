//! Writing in WAL mode: what phai-sql writes, SQLite reads - through the frames and the
//! wal-index phai-sql keeps - and the other way round, with checkpoints, restarts, the last
//! connection's cleanup, and a wal-index phai-sql has to build itself.

use phai_sql::{Database, Value};
use rusqlite::Connection;
use std::path::{Path, PathBuf};

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join("phai-sql-tests");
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
fn sqlite_reads_what_phai_sql_writes() {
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
    // SQLite writes too, then copies the WAL into the file; phai-sql goes on.
    c.execute_batch("INSERT INTO t(k, v) VALUES ('จาก sqlite', x'00'); PRAGMA wal_checkpoint(PASSIVE);").unwrap();
    insert(&db, 1000, 1050, 10);
    assert_eq!(sqlite_rows(&c), phai_rows(&db));
    integrity(&c);
    // phai-sql's own checkpoint.
    let (frames, done) = db.checkpoint().unwrap();
    assert!(frames > 0 && done == frames, "{frames} {done}");
    insert(&db, 2000, 2010, 10);
    assert_eq!(sqlite_rows(&c), phai_rows(&db));
    integrity(&c);
    // SQLite is still open: closing phai-sql leaves the WAL for it.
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
    // SQLite's WAL with frames, copied with no -shm: phai-sql builds the wal-index itself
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
/// copied into the file too. After each cut the file, opened again by SQLite or by phai-sql,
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
            phai_sql::testing::crash_after(Some(cut_at));
            let r = db.execute(txn, &[]);
            let crashed = phai_sql::testing::has_crashed();
            // Gone with the power: no last checkpoint, no cleanup.
            drop(db);
            phai_sql::testing::crash_after(None);
            if !crashed {
                r.unwrap();
                assert_eq!(rows(&p), after);
                break;
            }
            cuts += 1;
            // Every other time phai-sql opens it first (and, closing last, copies the WAL in).
            if cut_at % 2 == 0 {
                let db = Database::open_writable(&p).unwrap();
                let got = phai_rows(&db);
                assert!(got == before || got == after, "phai-sql after a cut at write {cut_at} (autocheckpoint {autocheckpoint})");
            }
            let got = rows(&p);
            assert!(got == before || got == after, "a cut at write {cut_at} (autocheckpoint {autocheckpoint}): neither the old rows nor the new");
        }
        assert!(cuts > 5, "only {cuts} cuts");
        eprintln!("autocheckpoint {autocheckpoint}: {cuts} cuts, all recovered");
    }
}

fn text(db: &Database, sql: &str) -> String {
    match &db.query(sql, &[]).unwrap().rows[0][0] {
        Value::Text(s) => s.clone(),
        v => panic!("{sql} gave {v:?}"),
    }
}

fn int(db: &Database, sql: &str) -> i64 {
    match &db.query(sql, &[]).unwrap().rows[0][0] {
        Value::Integer(i) => *i,
        v => panic!("{sql} gave {v:?}"),
    }
}

/// PRAGMA journal_mode from phai-sql, both ways, with SQLite using the file before, during
/// and after: SQLite follows each switch and reads every row, and it can't be switched back while
/// another program has the file open in WAL mode.
#[test]
fn journal_mode_both_ways() {
    let p = temp("switch");
    let db = Database::create(&p).unwrap();
    assert_eq!(text(&db, "PRAGMA journal_mode"), "delete");
    db.execute("CREATE TABLE t(id INTEGER PRIMARY KEY, k TEXT, v BLOB); CREATE INDEX t_k ON t(k);", &[]).unwrap();
    insert(&db, 0, 100, 50);
    // SQLite has it open in rollback mode, and reads.
    let c = Connection::open(&p).unwrap();
    assert_eq!(sqlite_rows(&c).len(), 100);

    assert_eq!(text(&db, "PRAGMA journal_mode = WAL"), "wal");
    assert!(db.header().wal());
    db.set_wal_autocheckpoint(0);
    insert(&db, 100, 200, 50);
    assert!(std::fs::metadata(side(&p, "-wal")).unwrap().len() > 0);
    // SQLite notices the switch at its next read, and finds the new rows in phai-sql's WAL.
    assert_eq!(sqlite_rows(&c), phai_rows(&db));
    let mode: String = c.query_row("PRAGMA journal_mode", [], |r| r.get(0)).unwrap();
    assert_eq!(mode, "wal");
    c.execute_batch("INSERT INTO t(k, v) VALUES ('sqlite', x'01')").unwrap();
    assert_eq!(phai_rows(&db).len(), 201);

    // Back to DELETE needs the file to itself.
    db.set_busy_timeout(50);
    assert!(matches!(db.query("PRAGMA journal_mode = DELETE", &[]), Err(phai_sql::Error::Busy(_))));
    assert_eq!(text(&db, "PRAGMA journal_mode"), "wal");
    insert(&db, 300, 310, 50);
    drop(c);
    assert_eq!(text(&db, "PRAGMA journal_mode = DELETE"), "delete");
    assert!(!side(&p, "-wal").exists(), "the -wal is still there");
    assert!(!db.header().wal());
    insert(&db, 400, 410, 50);
    let c = Connection::open(&p).unwrap();
    let mode: String = c.query_row("PRAGMA journal_mode", [], |r| r.get(0)).unwrap();
    assert_eq!(mode, "delete");
    assert_eq!(sqlite_rows(&c), phai_rows(&db));
    assert_eq!(sqlite_rows(&c).len(), 221);
    integrity(&c);
    drop(c);

    // And once more, in one batch with other statements.
    db.execute("PRAGMA journal_mode = WAL; INSERT INTO t(k, v) VALUES ('ใน wal', x'02');", &[]).unwrap();
    assert_eq!(db.journal_mode(), "wal");
    drop(db);
    // Closed last: the WAL was copied in.
    assert!(!side(&p, "-wal").exists());
    let c = Connection::open(&p).unwrap();
    assert_eq!(sqlite_rows(&c).len(), 222);
    let mode: String = c.query_row("PRAGMA journal_mode", [], |r| r.get(0)).unwrap();
    assert_eq!(mode, "wal");
    integrity(&c);
}

/// The other pragmas answer as SQLite's do.
#[test]
fn pragmas_answer_like_sqlite() {
    let p = temp("pragmas");
    let db = Database::create(&p).unwrap();
    let c = Connection::open(&p).unwrap();
    let sqlite3 = |sql: &str| -> Vec<String> {
        let mut st = c.prepare(sql).unwrap();
        let n = st.column_count();
        st.query_map([], |r| {
            Ok((0..n)
                .map(|i| match r.get_ref(i).unwrap() {
                    rusqlite::types::ValueRef::Integer(i) => format!("Integer({i})"),
                    rusqlite::types::ValueRef::Text(t) => format!("Text({:?})", String::from_utf8_lossy(t)),
                    v => format!("{v:?}"),
                })
                .collect::<Vec<_>>()
                .join("|"))
        })
        .unwrap()
        .map(|r| r.unwrap())
        .collect()
    };
    let ours = |sql: &str| -> Vec<String> {
        db.query(sql, &[])
            .unwrap()
            .rows
            .iter()
            .map(|r| {
                r.iter()
                    .map(|v| match v {
                        Value::Integer(i) => format!("Integer({i})"),
                        Value::Text(s) => format!("Text({:?})", s),
                        v => format!("{v:?}"),
                    })
                    .collect::<Vec<_>>()
                    .join("|")
            })
            .collect()
    };
    for sql in [
        "PRAGMA journal_mode",
        "PRAGMA main.journal_mode",
        "PRAGMA journal_mode = nonsense",
        "PRAGMA wal_checkpoint",
        "PRAGMA wal_checkpoint(PASSIVE)",
        "PRAGMA wal_autocheckpoint",
        "PRAGMA wal_autocheckpoint = 250",
        "PRAGMA wal_autocheckpoint(0)",
        "PRAGMA busy_timeout = 1234",
        "PRAGMA busy_timeout",
        "PRAGMA locking_mode",
        "PRAGMA locking_mode = NORMAL",
    ] {
        assert_eq!(ours(sql), sqlite3(sql), "{sql}");
    }
    assert_eq!(db.busy_timeout(), 1234);
    // Inside a transaction the mode stays (and the pragma says it), as SQLite does.
    db.execute("BEGIN", &[]).unwrap();
    assert_eq!(db.query("PRAGMA journal_mode = WAL", &[]).unwrap().rows[0][0], phai_sql::Value::Text("delete".into()));
    db.execute("ROLLBACK", &[]).unwrap();
    assert_eq!(db.query("PRAGMA journal_mode = TRUNCATE", &[]).unwrap().rows[0][0], phai_sql::Value::Text("truncate".into()));
    assert!(matches!(db.query("PRAGMA cache_spill", &[]), Err(phai_sql::Error::Unsupported(_))));
    // In WAL mode, wal_checkpoint says how many frames there are and how many are in the file.
    db.execute("PRAGMA journal_mode = WAL; PRAGMA wal_autocheckpoint = 0; CREATE TABLE u(x); INSERT INTO u VALUES (1);", &[]).unwrap();
    let r = db.query("PRAGMA wal_checkpoint", &[]).unwrap();
    assert_eq!(r.columns, ["busy", "log", "checkpointed"]);
    let (Value::Integer(log), Value::Integer(done)) = (&r.rows[0][1], &r.rows[0][2]) else { panic!() };
    assert!(*log > 0 && log == done, "{:?}", r.rows);
    assert_eq!(int(&db, "SELECT count(*) FROM u"), 1);
    // A database in memory has no journal file to change.
    let m = Database::in_memory().unwrap();
    assert_eq!(text(&m, "PRAGMA journal_mode = WAL"), "memory");
}

fn ckpt(db: &Database, mode: &str) -> (i64, i64, i64) {
    let r = db.query(&format!("PRAGMA wal_checkpoint({mode})"), &[]).unwrap();
    let g = |i: usize| match r.rows[0][i] {
        Value::Integer(n) => n,
        ref v => panic!("{v:?}"),
    };
    (g(0), g(1), g(2))
}

fn sqlite_ckpt(c: &Connection, mode: &str) -> (i64, i64, i64) {
    c.query_row(&format!("PRAGMA wal_checkpoint({mode})"), [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).unwrap()
}

/// FULL, RESTART and TRUNCATE checkpoints, answering as SQLite's do: on a file used alone, with
/// a SQLite reader still on an old snapshot (FULL waits, then says busy), with a reader still in
/// the WAL (RESTART can't start it over), and SQLite truncating a WAL phai-sql wrote.
#[test]
fn checkpoint_modes() {
    // What SQLite answers on a file of its own, for each mode, to compare with.
    let q = wal_file("ckpt-sqlite", 4096);
    let s = Connection::open(&q).unwrap();
    s.execute_batch("PRAGMA wal_autocheckpoint = 0").unwrap();
    let p = wal_file("ckpt", 4096);
    let db = Database::open_writable(&p).unwrap();
    db.set_wal_autocheckpoint(0);
    db.set_busy_timeout(100);
    let wal_len = |p: &Path| std::fs::metadata(side(p, "-wal")).map(|m| m.len()).unwrap_or(0);
    for (m, mode) in ["FULL", "RESTART", "TRUNCATE"].into_iter().enumerate() {
        for i in 0..5 {
            s.execute("INSERT INTO t(k, v) VALUES ('s', zeroblob(300))", []).unwrap();
            let at = 100_000 + m as i64 * 1000 + i * 100;
            insert(&db, at, at + 20, 300);
        }
        let theirs = sqlite_ckpt(&s, mode);
        let ours = ckpt(&db, mode);
        assert_eq!(ours.0, theirs.0, "{mode}: busy");
        // The frame counts differ (different rows go in); the shape of the answer must not.
        if mode == "TRUNCATE" {
            assert_eq!(ours, theirs, "{mode}");
        } else {
            assert!(ours.1 > 0 && ours.1 == ours.2 && theirs.1 > 0 && theirs.1 == theirs.2, "{mode}: {ours:?} {theirs:?}");
        }
        if mode == "TRUNCATE" {
            assert_eq!((wal_len(&p), wal_len(&q)), (0, 0));
        }
    }
    // After RESTART the next writer writes from the WAL's beginning: it stays small.
    ckpt(&db, "RESTART");
    let before = wal_len(&p);
    insert(&db, 9000, 9001, 10);
    assert!(wal_len(&p) <= before.max(32 + 5 * 4120), "the WAL wasn't started over");

    // A SQLite reader on an old snapshot: FULL waits for it, gives up, says busy.
    let c = Connection::open(&p).unwrap();
    c.execute_batch("BEGIN; SELECT count(*) FROM t;").unwrap();
    insert(&db, 10_000, 10_050, 300);
    let (busy, log, done) = ckpt(&db, "FULL");
    assert!(busy == 1 && done < log, "{busy} {log} {done}");
    // The reader still sees its snapshot, and the file stays whole.
    let n: i64 = c.query_row("SELECT count(*) FROM t", [], |r| r.get(0)).unwrap();
    assert_eq!(n as usize + 50, phai_rows(&db).len());
    c.execute_batch("COMMIT").unwrap();
    assert_eq!(ckpt(&db, "FULL").0, 0);

    // A reader on the newest snapshot is still in the WAL: RESTART copies everything but can't
    // start the WAL over.
    insert(&db, 20_000, 20_010, 300);
    c.execute_batch("BEGIN; SELECT count(*) FROM t;").unwrap();
    let (busy, log, done) = ckpt(&db, "RESTART");
    assert!(busy == 1 && log == done && log > 0, "{busy} {log} {done}");
    c.execute_batch("COMMIT").unwrap();
    let (busy, log, done) = ckpt(&db, "RESTART");
    assert!(busy == 0 && log == done, "{busy} {log} {done}");

    // SQLite truncates the WAL phai-sql wrote; phai-sql goes on.
    insert(&db, 30_000, 30_010, 300);
    assert_eq!(sqlite_ckpt(&c, "TRUNCATE"), (0, 0, 0));
    assert_eq!(wal_len(&p), 0);
    insert(&db, 40_000, 40_010, 300);
    assert_eq!(sqlite_rows(&c), phai_rows(&db));
    integrity(&c);
}

/// Found by the soak test. phai-sql's map of page to frame wasn't brought up to date while
/// it read the file alone (the WAL all copied in). A commit of its own then said the map was
/// complete, skipping the frames SQLite had written meanwhile, and a later read took an older
/// frame of a page that SQLite had changed: stale pages, then damage.
#[test]
fn own_commit_after_reading_the_file_alone() {
    let p = wal_file("stale-map", 4096);
    let db = Database::open_writable(&p).unwrap();
    db.set_wal_autocheckpoint(0);
    insert(&db, 0, 50, 100);
    assert_eq!(phai_rows(&db).len(), 50); // the map now holds these frames
    let c = Connection::open(&p).unwrap();
    c.execute_batch("PRAGMA wal_autocheckpoint = 0; UPDATE t SET k = 'จาก sqlite' WHERE id < 50;").unwrap();
    // A SQLite reader on the newest snapshot, begun while the WAL is still ahead of the file, so
    // it reads through a read mark; it keeps the WAL from starting over.
    let r = Connection::open(&p).unwrap();
    r.execute_batch("BEGIN; SELECT count(*) FROM t;").unwrap();
    let (_, log, done): (i64, i64, i64) = c.query_row("PRAGMA wal_checkpoint(PASSIVE)", [], |x| Ok((x.get(0)?, x.get(1)?, x.get(2)?))).unwrap();
    assert_eq!(log, done, "the WAL should be all in the file");
    // Everything is in the file: phai-sql reads it alone, then commits.
    insert(&db, 100, 101, 100);
    r.execute_batch("COMMIT").unwrap();
    // Another program's commit empties phai-sql's cache: pages now come through the map.
    c.execute_batch("CREATE TABLE other(x); INSERT INTO other VALUES (1);").unwrap();
    assert_eq!(phai_rows(&db), sqlite_rows(&c));
    integrity(&c);
}

/// Found by review, the likely cause of the soak test's one failure: a RESTART or TRUNCATE
/// checkpoint took the -shm's newest header as this connection's own, though its cache was older
/// (SQLite had committed in between), so the next read kept stale pages and a write built on them
/// lost SQLite's change.
#[test]
fn checkpoint_restart_after_another_programs_commit() {
    for mode in [phai_sql::CheckpointMode::Restart, phai_sql::CheckpointMode::Truncate] {
        let p = wal_file(&format!("ckpt-stale-{mode:?}"), 4096);
        let s = Connection::open(&p).unwrap();
        s.execute_batch("PRAGMA wal_autocheckpoint = 0; INSERT INTO t(id, k, v) VALUES (1, 'a', x'00'), (2, 'b', x'00');").unwrap();
        let a = Database::open_writable(&p).unwrap();
        a.set_wal_autocheckpoint(0);
        assert_eq!(phai_rows(&a)[0].1, "a"); // the cache holds page 2 as it is now
        s.execute_batch("UPDATE t SET k = 'จาก sqlite' WHERE id = 1").unwrap();
        let (busy, _, _) = a.checkpoint_with(mode).unwrap();
        assert!(!busy);
        assert_eq!(phai_rows(&a)[0].1, "จาก sqlite", "{mode:?}: read a stale page after the checkpoint");
        a.execute("UPDATE t SET v = x'01' WHERE id = 2", &[]).unwrap();
        assert_eq!(sqlite_rows(&s)[0].1, "จาก sqlite", "{mode:?}: SQLite's change was lost");
        integrity(&s);
    }
}

/// A checkpoint of a WAL nobody has indexed (left by a crash, or copied without its -shm) copies
/// it in. It used to answer "nothing to copy", and TRUNCATE then emptied the -wal with its
/// frames never copied: rekey_file and encrypt_file / decrypt_file, which checkpoint first,
/// lost every change in the WAL.
#[test]
fn checkpoint_of_a_wal_nobody_indexed() {
    let src = wal_file("unindexed-src", 1024);
    let c = Connection::open(&src).unwrap();
    c.execute_batch("PRAGMA wal_autocheckpoint = 0;").unwrap();
    for i in 0..300 {
        c.execute("INSERT INTO t(k, v) VALUES (?, zeroblob(100))", [format!("ค่า{i}")]).unwrap();
    }
    let p = temp("unindexed");
    std::fs::copy(&src, &p).unwrap();
    std::fs::copy(side(&src, "-wal"), side(&p, "-wal")).unwrap();
    drop(c);
    assert!(!side(&p, "-shm").exists());
    for mode in ["PASSIVE", "TRUNCATE"] {
        let q = temp(&format!("unindexed-{mode}"));
        std::fs::copy(&p, &q).unwrap();
        std::fs::copy(side(&p, "-wal"), side(&q, "-wal")).unwrap();
        let db = Database::open_writable(&q).unwrap();
        let r = db.query(&format!("PRAGMA wal_checkpoint({mode})"), &[]).unwrap();
        assert_eq!(r.rows[0][0], Value::Integer(0), "{mode}: busy");
        std::mem::forget(db);
        // The file alone, without its WAL, holds every row.
        let alone = temp(&format!("unindexed-{mode}-alone"));
        std::fs::copy(&q, &alone).unwrap();
        let c = Connection::open(&alone).unwrap();
        integrity(&c);
        assert_eq!(sqlite_rows(&c).len(), 300, "{mode}: the file without its WAL");
    }
}
