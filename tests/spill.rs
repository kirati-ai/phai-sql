//! A transaction bigger than the cache (`PRAGMA cache_size`): its pages are spilled before the
//! commit (into the file with their originals in the journal, or into the WAL as uncommitted
//! frames), and everything still behaves as SQLite does: COMMIT, ROLLBACK, ROLLBACK TO a
//! SAVEPOINT, a failed statement inside BEGIN, readers in the way, encrypted files. SQLite runs
//! the same statements, with the same small cache, on its own file.

mod common;
use common::{integrity, Pair};
use phai_sql::{Database, Key, Value};
use rusqlite::Connection;

/// Enough rows to fill a few hundred pages, with an index on a Thai text.
const FILL: &str = "INSERT INTO t(k, v) SELECT 'ข้าว' || (value * 7919 % 5000), zeroblob(value % 300) FROM (WITH RECURSIVE s(value) AS (SELECT 1 UNION ALL SELECT value + 1 FROM s WHERE value < 4000) SELECT value FROM s)";

fn pair(name: &str, wal: bool) -> Pair {
    let p = Pair::new(name);
    if wal {
        p.run("PRAGMA journal_mode = WAL");
    }
    p.run("CREATE TABLE t(id INTEGER PRIMARY KEY, k TEXT, v BLOB); CREATE INDEX t_k ON t(k);");
    p.run("INSERT INTO t(k, v) SELECT 'เดิม' || value, zeroblob(100) FROM (WITH RECURSIVE s(value) AS (SELECT 1 UNION ALL SELECT value + 1 FROM s WHERE value < 500) SELECT value FROM s)");
    p.run("PRAGMA cache_size = 10");
    p
}

/// Runs `f` and checks that it spilled.
fn spills<R>(what: &str, f: impl FnOnce() -> R) -> R {
    let before = phai_sql::testing::spills();
    let r = f();
    assert!(phai_sql::testing::spills() > before, "{what}: nothing was spilled");
    r
}

fn check(p: &Pair) {
    let n = p.db.query("SELECT count(*) FROM t", &[]).unwrap().rows[0][0].clone();
    assert!(matches!(n, Value::Integer(n) if n >= 400), "{}: only {n:?} rows", p.name);
    p.same("SELECT count(*), sum(length(v)), min(k), max(k) FROM t");
    p.same("SELECT id, k FROM t WHERE k >= 'ข้าว4' ORDER BY k LIMIT 20");
    p.same("SELECT count(*) FROM t WHERE k > ''");
}

#[test]
fn cache_size_reported_as_sqlite_does() {
    let p = Pair::new("spill-pragma");
    p.same("PRAGMA cache_size");
    p.run("PRAGMA cache_size = 10");
    p.same("PRAGMA cache_size");
    p.run("PRAGMA cache_size = -500");
    p.same("PRAGMA cache_size");
    p.run("PRAGMA cache_size = 0");
    p.same("PRAGMA cache_size");
    p.finish();
}

#[test]
fn a_big_transaction_commits() {
    for wal in [false, true] {
        let p = pair(&format!("spill-commit-{wal}"), wal);
        spills("line 59", || p.run(&format!("BEGIN; {FILL}; UPDATE t SET k = k || 'x' WHERE id % 3 = 0; DELETE FROM t WHERE id % 5 = 0; COMMIT;")));
        check(&p);
        // One statement on its own, outside BEGIN, bigger than the cache.
        spills("line 62", || p.run(FILL));
        check(&p);
        p.finish();
    }
}

#[test]
fn a_big_transaction_rolls_back() {
    for wal in [false, true] {
        let p = pair(&format!("spill-rollback-{wal}"), wal);
        spills("line 72", || p.run(&format!("BEGIN; {FILL}; DELETE FROM t WHERE id % 2 = 0; UPDATE t SET v = zeroblob(500) WHERE id < 300;")));
        check(&p);
        p.run("ROLLBACK");
        check(&p);
        assert!(!std::path::Path::new(&format!("{}-journal", p.ours.display())).exists(), "the journal is left after ROLLBACK");
        // And the file is still good for more.
        spills("line 78", || p.run(&format!("BEGIN; {FILL}; COMMIT;")));
        check(&p);
        p.finish();
    }
}

