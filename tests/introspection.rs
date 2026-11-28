//! What tools read to learn a database's shape, against SQLite: SELECT from sqlite_schema /
//! sqlite_master, and PRAGMA table_info, table_xinfo, index_list, index_info, index_xinfo,
//! table_list, database_list, encoding, also as pragma_xxx(...) in FROM.

mod common;
use common::Pair;

fn setup(p: &Pair) {
    p.run("CREATE TABLE shop(id INTEGER PRIMARY KEY, name VARCHAR(50) NOT NULL DEFAULT 'none', price decimal(10, 2) DEFAULT -1, made TEXT DEFAULT CURRENT_TIMESTAMP, n INT DEFAULT (1 + 2), code TEXT COLLATE NOCASE UNIQUE, note)");
    p.run("CREATE TABLE pair(a TEXT, b INT, c, PRIMARY KEY (a, b), UNIQUE (c, a))");
    p.run("CREATE TABLE nr(k TEXT PRIMARY KEY, v BLOB) WITHOUT ROWID");
    p.run("CREATE INDEX shop_price ON shop(price DESC, name COLLATE NOCASE)");
    p.run("CREATE UNIQUE INDEX shop_low ON shop(lower(name)) WHERE note IS NOT NULL");
    p.run("CREATE INDEX nr_v ON nr(v)");
    p.run("CREATE VIEW cheap AS SELECT name, price FROM shop WHERE price < 10");
}

#[test]
fn reading_sqlite_schema() {
    let p = Pair::new("schema-read");
    setup(&p);
    p.same("SELECT type, name, tbl_name, rootpage, sql FROM sqlite_master ORDER BY name");
    p.same("SELECT name FROM sqlite_schema WHERE type = 'table' ORDER BY name");
    p.same("SELECT count(*) FROM sqlite_master WHERE type = 'index' AND tbl_name = 'shop'");
    p.same("SELECT m.name, i.name FROM sqlite_master AS m JOIN sqlite_master AS i ON i.tbl_name = m.name AND i.type = 'index' WHERE m.type = 'table' ORDER BY 1, 2");
    p.same("SELECT rowid, name FROM main.sqlite_master ORDER BY rowid");
    p.run("CREATE TEMP TABLE tt(x)");
    p.same("SELECT type, name, sql FROM sqlite_temp_master");
    p.finish();
}

#[test]
fn pragmas_about_tables_and_indexes() {
    let p = Pair::new("pragma-info");
    setup(&p);
    for t in ["shop", "pair", "nr", "nosuch"] {
        p.same(&format!("PRAGMA table_info({t})"));
        p.same(&format!("PRAGMA table_xinfo({t})"));
        p.same(&format!("SELECT name, \"unique\", origin, partial FROM pragma_index_list('{t}') ORDER BY name"));
    }
    for i in ["shop_price", "shop_low", "sqlite_autoindex_shop_1", "sqlite_autoindex_pair_1", "sqlite_autoindex_pair_2", "nr_v", "nosuch"] {
        p.same(&format!("PRAGMA index_info({i})"));
        p.same(&format!("PRAGMA index_xinfo({i})"));
    }
    p.same("PRAGMA encoding");
    p.same("SELECT name, type, ncol, wr, strict FROM pragma_table_list WHERE schema = 'main' ORDER BY name");
    p.same("SELECT seq, name FROM pragma_database_list");
    // What tools do: each table's columns, through a join.
    p.same("SELECT m.name, c.name, c.type, c.pk FROM sqlite_master AS m JOIN pragma_table_info(m.name) AS c WHERE m.type = 'table' ORDER BY 1, c.cid");
    p.finish();
}
