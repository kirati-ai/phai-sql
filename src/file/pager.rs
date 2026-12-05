//! Pages read from storage, kept in a cache of a fixed number of pages: memory follows the
//! budget, never the size of the file.
//!
//! Three things keep reading cheap:
//! - **A full cache recycles the evicted page's buffer** instead of allocating a new one.
//! - **A scan that reads pages in order gets them 16 at a time** in one read from the operating
//!   system.
//! - **Page numbers are hashed with one multiplication.**
//!
//! **A write transaction's pages stay in memory until there are more of them than the cache
//! holds** (`PRAGMA cache_size`). Then they are all written out before the commit, as SQLite's
//! pager "spills" them, so a transaction of any size needs no more memory than that. The changed
//! pages count inside the cache, as SQLite's do: each one in memory leaves a clean page less room,
//! down to an eighth of the cache kept for reading, so the two together stay near `cache_size`:
//! - **Rollback journal:** the originals of the pages that existed before the transaction go into
//!   the journal and are flushed, then the pages are written into the database file (not
//!   flushed). The connection holds EXCLUSIVE from then on, as SQLite does. A power cut leaves
//!   the journal hot, and the next open puts every original back; a ROLLBACK does the same.
//!   When readers are still there (EXCLUSIVE can't be had), the pages stay in memory for now, as
//!   SQLite's pager leaves them when its spill finds the file busy.
//! - **WAL:** the pages are appended to the -wal as frames with no commit mark, which no reader
//!   and no recovery takes; the commit adds the rest and marks the last.
//! - **SAVEPOINTs and a statement that may be undone** must still find each page as it was when
//!   they began. A spilled page they had not seen change is copied, as it was, into a
//!   sub-journal (a temporary file, SQLite's statement journal) first, encrypted when the
//!   database is.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};
use std::io::ErrorKind;
use std::path::PathBuf;
use std::rc::{Rc, Weak};

use crate::error::{corrupt, Error, Result};
use crate::storage::{Lock, Storage};

/// Pages read at once when reading goes forward page by page (256 KB with 4 KB pages).
const READ_AHEAD: u32 = 64;

/// The most bytes of pages side by side written at once (a spill, a commit).
const RUN_CHUNK: usize = 256 * 1024;

/// The fewest pages a transaction keeps before it spills (SQLite's cache has at least 10).
const MIN_SPILL: usize = 10;

/// Fibonacci hashing of a page number: enough for keys that are small integers.
#[derive(Default)]
struct PageHasher(u64);

impl Hasher for PageHasher {
    fn finish(&self) -> u64 {
        self.0
    }

    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.0 = (self.0.rotate_left(8) ^ u64::from(b)).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        }
    }

    fn write_u32(&mut self, n: u32) {
        self.0 = u64::from(n).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    }
}

/// The pages a write transaction changed, by number.
type DirtyPages = HashMap<u32, Rc<[u8]>, BuildHasherDefault<PageHasher>>;

/// A write transaction's pages at one moment (a SAVEPOINT), to go back to.
pub(crate) struct Snapshot(Rc<SnapInner>);

struct SnapInner {
    dirty: DirtyPages,
    count: u32,
    /// Pages spilled since, as they were at the snapshot: where the sub-journal holds them.
    sub: RefCell<HashMap<u32, u64>>,
}

/// What a page was before the statement first changed it.
enum Before {
    /// Not changed in this transaction: as the file (or the WAL) holds it.
    Clean,
    /// Changed earlier in the transaction: these bytes.
    Mem(Rc<[u8]>),
    /// As the file held it, before a spill wrote over it: in the sub-journal, here.
    Sub(u64),
}

/// Where a transaction's pages may go before its commit.
#[derive(Clone)]
pub(crate) enum SpillTo {
    /// Nowhere: they stay in memory (no journal on disk, or a database in memory).
    Off,
    /// Into the database file, the originals into the rollback journal at this path.
    Journal(PathBuf),
    /// Into the WAL, as frames not yet committed.
    Wal,
}

struct Spill {
    to: SpillTo,
    /// More changed pages than this, and they are spilled.
    limit: usize,
    /// After a spill found the file busy: the count of changed pages to try again at.
    next_try: usize,
    /// The rollback journal, once a spill started it.
    journal: Option<crate::file::journal::Writer>,
    /// Pages of this transaction are in the file or the WAL.
    spilled: bool,
    sub: Option<SubJournal>,
}

/// SQLite's statement journal: pages kept for a SAVEPOINT or a statement, out of memory. A
/// temporary file, deleted when the transaction ends.
struct SubJournal {
    file: Option<crate::storage::FileStorage>,
    path: PathBuf,
    end: u64,
}

