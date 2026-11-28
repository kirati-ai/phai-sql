//! CREATE TABLE ... AS SELECT, UPDATE ... FROM, and OR FAIL / OR ROLLBACK, against SQLite.

mod common;
use common::Pair;

const SCHEMA: &str = "SELECT type, name, tbl_name, sql FROM sqlite_schema ORDER BY type, name";

#[test]
fn create_table_as_select() {
    let p = Pair::new("ctas");
    p.run("CREATE TABLE src(id INTEGER PRIMARY KEY, name TEXT, price REAL, qty INT, note, n NUMERIC)");
    p.run("INSERT INTO src VALUES (1, 'a', 1.5, 2, x'00', '1.0'), (2, 'b', 2.5, 3, NULL, 7), (3, 'c', NULL, NULL, 'x', 'y')");
    p.run("CREATE TABLE copy AS SELECT * FROM src");
    p.run("CREATE TABLE sums AS SELECT name, price * qty AS total, CAST(qty AS TEXT) AS q, 1 AS one, 'k' AS k, upper(name) FROM src WHERE id < 3");
    p.run("CREATE TABLE dup AS SELECT name, name, id AS \"select\", id AS \"with space\" FROM src");
    p.run("CREATE TABLE a_rather_long_table_name AS SELECT id AS first_column, name AS second_column, price AS third_column FROM src");
    p.run("CREATE TABLE empty AS SELECT * FROM src WHERE 0");
    p.run("CREATE TABLE copy AS SELECT 1");
    p.run("CREATE TABLE IF NOT EXISTS copy AS SELECT 1");
    p.same_by_sqlite(SCHEMA);
    for t in ["copy", "sums", "dup", "a_rather_long_table_name", "empty"] {
        p.same(&format!("SELECT rowid, * FROM {t} ORDER BY rowid"));
    }
    p.finish();
}

#[test]
fn update_from() {
    let p = Pair::new("update-from");
    p.run("CREATE TABLE inventory(item TEXT PRIMARY KEY, qty INT)");
    p.run("CREATE TABLE sales(item TEXT, sold INT)");
    p.run("INSERT INTO inventory VALUES ('apple', 10), ('pear', 5), ('plum', 3)");
    p.run("INSERT INTO sales VALUES ('apple', 2), ('pear', 1)");
    p.run("UPDATE inventory SET qty = qty - sales.sold FROM sales WHERE inventory.item = sales.item");
    p.same("SELECT * FROM inventory ORDER BY item");
    p.run("CREATE TABLE price(item TEXT, p REAL)");
    p.run("INSERT INTO price VALUES ('apple', 1.25), ('plum', 9)");
    p.run("UPDATE inventory SET qty = qty * 10 FROM sales, price WHERE inventory.item = sales.item AND price.item = sales.item");
    p.run("UPDATE inventory SET qty = 0 FROM (SELECT item FROM price WHERE p > 5) AS dear WHERE dear.item = inventory.item");
    p.same("SELECT * FROM inventory ORDER BY item");
    p.finish();
}

#[test]
fn or_fail_and_or_rollback() {
    let p = Pair::new("or-fail");
    p.run("CREATE TABLE t(id INTEGER PRIMARY KEY, v TEXT UNIQUE NOT NULL)");
    p.run("INSERT INTO t VALUES (1, 'a'), (5, 'e')");
    // FAIL: the rows before the one that fails stay.
    p.run("INSERT OR FAIL INTO t VALUES (2, 'b'), (3, 'c'), (4, 'a'), (6, 'f')");
    p.same("SELECT * FROM t ORDER BY id");
    p.run("BEGIN");
    p.run("INSERT INTO t VALUES (7, 'g')");
    p.run("UPDATE OR FAIL t SET v = v || 'x' WHERE id IN (2, 3)");
    p.run("UPDATE OR FAIL t SET v = 'e' WHERE id >= 6");
    p.run("COMMIT");
    p.same("SELECT * FROM t ORDER BY id");
    // ROLLBACK: the whole transaction goes.
    p.run("BEGIN");
    p.run("INSERT INTO t VALUES (8, 'h')");
    p.run("INSERT OR ROLLBACK INTO t VALUES (9, NULL)");
    p.run("COMMIT");
    p.same("SELECT * FROM t ORDER BY id");
    p.run("INSERT OR ROLLBACK INTO t VALUES (10, 'j'), (11, 'a')");
    p.same("SELECT * FROM t ORDER BY id");
    p.finish();
}
