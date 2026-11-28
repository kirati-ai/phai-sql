//! TEMP tables, views and indexes (sqlite.org/lang_createtable.html, "temp"), against SQLite:
//! they live in the connection's temporary database, are found before the file's tables of the
//! same name, mix with them in queries, follow the transaction, and never reach the file.

mod common;
use common::Pair;

#[test]
fn temp_tables() {
    let p = Pair::new("temp");
    p.run("CREATE TABLE item(id INTEGER PRIMARY KEY, name TEXT, price REAL)");
    p.run("INSERT INTO item(name, price) VALUES ('a', 1), ('b', 2.5), ('c', 10)");
    p.run("CREATE TEMP TABLE cart(item_id INT, qty INT)");
    p.run("CREATE TEMPORARY TABLE IF NOT EXISTS cart(x)");
    p.run("CREATE INDEX cart_item ON cart(item_id)");
    p.run("INSERT INTO cart VALUES (1, 2), (3, 1), (3, 4)");
    p.same("SELECT item.name, sum(cart.qty * item.price) FROM cart JOIN item ON item.id = cart.item_id GROUP BY item.name ORDER BY 1");
    p.run("INSERT INTO cart SELECT id, 9 FROM item WHERE price > 2");
    p.run("UPDATE cart SET qty = qty + 1 WHERE item_id = 3");
    p.run("DELETE FROM cart WHERE qty > 8");
    p.same("SELECT * FROM cart ORDER BY rowid");
    // A TEMP table hides the file's table of the same name; main.x still names the file's.
    p.run("CREATE TEMP TABLE item(id INTEGER PRIMARY KEY, name TEXT)");
    p.run("INSERT INTO item VALUES (100, 'temp row')");
    p.same("SELECT * FROM item");
    p.same("SELECT * FROM temp.item");
    p.run("DROP TABLE item");
    p.same("SELECT count(*) FROM item");
    // CREATE TEMP TABLE ... AS, a TEMP view, AUTOINCREMENT in TEMP.
    p.run("CREATE TEMP TABLE dear AS SELECT * FROM item WHERE price > 2");
    p.run("CREATE TEMP VIEW dear_names AS SELECT name FROM dear");
    p.same("SELECT * FROM dear_names ORDER BY 1");
    p.run("CREATE TEMP TABLE seq(id INTEGER PRIMARY KEY AUTOINCREMENT, v)");
    p.run("INSERT INTO seq(v) VALUES (1), (2)");
    p.run("DELETE FROM seq");
    p.run("INSERT INTO seq(v) VALUES (3)");
    p.same("SELECT * FROM seq");
    // Transactions: a TEMP table's changes come and go with them.
    p.run("BEGIN");
    p.run("INSERT INTO cart VALUES (2, 7)");
    p.run("INSERT INTO item(name, price) VALUES ('d', 4)");
    p.run("ROLLBACK");
    p.same("SELECT * FROM cart ORDER BY rowid");
    p.run("BEGIN");
    p.run("INSERT INTO cart VALUES (2, 8)");
    p.run("SAVEPOINT s");
    p.run("INSERT INTO cart VALUES (2, 9)");
    p.run("CREATE TEMP TABLE gone(x)");
    p.run("ROLLBACK TO s");
    p.run("COMMIT");
    p.same("SELECT * FROM cart ORDER BY rowid");
    p.run("SELECT * FROM gone");
    p.run("DROP VIEW dear_names");
    p.run("DROP INDEX cart_item");
    p.same("SELECT count(*) FROM cart WHERE item_id = 3");
    p.run("CREATE TABLE plain(x)");
    p.run("INSERT INTO plain VALUES (1)");
    // At the end the file holds the file's tables only (finish compares them, read by SQLite).
    p.finish();
}
