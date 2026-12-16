//! ATTACH and DETACH, phase 1 of docs/attach.md, against SQLite: files beside main read with
//! `aux.t` and without the name, SQLite's errors for names and the limit of 10, `PRAGMA
//! database_list`, `aux.sqlite_schema`, a read lock held only on the files a transaction read,
//! and changes in an attached file refused clearly (phase 2).

mod common;
use common::{temp, Pair};
use phai_sql::{Database, Value};
use rusqlite::Connection;
use std::path::PathBuf;

/// Two equal files for each side to attach (SQLite's, copied), with a table, an index and rows.
fn aux_files(name: &str, sql: &str) -> (PathBuf, PathBuf) {
    let (theirs, ours) = (temp(&format!("{name}-aux-theirs")), temp(&format!("{name}-aux-ours")));
    let c = Connection::open(&theirs).unwrap();
    c.execute_batch(sql).unwrap();
    drop(c);
    std::fs::copy(&theirs, &ours).unwrap();
    (theirs, ours)
}

/// ATTACHes each side's file as `name` (the paths differ, so each is run on its own).
fn attach(p: &Pair, files: &(PathBuf, PathBuf), name: &str) {
    p.c.execute(&format!("ATTACH ?1 AS {name}"), [files.0.to_str().unwrap()]).unwrap();
    p.db.execute(&format!("ATTACH ?1 AS {name}"), &[Value::Text(files.1.to_str().unwrap().into())]).unwrap();
}

/// The seq and name columns of PRAGMA database_list (the files' paths differ).
fn list_sqlite(c: &Connection) -> Vec<(i64, String)> {
    let mut s = c.prepare("PRAGMA database_list").unwrap();
    s.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().map(Result::unwrap).collect()
}

fn list_ours(db: &Database) -> Vec<(i64, String)> {
    db.query("PRAGMA database_list", &[])
        .unwrap()
        .rows
        .into_iter()
        .map(|r| match (&r[0], &r[1]) {
            (Value::Integer(i), Value::Text(n)) => (*i, n.clone()),
            x => panic!("{x:?}"),
        })
        .collect()
}

#[test]
fn reading_an_attached_file() {
    let p = Pair::new("attach-read");
    p.run("CREATE TABLE t(x)");
    p.run("INSERT INTO t VALUES ('main 1'), ('main 2')");
    p.run("CREATE TABLE shared(k INTEGER PRIMARY KEY, v)");
    p.run("INSERT INTO shared VALUES (1, 'main')");
    let aux = aux_files(
        "attach-read",
        "CREATE TABLE t(x); INSERT INTO t VALUES ('aux 1');
         CREATE TABLE only(id INTEGER PRIMARY KEY, name TEXT, n INT); CREATE INDEX only_name ON only(name);
         INSERT INTO only(name, n) VALUES ('ก', 1), ('ข', 2), ('ค', 3), ('a', 4);
         CREATE TABLE shared(k INTEGER PRIMARY KEY, v); INSERT INTO shared VALUES (1, 'aux'), (2, 'aux two');",
    );
    attach(&p, &aux, "aux");
    assert_eq!(list_sqlite(&p.c), list_ours(&p.db));
    // Named, unnamed (main first, then the attached ones), and main.t beside aux.t.
    p.same("SELECT * FROM t ORDER BY x");
    p.same("SELECT * FROM aux.t");
    p.same("SELECT * FROM main.t ORDER BY x");
    p.same("SELECT name, n FROM only ORDER BY id");
    p.same("SELECT name FROM aux.only WHERE name = 'ข'");
    p.same("SELECT n FROM aux.only WHERE name > 'a' ORDER BY name");
    p.same("SELECT count(*) FROM aux.only INDEXED BY only_name WHERE name >= 'ก'");
    // A join across the files; schema.table.column names.
    p.same("SELECT main.shared.v, aux.shared.v FROM main.shared JOIN aux.shared USING (k)");
    p.same("SELECT aux.only.name, only.n FROM aux.only WHERE aux.only.id = 2");
    p.same("SELECT s.v FROM aux.shared AS s ORDER BY s.k");
    p.same("SELECT (SELECT count(*) FROM aux.only) + (SELECT count(*) FROM t)");
    p.same("SELECT x FROM t UNION ALL SELECT x FROM aux.t ORDER BY 1");
    p.same("SELECT type, name, tbl_name, sql FROM aux.sqlite_master ORDER BY name");
    p.same("SELECT name FROM aux.sqlite_schema WHERE type = 'index'");
    p.same("SELECT name FROM main.sqlite_schema ORDER BY name");
    // Names that point nowhere, as SQLite words them.
    p.run("SELECT * FROM nosuch.t");
    p.run("SELECT nosuch.t.x FROM aux.t");
    p.run("SELECT main.only.name FROM aux.only");
    p.run("SELECT aux.t.x FROM t");
    p.run("DETACH aux");
    p.run("SELECT * FROM aux.t");
    p.run("SELECT * FROM only");
    assert_eq!(list_sqlite(&p.c), list_ours(&p.db));
    p.same("SELECT * FROM t ORDER BY x");
    p.finish();
}

