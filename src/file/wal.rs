//! A database in WAL mode: the newest pages are in the `-wal` file beside it, and the `-shm` file
//! (the wal-index) says how far its committed frames go and where each page's newest frame is.
//! Written from sqlite.org/fileformat2.html (section 4) and sqlite.org/walformat.html.
//!
//! **Reading** takes a read lock in the -shm as SQLite's readers do, so a writer may keep adding
//! frames meanwhile but never overwrites the ones read nor copies past them into the database
//! file. phai-sql keeps its own map of page to frame, grown as the WAL grows. When no program
//! has built the wal-index, it scans the -wal itself, checksums and all, holding the WRITE lock.
//!
//! **Writing** holds the WRITE lock: a transaction's pages are appended as frames (the last one
//! marked as the commit, with the database's size) with their running checksum, the WAL is
//! flushed, and the wal-index is brought up to date the way SQLite's readers look pages up - page
//! numbers in order and a hash table per 4,096 frames - before its header (both copies) says
//! where the WAL ends now. A WAL that is all copied into the file starts over (new salts) when no
//! reader is using it.
//!
//! **A checkpoint** copies each page's newest frame into the database file, no further than any
//! reader's mark, and notes how far it got (nBackfill).
//!
//! Windows refuses to read or write a byte of a file that another handle has locked, and the
//! -shm's locks are taken on its bytes 120..136. SQLite maps the file into memory, which locks
//! don't stop; phai-sql reads and writes it with ReadFile and WriteFile, so it never touches
//! those bytes (nBackfillAttempted, at 128, is left to SQLite).

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use crate::error::{corrupt, Error, Result};
use crate::storage::{FileStorage, Storage};

const WAL_HEADER: u64 = 32;
const FRAME_HEADER: u64 = 24;
const VERSION: u32 = 3_007_000;
/// The -shm's locks: WRITE, CKPT, RECOVER, READ(0..5), then DMS.
const LOCK_BASE: u64 = 120;
const WRITE_LOCK: u64 = LOCK_BASE;
const CKPT_LOCK: u64 = LOCK_BASE + 1;
const DMS_LOCK: u64 = LOCK_BASE + 8;
fn read_lock(i: usize) -> u64 {
    LOCK_BASE + 3 + i as u64
}
const READERS: usize = 5;
const NOT_USED: u32 = 0xffff_ffff;
/// The -shm bytes phai-sql reads and writes at its start: the two header copies, nBackfill
/// and the read marks. The lock bytes come after.
const SHM_DATA: usize = 120;
/// Where the first block's page numbers start.
const SHM_HEADER: u64 = 136;
/// How many bytes of frames are put together before each write (frames whole: one at least).
const WRITE_CHUNK: usize = 256 * 1024;

/// The wal-index in blocks of 32 KB: page numbers of 4,096 frames (4,062 in the first, after the
/// header), then 8,192 two-byte hash slots.
const BLOCK: u64 = 32_768;
const NPAGE: u32 = 4096;
const NPAGE_ONE: u32 = 4062;
const NSLOT: usize = 8192;
const HASH_AT: u64 = 16_384;

fn le(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(b[at..at + 4].try_into().expect("4 bytes"))
}

fn be(b: &[u8], at: usize) -> u32 {
    u32::from_be_bytes(b[at..at + 4].try_into().expect("4 bytes"))
}

/// The WAL's checksum: over pairs of 32-bit words, in the byte order the WAL's magic number says.
#[inline]
fn checksum(big_endian: bool, data: &[u8], mut s: (u32, u32)) -> (u32, u32) {
    if !big_endian {
        let (mut s0, mut s1) = s;
        let mut chunks = data.chunks_exact(64);
        for c in &mut chunks {
            let mut k = 0;
            while k < 64 {
                let x0 = u32::from_le_bytes([c[k], c[k + 1], c[k + 2], c[k + 3]]);
                let x1 = u32::from_le_bytes([c[k + 4], c[k + 5], c[k + 6], c[k + 7]]);
                s0 = s0.wrapping_add(x0).wrapping_add(s1);
                s1 = s1.wrapping_add(x1).wrapping_add(s0);
                k += 8;
            }
        }
        for w in chunks.remainder().chunks_exact(8) {
            let x0 = u32::from_le_bytes([w[0], w[1], w[2], w[3]]);
            let x1 = u32::from_le_bytes([w[4], w[5], w[6], w[7]]);
            s0 = s0.wrapping_add(x0).wrapping_add(s1);
            s1 = s1.wrapping_add(x1).wrapping_add(s0);
        }
        return (s0, s1);
    }
    for w in data.chunks_exact(8) {
        let (x0, x1) = (be(w, 0), be(w, 4));
        s.0 = s.0.wrapping_add(x0).wrapping_add(s.1);
        s.1 = s.1.wrapping_add(x1).wrapping_add(s.0);
    }
    s
}

/// A copy of the wal-index header is good: built, the version known, its checksum right (it is
/// computed in the machine's byte order, little-endian on every machine Phai runs on).
fn index_header_ok(h: &[u8]) -> bool {
    le(h, 0) == VERSION && h[12] == 1 && checksum(false, &h[..40], (0, 0)) == (le(h, 40), le(h, 44))
}

/// Which block of the wal-index holds frame `f`, and the frame before that block's first.
fn block_of(f: u32) -> (u32, u32) {
    let ih = (f + NPAGE - NPAGE_ONE - 1) / NPAGE;
    (ih, if ih == 0 { 0 } else { NPAGE_ONE + (ih - 1) * NPAGE })
}

/// Where block `ih`'s page numbers start in the -shm.
fn pages_at(ih: u32) -> u64 {
    u64::from(ih) * BLOCK + if ih == 0 { SHM_HEADER } else { 0 }
}

fn block_frames(ih: u32) -> usize {
    if ih == 0 { NPAGE_ONE as usize } else { NPAGE as usize }
}

fn hash_key(pgno: u32) -> usize {
    (pgno.wrapping_mul(383) as usize) & (NSLOT - 1)
}

/// Four random bytes for a new WAL's salt.
fn random_u32() -> u32 {
    use std::hash::{BuildHasher, Hasher};
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    h.write_u128(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0));
    h.finish() as u32
}

/// What the read in progress holds in the -shm file.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Hold {
    Nothing,
    /// READ(i), shared. READ(0) means the WAL is all copied into the file: read the file alone.
    Slot(usize),
    /// The WRITE lock: the wal-index wasn't built, so the WAL was scanned with nobody writing.
    Write,
}

/// How hard a checkpoint tries, as SQLite's modes.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Mode {
    Passive,
    Full,
    Restart,
    Truncate,
}

/// How a try to start writing went.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Start {
    Writing,
    /// Another program is writing.
    Busy,
    /// Another program committed after this read began: start a new read first.
    Stale,
}

/// Where the last scan of an unindexed WAL stopped, to go on from there next time.
#[derive(Clone, Copy, PartialEq)]
struct Scanned {
    salts: [u8; 8],
    frames: u32,
    n_page: u32,
    sum: (u32, u32),
    big: bool,
}

