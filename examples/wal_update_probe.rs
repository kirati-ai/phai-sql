//! Where a WAL-mode UPDATE spends its time: the statement and its commit, then the checkpoint,
//! each timed apart, for SQLite and phai-database. `wal_update_probe [rows, default 100000]`
use phai_database::{Database, Value};
use rusqlite::Connection;
use std::time::Instant;

fn main() {
    let rows: i64 = std::env::args().nth(1).and_then(|n| n.parse().ok()).unwrap_or(100_000);
    let dir = std::env::temp_dir();
    let (a, b) = (dir.join("phai-wup-sqlite.db"), dir.join("phai-wup-ours.db"));
    for p in [&a, &b] {
        for ext in ["", "-wal", "-shm", "-journal"] {
            let _ = std::fs::remove_file(format!("{}{ext}", p.display()));
        }
    }
    let schema = "CREATE TABLE items(id INTEGER PRIMARY KEY, name TEXT, price REAL); CREATE INDEX items_name ON items(name);";
    let name = |i: i64| format!("ชื่อ{}", (i * 7919) % 100_000);
    let c = Connection::open(&a).unwrap();
    c.execute_batch(&format!("PRAGMA journal_mode = WAL; PRAGMA wal_autocheckpoint = 0; {schema} BEGIN;")).unwrap();
    for i in 0..rows {
        c.execute("INSERT INTO items(name, price) VALUES (?1, ?2)", rusqlite::params![name(i), i as f64 / 4.0]).unwrap();
    }
    c.execute_batch("COMMIT; PRAGMA wal_checkpoint(PASSIVE);").unwrap();
    let db = Database::create(&b).unwrap();
    db.execute(&format!("PRAGMA journal_mode = WAL; PRAGMA wal_autocheckpoint = 0; {schema} BEGIN;"), &[]).unwrap();
    for i in 0..rows {
        db.execute("INSERT INTO items(name, price) VALUES (?, ?)", &[Value::Text(name(i)), Value::Real(i as f64 / 4.0)]).unwrap();
    }
    db.execute("COMMIT; PRAGMA wal_checkpoint(PASSIVE);", &[]).unwrap();
    let upd = "UPDATE items SET price = price * 2, name = name || 'x' WHERE id % 10 = 0";
    let t = Instant::now();
    c.execute_batch(upd).unwrap();
    let s_upd = t.elapsed().as_secs_f64() * 1000.0;
    let t = Instant::now();
    c.execute_batch("PRAGMA wal_checkpoint(PASSIVE)").unwrap();
    let s_ck = t.elapsed().as_secs_f64() * 1000.0;
    let t = Instant::now();
    db.execute(upd, &[]).unwrap();
    let p_upd = t.elapsed().as_secs_f64() * 1000.0;
    let frames = db.query("PRAGMA wal_checkpoint", &[]);
    let p_ck = t.elapsed().as_secs_f64() * 1000.0 - p_upd;
    let f = std::fs::metadata(format!("{}-wal", b.display())).map(|m| m.len() / 4120).unwrap_or(0);
    let g = std::fs::metadata(format!("{}-wal", a.display())).map(|m| m.len() / 4120).unwrap_or(0);
    println!("UPDATE a tenth, ms        SQLite  phai-database");
    println!("statement and commit   {s_upd:>9.1} {p_upd:>14.1}");
    println!("checkpoint             {s_ck:>9.1} {p_ck:>14.1}   ({:?})", frames.map(|r| r.rows));
    println!("frames in the WAL      {g:>9} {f:>14}");
}
