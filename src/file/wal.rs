//! Reading a database in WAL mode: the newest pages are in the `-wal` file beside it, and the
//! `-shm` file (the wal-index) says how far its committed frames go. Written from
//! sqlite.org/fileformat2.html (section 4) and sqlite.org/walformat.html.
//!
//! A read takes a read lock in the -shm file, as SQLite's readers do, so a SQLite writer may keep
//! adding frames while it runs but never overwrites the frames it reads nor copies past them into
//! the database file. phai-database keeps its own map of page to frame (it doesn't read the
//! wal-index's hash tables), built from the frames' headers and grown as the WAL grows.
//!
//! When no program has built the wal-index (phai-database is the first to open the file, or the
//! -shm was left behind), it scans the -wal itself, checksums and all, holding the WRITE lock so
//! that nobody writes while it reads.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::error::{corrupt, Error, Result};
use crate::storage::{FileStorage, Storage};

const WAL_HEADER: u64 = 32;
const FRAME_HEADER: u64 = 24;
const INDEX_VERSION: u32 = 3_007_000;
const WAL_VERSION: u32 = 3_007_000;
/// The bytes of the -shm file the locks are taken on: WRITE, CKPT, RECOVER, READ(0..5), then DMS.
const LOCK_BASE: u64 = 120;
const WRITE_LOCK: u64 = LOCK_BASE;
const DMS_LOCK: u64 = LOCK_BASE + 8;
fn read_lock(i: usize) -> u64 {
    LOCK_BASE + 3 + i as u64
}
const READ_MARKS: usize = 5;
const NOT_USED: u32 = 0xffff_ffff;
/// The wal-index header (two copies of 48 bytes) and the checkpoint information after them.
const SHM_HEADER: usize = 136;

fn le(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(b[at..at + 4].try_into().expect("4 bytes"))
}

fn be(b: &[u8], at: usize) -> u32 {
    u32::from_be_bytes(b[at..at + 4].try_into().expect("4 bytes"))
}

/// The WAL's checksum: over pairs of 32-bit words, in the byte order the WAL's magic number says.
fn checksum(big_endian: bool, data: &[u8], mut s: (u32, u32)) -> (u32, u32) {
    for w in data.chunks_exact(8) {
        let (x0, x1) = if big_endian { (be(w, 0), be(w, 4)) } else { (le(w, 0), le(w, 4)) };
        s.0 = s.0.wrapping_add(x0).wrapping_add(s.1);
        s.1 = s.1.wrapping_add(x1).wrapping_add(s.0);
    }
    s
}

