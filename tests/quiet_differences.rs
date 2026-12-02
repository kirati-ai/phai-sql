//! The differences from SQLite that gave no error (review step 4's list, and what checking it
//! found), each compared with SQLite: an UPDATE's SET worked out from the row as it is when its
//! turn comes; changes() after OR FAIL / OR ROLLBACK and inside trigger bodies; ALTER TABLE ADD
//! COLUMN's rules and its check of the rows; DEFAULT's signs; one 'now' per statement; local time
//! as the C runtime gives it.

mod common;
use common::Pair;

#[test]
fn update_reads_the_row_when_its_turn_comes() {
    let p = Pair::new("quiet-update");
    // A trigger changes a row the UPDATE has still to do.
    p.run("CREATE TABLE t(id INTEGER PRIMARY KEY, v); INSERT INTO t VALUES (1, 10), (2, 20), (3, 30)");
    p.run("CREATE TRIGGER tr AFTER UPDATE ON t WHEN new.id = 1 BEGIN UPDATE t SET v = v + 1000 WHERE id = 3; END");
    p.run("UPDATE t SET v = v + 1");
    p.same("SELECT * FROM t");
    p.run("DROP TRIGGER tr");
    // A BEFORE trigger changing the row itself: its SET wins for the columns it sets.
    p.run("CREATE TRIGGER tb BEFORE UPDATE ON t WHEN new.id = 1 BEGIN UPDATE t SET v = v + 1000 WHERE id IN (1, 3); END");
    p.run("UPDATE t SET v = v + 1");
    p.same("SELECT * FROM t");
    p.run("DROP TRIGGER tb");
    // A trigger deleting a row still to do: it is left out.
    p.run("CREATE TRIGGER td AFTER UPDATE ON t WHEN new.id = 1 BEGIN DELETE FROM t WHERE id = 2; END");
    p.run("UPDATE t SET v = v + 1");
    p.same("SELECT * FROM t");
    p.run("DROP TRIGGER td");
    // A correlated subquery sees the rows already changed; one that reads no column of the row
    // is worked out once.
    p.run("DELETE FROM t; INSERT INTO t VALUES (1, 1), (2, 2), (3, 3)");
    p.run("UPDATE t SET v = (SELECT sum(x.v) FROM t AS x WHERE x.id <= t.id)");
    p.same("SELECT * FROM t");
    p.run("UPDATE t SET v = id + (SELECT max(x.v) FROM t AS x) + (SELECT sum(y.v) FROM t AS y WHERE y.id <= t.id)");
    p.same("SELECT * FROM t");
    p.run("UPDATE t SET v = (SELECT max(x.v) FROM t AS x) + id");
    p.same("SELECT * FROM t");
    p.run("UPDATE t SET v = v + 1 WHERE EXISTS (SELECT 1 FROM t AS x WHERE x.v > t.v)");
    p.same("SELECT * FROM t");
    // OR REPLACE deleting rows on the way.
    p.run("CREATE TABLE r(id INTEGER PRIMARY KEY, k UNIQUE, v); INSERT INTO r VALUES (1, 1, 10), (2, 2, 20), (3, 3, 30)");
    p.run("UPDATE OR REPLACE r SET k = k + 1, v = v + (SELECT count(*) FROM r)");
    p.same("SELECT * FROM r");
    // A WITHOUT ROWID table, a key of two columns.
    p.run("CREATE TABLE w(a, b, v, PRIMARY KEY(b DESC, a)) WITHOUT ROWID; INSERT INTO w VALUES (1, 1, 1), (2, 1, 2), (1, 2, 3)");
    p.run("UPDATE w SET v = v + (SELECT max(x.v) FROM w AS x) + (SELECT sum(y.v) FROM w AS y WHERE y.a <= w.a AND y.b <= w.b)");
    p.same("SELECT * FROM w");
    // UPDATE ... FROM works its SET out with the join, as SQLite does.
    p.run("CREATE TABLE u(id, x); INSERT INTO u VALUES (1, 10), (2, 20), (3, 30)");
    p.run("UPDATE t SET v = u.x + (SELECT sum(z.v) FROM t AS z WHERE z.id <= t.id) FROM u WHERE u.id = t.id");
    p.same("SELECT * FROM t");
    p.finish();
}

