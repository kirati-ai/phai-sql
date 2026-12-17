//! Pragmas programs written for SQLite set as they open a file (Phai Browser's storage sets all
//! three for every IndexedDB and Web Storage file): taken, and answered with what phai-sql does.

use phai_sql::{Database, Value};

fn one(db: &Database, sql: &str) -> Value {
    db.query(sql, &[]).unwrap().rows.remove(0).remove(0)
}

#[test]
fn synchronous_mmap_size_and_journal_size_limit() {
    let db = Database::in_memory().unwrap();
    // every commit is synced in full, whatever level is asked
    for level in ["NORMAL", "off", "2", "'full'", "EXTRA"] {
        assert_eq!(one(&db, &format!("PRAGMA synchronous = {level}")), Value::Integer(2));
    }
    assert_eq!(one(&db, "PRAGMA synchronous"), Value::Integer(2));
    assert!(db.query("PRAGMA synchronous = sometimes", &[]).is_err());
    // the file is never mapped
    assert_eq!(one(&db, "PRAGMA mmap_size = 67108864"), Value::Integer(0));
    assert_eq!(one(&db, "PRAGMA mmap_size"), Value::Integer(0));
    // kept as set; -1 (no limit) by default, and below -1 is -1
    assert_eq!(one(&db, "PRAGMA journal_size_limit"), Value::Integer(-1));
    assert_eq!(one(&db, "PRAGMA journal_size_limit = 67108864"), Value::Integer(67108864));
    assert_eq!(one(&db, "PRAGMA journal_size_limit"), Value::Integer(67108864));
    assert_eq!(one(&db, "PRAGMA journal_size_limit = -5"), Value::Integer(-1));
    // with the comment Servo writes after the value
    db.execute("PRAGMA journal_size_limit = 67108864 -- 64 megabytes;", &[]).unwrap();
}