#[test]
fn rollback_to_a_savepoint_after_spilling() {
    for wal in [false, true] {
        let p = pair(&format!("spill-savepoint-{wal}"), wal);
        p.run("BEGIN; UPDATE t SET k = 'ก่อน' || k WHERE id % 4 = 0;");
        p.run("SAVEPOINT a");
        spills("line 90", || p.run(&format!("{FILL}; DELETE FROM t WHERE id % 3 = 0; UPDATE t SET v = zeroblob(250) WHERE id % 7 = 0;")));
        p.run("SAVEPOINT b");
        spills("line 92", || p.run(&format!("{FILL}; DELETE FROM t WHERE id < 400;")));
        check(&p);
        p.run("ROLLBACK TO b");
        check(&p);
        p.run("ROLLBACK TO a");
        check(&p);
        spills("line 98", || p.run(&format!("{FILL}; RELEASE a; COMMIT;")));
        check(&p);
        p.finish();
    }
}

#[test]
fn a_failed_statement_inside_begin_after_spilling() {
    for wal in [false, true] {
        let p = pair(&format!("spill-statement-{wal}"), wal);
        p.run("CREATE UNIQUE INDEX t_u ON t(k)");
        p.run("BEGIN; UPDATE t SET v = zeroblob(200) WHERE id % 2 = 0;");
        // Fails on the last of its rows, long after the pages spilled: only it is undone.
        spills("line 111", || p.run("INSERT INTO t(k, v) SELECT 'ใหม่' || value, zeroblob(300) FROM (WITH RECURSIVE s(value) AS (SELECT 1 UNION ALL SELECT value + 1 FROM s WHERE value < 3000) SELECT value FROM s) UNION ALL SELECT 'เดิม1', x'00'"));
        check(&p);
        p.run("UPDATE t SET k = k || 'ซ้ำ' WHERE id % 3 = 0");
        p.run("COMMIT");
        check(&p);
        p.finish();
    }
}

/// A table with no index, only appended to: every page the inserts touch is one they changed
/// already, and still the transaction spills.
#[test]
fn appends_alone_spill() {
    let p = Pair::new("spill-append");
    p.run("CREATE TABLE log(id INTEGER PRIMARY KEY, msg TEXT); PRAGMA cache_size = 10;");
    spills("appends", || p.run("BEGIN; INSERT INTO log(msg) SELECT 'บันทึก ' || value FROM (WITH RECURSIVE s(value) AS (SELECT 1 UNION ALL SELECT value + 1 FROM s WHERE value < 20000) SELECT value FROM s); COMMIT;"));
    p.same("SELECT count(*), max(id), min(msg) FROM log");
    p.finish();
}

/// While another program reads, the file can't be written: the pages stay in memory, and the
/// commit (after the reader is gone) writes them all.
#[test]
fn a_reader_in_the_way() {
    let p = common::temp("spill-reader");
    {
        let c = Connection::open(&p).unwrap();
        c.execute_batch("CREATE TABLE t(id INTEGER PRIMARY KEY, k TEXT, v BLOB); CREATE INDEX t_k ON t(k); INSERT INTO t(k, v) SELECT 'เดิม' || value, zeroblob(100) FROM (WITH RECURSIVE s(value) AS (SELECT 1 UNION ALL SELECT value + 1 FROM s WHERE value < 500) SELECT value FROM s);").unwrap();
    }
    let db = Database::open_writable(&p).unwrap();
    db.execute("PRAGMA cache_size = 10", &[]).unwrap();
    let reader = Connection::open(&p).unwrap();
    db.execute("BEGIN", &[]).unwrap();
    {
        let mut st = reader.prepare("SELECT k FROM t").unwrap();
        let mut rows = st.query([]).unwrap();
        rows.next().unwrap();
        let before = phai_sql::testing::spills();
        db.execute(FILL, &[]).unwrap();
        assert_eq!(phai_sql::testing::spills(), before, "spilled while SQLite was reading");
    }
    db.execute("COMMIT", &[]).unwrap();
    drop(db);
    integrity(&p);
    let n: i64 = reader.query_row("SELECT count(*) FROM t", [], |r| r.get(0)).unwrap();
    assert_eq!(n, 4500);
}

