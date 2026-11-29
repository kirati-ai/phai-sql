//! What the Key Slots window does to a file, apart from the window (so it is tested): a file put
//! under key slots - from plain, or from one password - a person added or removed, the Windows
//! user added, the file re-keyed. phai-sql's KeySlots does the cryptography (Argon2id and
//! AES-256-GCM per slot, a MAC over the whole `-keys` file); this only puts the steps together and
//! forgets the file key engine.rs kept whenever the slots change.

use std::path::Path;

use crate::engine;
use phai_sql::{Database, Key, KeySlots, SlotInfo};

/// How a file is locked now.
#[derive(Clone, Debug, PartialEq)]
pub enum State {
    Plain,
    /// Encrypted with one password (SQLCipher's own way), no slots.
    Password,
    Slots(Vec<SlotInfo>),
}

pub fn state(path: &str, password: &str) -> Result<State, String> {
    if engine::has_slots(path) {
        return KeySlots::load(Path::new(path)).map(|s| State::Slots(s.list())).map_err(|e| e.to_string());
    }
    Ok(if password.is_empty() { State::Plain } else { State::Password })
}

/// The file key an unlocked slot gives (the connection's password, or the Windows user).
fn unlocked(path: &str, password: &str) -> Result<Key, String> {
    engine::key_for(path, password)?.ok_or_else(|| "the file has no key".to_string())
}

/// The file put under key slots: a random file key, a slot for `person` with `new_password`, a
/// recovery slot. A plain file is encrypted with the file key; one under a single password is
/// re-keyed to it. Gives the recovery key's text, to be shown once. When the file can't be
/// re-keyed, the slots just made are taken away again: the file stays as it was.
pub fn set_up(path: &str, old_password: &str, person: &str, new_password: &str) -> Result<String, String> {
    if engine::has_slots(path) {
        return Err("the file has key slots already".into());
    }
    let p = Path::new(path);
    let (_, key, recovery) = KeySlots::create(p, person, new_password).map_err(|e| e.to_string())?;
    let done = if old_password.is_empty() { Database::encrypt_file(p, &key) } else { Database::rekey_file(p, &Key::Password(old_password.into()), &key) };
    if let Err(e) = done {
        let _ = std::fs::remove_file(KeySlots::path_for(p));
        return Err(e.to_string());
    }
    engine::forget(path);
    Ok(recovery)
}

pub fn add_person(path: &str, password: &str, person: &str, person_password: &str) -> Result<(), String> {
    let key = unlocked(path, password)?;
    let mut s = KeySlots::load(Path::new(path)).map_err(|e| e.to_string())?;
    if s.list().iter().any(|x| x.name.eq_ignore_ascii_case(person)) {
        return Err(format!("{person} has a slot already"));
    }
    s.add_password(&key, person, person_password).map_err(|e| e.to_string())
}

/// The Windows user signed in now, named `name`: they open the file without typing.
pub fn add_windows_user(path: &str, password: &str, name: &str) -> Result<(), String> {
    let key = unlocked(path, password)?;
    let mut s = KeySlots::load(Path::new(path)).map_err(|e| e.to_string())?;
    s.add_windows_user(&key, name).map_err(|e| e.to_string())
}

pub fn remove(path: &str, password: &str, name: &str) -> Result<(), String> {
    let key = unlocked(path, password)?;
    let mut s = KeySlots::load(Path::new(path)).map_err(|e| e.to_string())?;
    s.remove(&key, name).map_err(|e| e.to_string())?;
    engine::forget(path);
    Ok(())
}

/// A new file key for the file and its slots as one change: `person` with `new_password`, and a
/// new recovery key (its text given back); everyone else is added again afterwards.
pub fn rekey(path: &str, password: &str, person: &str, new_password: &str) -> Result<String, String> {
    let key = unlocked(path, password)?;
    let mut s = KeySlots::load(Path::new(path)).map_err(|e| e.to_string())?;
    let recovery = s.rekey(Path::new(path), &key, person, new_password).map_err(|e| e.to_string())?;
    engine::forget(path);
    Ok(recovery)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source::tests::{scratch, sqlite_says};
    use crate::source::file;

    /// A plain file put under key slots, a person added, the first removed, the file re-keyed -
    /// each password opening it or not as it should, the rows kept throughout.
    #[test]
    fn a_file_under_key_slots_from_start_to_rekey() {
        let path = scratch("slots");
        file(&path, None).query(None, "CREATE TABLE t (a TEXT); INSERT INTO t VALUES ('ไผ่')").unwrap();
        assert_eq!(state(&path, "").unwrap(), State::Plain);
        let recovery = set_up(&path, "", "somchai", "first-pass-1").unwrap();
        assert!(!recovery.is_empty());
        assert!(matches!(state(&path, "first-pass-1").unwrap(), State::Slots(s) if s.len() == 2));
        assert!(file(&path, None).test().is_err(), "no longer opens without a key");
        let rows = |pw: &str| file(&path, Some(pw)).query(None, "SELECT a FROM t").map(|g| g.rows);
        assert_eq!(rows("first-pass-1").unwrap(), vec![vec!["ไผ่".to_string()]]);
        add_person(&path, "first-pass-1", "malee", "second-pass-2").unwrap();
        assert!(add_person(&path, "first-pass-1", "Malee", "x-pass-333").is_err(), "a name once");
        assert_eq!(rows("second-pass-2").unwrap().len(), 1);
        remove(&path, "second-pass-2", "somchai").unwrap();
        assert!(rows("first-pass-1").is_err(), "somchai's password opens nothing now");
        assert!(remove(&path, "second-pass-2", "malee").is_err(), "the last person stays");
        let recovery2 = rekey(&path, "second-pass-2", "malee", "third-pass-3").unwrap();
        assert_ne!(recovery, recovery2);
        assert!(rows("second-pass-2").is_err());
        assert_eq!(rows("third-pass-3").unwrap(), vec![vec!["ไผ่".to_string()]]);
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(KeySlots::path_for(Path::new(&path)));
    }

    /// A file under one password moves to key slots, and the old password opens it no more.
    #[test]
    fn a_password_file_moves_to_key_slots() {
        let path = scratch("pw-to-slots");
        file(&path, Some("old-secret")).query(None, "CREATE TABLE t (a); INSERT INTO t VALUES (1)").unwrap();
        assert_eq!(state(&path, "old-secret").unwrap(), State::Password);
        set_up(&path, "old-secret", "admin", "new-secret-1").unwrap();
        assert!(file(&path, Some("old-secret")).test().is_err());
        assert_eq!(file(&path, Some("new-secret-1")).query(None, "SELECT a FROM t").unwrap().rows, vec![vec!["1".to_string()]]);
        // A plain file SQLite can read again after it is decrypted with the file key: the
        // encryption is SQLCipher 4's, not phai-sql's own.
        let key = engine::key_for(&path, "new-secret-1").unwrap().unwrap();
        Database::decrypt_file(Path::new(&path), &key).unwrap();
        assert_eq!(sqlite_says(&path), "ok");
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(KeySlots::path_for(Path::new(&path)));
    }
}
