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

use crate::error::Result;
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

/// How many bytes of a part go to the disk at a time: each page's original is read straight into
/// this buffer and the buffer written once it is this full, so a part of thousands of pages never
/// sits in memory whole (2026-12-01: holding the originals and the part whole took up to 16 MB
/// during a big UPDATE's spills).
const CHUNK: usize = 256 * 1024;

/// Fills `buf` (a page long) with page `n` as the database file holds it before the transaction.
pub(crate) type Original<'a> = dyn FnMut(u32, &mut [u8]) -> Result<()> + 'a;

/// Writes the journal: the database's size before the transaction and the original of each of
/// `pages` (only pages that existed before it), each read by `original`. Flushed before returning.
/// `journal` is empty (made with create_truncated).
pub(crate) fn write(journal: &dyn Storage, page_size: usize, orig_pages: u32, pages: &[u32], original: &mut Original) -> Result<()> {
    write_part(journal, 0, new_init(), page_size, orig_pages, pages, original)
}

/// A journal's checksum start value, new for each journal.
fn new_init() -> u32 {
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.subsec_nanos()).unwrap_or(1);
    t ^ 0x5348_4149
}

/// One part of a journal, at `at` (a sector boundary): its header, then its records. As SQLite's
/// pager does (writeJournalHdr, syncJournal) when the disk doesn't promise safe appends: the
/// magic number and the record count stay zero until the records are on the disk, then go in and
/// are flushed. A part cut off before that ends the playback there, so a record torn by a power
/// cut is never played back over a page the database still holds intact; and a part's header is
/// never written again once pages it guards may be in the database.
fn write_part(journal: &dyn Storage, at: u64, init: u32, page_size: usize, orig_pages: u32, pages: &[u32], original: &mut Original) -> Result<()> {
    let need = SECTOR + pages.len().saturating_mul(page_size + 8);
    let mut out = Vec::with_capacity(need.min(SECTOR + CHUNK + page_size + 8));
    out.resize(SECTOR, 0);
    out[12..16].copy_from_slice(&init.to_be_bytes());
    out[16..20].copy_from_slice(&orig_pages.to_be_bytes());
    out[20..24].copy_from_slice(&(SECTOR as u32).to_be_bytes());
    out[24..28].copy_from_slice(&(page_size as u32).to_be_bytes());
    let mut pos = at;
    for &n in pages {
        out.extend_from_slice(&n.to_be_bytes());
        let s = out.len();
        out.resize(s + page_size, 0);
        original(n, &mut out[s..])?;
        let sum = checksum(init, &out[s..]);
        out.extend_from_slice(&sum.to_be_bytes());
        if out.len() >= CHUNK {
            journal.write_at(pos, &out)?;
            pos += out.len() as u64;
            out.clear();
        }
    }
    if !out.is_empty() {
        journal.write_at(pos, &out)?;
    }
    journal.sync()?;
    let mut head = [0u8; 12];
    head[..8].copy_from_slice(&MAGIC);
    head[8..].copy_from_slice(&(pages.len() as u32).to_be_bytes());
    journal.write_at(at, &head)?;
    journal.sync()?;
    Ok(())
}

/// A journal written in parts: when a transaction's changed pages no longer fit in memory, some
/// of them go into the database file before the commit (a "spill", as SQLite's pager does), and
/// the originals of those pages must be in the journal, flushed, first. The journal then grows by
/// each spill and finally by the commit.
///
/// Each part is written as SQLite writes one after a spill: a header of its own at the next
/// sector boundary, then its records (`write_part`). The headers already written are never
/// touched again, and playback reads part after part (`play_back`), as pager_playback does.
pub(crate) struct Writer {
    file: crate::storage::FileStorage,
    page_size: usize,
    orig_pages: u32,
    init: u32,
    end: u64,
    /// Where each journaled page's original starts in the journal.
    at: std::collections::HashMap<u32, u64>,
}

impl Writer {
    /// Starts the journal at `file` (made empty) with the originals of `pages`, flushed.
    pub(crate) fn create(file: crate::storage::FileStorage, page_size: usize, orig_pages: u32, pages: &[u32], original: &mut Original) -> Result<Writer> {
        let init = new_init();
        write_part(&file, 0, init, page_size, orig_pages, pages, original)?;
        let mut w = Writer { file, page_size, orig_pages, init, end: SECTOR as u64, at: std::collections::HashMap::with_capacity(pages.len()) };
        for n in pages {
            w.at.insert(*n, w.end + 4);
            w.end += page_size as u64 + 8;
        }
        Ok(w)
    }

    pub(crate) fn has(&self, n: u32) -> bool {
        self.at.contains_key(&n)
    }

    /// Adds originals of pages not journaled yet: a new part at the next sector boundary,
    /// flushed.
    pub(crate) fn append(&mut self, pages: &[u32], original: &mut Original) -> Result<()> {
        let pages: Vec<u32> = pages.iter().copied().filter(|n| !self.at.contains_key(n)).collect();
        if pages.is_empty() {
            return Ok(());
        }
        let part = self.end.div_ceil(SECTOR as u64) * SECTOR as u64;
        write_part(&self.file, part, self.init, self.page_size, self.orig_pages, &pages, original)?;
        self.end = part + SECTOR as u64;
        for n in &pages {
            self.at.insert(*n, self.end + 4);
            self.end += self.page_size as u64 + 8;
        }
        Ok(())
    }

