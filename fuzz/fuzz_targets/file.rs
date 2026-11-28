//! Any bytes as a database file. Whatever they are, phai-sql gives errors, never a panic, a
//! hang or memory without end: the blueprint's "hostile input gives errors, not crashes".
#![no_main]

use libfuzzer_sys::fuzz_target;
use phai_sql::{Database, MemoryStorage};

fuzz_target!(|data: &[u8]| {
    let Ok(db) = Database::from_storage(Box::new(MemoryStorage::new(data.to_vec())), 64) else { return };
    let _ = db.query("PRAGMA integrity_check", &[]);
    for t in db.tables() {
        let q = format!("SELECT * FROM \"{}\" LIMIT 200", t.name.replace('"', "\"\""));
        let _ = db.query(&q, &[]);
        if let Ok(rows) = db.rows(&t.name) {
            for r in rows.take(200) {
                let _ = r;
            }
        }
    }
    for i in db.indexes() {
        if let Ok(e) = db.index_entries(&i.name) {
            for x in e.take(200) {
                let _ = x;
            }
        }
    }
    // And a write on it: what it changes, it must change without a panic.
    if let Some(t) = db.tables().first() {
        let _ = db.execute(&format!("DELETE FROM \"{}\" WHERE rowid % 3 = 0", t.name.replace('"', "\"\"")), &[]);
        let _ = db.execute("CREATE TABLE IF NOT EXISTS fuzz_new(x)", &[]);
        let _ = db.execute("INSERT INTO fuzz_new VALUES (randomblob(3000))", &[]);
    }
});
