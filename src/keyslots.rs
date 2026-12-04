//! Key slots: a key for each person, kept in `shop.phdb-keys` beside the file.
//!
//! The rule is that **the key stays with people, and no AI is ever given one**:
//! - **The file key.** The database is encrypted with a random 256-bit file key, in SQLCipher's
//!   raw-key form, so it is still a SQLCipher 4 file. Nobody types this key.
//! - **The slots.** Each slot holds the file key locked by one person's secret:
//!   - a **password**: Argon2id (64 MB, 3 passes), then AES-256-GCM;
//!   - the **recovery key**: random, shown once to be printed; same lock, lighter Argon2id since
//!     it has full entropy;
//!   - a **Windows user**: DPAPI, so that person never types anything on their own computer.
//!
//!   A slot's kind and name are bound into its lock, so they can't be swapped.
//! - **The whole file has a MAC** keyed from the file key. A damaged or edited `-keys` file is
//!   found as soon as any slot unlocks.
//! - **It is written safely:** to a temporary file, flushed, then renamed over the old one.
//!
//! Format, little-endian: `PHAIKEYS`, version u16 (1), slot count u16, then each slot (kind u8,
//! name length u16 + UTF-8, created unix seconds i64, Argon2 memory KiB u32, passes u32, lanes u32,
//! salt 16, nonce 12, locked length u32 + bytes), then HMAC-SHA512 of everything before it.

use std::path::{Path, PathBuf};

use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use hmac::{Hmac, Mac};
use sha2::Sha512;
use zeroize::Zeroize;

use crate::error::{Error, Result};
use crate::file::crypt::Key;

const MAGIC: &[u8; 8] = b"PHAIKEYS";
const VERSION: u16 = 1;
/// Argon2id for a password: 64 MB, 3 passes, 1 lane (about half a second here).
const PW_COST: (u32, u32, u32) = (64 * 1024, 3, 1);
/// For the recovery key (256 random bits, nothing to guess): light.
const RECOVERY_COST: (u32, u32, u32) = (8 * 1024, 1, 1);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlotKind {
    Password,
    Recovery,
    /// Windows' DPAPI for the Windows user who made it.
    WindowsUser,
}

impl SlotKind {
    fn code(self) -> u8 {
        match self {
            SlotKind::Password => 1,
            SlotKind::Recovery => 2,
            SlotKind::WindowsUser => 3,
        }
    }
    fn from_code(c: u8) -> Option<SlotKind> {
        Some(match c {
            1 => SlotKind::Password,
            2 => SlotKind::Recovery,
            3 => SlotKind::WindowsUser,
            _ => return None,
        })
    }
}

/// What a listing shows of a slot.
#[derive(Clone, Debug, PartialEq)]
pub struct SlotInfo {
    pub name: String,
    pub kind: SlotKind,
    /// Unix seconds.
    pub created: i64,
}

#[derive(Clone)]
struct Slot {
    kind: SlotKind,
    name: String,
    created: i64,
    cost: (u32, u32, u32),
    salt: [u8; 16],
    nonce: [u8; 12],
    locked: Vec<u8>,
}

/// The slots of one database.
pub struct KeySlots {
    path: PathBuf,
    slots: Vec<Slot>,
    /// The file as read (its MAC is checked once a slot gives the file key).
    raw: Vec<u8>,
}

fn random<const N: usize>() -> Result<[u8; N]> {
    let mut b = [0u8; N];
    getrandom::getrandom(&mut b).map_err(|e| Error::Io(std::io::Error::other(format!("no random numbers: {e}"))))?;
    Ok(b)
}

fn bad(why: &str) -> Error {
    Error::Corrupt(format!("the -keys file: {why}"))
}

fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

/// The key that locks a slot, from its secret.
fn kek(secret: &[u8], salt: &[u8; 16], cost: (u32, u32, u32)) -> Result<[u8; 32]> {
    let params = argon2::Params::new(cost.0, cost.1, cost.2, Some(32)).map_err(|e| bad(&format!("Argon2 settings: {e}")))?;
    let a = argon2::Argon2::new(argon2::Algorithm::Argon2id, argon2::Version::V0x13, params);
    let mut out = [0u8; 32];
    a.hash_password_into(secret, salt, &mut out).map_err(|e| bad(&format!("Argon2: {e}")))?;
    Ok(out)
}

fn aad(kind: SlotKind, name: &str) -> Vec<u8> {
    let mut v = vec![kind.code()];
    v.extend_from_slice(name.as_bytes());
    v
}