#[test]
fn changes_after_fail_and_in_triggers() {
    let p = Pair::new("quiet-changes");
    p.run("CREATE TABLE t(a UNIQUE); INSERT INTO t VALUES (5)");
    // OR FAIL keeps the rows before the one that failed, and they count.
    p.run("INSERT OR FAIL INTO t VALUES (1), (2), (5), (6)");
    p.same("SELECT changes(), total_changes()");
    p.run("UPDATE OR FAIL t SET a = a + 1");
    p.same("SELECT changes(), total_changes()");
    // OR ABORT and OR ROLLBACK undo it: 0.
    p.run("INSERT OR ABORT INTO t VALUES (10), (5)");
    p.same("SELECT changes(), total_changes()");
    p.run("BEGIN; INSERT INTO t VALUES (20)");
    p.run("INSERT OR ROLLBACK INTO t VALUES (21), (5)");
    p.same("SELECT changes(), total_changes()");
    // A constraint's own ON CONFLICT FAIL, and RAISE(FAIL) in an AFTER trigger (its row counts)
    // or a BEFORE one (it doesn't).
    p.run("CREATE TABLE f(a UNIQUE ON CONFLICT FAIL); INSERT INTO f VALUES (5)");
    p.run("INSERT INTO f VALUES (1), (2), (5), (6)");
    p.same("SELECT changes(), total_changes()");
    p.run("CREATE TABLE g(a); CREATE TRIGGER ga AFTER INSERT ON g BEGIN SELECT RAISE(FAIL, 'stop') WHERE new.a = 3; END");
    p.run("INSERT INTO g VALUES (1), (2), (3), (4)");
    p.same("SELECT changes(), total_changes()");
    p.run("CREATE TABLE h(a); CREATE TRIGGER hb BEFORE INSERT ON h BEGIN SELECT RAISE(FAIL, 'stop') WHERE new.a = 3; END");
    p.run("INSERT INTO h VALUES (1), (2), (3), (4)");
    p.same("SELECT changes(), total_changes()");
    // Inside a trigger body: each statement sets it; the caller's value comes back after.
    p.run("CREATE TABLE s(a); CREATE TABLE u(x); CREATE TABLE log(c, tc); INSERT INTO u VALUES (1), (2), (3)");
    p.run("CREATE TRIGGER sl AFTER INSERT ON s BEGIN INSERT INTO log VALUES (changes(), total_changes()); UPDATE u SET x = x + 1; INSERT INTO log VALUES (changes(), total_changes()); DELETE FROM u WHERE x > 3; INSERT INTO log VALUES (changes(), total_changes()); END");
    p.run("DELETE FROM u WHERE x = 99");
    p.run("INSERT INTO s VALUES (1), (2)");
    p.same("SELECT * FROM log");
    p.same("SELECT changes(), total_changes()");
    // A foreign key's cascade firing a trigger.
    p.run("PRAGMA foreign_keys = 1; CREATE TABLE pa(id PRIMARY KEY); CREATE TABLE ch(pid REFERENCES pa ON DELETE CASCADE); CREATE TABLE clog(n)");
    p.run("INSERT INTO pa VALUES (1), (2); INSERT INTO ch VALUES (1), (1), (2)");
    p.run("CREATE TRIGGER cd AFTER DELETE ON ch BEGIN INSERT INTO clog VALUES (changes()); END");
    p.run("DELETE FROM pa");
    p.same("SELECT n, changes(), total_changes() FROM clog");
    p.finish();
}

#[test]
fn add_column() {
    let p = Pair::new("quiet-add-column");
    p.run("PRAGMA foreign_keys = 1; CREATE TABLE pa(x PRIMARY KEY)");
    // On an empty table: what sqlite3ErrorIfNotEmpty refuses only with rows is taken.
    p.run("CREATE TABLE e(a)");
    p.run("ALTER TABLE e ADD COLUMN c NOT NULL");
    p.run("ALTER TABLE e ADD COLUMN d DEFAULT CURRENT_TIMESTAMP");
    p.run("ALTER TABLE e ADD COLUMN f NOT NULL DEFAULT CURRENT_TIMESTAMP");
    p.run("ALTER TABLE e ADD COLUMN g DEFAULT (random())");
    p.run("ALTER TABLE e ADD COLUMN h REFERENCES pa DEFAULT 5");
    p.run("ALTER TABLE e ADD COLUMN i AS (a) STORED");
    p.run("ALTER TABLE e ADD COLUMN j CHECK(j > 0) DEFAULT -1");
    p.same_by_sqlite("SELECT sql FROM sqlite_schema WHERE name = 'e'");
    // With a row: each refused, in SQLite's words and order.
    p.run("CREATE TABLE t(a); INSERT INTO t VALUES (1)");
    for c in [
        "c NOT NULL",
        "c NOT NULL DEFAULT NULL",
        "c NOT NULL DEFAULT (NULL)",
        "c DEFAULT CURRENT_TIMESTAMP",
        "c DEFAULT (1 + 1)",
        "c DEFAULT (abs(-1))",
        "c REFERENCES pa DEFAULT 5",
        "g AS (a) STORED",
        "c PRIMARY KEY",
        "c UNIQUE",
        "a INT",
        "c CHECK(c > 0) DEFAULT -1",
        "c CONSTRAINT x CHECK(c > 0) CONSTRAINT y CHECK(c > 5) DEFAULT -1",
        "c DEFAULT CAST(5 AS TEXT)",
        "c DEFAULT 'a' || 'b'",
        "c INT, d INT",
        "c CHECK((SELECT 1))",
        "c DEFAULT (abc)",
        "c COLLATE nosuch",
        "c AS (nosuch)",
        "c AS (a) DEFAULT 1",
        "c PRIMARY KEY CHECK((SELECT 1))",
    ] {
        p.run(&format!("ALTER TABLE t ADD COLUMN {c}"));
    }
    // And taken.
    for c in [
        "c REFERENCES pa DEFAULT NULL",
        "d CHECK(d > 0) DEFAULT 1",
        "e DEFAULT -'3'",
        "f DEFAULT (- -5)",
        "g DEFAULT +'abc'",
        "h VARCHAR(10) DEFAULT 'x' COLLATE nocase CHECK(h <> '')",
        "i INT GENERATED ALWAYS AS (a + 1)",
        "j CHECK(j > 0) CONSTRAINT k NOT NULL DEFAULT 1",
    ] {
        p.run(&format!("ALTER TABLE t ADD COLUMN {c}"));
    }
    p.same("SELECT * FROM t");
    p.same_by_sqlite("SELECT sql FROM sqlite_schema WHERE name = 't'");
    // A generated NOT NULL column checked against the rows; a CHECK of the table's.
    p.run("CREATE TABLE n(a); INSERT INTO n VALUES (NULL)");
    p.run("ALTER TABLE n ADD COLUMN g AS (a * 2) NOT NULL");
    p.run("ALTER TABLE n ADD COLUMN g AS (a * 2) VIRTUAL NOT NULL CHECK(g > 0)");
    p.run("CREATE TABLE m(a CHECK(a > 0)); INSERT INTO m VALUES (1)");
    p.run("ALTER TABLE m ADD COLUMN c DEFAULT -1");
    p.run("DELETE FROM n; INSERT INTO n VALUES (3); ALTER TABLE n ADD COLUMN g AS (a * 2) NOT NULL");
    p.same("SELECT * FROM n");
    // A STRICT table: the DEFAULT's type.
    p.run("CREATE TABLE s(a INT) STRICT; INSERT INTO s VALUES (1)");
    p.run("ALTER TABLE s ADD COLUMN c INT DEFAULT 'abc'");
    p.run("ALTER TABLE s ADD COLUMN c BLOB DEFAULT 'x'");
    p.run("ALTER TABLE s ADD COLUMN c INT DEFAULT '12'");
    p.run("ALTER TABLE s ADD COLUMN d REAL DEFAULT 3");
    p.run("ALTER TABLE s ADD COLUMN e TEXT DEFAULT 5");
    p.same("SELECT * FROM s");
    p.same("PRAGMA quick_check");
    p.finish();
}