impl SubJournal {
    fn new() -> Result<SubJournal> {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let k = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("phai-sql-{}-{k}.stmt", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let file = crate::storage::FileStorage::create_new(&path)?;
        Ok(SubJournal { file: Some(file), path, end: 0 })
    }

    fn write(&mut self, data: &[u8]) -> Result<u64> {
        let at = self.end;
        self.file.as_ref().expect("open").write_at(at, data)?;
        self.end += data.len() as u64;
        Ok(at)
    }

    fn read(&self, at: u64, buf: &mut [u8]) -> Result<()> {
        Ok(self.file.as_ref().expect("open").read_at(at, buf)?)
    }
}

impl Drop for SubJournal {
    fn drop(&mut self) {
        drop(self.file.take());
        let _ = std::fs::remove_file(&self.path);
    }
}

pub(crate) struct Pager {
    storage: Box<dyn Storage>,
    page_size: usize,
    /// Pages in the database, counting a write transaction's new ones.
    page_count: Cell<u32>,
    /// Pages in the file when the write transaction began.
    orig_count: Cell<u32>,
    cache: RefCell<Cache>,
    /// The write transaction's pages, as they will be, that are not written out yet: readers see
    /// these first.
    dirty: RefCell<DirtyPages>,
    /// While a statement runs inside a transaction: each page it changed, as it was before the
    /// statement, and the page count then.
    undo: RefCell<Option<(HashMap<u32, Before, BuildHasherDefault<PageHasher>>, u32)>>,
    /// The SAVEPOINTs alive, which a spill must keep pages for.
    snaps: RefCell<Vec<Weak<SnapInner>>>,
    spill: RefCell<Spill>,
    spilling: Cell<bool>,
    /// A statement's time limit (Database::set_time_limit): past it, reading a page fails. Looked
    /// at every 64 pages.
    deadline: Cell<Option<std::time::Instant>>,
    ticks: Cell<u32>,
    /// In WAL mode: the -wal and -shm files, and the read's snapshot of them.
    wal: RefCell<Option<crate::file::wal::Wal>>,
    /// An encrypted file: pages are decrypted as they are read from the file or the WAL, and
    /// encrypted as they are written. The journal keeps pages as the file holds them (encrypted).
    codec: Option<Rc<crate::file::crypt::Codec>>,
    /// An auto-vacuum file's usable page size (0: not auto-vacuum): new pages skip its
    /// pointer-map pages.
    ptrmap: Cell<usize>,
    /// Counts the changes that may move rows between pages: a whole page written (a balance, a
    /// page given or freed), pages added or cut off, a transaction or statement ended or undone,
    /// another snapshot read. A change made inside a page (`modify`) doesn't count. While it
    /// stays the same, a leaf page remembered for a row still holds that row (`write::Hint`).
    shape: Cell<u64>,
    /// Recycled `Rc<[u8]>` page buffers from rolled-back or evicted pages, avoiding repeated OS
    /// `VirtualAlloc` / heap page zeroing across transactions.
    free_bufs: RefCell<Vec<Rc<[u8]>>>,
    /// Cached spill threshold (`usize::MAX` when `SpillTo::Off`) so `page()` avoids borrowing
    /// `spill` on every page lookup.
    spill_at: Cell<usize>,
}

/// Writes `pages` (in page order) into `file`: pages side by side in one write each, up to
/// RUN_CHUNK bytes at a time, from one buffer of that size.
pub(crate) fn write_runs(file: &dyn Storage, ps: usize, pages: &[(u32, Rc<[u8]>)]) -> Result<()> {
    let max_batch_pages = (RUN_CHUNK / ps).max(1);
    let mut run_buf: Vec<u8> = Vec::new();
    let mut idx = 0;
    while idx < pages.len() {
        let start_pg = pages[idx].0;
        let mut end = idx + 1;
        while end < pages.len() && (end - idx) < max_batch_pages && pages[end].0 == start_pg + (end - idx) as u32 {
            end += 1;
        }
        let off = u64::from(start_pg - 1) * ps as u64;
        if end == idx + 1 {
            file.write_at(off, &pages[idx].1)?;
        } else {
            run_buf.clear();
            run_buf.reserve((end - idx) * ps);
            for (_, data) in &pages[idx..end] {
                run_buf.extend_from_slice(data);
            }
            crate::storage::write_run(file, off, &run_buf, ps)?;
        }
        idx = end;
    }
    Ok(())
}

/// The page SQLite never uses: the one holding the byte at 1 GB, where its locks live.
pub(crate) fn lock_page(page_size: usize) -> u32 {
    (0x4000_0000 / page_size) as u32 + 1
}

struct Cache {
    /// Page number -> index in `slots`.
    map: HashMap<u32, usize, BuildHasherDefault<PageHasher>>,
    /// Clock ring: `(pgno, page_bytes, referenced)`. `pgno == 0` marks a freed slot.
    slots: Vec<(u32, Option<Rc<[u8]>>, Cell<bool>)>,
    free_slots: Vec<usize>,
    hand: usize,
    capacity: usize,
    /// Where an in-order read would go next: a miss there reads ahead.
    next_in_order: u32,
    /// The buffer reads land in before they are cut into pages.
    scratch: Vec<u8>,
}

impl Cache {
    fn new() -> Cache {
        Cache { map: HashMap::default(), slots: Vec::new(), free_slots: Vec::new(), hand: 0, capacity: 0, next_in_order: 0, scratch: Vec::new() }
    }

    #[inline]
    fn len(&self) -> usize {
        self.map.len()
    }

    #[inline]
    fn contains_key(&self, n: &u32) -> bool {
        self.map.contains_key(n)
    }

    /// Looks up page `n` and marks it recently used (even under a shared borrow).
    #[inline]
    fn get(&self, n: u32) -> Option<&Rc<[u8]>> {
        let &idx = self.map.get(&n)?;
        let slot = &self.slots[idx];
        slot.2.set(true);
        slot.1.as_ref()
    }

    fn remove(&mut self, n: &u32) -> Option<Rc<[u8]>> {
        let idx = self.map.remove(n)?;
        let slot = &mut self.slots[idx];
        slot.0 = 0;
        slot.2.set(false);
        let old = slot.1.take();
        self.free_slots.push(idx);
        old
    }

    fn clear(&mut self) {
        self.map.clear();
        self.slots.clear();
        self.free_slots.clear();
        self.hand = 0;
        self.next_in_order = 0;
    }

    fn retain_pages(&mut self, mut keep: impl FnMut(u32) -> bool) {
        for idx in 0..self.slots.len() {
            let pg = self.slots[idx].0;
            if pg != 0 && !keep(pg) {
                self.map.remove(&pg);
                self.slots[idx].0 = 0;
                self.slots[idx].1 = None;
                self.slots[idx].2.set(false);
                self.free_slots.push(idx);
            }
        }
    }

