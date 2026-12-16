//! Users and their passwords, checked as MySQL's `caching_sha2_password` checks them. The users
//! live in `_users.phdb` in the served folder (an ordinary phai-sql file):
//! `users(name TEXT PRIMARY KEY, auth BLOB, role TEXT)`, where `role` is `owner`, `ai` or `guest`
//! (docs/blueprint.md, "Users and roles": an `ai` or `guest` user reads only, sees private columns
//! masked, and gets at most 1,000 rows and 5 seconds per statement).
//!
//! As MySQL keeps them: on disk a slow salted hash (here Argon2id, RustCrypto's, in its PHC string
//! form), so a stolen `_users.phdb` can't be tried against a list of common passwords quickly.
//! The fast path (the client answers the 20-byte scramble with
//! `SHA256(password) XOR SHA256(SHA256(SHA256(password)) || scramble)`) needs
//! SHA256(SHA256(password)), which is kept only in memory, for a user who has logged in with the
//! "full" authentication since the server started. The full authentication gets the password
//! itself: inside TLS as it is, outside TLS encrypted with the server's RSA key (OAEP with SHA-1),
//! as MySQL's clients send it.
//!
//! An `auth` of 32 bytes is the form kept before (SHA256(SHA256(password)) on disk): it still logs
//! in, and becomes the slow hash at its first full authentication.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use argon2::Argon2;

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

/// What the fast path checks against: SHA256(SHA256(password)). Kept in memory only (and on disk
/// in the form before, see the top).
pub(crate) fn verifier(password: &str) -> [u8; 32] {
    sha(&[&sha(&[password.as_bytes()])])
}

/// The slow salted hash kept on disk.
pub(crate) fn slow_hash(password: &str) -> Result<Vec<u8>> {
    let mut salt = [0u8; 16];
    getrandom::getrandom(&mut salt).map_err(|e| Error::Io(std::io::Error::other(e.to_string())))?;
    let salt = SaltString::encode_b64(&salt).map_err(|e| Error::Sql(e.to_string()))?;
    let h = Argon2::default().hash_password(password.as_bytes(), &salt).map_err(|e| Error::Sql(e.to_string()))?;
    Ok(h.to_string().into_bytes())
}

fn is_legacy(kept: &[u8]) -> bool {
    kept.len() == 32
}

fn same(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |d, (x, y)| d | (x ^ y)) == 0
}

/// One slow hash at a time: each takes 19 MB for a moment, and logins wait their turn rather
/// than add up.
static SLOW: Mutex<()> = Mutex::new(());

/// Whether `password` is the one `kept` is for.
fn password_matches(kept: &[u8], password: &str) -> bool {
    if is_legacy(kept) {
        return same(&verifier(password), kept);
    }
    let Ok(text) = std::str::from_utf8(kept) else { return false };
    let Ok(h) = PasswordHash::new(text) else { return false };
    let _one = SLOW.lock().unwrap_or_else(|e| e.into_inner());
    Argon2::default().verify_password(password.as_bytes(), &h).is_ok()
}

/// The fast path's verifiers, for users who logged in fully since the server started: by folder
/// and user, with the `auth` kept on disk then (a new password makes the entry stale).
type Cache = HashMap<(PathBuf, String), ([u8; 32], Vec<u8>)>;
static CACHE: OnceLock<Mutex<Cache>> = OnceLock::new();

fn cache() -> std::sync::MutexGuard<'static, Cache> {
    CACHE.get_or_init(|| Mutex::new(HashMap::new())).lock().unwrap_or_else(|e| e.into_inner())
}

/// The fast path: whether `response` to `scramble` proves the password, from what is known
/// without the slow hash. None: the full authentication is needed.
pub(crate) fn fast(dir: &Path, user: &str, kept: &[u8], scramble: &[u8], response: &[u8]) -> Option<bool> {
    // Only a right answer ends here: a wrong one goes on to the full authentication like an
    // unknown user's, so that how a login fails doesn't tell whether the user exists or has
    // logged in since the server started.
    if response.is_empty() {
        // An empty answer is an empty password (MySQL's clients send nothing for one).
        return password_matches(kept, "").then_some(true);
    }
    if is_legacy(kept) {
        // Checked from disk, but the full authentication is asked for, to keep the slow hash.
        return None;
    }
    let known = cache().get(&(dir.to_path_buf(), user.to_string())).filter(|(_, k)| k.as_slice() == kept).map(|(v, _)| *v);
    known.filter(|v| check(v, scramble, response)).map(|_| true)
}