    pub(crate) fn storage(&self) -> &dyn Storage {
        &self.file
    }
}

/// Whether these journal bytes may hold a transaction to roll back. As SQLite's hasHotJournal:
/// any byte but zero at the start (a journal whose header never went in is not hot). A journal
/// whose header was cut off part way is hot by this, and `play_back` then finds no magic number,
/// plays nothing and lets it be deleted, as SQLite's pager_playback does.
pub(crate) fn is_hot(journal: &dyn Storage) -> bool {
    let mut first = [0u8; 1];
    journal.len().is_ok_and(|l| l >= 1) && journal.read_at(0, &mut first).is_ok() && first[0] != 0
}

/// Plays a journal back into the database, as SQLite's pager_playback does: part after part (a
/// header at each sector boundary, then its records), each original page written back, the file
/// cut to its size before the transaction, flushed. A part without its magic number, or a record
/// whose checksum is wrong, ends the playback: what follows was cut off by the power going while
/// the journal itself was written, and those pages had not been touched yet. `hot`: a journal
/// left by a program that stopped (its count of 0 means no records), not this connection's own.
/// A journal that names a super-journal which is gone belongs to a transaction over several files
/// that committed: nothing is played (readSuperJournal).
pub(crate) fn play_back(journal: &dyn Storage, db: &dyn Storage, hot: bool) -> Result<()> {
    let len = journal.len()?;
    if let Some(name) = super_journal(journal, len)? {
        if !std::path::Path::new(&name).exists() {
            return Ok(());
        }
    }
    let mut off = 0u64;
    let mut sector = SECTOR as u64;
    let mut page_size = 0usize;
    let mut orig_pages: Option<u32> = None;
    let mut buf = Vec::new();
    'parts: loop {
        if off > 0 {
            off = off.div_ceil(sector) * sector;
        }
        if off + sector > len {
            break;
        }
        let mut h = [0u8; 28];
        journal.read_at(off, &mut h)?;
        if h[..8] != MAGIC {
            break;
        }
        let be = |at: usize| u32::from_be_bytes([h[at], h[at + 1], h[at + 2], h[at + 3]]);
        let mut n_rec = be(8);
        let init = be(12);
        if orig_pages.is_none() {
            // The first header gives the sector and page sizes.
            let (sec, ps) = (be(20) as u64, be(24) as usize);
            if !(512..=65536).contains(&ps) || !ps.is_power_of_two() || !(32..=65536).contains(&sec) || !sec.is_power_of_two() {
                break;
            }
            sector = sec;
            page_size = ps;
            buf = vec![0u8; ps];
            orig_pages = Some(be(16));
        }
        off += sector;
        let rec = page_size as u64 + 8;
        if n_rec == u32::MAX {
            n_rec = (len.saturating_sub(off) / rec) as u32;
        }
        if n_rec == 0 && !hot {
            // This connection's own journal, its last part not counted yet.
            n_rec = (len.saturating_sub(off) / rec) as u32;
        }
        let orig = orig_pages.unwrap_or(0);
        let lock = crate::file::pager::lock_page(page_size);
        for _ in 0..n_rec {
            if off + rec > len {
                break 'parts;
            }
            let mut num = [0u8; 4];
            journal.read_at(off, &mut num)?;
            journal.read_at(off + 4, &mut buf)?;
            let mut sum = [0u8; 4];
            journal.read_at(off + 4 + page_size as u64, &mut sum)?;
            off += rec;
            let pgno = u32::from_be_bytes(num);
            if pgno == 0 || pgno == lock || checksum(init, &buf) != u32::from_be_bytes(sum) {
                break 'parts;
            }
            if pgno > orig {
                continue;
            }
            db.write_at(u64::from(pgno - 1) * page_size as u64, &buf)?;
        }
    }
    if let Some(orig) = orig_pages {
        db.set_len(u64::from(orig) * page_size as u64)?;
        db.sync()?;
    }
    Ok(())
}

/// The super-journal a journal names at its end, as SQLite's readSuperJournal reads it: the name,
/// its length, the checksum of its bytes and the magic number. None when there is none or it
/// doesn't check out (then the journal is played as usual).
fn super_journal(journal: &dyn Storage, len: u64) -> Result<Option<String>> {
    if len < 16 {
        return Ok(None);
    }
    let mut tail = [0u8; 16];
    journal.read_at(len - 16, &mut tail)?;
    let n = u64::from(u32::from_be_bytes([tail[0], tail[1], tail[2], tail[3]]));
    let sum = u32::from_be_bytes([tail[4], tail[5], tail[6], tail[7]]);
    if tail[8..] != MAGIC || n == 0 || n > len - 16 || n >= 4096 {
        return Ok(None);
    }
    let mut name = vec![0u8; n as usize];
    journal.read_at(len - 16 - n, &mut name)?;
    // SQLite subtracts each byte as a (signed) char.
    let left = name.iter().fold(sum, |c, &b| c.wrapping_sub(b as i8 as i32 as u32));
    // pagerIsSuperJrnlName: "...-mj" and nine hex digits, the third from the end a 9.
    let k = name.len();
    let named = k >= 12 && &name[k - 12..k - 9] == b"-mj" && name[k - 3] == b'9' && name[k - 9..].iter().all(u8::is_ascii_hexdigit);
    if left != 0 || name.contains(&0) || !named {
        return Ok(None);
    }
    Ok(String::from_utf8(name).ok())
}