/// In WAL mode a spill's frames go into the wal-index as they are written, as SQLite's do. One
/// transaction spills and rolls back while SQLite has the same file open: SQLite sees none of its
/// frames, writes over them (small, then big enough to spill itself), and each side reads the
/// other's commits; then phai-sql spills and commits over SQLite's leftovers the same way.
#[test]
fn a_rolled_back_wal_spill_with_sqlite_alongside() {
    let p = common::temp("spill-wal-sqlite");
    let db = Database::create(&p).unwrap();
    db.execute("PRAGMA journal_mode = WAL", &[]).unwrap();
    db.execute("CREATE TABLE t(id INTEGER PRIMARY KEY, k TEXT, v BLOB); CREATE INDEX t_k ON t(k);", &[]).unwrap();
    db.execute("INSERT INTO t(k, v) SELECT 'เดิม' || value, zeroblob(100) FROM (WITH RECURSIVE s(value) AS (SELECT 1 UNION ALL SELECT value + 1 FROM s WHERE value < 500) SELECT value FROM s)", &[]).unwrap();
    db.execute("PRAGMA cache_size = 10", &[]).unwrap();
    let c = Connection::open(&p).unwrap();
    c.execute_batch("PRAGMA cache_size = 10").unwrap();
    let ours = |db: &Database| match db.query("SELECT count(*) FROM t WHERE k > ''", &[]).unwrap().rows[0][0] {
        Value::Integer(n) => n,
        ref v => panic!("{v:?}"),
    };
    let theirs = |c: &Connection| c.query_row("SELECT count(*) FROM t WHERE k > ''", [], |r| r.get::<_, i64>(0)).unwrap();
    assert_eq!(theirs(&c), 500);

    spills("ours, rolled back", || db.execute(&format!("BEGIN; {FILL}; DELETE FROM t WHERE id % 2 = 0;"), &[]).unwrap());
    db.execute("ROLLBACK", &[]).unwrap();
    assert_eq!(theirs(&c), 500);
    c.execute_batch("INSERT INTO t(k, v) VALUES ('ใหม่1', x'01'), ('ใหม่2', x'02'), ('ใหม่3', x'03')").unwrap();
    assert_eq!(ours(&db), 503);
    c.execute_batch(&format!("BEGIN; {FILL}; COMMIT;")).unwrap();
    assert_eq!(ours(&db), 4503);

    // SQLite spills and rolls back, then phai-sql writes over its frames.
    c.execute_batch(&format!("BEGIN; {FILL}; {FILL};")).unwrap();
    c.execute_batch("ROLLBACK").unwrap();
    assert_eq!(ours(&db), 4503);
    spills("ours, committed", || db.execute(&format!("BEGIN; {FILL}; COMMIT;"), &[]).unwrap());
    assert_eq!(theirs(&c), 8503);
    db.execute("INSERT INTO t(k, v) VALUES ('ท้าย', x'04')", &[]).unwrap();
    assert_eq!(theirs(&c), 8504);
    assert_eq!(db.query("PRAGMA integrity_check", &[]).unwrap().rows[0][0], Value::Text("ok".into()));
    drop(c);
    drop(db);
    integrity(&p);
}

