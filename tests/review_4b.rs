//! Review step 4b (Fable 5.2, 2026-11-30: the parser and the schema): each difference it
//! confirmed against SQLite 3.54.1, here so it stays fixed.

mod common;
use common::Pair;

/// Runs each statement on both: both succeed, or both fail with SQLite's message.
fn runs(name: &str, setup: &str, stmts: &[&str]) {
    let p = Pair::new(name);
    if !setup.is_empty() {
        p.run(setup);
    }
    for s in stmts {
        p.run(s);
    }
    p.finish();
}

fn all(name: &str, setup: &str, queries: &[&str]) {
    let p = Pair::new(name);
    if !setup.is_empty() {
        p.run(setup);
    }
    for q in queries {
        p.same(q);
    }
    p.finish();
}

// ---- 1. Table constraints keep their COLLATE and DESC; SQLite's own indexes as it makes them ----

#[test]
fn constraint_collations_and_order() {
    let p = Pair::new("r4b-uniq-coll");
    p.run("CREATE TABLE t(a, UNIQUE(a COLLATE nocase))");
    p.run("INSERT OR IGNORE INTO t VALUES ('x'), ('X'), ('y')");
    p.same("SELECT * FROM t ORDER BY a");
    p.run("INSERT INTO t VALUES ('Y')");
    p.run("CREATE TABLE d(a, b, UNIQUE(a DESC, b COLLATE nocase))");
    p.run("INSERT INTO d VALUES (1, 'a'), (2, 'b'), (3, 'C'), (1, 'B')");
    p.run("INSERT OR REPLACE INTO d VALUES (1, 'A')");
    p.same("SELECT * FROM d ORDER BY a, b");
    p.run("CREATE TABLE k(a TEXT, b, PRIMARY KEY(a COLLATE nocase, b DESC))");
    p.run("INSERT INTO k VALUES ('a', 1), ('b', 2), ('A', 2)");
    p.run("INSERT INTO k VALUES ('B', 2)");
    p.same("SELECT * FROM k ORDER BY a, b");
    p.run("CREATE TABLE w(a TEXT, b INT, c, PRIMARY KEY(a COLLATE nocase, b DESC)) WITHOUT ROWID");
    p.run("INSERT INTO w VALUES ('a', 1, 1), ('b', 2, 2), ('A', 2, 3), ('c', 0, 4)");
    p.run("INSERT INTO w VALUES ('B', 2, 5)");
    p.same("SELECT * FROM w ORDER BY a, b");
    p.run("CREATE TABLE c(a COLLATE nocase, b, PRIMARY KEY(a COLLATE binary, b DESC)) WITHOUT ROWID");
    p.run("INSERT INTO c VALUES ('a', 1), ('A', 1)");
    for q in ["PRAGMA index_xinfo(sqlite_autoindex_t_1)", "PRAGMA index_xinfo(sqlite_autoindex_d_1)", "PRAGMA index_xinfo(sqlite_autoindex_k_1)", "PRAGMA index_xinfo(w)", "PRAGMA index_info(w)", "PRAGMA index_xinfo(c)", "PRAGMA index_list(w)"] {
        p.same(q);
    }
    p.finish();
}