    /// Evicts one unreferenced page using Clock (second-chance) sweep, returning its buffer.
    fn evict_one(&mut self) -> Option<Rc<[u8]>> {
        let nslots = self.slots.len();
        if nslots == 0 || self.map.is_empty() {
            return None;
        }
        if self.hand >= nslots {
            self.hand = 0;
        }
        for _ in 0..=nslots * 2 {
            let idx = self.hand;
            self.hand += 1;
            if self.hand >= nslots {
                self.hand = 0;
            }
            let pg = self.slots[idx].0;
            if pg == 0 {
                continue;
            }
            if self.slots[idx].2.get() {
                self.slots[idx].2.set(false);
                continue;
            }
            self.map.remove(&pg);
            self.slots[idx].0 = 0;
            let buf = self.slots[idx].1.take();
            self.free_slots.push(idx);
            return buf;
        }
        None
    }

    /// How many clean pages the cache keeps while `held` changed pages are in memory beside it:
    /// together no more than `capacity`, as SQLite counts its dirty pages inside its cache, but
    /// never fewer than an eighth of it (and 32), so reading still has room until the spill.
    #[inline]
    fn room(&self, held: usize) -> usize {
        self.capacity.saturating_sub(held).max((self.capacity / 8).max(32))
    }

    /// A buffer for a new page: an evicted unreferenced page's buffer, if the cache is full (it
    /// holds `room` pages) and nobody else holds it.
    fn make_room(&mut self, page_size: usize, room: usize) -> Option<Rc<[u8]>> {
        while self.map.len() >= room {
            let mut b = self.evict_one()?;
            if Rc::get_mut(&mut b).is_some() && b.len() == page_size {
                return Some(b);
            }
        }
        None
    }

    /// Keeps a page, evicting via Clock if the cache is full (it holds `room` pages).
    fn insert(&mut self, n: u32, p: Rc<[u8]>, room: usize) {
        if let Some(&idx) = self.map.get(&n) {
            self.slots[idx].1 = Some(p);
            self.slots[idx].2.set(true);
            return;
        }
        while self.map.len() >= room {
            if self.evict_one().is_none() {
                break;
            }
        }
        let idx = match self.free_slots.pop() {
            Some(idx) => {
                self.slots[idx] = (n, Some(p), Cell::new(true));
                idx
            }
            None => {
                let idx = self.slots.len();
                self.slots.push((n, Some(p), Cell::new(true)));
                idx
            }
        };
        self.map.insert(n, idx);
    }
}

impl Pager {
    pub(crate) fn new(storage: Box<dyn Storage>, page_size: usize, page_count: u32, capacity: usize) -> Pager {
        let pager = Pager {
            storage,
            page_size,
            page_count: Cell::new(page_count),
            orig_count: Cell::new(page_count),
            cache: RefCell::new(Cache::new()),
            dirty: RefCell::new(HashMap::default()),
            undo: RefCell::new(None),
            snaps: RefCell::new(Vec::new()),
            spill: RefCell::new(Spill { to: SpillTo::Off, limit: 0, next_try: 0, journal: None, spilled: false, sub: None }),
            spilling: Cell::new(false),
            deadline: Cell::new(None),
            ticks: Cell::new(0),
            wal: RefCell::new(None),
            codec: None,
            ptrmap: Cell::new(0),
            shape: Cell::new(0),
            free_bufs: RefCell::new(Vec::new()),
            spill_at: Cell::new(usize::MAX),
        };
        pager.set_cache_pages(capacity);
        pager
    }

    fn sync_spill_at(&self) {
        let s = self.spill.borrow();
        if matches!(s.to, SpillTo::Off) {
            self.spill_at.set(usize::MAX);
        } else {
            self.spill_at.set(s.limit.max(s.next_try));
        }
    }

    /// The cache holds `pages` pages (at least 32, so reading ahead works), and a transaction
    /// spills when it has changed more than `pages` (at least 10).
    pub(crate) fn set_cache_pages(&self, pages: usize) {
        {
            let mut c = self.cache.borrow_mut();
            c.capacity = pages.max(32);
            while c.len() > c.capacity {
                if c.evict_one().is_none() {
                    break;
                }
            }
        }
        self.spill.borrow_mut().limit = pages.max(MIN_SPILL);
        self.sync_spill_at();
    }

    pub(crate) fn set_deadline(&self, d: Option<std::time::Instant>) {
        self.deadline.set(d);
    }

    /// Where this write transaction's pages may spill to (set as it begins).
    pub(crate) fn set_spill_to(&self, to: SpillTo) {
        let mut s = self.spill.borrow_mut();
        if !s.spilled {
            s.to = to;
        }
        drop(s);
        self.sync_spill_at();
    }

    /// The rollback journal a spill started, for the commit to go on with or a rollback to play
    /// back.
    pub(crate) fn take_journal(&self) -> Option<crate::file::journal::Writer> {
        self.spill.borrow_mut().journal.take()
    }

    /// The file is auto-vacuum (`usable`: its usable page size), or not (0).
    pub(crate) fn set_auto_vacuum(&self, usable: usize) {
        self.ptrmap.set(usable);
    }

    pub(crate) fn auto_vacuum(&self) -> Option<usize> {
        Some(self.ptrmap.get()).filter(|&u| u > 0)
    }

    pub(crate) fn page_count(&self) -> u32 {
        self.page_count.get()
    }

    /// The database has `n` pages from now on, within the write transaction (VACUUM shrinking
    /// it): pages past the end leave the cache, so a later growth can't find their old bytes.
    pub(crate) fn set_page_count(&self, n: u32) {
        self.reshaped();
        let mut c = self.cache.borrow_mut();
        c.retain_pages(|p| p <= n);
        self.dirty.borrow_mut().retain(|&p, _| p <= n);
        self.page_count.set(n);
    }

    pub(crate) fn page_size(&self) -> usize {
        self.page_size
    }

    pub(crate) fn storage(&self) -> &dyn Storage {
        &*self.storage
    }

