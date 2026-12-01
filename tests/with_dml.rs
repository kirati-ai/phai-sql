//! WITH before INSERT, UPDATE and DELETE (parse.y's `cmd ::= with insert / update / delete`):
//! the WITH's names are seen by the statement's own queries and expressions (its SELECT, VALUES,
//! SET, FROM, WHERE, upsert, RETURNING), never by the table changed, its triggers or its foreign
//! keys' actions; and a view never sees the WITH of the query that reads it.

mod common;
use common::Pair;

fn setup(name: &str) -> Pair {
    let p = Pair::new(name);
    p.run("CREATE TABLE t(a INTEGER PRIMARY KEY, b); INSERT INTO t VALUES(1,10),(2,20),(3,30); CREATE TABLE u(x)");
    p
}

#[test]
fn insert() {
    let p = setup("with-insert");
    p.run("WITH c(v) AS (VALUES(1),(2)) INSERT INTO u SELECT v FROM c");
    p.run("WITH RECURSIVE c(v) AS (VALUES(1) UNION ALL SELECT v+1 FROM c WHERE v<5) INSERT INTO u SELECT v*10 FROM c");
    // VALUES with a subquery on the WITH.
    p.run("WITH c(v) AS (SELECT max(x) FROM u) INSERT INTO u VALUES((SELECT v+1 FROM c))");
    // The INSERT's SELECT with a WITH of its own: both seen, the inner one nearer.
    p.run("WITH a AS (SELECT 100 v) INSERT INTO u WITH b AS (SELECT 200 v) SELECT v FROM a UNION ALL SELECT v FROM b");
    p.run("WITH a AS (SELECT 5 v) INSERT INTO u WITH a AS (SELECT 6 v) SELECT v FROM a");
    // The outer WITH's names don't see the inner WITH's.
    p.run("WITH a AS (SELECT * FROM b) INSERT INTO u WITH b AS (SELECT 7 v) SELECT * FROM a");
    p.run("WITH c(v) AS (VALUES(7)) REPLACE INTO t VALUES(1,(SELECT v FROM c))");
    p.run("WITH c(v) AS (VALUES(8)) INSERT OR REPLACE INTO t VALUES(2,(SELECT v FROM c))");
    // A WITH name that is the table's: the rows go into the table, read from the WITH.
    p.run("WITH t(a, b) AS (VALUES(4, 40), (5, 50)) INSERT INTO t SELECT * FROM t");
    p.same("SELECT * FROM u ORDER BY rowid");
    p.same("SELECT * FROM t");
    p.same("WITH c(v) AS (VALUES(9)) INSERT INTO u SELECT v FROM c RETURNING x, (SELECT v + 1 FROM c)");
    p.run("WITH c(v) AS (VALUES(1)) INSERT INTO nope SELECT v FROM c");
    p.run("WITH c(v) AS (VALUES(1)) INSERT INTO u SELECT w FROM c");
    p.run("WITH c(v) AS (VALUES(1)) INSERT INTO u SELECT v, v FROM c");
    p.finish();
}

#[test]
fn update_and_delete() {
    let p = setup("with-update");
    p.run("WITH c(v) AS (VALUES(5)) UPDATE t SET b = (SELECT v FROM c) WHERE a = 1");
    p.run("WITH c(k, v) AS (VALUES(2, 200), (3, 300)) UPDATE t SET b = c.v FROM c WHERE c.k = t.a");
    p.run("WITH c(k) AS (VALUES(3)) UPDATE OR IGNORE t SET b = b + 1 WHERE a IN (SELECT k FROM c)");
    p.same("SELECT * FROM t");
    p.same("WITH c(v) AS (VALUES(1)) UPDATE t SET b = b * 2 WHERE a > (SELECT v FROM c) RETURNING a, b, (SELECT v FROM c)");
    p.run("WITH c(k) AS (VALUES(2)) DELETE FROM t WHERE a IN (SELECT k FROM c)");
    p.same("SELECT * FROM t");
    p.same("WITH c(k) AS (VALUES(3)) DELETE FROM t WHERE a = (SELECT k FROM c) RETURNING *, (SELECT k * 2 FROM c)");
    p.same("SELECT * FROM t");
    p.run("WITH c(k) AS (VALUES(1)) DELETE FROM t WHERE a IN (SELECT nope FROM c)");
    p.finish();
}

#[test]
fn upsert() {
    let p = setup("with-upsert");
    p.run("WITH c(v) AS (VALUES(77)) INSERT INTO t VALUES(1,0) ON CONFLICT(a) DO UPDATE SET b = (SELECT v FROM c)");
    p.run("WITH c(v) AS (VALUES(2)) INSERT INTO t SELECT v, 0 FROM c WHERE true ON CONFLICT DO NOTHING");
    p.same("SELECT * FROM t");
    p.finish();
}