/// The full authentication: the password itself. On success the fast path knows the user until
/// the server stops, and a legacy `auth` on disk becomes the slow hash.
pub(crate) fn full(dir: &Path, user: &str, kept: &[u8], password: &str) -> bool {
    if !password_matches(kept, password) {
        return false;
    }
    let mut now = kept.to_vec();
    if is_legacy(kept) {
        if let Ok(h) = slow_hash(password) {
            if upgrade(dir, user, kept, &h).is_ok() {
                now = h;
            }
        }
    }
    cache().insert((dir.to_path_buf(), user.to_string()), (verifier(password), now));
    true
}

fn upgrade(dir: &Path, user: &str, old: &[u8], new: &[u8]) -> Result<()> {
    let db = Database::open_writable(dir.join(USERS_FILE))?;
    // Only if the password wasn't changed meanwhile.
    db.execute("UPDATE users SET auth = ?1 WHERE name = ?2 AND auth = ?3", &[Value::Blob(new.to_vec()), Value::Text(user.to_string()), Value::Blob(old.to_vec())])?;
    Ok(())
}

/// The server's RSA key (3072 bits) for the full authentication outside TLS: made when first
/// needed, new each time the server starts. MySQL keeps one in a file; nothing of this one
/// outlives the process.
fn rsa_key() -> Option<&'static rsa::PrivateKey> {
    static KEY: OnceLock<Option<rsa::PrivateKey>> = OnceLock::new();
    KEY.get_or_init(|| <rsa::PrivateKey as rsa::Generate>::try_generate().ok()).as_ref()
}

/// A slow hash no password matches (made from random bytes), for a user that isn't there.
pub(crate) fn nobody() -> &'static [u8] {
    static NOBODY: OnceLock<Vec<u8>> = OnceLock::new();
    NOBODY.get_or_init(|| {
        let mut r = [0u8; 32];
        let _ = getrandom::getrandom(&mut r);
        let s: String = r.iter().map(|b| format!("{b:02x}")).collect();
        slow_hash(&s).unwrap_or_default()
    })
}

/// Makes the RSA key now, so the first client to ask for it doesn't wait.
pub(crate) fn warm_up() {
    std::thread::spawn(|| {
        let _ = rsa_key();
    });
}

/// The public key, as the PEM text a client asks for (its request is the byte 2).
pub(crate) fn rsa_public_pem() -> Option<String> {
    use rsa::pkcs8::EncodePublicKey;
    rsa_key()?.to_public_key().to_public_key_pem(rsa::pkcs8::LineEnding::LF).ok()
}

/// The password a client sent encrypted outside TLS: RSA-OAEP (SHA-1) of the password and its
/// NUL, XORed with the scramble over and over.
pub(crate) fn rsa_password(ciphertext: &[u8], scramble: &[u8]) -> Option<String> {
    let plain = rsa_key()?.oaep_decrypt::<sha1::Sha1>(ciphertext).ok()?;
    let mut pw: Vec<u8> = plain.iter().enumerate().map(|(i, b)| b ^ scramble[i % scramble.len()]).collect();
    if pw.last() == Some(&0) {
        pw.pop();
    }
    String::from_utf8(pw).ok()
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
        return same(kept, &verifier(""));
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

/// What a user may do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UserRole {
    Owner,
    Ai,
    Guest,
}

impl UserRole {
    pub fn parse(s: &str) -> Option<UserRole> {
        match s.to_ascii_lowercase().as_str() {
            "owner" => Some(UserRole::Owner),
            "ai" => Some(UserRole::Ai),
            "guest" => Some(UserRole::Guest),
            _ => None,
        }
    }

    fn name(self) -> &'static str {
        match self {
            UserRole::Owner => "owner",
            UserRole::Ai => "ai",
            UserRole::Guest => "guest",
        }
    }
}

/// The `auth` kept for `user`, and the user's role, if there is such a user.
pub(crate) fn lookup(dir: &Path, user: &str) -> Result<Option<(Vec<u8>, UserRole)>> {
    let path = dir.join(USERS_FILE);
    if !path.exists() {
        return Ok(None);
    }
    let db = Database::open(&path)?;
    let has_role = db.table("users").is_some_and(|t| t.columns.iter().any(|c| c.name.eq_ignore_ascii_case("role")));
    let sql = if has_role { "SELECT auth, role FROM users WHERE name = ?" } else { "SELECT auth, 'owner' FROM users WHERE name = ?" };
    let r = db.query(sql, &[Value::Text(user.to_string())])?;
    Ok(r.rows.into_iter().next().and_then(|row| match (&row[0], &row[1]) {
        // A role it doesn't know reads as a guest's, never as more.
        (Value::Blob(b), Value::Text(role)) => Some((b.clone(), UserRole::parse(role).unwrap_or(UserRole::Guest))),
        _ => None,
    }))
}