#[test]
fn names_and_the_limit() {
    let p = Pair::new("attach-names");
    p.run("ATTACH ':memory:' AS m1");
    p.run("ATTACH '' AS e");
    p.run("ATTACH ':memory:' AS M1");
    p.run("ATTACH ':memory:' AS main");
    p.run("ATTACH ':memory:' AS temp");
    p.run("ATTACH DATABASE ':memory:' AS 1 + 1");
    p.run("ATTACH ':memory:' AS abs(-3)");
    p.run("ATTACH ':memory:' AS x.y");
    assert_eq!(list_sqlite(&p.c), list_ours(&p.db));
    p.run("DETACH 2");
    p.run("DETACH DATABASE '3'");
    p.run("DETACH nosuch");
    p.run("DETACH main");
    p.run("DETACH temp");
    p.run("DETACH 'null'");
    p.run("ATTACH ':memory:' AS null");
    assert_eq!(list_sqlite(&p.c), list_ours(&p.db));
    p.run("DETACH ''");
    // Ten at most (SQLITE_LIMIT_ATTACHED).
    for i in 0..11 {
        p.run(&format!("ATTACH ':memory:' AS a{i}"));
    }
    assert_eq!(list_sqlite(&p.c), list_ours(&p.db));
    // A TEMP table makes the temporary database, which database_list shows from then on.
    p.run("CREATE TEMP TABLE tt(x)");
    assert_eq!(list_sqlite(&p.c), list_ours(&p.db));
    p.run("DETACH a3");
    p.run("DETACH m1");
    assert_eq!(list_sqlite(&p.c), list_ours(&p.db));
    p.run("ATTACH ':memory:' AS again");
    assert_eq!(list_sqlite(&p.c), list_ours(&p.db));
    p.finish();
}

#[test]
fn a_file_that_cannot_be_opened() {
    let db = Database::open_writable(&temp("attach-unable")).or_else(|_| Database::create(&temp("attach-unable"))).unwrap();
    let c = Connection::open_in_memory().unwrap();
    let bad = std::env::temp_dir().join("phai-sql-no-such-folder").join("x").join("f.db");
    let sql = format!("ATTACH '{}' AS f", bad.display());
    let theirs = c.execute_batch(&sql).unwrap_err().to_string();
    let ours = db.execute(&sql, &[]).unwrap_err().to_string();
    assert!(theirs.contains("unable to open database"), "{theirs}");
    assert!(ours.contains(&format!("unable to open database: {}", bad.display())), "{ours}");
}

/// A transaction holds a read on each attached file it read, until it ends: DETACH says it is
/// locked. A file the transaction did not read can go.
#[test]
fn detach_inside_a_transaction() {
    let p = Pair::new("attach-txn");
    p.run("CREATE TABLE t(x)");
    let aux = aux_files("attach-txn", "CREATE TABLE a(y); INSERT INTO a VALUES (1);");
    attach(&p, &aux, "aux");
    attach(&p, &aux_files("attach-txn2", "CREATE TABLE b(z);"), "aux2");
    p.run("BEGIN");
    p.same("SELECT * FROM t");
    p.run("DETACH aux2");
    p.same("SELECT * FROM aux.a");
    p.run("DETACH aux");
    p.run("COMMIT");
    p.run("DETACH aux");
    assert_eq!(list_sqlite(&p.c), list_ours(&p.db));
    p.finish();
}

/// Phase 1 reads only: a change in an attached file is refused before anything is done, with a
/// clear word, and main's file is not touched.
#[test]
fn changes_in_an_attached_file_are_refused() {
    let p = Pair::new("attach-write");
    p.run("CREATE TABLE t(x)");
    p.run("INSERT INTO t VALUES (1)");
    let aux = aux_files("attach-write", "CREATE TABLE a(y); CREATE INDEX a_y ON a(y); CREATE VIEW av AS SELECT * FROM a; INSERT INTO a VALUES (1);");
    p.db.execute("ATTACH ?1 AS aux", &[Value::Text(aux.1.to_str().unwrap().into())]).unwrap();
    for sql in [
        "INSERT INTO aux.a VALUES (2)",
        "INSERT INTO a VALUES (2)",
        "UPDATE a SET y = 3",
        "DELETE FROM aux.a",
        "CREATE TABLE aux.n(z)",
        "CREATE INDEX aux.i ON a(y)",
        "CREATE INDEX i2 ON a(y)",
        "DROP TABLE aux.a",
        "DROP TABLE a",
        "DROP INDEX a_y",
        "DROP VIEW av",
        "ALTER TABLE a ADD COLUMN q",
        "SELECT * FROM av",
        "SELECT * FROM aux.av",
    ] {
        let e = p.db.execute(sql, &[]).unwrap_err().to_string();
        assert!(e.contains("attached database") && e.contains("later stage"), "{sql}: {e}");
    }
    // Reading still works, and the attached file is as it was.
    let r = p.db.query("SELECT count(*) FROM aux.a", &[]).unwrap();
    assert_eq!(r.rows[0][0], Value::Integer(1));
    p.db.execute("DETACH aux", &[]).unwrap();
    common::integrity(&aux.1);
    assert_eq!(common::contents(&aux.0), common::contents(&aux.1));
    p.finish();
}

