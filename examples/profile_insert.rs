//! Where an INSERT's time goes: a statement that does nothing, an insert without an index, and
//! one with an index, each 100,000 times in one transaction.

use phai_database::{Database, Value};
use std::time::Instant;

fn main() {
    let n = 100_000;
    let dir = std::env::temp_dir();
    let run = |label: &str, schema: &str, sql: &str| {
        let p = dir.join("phai-profile.db");
        let _ = std::fs::remove_file(&p);
        let db = Database::create(&p).unwrap();
        db.execute(schema, &[]).unwrap();
        db.execute("BEGIN", &[]).unwrap();
        let t = Instant::now();
        for i in 0..n {
            db.execute(sql, &[Value::Text(format!("ข้าว{}", (i * 7919) % 100_000)), Value::Real(i as f64)]).unwrap();
        }
        let ms = t.elapsed().as_secs_f64() * 1000.0;
        let t = Instant::now();
        db.execute("COMMIT", &[]).unwrap();
        println!("{label:<40} {ms:>8.0} ms  ({:.1} us each), commit {:.0} ms", ms * 1000.0 / n as f64, t.elapsed().as_secs_f64() * 1000.0);
    };
    run("statement only (UPDATE of no row)", "CREATE TABLE t(id INTEGER PRIMARY KEY, name TEXT, price REAL)", "UPDATE t SET name = ?, price = ? WHERE id = -1");
    run("insert, no index", "CREATE TABLE t(id INTEGER PRIMARY KEY, name TEXT, price REAL)", "INSERT INTO t(name, price) VALUES (?, ?)");
    run("insert, one index", "CREATE TABLE t(id INTEGER PRIMARY KEY, name TEXT, price REAL); CREATE INDEX t_name ON t(name)", "INSERT INTO t(name, price) VALUES (?, ?)");
}
