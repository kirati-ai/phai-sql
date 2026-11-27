//! The 100-byte header at the start of page 1.

use crate::error::{Error, Result};

/// The first 16 bytes of every SQLite 3 file.
pub const MAGIC: &[u8; 16] = b"SQLite format 3\0";

/// The application ID (offset 68) that marks a `.phdb` as Phai's: "PHAI" in ASCII.
pub const PHAI_APPLICATION_ID: u32 = 0x5048_4149;

/// How text is stored.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextEncoding {
    Utf8,
    Utf16Le,
    Utf16Be,
}

/// The database header, read and checked.
#[derive(Clone, Debug)]
pub struct Header {
    /// 512 to 65536, a power of two.
    pub page_size: u32,
    /// 1 for a rollback journal, 2 for WAL.
    pub write_version: u8,
    pub read_version: u8,
    /// Bytes at the end of each page kept for extensions, such as encryption.
    pub reserved: u8,
    pub change_counter: u32,
    /// The size in pages as the header says it; see [`Header::page_count_valid`].
    pub page_count: u32,
    pub freelist_trunk: u32,
    pub freelist_count: u32,
    pub schema_cookie: u32,
    pub schema_format: u32,
    pub default_cache_size: i32,
    /// Non-zero in auto-vacuum and incremental-vacuum files.
    pub largest_root: u32,
    pub text_encoding: TextEncoding,
    pub user_version: u32,
    pub incremental_vacuum: bool,
    pub application_id: u32,
    pub version_valid_for: u32,
    pub sqlite_version: u32,
}

fn be32(b: &[u8], at: usize) -> u32 {
    u32::from_be_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

impl Header {
    pub fn parse(b: &[u8; 100]) -> Result<Header> {
        if &b[0..16] != MAGIC {
            return Err(Error::NotADatabase("the first bytes are not \"SQLite format 3\"".into()));
        }
        let raw = u16::from_be_bytes([b[16], b[17]]);
        let page_size = if raw == 1 { 65536 } else { u32::from(raw) };
        if !(512..=65536).contains(&page_size) || !page_size.is_power_of_two() {
            return Err(Error::Corrupt(format!("page size {page_size} is not a power of two from 512 to 65536")));
        }
        let (write_version, read_version) = (b[18], b[19]);
        if read_version > 2 {
            return Err(Error::Unsupported(format!("file format read version {read_version}")));
        }
        if !(1..=2).contains(&write_version) {
            return Err(Error::Corrupt(format!("file format write version {write_version}")));
        }
        let reserved = b[20];
        if page_size - u32::from(reserved) < 480 {
            return Err(Error::Corrupt(format!("{reserved} reserved bytes leave less than 480 usable in a page")));
        }
        if (b[21], b[22], b[23]) != (64, 32, 32) {
            return Err(Error::Corrupt("the payload fractions are not 64, 32 and 32".into()));
        }
        let text_encoding = match be32(b, 56) {
            // 0 in a file whose schema was never written; SQLite then uses UTF-8.
            0 | 1 => TextEncoding::Utf8,
            2 => TextEncoding::Utf16Le,
            3 => TextEncoding::Utf16Be,
            e => return Err(Error::Corrupt(format!("text encoding {e}"))),
        };
        let schema_format = be32(b, 44);
        if schema_format > 4 {
            return Err(Error::Unsupported(format!("schema format {schema_format}")));
        }
        Ok(Header {
            page_size,
            write_version,
            read_version,
            reserved,
            change_counter: be32(b, 24),
            page_count: be32(b, 28),
            freelist_trunk: be32(b, 32),
            freelist_count: be32(b, 36),
            schema_cookie: be32(b, 40),
            schema_format,
            default_cache_size: be32(b, 48) as i32,
            largest_root: be32(b, 52),
            text_encoding,
            user_version: be32(b, 60),
            incremental_vacuum: be32(b, 64) != 0,
            application_id: be32(b, 68),
            version_valid_for: be32(b, 92),
            sqlite_version: be32(b, 96),
        })
    }

    /// The bytes of a page that hold data: the page size less the reserved bytes.
    pub fn usable_size(&self) -> u32 {
        self.page_size - u32::from(self.reserved)
    }

    /// The header's page count is trusted only when it is non-zero and the change counter
    /// matches the version-valid-for number (older programs didn't keep it).
    pub fn page_count_valid(&self) -> bool {
        self.page_count != 0 && self.change_counter == self.version_valid_for
    }

    /// Whether the file is in WAL mode.
    pub fn wal(&self) -> bool {
        self.write_version == 2 || self.read_version == 2
    }

    /// Whether the file is marked as Phai's (`.phdb`).
    pub fn is_phai(&self) -> bool {
        self.application_id == PHAI_APPLICATION_ID
    }
}