/// One block of the wal-index, as read from the -shm.
struct Block {
    ih: u32,
    pages: Vec<u32>,
    hash: Vec<u16>,
}

pub(crate) struct Wal {
    wal_path: PathBuf,
    wal: Option<FileStorage>,
    /// The -wal opened for writing, once this connection writes.
    wal_w: Option<FileStorage>,
    shm: FileStorage,
    page_size: usize,
    hold: Hold,
    /// This connection holds the WRITE lock (to write, or to read an unindexed WAL).
    write_lock: bool,
    writing: bool,
    /// The read's snapshot: committed frames 1..=mx_frame, the database's size then, and whether
    /// pages come from the WAL at all.
    mx_frame: u32,
    n_page: u32,
    use_wal: bool,
    /// The wal-index header the read began from (None when the index wasn't built).
    hdr: Option<[u8; 48]>,
    /// What the snapshot was made from, to tell whether anything changed since the last read.
    ident: Option<[u8; 48]>,
    changed: bool,
    /// Page number to its newest frame, for frames 1..=map_upto of the WAL whose salts are
    /// map_salts.
    map: HashMap<u32, u32>,
    map_salts: [u8; 8],
    map_upto: u32,
    scanned: Option<Scanned>,
    /// The page number in each committed frame an unindexed scan found, in order (to build the
    /// wal-index from).
    frame_pages: Vec<u32>,
    /// Frames this write transaction spilled into the WAL before its commit, none marked as the
    /// commit: no reader or recovery takes them, and this connection reads its pages there.
    pending: Option<Pending>,
    /// The -shm's header and read marks as memory (Windows), made once the file holds them.
    #[cfg(windows)]
    head_map: std::cell::RefCell<Option<crate::storage::MappedHead>>,
    /// Reused staging buffer for assembling WAL frames across commits/spills (a chunk long).
    write_buf: Vec<u8>,
    /// Salts and highest frame number already flushed by this connection (`sync()`), so an
    /// immediate `autocheckpoint` in the same connection skips a redundant WAL `sync()`.
    synced_salts: [u8; 8],
    synced_upto: u32,
    /// Cached wal-index block and the wal-index header `hdr` it matches, avoiding 32 KB `-shm`
    /// reads, heap allocations, and full-block rewrites on every single-row commit.
    idx_block: Option<Block>,
    idx_hdr: Option<[u8; 48]>,
    shm_buf: Vec<u8>,
}

/// Frames appended by the transaction in progress: from frame `base` + 1, with the running
/// checksum after the last.
struct Pending {
    base: u32,
    salts: [u8; 8],
    big: bool,
    sum: (u32, u32),
    /// Frames written so far (each already in the wal-index, as SQLite puts them there as it
    /// writes them: readers look at no entry past the last commit).
    count: u32,
    /// Page number to its newest frame among them.
    map: HashMap<u32, u32>,
}

fn side(db: &Path, ext: &str) -> PathBuf {
    let mut s = db.as_os_str().to_owned();
    s.push(ext);
    PathBuf::from(s)
}