    pub(crate) fn orig_count(&self) -> u32 {
        self.orig_count.get()
    }

    /// See `shape` above.
    pub(crate) fn shape(&self) -> u64 {
        self.shape.get()
    }

    fn reshaped(&self) {
        self.shape.set(self.shape.get().wrapping_add(1));
    }

    /// Sets page `n` to `data` within the write transaction.
    pub(crate) fn put(&self, n: u32, data: Vec<u8>) {
        self.reshaped();
        self.store(n, data);
    }

    /// `put` of a page already made as shared bytes (no copy).
    pub(crate) fn put_page(&self, n: u32, data: Rc<[u8]>) {
        self.reshaped();
        self.store_rc(n, data);
    }

    pub(crate) fn take_buf(&self) -> Rc<[u8]> {
        while let Some(mut b) = self.free_bufs.borrow_mut().pop() {
            if b.len() == self.page_size && Rc::get_mut(&mut b).is_some() {
                return b;
            }
        }
        std::iter::repeat_n(0u8, self.page_size).collect()
    }

    fn recycle_buf(&self, mut p: Rc<[u8]>) {
        if p.len() == self.page_size && Rc::get_mut(&mut p).is_some() {
            let mut fb = self.free_bufs.borrow_mut();
            if fb.len() < 512 {
                fb.push(p);
            }
        }
    }

    /// `put` from a slice: reuses `n`'s existing dirty buffer in place when nobody else holds it
    /// (and `undo` already saved its original), or recycles a pooled buffer.
    pub(crate) fn put_slice(&self, n: u32, data: &[u8]) {
        debug_assert_eq!(data.len(), self.page_size);
        self.reshaped();
        {
            let undo = self.undo.borrow();
            let saved = undo.as_ref().is_none_or(|(pages, _)| pages.contains_key(&n));
            if saved {
                let mut dirty = self.dirty.borrow_mut();
                if let Some(buf) = dirty.get_mut(&n).and_then(Rc::get_mut) {
                    buf.copy_from_slice(data);
                    return;
                }
            }
        }
        let mut rc = self.take_buf();
        Rc::get_mut(&mut rc).expect("unique").copy_from_slice(data);
        self.store_rc(n, rc);
    }

    /// Writes page `n` directly via `fill(&mut [u8])`, reusing `n`'s uniquely owned dirty buffer or
    /// a pooled buffer with zero intermediate stack copy.
    pub(crate) fn put_with(&self, n: u32, fill: impl FnOnce(&mut [u8])) {
        self.reshaped();
        {
            let undo = self.undo.borrow();
            let saved = undo.as_ref().is_none_or(|(pages, _)| pages.contains_key(&n));
            if saved {
                let mut dirty = self.dirty.borrow_mut();
                if let Some(buf) = dirty.get_mut(&n).and_then(Rc::get_mut) {
                    fill(buf);
                    return;
                }
            }
        }
        let mut rc = self.take_buf();
        fill(Rc::get_mut(&mut rc).expect("unique"));
        self.store_rc(n, rc);
    }

    /// `put` without counting a change of shape: the page's own content, changed in place.
    fn store(&self, n: u32, data: Vec<u8>) {
        self.store_rc(n, Rc::from(data));
    }

    fn store_rc(&self, n: u32, data: Rc<[u8]>) {
        debug_assert_eq!(data.len(), self.page_size);
        {
            let mut c = self.cache.borrow_mut();
            if self.spill.borrow().spilled {
                c.remove(&n);
            } else {
                let dlen = self.dirty.borrow().len();
                if c.len() + dlen >= c.capacity {
                    c.remove(&n);
                }
            }
        }
        let (before, held) = {
            let mut dirty = self.dirty.borrow_mut();
            (dirty.insert(n, data), dirty.len())
        };
        if before.is_none() {
            // One more changed page in memory: one clean page fewer (see `Cache::room`).
            let mut c = self.cache.borrow_mut();
            let room = c.room(held);
            while c.len() > room {
                match c.evict_one() {
                    Some(old) => self.recycle_buf(old),
                    None => break,
                }
            }
        }
        let mut recycle = None;
        if let Some((pages, _)) = self.undo.borrow_mut().as_mut() {
            if pages.contains_key(&n) {
                recycle = before;
            } else {
                pages.insert(n, match before {
                    Some(p) => Before::Mem(p),
                    None => Before::Clean,
                });
            }
        } else {
            recycle = before;
        }
        if let Some(old) = recycle {
            self.recycle_buf(old);
        }
    }

    /// Mutates page `n` directly in place when it is already a uniquely-owned dirty page (and
    /// already saved for statement undo, if any). Returns `None` if `n` is clean or shared.
    #[inline]
    pub(crate) fn try_modify<R>(&self, n: u32, f: impl FnOnce(&mut [u8]) -> R) -> Option<R> {
        {
            let undo = self.undo.borrow();
            if undo.as_ref().is_some_and(|(pages, _)| !pages.contains_key(&n)) {
                return None;
            }
        }
        let mut dirty = self.dirty.borrow_mut();
        let buf = dirty.get_mut(&n).and_then(Rc::get_mut)?;
        Some(f(buf))
    }

    /// Changes page `n` within the write transaction. A page this transaction already changed (and,
    /// inside a statement that may be undone, already saved for that) is changed where it is, when
    /// nobody else holds it; otherwise it is copied first.
    pub(crate) fn modify(&self, n: u32, f: impl FnOnce(&mut [u8])) -> Result<()> {
        {
            let undo = self.undo.borrow();
            let saved = undo.as_ref().is_none_or(|(pages, _)| pages.contains_key(&n));
            if saved {
                let mut dirty = self.dirty.borrow_mut();
                if let Some(buf) = dirty.get_mut(&n).and_then(Rc::get_mut) {
                    f(buf);
                    return Ok(());
                }
            }
        }
        {
            let mut rc = self.take_buf();
            let src = self.page(n)?;
            Rc::get_mut(&mut rc).expect("unique").copy_from_slice(&src);
            drop(src);
            f(Rc::get_mut(&mut rc).expect("unique"));
            self.store_rc(n, rc);
        }
        Ok(())
    }

