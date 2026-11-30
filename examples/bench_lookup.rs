//! Point lookups by id, one statement each: how much of each is starting the read (WAL mode, a
//! read lock per statement) and how much the lookup itself (the same lookups inside one BEGIN).
//! `cargo run --release --example bench_lookup -- [rows] [lookups]`, or `-- literal [rows]` for
//! INSERTs written out with their values.

use phai_sql::{Database, Value};
use rusqlite::Connection;
use std::time::Instant;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(String::as_str) == Some("literal") {
        literal_inserts(args.get(2).and_then(|n| n.parse().ok()).unwrap_or(100_000));
        return;
    }
    let rows: i64 = args.get(1).and_then(|n| n.parse().ok()).unwrap_or(100_000);
    let n: i64 = args.get(2).and_then(|n| n.parse().ok()).unwrap_or(20_000);
    for wal in [true, false] {
        let mode = if wal { "WAL" } else { "rollback" };
        let dir = std::env::temp_dir();
        let (a, b) = (dir.join("phai-lookup-sqlite.db"), dir.join("phai-lookup-ours.db"));
        for p in [&a, &b] {
            for ext in ["", "-wal", "-shm", "-journal"] {
                let _ = std::fs::remove_file(format!("{}{ext}", p.display()));
            }
        }
        let c = Connection::open(&a).unwrap();
        if wal {
            c.query_row("PRAGMA journal_mode = WAL", [], |_| Ok(())).unwrap();
        }
        c.execute_batch("CREATE TABLE items(id INTEGER PRIMARY KEY, name TEXT, price REAL)").unwrap();
        c.execute_batch("BEGIN").unwrap();
        for i in 1..=rows {
            c.execute("INSERT INTO items VALUES (?1, ?2, ?3)", rusqlite::params![i, format!("item-{i}"), i as f64 / 10.0]).unwrap();
        }
        c.execute_batch("COMMIT").unwrap();
        let db = Database::create(&b).unwrap();
        if wal {
            db.execute("PRAGMA journal_mode = WAL", &[]).unwrap();
        }
        db.execute("CREATE TABLE items(id INTEGER PRIMARY KEY, name TEXT, price REAL)", &[]).unwrap();
        db.execute("BEGIN", &[]).unwrap();
        for i in 1..=rows {
            db.execute("INSERT INTO items VALUES (?, ?, ?)", &[Value::Integer(i), Value::Text(format!("item-{i}")), Value::Real(i as f64 / 10.0)]).unwrap();
        }
        db.execute("COMMIT", &[]).unwrap();

        let q = "SELECT name, price FROM items WHERE id = ?";
        let mut st = c.prepare(q).unwrap();
        let sqlite = |st: &mut rusqlite::Statement| {
            let t = Instant::now();
            for i in 0..n {
                let id = 1 + (i * 37) % rows;
                let _: Vec<(String, f64)> = st.query_map([id], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().map(|r| r.unwrap()).collect();
            }
            t.elapsed().as_secs_f64() * 1e6 / n as f64
        };
        let ours = || {
            let t = Instant::now();
            for i in 0..n {
                let id = 1 + (i * 37) % rows;
                db.query(q, &[Value::Integer(id)]).unwrap();
            }
            t.elapsed().as_secs_f64() * 1e6 / n as f64
        };
        let best = |f: &mut dyn FnMut() -> f64| (0..5).map(|_| f()).fold(f64::MAX, f64::min);
        let s_auto = best(&mut || sqlite(&mut st));
        c.execute_batch("BEGIN").unwrap();
        let s_txn = best(&mut || sqlite(&mut st));
        c.execute_batch("COMMIT").unwrap();
        let o_auto = best(&mut || ours());
        db.execute("BEGIN", &[]).unwrap();
        let o_txn = best(&mut || ours());
        db.execute("COMMIT", &[]).unwrap();
        println!("{mode:<8} µs per lookup  SQLite: {s_auto:5.2} alone, {s_txn:5.2} in BEGIN | phai-sql: {o_auto:5.2} alone, {o_txn:5.2} in BEGIN");
    }
}

/// INSERTs written out with their values (no parameters), as PHP without prepare and dump
/// imports send them: each one a new SQL text. `bench_lookup -- literal [rows]`
fn literal_inserts(rows: i64) {
    let dir = std::env::temp_dir();
    let (a, b) = (dir.join("phai-lit-sqlite.db"), dir.join("phai-lit-ours.db"));
    for p in [&a, &b] {
        for ext in ["", "-wal", "-shm", "-journal"] {
            let _ = std::fs::remove_file(format!("{}{ext}", p.display()));
        }
    }
    let sql = |i: i64| format!("INSERT INTO items(id, name, price) VALUES ({i}, 'item-{i}', {}.5)", i % 1000);
    let c = Connection::open(&a).unwrap();
    c.execute_batch("CREATE TABLE items(id INTEGER PRIMARY KEY, name TEXT, price REAL); BEGIN").unwrap();
    let t = Instant::now();
    for i in 1..=rows {
        c.execute(&sql(i), []).unwrap();
    }
    let s = t.elapsed().as_secs_f64();
    c.execute_batch("COMMIT").unwrap();
    let db = Database::create(&b).unwrap();
    db.execute("CREATE TABLE items(id INTEGER PRIMARY KEY, name TEXT, price REAL)", &[]).unwrap();
    db.execute("BEGIN", &[]).unwrap();
    let t = Instant::now();
    for i in 1..=rows {
        db.execute(&sql(i), &[]).unwrap();
    }
    let o = t.elapsed().as_secs_f64();
    db.execute("COMMIT", &[]).unwrap();
    println!("{rows} literal INSERTs in one transaction: SQLite {s:.3} s, phai-sql {o:.3} s ({:.2}x)", o / s);
}