impl Wal {
    /// Opens the -shm (making it if there is none, as SQLite does) and takes its DMS lock shared,
    /// which tells other programs a connection is alive. The first one to open the file clears
    /// what a crashed one may have left in the -shm.
    pub(crate) fn open(db: &Path, page_size: usize) -> Result<Wal> {
        let shm_path = side(db, "-shm");
        let shm = FileStorage::open_shared_memory(&shm_path)
            .map_err(|e| Error::Unsupported(format!("the file is in WAL mode, and its -shm file can't be opened for the wal-index: {e}")))?;
        let mut tries = 0;
        loop {
            if shm.lock_bytes(DMS_LOCK, 1, true) {
                shm.clear()?;
                shm.unlock_bytes(DMS_LOCK, 1);
            }
            if shm.lock_bytes(DMS_LOCK, 1, false) {
                break;
            }
            tries += 1;
            if tries > 100 {
                return Err(Error::Busy("another program is setting up the -shm file".into()));
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        Ok(Wal {
            wal_path: side(db, "-wal"),
            wal: None,
            wal_w: None,
            shm,
            page_size,
            hold: Hold::Nothing,
            write_lock: false,
            writing: false,
            mx_frame: 0,
            n_page: 0,
            use_wal: false,
            hdr: None,
            ident: None,
            changed: true,
            map: HashMap::new(),
            map_salts: [0; 8],
            map_upto: 0,
            scanned: None,
            frame_pages: Vec::new(),
            pending: None,
            #[cfg(windows)]
            head_map: std::cell::RefCell::new(None),
            write_buf: Vec::new(),
            synced_salts: [0; 8],
            synced_upto: 0,
            idx_block: None,
            idx_hdr: None,
            shm_buf: Vec::new(),
        })
    }

    pub(crate) fn reading(&self) -> bool {
        self.hold != Hold::Nothing
    }

    pub(crate) fn writing(&self) -> bool {
        self.writing
    }

    /// Whether this read sees something other than the previous one did.
    pub(crate) fn changed(&self) -> bool {
        self.changed
    }

    /// Committed frames in the WAL, as the last read saw it.
    pub(crate) fn frames(&self) -> u32 {
        self.mx_frame
    }

    /// The database's size in pages, if the WAL says (else the file's header does).
    pub(crate) fn page_count(&self) -> Option<u32> {
        (self.mx_frame > 0).then_some(self.n_page)
    }

    /// Where page `n` is in the -wal file, if this read takes it from there.
    pub(crate) fn frame_of(&self, n: u32) -> Option<u64> {
        if let Some(&f) = self.pending.as_ref().and_then(|p| p.map.get(&n)) {
            return Some(self.frame_at(f) + FRAME_HEADER);
        }
        if !self.use_wal {
            return None;
        }
        let f = *self.map.get(&n)?;
        (f <= self.mx_frame).then(|| self.frame_at(f) + FRAME_HEADER)
    }

    fn frame_at(&self, f: u32) -> u64 {
        WAL_HEADER + u64::from(f - 1) * (FRAME_HEADER + self.page_size as u64)
    }

    pub(crate) fn read_page(&self, at: u64, buf: &mut [u8]) -> Result<()> {
        let w = self.wal.as_ref().ok_or_else(|| corrupt("a page is in a -wal file that isn't there"))?;
        w.read_at(at, buf).map_err(|e| corrupt(format!("a page in the -wal file can't be read: {e}")))
    }

    fn open_wal(&mut self) -> Result<bool> {
        if self.wal.is_none() {
            match FileStorage::open_read_only(&self.wal_path) {
                Ok(f) => self.wal = Some(f),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
                Err(e) => return Err(e.into()),
            }
        }
        Ok(true)
    }

    fn writer(&mut self) -> Result<&FileStorage> {
        if self.wal_w.is_none() {
            let w = FileStorage::open_or_create(&self.wal_path)?;
            // As SQLite opens its WAL (UNIXFILE_DIRSYNC): the folder flushed with the first flush.
            w.sync_dir_later(&self.wal_path);
            self.wal_w = Some(w);
        }
        Ok(self.wal_w.as_ref().expect("opened"))
    }

    /// The -shm's first bytes (headers, nBackfill, read marks), and whether the index is built.
    fn shm_head(&self) -> Result<([u8; SHM_DATA], bool)> {
        let mut b = [0u8; SHM_DATA];
        let read = self.read_shm_data(&mut b);
        let built = read && b[..48] == b[48..96] && index_header_ok(&b[..48]);
        Ok((b, built))
    }

    /// The -shm's first SHM_DATA bytes (the header twice, the backfill count, the read marks),
    /// false if the file doesn't hold its whole header (SHM_HEADER bytes) yet. From the memory
    /// view on Windows (made the first time the file is long enough), else read from the file in
    /// one call: a file shorter than the header fails the read, so its length isn't asked.
    fn read_shm_data(&self, out: &mut [u8; SHM_DATA]) -> bool {
        #[cfg(windows)]
        {
            let mut m = self.head_map.borrow_mut();
            if m.is_none() {
                *m = self.shm.map_head(SHM_HEADER as usize);
            }
            if let Some(v) = m.as_ref() {
                v.copy_to(out);
                return true;
            }
        }
        let mut whole = [0u8; SHM_HEADER as usize];
        if self.shm.read_at(0, &mut whole).is_err() {
            return false;
        }
        out.copy_from_slice(&whole[..SHM_DATA]);
        true
    }

    fn check_page_size(&self, h: &[u8]) -> Result<()> {
        let size = u32::from(u16::from_le_bytes([h[14], h[15]]));
        let size = if size == 1 { 65536 } else { size };
        // The page size is only there once the WAL has frames: an index built over an empty WAL
        // holds 0.
        if le(h, 16) > 0 && size as usize != self.page_size {
            return Err(Error::Unsupported("the wal-index is for another page size (VACUUM changed it): open the file again".into()));
        }
        Ok(())
    }

    /// Starts a read. False: another program holds a lock in the way for a moment; try again.
    pub(crate) fn begin_read(&mut self) -> Result<bool> {
        debug_assert_eq!(self.hold, Hold::Nothing);
        let (b, built) = self.shm_head()?;
        if !built {
            return self.begin_read_unindexed();
        }
        let h: [u8; 48] = b[..48].try_into().expect("48 bytes");
        self.check_page_size(&h)?;
        let (mx, n_page, backfill) = (le(&h, 16), le(&h, 20), le(&b, 96));
        let (slot, mark) = if mx == backfill {
            // Everything in the WAL is in the file too: read the file alone, holding READ(0) so
            // nobody copies into it meanwhile.
            if !self.shm.lock_bytes(read_lock(0), 1, false) {
                return Ok(false);
            }
            (0, 0)
        } else {
            // The read mark nearest the end of the WAL without passing it; if none is at the end,
            // set one there.
            let (mut best, mut bi) = (0u32, 0usize);
            for i in 1..READERS {
                let m = le(&b, 100 + 4 * i);
                if m != NOT_USED && m <= mx && (bi == 0 || m > best) {
                    (best, bi) = (m, i);
                }
            }
            if best < mx || bi == 0 {
                for i in 1..READERS {
                    if self.shm.lock_bytes(read_lock(i), 1, true) {
                        let wrote = self.shm.write_raw(100 + 4 * i as u64, &mx.to_le_bytes());
                        self.shm.unlock_bytes(read_lock(i), 1);
                        if wrote.is_ok() {
                            (best, bi) = (mx, i);
                            break;
                        }
                    }
                }
            }
            if bi == 0 || !self.shm.lock_bytes(read_lock(bi), 1, false) {
                return Ok(false);
            }
            (bi, best)
        };
        // Nothing moved between the look and the lock?
        let mut c = [0u8; SHM_DATA];
        let same = self.read_shm_data(&mut c) && c[..48] == h && (slot == 0 || le(&c, 100 + 4 * slot) == mark);
        if !same {
            self.shm.unlock_bytes(read_lock(slot), 1);
            return Ok(false);
        }
        self.hold = Hold::Slot(slot);
        self.hdr = Some(h);
        let use_wal = slot != 0 && mx > 0;
        if use_wal {
            if !self.open_wal()? {
                self.end_read();
                return Err(corrupt("the wal-index has frames but there is no -wal file"));
            }
            let salts: [u8; 8] = h[32..40].try_into().expect("8 bytes");
            if let Err(e) = self.grow_map(salts, mx) {
                self.end_read();
                return Err(e);
            }
        }
        self.set_snapshot(h, mx, n_page, use_wal);
        Ok(true)
    }

    fn set_snapshot(&mut self, ident: [u8; 48], mx: u32, n_page: u32, use_wal: bool) {
        self.changed = self.ident != Some(ident);
        self.ident = Some(ident);
        self.mx_frame = mx;
        self.n_page = n_page;
        self.use_wal = use_wal;
    }

    /// Adds the frames up to `mx` to the page map, reading their headers; starts again after the
    /// WAL was restarted (new salts).
    fn grow_map(&mut self, salts: [u8; 8], mx: u32) -> Result<()> {
        self.scanned = None;
        if salts != self.map_salts || mx < self.map_upto {
            self.map.clear();
            self.map_upto = 0;
            self.map_salts = salts;
        }
        let w = self.wal.as_ref().expect("opened");
        let mut head = [0u8; FRAME_HEADER as usize];
        for f in self.map_upto + 1..=mx {
            w.read_at(self.frame_at(f), &mut head).map_err(|e| corrupt(format!("frame {f} of the -wal file can't be read: {e}")))?;
            if head[8..16] != salts {
                return Err(corrupt(format!("frame {f} of the -wal file isn't from this WAL")));
            }
            self.map.insert(be(&head, 0), f);
        }
        self.map_upto = mx;
        Ok(())
    }

    /// The wal-index isn't built: hold WRITE (no writer, no recovery, so no checkpoint either) and
    /// find the last committed frame by the checksums, going on from the last scan when the WAL is
    /// the same one.
    fn begin_read_unindexed(&mut self) -> Result<bool> {
        if !self.write_lock {
            if !self.shm.lock_bytes(WRITE_LOCK, 1, true) {
                return Ok(false);
            }
            self.write_lock = true;
        }
        self.hold = Hold::Write;
        self.hdr = None;
        match self.scan() {
            Ok(s) => {
                let mut ident = [0xff; 48];
                ident[..8].copy_from_slice(&s.salts);
                ident[8..12].copy_from_slice(&s.frames.to_le_bytes());
                ident[12..16].copy_from_slice(&s.n_page.to_le_bytes());
                self.set_snapshot(ident, s.frames, s.n_page, s.frames > 0);
                Ok(true)
            }
            Err(e) => {
                self.end_read();
                Err(e)
            }
        }
    }

    fn scan(&mut self) -> Result<Scanned> {
        let none = Scanned { salts: [0; 8], frames: 0, n_page: 0, sum: (0, 0), big: false };
        if !self.open_wal()? {
            self.scanned = Some(none);
            self.frame_pages.clear();
            return Ok(none);
        }
        let w = self.wal.as_ref().expect("opened");
        let len = w.len()?;
        let mut h = [0u8; WAL_HEADER as usize];
        if len < WAL_HEADER || w.read_at(0, &mut h).is_err() {
            self.scanned = Some(none);
            self.frame_pages.clear();
            return Ok(none);
        }
        let magic = be(&h, 0);
        let big = magic == 0x377f_0683;
        if (magic & !1) != 0x377f_0682 || be(&h, 4) != VERSION || be(&h, 8) as usize != self.page_size || checksum(big, &h[..24], (0, 0)) != (be(&h, 24), be(&h, 28)) {
            // Not a WAL worth anything (never written, or from another page size): the file alone.
            self.scanned = Some(none);
            self.frame_pages.clear();
            return Ok(none);
        }
        let salts: [u8; 8] = h[16..24].try_into().expect("8 bytes");
        let mut s = match self.scanned {
            Some(prev) if prev.salts == salts && self.map_salts == salts && self.map_upto == prev.frames && self.frame_pages.len() == prev.frames as usize => prev,
            _ => {
                self.map.clear();
                self.frame_pages.clear();
                self.map_salts = salts;
                self.map_upto = 0;
                Scanned { salts, frames: 0, n_page: 0, sum: (be(&h, 24), be(&h, 28)), big }
            }
        };
        let ps = self.page_size;
        let mut frame = vec![0u8; FRAME_HEADER as usize + ps];
        let mut pending = Vec::new();
        let mut sum = s.sum;
        let mut f = s.frames;
        loop {
            let at = WAL_HEADER + u64::from(f) * (FRAME_HEADER + ps as u64);
            if at + frame.len() as u64 > len || w.read_at(at, &mut frame).is_err() {
                break;
            }
            if frame[8..16] != salts {
                break;
            }
            sum = checksum(big, &frame[..8], sum);
            sum = checksum(big, &frame[FRAME_HEADER as usize..], sum);
            if sum != (be(&frame, 16), be(&frame, 20)) {
                break;
            }
            f += 1;
            pending.push((be(&frame, 0), f));
            let n_truncate = be(&frame, 4);
            if n_truncate > 0 {
                // A commit: its frames and those before it count.
                for (p, fr) in pending.drain(..) {
                    self.map.insert(p, fr);
                    self.frame_pages.push(p);
                }
                s = Scanned { salts, frames: f, n_page: n_truncate, sum, big };
            }
        }
        self.map_upto = s.frames;
        self.scanned = Some(s);
        Ok(s)
    }

    /// Ends the read: its lock goes.
    pub(crate) fn end_read(&mut self) {
        if let Hold::Slot(i) = self.hold {
            self.shm.unlock_bytes(read_lock(i), 1);
        }
        self.hold = Hold::Nothing;
        self.release_write();
    }

    fn release_write(&mut self) {
        if self.write_lock && !self.writing && self.hold != Hold::Write {
            self.shm.unlock_bytes(WRITE_LOCK, 1);
            self.write_lock = false;
        }
    }

    // ------------------------------------------------------------ writing

    /// Takes the WRITE lock for a write transaction, inside a read. The read must see the newest
    /// commit, or what is written would be built on an old state.
    pub(crate) fn begin_write(&mut self) -> Result<Start> {
        if self.writing {
            return Ok(Start::Writing);
        }
        match self.hold {
            Hold::Nothing => Ok(Start::Stale),
            Hold::Write => {
                // Nobody built the wal-index: build it, as SQLite's recovery does, so that the
                // others can find the frames this writes.
                if !self.recover()? {
                    return Ok(Start::Busy);
                }
                self.writing = true;
                Ok(Start::Writing)
            }
            Hold::Slot(slot) => {
                if !self.shm.lock_bytes(WRITE_LOCK, 1, true) {
                    return Ok(Start::Busy);
                }
                self.write_lock = true;
                let (b, built) = self.shm_head()?;
                if !built || Some(<[u8; 48]>::try_from(&b[..48]).expect("48 bytes")) != self.hdr {
                    self.release_write();
                    return Ok(Start::Stale);
                }
                if self.idx_hdr != self.hdr || self.hdr.is_none() {
                    self.idx_block = None;
                    self.idx_hdr = None;
                }
                self.writing = true;
                if slot == 0 && self.mx_frame > 0 {
                    self.restart()?;
                }
                Ok(Start::Writing)
            }
        }
    }

    /// The writing ends (committed or not): the WRITE lock goes, unless the read needs it.
    pub(crate) fn end_write(&mut self) {
        if self.pending.take().is_some() {
            self.idx_block = None;
            self.idx_hdr = None;
        }
        self.writing = false;
        self.release_write();
    }

    /// Writes a new header into both copies, the second first: a reader that reads the two while
    /// it changes sees them differ and tries again.
    fn write_header(&self, h: &mut [u8; 48]) -> Result<()> {
        h[0..4].copy_from_slice(&VERSION.to_le_bytes());
        let change = le(h, 8).wrapping_add(1);
        h[8..12].copy_from_slice(&change.to_le_bytes());
        h[12] = 1;
        let sz = self.page_size as u32;
        h[14..16].copy_from_slice(&(((sz & 0xff00) | (sz >> 16)) as u16).to_le_bytes());
        let c = checksum(false, &h[..40], (0, 0));
        h[40..44].copy_from_slice(&c.0.to_le_bytes());
        h[44..48].copy_from_slice(&c.1.to_le_bytes());
        self.shm.write_raw(48, h)?;
        self.shm.write_raw(0, h)?;
        Ok(())
    }

    /// The WAL is all in the file and this read reads the file alone: start the WAL over (new
    /// salts, no frames), if no reader is using it. Otherwise frames go on being added.
    fn restart(&mut self) -> Result<()> {
        if !self.shm.lock_bytes(read_lock(1), (READERS - 1) as u64, true) {
            return Ok(());
        }
        let h = self.hdr.expect("a header");
        let r = self.restart_header(h);
        self.shm.unlock_bytes(read_lock(1), (READERS - 1) as u64);
        r
    }

    /// Writes the header of a WAL started over: no frames, salt1 + 1 and a new salt2, nothing
    /// copied, one read mark at 0. The caller holds READ(1..5), so no reader is in the WAL.
    fn restart_header(&mut self, mut h: [u8; 48]) -> Result<()> {
        h[16..20].copy_from_slice(&0u32.to_le_bytes());
        let salt1 = u32::from_be_bytes(h[32..36].try_into().expect("4 bytes")).wrapping_add(1);
        h[32..36].copy_from_slice(&salt1.to_be_bytes());
        h[36..40].copy_from_slice(&random_u32().to_be_bytes());
        self.write_header(&mut h)?;
        self.shm.write_raw(96, &0u32.to_le_bytes())?;
        self.shm.write_raw(104, &0u32.to_le_bytes())?;
        for i in 2..READERS {
            self.shm.write_raw(100 + 4 * i as u64, &NOT_USED.to_le_bytes())?;
        }
        self.hdr = Some(h);
        self.ident = Some(h);
        self.mx_frame = 0;
        self.use_wal = false;
        self.map.clear();
        self.map_upto = 0;
        self.map_salts = h[32..40].try_into().expect("8 bytes");
        self.idx_block = None;
        self.idx_hdr = None;
        Ok(())
    }

    /// Reads block `ih` of the wal-index (zeros past the end of the -shm).
    fn load_block(&mut self, ih: u32) -> Result<Block> {
        let n = block_frames(ih);
        let need = (n * 4).max(NSLOT * 2);
        self.shm_buf.clear();
        self.shm_buf.resize(need, 0);
        let len = self.shm.len()?;
        let pg_at = pages_at(ih);
        let pg_bytes = n * 4;
        if pg_at < len {
            let have = ((len - pg_at) as usize).min(pg_bytes);
            self.shm.read_at(pg_at, &mut self.shm_buf[..have])?;
        }
        let pages: Vec<u32> = self.shm_buf[..pg_bytes].chunks_exact(4).map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect();
        let hs_bytes = NSLOT * 2;
        self.shm_buf[..hs_bytes].fill(0);
        let hs_at = u64::from(ih) * BLOCK + HASH_AT;
        if hs_at < len {
            let have = ((len - hs_at) as usize).min(hs_bytes);
            self.shm.read_at(hs_at, &mut self.shm_buf[..have])?;
        }
        let hash: Vec<u16> = self.shm_buf[..hs_bytes].chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        Ok(Block { ih, pages, hash })
    }

    fn write_block(&mut self, b: &Block) -> Result<()> {
        let pg_bytes = b.pages.len() * 4;
        self.shm_buf.clear();
        self.shm_buf.reserve(pg_bytes.max(NSLOT * 2));
        for &p in &b.pages {
            self.shm_buf.extend_from_slice(&p.to_le_bytes());
        }
        self.shm.write_raw(pages_at(b.ih), &self.shm_buf)?;
        self.shm_buf.clear();
        for &h in &b.hash {
            self.shm_buf.extend_from_slice(&h.to_le_bytes());
        }
        self.shm.write_raw(u64::from(b.ih) * BLOCK + HASH_AT, &self.shm_buf)?;
        Ok(())
    }

    fn flush_block_range(&mut self, b: &Block, full: bool, pg_lo: usize, pg_hi: usize, hs_lo: usize, hs_hi: usize) -> Result<()> {
        if full {
            return self.write_block(b);
        }
        if pg_lo < pg_hi {
            self.shm_buf.clear();
            self.shm_buf.reserve((pg_hi - pg_lo) * 4);
            for &p in &b.pages[pg_lo..pg_hi] {
                self.shm_buf.extend_from_slice(&p.to_le_bytes());
            }
            self.shm.write_raw(pages_at(b.ih) + (pg_lo as u64) * 4, &self.shm_buf)?;
        }
        if hs_lo < hs_hi {
            self.shm_buf.clear();
            self.shm_buf.reserve((hs_hi - hs_lo) * 2);
            for &h in &b.hash[hs_lo..hs_hi] {
                self.shm_buf.extend_from_slice(&h.to_le_bytes());
            }
            self.shm.write_raw(u64::from(b.ih) * BLOCK + HASH_AT + (hs_lo as u64) * 2, &self.shm_buf)?;
        }
        Ok(())
    }

    /// Builds the wal-index from an unindexed scan, holding WRITE, CKPT and RECOVER as SQLite's
    /// recovery does. False: another program holds one of them.
    fn recover(&mut self) -> Result<bool> {
        if !self.shm.lock_bytes(CKPT_LOCK, 2, true) {
            return Ok(false);
        }
        let r = (|| -> Result<()> {
            let s = self.scanned.unwrap_or(Scanned { salts: [0; 8], frames: 0, n_page: 0, sum: (0, 0), big: false });
            let mut blocks: Vec<Block> = Vec::new();
            for (k, &p) in self.frame_pages.iter().enumerate().take(s.frames as usize) {
                let f = k as u32 + 1;
                let (ih, zero) = block_of(f);
                if blocks.last().is_none_or(|b| b.ih != ih) {
                    blocks.push(Block { ih, pages: vec![0; block_frames(ih)], hash: vec![0; NSLOT] });
                }
                let b = blocks.last_mut().expect("pushed");
                let idx = (f - zero) as usize;
                b.pages[idx - 1] = p;
                let mut key = hash_key(p);
                while b.hash[key] != 0 {
                    key = (key + 1) & (NSLOT - 1);
                }
                b.hash[key] = idx as u16;
            }
            if blocks.is_empty() {
                blocks.push(Block { ih: 0, pages: vec![0; block_frames(0)], hash: vec![0; NSLOT] });
            }
            for b in &blocks {
                self.write_block(b)?;
            }
            self.shm.write_raw(96, &0u32.to_le_bytes())?;
            self.shm.write_raw(100, &0u32.to_le_bytes())?;
            for i in 1..READERS {
                if self.shm.lock_bytes(read_lock(i), 1, true) {
                    let mark = if i == 1 && s.frames > 0 { s.frames } else { NOT_USED };
                    let w = self.shm.write_raw(100 + 4 * i as u64, &mark.to_le_bytes());
                    self.shm.unlock_bytes(read_lock(i), 1);
                    w?;
                }
            }
            let mut h = [0u8; 48];
            h[13] = s.big as u8;
            h[16..20].copy_from_slice(&s.frames.to_le_bytes());
            h[20..24].copy_from_slice(&s.n_page.to_le_bytes());
            h[24..28].copy_from_slice(&s.sum.0.to_le_bytes());
            h[28..32].copy_from_slice(&s.sum.1.to_le_bytes());
            h[32..40].copy_from_slice(&s.salts);
            self.write_header(&mut h)?;
            self.hdr = Some(h);
            self.idx_block = blocks.pop();
            self.idx_hdr = Some(h);
            Ok(())
        })();
        self.shm.unlock_bytes(CKPT_LOCK, 2);
        r.map(|()| true)
    }

    /// Where this transaction's frames go: after those it spilled, or after the WAL's last commit.
    /// A WAL starting over gets its new header now, with new salts so that frames left from
    /// before can't be taken for this WAL's.
    fn begin_frames(&mut self) -> Result<Pending> {
        if let Some(p) = self.pending.take() {
            return Ok(p);
        }
        let h = self.hdr.ok_or_else(|| corrupt("writing without a wal-index"))?;
        let committed = le(&h, 16);
        if committed > 0 {
            return Ok(Pending { base: committed, salts: h[32..40].try_into().expect("8 bytes"), big: h[13] == 1, sum: (le(&h, 24), le(&h, 28)), count: 0, map: HashMap::new() });
        }
        let ps = self.page_size;
        let w = self.writer()?;
        let mut old = [0u8; WAL_HEADER as usize];
        let seq = if w.len()? >= WAL_HEADER && w.read_at(0, &mut old).is_ok() && (be(&old, 0) & !1) == 0x377f_0682 { be(&old, 12).wrapping_add(1) } else { 0 };
        let salt1 = u32::from_be_bytes(h[32..36].try_into().expect("4 bytes")).wrapping_add(1);
        let mut wh = [0u8; WAL_HEADER as usize];
        wh[0..4].copy_from_slice(&0x377f_0682u32.to_be_bytes());
        wh[4..8].copy_from_slice(&VERSION.to_be_bytes());
        wh[8..12].copy_from_slice(&(ps as u32).to_be_bytes());
        wh[12..16].copy_from_slice(&seq.to_be_bytes());
        wh[16..20].copy_from_slice(&salt1.to_be_bytes());
        wh[20..24].copy_from_slice(&random_u32().to_be_bytes());
        let s = checksum(false, &wh[..24], (0, 0));
        wh[24..28].copy_from_slice(&s.0.to_be_bytes());
        wh[28..32].copy_from_slice(&s.1.to_be_bytes());
        w.write_at(0, &wh)?;
        Ok(Pending { base: 0, salts: wh[16..24].try_into().expect("8 bytes"), big: false, sum: s, count: 0, map: HashMap::new() })
    }

    /// Appends frames after `p`'s, one write per frame as SQLite writes them (a power cut tears at
    /// most the frame being written, which its checksum then shows). The last is marked as the
    /// commit, with the database's size, when `commit` is given. `p` moves on only once all are
    /// written. The frames are put together and written a chunk at a time (WRITE_CHUNK), in one
    /// buffer kept between calls, never all of them at once.
    fn write_frames(&mut self, p: &mut Pending, pages: &[(u32, Rc<[u8]>)], commit: Option<u32>, track_map: bool) -> Result<()> {
        let ps = self.page_size;
        let frame = FRAME_HEADER as usize + ps;
        let first = p.base + p.count + 1;
        let per_chunk = (WRITE_CHUNK / frame).max(1);
        let mut buf = std::mem::take(&mut self.write_buf);
        buf.clear();
        buf.reserve(per_chunk.min(pages.len()) * frame);
        let mut sum = p.sum;
        let res = (|| -> Result<()> {
            let mut off = self.frame_at(first);
            for (k, (pgno, data)) in pages.iter().enumerate() {
                let mut fh = [0u8; FRAME_HEADER as usize];
                fh[0..4].copy_from_slice(&pgno.to_be_bytes());
                let mark = if k + 1 == pages.len() { commit.unwrap_or(0) } else { 0 };
                fh[4..8].copy_from_slice(&mark.to_be_bytes());
                fh[8..16].copy_from_slice(&p.salts);
                sum = checksum(p.big, &fh[..8], sum);
                sum = checksum(p.big, data, sum);
                fh[16..20].copy_from_slice(&sum.0.to_be_bytes());
                fh[20..24].copy_from_slice(&sum.1.to_be_bytes());
                buf.extend_from_slice(&fh);
                buf.extend_from_slice(data);
                if buf.len() >= per_chunk * frame || k + 1 == pages.len() {
                    crate::storage::write_run(self.writer()?, off, &buf, frame)?;
                    off += buf.len() as u64;
                    buf.clear();
                }
            }
            Ok(())
        })();
        buf.clear();
        self.write_buf = buf;
        res?;
        // Into the wal-index now, as SQLite's walFrames does: entries left past `first - 1` by a
        // writer that never committed are cleared on the way.
        let committed_before = first - 1;
        let mut cur: Option<Block> = None;
        let mut full = false;
        let (mut pg_lo, mut pg_hi) = (usize::MAX, 0usize);
        let (mut hs_lo, mut hs_hi) = (usize::MAX, 0usize);
        let idx_res = (|| -> Result<()> {
            for (k, (pgno, _)) in pages.iter().enumerate() {
                let f = first + k as u32;
                let (ih, zero) = block_of(f);
                if cur.as_ref().is_none_or(|b| b.ih != ih) {
                    if let Some(done) = cur.take() {
                        self.flush_block_range(&done, full, pg_lo, pg_hi, hs_lo, hs_hi)?;
                        self.idx_block = Some(done);
                    }
                    let next_b = match self.idx_block.take() {
                        Some(b) if b.ih == ih => b,
                        _ => self.load_block(ih)?,
                    };
                    cur = Some(next_b);
                    full = false;
                    pg_lo = usize::MAX;
                    pg_hi = 0;
                    hs_lo = usize::MAX;
                    hs_hi = 0;
                }
                let b = cur.as_mut().expect("loaded");
                let idx = (f - zero) as usize;
                if idx == 1 {
                    b.pages.fill(0);
                    b.hash.fill(0);
                    full = true;
                } else if b.pages[idx - 1] != 0 {
                    let limit = committed_before.saturating_sub(zero);
                    for h in &mut b.hash {
                        if u32::from(*h) > limit {
                            *h = 0;
                        }
                    }
                    b.pages[limit as usize..].fill(0);
                    full = true;
                }
                b.pages[idx - 1] = *pgno;
                pg_lo = pg_lo.min(idx - 1);
                pg_hi = pg_hi.max(idx);
                let mut key = hash_key(*pgno);
                while b.hash[key] != 0 {
                    key = (key + 1) & (NSLOT - 1);
                }
                b.hash[key] = idx as u16;
                hs_lo = hs_lo.min(key);
                hs_hi = hs_hi.max(key + 1);
            }
            if let Some(done) = cur.take() {
                self.flush_block_range(&done, full, pg_lo, pg_hi, hs_lo, hs_hi)?;
                self.idx_block = Some(done);
            }
            Ok(())
        })();
        if let Err(e) = idx_res {
            self.idx_block = None;
            self.idx_hdr = None;
            return Err(e);
        }
        p.sum = sum;
        p.count += pages.len() as u32;
        if track_map {
            for (k, (pgno, _)) in pages.iter().enumerate() {
                p.map.insert(*pgno, first + k as u32);
            }
        }
        Ok(())
    }

    /// Spills pages of the write transaction in progress into the WAL, as frames not marked as a
    /// commit (not flushed: the commit flushes them with its own).
    pub(crate) fn spill(&mut self, pages: &[(u32, Rc<[u8]>)]) -> Result<()> {
        debug_assert!(self.writing);
        let mut p = self.begin_frames()?;
        let r = self.write_frames(&mut p, pages, None, true);
        self.pending = Some(p);
        r?;
        self.open_wal()?;
        Ok(())
    }

    /// The transaction rolled back: the frames it spilled are forgotten (the next writer writes
    /// over them).
    pub(crate) fn discard_pending(&mut self) {
        self.pending = None;
        self.idx_block = None;
        self.idx_hdr = None;
    }

    /// Appends a transaction's pages to the WAL as frames (after any it spilled), flushes it, and
    /// brings the wal-index up to date. `n_page` is the database's size after it.
    pub(crate) fn commit(&mut self, pages: &[(u32, Rc<[u8]>)], n_page: u32) -> Result<()> {
        debug_assert!(self.writing);
        let mut h = self.hdr.ok_or_else(|| corrupt("writing without a wal-index"))?;
        let had_spilled = self.pending.is_some();
        let mut p = self.begin_frames()?;
        let committed = p.base;
        let first_this = committed + p.count + 1;
        if let Err(e) = self.write_frames(&mut p, pages, Some(n_page), had_spilled) {
            self.pending = Some(p);
            self.idx_block = None;
            self.idx_hdr = None;
            return Err(e);
        }
        if let Err(e) = self.writer()?.sync() {
            if !had_spilled {
                for (k, (pgno, _)) in pages.iter().enumerate() {
                    p.map.insert(*pgno, first_this + k as u32);
                }
            }
            self.pending = Some(p);
            self.idx_block = None;
            self.idx_hdr = None;
            return Err(e.into());
        }
        self.synced_salts = p.salts;
        self.synced_upto = committed + p.count;
        let mx = committed + p.count;
        let (sum, salts, big) = (p.sum, p.salts, p.big);
        h[13] = big as u8;
        h[16..20].copy_from_slice(&mx.to_le_bytes());
        h[20..24].copy_from_slice(&n_page.to_le_bytes());
        h[24..28].copy_from_slice(&sum.0.to_le_bytes());
        h[28..32].copy_from_slice(&sum.1.to_le_bytes());
        h[32..40].copy_from_slice(&salts);
        if committed == 0 {
            self.shm.write_raw(96, &0u32.to_le_bytes())?;
        }
        self.write_header(&mut h)?;
        self.idx_hdr = Some(h);
        // This connection's own view: the frames it just wrote. The map must first hold every
        // frame before them: while this read read the file alone (the WAL all copied in), the map
        // wasn't kept up to date, and frames other programs wrote meanwhile would otherwise be
        // skipped, leaving older frames of their pages in the map.
        self.open_wal()?;
        if committed > 0 {
            self.grow_map(salts, committed)?;
        } else if salts != self.map_salts {
            self.map.clear();
            self.map_salts = salts;
        }
        if had_spilled {
            for (&pgno, &f) in &p.map {
                self.map.insert(pgno, f);
            }
        } else {
            for (k, (pgno, _)) in pages.iter().enumerate() {
                self.map.insert(*pgno, first_this + k as u32);
            }
        }
        self.map_upto = mx;
        self.scanned = None;
        self.hdr = Some(h);
        self.ident = Some(h);
        self.mx_frame = mx;
        self.n_page = n_page;
        self.use_wal = true;
        self.changed = false;
        Ok(())
    }

    // ------------------------------------------------------------ checkpoints

    /// Takes a lock, waiting while `wait` says to go on waiting.
    fn lock_waiting(&self, off: u64, len: u64, wait: &mut dyn FnMut() -> bool) -> bool {
        loop {
            if self.shm.lock_bytes(off, len, true) {
                return true;
            }
            if !wait() {
                return false;
            }
        }
    }

    /// Makes sure the wal-index is built: Some(true) when it is (or was just built from a scan of
    /// the WAL), Some(false) when another program holds the locks recovery needs, None when
    /// there is no WAL to index.
    fn build_index(&mut self) -> Result<Option<bool>> {
        if self.shm_head()?.1 {
            return Ok(Some(true));
        }
        if !self.begin_read_unindexed()? {
            return Ok(Some(false));
        }
        let ok = self.recover();
        self.end_read();
        if !ok? {
            return Ok(Some(false));
        }
        Ok(if self.shm_head()?.1 { Some(true) } else { None })
    }

    /// Copies frames into the database file. Gives whether it gave up waiting (busy), the
    /// frames in the WAL and how many are now in the file - after a TRUNCATE, (0, 0) as SQLite
    /// says; None when there is no wal-index to work from.
    /// Called with no read in progress.
    ///
    /// - **PASSIVE** waits for nobody: as far as no reader still needs.
    /// - **FULL** waits (through `wait`, the busy timeout) for the writer to finish and holds
    ///   WRITE so no new one starts, then for every reader of an older snapshot, and copies it
    ///   all.
    /// - **RESTART** then also waits until no reader is in the WAL, and starts it over, so the
    ///   next writer writes from its beginning.
    /// - **TRUNCATE** does the same and cuts the -wal file to nothing.
    pub(crate) fn checkpoint(&mut self, db: &dyn Storage, mode: Mode, wait: &mut dyn FnMut() -> bool) -> Result<Option<(bool, u32, u32)>> {
        debug_assert_eq!(self.hold, Hold::Nothing);
        // Nobody built the wal-index (a WAL left by a crash, or copied without its -shm): build it
        // from the WAL first, as SQLite's checkpoint runs recovery. Before, this answered "nothing
        // to copy", and rekey_file / convert_file then copied a file without its WAL's pages.
        match self.build_index()? {
            Some(true) => {}
            Some(false) => {
                let (b, _) = self.shm_head()?;
                return Ok(Some((true, le(&b, 16), le(&b, 96))));
            }
            None => return Ok(None),
        }
        let mut never = || false;
        let wait: &mut dyn FnMut() -> bool = if mode == Mode::Passive { &mut never } else { wait };
        if !self.lock_waiting(CKPT_LOCK, 1, wait) {
            let (b, _) = self.shm_head()?;
            return Ok(Some((mode != Mode::Passive, le(&b, 16), le(&b, 96))));
        }
        let mut held_write = false;
        if mode != Mode::Passive {
            held_write = self.lock_waiting(WRITE_LOCK, 1, wait);
        }
        let r = if mode != Mode::Passive && !held_write {
            let (b, _) = self.shm_head()?;
            Ok((true, le(&b, 16), le(&b, 96)))
        } else {
            self.checkpoint_locked(db, mode, wait)
        };
        if held_write {
            self.shm.unlock_bytes(WRITE_LOCK, 1);
        }
        self.shm.unlock_bytes(CKPT_LOCK, 1);
        r.map(Some)
    }

    fn checkpoint_locked(&mut self, db: &dyn Storage, mode: Mode, wait: &mut dyn FnMut() -> bool) -> Result<(bool, u32, u32)> {
        let (b, built) = self.shm_head()?;
        if !built {
            return Ok((false, 0, 0));
        }
        let h: [u8; 48] = b[..48].try_into().expect("48 bytes");
        self.check_page_size(&h)?;
        let (mx, n_page, backfill) = (le(&h, 16), le(&h, 20), le(&b, 96));
        let mut busy = false;
        // No further than any reader still using its mark (FULL and up wait for them). Only when
        // something is left to copy, as SQLite does: an older header must not move marks back.
        let mut safe = mx;
        for i in (1..READERS).filter(|_| backfill < mx) {
            let y = le(&b, 100 + 4 * i);
            if safe > y {
                if self.lock_waiting(read_lock(i), 1, wait) {
                    let mark = if i == 1 { safe } else { NOT_USED };
                    let w = self.shm.write_raw(100 + 4 * i as u64, &mark.to_le_bytes());
                    self.shm.unlock_bytes(read_lock(i), 1);
                    w?;
                } else {
                    safe = y;
                    busy = mode != Mode::Passive;
                }
            }
        }
        let mut done = backfill;
        if backfill < safe {
            // READ(0) exclusive: nobody is reading the file alone while it changes.
            if self.lock_waiting(read_lock(0), 1, wait) {
                let r = self.backfill(db, &h, backfill, safe, mx, n_page);
                self.shm.unlock_bytes(read_lock(0), 1);
                done = r?;
            } else {
                busy = mode != Mode::Passive;
            }
        }
        if mode >= Mode::Restart && mx > 0 {
            if done < mx {
                busy = true;
            } else if self.lock_waiting(read_lock(1), (READERS - 1) as u64, wait) {
                // Nobody reads the WAL now (only the file): start it over.
                let r = (|| -> Result<()> {
                    // The header taken over only if it is the one this connection's cache was
                    // built from; if another program committed since, the next read must start
                    // afresh (found by review: else a stale cache was taken for current).
                    let current = self.ident == Some(h);
                    self.restart_header(h)?;
                    if !current {
                        self.ident = None;
                        self.hdr = None;
                    }
                    if mode == Mode::Truncate {
                        self.wal = None;
                        self.writer()?.set_len(0)?;
                    }
                    Ok(())
                })();
                self.shm.unlock_bytes(read_lock(1), (READERS - 1) as u64);
                r?;
                // SQLite answers RESTART with the frames as they were, TRUNCATE with zeros.
                return Ok(if mode == Mode::Truncate { (false, 0, 0) } else { (false, mx, done) });
            } else {
                busy = true;
            }
        } else if mode == Mode::Truncate && mx == 0 {
            // Already started over: cut whatever an earlier WAL left in the file.
            if self.lock_waiting(read_lock(1), (READERS - 1) as u64, wait) {
                let r = self.writer().and_then(|w| Ok(w.set_len(0)?));
                self.shm.unlock_bytes(read_lock(1), (READERS - 1) as u64);
                r?;
            } else {
                busy = true;
            }
        }
        Ok((busy, mx, done))
    }

    /// Copies each page's newest frame among backfill+1..=safe into the file, the WAL flushed
    /// first and the file after, and notes how far it got.
    fn backfill(&mut self, db: &dyn Storage, h: &[u8; 48], backfill: u32, safe: u32, mx: u32, n_page: u32) -> Result<u32> {
        let mut newest = BTreeMap::new();
        let mut cur: Option<Block> = None;
        let use_cached_idx = self.idx_hdr == Some(*h);
        for f in backfill + 1..=safe {
            let (ih, zero) = block_of(f);
            let p = if use_cached_idx && self.idx_block.as_ref().is_some_and(|b| b.ih == ih) {
                self.idx_block.as_ref().expect("checked").pages[(f - zero - 1) as usize]
            } else {
                if cur.as_ref().is_none_or(|b| b.ih != ih) {
                    cur = Some(self.load_block(ih)?);
                }
                cur.as_ref().expect("loaded").pages[(f - zero - 1) as usize]
            };
            if p == 0 {
                return Err(corrupt(format!("frame {f} has no page number in the wal-index")));
            }
            newest.insert(p, f);
        }
        if !self.open_wal()? {
            return Err(corrupt("the wal-index has frames but there is no -wal file"));
        }
        let salts = &h[32..40];
        // The WAL on the disk before the file changes (skipped only when this connection already
        // flushed these exact salts up to `safe`, and never skipped during power-cut tests).
        if crate::testing::is_active() || self.synced_salts != salts || self.synced_upto < safe {
            self.writer()?.sync()?;
            self.synced_salts.copy_from_slice(salts);
            self.synced_upto = safe;
        }
        let ps = self.page_size;
        let mut frame = vec![0u8; FRAME_HEADER as usize + ps];
        let w = self.wal.as_ref().expect("opened");
        {
            let max_batch = (256 * 1024).max(ps);
            let mut run_buf: Vec<u8> = Vec::new();
            let mut run_start = 0u32;
            let mut run_next = 0u32;
            for (p, f) in newest {
                if safe == mx && p > n_page {
                    continue;
                }
                w.read_at(self.frame_at(f), &mut frame).map_err(|e| corrupt(format!("frame {f} can't be read: {e}")))?;
                if be(&frame, 0) != p || &frame[8..16] != salts {
                    return Err(corrupt(format!("frame {f} of the -wal file isn't what the wal-index says")));
                }
                let page_bytes = &frame[FRAME_HEADER as usize..];
                if !run_buf.is_empty() && (p != run_next || run_buf.len() + ps > max_batch) {
                    crate::storage::write_run(db, u64::from(run_start - 1) * ps as u64, &run_buf, ps)?;
                    run_buf.clear();
                }
                if run_buf.is_empty() {
                    run_start = p;
                }
                run_buf.extend_from_slice(page_bytes);
                run_next = p + 1;
            }
            if !run_buf.is_empty() {
                crate::storage::write_run(db, u64::from(run_start - 1) * ps as u64, &run_buf, ps)?;
            }
        }
        if safe == mx && n_page > 0 {
            let want = u64::from(n_page) * ps as u64;
            if db.len()? != want {
                db.set_len(want)?;
            }
        }
        db.sync()?;
        self.shm.write_raw(96, &safe.to_le_bytes())?;
        Ok(safe)
    }

    /// The last connection closing (it holds EXCLUSIVE on the database file): everything is
    /// copied into the file and the -wal is deleted, as SQLite does.
    /// Gives whether the -wal is gone (false: something kept a frame from being copied).
    pub(crate) fn close(&mut self, db: &dyn Storage) -> Result<bool> {
        self.writing = false;
        self.end_read();
        if let Some((busy, mx, done)) = self.checkpoint(db, Mode::Passive, &mut || false)? {
            if !busy && mx == done {
                self.wal = None;
                self.wal_w = None;
                match std::fs::remove_file(&self.wal_path) {
                    Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
                    _ => return Ok(true),
                }
            }
        }
        Ok(false)
    }
}

impl Drop for Wal {
    fn drop(&mut self) {
        self.writing = false;
        self.end_read();
        // The view goes before the DMS lock: once that is gone, another program may cut the -shm.
        #[cfg(windows)]
        self.head_map.borrow_mut().take();
        self.shm.unlock_bytes(DMS_LOCK, 1);
    }
}
