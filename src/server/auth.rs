//! Users and their passwords, checked as MySQL's `caching_sha2_password` checks them on its fast
//! path. The users live in `_users.phdb` in the served folder (an ordinary phai-sql file):
//! `users(name TEXT PRIMARY KEY, auth BLOB)`, where `auth` is SHA-256(SHA-256(password)).
//!
//! The client answers the 20-byte scramble with
//! `SHA256(password) XOR SHA256(SHA256(SHA256(password)) || scramble)`, so the server finds
//! SHA256(password) again and checks that its SHA-256 is what it keeps. What is kept is not a
//! password: logging in needs SHA256(password), which can't be got back from it. But it is a fast
//! hash, so a stolen `_users.phdb` can be tried against a list of common passwords quickly; MySQL
//! keeps a slow salted hash on disk and this one only in memory, which needs the "full"
//! authentication (TLS or RSA) on each first login. That is a later step (see HANDOFF).

use std::path::Path;

use sha2::{Digest, Sha256};

use crate::database::Database;
use crate::error::{Error, Result};
use crate::value::Value;

pub(crate) const PLUGIN: &str = "caching_sha2_password";
pub(crate) const USERS_FILE: &str = "_users.phdb";

fn sha(parts: &[&[u8]]) -> [u8; 32] {
    let mut h = Sha256::new();
    for p in parts {
        h.update(p);
    }
    h.finalize().into()
}

/// What is kept for a password.
pub(crate) fn verifier(password: &str) -> [u8; 32] {
    sha(&[&sha(&[password.as_bytes()])])
}

/// 20 random bytes for the handshake, printable and never NUL or '$' (the handshake ends the
/// scramble with a NUL, as MySQL's does).
pub(crate) fn scramble() -> Result<[u8; 20]> {
    let mut s = [0u8; 20];
    getrandom::getrandom(&mut s).map_err(|e| Error::Io(std::io::Error::other(e.to_string())))?;
    for b in &mut s {
        let mut c = 0x21 + *b % 94;
        if c == b'$' {
            c = b'%';
        }
        *b = c;
    }
    Ok(s)
}

/// Whether `response` to `scramble` proves the password whose verifier is `kept`. An empty
/// response is an empty password.
pub(crate) fn check(kept: &[u8], scramble: &[u8], response: &[u8]) -> bool {
    if kept.len() != 32 {
        return false;
    }
    if response.is_empty() {
        return kept == verifier("");
    }
    if response.len() != 32 {
        return false;
    }
    let x = sha(&[kept, scramble]);
    let mut h1 = [0u8; 32];
    for i in 0..32 {
        h1[i] = response[i] ^ x[i];
    }
    // Compared without stopping at the first difference.
    sha(&[&h1]).iter().zip(kept).fold(0u8, |d, (a, b)| d | (a ^ b)) == 0
}

/// The verifier kept for `user`, if there is such a user.
pub(crate) fn lookup(dir: &Path, user: &str) -> Result<Option<Vec<u8>>> {
    let path = dir.join(USERS_FILE);
    if !path.exists() {
        return Ok(None);
    }
    let db = Database::open(&path)?;
    let r = db.query("SELECT auth FROM users WHERE name = ?", &[Value::Text(user.to_string())])?;
    Ok(r.rows.into_iter().next().and_then(|row| match row.into_iter().next() {
        Some(Value::Blob(b)) => Some(b),
        _ => None,
    }))
}

/// Adds a user, or gives one a new password.
pub fn set_password(dir: &Path, user: &str, password: &str) -> Result<()> {
    if user.is_empty() || user.len() > 32 {
        return Err(Error::Sql("a user name is 1 to 32 bytes".into()));
    }
    let path = dir.join(USERS_FILE);
    let db = if path.exists() { Database::open_writable(&path)? } else { Database::create(&path)? };
    db.execute("CREATE TABLE IF NOT EXISTS users(name TEXT PRIMARY KEY, auth BLOB NOT NULL)", &[])?;
    db.execute("INSERT INTO users(name, auth) VALUES (?1, ?2) ON CONFLICT(name) DO UPDATE SET auth = excluded.auth", &[Value::Text(user.to_string()), Value::Blob(verifier(password).to_vec())])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What a client computes (MySQL's documented scheme), to check `check` against.
    fn client(password: &str, scramble: &[u8]) -> Vec<u8> {
        let h1 = sha(&[password.as_bytes()]);
        let h2 = sha(&[&h1]);
        let x = sha(&[&h2, scramble]);
        h1.iter().zip(x).map(|(a, b)| a ^ b).collect()
    }

    #[test]
    fn the_fast_path() {
        let s = scramble().unwrap();
        assert!(s.iter().all(|&b| b != 0 && b != b'$'));
        let kept = verifier("ลับมาก");
        assert!(check(&kept, &s, &client("ลับมาก", &s)));
        assert!(!check(&kept, &s, &client("ลับมาก!", &s)));
        assert!(!check(&kept, &s, &[]));
        assert!(check(&verifier(""), &s, &[]));
        assert!(!check(&kept, &s, &[1, 2, 3]));
    }
}