fn mac_key(file_key: &[u8; 32]) -> [u8; 32] {
    let mut m = <Hmac<Sha512> as Mac>::new_from_slice(file_key).expect("any key length");
    m.update(b"phai-keys-mac");
    let full = m.finalize().into_bytes();
    let mut k = [0u8; 32];
    k.copy_from_slice(&full[..32]);
    k
}

/// The recovery key as people see it: 64 hex digits in groups of four.
fn recovery_text(k: &[u8; 32]) -> String {
    let hex: String = k.iter().map(|b| format!("{b:02X}")).collect();
    hex.as_bytes().chunks(4).map(|c| std::str::from_utf8(c).expect("hex")).collect::<Vec<_>>().join("-")
}

fn recovery_bytes(text: &str) -> Result<[u8; 32]> {
    let hex: Vec<u8> = text.bytes().filter(|b| b.is_ascii_hexdigit()).collect();
    if hex.len() != 64 {
        return Err(Error::Sql("a recovery key has 64 hex digits".into()));
    }
    let mut k = [0u8; 32];
    for (i, pair) in hex.chunks(2).enumerate() {
        k[i] = u8::from_str_radix(std::str::from_utf8(pair).expect("hex"), 16).expect("hex digits");
    }
    Ok(k)
}

#[cfg(windows)]
fn dpapi(data: &[u8], protect: bool) -> Result<Vec<u8>> {
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{CryptProtectData, CryptUnprotectData, CRYPT_INTEGER_BLOB};
    let input = CRYPT_INTEGER_BLOB { cbData: data.len() as u32, pbData: data.as_ptr() as *mut u8 };
    let mut out = CRYPT_INTEGER_BLOB { cbData: 0, pbData: std::ptr::null_mut() };
    // 1: CRYPTPROTECT_UI_FORBIDDEN.
    let ok = unsafe {
        if protect {
            CryptProtectData(&input, std::ptr::null(), std::ptr::null(), std::ptr::null(), std::ptr::null(), 1, &mut out)
        } else {
            CryptUnprotectData(&input, std::ptr::null_mut(), std::ptr::null(), std::ptr::null(), std::ptr::null(), 1, &mut out)
        }
    };
    if ok == 0 || out.pbData.is_null() {
        return Err(Error::Unsupported("Windows (DPAPI) could not lock or unlock the key for this Windows user".into()));
    }
    // SAFETY: on success DPAPI hands back cbData bytes at pbData, allocated with LocalAlloc,
    // which are ours to read, wipe and free once.
    let v = unsafe { std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec() };
    unsafe {
        // Unlocking gives the file key itself: wiped before the memory goes back, as the copies
        // made from it are (zeroize).
        for i in 0..out.cbData as usize {
            std::ptr::write_volatile(out.pbData.add(i), 0);
        }
        LocalFree(out.pbData as _);
    }
    Ok(v)
}

#[cfg(not(windows))]
fn dpapi(_data: &[u8], _protect: bool) -> Result<Vec<u8>> {
    Err(Error::Unsupported("a Windows-user slot needs Windows".into()))
}

impl KeySlots {
    /// Where the slots of `db` are kept: `db` + `-keys`.
    pub fn path_for(db: &Path) -> PathBuf {
        let mut s = db.as_os_str().to_owned();
        s.push("-keys");
        PathBuf::from(s)
    }

    /// New slots for a new file key: one password slot and the recovery slot. Gives the slots,
    /// the file key (to open the database with) and the recovery key's text, which is shown once.
    pub fn create(db: &Path, person: &str, password: &str) -> Result<(KeySlots, Key, String)> {
        let file_key: [u8; 32] = random()?;
        let mut rec: [u8; 32] = random()?;
        let mut ks = KeySlots { path: Self::path_for(db), slots: Vec::new(), raw: Vec::new() };
        ks.slots.push(Self::lock(SlotKind::Password, person, password.as_bytes(), PW_COST, &file_key)?);
        ks.slots.push(Self::lock(SlotKind::Recovery, "recovery key", &rec, RECOVERY_COST, &file_key)?);
        ks.save(&file_key)?;
        let text = recovery_text(&rec);
        rec.zeroize();
        Ok((ks, Key::Raw(file_key), text))
    }

