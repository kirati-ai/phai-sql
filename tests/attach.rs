//! ATTACH and DETACH, phase 1 of docs/attach.md, against SQLite: files beside main read with
//! `aux.t` and without the name, SQLite's errors for names and the limit of 10, `PRAGMA
//! database_list`, `aux.sqlite_schema`, a read lock held only on the files a transaction read;
//! phase 2: an attached file's tables and indexes changed, in transactions, and what is left to
//! later stages refused clearly.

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
    attach(&p, &aux_files("attach-txn-b", "CREATE TABLE b(z);"), "aux2");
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
/// Phase 2: an attached file's tables and indexes changed as SQLite changes them, qualified and
/// not, beside a main table of the same name; the files equal SQLite's afterwards.
#[test]
fn writing_an_attached_file() {
    let p = Pair::new("attach-write");
    p.run("CREATE TABLE t(x)");
    p.run("INSERT INTO t VALUES (1), (2), (3)");
    let aux = aux_files("attach-write", "CREATE TABLE a(y); CREATE INDEX a_y ON a(y); CREATE TABLE t(x, note); INSERT INTO a VALUES (1);");
    attach(&p, &aux, "aux");
    for sql in [
        "INSERT INTO aux.a VALUES (2)",
        "INSERT INTO a VALUES (3), (4)",
        "UPDATE a SET y = y * 10 WHERE y > 2",
        "DELETE FROM aux.a WHERE y = 2",
        // aux.t beside main.t: each written only where it is named.
        "INSERT INTO aux.t SELECT x, 'from main' FROM main.t",
        "INSERT INTO aux.t SELECT x + 10, 'unqualified' FROM t",
        "UPDATE aux.t SET note = 'changed' WHERE x = 2",
        "DELETE FROM aux.t WHERE x = 3",
        "INSERT INTO t VALUES (4)",
        "CREATE TABLE aux.n(id INTEGER PRIMARY KEY AUTOINCREMENT, z TEXT UNIQUE)",
        "INSERT INTO n(z) VALUES ('a'), ('b')",
        "INSERT INTO aux.n(z) VALUES ('a')",
        "INSERT OR IGNORE INTO aux.n(z) VALUES ('a'), ('c')",
        "INSERT OR REPLACE INTO aux.n(id, z) VALUES (1, 'b')",
        "CREATE INDEX aux.n_z2 ON n(z, id)",
        "CREATE UNIQUE INDEX aux.t_x ON t(x)",
        "INSERT INTO aux.t VALUES (1, 'twice')",
        "DROP INDEX aux.n_z2",
        "CREATE TABLE aux.w(k TEXT PRIMARY KEY, v) WITHOUT ROWID",
        "INSERT INTO aux.w VALUES ('k1', 1), ('k2', 2)",
        "UPDATE aux.w SET v = v + 1",
        "CREATE TABLE aux.big AS WITH RECURSIVE s(v) AS (SELECT 1 UNION ALL SELECT v + 1 FROM s WHERE v < 3000) SELECT v, printf('%0500d', v) AS pad FROM s",
        "DELETE FROM aux.big WHERE v % 3 = 0",
        "CREATE TABLE aux.gone(q)",
        "DROP TABLE aux.gone",
        "DROP TABLE IF EXISTS aux.gone",
        "DROP TABLE aux.gone",
        "DROP INDEX aux.nosuch",
        "INSERT INTO aux.nosuch VALUES (1)",
    ] {
        p.run(sql);
    }
    for sql in ["SELECT * FROM aux.a ORDER BY y", "SELECT * FROM aux.t ORDER BY x", "SELECT * FROM main.t ORDER BY x", "SELECT * FROM aux.n ORDER BY id", "SELECT * FROM aux.sqlite_sequence", "SELECT * FROM aux.w", "SELECT count(*), sum(v) FROM aux.big", "SELECT type, name, tbl_name, sql FROM aux.sqlite_schema ORDER BY name"] {
        p.same(sql);
    }
    p.run("DETACH aux");
    common::integrity(&aux.1);
    assert_eq!(common::contents(&aux.0), common::contents(&aux.1));
    p.finish();
}

