//! Stage 4.5's referee: SQLCipher itself. Files encrypted by phai-sql must open in SQLCipher
//! with the same password or raw key (and pass its cipher_integrity_check), and SQLCipher's files
//! must open in phai-sql, in both journal modes, with both sides writing in turn.
//!
//! SQLCipher comes from DB Browser for SQLite's 32-bit `sqlcipher.dll`, driven by
//! tests/sqlcipher/probe.c built for x86 with Visual Studio. Where either is missing the tests say
//! so and pass without checking.

use phai_sql::{Database, Key, Value};
use std::path::{Path, PathBuf};
use std::process::Command;

const DLL: &str = r"C:\Program Files (x86)\DB Browser for SQLite\sqlcipher.dll";

fn probe_exe() -> Option<PathBuf> {
    if !Path::new(DLL).exists() {
        eprintln!("SKIPPED: no SQLCipher DLL at {DLL}");
        return None;
    }
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("target").join("sqlcipher");
    let exe = dir.join("probe.exe");
    // One build at a time: on a fresh target every test found no probe and built it at once, and
    // one ran the probe while another was still writing it ("cannot find the file").
    static BUILDING: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _one = BUILDING.lock().unwrap_or_else(|e| e.into_inner());
    if !exe.exists() {
        std::fs::create_dir_all(&dir).unwrap();
        let bat = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join("sqlcipher").join("build_probe.bat");
        let ok = Command::new("cmd").arg("/C").arg(&bat).arg(&dir).status().is_ok_and(|s| s.success());
        if !ok || !exe.exists() {
            eprintln!("SKIPPED: couldn't build the x86 probe (Visual Studio's x86 compiler needed)");
            return None;
        }
    }
    Some(exe)
}

/// SQLCipher's answer: the rows printed, or Err with its message.
fn sqlcipher(exe: &Path, db: &Path, key: &str, sql: &[&str]) -> Result<Vec<String>, String> {
    let out = Command::new(exe).arg(DLL).arg(db).arg(key).args(sql).output().unwrap();
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    match lines.pop().as_deref() {
        Some("OK") => Ok(lines),
        Some(e) => Err(e.to_string()),
        None => Err("no output".into()),
    }
}

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join("phai-sql-tests");
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join(format!("{}-sqlc-{name}.db", std::process::id()));
    for ext in ["", "-wal", "-shm", "-journal"] {
        let _ = std::fs::remove_file(format!("{}{ext}", p.display()));
    }
    p
}

fn ours(db: &Database, sql: &str) -> Vec<String> {
    db.query(sql, &[])
        .unwrap()
        .rows
        .iter()
        .map(|r| {
            r.iter()
                .map(|v| match v {
                    Value::Null => "NULL".to_string(),
                    Value::Integer(i) => i.to_string(),
                    Value::Real(f) => {
                        let s = format!("{f}");
                        if s.contains('.') || s.contains('e') { s } else { format!("{s}.0") }
                    }
                    Value::Text(s) => s.clone(),
                    Value::Blob(b) => format!("X'{}'", b.iter().map(|x| format!("{x:02X}")).collect::<String>()),
                })
                .collect::<Vec<_>>()
                .join("|")
        })
        .collect()
}

const SUMMARY: &str = "SELECT count(*), sum(price), group_concat(name, ',') FROM (SELECT * FROM t ORDER BY id)";

#[test]
fn ours_open_in_sqlcipher() {
    let Some(exe) = probe_exe() else { return };
    for (name, key, pragma) in [("pw", Key::Password("phai-secret-1".into()), "'phai-secret-1'".to_string()), ("raw", Key::Raw([0xab; 32]), format!("\"x'{}'\"", "AB".repeat(32)))] {
        let p = temp(name);
        let db = Database::create_encrypted(&p, &key).unwrap();
        db.execute("CREATE TABLE t(id INTEGER PRIMARY KEY, name TEXT, price REAL, b BLOB); CREATE INDEX t_name ON t(name);", &[]).unwrap();
        db.execute("BEGIN", &[]).unwrap();
        for i in 0..3000 {
            db.execute("INSERT INTO t(name, price, b) VALUES (?, ?, zeroblob(?))", &[Value::Text(format!("n{i}")), Value::Real(i as f64 / 4.0), Value::Integer(i % 700)]).unwrap();
        }
        db.execute("COMMIT", &[]).unwrap();
        db.execute("UPDATE t SET name = name || 'x' WHERE id % 3 = 0; DELETE FROM t WHERE id % 7 = 0;", &[]).unwrap();
        let mine = ours(&db, SUMMARY);
        drop(db);
        let theirs = sqlcipher(&exe, &p, &pragma, &[SUMMARY, "PRAGMA cipher_integrity_check", "PRAGMA integrity_check"]).unwrap();
        assert_eq!(theirs, [mine[0].clone(), "ok".to_string()], "{name}");
        // The wrong key: SQLCipher refuses too.
        assert!(sqlcipher(&exe, &p, "'wrong'", &["SELECT count(*) FROM t"]).is_err());
    }
}