    /// A new page at the end of the file, all zeros (the lock page is skipped).
    pub(crate) fn append(&self) -> u32 {
        self.reshaped();
        let mut n = self.page_count.get() + 1;
        // The lock page, and an auto-vacuum file's pointer-map pages, aren't for content.
        while n == lock_page(self.page_size) || self.auto_vacuum().is_some_and(|u| crate::file::autovac::is_ptrmap(n, u, self.page_size)) {
            self.put_with(n, |b| b.fill(0));
            n += 1;
        }
        self.page_count.set(n);
        self.put_with(n, |b| b.fill(0));
        n
    }


    pub(crate) fn set_codec(&mut self, c: Rc<crate::file::crypt::Codec>) {
        self.codec = Some(c);
    }

    pub(crate) fn codec(&self) -> Option<&crate::file::crypt::Codec> {
        self.codec.as_deref()
    }

    /// Page `n`'s bytes as they go to the file: encrypted when the file is.
    pub(crate) fn to_disk<'p>(&self, n: u32, data: &'p [u8]) -> Result<std::borrow::Cow<'p, [u8]>> {
        Ok(match &self.codec {
            Some(c) => std::borrow::Cow::Owned(c.encrypted(n, data)?),
            None => std::borrow::Cow::Borrowed(data),
        })
    }

    pub(crate) fn set_wal(&self, w: crate::file::wal::Wal) {
        *self.wal.borrow_mut() = Some(w);
    }

    pub(crate) fn is_wal(&self) -> bool {
        self.wal.borrow().is_some()
    }

    /// Starts a read of the WAL: false if a lock is in the way for a moment.
    pub(crate) fn wal_begin_read(&self) -> Result<bool> {
        match self.wal.borrow_mut().as_mut() {
            Some(w) if !w.reading() => {
                let ok = w.begin_read()?;
                if ok && w.changed() {
                    self.reshaped();
                }
                Ok(ok)
            }
            _ => Ok(true),
        }
    }

    pub(crate) fn wal_end_read(&self) {
        if let Some(w) = self.wal.borrow_mut().as_mut() {
            w.end_read();
        }
    }

    pub(crate) fn wal_reading(&self) -> bool {
        self.wal.borrow().as_ref().is_some_and(|w| w.reading())
    }

    /// Whether the WAL read sees something the previous one didn't.
    pub(crate) fn wal_changed(&self) -> bool {
        self.wal.borrow().as_ref().is_some_and(|w| w.changed())
    }

    /// Takes the -shm's WRITE lock for a write transaction (in WAL mode).
    pub(crate) fn wal_begin_write(&self) -> Result<crate::file::wal::Start> {
        match self.wal.borrow_mut().as_mut() {
            Some(w) => w.begin_write(),
            None => Ok(crate::file::wal::Start::Writing),
        }
    }

    pub(crate) fn wal_writing(&self) -> bool {
        self.wal.borrow().as_ref().is_some_and(|w| w.writing())
    }

    pub(crate) fn wal_end_write(&self) {
        if let Some(w) = self.wal.borrow_mut().as_mut() {
            w.end_write();
        }
    }

    /// The pages as they go to the file or the WAL: encrypted when the file is.
    fn encrypt_all(&self, pages: &[(u32, Rc<[u8]>)]) -> Result<Option<Vec<(u32, Rc<[u8]>)>>> {
        match &self.codec {
            Some(c) => Ok(Some(pages.iter().map(|(n, p)| Ok((*n, Rc::from(c.encrypted(*n, p)?)))).collect::<Result<_>>()?)),
            None => Ok(None),
        }
    }

    /// Commits the transaction's pages as WAL frames (after any it spilled there).
    pub(crate) fn wal_commit(&self, pages: &[(u32, Rc<[u8]>)]) -> Result<()> {
        let encrypted = self.encrypt_all(pages)?;
        let pages = encrypted.as_deref().unwrap_or(pages);
        let mut w = self.wal.borrow_mut();
        w.as_mut().expect("in WAL mode").commit(pages, self.page_count.get())
    }

    /// A PASSIVE checkpoint: (frames in the WAL, frames in the file); None if not in WAL mode or
    /// there is no wal-index.
    pub(crate) fn wal_checkpoint(&self, mode: crate::file::wal::Mode, wait: &mut dyn FnMut() -> bool) -> Result<Option<(bool, u32, u32)>> {
        match self.wal.borrow_mut().as_mut() {
            Some(w) => w.checkpoint(&*self.storage, mode, wait),
            None => Ok(None),
        }
    }

    pub(crate) fn wal_frames(&self) -> u32 {
        self.wal.borrow().as_ref().map_or(0, |w| w.frames())
    }

    /// The last connection closing: the WAL into the file, the -wal deleted.
    pub(crate) fn wal_close(&self) -> Result<bool> {
        match self.wal.borrow_mut().as_mut() {
            Some(w) => w.close(&*self.storage),
            None => Ok(true),
        }
    }

    /// Back to rollback mode: the -wal and -shm let go of.
    pub(crate) fn drop_wal(&self) {
        self.reshaped();
        *self.wal.borrow_mut() = None;
    }

    pub(crate) fn wal_page_count(&self) -> Option<u32> {
        self.wal.borrow().as_ref().and_then(|w| w.page_count())
    }

    /// Another program changed the file: every cached page goes, and the file now has `count`
    /// pages.
    pub(crate) fn reset(&self, count: u32) {
        self.reshaped();
        debug_assert!(self.dirty.borrow().is_empty());
        self.cache.borrow_mut().clear();
        self.page_count.set(count);
        self.orig_count.set(count);
    }

    /// The transaction's pages not yet written out, in page order (kept in a hash map for speed,
    /// sorted here once).
    pub(crate) fn dirty_pages(&self) -> Vec<(u32, Rc<[u8]>)> {
        let mut v: Vec<(u32, Rc<[u8]>)> = self.dirty.borrow().iter().map(|(n, p)| (*n, p.clone())).collect();
        v.sort_unstable_by_key(|(n, _)| *n);
        v
    }

    /// The transaction changed something (in memory, or spilled).
    pub(crate) fn has_changes(&self) -> bool {
        !self.dirty.borrow().is_empty() || self.spill.borrow().spilled
    }

    /// Page `n` as the file holds it before this transaction (only for a page no spill wrote),
    /// into `buf` (a page long), for the journal: the clean page in `cache` when the file is
    /// unencrypted and unspilled, else read; nothing allocated.
    pub(crate) fn original_page_into(&self, n: u32, buf: &mut [u8]) -> Result<()> {
        let reuse_cache = self.codec.is_none() && !self.spill.borrow().spilled && !self.is_wal();
        self.original_into(n, buf, reuse_cache)
    }

    /// Page `n` as the file holds it into `buf`: from the cache when `reuse_cache` says the
    /// cached page is still the file's (unencrypted, nothing spilled, not WAL), else read.
    fn original_into(&self, n: u32, buf: &mut [u8], reuse_cache: bool) -> Result<()> {
        if reuse_cache {
            if let Some(p) = self.cache.borrow().get(n) {
                buf.copy_from_slice(&p);
                return Ok(());
            }
        }
        self.storage.read_at(u64::from(n - 1) * self.page_size as u64, buf)?;
        Ok(())
    }

    /// The transaction's spill state is over: no journal, no sub-journal, nothing spilled.
    fn end_spill(&self) {
        let mut s = self.spill.borrow_mut();
        s.journal = None;
        s.spilled = false;
        s.sub = None;
        s.next_try = 0;
        drop(s);
        self.sync_spill_at();
        self.snaps.borrow_mut().clear();
    }

    /// The transaction reached the file: its pages become ordinary cached pages.
    pub(crate) fn committed(&self) {
        let dirty = std::mem::take(&mut *self.dirty.borrow_mut());
        let mut c = self.cache.borrow_mut();
        for (n, p) in dirty {
            if c.contains_key(&n) || c.len() < c.capacity {
                let room = c.capacity;
                c.insert(n, p, room);
            }
        }
        drop(c);
        self.orig_count.set(self.page_count.get());
        self.end_spill();
    }

    /// The transaction is dropped: its pages are forgotten. If some were spilled, the cache may
    /// hold them, so it is emptied (the caller has put the file back, or the WAL forgets them).
    pub(crate) fn rolled_back(&self) {
        self.reshaped();
        let dirty = std::mem::take(&mut *self.dirty.borrow_mut());
        for (_, p) in dirty {
            self.recycle_buf(p);
        }
        let mut c = self.cache.borrow_mut();
        if self.spill.borrow().spilled {
            c.clear();
            if let Some(w) = self.wal.borrow_mut().as_mut() {
                w.discard_pending();
            }
        } else {
            let orig = self.orig_count.get();
            c.retain_pages(|n| n <= orig);
        }
        drop(c);
        self.page_count.set(self.orig_count.get());
        self.end_spill();
    }

    /// Starts remembering what this statement changes, so it alone can be undone.
    pub(crate) fn begin_statement(&self) {
        *self.undo.borrow_mut() = Some((HashMap::default(), self.page_count.get()));
    }

    /// The transaction's pages as they are now, for a SAVEPOINT. Cheap: the pages are shared, and
    /// one changed later is copied first (it is no longer held only by the transaction).
    pub(crate) fn snapshot(&self) -> Snapshot {
        let inner = Rc::new(SnapInner { dirty: self.dirty.borrow().clone(), count: self.page_count.get(), sub: RefCell::new(HashMap::new()) });
        let mut snaps = self.snaps.borrow_mut();
        snaps.retain(|w| w.strong_count() > 0);
        snaps.push(Rc::downgrade(&inner));
        Snapshot(inner)
    }

    /// A page from the sub-journal.
    fn read_sub(&self, n: u32, at: u64) -> Result<Rc<[u8]>> {
        let s = self.spill.borrow();
        let sub = s.sub.as_ref().ok_or_else(|| corrupt("a kept page is missing"))?;
        let mut raw = vec![0u8; self.page_size];
        sub.read(at, &mut raw)?;
        Ok(match &self.codec {
            Some(c) => {
                let mut plain = vec![0u8; self.page_size];
                c.decrypt(n, &raw, &mut plain)?;
                Rc::from(plain)
            }
            None => Rc::from(raw),
        })
    }

    /// ROLLBACK TO: the transaction's pages as they were at `s`. A page changed only since then
    /// isn't in the cache (it left it when first changed), so it is read from the file again;
    /// one spilled since comes back from the sub-journal.
    pub(crate) fn restore(&self, s: &Snapshot) -> Result<()> {
        self.reshaped();
        let s = &s.0;
        let mut back = Vec::new();
        for (&n, &at) in s.sub.borrow().iter() {
            back.push((n, self.read_sub(n, at)?));
        }
        let spilled = self.spill.borrow().spilled;
        let mut dirty = self.dirty.borrow_mut();
        let mut c = self.cache.borrow_mut();
        if spilled {
            for n in dirty.keys().chain(s.dirty.keys()) {
                c.remove(n);
            }
        }
        *dirty = s.dirty.clone();
        for (n, p) in back {
            if spilled {
                c.remove(&n);
            }
            dirty.insert(n, p);
        }
        self.page_count.set(s.count);
        Ok(())
    }

    /// The statement succeeded: forget how to undo it.
    pub(crate) fn end_statement(&self) {
        *self.undo.borrow_mut() = None;
    }

    /// The statement failed: every page it changed goes back to what it was before it.
    pub(crate) fn undo_statement(&self) -> Result<()> {
        self.reshaped();
        let Some((pages, count)) = self.undo.borrow_mut().take() else { return Ok(()) };
        let mut back = Vec::new();
        for (n, before) in pages {
            let p = match before {
                Before::Clean => None,
                Before::Mem(p) => Some(p),
                Before::Sub(at) => Some(self.read_sub(n, at)?),
            };
            back.push((n, p));
        }
        let spilled = self.spill.borrow().spilled;
        let mut dirty = self.dirty.borrow_mut();
        let mut c = self.cache.borrow_mut();
        for (n, before) in back {
            if spilled {
                c.remove(&n);
            }
            match before {
                Some(p) => {
                    dirty.insert(n, p);
                }
                None => {
                    dirty.remove(&n);
                }
            }
        }
        self.page_count.set(count);
        Ok(())
    }

    /// The connection's time limit, checked every 64th call (page() checks it as it reads; a
    /// statement working in memory, a recursive CTE making rows, checks it here).
    #[inline]
    pub(crate) fn tick(&self) -> Result<()> {
        if let Some(d) = self.deadline.get() {
            let t = self.ticks.get().wrapping_add(1);
            self.ticks.set(t);
            if t % 64 == 0 && std::time::Instant::now() >= d {
                return Err(Error::Sql("interrupted: the statement ran past this connection's time limit".into()));
            }
        }
        Ok(())
    }

    /// Page `n`, counting from 1.
    #[inline]
    pub(crate) fn page(&self, n: u32) -> Result<Rc<[u8]>> {
        self.tick()?;
        let count = self.page_count.get();
        if n == 0 || n > count {
            return Err(corrupt(format!("page {n} is outside the file's {count} pages")));
        }
        {
            let d = self.dirty.borrow();
            if d.len() <= self.spill_at.get() {
                if let Some(p) = d.get(&n) {
                    return Ok(p.clone());
                }
                drop(d);
                return self.clean_page(n);
            }
        }
        self.maybe_spill()?;
        if let Some(p) = self.dirty.borrow().get(&n) {
            return Ok(p.clone());
        }
        self.clean_page(n)
    }

    /// Borrows page `n` in place without cloning its `Rc` when it is already resident in `dirty`
    /// or `cache` (no spill pending). `f` must not touch `Pager`.
    #[inline]
    pub(crate) fn with_resident_page<R>(&self, n: u32, f: impl FnOnce(&[u8]) -> R) -> Result<Option<R>> {
        if self.deadline.get().is_none() {
            let count = self.page_count.get();
            if n == 0 || n > count {
                return Err(corrupt(format!("page {n} is outside the file's {count} pages")));
            }
            let d = self.dirty.borrow();
            if d.len() <= self.spill_at.get() {
                if let Some(p) = d.get(&n) {
                    return Ok(Some(f(p)));
                }
                drop(d);
                let c = self.cache.borrow();
                if let Some(p) = c.get(n) {
                    return Ok(Some(f(p)));
                }
            }
        }
        Ok(None)
    }

    /// Spills the transaction's pages when there are more than the cache holds.
    fn maybe_spill(&self) -> Result<()> {
        let n = self.dirty.borrow().len();
        let (limit, next, off) = {
            let s = self.spill.borrow();
            (s.limit, s.next_try, matches!(s.to, SpillTo::Off))
        };
        if off || n <= limit.max(next) || self.spilling.get() {
            self.sync_spill_at();
            return Ok(());
        }
        self.spilling.set(true);
        let r = self.spill_now();
        self.spilling.set(false);
        self.sync_spill_at();
        r
    }

    /// Writes every page the transaction changed out of memory (see the top of this file).
    fn spill_now(&self) -> Result<()> {
        let to = self.spill.borrow().to.clone();
        if let SpillTo::Journal(_) = to {
            // The file is about to change: EXCLUSIVE first. Readers still there: not now.
            if !self.storage.lock(Lock::Exclusive)? {
                let mut s = self.spill.borrow_mut();
                s.next_try = self.dirty.borrow().len() + s.limit;
                return Ok(());
            }
        }
        let pages = self.dirty_pages();
        self.keep_for_undo(&pages)?;
        match &to {
            SpillTo::Off => return Ok(()),
            SpillTo::Journal(path) => self.spill_to_file(path, &pages)?,
            SpillTo::Wal => {
                let encrypted = self.encrypt_all(&pages)?;
                let out = encrypted.as_deref().unwrap_or(&pages);
                self.wal.borrow_mut().as_mut().ok_or_else(|| corrupt("spilling to a WAL that isn't open"))?.spill(out)?;
            }
        }
        let mut s = self.spill.borrow_mut();
        s.spilled = true;
        s.next_try = 0;
        drop(s);
        crate::testing::spilled();
        // The pages are where readers find them now: from memory into the cache.
        self.dirty.borrow_mut().clear();
        let mut c = self.cache.borrow_mut();
        let room = c.capacity;
        for (n, p) in pages {
            c.insert(n, p, room);
        }
        c.next_in_order = 0;
        Ok(())
    }

    /// Originals into the journal (flushed), then the pages into the file (not flushed: the
    /// commit flushes, and until then the journal can put everything back).
    fn spill_to_file(&self, path: &std::path::Path, pages: &[(u32, Rc<[u8]>)]) -> Result<()> {
        let ps = self.page_size;
        let orig = self.orig_count.get();
        let mut s = self.spill.borrow_mut();
        let reuse_cache = !s.spilled && self.codec.is_none() && !self.is_wal();
        let need: Vec<u32> = pages.iter().map(|(n, _)| *n).filter(|&n| n <= orig && !s.journal.as_ref().is_some_and(|j| j.has(n))).collect();
        // Each original read straight into the journal's buffer, a chunk at a time.
        let mut original = |n: u32, buf: &mut [u8]| self.original_into(n, buf, reuse_cache);
        match s.journal.as_mut() {
            Some(j) => j.append(&need, &mut original)?,
            None => {
                let f = crate::storage::FileStorage::create_truncated(path)?;
                s.journal = Some(crate::file::journal::Writer::create(f, ps, orig, &need, &mut original)?);
            }
        }
        drop(s);
        if self.codec.is_some() {
            for (n, data) in pages {
                self.storage.write_at(u64::from(*n - 1) * ps as u64, &self.to_disk(*n, data)?)?;
            }
        } else {
            write_runs(&*self.storage, ps, pages)?;
        }
        Ok(())
    }

    /// Before pages are spilled: each one a SAVEPOINT or the running statement would need back
    /// as the file holds it now is copied into the sub-journal.
    fn keep_for_undo(&self, pages: &[(u32, Rc<[u8]>)]) -> Result<()> {
        let snaps: Vec<Rc<SnapInner>> = self.snaps.borrow().iter().filter_map(Weak::upgrade).collect();
        let mut need = Vec::new();
        {
            let undo = self.undo.borrow();
            for (n, _) in pages {
                let for_undo = undo.as_ref().is_some_and(|(m, count)| *n <= *count && matches!(m.get(n), Some(Before::Clean)));
                let for_snap = snaps.iter().any(|s| *n <= s.count && !s.dirty.contains_key(n) && !s.sub.borrow().contains_key(n));
                if for_undo || for_snap {
                    need.push(*n);
                }
            }
        }
        for n in need {
            let data = self.clean_page(n)?;
            let disk = self.to_disk(n, &data)?.into_owned();
            let at = {
                let mut s = self.spill.borrow_mut();
                if s.sub.is_none() {
                    s.sub = Some(SubJournal::new()?);
                }
                s.sub.as_mut().expect("made").write(&disk)?
            };
            if let Some((m, count)) = self.undo.borrow_mut().as_mut() {
                if n <= *count {
                    if let Some(b @ Before::Clean) = m.get_mut(&n) {
                        *b = Before::Sub(at);
                    }
                }
            }
            for s in &snaps {
                if n <= s.count && !s.dirty.contains_key(&n) {
                    s.sub.borrow_mut().entry(n).or_insert(at);
                }
            }
        }
        Ok(())
    }

    /// Page `n` as the file (or the WAL) holds it, through the cache.
    fn clean_page(&self, n: u32) -> Result<Rc<[u8]>> {
        let mut c = self.cache.borrow_mut();
        if let Some(p) = c.get(n) {
            return Ok(p.clone());
        }
        let room = c.room(self.dirty.borrow().len());
        let wal = self.wal.borrow();
        if let Some(w) = wal.as_ref() {
            if let Some(at) = w.frame_of(n) {
                let mut buf = match c.make_room(self.page_size, room) {
                    Some(b) => b,
                    None => Rc::from(vec![0u8; self.page_size]),
                };
                match &self.codec {
                    Some(codec) => {
                        let mut raw = vec![0u8; self.page_size];
                        w.read_page(at, &mut raw)?;
                        codec.decrypt(n, &raw, Rc::get_mut(&mut buf).expect("unique"))?;
                    }
                    None => w.read_page(at, Rc::get_mut(&mut buf).expect("unique"))?,
                }
                c.insert(n, buf.clone(), room);
                c.next_in_order = 0;
                return Ok(buf);
            }
        }
        let in_wal = |p: u32| wal.as_ref().is_some_and(|w| w.frame_of(p).is_some());
        // How many pages to read: more when reading goes forward in order, up to a page that is
        // already here.
        let mut count = 1;
        let max_ahead = READ_AHEAD.min((room / 2).max(1) as u32);
        if n == c.next_in_order {
            let dirty = self.dirty.borrow();
            while count < max_ahead && n + count <= self.orig_count.get() && !c.contains_key(&(n + count)) && !dirty.contains_key(&(n + count)) && !in_wal(n + count) {
                count += 1;
            }
        }
        c.next_in_order = n + count;
        let ps = self.page_size;
        let mut scratch = std::mem::take(&mut c.scratch);
        scratch.resize(count as usize * ps, 0);
        let read = self.storage.read_at(u64::from(n - 1) * ps as u64, &mut scratch);
        if let Err(e) = read {
            c.scratch = scratch;
            if e.kind() != ErrorKind::UnexpectedEof {
                return Err(Error::Io(e));
            }
            if count == 1 {
                return Err(corrupt(format!("page {n} is past the end of the file")));
            }
            // A read ahead that ran past the end: read just the one page.
            c.next_in_order = 0;
            drop(c);
            drop(wal);
            return self.clean_page(n);
        }
        let mut first = None;
        for k in 0..count {
            let bytes = &scratch[k as usize * ps..(k as usize + 1) * ps];
            let mut page: Rc<[u8]> = match c.make_room(ps, room) {
                Some(b) => b,
                None => Rc::from(vec![0u8; ps]),
            };
            let buf = Rc::get_mut(&mut page).expect("unique");
            match &self.codec {
                Some(codec) => {
                    if let Err(e) = codec.decrypt(n + k, bytes, buf) {
                        c.scratch = scratch;
                        return Err(e);
                    }
                }
                None => buf.copy_from_slice(bytes),
            }
            c.insert(n + k, page.clone(), room);
            if k == 0 {
                first = Some(page);
            }
        }
        c.scratch = scratch;
        Ok(first.expect("at least one page was read"))
    }
}
