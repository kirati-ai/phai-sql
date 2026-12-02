//! Stage 4.5, encryption (first part): files in SQLCipher 4's format, made and read by
//! phai-sql. Checking them against SQLCipher itself is still to do (see HANDOFF.md).

use phai_sql::{Database, Key, Value};

fn temp(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join("phai-sql-tests");
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join(format!("{}-enc-{name}.db", std::process::id()));
    for ext in ["", "-wal", "-shm", "-journal"] {
        let _ = std::fs::remove_file(format!("{}{ext}", p.display()));
    }
    p
}

#[test]
fn encrypted_round_trip_wrong_key_and_tampering() {
    let p = temp("basic");
    let key = Key::Password("phai-secret-1".into());
    {
        let db = Database::create_encrypted(&p, &key).unwrap();
        db.execute("CREATE TABLE t(id INTEGER PRIMARY KEY, name TEXT, price REAL); CREATE INDEX t_name ON t(name);", &[]).unwrap();
        db.execute("BEGIN", &[]).unwrap();
        for i in 0..2000 {
            db.execute("INSERT INTO t(name, price) VALUES (?, ?)", &[Value::Text(format!("ลับมาก{i}")), Value::Real(i as f64 / 4.0)]).unwrap();
        }
        db.execute("COMMIT", &[]).unwrap();
        db.execute("UPDATE t SET name = name || 'x' WHERE id % 3 = 0; DELETE FROM t WHERE id % 7 = 0;", &[]).unwrap();
    }
    // Nothing readable on the disk: not the header, not the text.
    let bytes = std::fs::read(&p).unwrap();
    assert!(!bytes.starts_with(b"SQLite format 3"));
    assert!(!bytes.windows("ลับมาก".len()).any(|w| w == "ลับมาก".as_bytes()));
    // Open again with the key: the rows are there.
    let db = Database::open_encrypted(&p, &key).unwrap();
    let r = db.query("SELECT count(*), sum(price) FROM t", &[]).unwrap();
    assert_eq!(r.rows[0][0], Value::Integer(2000 - 2000 / 7));
    assert_eq!(db.query("SELECT count(*) FROM t WHERE name LIKE '%x'", &[]).unwrap().rows[0][0], Value::Integer((1..=2000).filter(|i| i % 3 == 0 && i % 7 != 0).count() as i64));
    drop(db);
    // Wrong key, no key, raw key of the wrong kind: refused.
    assert!(Database::open_encrypted(&p, &Key::Password("wrong".into())).is_err());
    assert!(Database::open(&p).is_err());
    assert!(Database::open_encrypted(&p, &Key::Raw([0; 32])).is_err());
    // A flipped bit in a page is tampering, never data.
    let mut bad = bytes.clone();
    bad[4096 * 3 + 100] ^= 1;
    let q = temp("tampered");
    std::fs::write(&q, &bad).unwrap();
    let db = Database::open_encrypted(&q, &key).unwrap();
    // (price is in no index: the table itself is read, as SQLite would read it.)
    assert!(db.query("SELECT sum(length(name)), sum(price) FROM t", &[]).is_err());
}

#[test]
fn encrypted_wal_mode() {
    let p = temp("wal");
    let key = Key::Raw([0x5a; 32]);
    {
        let db = Database::create_encrypted(&p, &key).unwrap();
        db.execute("PRAGMA journal_mode = WAL; PRAGMA wal_autocheckpoint = 0; CREATE TABLE t(x);", &[]).unwrap();
        for i in 0..300 {
            db.execute("INSERT INTO t VALUES (?)", &[Value::Text(format!("ความลับ{i}"))]).unwrap();
        }
        let wal = std::fs::read(format!("{}-wal", p.display())).unwrap();
        assert!(!wal.windows("ความลับ".len()).any(|w| w == "ความลับ".as_bytes()), "plain text in the -wal");
        db.execute("PRAGMA wal_checkpoint(TRUNCATE)", &[]).unwrap();
        db.execute("INSERT INTO t VALUES ('หลัง checkpoint')", &[]).unwrap();
    }
    let db = Database::open_encrypted(&p, &key).unwrap();
    assert_eq!(db.query("SELECT count(*) FROM t", &[]).unwrap().rows[0][0], Value::Integer(301));
}

/// A plain file encrypted where it is, then decrypted again: every row, index, view, AUTOINCREMENT
/// counter and the header's user_version survive, and SQLite reads the decrypted file.
#[test]
fn encrypt_and_decrypt_an_existing_file() {
    let p = temp("convert");
    {
        let c = rusqlite::Connection::open(&p).unwrap();
        c.execute_batch(
            "PRAGMA user_version = 42;
             CREATE TABLE a(id INTEGER PRIMARY KEY AUTOINCREMENT, name TEXT UNIQUE, v REAL, b BLOB);
             CREATE INDEX a_v ON a(v);
             CREATE TABLE plain(x, y);
             CREATE VIEW big AS SELECT name FROM a WHERE v > 10;
             WITH RECURSIVE c(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM c WHERE i < 800)
               INSERT INTO a(name, v, b) SELECT 'ชื่อ' || i, i / 4.0, zeroblob(i % 300) FROM c;
             DELETE FROM a WHERE id > 790;
             INSERT INTO plain VALUES (NULL, 'x'), (1.5, x'00ff');",
        )
        .unwrap();
    }
    let rows = |db: &Database| db.query("SELECT id, name, v, length(b) FROM a ORDER BY id", &[]).unwrap().rows;
    let before = rows(&Database::open(&p).unwrap());
    let key = Key::Password("convert-me".into());
    Database::encrypt_file(&p, &key).unwrap();
    assert!(!std::fs::read(&p).unwrap().starts_with(b"SQLite format 3"));
    assert!(Database::open(&p).is_err());
    {
        let db = Database::open_writable_encrypted(&p, &key).unwrap();
        assert_eq!(rows(&db), before);
        assert_eq!(db.header().user_version, 42);
        assert_eq!(db.query("SELECT count(*) FROM big", &[]).unwrap().rows[0][0], Value::Integer(750));
        // The counter went on from 800, not from the largest id left (790).
        db.execute("INSERT INTO a(name) VALUES ('ใหม่')", &[]).unwrap();
        assert_eq!(db.query("SELECT max(id) FROM a", &[]).unwrap().rows[0][0], Value::Integer(801));
        assert!(db.execute("INSERT INTO a(name) VALUES ('ชื่อ5')", &[]).is_err(), "UNIQUE kept");
    }
    Database::decrypt_file(&p, &key).unwrap();
    let c = rusqlite::Connection::open(&p).unwrap();
    let ok: String = c.query_row("PRAGMA integrity_check", [], |r| r.get(0)).unwrap();
    assert_eq!(ok, "ok");
    let n: i64 = c.query_row("SELECT count(*) FROM a", [], |r| r.get(0)).unwrap();
    assert_eq!(n, 791);
    let uv: i64 = c.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
    assert_eq!(uv, 42);
}