#[test]
fn autoindexes_numbered_and_merged_as_sqlite_does() {
    let p = Pair::new("r4b-autoindex");
    p.run("CREATE TABLE t(a UNIQUE, b, UNIQUE(a), UNIQUE(b COLLATE nocase), UNIQUE(b), PRIMARY KEY(a))");
    p.run("CREATE TABLE w(a PRIMARY KEY, b UNIQUE, c, UNIQUE(c, a)) WITHOUT ROWID");
    p.run("CREATE TABLE w2(a INTEGER, b UNIQUE, PRIMARY KEY(a DESC)) WITHOUT ROWID");
    p.run("CREATE TABLE r(a INTEGER PRIMARY KEY, b, UNIQUE(a))");
    p.run("CREATE TABLE s(a, b, UNIQUE(a), PRIMARY KEY(a))");
    p.run("CREATE TABLE n(a UNIQUE COLLATE NoCase, b)");
    p.run("INSERT INTO t VALUES (1, 'x'), (2, 'y')");
    p.run("INSERT INTO t VALUES (3, 'X')");
    p.run("INSERT INTO w VALUES (1, 2, 3), (2, 3, 3)");
    p.run("INSERT INTO w2 VALUES (1, 2), (2, 3)");
    p.run("INSERT INTO n VALUES ('a', 1)");
    p.run("INSERT INTO n VALUES ('A', 1)");
    p.same_by_sqlite("SELECT type, name, tbl_name FROM sqlite_schema ORDER BY name");
    for q in ["PRAGMA index_list(t)", "PRAGMA index_list(w)", "PRAGMA index_list(w2)", "PRAGMA index_list(r)", "PRAGMA index_list(s)", "PRAGMA index_xinfo(sqlite_autoindex_n_1)", "SELECT * FROM w2 ORDER BY a"] {
        p.same(q);
    }
    p.finish();
}

// ---- 2. A recursive CTE's recursive part: no aggregate, one reference ----

#[test]
fn recursive_cte_checks() {
    runs("r4b-rec", "CREATE TABLE t(x)", &[
        "WITH RECURSIVE c(x) AS (SELECT 1 UNION ALL SELECT max(x) + 1 FROM c) SELECT * FROM c",
        "WITH RECURSIVE c(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM c GROUP BY x) SELECT * FROM c",
        "WITH RECURSIVE c(x) AS (SELECT 1 UNION SELECT count(*) FROM c) SELECT * FROM c",
        "WITH RECURSIVE c(x) AS (SELECT 1 UNION ALL SELECT c.x + 1 FROM c, c AS d WHERE c.x < 3) SELECT * FROM c",
    ]);
}

// ---- 6. A CTE that reads itself is recursive without the RECURSIVE keyword ----

#[test]
fn recursive_without_the_keyword() {
    all("r4b-rec-kw", "", &[
        "WITH c(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM c WHERE x < 3) SELECT * FROM c",
        "WITH a(n) AS (SELECT 1), c(x) AS (SELECT n FROM a UNION SELECT x * 2 FROM c WHERE x < 50) SELECT group_concat(x) FROM c",
    ]);
}

// ---- 5. A bare "name" that names no column is a string ----

#[test]
fn double_quoted_strings() {
    all("r4b-dq", "CREATE TABLE t(a, b); INSERT INTO t VALUES (1, 'hello'), (2, 'nope')", &[
        "SELECT \"nope\", a FROM t WHERE b = \"hello\"",
        "SELECT \"a\", \"b\" || 'x', \"zz\" || 'x' FROM t ORDER BY 1",
        "SELECT a FROM t WHERE \"b\" = \"nope\"",
        "SELECT \"x\" || 'y'",
        "SELECT a AS \"q\" FROM t ORDER BY \"q\" DESC",
    ]);
    runs("r4b-dq-err", "CREATE TABLE t(a)", &["SELECT [nope] FROM t", "SELECT `nope` FROM t", "SELECT t.\"nope\" FROM t"]);
}

// ---- 7. Errors SQLite gives where a wrong answer came ----

#[test]
fn errors_instead_of_answers() {
    runs("r4b-errs", "CREATE TABLE t(a, b); INSERT INTO t VALUES (1, 2); CREATE INDEX i ON t(a); CREATE VIEW v(x) AS SELECT 1, 2", &[
        "SELECT abs(a) OVER () FROM t",
        "SELECT abs(a) FILTER (WHERE a > 0) FROM t",
        "SELECT (SELECT 1, 2)",
        "SELECT * FROM t WHERE a = (SELECT 1, 2)",
        "WITH c AS (SELECT 1), c AS (SELECT 2) SELECT * FROM c",
        "SELECT * FROM t NATURAL JOIN t AS u ON t.a = u.a",
        "SELECT * FROM t NATURAL JOIN t AS u USING (a)",
        "SELECT zz.t.a FROM t",
        "SELECT main.t.a FROM t",
        "SELECT * FROM t INDEXED BY nope",
        "SELECT * FROM t INDEXED BY i",
        "SELECT * FROM v",
        "SELECT sum(a) FILTER (WHERE a > 0), count(*) FILTER (WHERE b = 2) FROM t",
    ]);
}

