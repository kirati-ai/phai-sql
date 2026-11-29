//! ALTER TABLE RENAME TO, RENAME COLUMN and DROP COLUMN (sqlite.org/lang_altertable.html),
//! against SQLite: the rows, and sqlite_schema's text, must come out the same.

mod common;
use common::Pair;

const SCHEMA: &str = "SELECT type, name, tbl_name, sql FROM sqlite_schema ORDER BY type, name";

#[test]
fn rename_a_table() {
    let p = Pair::new("alter-rename");
    p.run("CREATE TABLE t(id INTEGER PRIMARY KEY AUTOINCREMENT, name TEXT UNIQUE, up INTEGER REFERENCES t(id))");
    p.run("CREATE INDEX t_name ON t(name)");
    p.run("CREATE TABLE child(tid REFERENCES t, other REFERENCES \"T\"(id))");
    p.run("CREATE VIEW v AS SELECT t.name, c.tid FROM t JOIN child AS c ON c.tid = t.id");
    p.run("INSERT INTO t(name) VALUES ('a'), ('b')");
    p.run("ALTER TABLE t RENAME TO items");
    p.same_by_sqlite(SCHEMA);
    p.same("SELECT * FROM items ORDER BY id");
    p.same_by_sqlite("SELECT * FROM sqlite_sequence");
    p.run("INSERT INTO items(name) VALUES ('c')");
    p.same("SELECT * FROM v");
    p.run("ALTER TABLE items RENAME TO child");
    p.run("ALTER TABLE nosuch RENAME TO x");
    p.run("ALTER TABLE items RENAME TO sqlite_x");
    p.run("ALTER TABLE sqlite_sequence RENAME TO x");
    p.finish();
}

#[test]
fn rename_a_column() {
    let p = Pair::new("alter-column");
    p.run("CREATE TABLE p(id INTEGER PRIMARY KEY, code TEXT NOT NULL CHECK (length(code) > 0), price REAL DEFAULT 0, UNIQUE(code))");
    p.run("CREATE INDEX p_price ON p(price DESC, code COLLATE NOCASE)");
    p.run("CREATE TABLE c(pcode TEXT REFERENCES p(code), x)");
    p.run("CREATE VIEW cheap AS SELECT code, price AS cost FROM p WHERE price < 10");
    p.run("INSERT INTO p VALUES (1, 'a', 5), (2, 'b', 50)");
    p.run("ALTER TABLE p RENAME COLUMN code TO sku");
    p.same_by_sqlite(SCHEMA);
    p.run("ALTER TABLE p RENAME price TO amount");
    p.same_by_sqlite(SCHEMA);
    p.same("SELECT * FROM cheap");
    p.same("SELECT sku, amount FROM p ORDER BY id");
    p.run("ALTER TABLE p RENAME COLUMN nope TO x");
    p.run("ALTER TABLE p RENAME COLUMN sku TO amount");
    p.run("ALTER TABLE p RENAME COLUMN amount TO \"the amount\"");
    p.same_by_sqlite(SCHEMA);
    p.run("INSERT INTO p VALUES (3, '', 1)");
    p.finish();
}

#[test]
fn drop_a_column() {
    let p = Pair::new("alter-drop");
    p.run("CREATE TABLE t(id INTEGER PRIMARY KEY, a TEXT, b INTEGER, c BLOB, d TEXT UNIQUE, e INT CHECK (e > 0), f REFERENCES t(id))");
    p.run("CREATE INDEX t_b ON t(b)");
    p.run("CREATE VIEW vc AS SELECT c FROM t");
    p.run("INSERT INTO t VALUES (1, 'one', 10, x'01', 'd1', 1, NULL), (2, 'two', 20, NULL, 'd2', 2, 1)");
    for _ in 0..8 {
        p.run("INSERT INTO t(a, b, c, d, e) SELECT a || 'x', b + 1, c, d || id || '-' || b, e FROM t");
    }
    p.run("ALTER TABLE t DROP COLUMN a");
    p.same_by_sqlite(SCHEMA);
    p.same("SELECT id, b, e FROM t ORDER BY id LIMIT 20");
    // Refused: the PRIMARY KEY, UNIQUE, indexed, in a table's FOREIGN KEY, in a view. (A column's
    // own REFERENCES goes with it.)
    p.run("ALTER TABLE t DROP COLUMN id");
    p.run("ALTER TABLE t DROP COLUMN d");
    p.run("ALTER TABLE t DROP COLUMN b");
    p.run("ALTER TABLE t DROP COLUMN f");
    p.run("CREATE TABLE fk(x, y, FOREIGN KEY (y) REFERENCES t(id))");
    p.run("ALTER TABLE fk DROP COLUMN y");
    p.run("ALTER TABLE t DROP COLUMN c");
    p.run("DROP VIEW vc");
    p.run("ALTER TABLE t DROP c");
    p.run("ALTER TABLE t DROP COLUMN zz");
    p.same_by_sqlite(SCHEMA);
    // A column added later, dropped again; rows written before it was added.
    p.run("ALTER TABLE t ADD COLUMN g TEXT DEFAULT 'gee'");
    p.run("UPDATE t SET g = 'set' WHERE id % 3 = 0");
    p.run("ALTER TABLE t DROP COLUMN g");
    p.run("CREATE TABLE one(x)");
    p.run("ALTER TABLE one DROP COLUMN x");
    p.same_by_sqlite(SCHEMA);
    p.finish();
}

/// ADD COLUMN writes the new column where SQLite does: before the table's constraints (after
/// them is a syntax error SQLite then finds in the file's schema), and the text around it kept as
/// it was, new lines and all. Found by Phai Database Studio's Table Designer.
#[test]
fn add_a_column_before_the_table_constraints() {
    let p = Pair::new("alter-add-constraints");
    p.run("CREATE TABLE c(id INTEGER PRIMARY KEY)");
    p.run("CREATE TABLE \"o\" (
    \"id\" INTEGER PRIMARY KEY AUTOINCREMENT,
    \"cid\" INTEGER,
    CONSTRAINT \"fk\" FOREIGN KEY (\"cid\") REFERENCES \"c\" (\"id\") ON DELETE CASCADE
)");
    p.run("CREATE TABLE u(a, b , UNIQUE (a), CHECK (b > 0))");
    p.run("CREATE TABLE k(a,b,PRIMARY KEY(a,b))");
    p.run("CREATE TABLE plain (
  x TEXT
)");
    p.run("CREATE TABLE \"ไทย\" (\"ชื่อ\" TEXT, unique (\"ชื่อ\"))");
    p.run("INSERT INTO c VALUES (1); INSERT INTO o (cid) VALUES (1); INSERT INTO u VALUES (1, 2)");
    p.run("ALTER TABLE o ADD COLUMN paid INTEGER");
    p.run("ALTER TABLE u ADD COLUMN \"constraint x\" TEXT DEFAULT 'y'");
    p.run("ALTER TABLE k ADD COLUMN c");
    p.run("ALTER TABLE plain ADD COLUMN y INTEGER DEFAULT 0;");
    p.run("ALTER TABLE \"ไทย\" ADD COLUMN \"ราคา\" REAL");
    p.same_by_sqlite(SCHEMA);
    p.same("SELECT * FROM o");
    p.same("SELECT * FROM u");
    p.run("ALTER TABLE o ADD COLUMN again TEXT");
    p.same_by_sqlite(SCHEMA);
    p.finish();
}