/// A copy of the wal-index header is good: built, the version known, its checksum right (it is
/// computed in the machine's byte order, little-endian on every machine Phai runs on).
fn index_header_ok(h: &[u8]) -> bool {
    le(h, 0) == INDEX_VERSION && h[12] == 1 && checksum(false, &h[..40], (0, 0)) == (le(h, 40), le(h, 44))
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

/// Where the last scan of an unindexed WAL stopped, to go on from there next time.
#[derive(Clone, Copy, PartialEq)]
struct Scanned {
    salts: [u8; 8],
    frames: u32,
    n_page: u32,
    sum: (u32, u32),
}

pub(crate) struct Wal {
    wal_path: PathBuf,
    wal: Option<FileStorage>,
    shm: FileStorage,
    page_size: usize,
    hold: Hold,
    /// The read's snapshot: committed frames 1..=mx_frame, the database's size then, and whether
    /// pages come from the WAL at all.
    mx_frame: u32,
    n_page: u32,
    use_wal: bool,
    /// What the snapshot was made from, to tell whether anything changed since the last read.
    ident: Option<[u8; 48]>,
    changed: bool,
    /// Page number to its newest frame, for frames 1..=map_upto of the WAL whose salts are
    /// map_salts.
    map: HashMap<u32, u32>,
    map_salts: [u8; 8],
    map_upto: u32,
    scanned: Option<Scanned>,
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
            shm,
            page_size,
            hold: Hold::Nothing,
            mx_frame: 0,
            n_page: 0,
            use_wal: false,
            ident: None,
            changed: true,
            map: HashMap::new(),
            map_salts: [0; 8],
            map_upto: 0,
            scanned: None,
        })
    }

    pub(crate) fn reading(&self) -> bool {
        self.hold != Hold::Nothing
    }

    /// Whether this read sees something other than the previous one did.
    pub(crate) fn changed(&self) -> bool {
        self.changed
    }

    /// The database's size in pages, if the WAL says (else the file's header does).
    pub(crate) fn page_count(&self) -> Option<u32> {
        (self.mx_frame > 0).then_some(self.n_page)
    }

    /// Where page `n` is in the -wal file, if this read takes it from there.
    pub(crate) fn frame_of(&self, n: u32) -> Option<u64> {
        if !self.use_wal {
            return None;
        }
        let f = *self.map.get(&n)?;
        (f <= self.mx_frame).then(|| WAL_HEADER + u64::from(f - 1) * (FRAME_HEADER + self.page_size as u64) + FRAME_HEADER)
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

    /// Starts a read. False: another program holds a lock in the way for a moment; try again.
    pub(crate) fn begin_read(&mut self) -> Result<bool> {
        debug_assert_eq!(self.hold, Hold::Nothing);
        let mut b = [0u8; SHM_HEADER];
        let built = self.shm.len()? >= SHM_HEADER as u64 && self.shm.read_at(0, &mut b).is_ok() && b[..48] == b[48..96] && index_header_ok(&b[..48]);
        if !built {
            return self.begin_read_unindexed();
        }
        let h: [u8; 48] = b[..48].try_into().expect("48 bytes");
        let (mx, n_page, backfill) = (le(&h, 16), le(&h, 20), le(&b, 96));
        // The page size is only there once the WAL has frames: an index built over an empty WAL
        // holds 0.
        let size = u32::from(u16::from_le_bytes([h[14], h[15]]));
        let size = if size == 1 { 65536 } else { size };
        if mx > 0 && size as usize != self.page_size {
            return Err(Error::Unsupported("the wal-index is for another page size (VACUUM changed it): open the file again".into()));
        }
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
            for i in 1..READ_MARKS {
                let m = le(&b, 100 + 4 * i);
                if m != NOT_USED && m <= mx && (bi == 0 || m > best) {
                    (best, bi) = (m, i);
                }
            }
            if best < mx || bi == 0 {
                for i in 1..READ_MARKS {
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
        let mut c = [0u8; SHM_HEADER];
        let same = self.shm.read_at(0, &mut c).is_ok() && c[..48] == h && (slot == 0 || le(&c, 100 + 4 * slot) == mark);
        if !same {
            self.shm.unlock_bytes(read_lock(slot), 1);
            return Ok(false);
        }
        self.hold = Hold::Slot(slot);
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
        let ps = self.page_size as u64;
        let mut head = [0u8; FRAME_HEADER as usize];
        for f in self.map_upto + 1..=mx {
            w.read_at(WAL_HEADER + u64::from(f - 1) * (FRAME_HEADER + ps), &mut head).map_err(|e| corrupt(format!("frame {f} of the -wal file can't be read: {e}")))?;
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
        if !self.shm.lock_bytes(WRITE_LOCK, 1, true) {
            return Ok(false);
        }
        self.hold = Hold::Write;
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
        let none = Scanned { salts: [0; 8], frames: 0, n_page: 0, sum: (0, 0) };
        if !self.open_wal()? {
            return Ok(none);
        }
        let w = self.wal.as_ref().expect("opened");
        let len = w.len()?;
        let mut h = [0u8; WAL_HEADER as usize];
        if len < WAL_HEADER || w.read_at(0, &mut h).is_err() {
            return Ok(none);
        }
        let magic = be(&h, 0);
        let big = magic == 0x377f_0683;
        if (magic & !1) != 0x377f_0682 || be(&h, 4) != WAL_VERSION || be(&h, 8) as usize != self.page_size || checksum(big, &h[..24], (0, 0)) != (be(&h, 24), be(&h, 28)) {
            // Not a WAL worth anything (never written, or from another page size): the file alone.
            return Ok(none);
        }
        let salts: [u8; 8] = h[16..24].try_into().expect("8 bytes");
        let mut s = match self.scanned {
            Some(prev) if prev.salts == salts && self.map_salts == salts && self.map_upto == prev.frames => prev,
            _ => {
                self.map.clear();
                self.map_salts = salts;
                self.map_upto = 0;
                Scanned { salts, frames: 0, n_page: 0, sum: (be(&h, 24), be(&h, 28)) }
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
                }
                s = Scanned { salts, frames: f, n_page: n_truncate, sum };
            }
        }
        self.map_upto = s.frames;
        self.scanned = Some(s);
        Ok(s)
    }

    /// Ends the read: its lock goes.
    pub(crate) fn end_read(&mut self) {
        match self.hold {
            Hold::Nothing => {}
            Hold::Slot(i) => self.shm.unlock_bytes(read_lock(i), 1),
            Hold::Write => self.shm.unlock_bytes(WRITE_LOCK, 1),
        }
        self.hold = Hold::Nothing;
    }
}

impl Drop for Wal {
    fn drop(&mut self) {
        self.end_read();
        self.shm.unlock_bytes(DMS_LOCK, 1);
    }
}