// ---- 3. CREATE TABLE, INDEX, VIEW and TRIGGER refused as SQLite refuses them ----

#[test]
fn create_table_refusals() {
    runs("r4b-create", "CREATE TABLE p(x PRIMARY KEY, y, UNIQUE(x, y)); CREATE INDEX pi ON p(y)", &[
        "CREATE TABLE t(a, b, A)",
        "CREATE TABLE t(a PRIMARY KEY, b PRIMARY KEY)",
        "CREATE TABLE t(a PRIMARY KEY, b, PRIMARY KEY(b))",
        "CREATE TABLE t(a, b) WITHOUT ROWID",
        "CREATE TABLE t(a TEXT PRIMARY KEY AUTOINCREMENT)",
        "CREATE TABLE t(a INTEGER PRIMARY KEY DESC AUTOINCREMENT)",
        "CREATE TABLE t(a INTEGER PRIMARY KEY AUTOINCREMENT) WITHOUT ROWID",
        "CREATE TABLE t(a INTEGER, b, PRIMARY KEY(a, b AUTOINCREMENT))",
        "CREATE TABLE t(a INT, b TEXT) STRICT",
        "CREATE TABLE t(a INT, b) STRICT",
        "CREATE TABLE t(a INT, b VARCHAR(10)) STRICT",
        "CREATE TABLE t(a) STRICT, WITHOUT ROWID",
        "CREATE TABLE t(a) WITHOUT rowids",
        "CREATE TABLE t(a) LOOSE",
        "CREATE TABLE t(a COLLATE zork)",
        "CREATE TABLE t(a, UNIQUE(a COLLATE zork))",
        "CREATE TABLE t(a, b DEFAULT (a + 1))",
        "CREATE TABLE t(a, b DEFAULT (?))",
        "CREATE TABLE t(a, b DEFAULT ((SELECT 1)))",
        "CREATE TABLE t(a, b DEFAULT (random()), c DEFAULT abc, d DEFAULT \"q\", e DEFAULT -1, f DEFAULT CURRENT_TIMESTAMP)",
        "CREATE TABLE t2(a, b CHECK (b > (SELECT 1)))",
        "CREATE TABLE t2(a, b CHECK (b > ?))",
        "CREATE TABLE t2(a, b CHECK (zz > 0))",
        "CREATE TABLE t2(a, b CHECK (count(*) > 0))",
        "CREATE TABLE t2(a, b CHECK (nofunc(b)))",
        "CREATE TABLE t2(a, b CHECK (t2.b > 0), CHECK (random() > 0))",
        "CREATE TABLE t3(a, b AS (a + ?))",
        "CREATE TABLE t3(a, b AS ((SELECT 1)))",
        "CREATE TABLE t3(a, b AS (random()))",
        "CREATE TABLE t3(a, b AS (CURRENT_TIMESTAMP))",
        "CREATE TABLE t3(a, b AS (t3.a))",
        "CREATE TABLE t3(a, b AS (zz))",
        "CREATE TABLE t3(a, b DEFAULT 1 AS (a))",
        "CREATE TABLE t3(a, b AS (a) DEFAULT 1)",
        "CREATE TABLE t3(a, b AS (a) WIBBLE)",
        "CREATE TABLE t3(a AS (1))",
        "CREATE TABLE t3(a, b AS (a) PRIMARY KEY)",
        "CREATE TABLE t3(a, b PRIMARY KEY AS (a))",
        "CREATE TABLE t3(a, b AS (a), PRIMARY KEY(b))",
        "CREATE TABLE t4(a, UNIQUE(zz))",
        "CREATE TABLE t4(a, PRIMARY KEY(zz))",
        "CREATE TABLE t4(a, PRIMARY KEY(a + 1))",
        "CREATE TABLE t4(a, UNIQUE(a, b + 1))",
        "CREATE TABLE t4(a, UNIQUE('a'))",
        "CREATE TABLE t6(\"x\" INTEGER, \"y\", UNIQUE (\"y\" COLLATE nocase), PRIMARY KEY (\"x\"))",
        "CREATE TABLE t7(a, UNIQUE (\"nope\"))",
        "CREATE TABLE t5(a, b, FOREIGN KEY(a, b) REFERENCES p(x))",
        "CREATE TABLE t5(a, b, FOREIGN KEY(a, zz) REFERENCES p(x, y))",
        "CREATE TABLE t5(a REFERENCES p(x, y))",
        "CREATE TABLE t5(a, b, FOREIGN KEY(a, b) REFERENCES p(x, y) ON DELETE CASCADE DEFERRABLE INITIALLY DEFERRED, c NOT NULL ON CONFLICT REPLACE)",
        "CREATE TEMP TABLE main.u(a)",
        "CREATE TABLE pi(a)",
        "CREATE TABLE IF NOT EXISTS pi(a)",
        "CREATE TABLE IF NOT EXISTS p(a, a)",
        "CREATE VIEW pi AS SELECT 1",
        "CREATE VIEW p AS SELECT 1",
        "CREATE INDEX p ON p(x)",
        "CREATE INDEX IF NOT EXISTS p ON p(x)",
        "CREATE INDEX IF NOT EXISTS pi ON p(x)",
        "CREATE INDEX i1 ON p(x + ?)",
        "CREATE INDEX i1 ON p((SELECT 1))",
        "CREATE INDEX i1 ON p(random())",
        "CREATE INDEX i1 ON p(x) WHERE y > ?",
        "CREATE INDEX i1 ON p(x) WHERE y > (SELECT 1)",
        "CREATE INDEX i1 ON p(x) WHERE random() > 0",
        "CREATE TABLE ok1(a INTEGER PRIMARY KEY AUTOINCREMENT, b TEXT NOT NULL DEFAULT 'x' COLLATE nocase UNIQUE, c REAL CHECK (c > 0), d AS (b || 'x') STORED, CONSTRAINT k UNIQUE (b, c) ON CONFLICT IGNORE)",
        "CREATE TABLE ok2(a INT PRIMARY KEY, b ANY) STRICT, WITHOUT ROWID",
    ]);
}