#[test]
fn sqlcipher_files_open_here_and_both_write() {
    let Some(exe) = probe_exe() else { return };
    let p = temp("theirs");
    let key = Key::Password("theirs-pw".into());
    sqlcipher(
        &exe,
        &p,
        "'theirs-pw'",
        &["CREATE TABLE t(id INTEGER PRIMARY KEY, name TEXT, price REAL); CREATE INDEX t_name ON t(name);
           WITH RECURSIVE c(i) AS (SELECT 0 UNION ALL SELECT i+1 FROM c WHERE i < 1999) INSERT INTO t(name, price) SELECT 'n'||i, i/4.0 FROM c;"],
    )
    .unwrap();
    // Read here; write here; SQLCipher reads and writes; read here again.
    let db = Database::open_writable_encrypted(&p, &key).unwrap();
    assert_eq!(ours(&db, "SELECT count(*) FROM t"), ["2000"]);
    db.execute("UPDATE t SET price = price * 2 WHERE id % 5 = 0; DELETE FROM t WHERE id % 11 = 0; INSERT INTO t(name, price) VALUES ('phai', 1.5);", &[]).unwrap();
    let mine = ours(&db, SUMMARY);
    drop(db);
    let theirs = sqlcipher(&exe, &p, "'theirs-pw'", &[SUMMARY, "PRAGMA cipher_integrity_check", "PRAGMA integrity_check"]).unwrap();
    assert_eq!(theirs, [mine[0].clone(), "ok".to_string()]);
    sqlcipher(&exe, &p, "'theirs-pw'", &["INSERT INTO t(name, price) VALUES ('sqlcipher', 2.5); UPDATE t SET name = 'z' || name WHERE id % 13 = 0;"]).unwrap();
    let theirs = sqlcipher(&exe, &p, "'theirs-pw'", &[SUMMARY]).unwrap();
    let db = Database::open_encrypted(&p, &key).unwrap();
    assert_eq!(ours(&db, SUMMARY), theirs);
}

#[test]
fn encrypted_wal_files_both_ways() {
    let Some(exe) = probe_exe() else { return };
    let p = temp("wal");
    let key = Key::Raw([0x11; 32]);
    let pragma = format!("\"x'{}'\"", "11".repeat(32));
    {
        let db = Database::create_encrypted(&p, &key).unwrap();
        db.execute("PRAGMA journal_mode = WAL; CREATE TABLE t(id INTEGER PRIMARY KEY, name TEXT, price REAL);", &[]).unwrap();
        for i in 0..400 {
            db.execute("INSERT INTO t(name, price) VALUES (?, ?)", &[Value::Text(format!("w{i}")), Value::Real(i as f64)]).unwrap();
        }
    }
    let theirs = sqlcipher(&exe, &p, &pragma, &["PRAGMA journal_mode", SUMMARY, "PRAGMA cipher_integrity_check", "PRAGMA integrity_check"]).unwrap();
    assert_eq!(theirs[0], "wal");
    let db = Database::open_writable_encrypted(&p, &key).unwrap();
    assert_eq!(ours(&db, SUMMARY)[0], theirs[1]);
    assert_eq!(theirs[2], "ok");
    // SQLCipher writes in WAL mode; we read and write; SQLCipher reads.
    drop(db);
    sqlcipher(&exe, &p, &pragma, &["INSERT INTO t(name, price) VALUES ('from sqlcipher', 0.5)"]).unwrap();
    let db = Database::open_writable_encrypted(&p, &key).unwrap();
    db.execute("INSERT INTO t(name, price) VALUES ('from phai', 0.25)", &[]).unwrap();
    let mine = ours(&db, SUMMARY);
    drop(db);
    assert_eq!(sqlcipher(&exe, &p, &pragma, &[SUMMARY, "PRAGMA integrity_check"]).unwrap(), [mine[0].clone(), "ok".to_string()]);
}

#[test]
fn a_rekeyed_file_opens_in_sqlcipher_with_the_new_key_only() {
    let Some(exe) = probe_exe() else { return };
    let p = temp("rekeyed");
    let old = Key::Password("old-pass".into());
    {
        let db = Database::create_encrypted(&p, &old).unwrap();
        db.execute("CREATE TABLE t(id INTEGER PRIMARY KEY, name TEXT, price REAL);", &[]).unwrap();
        for i in 0..300 {
            db.execute("INSERT INTO t(name, price) VALUES (?, ?)", &[Value::Text(format!("r{i}")), Value::Real(i as f64)]).unwrap();
        }
    }
    let new = Key::Raw([0x77; 32]);
    Database::rekey_file(&p, &old, &new).unwrap();
    let pragma = format!("\"x'{}'\"", "77".repeat(32));
    let theirs = sqlcipher(&exe, &p, &pragma, &["SELECT count(*) FROM t", "PRAGMA cipher_integrity_check", "PRAGMA integrity_check"]).unwrap();
    assert_eq!(theirs, ["300", "ok"]);
    assert!(sqlcipher(&exe, &p, "'old-pass'", &["SELECT count(*) FROM t"]).is_err());
}

#[test]
fn a_plain_file_encrypted_here_opens_in_sqlcipher() {
    let Some(exe) = probe_exe() else { return };
    let p = temp("converted");
    {
        let db = Database::create(&p).unwrap();
        db.execute("CREATE TABLE t(id INTEGER PRIMARY KEY, name TEXT, price REAL); CREATE INDEX t_name ON t(name); CREATE TABLE n(x);", &[]).unwrap();
        for i in 0..400 {
            db.execute("INSERT INTO t(name, price) VALUES (?, ?)", &[Value::Text(format!("c{i}")), Value::Real(i as f64 / 8.0)]).unwrap();
            db.execute("INSERT INTO n VALUES (?)", &[Value::Integer(i)]).unwrap();
        }
    }
    let mine = ours(&Database::open(&p).unwrap(), SUMMARY);
    Database::encrypt_file(&p, &Key::Password("now-secret".into())).unwrap();
    let theirs = sqlcipher(&exe, &p, "'now-secret'", &[SUMMARY, "SELECT count(*), sum(x) FROM n", "PRAGMA cipher_integrity_check", "PRAGMA integrity_check"]).unwrap();
    assert_eq!(theirs, [mine[0].clone(), "400|79800".to_string(), "ok".to_string()]);
}
