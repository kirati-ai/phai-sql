//! Encrypted databases on the server (docs/server-encryption.md).
//!
//! An encrypted `.phdb` (SQLCipher 4) is opened with its file key, which the server holds in
//! memory once it has it, shared by every connection, and wipes when the database is locked again.
//! It gets the key one of two ways:
//! - **its own slot** (`PHAI ALTER DATABASE x REMEMBER KEY`): a Windows-user slot in the file's
//!   `-keys`, named for the account and computer the server runs as (`server_slot_name`), locked by
//!   Windows (DPAPI) for that account only. The server then opens the database on its own after
//!   every start. Never a person's slot: a server running as a person who has a slot of their own
//!   still waits to be unlocked.
//! - **an owner unlocking it** (`PHAI UNLOCK DATABASE x PASSWORD '...'` or `RECOVERY KEY '...'`):
//!   a password slot, the recovery key, or a file under one password (SQLCipher's own way, no
//!   slots), whose PBKDF2 is worked out once here and the result kept, so each `USE` opens with the
//!   raw key and pays no PBKDF2.
//!
//! Without either, the database is locked: listed, and refused with a clear error.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use zeroize::Zeroize;

use crate::error::{Error, Result};
use crate::file::crypt::{Codec, SALT};
use crate::{Database, Key, KeySlots};

/// The file keys held now, by database file.
static HELD: Mutex<Option<HashMap<PathBuf, [u8; 32]>>> = Mutex::new(None);

fn held<R>(f: impl FnOnce(&mut HashMap<PathBuf, [u8; 32]>) -> R) -> R {
    let mut g = HELD.lock().unwrap_or_else(|e| e.into_inner());
    f(g.get_or_insert_with(HashMap::new))
}

/// How a file is known in `HELD`: on Windows, whose file names ignore case, lower-cased, so
/// `USE SHOP` finds the key `shop` was unlocked with.
pub(crate) fn id(path: &Path) -> PathBuf {
    if cfg!(windows) {
        PathBuf::from(path.to_string_lossy().to_lowercase())
    } else {
        path.to_path_buf()
    }
}

/// The key held for `path`, if any.
fn held_key(path: &Path) -> Option<Key> {
    held(|m| m.get(&id(path)).map(|k| Key::Raw(*k)))
}

fn hold(path: &Path, key: [u8; 32]) {
    held(|m| {
        if let Some(mut old) = m.insert(id(path), key) {
            old.zeroize();
        }
    });
}

/// Whether `path` is an encrypted file: its first 16 bytes are a salt, not SQLite's header. An
/// empty or very short file is a plain one being made.
pub(crate) fn is_encrypted(path: &Path) -> std::io::Result<bool> {
    use std::io::Read;
    let mut f = std::fs::File::open(path)?;
    let mut b = [0u8; SALT];
    let mut n = 0;
    while n < SALT {
        match f.read(&mut b[n..])? {
            0 => break,
            k => n += k,
        }
    }
    Ok(n == SALT && &b != b"SQLite format 3\0")
}

/// The name of this server's own slot: the account and computer it runs as, so a file copied to
/// another server or run under another account is not opened by it.
pub(crate) fn server_slot_name() -> String {
    let host = std::env::var("COMPUTERNAME").or_else(|_| std::env::var("HOSTNAME")).unwrap_or_default();
    let user = std::env::var("USERNAME").or_else(|_| std::env::var("USER")).unwrap_or_default();
    format!("PhaiSQL Server: {host}\\{user}")
}

/// Why a database couldn't be opened.
pub(crate) enum OpenError {
    /// Encrypted, and the server has no key for it now.
    Locked,
    Db(Error),
}

impl From<Error> for OpenError {
    fn from(e: Error) -> OpenError {
        OpenError::Db(e)
    }
}

/// The key the server opens `path` with now: none for a plain file; the one held; else its own
/// slot's, kept from then on.
pub(crate) fn key_for(path: &Path) -> std::result::Result<Option<Key>, OpenError> {
    if !is_encrypted(path).map_err(Error::Io)? {
        return Ok(None);
    }
    if let Some(k) = held_key(path) {
        return Ok(Some(k));
    }
    if KeySlots::path_for(path).exists() {
        let slots = KeySlots::load(path)?;
        if let Ok(Key::Raw(k)) = slots.unlock_windows_user_named(&server_slot_name()) {
            hold(path, k);
            return Ok(Some(Key::Raw(k)));
        }
    }
    Err(OpenError::Locked)
}

/// Opens `path` for reading and writing, with its key when it is encrypted.
pub(crate) fn open(path: &Path) -> std::result::Result<Database, OpenError> {
    Ok(match key_for(path)? {
        Some(k) => Database::open_writable_encrypted(path, &k)?,
        None => Database::open_writable(path)?,
    })
}