#[test]
fn default_signs() {
    let p = Pair::new("quiet-default");
    p.run("CREATE TABLE t(c DEFAULT -'3', d DEFAULT +'abc', e DEFAULT -'abc', f DEFAULT -x'41', g DEFAULT -NULL, h DEFAULT (-(-'7.5')), i DEFAULT (1+1), j DEFAULT - 5, k DEFAULT -CURRENT_DATE)");
    p.run("INSERT INTO t DEFAULT VALUES");
    p.same("SELECT c, d, e, f, g, h, i, j, typeof(k) FROM t");
    p.run("CREATE TABLE v(c DEFAULT -CURRENT_DATE IS NULL)");
    p.run("CREATE TABLE u(c DEFAULT -abc)");
    p.run("CREATE TABLE u(c DEFAULT +(1))");
    p.finish();
}

#[test]
fn one_now_per_statement() {
    let db = phai_sql::Database::in_memory().unwrap();
    // 200,000 rows read 'now' with milliseconds: one value in one statement.
    let r = db.query("SELECT count(DISTINCT strftime('%f', 'now')), count(DISTINCT julianday('now')) FROM (WITH RECURSIVE n(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM n LIMIT 200000) SELECT x FROM n)", &[]).unwrap();
    assert_eq!(r.rows, vec![vec![phai_sql::Value::Integer(1), phai_sql::Value::Integer(1)]]);
    // A trigger's 'now' is its statement's.
    db.execute("CREATE TABLE t(a, at); CREATE TABLE log(at); CREATE TRIGGER tl AFTER INSERT ON t BEGIN INSERT INTO log VALUES (strftime('%Y-%m-%d %H:%M:%f', 'now')); END", &[]).unwrap();
    db.execute("WITH RECURSIVE n(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM n LIMIT 50000) INSERT INTO t SELECT x, strftime('%Y-%m-%d %H:%M:%f', 'now') FROM n", &[]).unwrap();
    let r = db.query("SELECT count(DISTINCT at), (SELECT count(DISTINCT at) FROM log), (SELECT min(at) FROM log) = min(at) FROM t", &[]).unwrap();
    assert_eq!(r.rows, vec![vec![phai_sql::Value::Integer(1), phai_sql::Value::Integer(1), phai_sql::Value::Integer(1)]]);
}

#[test]
fn local_time() {
    let p = Pair::new("quiet-localtime");
    p.run("CREATE TABLE z(a)");
    for d in ["2026-07-02 10:00:00", "2026-12-02 10:00:00", "1990-07-01 12:00:00", "1960-06-01 23:30:00", "2100-01-01 00:00:00", "1970-01-01 00:00:00", "2038-01-19 03:14:08"] {
        p.same(&format!("SELECT datetime('{d}', 'localtime'), datetime('{d}', 'utc'), strftime('%H %w %j', '{d}', 'localtime')"));
    }
    p.finish();
}
