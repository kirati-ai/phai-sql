//! ANALYZE, PRAGMA analysis_limit and PRAGMA optimize, compared with SQLite 3.54.1 built with
//! SQLITE_ENABLE_STAT4 (rusqlite's bundled build): the sqlite_stat1 and sqlite_stat4 rows, in
//! the order SQLite writes them (its schema hash), and the files whole.

mod common;
use common::Pair;

fn fill(p: &Pair, table: &str, n: usize, cols: &str) {
    p.run(&format!("WITH RECURSIVE n(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM n LIMIT {n}) INSERT INTO {table} SELECT {cols} FROM n"));
}

fn stats(p: &Pair) {
    p.same("SELECT rowid, tbl, idx, stat FROM sqlite_stat1");
    p.same("SELECT rowid, tbl, idx, neq, nlt, ndlt, quote(sample) FROM sqlite_stat4");
}

#[test]
fn indexes_of_every_kind() {
    let p = Pair::new("analyze-kinds");
    p.run("CREATE TABLE t(a, b, c, d REAL, e TEXT NOT NULL, f INT NOT NULL)");
    p.run("CREATE INDEX ta ON t(a); CREATE INDEX tbc ON t(b, c DESC); CREATE UNIQUE INDEX tu ON t(c)");
    p.run("CREATE INDEX td ON t(d); CREATE INDEX te ON t(e COLLATE NOCASE); CREATE UNIQUE INDEX tef ON t(e, f)");
    p.run("CREATE INDEX tx ON t(a + b, lower(e)); CREATE INDEX tp ON t(b) WHERE a > 3");
    fill(&p, "t", 1500, "x % 7, x % 13, CASE WHEN x % 50 = 0 THEN NULL ELSE x END, x / 3.0, CASE x % 3 WHEN 0 THEN 'A' WHEN 1 THEN 'a' ELSE 'b' END || (x % 40), x");
    p.run("CREATE TABLE w(k TEXT PRIMARY KEY, v, n INT) WITHOUT ROWID; CREATE INDEX wv ON w(v); CREATE INDEX wvn ON w(v, n)");
    fill(&p, "w", 300, "printf('k%04d', x), x % 9, x % 4");
    p.run("CREATE TABLE w2(a, b, c, PRIMARY KEY(b DESC, a)) WITHOUT ROWID");
    fill(&p, "w2", 200, "x % 17, x % 5, x");
    p.run("CREATE TABLE plain(x); INSERT INTO plain VALUES (1), (2), (3)");
    p.run("CREATE TABLE empty(x); CREATE TABLE emptyix(x); CREATE INDEX ei ON emptyix(x)");
    p.run("CREATE TABLE onlypartial(x, y); CREATE INDEX op ON onlypartial(x) WHERE y > 100");
    fill(&p, "onlypartial", 50, "x, x");
    p.run("CREATE TABLE pk(a, b, PRIMARY KEY(a, b)); CREATE TABLE nn(u UNIQUE)");
    fill(&p, "pk", 120, "x % 10, x");
    p.run("INSERT INTO nn VALUES (NULL), (NULL), (NULL), (1), (2), (NULL)");
    p.run("CREATE VIEW vw AS SELECT * FROM t");
    p.run("ANALYZE");
    stats(&p);
    p.finish();
}

#[test]
fn analyze_one_thing_and_again() {
    let p = Pair::new("analyze-forms");
    p.run("CREATE TABLE t(a, b); CREATE INDEX ta ON t(a); CREATE INDEX tb ON t(b)");
    fill(&p, "t", 400, "x % 11, x % 3");
    p.run("CREATE TABLE u(c); CREATE INDEX uc ON u(c)");
    fill(&p, "u", 100, "x");
    p.run("ANALYZE t");
    stats(&p);
    p.run("ANALYZE uc");
    stats(&p);
    p.run("INSERT INTO t VALUES (1, 1), (2, 2)");
    p.run("ANALYZE main.t");
    stats(&p);
    p.run("ANALYZE ta");
    stats(&p);
    p.run("ANALYZE main");
    stats(&p);
    p.run("ANALYZE vw");
    p.run("ANALYZE nope");
    p.run("ANALYZE main.nope");
    p.run("ANALYZE other.t");
    p.run("CREATE VIEW vw AS SELECT * FROM t; ANALYZE vw");
    stats(&p);
    p.run("DROP TABLE u; ANALYZE");
    stats(&p);
    p.same("SELECT changes()");
    p.finish();
}

#[test]
fn the_order_of_many_tables() {
    // Created, dropped and altered: the hash's buckets decide the order of the stat1 rows.
    let p = Pair::new("analyze-order");
    for i in 0..40 {
        p.run(&format!("CREATE TABLE t{i}(a); CREATE INDEX i{i} ON t{i}(a); INSERT INTO t{i} VALUES ({i}), ({i} + 1)"));
    }
    p.run("DROP TABLE t7; DROP TABLE t22; CREATE TABLE late(x); CREATE INDEX il ON late(x); INSERT INTO late VALUES (9)");
    p.run("ANALYZE");
    stats(&p);
    p.run("ALTER TABLE t3 RENAME TO t3b; DROP TABLE t5");
    p.run("ANALYZE");
    stats(&p);
    p.run("BEGIN; CREATE TABLE gone(x); CREATE INDEX ig ON gone(x); INSERT INTO gone VALUES (1); ROLLBACK");
    p.run("DROP TABLE t9; ANALYZE");
    stats(&p);
    p.finish();
}

#[test]
fn analysis_limit() {
    let p = Pair::new("analyze-limit");
    p.same("PRAGMA analysis_limit");
    p.same("PRAGMA analysis_limit = 100");
    p.same("PRAGMA analysis_limit = -5");
    p.same("PRAGMA analysis_limit");
    p.run("CREATE TABLE t(a, b, c); CREATE INDEX ta ON t(a); CREATE INDEX tab ON t(a, b); CREATE INDEX tc ON t(c)");
    // A first column that stays the same for long runs: the scan skips ahead.
    fill(&p, "t", 5000, "x / 700, x % 7, x");
    p.run("CREATE TABLE s(a); CREATE INDEX sa ON s(a)");
    fill(&p, "s", 3000, "0");
    p.run("ANALYZE");
    stats(&p);
    p.same("PRAGMA analysis_limit = 0");
    p.run("ANALYZE");
    stats(&p);
    p.finish();
}

#[test]
fn optimize() {
    let p = Pair::new("analyze-optimize");
    // Nothing to do on an empty schema, or tables with no index, or empty ones.
    p.same("PRAGMA optimize");
    p.run("CREATE TABLE t(a, b); CREATE TABLE e(x); CREATE INDEX ex ON e(x); CREATE TABLE n(y)");
    fill(&p, "t", 3000, "x % 5, x");
    p.run("INSERT INTO n VALUES (1)");
    p.same("PRAGMA optimize");
    p.same_by_sqlite("SELECT name FROM sqlite_schema");
    p.run("CREATE INDEX ta ON t(a)");
    // The 0x01 mask says what it would do, and does nothing.
    p.same("PRAGMA optimize(-1)");
    p.same_by_sqlite("SELECT name FROM sqlite_schema");
    // A table with an index lacking statistics: analyzed with a limit of 2000.
    p.same("PRAGMA optimize");
    stats(&p);
    // 0x10000: every table looked at, by its size.
    p.same("PRAGMA optimize(0x10002)");
    stats(&p);
    fill(&p, "t", 30000, "x % 9, x");
    p.same("PRAGMA optimize(0x10002)");
    stats(&p);
    p.same("PRAGMA optimize(0)");
    p.finish();
}
