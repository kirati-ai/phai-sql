//! How fast phai-database writes compared with SQLite:
//! `cargo run --release --example bench_write -- [rows, default 100000] [--wal]`
//! (`--wal`: both files in WAL mode.)
//! One transaction inserting the rows into a table with an index, then an UPDATE and a DELETE of a
//! tenth of them each, each in its own transaction.

use phai_database::{Database, Value};
use rusqlite::Connection;
use std::time::Instant;

fn main() {
    let rows: i64 = std::env::args().skip(1).find_map(|n| n.parse().ok()).unwrap_or(100_000);
    let wal = std::env::args().any(|a| a == "--wal");
    let mode = if wal { "WAL" } else { "DELETE" };
    let dir = std::env::temp_dir();
    let (a, b) = (dir.join("phai-bw-sqlite.db"), dir.join("phai-bw-ours.db"));
    for p in [&a, &b] {
        let _ = std::fs::remove_file(p);
    }
    let words = ["ข้าว", "น้ำ", "ปลา", "ผัก", "ไก่", "หมู", "ไข่", "นม"];
    let name = |i: i64| format!("{}{}", words[(i % 8) as usize], (i * 7919) % 100_000);
    let schema = "CREATE TABLE items(id INTEGER PRIMARY KEY, name TEXT, price REAL); CREATE INDEX items_name ON items(name);";

    let c = Connection::open(&a).unwrap();
    c.execute_batch(&format!("PRAGMA journal_mode = {mode}; {schema}")).unwrap();
    let t = Instant::now();
    c.execute_batch("BEGIN").unwrap();
    {
        let mut st = c.prepare("INSERT INTO items(name, price) VALUES (?1, ?2)").unwrap();
        for i in 0..rows {
            st.execute(rusqlite::params![name(i), i as f64 / 4.0]).unwrap();
        }
    }
    c.execute_batch("COMMIT").unwrap();
    let s_insert = t.elapsed().as_secs_f64() * 1000.0;
    let t = Instant::now();
    c.execute_batch("UPDATE items SET price = price * 2, name = name || 'x' WHERE id % 10 = 0").unwrap();
    let s_update = t.elapsed().as_secs_f64() * 1000.0;
    let t = Instant::now();
    c.execute_batch("DELETE FROM items WHERE id % 10 = 1").unwrap();
    let s_delete = t.elapsed().as_secs_f64() * 1000.0;
    drop(c);

    let db = if wal {
        // phai-database doesn't switch a file to WAL itself yet: SQLite makes it.
        Connection::open(&b).unwrap().execute_batch("PRAGMA journal_mode = WAL").unwrap();
        Database::open_writable(&b).unwrap()
    } else {
        Database::create(&b).unwrap()
    };
    db.execute(schema, &[]).unwrap();
    let t = Instant::now();
    db.execute("BEGIN", &[]).unwrap();
    for i in 0..rows {
        db.execute("INSERT INTO items(name, price) VALUES (?, ?)", &[Value::Text(name(i)), Value::Real(i as f64 / 4.0)]).unwrap();
    }
    db.execute("COMMIT", &[]).unwrap();
    let p_insert = t.elapsed().as_secs_f64() * 1000.0;
    let t = Instant::now();
    db.execute("UPDATE items SET price = price * 2, name = name || 'x' WHERE id % 10 = 0", &[]).unwrap();
    let p_update = t.elapsed().as_secs_f64() * 1000.0;
    let t = Instant::now();
    db.execute("DELETE FROM items WHERE id % 10 = 1", &[]).unwrap();
    let p_delete = t.elapsed().as_secs_f64() * 1000.0;
    drop(db);

    println!("{rows} rows, {mode} mode, ms (SQLite, phai-database):");
    for (what, s, p) in [("insert all, one transaction", s_insert, p_insert), ("update a tenth", s_update, p_update), ("delete a tenth", s_delete, p_delete)] {
        println!("{what:<30} {s:>10.0} {p:>12.0} {:>7.1}x", p / s.max(0.001));
    }
    let c = Connection::open(&b).unwrap();
    let ok: String = c.query_row("PRAGMA integrity_check", [], |r| r.get(0)).unwrap();
    let n: i64 = c.query_row("SELECT count(*) FROM items", [], |r| r.get(0)).unwrap();
    println!("phai-database's file: integrity_check {ok}, {n} rows");
    let size = |p: &std::path::Path| std::fs::metadata(p).map(|m| m.len()).unwrap_or(0) as f64 / 1_048_576.0;
    println!("file sizes: SQLite {:.1} MB, phai-database {:.1} MB", size(&a), size(&b));
}
