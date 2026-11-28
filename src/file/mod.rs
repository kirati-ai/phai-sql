//! The file itself, as sqlite.org/fileformat2.html describes it.

pub(crate) mod autovac;
pub mod header;
pub mod varint;

pub(crate) mod btree;
pub(crate) mod check;
pub mod crypt;
pub(crate) mod journal;
pub(crate) mod pager;
pub(crate) mod record;
pub(crate) mod wal;
pub(crate) mod write;

/// A big-endian u16 at `at`, or None past the end.
pub(crate) fn u16_at(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(b.get(at..at.checked_add(2)?)?.try_into().ok()?))
}

/// A big-endian u32 at `at`, or None past the end.
pub(crate) fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(at..at.checked_add(4)?)?.try_into().ok()?))
}
