//! UPDATE's faster paths, against SQLite: indexes left alone when their columns aren't set, a
//! row's cell written over in place when its size stays, the old values moved rather than copied,
//! and CHECK constraints compiled once per statement with the row's values as parameters. Each
//! case ends with the files compared and integrity_check.

mod common;
use common::Pair;

/// A table of `n` rows with an index on `name`, filled by a recursive CTE.
fn fill(p: &Pair, n: usize) {
    p.run("CREATE TABLE t(id INTEGER PRIMARY KEY, name TEXT, price REAL, qty INT, note TEXT)");
    p.run("CREATE INDEX t_name ON t(name)");
    p.run("CREATE INDEX t_qty_note ON t(qty, note)");
    p.run(&format!("INSERT INTO t(name, price, qty, note) WITH RECURSIVE c(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM c WHERE i < {n}) SELECT 'ชื่อ-' || (i * 7919 % {n}), i / 4.0, i % 50, CASE WHEN i % 3 = 0 THEN NULL ELSE 'n' || i END FROM c"));
}

#[test]
fn indexes_of_columns_not_set() {
    let p = Pair::new("upd-index-untouched");
    fill(&p, 20_000);
    // Neither index holds price: both left alone (a quarter of the rows grow: whole REALs are
    // kept as integers).
    p.run("UPDATE t SET price = price * 1.1");
    p.run("UPDATE t SET price = price");
    // qty is in one index: that one changes, t_name stays.
    p.run("UPDATE t SET qty = qty + 1 WHERE id % 3 = 0");
    // A column of the index set to its own value, and one set to another's.
    p.run("UPDATE t SET note = note, name = name WHERE id < 100");
    p.run("UPDATE t SET note = name WHERE id BETWEEN 100 AND 200");
    // The rowid changes: every index follows.
    p.run("UPDATE t SET id = id + 100000 WHERE id > 19990");
    for q in [
        "SELECT count(*), sum(price), sum(qty) FROM t",
        "SELECT id, name FROM t WHERE name = 'ชื่อ-7919'",
        "SELECT count(*) FROM t WHERE qty = 7 AND note IS NULL",
        "SELECT id, qty, note FROM t WHERE qty = 10 ORDER BY note, id LIMIT 20",
        "SELECT id FROM t WHERE id > 100000 ORDER BY id",
    ] {
        p.same(q);
    }
    p.finish();
}

#[test]
fn rows_that_grow_and_shrink() {
    let p = Pair::new("upd-sizes");
    fill(&p, 5_000);
    // Same size (written over), longer (page splits), shorter (freeblocks), back again.
    p.run("UPDATE t SET note = upper(note)");
    p.run("UPDATE t SET note = note || '-' || note || '-' || name WHERE id % 2 = 0");
    p.run("UPDATE t SET note = substr(note, 1, 2)");
    p.run("UPDATE t SET name = name || printf('%0300d', id) WHERE id % 7 = 0");
    p.run("UPDATE t SET name = substr(name, 1, 5) WHERE id % 7 = 0");
    p.same("SELECT id, name, note FROM t WHERE id % 97 = 0 ORDER BY id");
    p.same("SELECT name, count(*) FROM t GROUP BY name ORDER BY name LIMIT 30");
    p.finish();
}

#[test]
fn generated_columns_and_triggers() {
    let p = Pair::new("upd-generated");
    p.run("CREATE TABLE g(id INTEGER PRIMARY KEY, a INT, b INT, s INT GENERATED ALWAYS AS (a + b) STORED, v TEXT GENERATED ALWAYS AS ('x' || a) VIRTUAL)");
    p.run("CREATE INDEX g_s ON g(s)");
    p.run("CREATE INDEX g_v ON g(v)");
    p.run("INSERT INTO g(id, a, b) WITH RECURSIVE c(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM c WHERE i < 2000) SELECT i, i, i * 2 FROM c");
    // s and v aren't set, but they follow a: their indexes must change.
    p.run("UPDATE g SET a = a + 1000 WHERE id % 2 = 0");
    p.same("SELECT id, s, v FROM g WHERE s = 3006");
    p.same("SELECT id FROM g WHERE v = 'x1004'");
    p.run("CREATE TABLE log(id, old_b, new_b)");
    p.run("CREATE TRIGGER g_b AFTER UPDATE OF b ON g BEGIN INSERT INTO log VALUES (new.id, old.b, new.b); END");
    p.run("UPDATE g SET b = b - 1 WHERE id < 50");
    p.same("SELECT count(*), sum(old_b - new_b) FROM log");
    p.same("SELECT id, s FROM g WHERE s BETWEEN 10 AND 40 ORDER BY id");
    p.finish();
}