#[test]
fn encrypted_spills() {
    let key = Key::Raw([0x42; 32]);
    for wal in [false, true] {
        let p = common::temp(&format!("spill-enc-{wal}"));
        let db = Database::create_encrypted(&p, &key).unwrap();
        if wal {
            db.execute("PRAGMA journal_mode = WAL", &[]).unwrap();
        }
        db.execute("CREATE TABLE t(id INTEGER PRIMARY KEY, k TEXT, v BLOB); CREATE INDEX t_k ON t(k);", &[]).unwrap();
        db.execute("INSERT INTO t(k, v) SELECT 'เดิม' || value, zeroblob(100) FROM (WITH RECURSIVE s(value) AS (SELECT 1 UNION ALL SELECT value + 1 FROM s WHERE value < 500) SELECT value FROM s)", &[]).unwrap();
        db.execute("PRAGMA cache_size = 10", &[]).unwrap();
        let count = |db: &Database| db.query("SELECT count(*), sum(length(v)) FROM t WHERE k > ''", &[]).unwrap().rows[0].clone();
        let before = count(&db);
        spills("line 160", || db.execute(&format!("BEGIN; SAVEPOINT a; {FILL}; ROLLBACK TO a; {FILL}; ROLLBACK;"), &[]).unwrap());
        assert_eq!(count(&db), before);
        spills("line 162", || db.execute(&format!("BEGIN; {FILL}; SAVEPOINT a; DELETE FROM t WHERE id % 2 = 0; ROLLBACK TO a; COMMIT;"), &[]).unwrap());
        assert_eq!(count(&db)[0], Value::Integer(4500));
        drop(db);
        let db = Database::open_encrypted(&p, &key).unwrap();
        assert_eq!(count(&db)[0], Value::Integer(4500));
        assert_eq!(db.query("PRAGMA integrity_check", &[]).unwrap().rows[0][0], Value::Text("ok".into()));
        drop(db);
        // The spilled pages went to the file encrypted: no plain text of the rows in it.
        let raw = std::fs::read(&p).unwrap();
        assert!(!raw.windows("ข้าว".len()).any(|w| w == "ข้าว".as_bytes()), "plain text in an encrypted file");
    }
}

/// A power cut at every write of a transaction that spills, in rollback and WAL mode. After each
/// cut the file holds the rows from before or from after, and passes integrity_check.
#[test]
fn power_cut_at_every_write_while_spilling() {
    let txn = "PRAGMA cache_size = 10; BEGIN;
        INSERT INTO t(k, v) SELECT k || 'x', v FROM t WHERE id % 3 = 0;
        SAVEPOINT s;
        UPDATE t SET k = 'แก้' || k WHERE id % 5 = 0;
        ROLLBACK TO s;
        UPDATE t SET k = 'อีก' || k WHERE id % 4 = 0;
        DELETE FROM t WHERE id % 7 = 0;
        COMMIT;";
    for wal in [false, true] {
        let base = common::temp(&format!("spill-crash-base-{wal}"));
        {
            let db = Database::create(&base).unwrap();
            if wal {
                db.execute("PRAGMA journal_mode = WAL", &[]).unwrap();
            }
            db.execute("CREATE TABLE t(id INTEGER PRIMARY KEY, k TEXT, v BLOB); CREATE INDEX t_k ON t(k);", &[]).unwrap();
            db.execute("INSERT INTO t(k, v) SELECT 'แถว' || (value * 31 % 400), zeroblob(value * 13 % 700) FROM (WITH RECURSIVE s(value) AS (SELECT 1 UNION ALL SELECT value + 1 FROM s WHERE value < 400) SELECT value FROM s)", &[]).unwrap();
        }
        let before = common::contents(&base);
        let full = common::temp(&format!("spill-crash-full-{wal}"));
        std::fs::copy(&base, &full).unwrap();
        spills("line 200", || Database::open_writable(&full).unwrap().execute(txn, &[]).unwrap());
        let after = common::contents(&full);
        assert_ne!(before, after);
        let mut cuts = 0;
        for cut_at in 0.. {
            let p = common::temp(&format!("spill-crash-run-{wal}"));
            std::fs::copy(&base, &p).unwrap();
            let db = Database::open_writable(&p).unwrap();
            phai_sql::testing::crash_after(Some(cut_at));
            let r = db.execute(txn, &[]);
            let crashed = phai_sql::testing::has_crashed();
            phai_sql::testing::crash_after(None);
            drop(db);
            if !crashed {
                r.unwrap();
                assert_eq!(common::contents(&p), after);
                break;
            }
            cuts += 1;
            if cut_at % 2 == 0 {
                drop(Database::open_writable(&p).unwrap());
            }
            integrity(&p);
            let got = common::contents(&p);
            assert!(got == before || got == after, "cut at write {cut_at} (WAL {wal}): the file holds neither the old rows nor the new");
        }
        assert!(cuts > 20, "only {cuts} cuts");
        eprintln!("WAL {wal}: {cuts} cuts, all recovered");
    }
}