/// What an owner unlocks with.
pub(crate) enum Secret<'a> {
    Password(&'a str),
    Recovery(&'a str),
}

/// Unlocks `path`: its slots with the password or the recovery key, or, with no slots, the file's
/// one password. The key is tried on the file before it is kept.
pub(crate) fn unlock(path: &Path, secret: Secret) -> Result<()> {
    if !is_encrypted(path)? {
        return Err(Error::Sql("this database is not encrypted".into()));
    }
    let raw = if KeySlots::path_for(path).exists() {
        let slots = KeySlots::load(path)?;
        let k = match secret {
            Secret::Password(p) => slots.unlock_password(p)?,
            Secret::Recovery(r) => slots.unlock_recovery(r)?,
        };
        let Key::Raw(raw) = k else { return Err(Error::Sql("a slot gives a raw key".into())) };
        raw
    } else {
        let Secret::Password(p) = secret else {
            return Err(Error::Sql("this database has no key slots, so no recovery key: it opens with its password".into()));
        };
        let mut salt = [0u8; SALT];
        salt.copy_from_slice(&std::fs::read(path)?[..SALT]);
        Codec::raw_key(&Key::Password(p.to_string()), &salt)
    };
    // A wrong password for a file without slots is found here: page 1's HMAC fails.
    Database::open_encrypted(path, &Key::Raw(raw)).map_err(|_| Error::Sql("that password doesn't open this database".into()))?;
    hold(path, raw);
    Ok(())
}

/// Forgets the key of `path` (wiped): new connections can't open it until it is unlocked again.
/// Gives whether a key was held.
pub(crate) fn lock(path: &Path) -> bool {
    held(|m| m.remove(&id(path)).map(|mut k| k.zeroize()).is_some())
}

/// Adds this server's own slot to `path`, unlocked now, so it opens after every start.
pub(crate) fn remember(path: &Path) -> Result<()> {
    let key = held_key(path).ok_or_else(|| Error::Sql("unlock the database first (PHAI UNLOCK DATABASE)".into()))?;
    if !KeySlots::path_for(path).exists() {
        return Err(Error::Sql("this database is under one password, with no key slots: put it under key slots first (Phai Database Studio: Key slots), then REMEMBER KEY".into()));
    }
    if !cfg!(windows) {
        return Err(Error::Unsupported("a server's own key on this system: not yet (Windows only for now)".into()));
    }
    let mut slots = KeySlots::load(path)?;
    slots.add_windows_user(&key, &server_slot_name())
}

/// Removes this server's own slot from `path`: after the next start it waits to be unlocked.
/// The key held now stays until LOCK.
pub(crate) fn forget(path: &Path) -> Result<()> {
    let key = match held_key(path) {
        Some(k) => k,
        None => key_for(path).map_err(|_| Error::Sql("unlock the database first (PHAI UNLOCK DATABASE)".into()))?.ok_or_else(|| Error::Sql("this database is not encrypted".into()))?,
    };
    let name = server_slot_name();
    let mut slots = KeySlots::load(path)?;
    if !slots.has_slot(&name) {
        return Err(Error::Sql(format!("this database has no slot for this server ({name})")));
    }
    slots.remove(&key, &name)
}

/// A new encrypted database at `path`: a random file key, a password slot for `person` and a
/// recovery slot. Gives the recovery key's text, to be shown once. The key is held: it opens now.
pub(crate) fn create(path: &Path, person: &str, password: &str, zone: i32) -> Result<String> {
    let keys = KeySlots::path_for(path);
    if keys.exists() {
        return Err(Error::Sql(format!("{} is there already: move it away first", keys.display())));
    }
    let (_, key, recovery) = KeySlots::create(path, person, password)?;
    let made = (|| -> Result<()> {
        let db = Database::create_encrypted(path, &key)?;
        db.execute("PRAGMA journal_mode = WAL", &[])?;
        super::set_database_time_zone(&db, zone)
    })();
    if let Err(e) = made {
        let _ = std::fs::remove_file(&keys);
        let _ = std::fs::remove_file(path);
        return Err(e);
    }
    let Key::Raw(raw) = key else { unreachable!("slots give raw keys") };
    hold(path, raw);
    Ok(recovery)
}

/// How a database stands: (encrypted, has key slots, has this server's slot, key held now).
pub(crate) fn status(path: &Path) -> (bool, bool, bool, bool) {
    let enc = is_encrypted(path).unwrap_or(false);
    if !enc {
        return (false, false, false, false);
    }
    let slots = KeySlots::load(path).ok();
    let server = slots.as_ref().is_some_and(|s| s.has_slot(&server_slot_name()));
    (true, slots.is_some(), server, held_key(path).is_some())
}