#[test]
fn create_view_and_trigger_refusals() {
    runs("r4b-trig", "CREATE TABLE t(a, b); CREATE TABLE u(a)", &[
        "CREATE VIEW v AS SELECT a FROM t WHERE a = ?",
        "CREATE VIEW v AS SELECT a FROM t WHERE a = :x",
        "CREATE TRIGGER sqlite_r AFTER INSERT ON t BEGIN SELECT 1; END",
        "CREATE TRIGGER r AFTER INSERT ON t BEGIN INSERT INTO main.u VALUES (1); END",
        "CREATE TRIGGER r AFTER INSERT ON t BEGIN UPDATE main.u SET a = 1; END",
        "CREATE TRIGGER r AFTER INSERT ON t BEGIN DELETE FROM main.u; END",
        "CREATE TRIGGER r AFTER INSERT ON t BEGIN INSERT INTO u DEFAULT VALUES; END",
        "CREATE TRIGGER r AFTER INSERT ON t BEGIN INSERT INTO u VALUES (1) RETURNING a; END",
        "CREATE TRIGGER r AFTER INSERT ON t BEGIN DELETE FROM u RETURNING *; END",
        "CREATE TRIGGER r AFTER INSERT ON t BEGIN INSERT INTO u VALUES (new.a); END",
        "INSERT INTO t VALUES (5, 6)",
    ]);
}