    pub fn load(db: &Path) -> Result<KeySlots> {
        let path = Self::path_for(db);
        Self::finish_rekey(db, &path)?;
        let raw = std::fs::read(&path)?;
        if raw.len() < 12 + 64 || &raw[..8] != MAGIC {
            return Err(bad("not a -keys file"));
        }
        let body = &raw[..raw.len() - 64];
        let u16_at = |at: usize| -> Result<u16> { Ok(u16::from_le_bytes(body.get(at..at + 2).ok_or_else(|| bad("cut short"))?.try_into().expect("2"))) };
        if u16_at(8)? != VERSION {
            return Err(bad("a version this program doesn't know"));
        }
        let count = u16_at(10)? as usize;
        let mut at = 12;
        let mut take = |n: usize| -> Result<&[u8]> {
            let s = body.get(at..at + n).ok_or_else(|| bad("cut short"))?;
            at += n;
            Ok(s)
        };
        let mut slots = Vec::with_capacity(count);
        for _ in 0..count {
            let kind = SlotKind::from_code(take(1)?[0]).ok_or_else(|| bad("an unknown kind of slot"))?;
            let nlen = u16::from_le_bytes(take(2)?.try_into().expect("2")) as usize;
            let name = String::from_utf8(take(nlen)?.to_vec()).map_err(|_| bad("a name that isn't UTF-8"))?;
            let created = i64::from_le_bytes(take(8)?.try_into().expect("8"));
            let m = u32::from_le_bytes(take(4)?.try_into().expect("4"));
            let t = u32::from_le_bytes(take(4)?.try_into().expect("4"));
            let p = u32::from_le_bytes(take(4)?.try_into().expect("4"));
            let salt: [u8; 16] = take(16)?.try_into().expect("16");
            let nonce: [u8; 12] = take(12)?.try_into().expect("12");
            let llen = u32::from_le_bytes(take(4)?.try_into().expect("4")) as usize;
            let locked = take(llen)?.to_vec();
            slots.push(Slot { kind, name, created, cost: (m, t, p), salt, nonce, locked });
        }
        if at != body.len() {
            return Err(bad("bytes left over"));
        }
        Ok(KeySlots { path, slots, raw })
    }

    pub fn list(&self) -> Vec<SlotInfo> {
        self.slots.iter().map(|s| SlotInfo { name: s.name.clone(), kind: s.kind, created: s.created }).collect()
    }

    fn lock(kind: SlotKind, name: &str, secret: &[u8], cost: (u32, u32, u32), file_key: &[u8; 32]) -> Result<Slot> {
        let salt: [u8; 16] = random()?;
        let nonce: [u8; 12] = random()?;
        let locked = if kind == SlotKind::WindowsUser {
            dpapi(file_key, true)?
        } else {
            let mut k = kek(secret, &salt, cost)?;
            let c = Aes256Gcm::new_from_slice(&k).expect("32 bytes");
            k.zeroize();
            c.encrypt(Nonce::from_slice(&nonce), Payload { msg: file_key, aad: &aad(kind, name) }).map_err(|_| bad("AES-GCM failed"))?
        };
        Ok(Slot { kind, name: name.to_string(), created: now(), cost, salt, nonce, locked })
    }

    fn open(&self, s: &Slot, secret: &[u8]) -> Option<[u8; 32]> {
        let mut key = if s.kind == SlotKind::WindowsUser {
            dpapi(&s.locked, false).ok()?
        } else {
            let mut k = kek(secret, &s.salt, s.cost).ok()?;
            let c = Aes256Gcm::new_from_slice(&k).expect("32 bytes");
            k.zeroize();
            c.decrypt(Nonce::from_slice(&s.nonce), Payload { msg: &s.locked, aad: &aad(s.kind, &s.name) }).ok()?
        };
        let out: Option<[u8; 32]> = key.as_slice().try_into().ok();
        key.zeroize();
        out
    }

    /// The file key, once the whole -keys file's MAC has been checked with it.
    fn checked(&self, file_key: [u8; 32]) -> Result<Key> {
        if !self.raw.is_empty() {
            let body = &self.raw[..self.raw.len() - 64];
            let mut m = <Hmac<Sha512> as Mac>::new_from_slice(&mac_key(&file_key)).expect("any key length");
            m.update(body);
            m.verify_slice(&self.raw[self.raw.len() - 64..]).map_err(|_| bad("its MAC doesn't match: it was changed or damaged"))?;
        }
        Ok(Key::Raw(file_key))
    }

    fn unlock_with(&self, kind: SlotKind, secret: &[u8]) -> Result<Key> {
        for s in self.slots.iter().filter(|s| s.kind == kind) {
            if let Some(k) = self.open(s, secret) {
                return self.checked(k);
            }
        }
        Err(Error::Sql(match kind {
            SlotKind::Password => "no slot opens with that password".into(),
            SlotKind::Recovery => "that recovery key opens no slot".into(),
            SlotKind::WindowsUser => "no slot for this Windows user".into(),
        }))
    }

