//! SAVEPOINT, RELEASE and ROLLBACK TO (sqlite.org/lang_savepoint.html), against SQLite.

mod common;
use common::Pair;

#[test]
fn savepoints_inside_begin() {
    let p = Pair::new("sp-begin");
    p.run("CREATE TABLE t(id INTEGER PRIMARY KEY, v TEXT); CREATE INDEX t_v ON t(v)");
    p.run("BEGIN");
    p.run("INSERT INTO t VALUES (1, 'a')");
    p.run("SAVEPOINT one");
    p.run("INSERT INTO t VALUES (2, 'b')");
    p.run("SAVEPOINT two");
    p.run("INSERT INTO t VALUES (3, 'c'); UPDATE t SET v = 'A' WHERE id = 1");
    p.same("SELECT * FROM t ORDER BY id");
    p.run("ROLLBACK TO two");
    p.same("SELECT * FROM t ORDER BY id");
    // The savepoint stays: back to it again, after more changes.
    p.run("INSERT INTO t VALUES (4, 'd')");
    p.run("ROLLBACK TRANSACTION TO SAVEPOINT two");
    p.same("SELECT * FROM t ORDER BY id");
    p.run("RELEASE two");
    p.run("ROLLBACK TO two");
    p.run("ROLLBACK TO ONE");
    p.same("SELECT * FROM t ORDER BY id");
    p.run("RELEASE SAVEPOINT one");
    // Releasing inside BEGIN commits nothing: the transaction is still open.
    p.run("BEGIN");
    p.run("COMMIT");
    p.run("COMMIT");
    p.same("SELECT * FROM t ORDER BY id");
    p.finish();
}

#[test]
fn a_savepoint_that_starts_the_transaction() {
    let p = Pair::new("sp-start");
    p.run("CREATE TABLE t(x)");
    p.run("SAVEPOINT a");
    p.run("INSERT INTO t VALUES (1)");
    p.run("SAVEPOINT b");
    p.run("INSERT INTO t VALUES (2)");
    p.run("BEGIN");
    // Releasing an inner one keeps the transaction; the outermost commits it.
    p.run("RELEASE b");
    p.run("INSERT INTO t VALUES (3)");
    p.run("RELEASE a");
    p.run("COMMIT");
    p.run("RELEASE a");
    p.same("SELECT x FROM t ORDER BY x");
    // ROLLBACK undoes a transaction a savepoint began, savepoints and all.
    p.run("SAVEPOINT c");
    p.run("INSERT INTO t VALUES (4)");
    p.run("ROLLBACK");
    p.run("ROLLBACK TO c");
    p.same("SELECT x FROM t ORDER BY x");
    // Names repeat: the newest is the one meant.
    p.run("SAVEPOINT s");
    p.run("INSERT INTO t VALUES (5)");
    p.run("SAVEPOINT s");
    p.run("INSERT INTO t VALUES (6)");
    p.run("ROLLBACK TO s");
    p.run("RELEASE s");
    p.same("SELECT x FROM t ORDER BY x");
    p.run("RELEASE s");
    p.same("SELECT x FROM t ORDER BY x");
    p.finish();
}

#[test]
fn rolling_back_schema_changes_and_big_changes() {
    let p = Pair::new("sp-schema");
    p.run("CREATE TABLE keep(x)");
    p.run("BEGIN");
    p.run("SAVEPOINT s");
    p.run("CREATE TABLE gone(a, b); CREATE INDEX gone_a ON gone(a)");
    p.run("INSERT INTO gone VALUES (1, 'a long enough text to fill pages quickly')");
    for _ in 0..12 {
        // Doubled each time: 4,096 rows, over many pages.
        p.run("INSERT INTO gone SELECT a + (SELECT count(*) FROM gone), b FROM gone");
    }
    p.run("ROLLBACK TO s");
    p.run("INSERT INTO gone VALUES (1, 2)");
    p.run("INSERT INTO keep SELECT 'row ' || 1");
    p.run("SAVEPOINT t");
    p.run("DROP TABLE keep");
    p.run("ROLLBACK TO t");
    p.run("INSERT INTO keep VALUES ('after')");
    p.run("COMMIT");
    p.same("SELECT x FROM keep ORDER BY rowid");
    p.finish();
}

#[test]
fn savepoints_and_deferred_foreign_keys() {
    let p = Pair::new("sp-fk");
    p.run("PRAGMA foreign_keys = ON");
    p.run("CREATE TABLE parent(id INTEGER PRIMARY KEY)");
    p.run("CREATE TABLE child(pid REFERENCES parent DEFERRABLE INITIALLY DEFERRED)");
    p.run("BEGIN");
    p.run("SAVEPOINT s");
    p.run("INSERT INTO child VALUES (1)");
    p.run("ROLLBACK TO s");
    // The violation went with what was rolled back.
    p.run("COMMIT");
    p.run("SAVEPOINT a");
    p.run("INSERT INTO child VALUES (2)");
    p.run("RELEASE a");
    p.run("INSERT INTO parent VALUES (2)");
    p.run("RELEASE a");
    p.same("SELECT pid FROM child");
    p.finish();
}