/// Where `user` may connect from: `localhost` (this computer only) or `%` (anywhere, and what a
/// user made before hosts were kept has).
pub(crate) fn host_of(dir: &Path, user: &str) -> Result<String> {
    let path = dir.join(USERS_FILE);
    if !path.exists() {
        return Ok("%".into());
    }
    let db = Database::open(&path)?;
    if !db.table("users").is_some_and(|t| t.columns.iter().any(|c| c.name.eq_ignore_ascii_case("host"))) {
        return Ok("%".into());
    }
    let r = db.query("SELECT host FROM users WHERE name = ?", &[Value::Text(user.to_string())])?;
    Ok(match r.rows.first().and_then(|row| row.first()) {
        Some(Value::Text(h)) if h == "localhost" => "localhost".into(),
        _ => "%".into(),
    })
}

/// Where `user` may connect from, set: `localhost` or `%`.
pub(crate) fn set_host(dir: &Path, user: &str, host: &str) -> Result<()> {
    let d = Database::open_writable(dir.join(USERS_FILE))?;
    if !d.table("users").is_some_and(|t| t.columns.iter().any(|c| c.name.eq_ignore_ascii_case("host"))) {
        d.execute("ALTER TABLE users ADD COLUMN host TEXT NOT NULL DEFAULT '%'", &[])?;
    }
    d.execute("UPDATE users SET host = ?1 WHERE name = ?2", &[Value::Text(host.to_string()), Value::Text(user.to_string())])?;
    Ok(())
}

/// Whether a client at `peer` is on this computer (a loopback address).
pub(crate) fn is_local_peer(peer: Option<std::net::IpAddr>) -> bool {
    peer.is_none_or(|ip| ip.is_loopback() || ip.to_canonical().is_loopback())
}

/// Whether a user whose host is `host` may log in from `peer`: from anywhere with `%`, from this
/// computer only with `localhost`.
pub(crate) fn may_connect(host: &str, peer: Option<std::net::IpAddr>) -> bool {
    host == "%" || is_local_peer(peer)
}

/// A user gone, with its grants (true: it was there).
pub(crate) fn delete_user(dir: &Path, user: &str) -> Result<bool> {
    let path = dir.join(USERS_FILE);
    if !path.exists() {
        return Ok(false);
    }
    let d = Database::open_writable(&path)?;
    let n = d.execute("DELETE FROM users WHERE name = ?1", &[Value::Text(user.to_string())])?;
    if d.table("grants").is_some() {
        d.execute("DELETE FROM grants WHERE user = ?1", &[Value::Text(user.to_string())])?;
    }
    Ok(n > 0)
}

/// A user's role changed (an owner's grants of tables don't matter: an owner reads them all).
pub(crate) fn set_role(dir: &Path, user: &str, role: UserRole) -> Result<()> {
    let d = Database::open_writable(dir.join(USERS_FILE))?;
    d.execute("UPDATE users SET role = ?1 WHERE name = ?2", &[Value::Text(role.name().to_string()), Value::Text(user.to_string())])?;
    Ok(())
}

/// A table no longer granted to `user` (true: it was).
pub(crate) fn revoke(dir: &Path, user: &str, db: &str, table: &str) -> Result<bool> {
    let d = Database::open_writable(dir.join(USERS_FILE))?;
    if d.table("grants").is_none() {
        return Ok(false);
    }
    Ok(d.execute("DELETE FROM grants WHERE user = ?1 AND db = ?2 AND tbl = ?3", &[Value::Text(user.to_string()), Value::Text(db.to_string()), Value::Text(table.to_string())])? > 0)
}

/// Every table granted to `user` taken back.
pub(crate) fn revoke_all(dir: &Path, user: &str) -> Result<()> {
    let d = Database::open_writable(dir.join(USERS_FILE))?;
    if d.table("grants").is_some() {
        d.execute("DELETE FROM grants WHERE user = ?1", &[Value::Text(user.to_string())])?;
    }
    Ok(())
}