    /// Unlocks with a password (each password slot is tried; each try takes about half a second
    /// on purpose, so guessing is slow).
    pub fn unlock_password(&self, password: &str) -> Result<Key> {
        self.unlock_with(SlotKind::Password, password.as_bytes())
    }

    pub fn unlock_recovery(&self, text: &str) -> Result<Key> {
        let mut k = recovery_bytes(text)?;
        let r = self.unlock_with(SlotKind::Recovery, &k);
        k.zeroize();
        r
    }

    /// Unlocks with the Windows user signed in now, if one of the slots is theirs.
    pub fn unlock_windows_user(&self) -> Result<Key> {
        self.unlock_with(SlotKind::WindowsUser, &[])
    }

    /// Unlocks with the Windows user signed in now through the Windows-user slot named `name`
    /// only: a server opens a database with its own slot, never with a person's.
    pub fn unlock_windows_user_named(&self, name: &str) -> Result<Key> {
        for s in self.slots.iter().filter(|s| s.kind == SlotKind::WindowsUser && s.name == name) {
            if let Some(k) = self.open(s, &[]) {
                return self.checked(k);
            }
        }
        Err(Error::Sql(format!("no slot named {name} opens for this Windows user")))
    }

    /// Whether a slot is named `name`.
    pub fn has_slot(&self, name: &str) -> bool {
        self.slots.iter().any(|s| s.name == name)
    }

    fn file_key_of(&self, unlocked: &Key) -> Result<[u8; 32]> {
        let Key::Raw(k) = unlocked else { return Err(Error::Sql("adding or removing a slot needs the file key an unlocked slot gives".into())) };
        self.checked(*k)?;
        Ok(*k)
    }

    /// Adds a person with a password (someone already unlocked does it).
    pub fn add_password(&mut self, unlocked: &Key, name: &str, password: &str) -> Result<()> {
        let fk = self.file_key_of(unlocked)?;
        if self.slots.iter().any(|s| s.name == name) {
            return Err(Error::Sql(format!("there is already a slot named {name}")));
        }
        self.slots.push(Self::lock(SlotKind::Password, name, password.as_bytes(), PW_COST, &fk)?);
        self.save(&fk)
    }

    /// Adds the Windows user signed in now, so they open the file without typing. A Windows-user
    /// slot of the same name is replaced.
    pub fn add_windows_user(&mut self, unlocked: &Key, name: &str) -> Result<()> {
        let fk = self.file_key_of(unlocked)?;
        self.slots.retain(|s| !(s.kind == SlotKind::WindowsUser && s.name == name));
        self.slots.push(Self::lock(SlotKind::WindowsUser, name, &[], (0, 0, 0), &fk)?);
        self.save(&fk)
    }

    /// Removes a slot by name. Someone who could have kept the file key itself can still open
    /// the file: re-key it then (Database::rekey_file).
    pub fn remove(&mut self, unlocked: &Key, name: &str) -> Result<()> {
        let fk = self.file_key_of(unlocked)?;
        let before = self.slots.len();
        self.slots.retain(|s| s.name != name);
        if self.slots.len() == before {
            return Err(Error::Sql(format!("no slot named {name}")));
        }
        if !self.slots.iter().any(|s| s.kind != SlotKind::Recovery) {
            return Err(Error::Sql("the last person's slot can't be removed".into()));
        }
        self.save(&fk)
    }

    /// After a re-key: new slots for the new file key, the person doing it and a new recovery key
    /// (shown once); everyone else is added again by them. Gives the recovery key's text.
    ///
    /// Prefer `rekey`, which re-keys the database and the slots together: after
    /// `Database::rekey_file` and before this has saved, a power cut leaves the file under a key
    /// no slot holds.
    pub fn replace_after_rekey(&mut self, new_key: &Key, person: &str, password: &str) -> Result<String> {
        let Key::Raw(fk) = new_key else { return Err(Error::Sql("a re-key gives a raw file key".into())) };
        let mut rec: [u8; 32] = random()?;
        self.slots = vec![Self::lock(SlotKind::Password, person, password.as_bytes(), PW_COST, fk)?, Self::lock(SlotKind::Recovery, "recovery key", &rec, RECOVERY_COST, fk)?];
        self.save(fk)?;
        let text = recovery_text(&rec);
        rec.zeroize();
        Ok(text)
    }