// ---- 4. RENAME COLUMN rewrites in views only the renamed table's column ----

#[test]
fn rename_column_in_views() {
    let p = Pair::new("r4b-rename-view");
    p.run("CREATE TABLE t(a, b); CREATE TABLE u(a, b); INSERT INTO t VALUES (1, 2); INSERT INTO u VALUES (3, 4)");
    p.run("CREATE VIEW v1 AS SELECT u.a, t.a AS ta FROM t, u");
    p.run("CREATE VIEW v2 AS SELECT a, (SELECT a FROM u) AS ua FROM t");
    p.run("CREATE VIEW v3 AS SELECT x.a, y.a AS ya FROM t AS x JOIN u y ON x.b < y.b WHERE x.a > 0");
    p.run("CREATE VIEW v4 AS SELECT a FROM u WHERE b IN (SELECT b FROM t WHERE t.a = u.a OR a = 1)");
    p.run("CREATE VIEW v5 AS SELECT a FROM t UNION ALL SELECT a FROM u");
    p.run("ALTER TABLE t RENAME a TO z");
    p.same_by_sqlite("SELECT name, sql FROM sqlite_schema ORDER BY name");
    for q in ["SELECT * FROM v1", "SELECT * FROM v2", "SELECT * FROM v3", "SELECT * FROM v4", "SELECT * FROM v5"] {
        p.same(q);
    }
    p.finish();
}

// ---- 8. sqlite_schema's text as SQLite writes it ----

#[test]
fn schema_text() {
    let p = Pair::new("r4b-text");
    p.run("CREATE TABLE main.t (a, b, c)");
    p.run("CREATE INDEX main.i ON t(a)");
    p.run("CREATE UNIQUE INDEX IF NOT EXISTS main.j ON t (b)");
    p.run("CREATE VIEW main.v AS SELECT a FROM t");
    p.run("CREATE TABLE tr(x)");
    p.run("CREATE TRIGGER main.r AFTER INSERT ON tr BEGIN SELECT 1; END");
    p.run("CREATE TABLE IF NOT EXISTS main.u(x)");
    p.run("ALTER TABLE t RENAME b TO \"q r\"");
    p.run("ALTER TABLE u RENAME x TO \"y\"");
    p.run("CREATE TABLE d1(a, /* one */ b INT, -- two\n c)");
    p.run("ALTER TABLE d1 DROP COLUMN b");
    p.run("CREATE TABLE d2(a ,b , c /* end */)");
    p.run("ALTER TABLE d2 DROP COLUMN c");
    p.run("CREATE TABLE d3(a,b,c)");
    p.run("ALTER TABLE d3 DROP COLUMN a");
    p.same_by_sqlite("SELECT type, name, tbl_name, sql FROM sqlite_schema ORDER BY name");
    p.finish();
}

// ---- 9. PRAGMA values and tables as SQLite gives them ----