/// Writes naming a database that isn't attached: SQLite's words for each statement.
#[test]
fn writes_to_an_unknown_database() {
    let p = Pair::new("attach-unknown");
    p.run("CREATE TABLE t(x)");
    for sql in [
        "CREATE TABLE nosuch.t(x)",
        "CREATE INDEX nosuch.i ON t(x)",
        "CREATE VIEW nosuch.v AS SELECT 1",
        "CREATE TABLE nosuch.t2 AS SELECT 1",
        "CREATE TRIGGER nosuch.tr AFTER INSERT ON t BEGIN SELECT 1; END",
        "DROP TABLE nosuch.t",
        "DROP TABLE IF EXISTS nosuch.t",
        "DROP INDEX nosuch.i",
        "DROP VIEW nosuch.v",
        "INSERT INTO nosuch.t VALUES (1)",
        "UPDATE nosuch.t SET x = 1",
        "DELETE FROM nosuch.t",
        "ALTER TABLE nosuch.t ADD COLUMN y",
        "ALTER TABLE nosuch.t RENAME TO u",
    ] {
        p.run(sql);
    }
    p.finish();
}

/// A DETACH while a statement still reads the file frees nothing it reads; the file is closed
/// once the last reader lets it go, however often files come and go.
#[test]
fn attach_and_detach_many_times() {
    let p = temp("attach-many");
    let db = Database::create(&p).unwrap();
    let aux = aux_files("attach-many", "CREATE TABLE a(y); INSERT INTO a VALUES (7);");
    for i in 0..300 {
        db.execute("ATTACH ?1 AS aux", &[Value::Text(aux.1.to_str().unwrap().into())]).unwrap();
        let r = db.query("SELECT y FROM a", &[]).unwrap();
        assert_eq!(r.rows[0][0], Value::Integer(7), "round {i}");
        db.execute("DETACH aux", &[]).unwrap();
    }
    // The file is free afterwards: another connection can write it.
    let other = Database::open_writable(&aux.1).unwrap();
    other.execute("INSERT INTO a VALUES (8)", &[]).unwrap();
}

/// What another program does to an attached file shows in the next statement: its rows, and a
/// schema it changed (a table dropped and made again elsewhere in the file), with no plan kept
/// from before. The file in WAL mode, and attached twice under two names.
#[test]
fn another_program_changes_the_attached_file() {
    let main = temp("attach-other");
    let db = Database::create(&main).unwrap();
    let aux = aux_files("attach-other", "PRAGMA journal_mode = WAL; CREATE TABLE a(y); INSERT INTO a VALUES (1);");
    let file = Value::Text(aux.1.to_str().unwrap().into());
    db.execute("ATTACH ?1 AS aux", std::slice::from_ref(&file)).unwrap();
    db.execute("ATTACH ?1 AS again", std::slice::from_ref(&file)).unwrap();
    let count = |sql: &str| match db.query(sql, &[]).unwrap().rows[0][0] {
        Value::Integer(n) => n,
        ref v => panic!("{v:?}"),
    };
    assert_eq!(count("SELECT count(*) FROM aux.a"), 1);
    let other = Connection::open(&aux.1).unwrap();
    other.execute_batch("INSERT INTO a VALUES (2), (3);").unwrap();
    assert_eq!(count("SELECT count(*) FROM aux.a"), 3);
    assert_eq!(count("SELECT count(*) FROM again.a"), 3);
    other.execute_batch("CREATE TABLE filler(z); INSERT INTO filler VALUES (zeroblob(9000)); DROP TABLE a; CREATE TABLE a(y, w); INSERT INTO a VALUES (10, 20);").unwrap();
    assert_eq!(count("SELECT count(*) FROM aux.a"), 1);
    assert_eq!(count("SELECT sum(w) FROM a"), 20);
    drop(other);
    db.execute("DETACH aux", &[]).unwrap();
    db.execute("DETACH again", &[]).unwrap();
    common::integrity(&aux.1);
}