    /// Re-keys the database `db` and its slots as one change, which a power cut can't leave
    /// half done: a new random file key, with a password slot for `person` and a new recovery key
    /// (its text is given back, to be shown once); everyone else is added again afterwards.
    /// `unlocked` is the file key an unlocked slot gave. The database must be free, as for
    /// `Database::rekey_file`.
    ///
    /// The order, so that `load` can always tell which key the file is under:
    /// 1. `<db>.rekey` is made, empty: from here until the database is swapped, it exists.
    /// 2. The new slots are written to `<db>-keys.next`, flushed.
    /// 3. `Database::rekey_file` fills `<db>.rekey` under the new key and renames it over `<db>`.
    /// 4. `<db>-keys.next` is renamed over `<db>-keys`.
    ///
    /// `load` finds a `-keys.next` after a cut: with `<db>.rekey` still there the database is
    /// under the old key, and the next slots are thrown away; without it the database is under
    /// the new key, and the next slots take over.
    #[cfg(any(windows, unix))]
    pub fn rekey(&mut self, db: &Path, unlocked: &Key, person: &str, password: &str) -> Result<String> {
        self.file_key_of(unlocked)?;
        let fk: [u8; 32] = random()?;
        let mut rec: [u8; 32] = random()?;
        let next = KeySlots {
            path: self.path.clone(),
            slots: vec![Self::lock(SlotKind::Password, person, password.as_bytes(), PW_COST, &fk)?, Self::lock(SlotKind::Recovery, "recovery key", &rec, RECOVERY_COST, &fk)?],
            raw: Vec::new(),
        };
        let text = recovery_text(&rec);
        rec.zeroize();
        let bytes = next.encode(&fk);
        let (db_tmp, keys_next) = (with_suffix(db, ".rekey"), with_suffix(&self.path, ".next"));
        let r = (|| -> Result<()> {
            crate::testing::write_new_file(&db_tmp, &[])?;
            crate::testing::write_new_file(&keys_next, &bytes)?;
            crate::Database::rekey_file(db, unlocked, &Key::Raw(fk))
        })();
        if let Err(e) = r {
            // Nothing was swapped: the old key and slots stand.
            let _ = crate::testing::remove_file(&keys_next);
            let _ = crate::testing::remove_file(&db_tmp);
            return Err(e);
        }
        crate::testing::rename(&keys_next, &self.path)?;
        self.slots = next.slots;
        self.raw = bytes;
        Ok(text)
    }

    /// Finishes or undoes a `rekey` a power cut stopped (see there for the rule).
    fn finish_rekey(db: &Path, path: &Path) -> Result<()> {
        let next = with_suffix(path, ".next");
        if !next.exists() {
            return Ok(());
        }
        let db_tmp = with_suffix(db, ".rekey");
        if db_tmp.exists() {
            crate::testing::remove_file(&next)?;
            crate::testing::remove_file(&db_tmp)?;
        } else {
            crate::testing::rename(&next, path)?;
        }
        Ok(())
    }

    /// The file's bytes for these slots, with the MAC keyed from `file_key`.
    fn encode(&self, file_key: &[u8; 32]) -> Vec<u8> {
        let mut b = Vec::new();
        b.extend_from_slice(MAGIC);
        b.extend_from_slice(&VERSION.to_le_bytes());
        b.extend_from_slice(&(self.slots.len() as u16).to_le_bytes());
        for s in &self.slots {
            b.push(s.kind.code());
            b.extend_from_slice(&(s.name.len() as u16).to_le_bytes());
            b.extend_from_slice(s.name.as_bytes());
            b.extend_from_slice(&s.created.to_le_bytes());
            for v in [s.cost.0, s.cost.1, s.cost.2] {
                b.extend_from_slice(&v.to_le_bytes());
            }
            b.extend_from_slice(&s.salt);
            b.extend_from_slice(&s.nonce);
            b.extend_from_slice(&(s.locked.len() as u32).to_le_bytes());
            b.extend_from_slice(&s.locked);
        }
        let mut m = <Hmac<Sha512> as Mac>::new_from_slice(&mac_key(file_key)).expect("any key length");
        m.update(&b);
        b.extend_from_slice(&m.finalize().into_bytes());
        b
    }

    /// Written to a temporary file, flushed, then renamed over the old one.
    fn save(&mut self, file_key: &[u8; 32]) -> Result<()> {
        let b = self.encode(file_key);
        let tmp = with_suffix(&self.path, ".tmp");
        crate::testing::write_new_file(&tmp, &b)?;
        crate::testing::rename(&tmp, &self.path)?;
        self.raw = b;
        Ok(())
    }
}

fn with_suffix(p: &Path, suffix: &str) -> PathBuf {
    let mut s = p.as_os_str().to_owned();
    s.push(suffix);
    PathBuf::from(s)
}