#[test]
fn checks_as_parameters() {
    let p = Pair::new("upd-checks");
    // A column named as a function, a qualified name, a double-quoted word that isn't a column
    // (a string, as SQLite takes it), and the server's strict-mode CHECKs.
    p.run(r#"CREATE TABLE c(id INTEGER PRIMARY KEY, length INT CHECK (length >= 0), name TEXT CONSTRAINT short CHECK (length(name) <= 10), qty INT, kind TEXT CHECK (kind <> "forbidden"), CONSTRAINT q CHECK (c.qty BETWEEN 0 AND 100), CONSTRAINT "phai_int_qty" CHECK ("qty" IS NULL OR (typeof("qty") = 'integer' AND "qty" BETWEEN -2147483648 AND 2147483647)))"#);
    p.run("INSERT INTO c(length, name, qty, kind) WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 500) SELECT i, 'n' || i, i % 100, 'k' FROM n");
    p.run("UPDATE c SET qty = qty + 1 WHERE qty < 99");
    p.run("UPDATE c SET qty = 101 WHERE id = 3");
    p.run("UPDATE c SET name = 'a very long name' WHERE id = 4");
    p.run("UPDATE c SET length = -1 WHERE id = 5");
    p.run("UPDATE c SET kind = 'forbidden' WHERE id = 6");
    p.run("UPDATE c SET kind = 'forbidden' WHERE id = 6");
    p.run("UPDATE OR IGNORE c SET qty = qty + 50");
    p.run("UPDATE c SET qty = '7' WHERE id = 7");
    p.run("UPDATE c SET qty = 7.5 WHERE id = 8");
    p.run("INSERT INTO c(length, name, qty, kind) VALUES (1, 'ok', 5, 'k'), (2, 'too long a name', 5, 'k')");
    p.same("SELECT id, length, name, qty, kind FROM c ORDER BY id");
    p.finish();
}

#[test]
fn foreign_keys_follow() {
    let p = Pair::new("upd-fk");
    p.run("PRAGMA foreign_keys = ON");
    p.run("CREATE TABLE parent(id INTEGER PRIMARY KEY, code TEXT UNIQUE, label TEXT)");
    p.run("CREATE TABLE child(id INTEGER PRIMARY KEY, code TEXT REFERENCES parent(code) ON UPDATE CASCADE, n INT)");
    p.run("INSERT INTO parent VALUES (1, 'a', 'x'), (2, 'b', 'y'), (3, 'c', 'z')");
    p.run("INSERT INTO child VALUES (1, 'a', 1), (2, 'b', 2), (3, 'a', 3)");
    // A column no key holds; then the parent key (cascading), then a child to a key not there.
    p.run("UPDATE parent SET label = label || '!'");
    p.run("UPDATE parent SET code = code || '2' WHERE id = 1");
    p.run("UPDATE child SET code = 'nope' WHERE id = 2");
    p.run("UPDATE child SET n = n * 10");
    p.same("SELECT * FROM parent ORDER BY id");
    p.same("SELECT * FROM child ORDER BY id");
    p.finish();
}

#[test]
fn rows_older_than_a_column() {
    // Rows written before ADD COLUMN hold fewer fields: they read with the new column's default,
    // and an UPDATE writes them whole.
    let p = Pair::new("upd-short");
    p.run("CREATE TABLE s(id INTEGER PRIMARY KEY, a INT, b TEXT)");
    p.run("INSERT INTO s(a, b) WITH RECURSIVE c(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM c WHERE i < 300) SELECT i, 'b' || i FROM c");
    p.run("ALTER TABLE s ADD COLUMN c INT DEFAULT 7");
    p.run("ALTER TABLE s ADD COLUMN d TEXT DEFAULT 'dd'");
    p.run("INSERT INTO s(a, b, c, d) VALUES (1000, 'new', 1, 'x')");
    p.run("UPDATE s SET a = a + 1 WHERE id % 2 = 0");
    p.run("UPDATE s SET c = c + 1 WHERE id % 3 = 0");
    p.same("SELECT * FROM s ORDER BY id");
    p.finish();
}

#[test]
fn big_rows_strict_unique_wal() {
    let p = Pair::new("upd-mixed");
    p.run("PRAGMA journal_mode = WAL");
    p.run("CREATE TABLE b(id INTEGER PRIMARY KEY, code TEXT UNIQUE, body TEXT, n INT NOT NULL) STRICT");
    p.run("INSERT INTO b(code, body, n) WITH RECURSIVE c(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM c WHERE i < 400) SELECT 'c' || i, CASE WHEN i % 5 = 0 THEN printf('%09000d', i) ELSE 'short' || i END, i FROM c");
    // Rows on overflow pages: grown, shrunk, the same size.
    p.run("UPDATE b SET body = body || 'more' WHERE id % 5 = 0");
    p.run("UPDATE b SET body = substr(body, 1, 10) WHERE id % 10 = 0");
    p.run("UPDATE b SET n = n + 1");
    // UNIQUE: an error, then OR IGNORE skipping the rows that would clash.
    p.run("UPDATE b SET code = 'c1' WHERE id = 2");
    p.run("UPDATE OR IGNORE b SET code = 'c' || (id + 1)");
    // STRICT and NOT NULL, two errors in one row: the first column's is reported.
    p.run("UPDATE b SET body = 5, n = NULL WHERE id = 3");
    p.run("UPDATE b SET n = NULL, body = 5 WHERE id = 3");
    p.run("UPDATE b SET n = 'x' WHERE id = 3");
    p.same("SELECT id, code, length(body), substr(body, 1, 12), n FROM b ORDER BY id");
    p.finish();
}