#[test]
fn without_rowid() {
    let p = Pair::new("with-wr");
    p.run("CREATE TABLE w(k TEXT PRIMARY KEY, v) WITHOUT ROWID; INSERT INTO w VALUES('a',1),('b',2),('c',3)");
    p.run("WITH c(k, v) AS (VALUES('a', 10)) UPDATE w SET v = (SELECT v FROM c WHERE c.k = w.k) WHERE k IN (SELECT k FROM c)");
    p.run("WITH c(k) AS (VALUES('b')) DELETE FROM w WHERE k IN (SELECT k FROM c)");
    p.run("WITH c(k, v) AS (VALUES('d', 4)) INSERT INTO w SELECT * FROM c");
    p.same("SELECT * FROM w");
    p.finish();
}

/// A trigger's statements and a foreign key's actions read the schema's tables, never the WITH
/// of the statement that set them off.
#[test]
fn triggers_and_actions_do_not_see_it() {
    let p = setup("with-trigger");
    p.run("CREATE TABLE src(s); INSERT INTO src VALUES(1),(2); CREATE TABLE log(n)");
    p.run("CREATE TRIGGER tr AFTER INSERT ON u BEGIN INSERT INTO log SELECT count(*) FROM src; END");
    // The INSERT reads the WITH's src (three rows); the trigger counts the table's (two).
    p.run("WITH src(s) AS (VALUES(7),(8),(9)) INSERT INTO u SELECT s FROM src");
    p.same("SELECT * FROM u");
    p.same("SELECT * FROM log");
    // A trigger may not have a WITH before its own INSERT.
    p.run("CREATE TRIGGER tr2 AFTER INSERT ON u BEGIN WITH c AS (SELECT 1) INSERT INTO log SELECT * FROM c; END");
    // A trigger's SELECT may have one.
    p.run("CREATE TRIGGER tr3 AFTER DELETE ON u BEGIN INSERT INTO log WITH c(v) AS (SELECT old.x) SELECT v FROM c; END");
    p.run("WITH c(k) AS (VALUES(8)) DELETE FROM u WHERE x IN (SELECT k FROM c)");
    p.same("SELECT * FROM log");

    p.run("PRAGMA foreign_keys = ON");
    p.run("CREATE TABLE parent(id INTEGER PRIMARY KEY); CREATE TABLE child(pid REFERENCES parent(id) ON DELETE CASCADE)");
    p.run("INSERT INTO parent VALUES(1),(2); INSERT INTO child VALUES(1),(1),(2)");
    p.run("WITH child(id) AS (VALUES(1)) DELETE FROM parent WHERE id IN (SELECT id FROM child)");
    p.same("SELECT * FROM parent");
    p.same("SELECT * FROM child");
    p.finish();
}

/// A view's names are the schema's, whatever WITH the query that reads it has.
#[test]
fn views_do_not_see_it() {
    let p = setup("with-view");
    p.run("CREATE VIEW v AS SELECT * FROM t");
    p.same("WITH t(a, b) AS (SELECT 42, 42) SELECT * FROM v");
    p.same("WITH t(a, b) AS (SELECT 42, 42) SELECT * FROM t, v ORDER BY 3");
    p.same("WITH RECURSIVE t(a, b) AS (SELECT 1, 1 UNION ALL SELECT a + 1, (SELECT count(*) FROM v) FROM t WHERE a < 3) SELECT * FROM t");
    p.run("WITH t(a, b) AS (SELECT 9, 9) INSERT INTO u SELECT a FROM v");
    p.same("SELECT * FROM u");
    p.finish();
}

/// What phai-sql refuses clearly here: a WITH name that is the name of the table an UPDATE or
/// DELETE changes (the queries made for it read the table by name inside the WITH).
#[test]
fn refused() {
    let p = setup("with-refused");
    for sql in [
        "WITH t AS (SELECT 2 AS a) DELETE FROM t WHERE a IN (SELECT a FROM t)",
        "WITH t AS (SELECT 2 AS a) UPDATE t SET b = 0 WHERE a IN (SELECT a FROM t)",
        "WITH t(a) AS (VALUES(1)) INSERT INTO t VALUES(1, 0) ON CONFLICT(a) DO UPDATE SET b = (SELECT a FROM t)",
    ] {
        let e = p.db.execute(sql, &[]).unwrap_err();
        assert!(e.to_string().contains("not supported"), "{sql}: {e}");
    }
    p.same("SELECT * FROM t");
}

/// The same statement run again (kept plans), and with parameters.
#[test]
fn again_and_with_parameters() {
    let p = setup("with-again");
    for _ in 0..3 {
        p.run("WITH c(v) AS (VALUES(1),(2)) INSERT INTO u SELECT v FROM c");
        p.run("WITH c(k) AS (VALUES(1)) UPDATE t SET b = b + 1 WHERE a IN (SELECT k FROM c)");
    }
    let sql = "WITH c(v) AS (SELECT ?1) INSERT INTO u SELECT v FROM c";
    p.c.execute(sql, [5]).unwrap();
    p.db.execute(sql, &[phai_sql::Value::Integer(5)]).unwrap();
    p.same("SELECT * FROM u ORDER BY rowid");
    p.same("SELECT * FROM t");
    p.finish();
}
