//! Data safety for AI agents (docs/blueprint.md, "AI agents and private data"): limits per
//! connection, safe mode with the person's confirmation, the audit log `_phai_audit` (also through
//! a power cut at every write), and `backup_to`.

mod common;
use common::{contents, integrity, temp};
use phai_sql::{Database, Key, Value};
use std::time::Duration;

fn filled(name: &str) -> (std::path::PathBuf, Database) {
    let p = temp(name);
    let db = Database::create(&p).unwrap();
    db.execute("CREATE TABLE t(id INTEGER PRIMARY KEY, k TEXT CHECK (length(k) < 50), v BLOB); CREATE INDEX t_k ON t(k);", &[]).unwrap();
    db.execute("INSERT INTO t(k, v) SELECT 'แถว' || value, zeroblob(value % 200) FROM (WITH RECURSIVE s(value) AS (SELECT 1 UNION ALL SELECT value + 1 FROM s WHERE value < 2000) SELECT value FROM s)", &[]).unwrap();
    (p, db)
}

fn count(db: &Database, sql: &str) -> i64 {
    match db.query(sql, &[]).unwrap().rows[0][0] {
        Value::Integer(n) => n,
        ref v => panic!("{v:?}"),
    }
}

#[test]
fn most_rows_per_answer() {
    let (_, db) = filled("ai-rows");
    db.set_max_rows(Some(100));
    assert_eq!(db.query("SELECT id FROM t LIMIT 100", &[]).unwrap().rows.len(), 100);
    let e = db.query("SELECT id FROM t", &[]).unwrap_err().to_string();
    assert!(e.contains("more than 100 rows"), "{e}");
    // The engine's own queries inside a statement (a CHECK here) aren't counted.
    db.set_max_rows(Some(0));
    db.execute("INSERT INTO t(k) VALUES ('ok')", &[]).unwrap();
    assert!(db.execute("INSERT INTO t(k) VALUES ('ยาวเกินห้าสิบตัวอักษร ยาวเกินห้าสิบตัวอักษร ยาวเกินห้าสิบตัว')", &[]).unwrap_err().to_string().contains("CHECK constraint failed"));
    db.set_max_rows(None);
    assert_eq!(count(&db, "SELECT count(*) FROM t"), 2001);
}

#[test]
fn time_per_statement() {
    let (p, db) = filled("ai-time");
    db.set_time_limit(Some(Duration::from_millis(50)));
    let start = std::time::Instant::now();
    let e = db.query("SELECT count(*) FROM t a, t b, t c WHERE a.k < b.k AND b.v = c.v", &[]).unwrap_err().to_string();
    assert!(e.contains("interrupted"), "{e}");
    assert!(start.elapsed() < Duration::from_secs(5), "stopped only after {:?}", start.elapsed());
    // A write stopped halfway is rolled back, whole.
    let e = db.execute("UPDATE t SET v = (SELECT count(*) FROM t a, t b WHERE a.k < b.k AND a.id = t.id)", &[]).unwrap_err().to_string();
    assert!(e.contains("interrupted"), "{e}");
    db.set_time_limit(None);
    assert_eq!(count(&db, "SELECT count(*) FROM t WHERE typeof(v) = 'blob'"), 2000);
    drop(db);
    integrity(&p);
}

#[test]
fn safe_mode_and_the_persons_confirmation() {
    let (p, db) = filled("ai-safe");
    db.execute("CREATE TABLE other(x)", &[]).unwrap();
    db.execute("PRAGMA phai_safe = on", &[]).unwrap();
    assert!(db.safe_mode());
    assert_eq!(db.query("PRAGMA phai_safe", &[]).unwrap().rows[0][0], Value::Integer(1));
    for sql in ["UPDATE t SET k = 'x'", "DELETE FROM t", "DROP TABLE other", "ALTER TABLE t ADD COLUMN n", "VACUUM"] {
        let e = db.execute(sql, &[]).unwrap_err().to_string();
        assert!(e.contains("safe mode"), "{sql}: {e}");
    }
    assert_eq!(db.execute("UPDATE t SET k = 'x' WHERE id = 1", &[]).unwrap(), 1);
    assert_eq!(db.execute("DELETE FROM t WHERE id = 2", &[]).unwrap(), 1);
    // SQL can't turn it off, nor make up a confirmation.
    assert!(db.execute("PRAGMA phai_safe = off", &[]).is_err());
    assert!(db.execute("PRAGMA phai_confirm = '0123456789abcdef'", &[]).is_err());
    // The program's token allows one: it works once.
    let token = db.confirmation_token().unwrap();
    db.execute(&format!("PRAGMA phai_confirm = '{token}'"), &[]).unwrap();
    db.execute("DROP TABLE other", &[]).unwrap();
    assert!(db.execute("ALTER TABLE t ADD COLUMN n", &[]).is_err());
    assert!(db.execute(&format!("PRAGMA phai_confirm = '{token}'"), &[]).is_err());
    db.set_safe_mode(false);
    db.execute("DELETE FROM t WHERE id > 1000", &[]).unwrap();
    assert_eq!(count(&db, "SELECT count(*) FROM t"), 999);
    drop(db);
    integrity(&p);
}

fn audit_lines(db: &Database) -> Vec<String> {
    db.query("SELECT user, statement, rows FROM _phai_audit ORDER BY id", &[]).map(|r| r.rows.iter().map(|r| format!("{:?}", r)).collect()).unwrap_or_default()
}

