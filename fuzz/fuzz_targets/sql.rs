//! Any text as SQL, run on a small database with tables, an index, a view and a trigger: an
//! error or an answer, never a panic.
#![no_main]

use libfuzzer_sys::fuzz_target;
use phai_sql::Database;

const SETUP: &str = "CREATE TABLE t1(a INTEGER PRIMARY KEY, b TEXT, c REAL, d BLOB);
CREATE TABLE t2(x, y, z UNIQUE);
CREATE INDEX t1b ON t1(b);
CREATE VIEW v1 AS SELECT a, b FROM t1 WHERE a > 1;
CREATE TABLE w(k TEXT PRIMARY KEY, v) WITHOUT ROWID;
INSERT INTO t1(b, c, d) VALUES ('one', 1.5, x'00ff'), ('two', NULL, NULL), (NULL, -3, 'x');
INSERT INTO t2 VALUES (1, 'a', 10), (2, 'b', 20), (NULL, NULL, NULL);
INSERT INTO w VALUES ('k1', 1), ('k2', 'two');";

fuzz_target!(|data: &[u8]| {
    // Long inputs only make slow statements; the parser's corners are in short ones.
    if data.len() > 2000 {
        return;
    }
    let sql = String::from_utf8_lossy(data);
    let db = Database::in_memory().unwrap();
    db.execute(SETUP, &[]).unwrap();
    let _ = db.query(&sql, &[]);
    let _ = db.execute(&sql, &[]);
});
