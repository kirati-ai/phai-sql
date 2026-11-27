//! Key slots: a key for each person in `-keys` beside the encrypted file (Argon2id + AES-GCM, a
//! recovery key, a Windows user through DPAPI), the whole file under a MAC, and re-keying.

use phai_database::{Database, Key, KeySlots, SlotKind, Value};

fn temp(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join("phai-database-tests");
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join(format!("{}-slots-{name}.db", std::process::id()));
    for ext in ["", "-wal", "-shm", "-journal", "-keys", ".rekey"] {
        let _ = std::fs::remove_file(format!("{}{ext}", p.display()));
    }
    p
}

fn count(db: &Database) -> Value {
    db.query("SELECT count(*) FROM t", &[]).unwrap().rows[0][0].clone()
}

#[test]
fn slots_for_people_and_the_recovery_key() {
    let p = temp("people");
    let (_slots, key, recovery) = KeySlots::create(&p, "สมชาย", "correct horse battery").unwrap();
    assert_eq!(recovery.len(), 64 + 15, "{recovery}");
    {
        let db = Database::create_encrypted(&p, &key).unwrap();
        db.execute("CREATE TABLE t(x); INSERT INTO t VALUES ('ลับ'), ('มาก');", &[]).unwrap();
    }
    // Each kind of slot opens it; a wrong password doesn't.
    let slots = KeySlots::load(&p).unwrap();
    let by_pw = slots.unlock_password("correct horse battery").unwrap();
    assert_eq!(count(&Database::open_encrypted(&p, &by_pw).unwrap()), Value::Integer(2));
    let by_rec = slots.unlock_recovery(&recovery.to_lowercase()).unwrap();
    assert_eq!(count(&Database::open_encrypted(&p, &by_rec).unwrap()), Value::Integer(2));
    assert!(slots.unlock_password("wrong").is_err());
    assert!(slots.unlock_recovery(&"0".repeat(64)).is_err());
    // Someone unlocked adds a person; they open it with their own password.
    let mut slots = KeySlots::load(&p).unwrap();
    slots.add_password(&by_pw, "สมหญิง", "another long phrase").unwrap();
    assert!(slots.add_password(&Key::Raw([0; 32]), "intruder", "x").is_err(), "a wrong file key can't add slots");
    let slots = KeySlots::load(&p).unwrap();
    let names: Vec<(String, SlotKind)> = slots.list().into_iter().map(|s| (s.name, s.kind)).collect();
    assert_eq!(names, [("สมชาย".into(), SlotKind::Password), ("recovery key".into(), SlotKind::Recovery), ("สมหญิง".into(), SlotKind::Password)]);
    let hers = slots.unlock_password("another long phrase").unwrap();
    assert_eq!(count(&Database::open_encrypted(&p, &hers).unwrap()), Value::Integer(2));
    // Removed: her password opens nothing any more.
    let mut slots = KeySlots::load(&p).unwrap();
    slots.remove(&by_pw, "สมหญิง").unwrap();
    assert!(KeySlots::load(&p).unwrap().unlock_password("another long phrase").is_err());
    // A changed byte anywhere in -keys is found.
    let kp = KeySlots::path_for(&p);
    let good = std::fs::read(&kp).unwrap();
    for at in [20, good.len() / 2, good.len() - 1] {
        let mut bad = good.clone();
        bad[at] ^= 1;
        std::fs::write(&kp, &bad).unwrap();
        let r = KeySlots::load(&p).and_then(|s| s.unlock_password("correct horse battery"));
        assert!(r.is_err(), "a change at byte {at} went unnoticed");
    }
    std::fs::write(&kp, &good).unwrap();
}

#[cfg(windows)]
#[test]
fn a_slot_for_this_windows_user() {
    let p = temp("dpapi");
    let (mut slots, key, _) = KeySlots::create(&p, "owner", "a pass phrase here").unwrap();
    drop(Database::create_encrypted(&p, &key).unwrap());
    assert!(slots.unlock_windows_user().is_err());
    slots.add_windows_user(&key, "this computer").unwrap();
    let k = KeySlots::load(&p).unwrap().unlock_windows_user().unwrap();
    Database::open_encrypted(&p, &k).unwrap();
}

#[test]
fn rekey_after_removing_someone() {
    let p = temp("rekey");
    let (mut slots, old, _) = KeySlots::create(&p, "owner", "owner pass phrase").unwrap();
    {
        let db = Database::create_encrypted(&p, &old).unwrap();
        db.execute("PRAGMA journal_mode = WAL; CREATE TABLE t(x);", &[]).unwrap();
        for i in 0..500 {
            db.execute("INSERT INTO t VALUES (?)", &[Value::Text(format!("แถว{i}"))]).unwrap();
        }
    }
    slots.add_password(&old, "leaver", "leaver pass phrase").unwrap();
    slots.remove(&old, "leaver").unwrap();
    let new = Key::Raw([0x42; 32]);
    Database::rekey_file(&p, &old, &new).unwrap();
    let recovery = slots.replace_after_rekey(&new, "owner", "owner pass phrase").unwrap();
    // The old key opens nothing; the new one, through the slots, opens everything.
    assert!(Database::open_encrypted(&p, &old).is_err());
    let k = KeySlots::load(&p).unwrap().unlock_password("owner pass phrase").unwrap();
    let db = Database::open_writable_encrypted(&p, &k).unwrap();
    assert_eq!(count(&db), Value::Integer(500));
    db.execute("INSERT INTO t VALUES ('หลัง re-key')", &[]).unwrap();
    drop(db);
    let k = KeySlots::load(&p).unwrap().unlock_recovery(&recovery).unwrap();
    assert_eq!(count(&Database::open_encrypted(&p, &k).unwrap()), Value::Integer(501));
}