#[test]
fn the_audit_log() {
    let (p, db) = filled("ai-audit");
    db.set_audit(Some("agent-7"));
    db.execute("UPDATE t SET k = k || '!' WHERE id <= 3", &[]).unwrap();
    db.execute("DELETE FROM t WHERE id = 10", &[]).unwrap();
    db.execute("INSERT INTO t(k) VALUES (?)", &[Value::Text("ใหม่".into())]).unwrap();
    // A rolled-back change, and a failed one, leave no line.
    db.execute("BEGIN; DELETE FROM t WHERE id < 100; ROLLBACK;", &[]).unwrap();
    assert!(db.execute("INSERT INTO t(id, k) VALUES (1, 'dup')", &[]).is_err());
    db.execute("BEGIN; UPDATE t SET v = NULL WHERE id = 5;", &[]).unwrap();
    assert!(db.execute("UPDATE t SET k = 'ยาวเกินห้าสิบตัวอักษร ยาวเกินห้าสิบตัวอักษร ยาวเกินห้าสิบตัว' WHERE id = 6", &[]).is_err());
    db.execute("COMMIT", &[]).unwrap();
    let lines = audit_lines(&db);
    assert_eq!(lines.len(), 4, "{lines:#?}");
    assert!(lines[0].contains("agent-7") && lines[0].contains("UPDATE t SET k") && lines[0].contains("Integer(3)"), "{}", lines[0]);
    assert!(lines[1].contains("Integer(1)") && lines[3].contains("v = NULL"));
    // Statements can't write the log themselves.
    for sql in ["INSERT INTO _phai_audit(at, user, statement, rows) VALUES ('x', 'y', 'z', 0)", "DELETE FROM _phai_audit WHERE id = 1", "UPDATE _phai_audit SET user = 'x'", "DROP TABLE _phai_audit"] {
        assert!(db.execute(sql, &[]).is_err(), "{sql}");
    }
    drop(db);
    integrity(&p);
}

/// A power cut at every write of a transaction on a connection with the audit log on: after each
/// cut, the rows and the log are both from before or both from after.
#[test]
fn the_audit_log_through_a_power_cut() {
    let (base, db) = filled("ai-audit-crash-base");
    db.set_audit(Some("agent"));
    db.execute("UPDATE t SET k = 'เริ่ม' WHERE id = 1", &[]).unwrap();
    drop(db);
    let txn = "BEGIN; UPDATE t SET k = k || 'x' WHERE id % 3 = 0; DELETE FROM t WHERE id % 7 = 0; INSERT INTO t(k, v) VALUES ('ใหม่', randomblob(5000)); COMMIT;";
    let state = |p: &std::path::Path| contents(p);
    let before = state(&base);
    let mut cuts = 0;
    for cut in 0.. {
        let p = temp("ai-audit-crash-run");
        std::fs::copy(&base, &p).unwrap();
        let db = Database::open_writable(&p).unwrap();
        db.set_audit(Some("agent"));
        db.execute("PRAGMA cache_size = 10", &[]).unwrap();
        phai_sql::testing::crash_after(Some(cut));
        let r = db.execute(txn, &[]);
        let crashed = phai_sql::testing::has_crashed();
        phai_sql::testing::crash_after(None);
        drop(db);
        let got = state(&p);
        integrity(&p);
        let lines = got.iter().filter(|l| l.contains("agent")).count();
        if !crashed {
            r.unwrap();
            assert_eq!(lines, 4, "{got:#?}");
            break;
        }
        cuts += 1;
        assert!(got == before || lines == 4, "cut at write {cut}: the log and the rows disagree");
    }
    assert!(cuts > 10, "only {cuts} cuts");
}

#[test]
fn a_backup_of_one_moment() {
    for wal in [false, true] {
        let (p, db) = filled(&format!("ai-backup-{wal}"));
        if wal {
            db.execute("PRAGMA journal_mode = WAL", &[]).unwrap();
            db.set_wal_autocheckpoint(0);
            db.execute("UPDATE t SET k = k || '-wal' WHERE id % 2 = 0", &[]).unwrap();
        }
        let b = temp(&format!("ai-backup-{wal}-copy"));
        db.backup_to(&b).unwrap();
        assert!(db.backup_to(&b).is_err(), "it must not write over a file");
        drop(db);
        integrity(&b);
        assert_eq!(contents(&b), contents(&p));
        let c = rusqlite::Connection::open(&b).unwrap();
        let mode: String = c.query_row("PRAGMA journal_mode", [], |r| r.get(0)).unwrap();
        assert_eq!(mode, "delete");
    }
    // Encrypted: the copy is under the same key.
    let key = Key::Raw([0x33; 32]);
    let p = temp("ai-backup-enc");
    let db = Database::create_encrypted(&p, &key).unwrap();
    db.execute("CREATE TABLE s(x); INSERT INTO s VALUES ('ลับ'), (zeroblob(9000));", &[]).unwrap();
    let b = temp("ai-backup-enc-copy");
    db.backup_to(&b).unwrap();
    let copy = Database::open_encrypted(&b, &key).unwrap();
    assert_eq!(copy.query("SELECT count(*), max(length(x)) FROM s", &[]).unwrap().rows[0], vec![Value::Integer(2), Value::Integer(9000)]);
    assert_eq!(copy.query("PRAGMA integrity_check", &[]).unwrap().rows[0][0], Value::Text("ok".into()));
    assert!(Database::open(&b).is_err(), "the copy must not open without the key");
}
