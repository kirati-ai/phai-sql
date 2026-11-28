//! `COLLATE THAI`: Thai words in dictionary order (a leading vowel counts after the consonant it
//! is written before; tone marks only break ties), for queries. SQLite has no THAI collation, so
//! a table or index stored with it is refused: SQLite couldn't check or write the file.

mod common;
use common::{integrity, temp};
use phai_sql::{Database, Value};

/// As a Thai dictionary orders them (Latin letters first, by their code points).
const ORDER: [&str; 23] = ["Z", "a", "ก", "กก", "กข", "กา", "ก่า", "ก้า", "กำ", "กิ", "เก", "เก่", "แก", "โก", "ไก่", "ข", "ขา", "เขา", "ไข่", "ค", "คน", "ใจ", "ฮา"];

fn words(db: &Database, sql: &str) -> Vec<String> {
    db.query(sql, &[]).unwrap().rows.into_iter().map(|r| match &r[0] {
        Value::Text(t) => t.clone(),
        v => format!("{v:?}"),
    }).collect()
}

#[test]
fn dictionary_order_in_queries() {
    let p = temp("thai-order");
    let db = Database::create(&p).unwrap();
    db.execute("CREATE TABLE w(x TEXT)", &[]).unwrap();
    // Put in reversed, so that the order can only come from the sort.
    for x in ORDER.iter().rev() {
        db.execute("INSERT INTO w VALUES (?)", &[Value::Text(x.to_string())]).unwrap();
    }
    assert_eq!(words(&db, "SELECT x FROM w ORDER BY x COLLATE THAI"), ORDER);
    assert_eq!(words(&db, "SELECT x FROM w ORDER BY x COLLATE THAI DESC"), ORDER.iter().rev().cloned().collect::<Vec<_>>());
    // Byte order is not dictionary order (leading vowels sort last there).
    assert_ne!(words(&db, "SELECT x FROM w ORDER BY x"), ORDER);
    // Comparisons and min / max by it; different texts are never equal.
    assert_eq!(words(&db, "SELECT x FROM w WHERE x COLLATE THAI < 'ข' AND x COLLATE THAI >= 'ก' ORDER BY x COLLATE THAI"), &ORDER[2..15]);
    assert_eq!(words(&db, "SELECT min(x COLLATE THAI) FROM w WHERE x >= 'ก'"), ["ก"]);
    assert_eq!(words(&db, "SELECT max(x COLLATE THAI) FROM w"), ["ฮา"]);
    assert_eq!(words(&db, "SELECT count(*) FROM w WHERE x = 'ก่า' COLLATE THAI"), ["Integer(1)"]);
    assert_eq!(words(&db, "SELECT count(DISTINCT x COLLATE THAI) FROM w"), ["Integer(23)"]);
    drop(db);
    integrity(&p);
}

#[test]
fn not_in_a_stored_table_or_index() {
    let p = temp("thai-schema");
    let db = Database::create(&p).unwrap();
    db.execute("CREATE TABLE w(x TEXT)", &[]).unwrap();
    for sql in ["CREATE TABLE t(x TEXT COLLATE THAI)", "CREATE INDEX w_x ON w(x COLLATE thai)", "ALTER TABLE w ADD COLUMN y TEXT COLLATE \"THAI\""] {
        let e = db.execute(sql, &[]).unwrap_err().to_string();
        assert!(e.contains("COLLATE THAI"), "{sql}: {e}");
    }
    drop(db);
    integrity(&p);
}
