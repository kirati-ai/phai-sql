//! VACUUM (sqlite.org/lang_vacuum.html): the rows stay as they were, the free pages go, the
//! file passes integrity_check, and a power cut at any write of it leaves the file as it was
//! before or as it is after.

mod common;
use common::{contents, integrity, temp, Pair};
use phai_sql::{Database, Value};
use rusqlite::Connection;

fn pages(path: &std::path::Path) -> (i64, i64) {
    let c = Connection::open(path).unwrap();
    let n: i64 = c.query_row("PRAGMA page_count", [], |r| r.get(0)).unwrap();
    let free: i64 = c.query_row("PRAGMA freelist_count", [], |r| r.get(0)).unwrap();
    (n, free)
}

fn fill(p: &Pair) {
    p.run("CREATE TABLE t(id INTEGER PRIMARY KEY AUTOINCREMENT, k TEXT, v BLOB); CREATE INDEX t_k ON t(k)");
    p.run("CREATE TABLE other(x); CREATE VIEW vt AS SELECT k FROM t WHERE id < 5");
    p.run("INSERT INTO t(k, v) VALUES ('ก', zeroblob(3000)), ('ข', x'0102'), ('ค', NULL)");
    for _ in 0..9 {
        p.run("INSERT INTO t(k, v) SELECT k || id, v FROM t");
    }
    p.run("INSERT INTO other SELECT k FROM t WHERE id % 3 = 0");
    p.run("PRAGMA user_version = 7");
    p.run("DELETE FROM t WHERE id % 4 <> 0");
    p.run("DROP TABLE other");
}

#[test]
fn vacuum_packs_the_file() {
    let p = Pair::new("vacuum");
    fill(&p);
    let (before, free) = pages(&p.ours);
    assert!(free > 0, "nothing to pack");
    p.run("VACUUM");
    let (after, free) = pages(&p.ours);
    assert_eq!(free, 0);
    assert!(after < before, "{after} pages after, {before} before");
    // Within a few pages of SQLite's own VACUUM.
    let (theirs, _) = pages(&p.theirs);
    assert!((after - theirs).abs() * 20 <= theirs, "phai-sql {after} pages, SQLite {theirs}");
    p.same("SELECT count(*), sum(length(v)) FROM t");
    p.same("SELECT * FROM vt");
    p.same_by_sqlite("SELECT * FROM sqlite_sequence");
    p.same_by_sqlite("PRAGMA user_version");
    // It goes on working: new rows, and AUTOINCREMENT going on from where it was.
    p.run("INSERT INTO t(k) VALUES ('new')");
    p.same("SELECT id, k FROM t ORDER BY id DESC LIMIT 3");
    p.run("BEGIN");
    p.run("VACUUM");
    p.run("COMMIT");
    p.run("VACUUM main");
    p.finish();
}

#[test]
fn vacuum_in_wal_mode_and_vacuum_into() {
    let p = Pair::new("vacuum-wal");
    p.run("PRAGMA journal_mode = WAL");
    fill(&p);
    p.run("VACUUM");
    p.same("SELECT count(*), sum(length(v)) FROM t");
    let into = temp("vacuum-into");
    let _ = std::fs::remove_file(&into);
    p.db.execute(&format!("VACUUM INTO '{}'", into.display()), &[]).unwrap();
    integrity(&into);
    let c = Connection::open(&into).unwrap();
    let n: i64 = c.query_row("SELECT count(*) FROM t", [], |r| r.get(0)).unwrap();
    let mode: String = c.query_row("PRAGMA journal_mode", [], |r| r.get(0)).unwrap();
    assert_eq!((n, mode.as_str()), (384, "delete"));
    drop(c);
    assert!(p.db.execute(&format!("VACUUM INTO '{}'", into.display()), &[]).is_err(), "the file is there already");
    p.finish();
}

/// A power cut at each write of a VACUUM that shrinks the file: afterwards the file opens with
/// all its rows, as before the VACUUM or after it, and passes integrity_check.
#[test]
fn power_cut_during_vacuum() {
    let base = temp("vacuum-crash-base");
    {
        let db = Database::create(&base).unwrap();
        db.execute("CREATE TABLE t(id INTEGER PRIMARY KEY, k TEXT, v BLOB); CREATE INDEX t_k ON t(k)", &[]).unwrap();
        for i in 0..300 {
            db.execute("INSERT INTO t(k, v) VALUES (?, zeroblob(?))", &[Value::Text(format!("ค่า{i}")), Value::Integer(i * 7 % 900)]).unwrap();
        }
        db.execute("DELETE FROM t WHERE id % 3 <> 0", &[]).unwrap();
    }
    let rows = contents(&base);
    let size = std::fs::metadata(&base).unwrap().len();
    let mut cut_at = 0u64;
    let mut cuts = 0;
    loop {
        let p = temp("vacuum-crash-run");
        std::fs::copy(&base, &p).unwrap();
        let db = Database::open_writable(&p).unwrap();
        phai_sql::testing::crash_after(Some(cut_at));
        let r = db.execute("VACUUM", &[]);
        let crashed = phai_sql::testing::has_crashed();
        phai_sql::testing::crash_after(None);
        drop(db);
        if !crashed {
            r.unwrap();
            assert!(std::fs::metadata(&p).unwrap().len() < size, "VACUUM didn't shrink the file");
            integrity(&p);
            assert_eq!(contents(&p), rows);
            break;
        }
        cuts += 1;
        // The recovery: by phai-sql every other time, else by SQLite.
        if cut_at % 2 == 0 {
            drop(Database::open_writable(&p).unwrap());
        }
        integrity(&p);
        assert_eq!(contents(&p), rows, "cut at write {cut_at}");
        cut_at += 1;
    }
    assert!(cuts > 5, "VACUUM was cut only {cuts} times");
}