/// Every user and role, by name.
pub(crate) fn all_users(dir: &Path) -> Result<Vec<(String, UserRole)>> {
    let path = dir.join(USERS_FILE);
    if !path.exists() {
        return Ok(Vec::new());
    }
    let db = Database::open(&path)?;
    let Some(t) = db.table("users") else { return Ok(Vec::new()) };
    let sql = if t.columns.iter().any(|c| c.name.eq_ignore_ascii_case("role")) { "SELECT name, role FROM users ORDER BY name" } else { "SELECT name, 'owner' FROM users ORDER BY name" };
    Ok(db.query(sql, &[])?.rows.into_iter().filter_map(|row| match (&row[0], &row[1]) {
        (Value::Text(n), Value::Text(r)) => Some((n.clone(), UserRole::parse(r).unwrap_or(UserRole::Guest))),
        _ => None,
    }).collect())
}

/// Every table granted to an `ai` or `guest` user: (user, database, table).
pub(crate) fn all_grants(dir: &Path) -> Result<Vec<(String, String, String)>> {
    let path = dir.join(USERS_FILE);
    if !path.exists() {
        return Ok(Vec::new());
    }
    let d = Database::open(&path)?;
    if d.table("grants").is_none() {
        return Ok(Vec::new());
    }
    Ok(d.query("SELECT user, db, tbl FROM grants ORDER BY user, db, tbl", &[])?.rows.into_iter().filter_map(|row| match (&row[0], &row[1], &row[2]) {
        (Value::Text(u), Value::Text(d), Value::Text(t)) => Some((u.clone(), d.clone(), t.clone())),
        _ => None,
    }).collect())
}

/// Lets an `ai` or `guest` user read a table (or view) of a database. Such a user reads only the
/// tables granted: none until one is.
pub fn grant(dir: &Path, user: &str, db: &str, table: &str) -> Result<()> {
    let path = dir.join(USERS_FILE);
    let d = if path.exists() { Database::open_writable(&path)? } else { Database::create(&path)? };
    d.execute("CREATE TABLE IF NOT EXISTS grants(user TEXT NOT NULL, db TEXT NOT NULL, tbl TEXT NOT NULL, PRIMARY KEY (user, db, tbl))", &[])?;
    d.execute("INSERT OR IGNORE INTO grants VALUES (?1, ?2, ?3)", &[Value::Text(user.to_string()), Value::Text(db.to_string()), Value::Text(table.to_string())])?;
    Ok(())
}

/// The tables `user` may read in `db`.
pub(crate) fn granted(dir: &Path, user: &str, db: &str) -> Result<Vec<String>> {
    let path = dir.join(USERS_FILE);
    if !path.exists() {
        return Ok(Vec::new());
    }
    let d = Database::open(&path)?;
    if d.table("grants").is_none() {
        return Ok(Vec::new());
    }
    let r = d.query("SELECT tbl FROM grants WHERE user = ?1 AND db = ?2", &[Value::Text(user.to_string()), Value::Text(db.to_string())])?;
    Ok(r.rows.into_iter().filter_map(|row| match row.into_iter().next() {
        Some(Value::Text(t)) => Some(t),
        _ => None,
    }).collect())
}

/// Adds a user (as an owner), or gives one a new password (keeping the role).
pub fn set_password(dir: &Path, user: &str, password: &str) -> Result<()> {
    set_user(dir, user, password, None)
}