/// ALTER TABLE, REINDEX and ANALYZE in an attached file, beside main tables of the same names.
#[test]
fn altering_an_attached_file() {
    let p = Pair::new("attach-alter");
    p.run("CREATE TABLE t(x, y)");
    p.run("CREATE INDEX t_x ON t(x)");
    p.run("INSERT INTO t VALUES (1, 2)");
    let aux = aux_files("attach-alter", "CREATE TABLE t(x, y, z); CREATE INDEX t_y ON t(y); CREATE TABLE u(k INTEGER PRIMARY KEY AUTOINCREMENT, v); INSERT INTO t VALUES (1, 2, 3), (4, 5, 6); INSERT INTO u(v) VALUES ('a');");
    attach(&p, &aux, "aux");
    for sql in [
        "ALTER TABLE aux.t ADD COLUMN w DEFAULT 9",
        "ALTER TABLE aux.t RENAME COLUMN y TO yy",
        "ALTER TABLE aux.t DROP COLUMN z",
        "ALTER TABLE aux.t RENAME TO t2",
        "ALTER TABLE aux.u RENAME TO u2",
        "INSERT INTO aux.u2(v) VALUES ('b')",
        "ALTER TABLE aux.nosuch ADD COLUMN q",
        "ALTER TABLE aux.t2 RENAME TO u2",
        "REINDEX aux.t_y",
        "REINDEX aux",
        "REINDEX t_x",
        "ANALYZE main",
    ] {
        p.run(sql);
    }
    for sql in ["SELECT * FROM aux.t2 ORDER BY x", "SELECT * FROM main.t", "SELECT * FROM aux.u2", "SELECT * FROM aux.sqlite_sequence", "SELECT type, name, tbl_name, sql FROM aux.sqlite_schema ORDER BY name", "SELECT type, name, tbl_name, sql FROM main.sqlite_schema ORDER BY name", "SELECT * FROM main.sqlite_stat1 ORDER BY tbl, idx"] {
        p.same(sql);
    }
    p.run("DETACH aux");
    common::integrity(&aux.1);
    assert_eq!(common::contents(&aux.0), common::contents(&aux.1));
    p.finish();
}

/// `PRAGMA aux.x`: the pragmas that read a file, asked of the attached one (and of temp), with
/// SQLite's words for a database that isn't there; integrity_check of every database.
#[test]
fn pragmas_of_an_attached_file() {
    let p = Pair::new("attach-pragma");
    p.run("CREATE TABLE t(x)");
    p.run("CREATE TEMP TABLE tt(q)");
    let aux = aux_files("attach-pragma", "PRAGMA user_version = 7; PRAGMA application_id = 99; CREATE TABLE a(y INTEGER PRIMARY KEY, z TEXT NOT NULL DEFAULT 'd'); CREATE UNIQUE INDEX a_z ON a(z); CREATE TABLE c(k REFERENCES a(y)); INSERT INTO a VALUES (1, 'x');");
    attach(&p, &aux, "aux");
    for sql in [
        "PRAGMA aux.table_info(a)",
        "PRAGMA aux.table_xinfo(a)",
        "PRAGMA aux.index_list(a)",
        "PRAGMA aux.index_info(a_z)",
        "PRAGMA aux.index_xinfo(a_z)",
        "PRAGMA aux.foreign_key_list(c)",
        "PRAGMA aux.page_count",
        "PRAGMA aux.page_size",
        "PRAGMA aux.user_version",
        "PRAGMA aux.application_id",
        "PRAGMA aux.schema_version",
        "PRAGMA aux.freelist_count",
        "PRAGMA aux.journal_mode",
        "PRAGMA aux.integrity_check",
        "PRAGMA aux.quick_check",
        "PRAGMA aux.table_list",
        "PRAGMA aux.table_info(t)",
        "PRAGMA main.table_info(t)",
        "PRAGMA temp.table_info(tt)",
        "PRAGMA table_info(a)",
        "PRAGMA integrity_check",
        "PRAGMA quick_check",
        "PRAGMA table_list",
        "PRAGMA main.table_list",
        "PRAGMA temp.table_list",
    ] {
        p.same(sql);
    }
    p.run("PRAGMA nosuch.user_version");
    p.run("PRAGMA nosuch.table_info(a)");
    let e = p.db.execute("PRAGMA aux.user_version = 8", &[]).unwrap_err().to_string();
    assert!(e.contains("later stage"), "{e}");
    p.run("DETACH aux");
    p.finish();
}