#[test]
fn pragma_values() {
    let p = Pair::new("r4b-pragma");
    for (set, get) in [
        ("PRAGMA user_version = '12'", "PRAGMA user_version"),
        ("PRAGMA user_version = 'abc'", "PRAGMA user_version"),
        ("PRAGMA user_version = 1.9", "PRAGMA user_version"),
        ("PRAGMA user_version = 4294967297", "PRAGMA user_version"),
        ("PRAGMA user_version = -3", "PRAGMA user_version"),
        ("PRAGMA user_version = 0x10", "PRAGMA user_version"),
        ("PRAGMA application_id = '7x'", "PRAGMA application_id"),
        ("PRAGMA application_id = 99999999999", "PRAGMA application_id"),
        ("PRAGMA foreign_keys = 2", "PRAGMA foreign_keys"),
        ("PRAGMA foreign_keys = maybe", "PRAGMA foreign_keys"),
        ("PRAGMA foreign_keys = yes", "PRAGMA foreign_keys"),
        ("PRAGMA foreign_keys = 256", "PRAGMA foreign_keys"),
    ] {
        p.run(set);
        p.same(get);
    }
    p.same("PRAGMA page_size = 1000");
    p.run("CREATE TABLE t(a \"my type\", b [int], c 'text', d `x y`, e VARCHAR ( 10 ), f int PRIMARY KEY, g COLLATE NoCase, UNIQUE(a COLLATE nocase))");
    p.run("CREATE TABLE w(a TEXT COLLATE NoCase, b INT, c, PRIMARY KEY(b DESC, a)) WITHOUT ROWID");
    p.run("CREATE INDEX wi ON w(c COLLATE rtrim)");
    p.run("CREATE INDEX ti ON t(g, b)");
    p.run("CREATE VIEW v AS SELECT a, b, b + 1 AS c, x.e FROM t AS x");
    p.run("CREATE VIEW v2 AS SELECT * FROM w");
    for q in ["PRAGMA table_info(t)", "PRAGMA table_info(sqlite_schema)", "PRAGMA table_xinfo(sqlite_master)", "PRAGMA table_xinfo(v)", "PRAGMA table_info(v2)", "PRAGMA index_xinfo(w)", "PRAGMA index_xinfo(sqlite_autoindex_w_1)", "PRAGMA index_xinfo(wi)", "PRAGMA index_xinfo(ti)", "PRAGMA index_xinfo(sqlite_autoindex_t_2)", "PRAGMA index_list(w)", "PRAGMA index_list(t)"] {
        p.same(q);
    }
    p.finish();
}

// ---- 10. Messages ----

#[test]
fn drop_and_alter_messages() {
    runs("r4b-msgs", "CREATE TABLE t(a UNIQUE); CREATE VIEW v AS SELECT a FROM t; CREATE INDEX i ON t(a)", &[
        "DROP TABLE v",
        "DROP TABLE IF EXISTS v",
        "DROP VIEW t",
        "DROP VIEW IF EXISTS t",
        "DROP TABLE sqlite_master",
        "DROP TABLE sqlite_schema",
        "DROP VIEW sqlite_master",
        "ALTER TABLE sqlite_master RENAME TO x",
        "ALTER TABLE sqlite_schema ADD COLUMN x",
        "ALTER TABLE v RENAME TO w",
        "ALTER TABLE v RENAME a TO b",
        "ALTER TABLE v ADD COLUMN c",
        "ALTER TABLE v DROP COLUMN a",
        "CREATE TABLE t(b)",
        "CREATE TABLE v(b)",
        "CREATE TABLE i(b)",
        "CREATE VIEW t AS SELECT 1",
        "CREATE VIEW i AS SELECT 1",
        "CREATE INDEX t ON t(a)",
        "CREATE INDEX v ON t(a)",
        "CREATE INDEX sqlite_x ON t(a)",
        "DROP INDEX sqlite_autoindex_t_1",
        "SELECT x'4'",
        "SELECT 1 FROM t WHERE a = x'4g'",
        "SELECT 12abc",
        "SELECT 'abc",
        "SELECT # FROM t",
    ]);
}

// ---- Left for a later stage, refused clearly ----

#[test]
fn update_delete_alias_refused() {
    let db = phai_sql::Database::in_memory().unwrap();
    db.execute("CREATE TABLE t(a)", &[]).unwrap();
    for s in ["UPDATE t AS x SET a = 1 WHERE x.a = 2", "DELETE FROM t AS x WHERE x.a = 1", "DELETE FROM t INDEXED BY i"] {
        let e = db.execute(s, &[]).unwrap_err();
        assert!(matches!(e, phai_sql::Error::Unsupported(_)), "{s}: {e}");
    }
    db.execute("UPDATE t SET a = 1 WHERE a = 2", &[]).unwrap();
    db.execute("DELETE FROM t WHERE a = 1", &[]).unwrap();
}
