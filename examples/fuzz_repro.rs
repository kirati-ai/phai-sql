//! Runs a fuzz input (a damaged file) through the steps of fuzz/fuzz_targets/file.rs, timing
//! each, to find which one is slow or fails. cargo run --release --example fuzz_repro -- <file>
use phai_sql::{Database, MemoryStorage};
use std::time::Instant;

fn main() {
    let path = std::env::args().nth(1).expect("a file");
    let data = std::fs::read(path).unwrap();
    let t = Instant::now();
    let Ok(db) = Database::from_storage(Box::new(MemoryStorage::new(data)), 64) else { println!("not opened"); return };
    println!("open {:?}", t.elapsed());
    let t = Instant::now();
    let r = db.query("PRAGMA integrity_check", &[]);
    println!("integrity_check {:?} {:?}", t.elapsed(), r.map(|r| r.rows.len()));
    for tb in db.tables() {
        let t = Instant::now();
        let r = db.query(&format!("SELECT * FROM \"{}\" LIMIT 200", tb.name), &[]);
        println!("select {} {:?} {:?}", tb.name, t.elapsed(), r.map(|r| r.rows.len()));
        let t = Instant::now();
        let n = db.rows(&tb.name).map(|r| r.take(200).count());
        println!("rows {} {:?} {:?}", tb.name, t.elapsed(), n);
    }
    for i in db.indexes() {
        let t = Instant::now();
        let n = db.index_entries(&i.name).map(|e| e.take(200).count());
        println!("entries {} {:?} {:?}", i.name, t.elapsed(), n);
    }
    if let Some(tb) = db.tables().first() {
        let t = Instant::now();
        let r = db.execute(&format!("DELETE FROM \"{}\" WHERE rowid % 3 = 0", tb.name), &[]);
        println!("delete {:?} {:?}", t.elapsed(), r);
        let t = Instant::now();
        let r = db.execute("CREATE TABLE IF NOT EXISTS fuzz_new(x)", &[]);
        println!("create {:?} {:?}", t.elapsed(), r);
        let t = Instant::now();
        let r = db.execute("INSERT INTO fuzz_new VALUES (randomblob(3000))", &[]);
        println!("insert {:?} {:?}", t.elapsed(), r);
    }
}