/// `main.t` in a change means main's table even when a TEMP `t` hides it, and `temp.t` the TEMP
/// one only (SQLite's words when there is none).
#[test]
fn main_and_temp_named_in_changes() {
    let p = Pair::new("attach-main-temp");
    for sql in [
        "CREATE TABLE t(x)",
        "CREATE INDEX t_x ON t(x)",
        "INSERT INTO t VALUES (1)",
        "INSERT INTO temp.t VALUES (1)",
        "UPDATE temp.t SET x = 2",
        "DELETE FROM temp.t",
        "DROP TABLE temp.t",
        "CREATE TEMP TABLE t(y, z)",
        "INSERT INTO main.t VALUES (2)",
        "INSERT INTO t VALUES (3, 3)",
        "INSERT INTO temp.t VALUES (4, 4)",
        "UPDATE main.t SET x = x * 10",
        "DELETE FROM main.t WHERE x = 10",
        "INSERT INTO main.t SELECT y FROM temp.t",
        "ALTER TABLE main.t ADD COLUMN w DEFAULT 'w'",
        "DROP INDEX main.t_x",
        "DROP INDEX temp.t_x",
        "DROP TABLE main.t",
        "DROP TABLE main.t",
        "INSERT INTO main.t VALUES (1)",
        "CREATE TABLE t(x)",
        "INSERT INTO main.t VALUES (5)",
        "DROP TABLE temp.t",
        "INSERT INTO main.t VALUES (6)",
        "INSERT INTO t VALUES (7)",
    ] {
        p.run(sql);
    }
    p.same("SELECT * FROM main.t ORDER BY x");
    p.finish();
}

/// Views of an attached file: read with and without its name, their names found in their own
/// file only (a main or TEMP table of the same name never), made and dropped there; a view of a
/// file may not name another database's objects; a main view reads main's table beside a TEMP one.
#[test]
fn views_of_an_attached_file() {
    let p = Pair::new("attach-views");
    let aux = aux_files("attach-views", "CREATE TABLE a(y); CREATE TABLE t(x); INSERT INTO a VALUES (1), (2); INSERT INTO t VALUES ('aux t'); CREATE VIEW av AS SELECT y * 10 AS w FROM a; CREATE VIEW tv AS SELECT x FROM t; CREATE VIEW nested AS SELECT w + 1 AS n FROM av WHERE w IN (SELECT y * 10 FROM a); CREATE VIEW broken AS SELECT * FROM nosuch;");
    for sql in [
        "CREATE TABLE t(x)",
        "INSERT INTO t VALUES ('main t')",
        "CREATE VIEW mv AS SELECT x FROM t",
        "CREATE TEMP TABLE t(x)",
        "INSERT INTO temp.t VALUES ('temp t')",
        "CREATE TEMP VIEW tmv AS SELECT x FROM t",
    ] {
        p.run(sql);
    }
    attach(&p, &aux, "aux");
    for sql in [
        "CREATE VIEW aux.v2 AS SELECT count(*) AS c FROM a",
        "CREATE VIEW aux.v3 AS SELECT * FROM t JOIN a ON 1",
        "CREATE VIEW aux.bad AS SELECT * FROM main.t",
        "CREATE VIEW aux.bad AS SELECT * FROM a WHERE y IN (SELECT x FROM temp.t)",
        "CREATE VIEW bad2 AS SELECT * FROM aux.a",
        "CREATE TEMP VIEW tv2 AS SELECT * FROM aux.a JOIN main.t ON 1",
        "CREATE VIEW aux.av AS SELECT 1",
        "CREATE VIEW IF NOT EXISTS aux.av AS SELECT 1",
        "CREATE VIEW aux.gone AS SELECT 1",
        "DROP VIEW aux.gone",
        "DROP VIEW IF EXISTS aux.gone",
        "DROP VIEW aux.gone",
        "INSERT INTO a VALUES (3)",
    ] {
        p.run(sql);
    }
    for sql in [
        "SELECT * FROM aux.av ORDER BY w",
        "SELECT * FROM av ORDER BY w",
        "SELECT * FROM aux.tv",
        "SELECT * FROM aux.nested ORDER BY n",
        "SELECT * FROM aux.v2",
        "SELECT * FROM aux.v3 ORDER BY y",
        "SELECT * FROM tv2 ORDER BY y",
        "SELECT * FROM mv",
        "SELECT * FROM main.mv",
        "SELECT * FROM tmv",
        "SELECT name, sql FROM aux.sqlite_schema WHERE type = 'view' ORDER BY name",
        "PRAGMA aux.table_list",
    ] {
        p.same(sql);
    }
    p.run("SELECT * FROM aux.broken");
    p.run("DETACH aux");
    common::integrity(&aux.1);
    assert_eq!(common::contents(&aux.0), common::contents(&aux.1));
    p.finish();
}