/// Adds a user, or gives one a new password, and a role when one is given.
pub fn set_user(dir: &Path, user: &str, password: &str, role: Option<UserRole>) -> Result<()> {
    if user.is_empty() || user.len() > 32 {
        return Err(Error::Sql("a user name is 1 to 32 bytes".into()));
    }
    let path = dir.join(USERS_FILE);
    let db = if path.exists() { Database::open_writable(&path)? } else { Database::create(&path)? };
    db.execute("CREATE TABLE IF NOT EXISTS users(name TEXT PRIMARY KEY, auth BLOB NOT NULL, role TEXT NOT NULL DEFAULT 'owner')", &[])?;
    if !db.table("users").is_some_and(|t| t.columns.iter().any(|c| c.name.eq_ignore_ascii_case("role"))) {
        db.execute("ALTER TABLE users ADD COLUMN role TEXT NOT NULL DEFAULT 'owner'", &[])?;
    }
    // The row and its role in one statement: a stop between two would leave the default role,
    // the owner's.
    match role {
        Some(r) => db.execute("INSERT INTO users(name, auth, role) VALUES (?1, ?2, ?3) ON CONFLICT(name) DO UPDATE SET auth = excluded.auth, role = excluded.role", &[Value::Text(user.to_string()), Value::Blob(slow_hash(password)?), Value::Text(r.name().to_string())])?,
        None => db.execute("INSERT INTO users(name, auth) VALUES (?1, ?2) ON CONFLICT(name) DO UPDATE SET auth = excluded.auth", &[Value::Text(user.to_string()), Value::Blob(slow_hash(password)?)])?,
    };
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 'u'@'localhost' logs in from this computer only; 'u'@'%' from anywhere.
    #[test]
    fn a_localhost_user_logs_in_from_this_computer_only() {
        let ip = |s: &str| Some(s.parse::<std::net::IpAddr>().unwrap());
        assert!(may_connect("localhost", ip("127.0.0.1")) && may_connect("localhost", ip("::1")) && may_connect("localhost", ip("::ffff:127.0.0.1")));
        assert!(!may_connect("localhost", ip("192.168.1.20")) && !may_connect("localhost", ip("fe80::1")));
        assert!(may_connect("%", ip("192.168.1.20")) && may_connect("%", ip("127.0.0.1")));
    }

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

    #[test]
    fn slow_hash_and_the_cache() {
        let dir = std::env::temp_dir().join("phai-sql-tests").join(format!("{}-auth-slow", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        set_password(&dir, "u", "ลับมาก").unwrap();
        let (kept, _) = lookup(&dir, "u").unwrap().unwrap();
        assert!(kept.starts_with(b"$argon2id$"), "{}", String::from_utf8_lossy(&kept));
        let s = scramble().unwrap();
        // Not known yet: the full authentication is needed.
        assert_eq!(fast(&dir, "u", &kept, &s, &client("ลับมาก", &s)), None);
        assert!(!full(&dir, "u", &kept, "ผิด"));
        assert_eq!(fast(&dir, "u", &kept, &s, &client("ลับมาก", &s)), None);
        assert!(full(&dir, "u", &kept, "ลับมาก"));
        assert_eq!(fast(&dir, "u", &kept, &s, &client("ลับมาก", &s)), Some(true));
        // A wrong answer goes on to the full authentication, as an unknown user's does: how a login
        // fails doesn't tell whether the user exists or has logged in since the start.
        assert_eq!(fast(&dir, "u", &kept, &s, &client("ผิด", &s)), None);
        // A new password: the cached verifier is stale.
        set_password(&dir, "u", "ใหม่").unwrap();
        let (kept2, _) = lookup(&dir, "u").unwrap().unwrap();
        assert_eq!(fast(&dir, "u", &kept2, &s, &client("ลับมาก", &s)), None);
        assert!(!full(&dir, "u", &kept2, "ลับมาก"));
    }

    #[test]
    fn the_form_before_is_upgraded() {
        let dir = std::env::temp_dir().join("phai-sql-tests").join(format!("{}-auth-legacy", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        set_password(&dir, "old", "x").unwrap();
        let db = Database::open_writable(dir.join(USERS_FILE)).unwrap();
        db.execute("UPDATE users SET auth = ?1", &[Value::Blob(verifier("pw-เดิม").to_vec())]).unwrap();
        drop(db);
        let (kept, _) = lookup(&dir, "old").unwrap().unwrap();
        let s = scramble().unwrap();
        assert_eq!(fast(&dir, "old", &kept, &s, &client("pw-เดิม", &s)), None);
        assert_eq!(fast(&dir, "old", &kept, &s, &client("no", &s)), None);
        assert!(full(&dir, "old", &kept, "pw-เดิม"));
        let (now, _) = lookup(&dir, "old").unwrap().unwrap();
        assert!(now.starts_with(b"$argon2id$"));
        assert_eq!(fast(&dir, "old", &now, &s, &client("pw-เดิม", &s)), Some(true));
    }

    #[test]
    fn rsa_exchange() {
        use rsa::pkcs8::DecodePublicKey;
        let pem = rsa_public_pem().unwrap();
        assert!(pem.starts_with("-----BEGIN PUBLIC KEY-----"));
        let public = rsa::PublicKey::from_public_key_pem(&pem).unwrap();
        let s = scramble().unwrap();
        // What a client sends: (password, NUL) XOR the scramble, under RSA-OAEP with SHA-1.
        let mut m: Vec<u8> = "รหัส-123".bytes().chain([0]).collect();
        for (i, b) in m.iter_mut().enumerate() {
            *b ^= s[i % s.len()];
        }
        let ct = public.oaep_encrypt::<sha1::Sha1>(&m).unwrap();
        assert_eq!(rsa_password(&ct, &s).as_deref(), Some("รหัส-123"));
        assert_eq!(rsa_password(&ct[1..], &s), None);
    }
}
