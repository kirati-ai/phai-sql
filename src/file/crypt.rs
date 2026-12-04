//! SQLCipher 4's page codec, so an encrypted `.phdb` is a SQLCipher 4 file.
//!
//! Every page is encrypted on its own:
//! - **AES-256-CBC** with a random IV each time the page is written.
//! - **HMAC-SHA512** over the ciphertext, the IV and the page number, so a changed bit anywhere
//!   is found before anything is read as data.
//!
//! The last 80 bytes of each page (the "reserved" bytes the file's header announces) hold the IV
//! (16) and the HMAC (64). Page 1 keeps its first 16 bytes in the clear: they are the random salt
//! (where a plain file has "SQLite format 3"), and the rest of the page, header included, is
//! encrypted.
//!
//! The keys:
//! - **The encryption key** comes from the password by PBKDF2-HMAC-SHA512 with 256,000 iterations
//!   and that salt. A raw 32-byte key (SQLCipher's `x'…'` form) is used as it is.
//! - **The HMAC key** comes from the encryption key by PBKDF2-HMAC-SHA512 with 2 iterations,
//!   over the salt with each byte XORed with 0x3a.
//!
//! Every primitive is RustCrypto's; nothing here is our own cryptography. The keys are wiped from
//! memory when the codec is dropped.

use aes::Aes256;
use cbc::cipher::block_padding::NoPadding;
use cbc::cipher::{BlockDecryptMut, BlockEncryptMut, KeyIvInit};
use hmac::{Hmac, Mac};
use sha2::Sha512;
use zeroize::Zeroize;

use crate::error::{Error, Result};

/// Bytes kept at the end of every page: the IV, then the HMAC.
pub const RESERVE: usize = 80;
const IV: usize = 16;
const MAC: usize = 64;
pub const SALT: usize = 16;
/// SQLCipher 4's defaults.
pub const KDF_ITERATIONS: u32 = 256_000;
const HMAC_KDF_ITERATIONS: u32 = 2;
const HMAC_SALT_MASK: u8 = 0x3a;
pub const DEFAULT_PAGE_SIZE: usize = 4096;
const PLAIN_MAGIC: &[u8; 16] = b"SQLite format 3\0";

/// What unlocks an encrypted file.
#[derive(Clone)]
pub enum Key {
    /// A password or pass phrase: the key is derived from it with PBKDF2 (slow on purpose).
    Password(String),
    /// A 256-bit key used as it is (SQLCipher's `PRAGMA key = "x'…'"`), e.g. a file key from a
    /// key slot.
    Raw([u8; 32]),
}

impl Drop for Key {
    fn drop(&mut self) {
        match self {
            Key::Password(p) => p.zeroize(),
            Key::Raw(k) => k.zeroize(),
        }
    }
}

impl std::fmt::Debug for Key {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Key::Password(_) => "Key::Password(…)",
            Key::Raw(_) => "Key::Raw(…)",
        })
    }
}

pub(crate) struct Codec {
    key: [u8; 32],
    hmac_key: [u8; 32],
    salt: [u8; SALT],
    page_size: usize,
}

impl Drop for Codec {
    fn drop(&mut self) {
        self.key.zeroize();
        self.hmac_key.zeroize();
    }
}

fn tampered(pgno: u32) -> Error {
    Error::Corrupt(format!("page {pgno} failed its HMAC check: the key is wrong, or the page was changed or damaged"))
}

impl Codec {
    pub(crate) fn new(key: &Key, salt: [u8; SALT], page_size: usize) -> Codec {
        let mut k = [0u8; 32];
        match key {
            Key::Password(p) => pbkdf2::pbkdf2_hmac::<Sha512>(p.as_bytes(), &salt, KDF_ITERATIONS, &mut k),
            Key::Raw(raw) => k = *raw,
        }
        let mut mask = salt;
        for b in &mut mask {
            *b ^= HMAC_SALT_MASK;
        }
        let mut hmac_key = [0u8; 32];
        pbkdf2::pbkdf2_hmac::<Sha512>(&k, &mask, HMAC_KDF_ITERATIONS, &mut hmac_key);
        Codec { key: k, hmac_key, salt, page_size }
    }

    /// A new random salt, for a new file.
    pub(crate) fn new_salt() -> Result<[u8; SALT]> {
        let mut s = [0u8; SALT];
        getrandom::getrandom(&mut s).map_err(|e| Error::Io(std::io::Error::other(format!("no random numbers: {e}"))))?;
        Ok(s)
    }

    fn mac(&self, pgno: u32, data_and_iv: &[u8]) -> Hmac<Sha512> {
        let mut m = <Hmac<Sha512> as Mac>::new_from_slice(&self.hmac_key).expect("any key length");
        m.update(data_and_iv);
        m.update(&pgno.to_le_bytes());
        m
    }

    /// Page `pgno` as stored (`raw`) into its plain bytes (`out`), its HMAC checked first.
    pub(crate) fn decrypt(&self, pgno: u32, raw: &[u8], out: &mut [u8]) -> Result<()> {
        let ps = self.page_size;
        if raw.len() != ps || out.len() != ps {
            return Err(Error::Corrupt(format!("page {pgno} isn't a whole page")));
        }
        let start = if pgno == 1 { SALT } else { 0 };
        let end = ps - RESERVE;
        self.mac(pgno, &raw[start..end + IV]).verify_slice(&raw[end + IV..end + IV + MAC]).map_err(|_| tampered(pgno))?;
        let iv: [u8; IV] = raw[end..end + IV].try_into().expect("16 bytes");
        out[start..end].copy_from_slice(&raw[start..end]);
        cbc::Decryptor::<Aes256>::new(&self.key.into(), &iv.into())
            .decrypt_padded_mut::<NoPadding>(&mut out[start..end])
            .map_err(|_| Error::Corrupt(format!("page {pgno} can't be decrypted")))?;
        out[end..].copy_from_slice(&raw[end..]);
        if pgno == 1 {
            out[..SALT].copy_from_slice(PLAIN_MAGIC);
        }
        Ok(())
    }