/// Triggers of an attached file: made and dropped there, fired by its writes, their statements
/// finding names in their own file only (never main's or TEMP's table of the same name); one may
/// not name another database's objects; a main trigger writes main's table beside a TEMP one;
/// INSTEAD OF triggers on an attached file's view.
#[test]
fn triggers_of_an_attached_file() {
    let p = Pair::new("attach-triggers");
    let aux = aux_files("attach-triggers", "CREATE TABLE a(y); CREATE TABLE log(m); CREATE TABLE t(x); CREATE TRIGGER a_ins AFTER INSERT ON a BEGIN INSERT INTO log VALUES ('aux ins ' || new.y); INSERT INTO t VALUES (new.y); END; CREATE VIEW av AS SELECT y FROM a;");
    for sql in [
        "CREATE TABLE t(x)",
        "CREATE TABLE log(m)",
        "CREATE TABLE src(s)",
        "INSERT INTO src VALUES (100), (200)",
        "CREATE TRIGGER m_ins AFTER INSERT ON src BEGIN INSERT INTO t VALUES (new.s); END",
        "CREATE TEMP TABLE t(x)",
    ] {
        p.run(sql);
    }
    attach(&p, &aux, "aux");
    for sql in [
        "INSERT INTO aux.a VALUES (1)",
        "INSERT INTO a VALUES (2)",
        "INSERT INTO aux.a SELECT s FROM src",
        "CREATE TRIGGER aux.a_upd BEFORE UPDATE OF y ON a WHEN new.y > 10 BEGIN INSERT INTO log VALUES ('upd ' || old.y || '>' || new.y); END",
        "UPDATE aux.a SET y = y + 10",
        "CREATE TRIGGER aux.a_del AFTER DELETE ON a BEGIN DELETE FROM t WHERE x = old.y; INSERT INTO log SELECT 'left ' || count(*) FROM t; END",
        "DELETE FROM aux.a WHERE y = 12",
        "CREATE TRIGGER aux.bad AFTER INSERT ON a BEGIN INSERT INTO main.log VALUES (1); END",
        "CREATE TRIGGER aux.bad AFTER INSERT ON a BEGIN INSERT INTO log SELECT x FROM main.t; END",
        "CREATE TRIGGER aux.bad AFTER INSERT ON a WHEN (SELECT count(*) FROM temp.t) BEGIN SELECT 1; END",
        "CREATE TRIGGER aux.bad AFTER INSERT ON main.src BEGIN SELECT 1; END",
        "CREATE TRIGGER aux.bad AFTER INSERT ON src BEGIN SELECT 1; END",
        "CREATE TRIGGER bad2 AFTER INSERT ON a BEGIN SELECT 1; END",
        "CREATE TRIGGER aux.a_ins AFTER INSERT ON a BEGIN SELECT 1; END",
        "CREATE TRIGGER IF NOT EXISTS aux.a_ins AFTER INSERT ON a BEGIN SELECT 1; END",
        "CREATE TRIGGER aux.av_ins INSTEAD OF INSERT ON av BEGIN INSERT INTO a VALUES (new.y * 1000); END",
        "INSERT INTO aux.av VALUES (5)",
        "INSERT INTO av VALUES (6)",
        "UPDATE aux.av SET y = 0",
        "DROP TRIGGER aux.a_upd",
        "DROP TRIGGER IF EXISTS aux.a_upd",
        "DROP TRIGGER aux.a_upd",
        "UPDATE aux.a SET y = y + 1",
        "INSERT INTO src VALUES (300)",
    ] {
        p.run(sql);
    }
    for sql in [
        "SELECT * FROM aux.a ORDER BY y",
        "SELECT * FROM aux.log ORDER BY rowid",
        "SELECT * FROM aux.t ORDER BY x",
        "SELECT * FROM main.t ORDER BY x",
        "SELECT * FROM temp.t ORDER BY x",
        "SELECT * FROM main.log",
        "SELECT name, tbl_name, sql FROM aux.sqlite_schema WHERE type = 'trigger' ORDER BY name",
    ] {
        p.same(sql);
    }
    p.run("DETACH aux");
    common::integrity(&aux.1);
    assert_eq!(common::contents(&aux.0), common::contents(&aux.1));
    p.finish();
}

