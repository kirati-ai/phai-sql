//! The rollback journal, in SQLite's format (sqlite.org/fileformat2.html, "The Rollback Journal"),
//! so SQLite can roll back a transaction phai-sql left half done, and the other way round.
//!
//! A commit:
//! 1. writes the original of every page it changes into the journal, and flushes it
//! 2. writes the new pages into the database, and flushes that
//! 3. deletes the journal, which is the moment the transaction counts as done
//!
//! If the power goes before step 3, the journal is "hot". The next open plays it back, and the
//! database is as it was before the transaction.

use crate::error::{corrupt, Result};
use crate::storage::Storage;

pub(crate) const MAGIC: [u8; 8] = [0xd9, 0xd5, 0x05, 0xf9, 0x20, 0xa1, 0x63, 0xd7];
const SECTOR: usize = 512;

/// SQLite's checksum of a page in the journal: the start value plus every 200th byte from the
/// end.
fn checksum(init: u32, data: &[u8]) -> u32 {
    let mut sum = init;
    let mut i = data.len() as isize - 200;
    while i > 0 {
        sum = sum.wrapping_add(u32::from(data[i as usize]));
        i -= 200;
    }
    sum
}

/// Writes the journal: the database's size before the transaction and the original of each page
/// about to change (only pages that existed before it). Flushed before returning.
pub(crate) fn write<B: AsRef<[u8]>>(journal: &dyn Storage, page_size: usize, orig_pages: u32, originals: &[(u32, B)]) -> Result<()> {
    let init: u32 = {
        let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.subsec_nanos()).unwrap_or(1);
        t ^ 0x5348_4149
    };
    let mut out = vec![0u8; SECTOR];
    out[..8].copy_from_slice(&MAGIC);
    out[8..12].copy_from_slice(&(originals.len() as u32).to_be_bytes());
    out[12..16].copy_from_slice(&init.to_be_bytes());
    out[16..20].copy_from_slice(&orig_pages.to_be_bytes());
    out[20..24].copy_from_slice(&(SECTOR as u32).to_be_bytes());
    out[24..28].copy_from_slice(&(page_size as u32).to_be_bytes());
    out.reserve(originals.len() * (page_size + 8));
    for (n, data) in originals {
        let b = data.as_ref();
        out.extend_from_slice(&n.to_be_bytes());
        out.extend_from_slice(b);
        out.extend_from_slice(&checksum(init, b).to_be_bytes());
    }
    journal.set_len(0)?;
    journal.write_at(0, &out)?;
    journal.sync()?;
    Ok(())
}

/// A journal written in parts: when a transaction's changed pages no longer fit in memory, some
/// of them go into the database file before the commit (a "spill", as SQLite's pager does), and
/// the originals of those pages must be in the journal, flushed, first. The journal then grows by
/// each spill and finally by the commit.
///
/// The first part is written as `write` writes a whole journal (header and records in one write,
/// one flush). Each later part: its records appended and flushed, then the header's record count
/// raised and flushed. A power cut before the count is raised leaves the new records uncounted,
/// and they are for pages not yet written to the database.
pub(crate) struct Writer {
    file: crate::storage::FileStorage,
    page_size: usize,
    init: u32,
    records: u32,
    end: u64,
    /// Where each journaled page's original starts in the journal.
    at: std::collections::HashMap<u32, u64>,
}

