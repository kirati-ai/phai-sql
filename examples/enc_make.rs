//! Makes an encrypted file with phai-database, or reads one: `enc_make make|read <path> <password>`
//! (used by hand and by tests/sqlcipher.rs while checking against SQLCipher).
use phai_database::{Database, Key, Value};
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let key = Key::Password(a[3].clone());
    if a[1] == "make" {
        let _ = std::fs::remove_file(&a[2]);
        let db = Database::create_encrypted(&a[2], &key).unwrap();
        db.execute("CREATE TABLE t(id INTEGER PRIMARY KEY, name TEXT, price REAL); CREATE INDEX t_name ON t(name);", &[]).unwrap();
        db.execute("BEGIN", &[]).unwrap();
        for i in 0..500 {
            db.execute("INSERT INTO t(name, price) VALUES (?, ?)", &[Value::Text(format!("n{i}")), Value::Real(i as f64 / 2.0)]).unwrap();
        }
        db.execute("COMMIT", &[]).unwrap();
        println!("made");
    } else {
        let db = Database::open_encrypted(&a[2], &key).unwrap();
        println!("{:?}", db.query("SELECT count(*), sum(price) FROM t", &[]).unwrap().rows);
    }
}