/// Main's triggers fire on main's table and the TEMP ones on the TEMP table of the same name; a
/// main trigger's statements and a main view find main's tables, not the TEMP ones beside them.
#[test]
fn main_and_temp_tables_of_one_name() {
    let p = Pair::new("attach-same-name");
    for sql in [
        "CREATE TABLE t(x)",
        "CREATE TABLE log(m)",
        "CREATE TABLE other(o)",
        "CREATE TRIGGER main_t AFTER INSERT ON t BEGIN INSERT INTO log VALUES ('main t ' || new.x); END",
        "CREATE TRIGGER main_o AFTER INSERT ON other BEGIN INSERT INTO log VALUES ('other ' || new.o); INSERT INTO t VALUES (new.o * 10); END",
        "CREATE VIEW mv AS SELECT count(*) AS c FROM t",
        "CREATE TEMP TABLE t(x)",
        "CREATE TEMP TABLE log(m)",
        "CREATE TEMP TRIGGER temp_t AFTER INSERT ON t BEGIN INSERT INTO log VALUES ('temp t ' || new.x); END",
        "INSERT INTO t VALUES (1)",
        "INSERT INTO main.t VALUES (2)",
        "INSERT INTO other VALUES (3)",
    ] {
        p.run(sql);
    }
    for sql in ["SELECT * FROM main.log ORDER BY rowid", "SELECT * FROM temp.log ORDER BY rowid", "SELECT * FROM main.t ORDER BY x", "SELECT * FROM temp.t ORDER BY x", "SELECT * FROM mv"] {
        p.same(sql);
    }
    p.finish();
}

/// An attached file's changes go with the transaction: ROLLBACK, a failed statement, SAVEPOINT,
/// COMMIT; a DETACH of a file the transaction changed is refused.
#[test]
fn transactions_in_an_attached_file() {
    let p = Pair::new("attach-txn2");
    p.run("CREATE TABLE t(x)");
    let aux = aux_files("attach-txn2", "CREATE TABLE a(y UNIQUE); INSERT INTO a VALUES (1);");
    attach(&p, &aux, "aux");
    for sql in [
        "BEGIN",
        "INSERT INTO aux.a VALUES (2)",
        "CREATE TABLE aux.made(m)",
        "ROLLBACK",
        "BEGIN",
        "INSERT INTO aux.a VALUES (3)",
        "INSERT INTO aux.a VALUES (4), (1)",
        "SAVEPOINT s",
        "INSERT INTO aux.a VALUES (5)",
        "CREATE TABLE aux.made(m)",
        "ROLLBACK TO s",
        "INSERT INTO aux.a VALUES (6)",
        "DETACH aux",
        "RELEASE s",
        "COMMIT",
        "INSERT INTO aux.a VALUES (7)",
        "INSERT INTO aux.a SELECT y + 100 FROM aux.a",
    ] {
        p.run(sql);
    }
    p.same("SELECT * FROM aux.a ORDER BY y");
    p.same("SELECT name FROM aux.sqlite_schema");
    p.run("DETACH aux");
    common::integrity(&aux.1);
    assert_eq!(common::contents(&aux.0), common::contents(&aux.1));
    p.finish();
}