impl Writer {
    /// Starts the journal at `file` (emptied) with these originals, flushed. Uses `-1`
    /// (`u32::MAX`) for the header's record count as SQLite does for a journal grown across
    /// spills (fileformat2.html §3.3), so each `append` needs only one flush (playback stops at
    /// the file's end or any torn record's checksum).
    pub(crate) fn create<B: AsRef<[u8]>>(file: crate::storage::FileStorage, page_size: usize, orig_pages: u32, originals: &[(u32, B)]) -> Result<Writer> {
        let init: u32 = {
            let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.subsec_nanos()).unwrap_or(1);
            t ^ 0x5348_4149
        };
        let mut out = vec![0u8; SECTOR];
        out[..8].copy_from_slice(&MAGIC);
        out[8..12].copy_from_slice(&u32::MAX.to_be_bytes());
        out[12..16].copy_from_slice(&init.to_be_bytes());
        out[16..20].copy_from_slice(&orig_pages.to_be_bytes());
        out[20..24].copy_from_slice(&(SECTOR as u32).to_be_bytes());
        out[24..28].copy_from_slice(&(page_size as u32).to_be_bytes());
        out.reserve(originals.len() * (page_size + 8));
        for (n, data) in originals {
            let b = data.as_ref();
            out.extend_from_slice(&n.to_be_bytes());
            out.extend_from_slice(b);
            out.extend_from_slice(&checksum(init, b).to_be_bytes());
        }
        file.set_len(0)?;
        file.write_at(0, &out)?;
        file.sync()?;
        let mut w = Writer { file, page_size, init, records: originals.len() as u32, end: SECTOR as u64, at: std::collections::HashMap::with_capacity(originals.len()) };
        for (n, _) in originals {
            w.at.insert(*n, w.end + 4);
            w.end += page_size as u64 + 8;
        }
        Ok(w)
    }

    pub(crate) fn has(&self, n: u32) -> bool {
        self.at.contains_key(&n)
    }

    /// Adds originals of pages not journaled yet and flushes once (header record count is `-1`).
    pub(crate) fn append<B: AsRef<[u8]>>(&mut self, originals: &[(u32, B)]) -> Result<()> {
        let originals: Vec<&(u32, B)> = originals.iter().filter(|(n, _)| !self.at.contains_key(n)).collect();
        if originals.is_empty() {
            return Ok(());
        }
        let mut out = Vec::with_capacity(originals.len() * (self.page_size + 8));
        for (n, data) in &originals {
            let b = data.as_ref();
            out.extend_from_slice(&n.to_be_bytes());
            out.extend_from_slice(b);
            out.extend_from_slice(&checksum(self.init, b).to_be_bytes());
        }
        self.file.write_at(self.end, &out)?;
        self.file.sync()?;
        let records = self.records + originals.len() as u32;
        for (n, _) in &originals {
            self.at.insert(*n, self.end + 4);
            self.end += self.page_size as u64 + 8;
        }
        self.records = records;
        Ok(())
    }

    pub(crate) fn storage(&self) -> &dyn Storage {
        &self.file
    }
}

/// Whether these journal bytes hold a transaction to roll back.
pub(crate) fn is_hot(journal: &dyn Storage) -> bool {
    let mut head = [0u8; 8];
    journal.len().is_ok_and(|l| l >= 28) && journal.read_at(0, &mut head).is_ok() && head == MAGIC
}

/// Plays a hot journal back into the database: each original page written back, the file cut to
/// its size before the transaction, flushed. Records whose checksum is wrong (cut off by the
/// power going while the journal itself was written) end the playback; those pages had not been
/// touched yet. Gives the database's size in pages afterwards.
pub(crate) fn play_back(journal: &dyn Storage, db: &dyn Storage) -> Result<u32> {
    let mut h = [0u8; 28];
    journal.read_at(0, &mut h)?;
    let be = |at: usize| u32::from_be_bytes([h[at], h[at + 1], h[at + 2], h[at + 3]]);
    let mut n_rec = be(8);
    let init = be(12);
    let orig_pages = be(16);
    let sector = (be(20) as usize).clamp(SECTOR, 1 << 16);
    let page_size = be(24) as usize;
    if !(512..=65536).contains(&page_size) || !page_size.is_power_of_two() {
        return Err(corrupt("the hot journal's page size is wrong"));
    }
    let len = journal.len()?;
    if n_rec == 0 || n_rec == u32::MAX {
        // SQLite leaves the count 0 when it was never filled in: count by the file's length.
        n_rec = (len.saturating_sub(sector as u64) / (page_size as u64 + 8)) as u32;
    }
    let mut at = sector as u64;
    let mut buf = vec![0u8; page_size];
    for _ in 0..n_rec {
        if at + page_size as u64 + 8 > len {
            break;
        }
        let mut num = [0u8; 4];
        journal.read_at(at, &mut num)?;
        journal.read_at(at + 4, &mut buf)?;
        let mut sum = [0u8; 4];
        journal.read_at(at + 4 + page_size as u64, &mut sum)?;
        at += page_size as u64 + 8;
        let pgno = u32::from_be_bytes(num);
        if checksum(init, &buf) != u32::from_be_bytes(sum) {
            break;
        }
        if pgno == 0 || pgno > orig_pages {
            continue;
        }
        db.write_at(u64::from(pgno - 1) * page_size as u64, &buf)?;
    }
    db.set_len(u64::from(orig_pages) * page_size as u64)?;
    db.sync()?;
    Ok(orig_pages)
}