    /// Page `pgno`'s plain bytes into what is stored, with a new random IV.
    pub(crate) fn encrypt(&self, pgno: u32, plain: &[u8], out: &mut [u8]) -> Result<()> {
        let ps = self.page_size;
        if plain.len() != ps || out.len() != ps {
            return Err(Error::Corrupt(format!("page {pgno} isn't a whole page")));
        }
        let start = if pgno == 1 { SALT } else { 0 };
        let end = ps - RESERVE;
        let mut iv = [0u8; IV];
        getrandom::getrandom(&mut iv).map_err(|e| Error::Io(std::io::Error::other(format!("no random numbers: {e}"))))?;
        out[start..end].copy_from_slice(&plain[start..end]);
        cbc::Encryptor::<Aes256>::new(&self.key.into(), &iv.into())
            .encrypt_padded_mut::<NoPadding>(&mut out[start..end], end - start)
            .map_err(|_| Error::Corrupt(format!("page {pgno} can't be encrypted")))?;
        out[end..end + IV].copy_from_slice(&iv);
        let mac = self.mac(pgno, &out[start..end + IV]).finalize().into_bytes();
        out[end + IV..end + IV + MAC].copy_from_slice(&mac);
        if pgno == 1 {
            out[..SALT].copy_from_slice(&self.salt);
        }
        Ok(())
    }

    /// The 256-bit key `key` stands for on a file whose salt is `salt`: a password's PBKDF2 (slow
    /// on purpose), a raw key as it is. Opening the file with `Key::Raw` of it is opening it with
    /// `key`, without the PBKDF2 each time.
    pub(crate) fn raw_key(key: &Key, salt: &[u8; SALT]) -> [u8; 32] {
        let mut k = [0u8; 32];
        match key {
            Key::Password(p) => pbkdf2::pbkdf2_hmac::<Sha512>(p.as_bytes(), salt, KDF_ITERATIONS, &mut k),
            Key::Raw(raw) => k = *raw,
        }
        k
    }

    pub(crate) fn encrypted(&self, pgno: u32, plain: &[u8]) -> Result<Vec<u8>> {
        let mut out = vec![0u8; self.page_size];
        self.encrypt(pgno, plain, &mut out)?;
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(fill: u8) -> Vec<u8> {
        let mut p = vec![fill; DEFAULT_PAGE_SIZE];
        p[..16].copy_from_slice(PLAIN_MAGIC);
        p
    }

    #[test]
    fn round_trip_and_tampering() {
        let c = Codec::new(&Key::Raw([7; 32]), [3; 16], DEFAULT_PAGE_SIZE);
        for pgno in [1u32, 2, 9] {
            let plain = page(pgno as u8);
            let enc = c.encrypted(pgno, &plain).unwrap();
            assert_ne!(&enc[16..DEFAULT_PAGE_SIZE - RESERVE], &plain[16..DEFAULT_PAGE_SIZE - RESERVE]);
            let mut back = vec![0u8; DEFAULT_PAGE_SIZE];
            c.decrypt(pgno, &enc, &mut back).unwrap();
            assert_eq!(&back[..DEFAULT_PAGE_SIZE - RESERVE], &plain[..DEFAULT_PAGE_SIZE - RESERVE]);
            // Every bit that matters is checked: a flipped bit is tampering, never data.
            for at in [if pgno == 1 { 16 } else { 0 }, 500, DEFAULT_PAGE_SIZE - RESERVE, DEFAULT_PAGE_SIZE - 1] {
                let mut bad = enc.clone();
                bad[at] ^= 1;
                assert!(c.decrypt(pgno, &bad, &mut back).is_err(), "page {pgno}, byte {at}");
            }
            // A page moved to another number fails too.
            assert!(c.decrypt(pgno + 1, &enc, &mut back).is_err());
        }
        // Two writes of the same page differ (a new IV each time).
        assert_ne!(c.encrypted(2, &page(1)).unwrap(), c.encrypted(2, &page(1)).unwrap());
        // The wrong key fails the HMAC.
        let other = Codec::new(&Key::Raw([8; 32]), [3; 16], DEFAULT_PAGE_SIZE);
        let enc = c.encrypted(2, &page(5)).unwrap();
        let mut back = vec![0u8; DEFAULT_PAGE_SIZE];
        assert!(other.decrypt(2, &enc, &mut back).is_err());
    }

    #[test]
    fn password_key_is_pbkdf2() {
        // The same password and salt give the same key; another salt, another key.
        let a = Codec::new(&Key::Password("รหัสผ่าน".into()), [1; 16], DEFAULT_PAGE_SIZE);
        let b = Codec::new(&Key::Password("รหัสผ่าน".into()), [1; 16], DEFAULT_PAGE_SIZE);
        let c = Codec::new(&Key::Password("รหัสผ่าน".into()), [2; 16], DEFAULT_PAGE_SIZE);
        assert_eq!(a.key, b.key);
        assert_ne!(a.key, c.key);
        assert_ne!(a.key, a.hmac_key);
    }
}