/// What phase 2 leaves to later stages is refused before anything is written: a transaction
/// changing two files, views and triggers of an attached file, its foreign keys while enforced.
#[test]
fn what_is_still_refused() {
    let p = Pair::new("attach-refused");
    p.run("CREATE TABLE t(x)");
    let aux = aux_files("attach-refused", "CREATE TABLE a(y); CREATE INDEX a_y ON a(y); CREATE TABLE trg(z); CREATE TRIGGER tr AFTER INSERT ON trg BEGIN SELECT 1; END; CREATE VIEW av AS SELECT * FROM a; CREATE TABLE parent(id INTEGER PRIMARY KEY); CREATE TABLE child(p REFERENCES parent(id)); INSERT INTO a VALUES (1);");
    let other = aux_files("attach-refused2", "CREATE TABLE b(z);");
    p.db.execute("ATTACH ?1 AS aux", &[Value::Text(aux.1.to_str().unwrap().into())]).unwrap();
    p.db.execute("ATTACH ?1 AS other", &[Value::Text(other.1.to_str().unwrap().into())]).unwrap();
    let refused = |sql: &str, what: &str| {
        let e = p.db.execute(sql, &[]).unwrap_err().to_string();
        assert!(e.contains(what) && e.contains("later stage"), "{sql}: {e}");
    };
    // Two files in one transaction: the second change is refused, the first stays.
    p.db.execute("BEGIN", &[]).unwrap();
    p.db.execute("INSERT INTO aux.a VALUES (2)", &[]).unwrap();
    refused("INSERT INTO t VALUES (1)", "more than one file");
    refused("INSERT INTO other.b VALUES (1)", "more than one file");
    p.db.execute("INSERT INTO aux.a VALUES (3)", &[]).unwrap();
    p.db.execute("COMMIT", &[]).unwrap();
    p.db.execute("BEGIN", &[]).unwrap();
    p.db.execute("INSERT INTO t VALUES (1)", &[]).unwrap();
    refused("INSERT INTO aux.a VALUES (4)", "more than one file");
    p.db.execute("ROLLBACK", &[]).unwrap();
    for (sql, what) in [
        ("CREATE TEMP TRIGGER tr4 AFTER INSERT ON aux.a BEGIN SELECT 1; END", "trigger"),
        ("ANALYZE", "ANALYZE"),
        ("ANALYZE aux", "ANALYZE"),
        ("ANALYZE aux.a", "ANALYZE"),
        ("ANALYZE a", "ANALYZE"),
        ("REINDEX", "indexes of every database"),
    ] {
        refused(sql, what);
    }
    p.db.execute("PRAGMA foreign_keys = ON", &[]).unwrap();
    refused("INSERT INTO aux.child VALUES (1)", "foreign keys");
    refused("DELETE FROM aux.parent", "foreign keys");
    refused("CREATE TABLE aux.c2(q REFERENCES a(y))", "foreign keys");
    p.db.execute("PRAGMA foreign_keys = OFF", &[]).unwrap();
    p.db.execute("INSERT INTO aux.child VALUES (1)", &[]).unwrap();
    let r = p.db.query("SELECT (SELECT count(*) FROM aux.a), (SELECT count(*) FROM main.t), (SELECT count(*) FROM other.b)", &[]).unwrap();
    assert_eq!(r.rows[0], vec![Value::Integer(3), Value::Integer(0), Value::Integer(0)]);
    p.db.execute("DETACH aux", &[]).unwrap();
    p.db.execute("DETACH other", &[]).unwrap();
    common::integrity(&aux.1);
    common::integrity(&other.1);
    p.finish();
}

/// Another connection sees an attached file's committed change, and is kept out while it is
/// being written (the file's own write lock).
#[test]
fn another_connection_sees_the_change() {
    let p = Pair::new("attach-other-conn");
    let aux = aux_files("attach-other-conn", "CREATE TABLE a(y);");
    p.db.execute("ATTACH ?1 AS aux", &[Value::Text(aux.1.to_str().unwrap().into())]).unwrap();
    let other = Database::open_writable(&aux.1).unwrap();
    other.execute("PRAGMA busy_timeout = 0", &[]).unwrap();
    p.db.execute("BEGIN", &[]).unwrap();
    p.db.execute("INSERT INTO aux.a VALUES (1)", &[]).unwrap();
    assert!(other.execute("INSERT INTO a VALUES (2)", &[]).is_err(), "a second writer while aux is being written");
    p.db.execute("COMMIT", &[]).unwrap();
    let r = other.query("SELECT count(*) FROM a", &[]).unwrap();
    assert_eq!(r.rows[0][0], Value::Integer(1));
    other.execute("INSERT INTO a VALUES (2)", &[]).unwrap();
    let r = p.db.query("SELECT count(*) FROM aux.a", &[]).unwrap();
    assert_eq!(r.rows[0][0], Value::Integer(2));
    drop(other);
    p.db.execute("DETACH aux", &[]).unwrap();
    common::integrity(&aux.1);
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
