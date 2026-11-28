//! Writing auto-vacuum files (sqlite.org/pragma.html#pragma_auto_vacuum, fileformat2.html
//! "Pointer Map"), against SQLite: the same rows, integrity_check ok (it checks every pointer-map
//! entry), FULL files packed at each commit, INCREMENTAL ones by incremental_vacuum, SQLite
//! writing on afterwards, and a power cut at each write of a packing commit.

mod common;
use common::{contents, integrity, temp, Pair};
use phai_sql::{Database, Value};
use rusqlite::Connection;

fn pages(path: &std::path::Path) -> (i64, i64) {
    let c = Connection::open(path).unwrap();
    (c.query_row("PRAGMA page_count", [], |r| r.get(0)).unwrap(), c.query_row("PRAGMA freelist_count", [], |r| r.get(0)).unwrap())
}

/// Two copies of an auto-vacuum file SQLite made, one for each.
fn pair(name: &str, mode: &str, page_size: u32) -> Pair {
    let (ours, theirs) = (temp(&format!("{name}-ours")), temp(&format!("{name}-theirs")));
    let c = Connection::open(&theirs).unwrap();
    c.execute_batch(&format!("PRAGMA page_size = {page_size}; PRAGMA auto_vacuum = {mode}; PRAGMA journal_mode = DELETE; CREATE TABLE t(id INTEGER PRIMARY KEY, k TEXT, v BLOB); CREATE INDEX t_k ON t(k);")).unwrap();
    drop(c);
    std::fs::copy(&theirs, &ours).unwrap();
    let c = Connection::open(&theirs).unwrap();
    let db = Database::open_writable(&ours).unwrap();
    Pair { name: name.into(), ours, theirs, c, db }
}

fn fill(p: &Pair) {
    p.run("INSERT INTO t(k, v) VALUES ('ก', zeroblob(3000)), ('ข', x'0102'), ('ค', zeroblob(700))");
    for _ in 0..7 {
        p.run("INSERT INTO t(k, v) SELECT k || id, v FROM t");
    }
}

#[test]
fn full_auto_vacuum() {
    let p = pair("av-full", "FULL", 1024);
    fill(&p);
    integrity(&p.ours);
    let (big, _) = pages(&p.ours);
    p.run("DELETE FROM t WHERE id % 3 <> 0");
    integrity(&p.ours);
    let (after, free) = pages(&p.ours);
    assert_eq!(free, 0, "FULL mode leaves no free page");
    assert!(after < big, "{after} pages after the DELETE, {big} before");
    p.run("UPDATE t SET v = zeroblob(2500) WHERE id % 2 = 0");
    p.run("CREATE TABLE u(a, b); CREATE INDEX u_a ON u(a)");
    p.run("INSERT INTO u SELECT id, k FROM t");
    p.run("DROP INDEX t_k");
    p.run("CREATE UNIQUE INDEX t_kk ON t(k)");
    p.run("DROP TABLE u");
    integrity(&p.ours);
    assert_eq!(pages(&p.ours).1, 0);
    p.same("SELECT count(*), sum(length(v)) FROM t");
    p.same("SELECT k FROM t ORDER BY k LIMIT 20");
    let Pair { ours, .. } = &p;
    let ours = ours.clone();
    p.finish();
    // SQLite writes on, auto-vacuuming the file phai-sql wrote.
    let c = Connection::open(&ours).unwrap();
    c.execute_batch("CREATE TABLE w(x); INSERT INTO w SELECT k FROM t; DELETE FROM t WHERE id % 5 = 0; DROP TABLE w; CREATE INDEX t_v ON t(length(v));").unwrap();
    let ok: String = c.query_row("PRAGMA integrity_check", [], |r| r.get(0)).unwrap();
    assert_eq!(ok, "ok");
}

#[test]
fn incremental_auto_vacuum() {
    let p = pair("av-incr", "INCREMENTAL", 4096);
    fill(&p);
    p.run("DELETE FROM t WHERE id % 4 <> 0");
    integrity(&p.ours);
    let (n0, f0) = pages(&p.ours);
    assert!(f0 > 10, "only {f0} free pages");
    p.run("PRAGMA incremental_vacuum(5)");
    let (n1, f1) = pages(&p.ours);
    integrity(&p.ours);
    assert_eq!((n0 - n1, f0 - f1), (5, 5));
    p.run("PRAGMA incremental_vacuum");
    integrity(&p.ours);
    assert_eq!(pages(&p.ours).1, 0);
    p.same("PRAGMA auto_vacuum");
    p.finish();
}

#[test]
fn a_new_auto_vacuum_file() {
    let path = temp("av-new");
    let _ = std::fs::remove_file(&path);
    let db = Database::create(&path).unwrap();
    db.execute("PRAGMA auto_vacuum = FULL", &[]).unwrap();
    db.execute("CREATE TABLE a(x); CREATE TABLE b(y TEXT UNIQUE); CREATE INDEX a_x ON a(x)", &[]).unwrap();
    for i in 0..300 {
        db.execute("INSERT INTO a VALUES (?); INSERT INTO b VALUES (?)", &[Value::Integer(i), Value::Text(format!("{i:0>200}"))]).unwrap();
    }
    db.execute("DELETE FROM b WHERE rowid % 2 = 0", &[]).unwrap();
    drop(db);
    integrity(&path);
    let c = Connection::open(&path).unwrap();
    let mode: i64 = c.query_row("PRAGMA auto_vacuum", [], |r| r.get(0)).unwrap();
    assert_eq!(mode, 1);
    assert_eq!(pages(&path).1, 0);
}

/// A power cut at each write of a DELETE whose commit packs the file (pages move): afterwards
/// the file holds the rows before or after, and passes integrity_check.
#[test]
fn power_cut_while_packing() {
    let p = pair("av-crash-base", "FULL", 1024);
    fill(&p);
    let base = p.ours.clone();
    drop(p);
    let before = contents(&base);
    let full = temp("av-crash-full");
    std::fs::copy(&base, &full).unwrap();
    Database::open_writable(&full).unwrap().execute("DELETE FROM t WHERE id % 3 <> 0", &[]).unwrap();
    let after = contents(&full);
    let mut cut_at = 0u64;
    let mut cuts = 0;
    loop {
        let f = temp("av-crash-run");
        std::fs::copy(&base, &f).unwrap();
        let db = Database::open_writable(&f).unwrap();
        phai_sql::testing::crash_after(Some(cut_at));
        let r = db.execute("DELETE FROM t WHERE id % 3 <> 0", &[]);
        let crashed = phai_sql::testing::has_crashed();
        phai_sql::testing::crash_after(None);
        drop(db);
        if cut_at % 2 == 0 {
            drop(Database::open_writable(&f).unwrap());
        }
        integrity(&f);
        let got = contents(&f);
        if !crashed {
            r.unwrap();
            assert_eq!(got, after);
            break;
        }
        assert!(got == before || got == after, "cut at write {cut_at}");
        cuts += 1;
        cut_at += 1;
    }
    assert!(cuts > 5);
}
