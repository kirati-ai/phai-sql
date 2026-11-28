//! PRAGMA journal_mode TRUNCATE, PERSIST, MEMORY and OFF (sqlite.org/pragma.html#pragma_journal_mode),
//! against SQLite: what each leaves beside the file, that SQLite and phai-sql read each other's
//! files in each mode, and that a power cut at any write of a TRUNCATE or PERSIST commit leaves
//! the file as it was before or after.

mod common;
use common::{contents, integrity, temp, Pair};
use phai_sql::{Database, Value};
use rusqlite::Connection;
use std::path::{Path, PathBuf};

fn journal_of(p: &Path) -> PathBuf {
    PathBuf::from(format!("{}-journal", p.display()))
}

/// What is beside the file: no journal, an empty one, or one whose header is zeroed.
fn beside(p: &Path) -> &'static str {
    match std::fs::read(journal_of(p)) {
        Err(_) => "none",
        Ok(b) if b.is_empty() => "empty",
        Ok(b) if b.len() >= 28 && b[..28].iter().all(|&x| x == 0) => "zeroed header",
        Ok(_) => "a journal",
    }
}

#[test]
fn each_mode_against_sqlite() {
    for mode in ["delete", "truncate", "persist", "memory", "off"] {
        let p = Pair::new(&format!("jm-{mode}"));
        p.same(&format!("PRAGMA journal_mode = {mode}"));
        p.same("PRAGMA journal_mode");
        p.run("CREATE TABLE t(id INTEGER PRIMARY KEY, v TEXT)");
        for i in 0..50 {
            p.run(&format!("INSERT INTO t(v) VALUES ('{i}')"));
        }
        p.run("BEGIN");
        p.run("UPDATE t SET v = v || '!'");
        p.run("ROLLBACK");
        p.run("BEGIN");
        p.run("DELETE FROM t WHERE id % 2 = 0");
        p.run("COMMIT");
        p.same("SELECT count(*), group_concat(v) FROM t");
        assert_eq!(beside(&p.theirs), beside(&p.ours), "{mode}: what is left beside the file");
        p.finish();
    }
}

#[test]
fn switching_modes() {
    let p = Pair::new("jm-switch");
    p.run("CREATE TABLE t(x)");
    for mode in ["persist", "truncate", "delete", "wal", "persist", "nonsense", "memory", "delete"] {
        p.same(&format!("PRAGMA journal_mode = {mode}"));
        p.run("INSERT INTO t VALUES (1)");
        assert_eq!(beside(&p.theirs), beside(&p.ours), "after {mode}");
    }
    p.run("BEGIN");
    p.run("INSERT INTO t VALUES (2)");
    p.same("PRAGMA journal_mode = truncate");
    p.same("PRAGMA journal_mode = memory");
    p.same("PRAGMA journal_mode = wal");
    p.run("COMMIT");
    p.same("SELECT count(*) FROM t");
    p.finish();
}

/// A file SQLite left in PERSIST and TRUNCATE mode opens, reads and writes here; and the other
/// way round.
#[test]
fn files_left_by_the_other() {
    for mode in ["persist", "truncate"] {
        let path = temp(&format!("jm-left-{mode}"));
        {
            let c = Connection::open(&path).unwrap();
            c.execute_batch(&format!("PRAGMA journal_mode = {mode}; CREATE TABLE t(x); INSERT INTO t VALUES (1), (2);")).unwrap();
        }
        assert_ne!(beside(&path), "none", "SQLite left a journal in {mode} mode");
        let db = Database::open_writable(&path).unwrap();
        assert_eq!(db.query("SELECT count(*) FROM t", &[]).unwrap().rows[0][0], Value::Integer(2));
        db.execute(&format!("PRAGMA journal_mode = {mode}"), &[]).unwrap();
        db.execute("INSERT INTO t VALUES (3)", &[]).unwrap();
        drop(db);
        let c = Connection::open(&path).unwrap();
        let n: i64 = c.query_row("SELECT count(*) FROM t", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 3);
        drop(c);
        integrity(&path);
    }
}

/// A power cut at each write of a commit in TRUNCATE and PERSIST mode: afterwards (rolled back by
/// phai-sql or by SQLite) the file holds the rows from before the commit or after it.
#[test]
fn power_cut_in_each_mode() {
    for mode in ["truncate", "persist"] {
        let base = temp(&format!("jm-crash-base-{mode}"));
        {
            let db = Database::create(&base).unwrap();
            db.execute("CREATE TABLE t(id INTEGER PRIMARY KEY, v BLOB); CREATE INDEX tv ON t(v)", &[]).unwrap();
            for i in 0..200 {
                db.execute("INSERT INTO t(v) VALUES (randomblob(?))", &[Value::Integer(i * 13 % 700)]).unwrap();
            }
        }
        let before = contents(&base);
        let mut after = None;
        let mut cut_at = 0u64;
        let mut cuts = 0;
        loop {
            let p = temp(&format!("jm-crash-run-{mode}"));
            let _ = std::fs::remove_file(journal_of(&p));
            std::fs::copy(&base, &p).unwrap();
            let db = Database::open_writable(&p).unwrap();
            db.execute(&format!("PRAGMA journal_mode = {mode}"), &[]).unwrap();
            // One commit first, so that a journal is already there (as the mode keeps it).
            db.execute("UPDATE t SET v = v WHERE id = 1", &[]).unwrap();
            phai_sql::testing::crash_after(Some(cut_at));
            let r = db.execute("UPDATE t SET v = randomblob(300) WHERE id % 3 = 0", &[]);
            let crashed = phai_sql::testing::has_crashed();
            phai_sql::testing::crash_after(None);
            drop(db);
            if !crashed {
                r.unwrap();
                integrity(&p);
                break;
            }
            cuts += 1;
            if cut_at % 2 == 0 {
                drop(Database::open_writable(&p).unwrap());
            }
            integrity(&p);
            let now = contents(&p);
            if now != before {
                // After the commit: the same for every cut that kept it.
                let a = after.get_or_insert_with(|| now.clone());
                assert_eq!(&now, a, "{mode}: cut at write {cut_at}");
            }
            cut_at += 1;
        }
        assert!(cuts > 5, "{mode}: cut only {cuts} times");
    }
}
