//! Pages read from storage, kept in a cache of a fixed number of pages: memory follows the
//! budget, never the size of the file.
//!
//! Three things keep reading cheap:
//! - **A full cache recycles the evicted page's buffer** instead of allocating a new one.
//! - **A scan that reads pages in order gets them 16 at a time** in one read from the operating
//!   system.
//! - **Page numbers are hashed with one multiplication.**

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::hash::{BuildHasherDefault, Hasher};
use std::io::ErrorKind;
use std::rc::Rc;

use crate::error::{corrupt, Error, Result};
use crate::storage::Storage;

/// Pages read at once when reading goes forward page by page.
const READ_AHEAD: u32 = 16;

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

/// A write transaction's pages at one moment (a SAVEPOINT), to go back to.
/// The pages a write transaction changed, by number.
type DirtyPages = HashMap<u32, Rc<[u8]>, BuildHasherDefault<PageHasher>>;

pub(crate) struct Snapshot {
    dirty: DirtyPages,
    count: u32,
}

pub(crate) struct Pager {
    storage: Box<dyn Storage>,
    page_size: usize,
    /// Pages in the database, counting a write transaction's new ones.
    page_count: Cell<u32>,
    /// Pages in the file when the write transaction began.
    orig_count: Cell<u32>,
    cache: RefCell<Cache>,
    /// The write transaction's pages, as they will be: readers see these first. Nothing reaches
    /// the file before the commit.
    dirty: RefCell<HashMap<u32, Rc<[u8]>, BuildHasherDefault<PageHasher>>>,
    /// While a statement runs inside a transaction: each page it changed, as it was before the
    /// statement (None: not changed in this transaction before), and the page count then.
    undo: RefCell<Option<(HashMap<u32, Option<Rc<[u8]>>, BuildHasherDefault<PageHasher>>, u32)>>,
    /// In WAL mode: the -wal and -shm files, and the read's snapshot of them.
    wal: RefCell<Option<crate::file::wal::Wal>>,
    /// An encrypted file: pages are decrypted as they are read from the file or the WAL, and
    /// encrypted as they are written. The journal keeps pages as the file holds them (encrypted).
    codec: Option<Rc<crate::file::crypt::Codec>>,
    /// An auto-vacuum file's usable page size (0: not auto-vacuum): new pages skip its
    /// pointer-map pages.
    ptrmap: Cell<usize>,
}

/// The page SQLite never uses: the one holding the byte at 1 GB, where its locks live.
pub(crate) fn lock_page(page_size: usize) -> u32 {
    (0x4000_0000 / page_size) as u32 + 1
}

struct Cache {
    pages: HashMap<u32, Rc<[u8]>, BuildHasherDefault<PageHasher>>,
    /// The order pages came in; the oldest goes first when the cache is full.
    order: VecDeque<u32>,
    capacity: usize,
    /// Where an in-order read would go next: a miss there reads ahead.
    next_in_order: u32,
    /// The buffer reads land in before they are cut into pages.
    scratch: Vec<u8>,
}

impl Cache {
    /// A buffer for a new page: the oldest page's, if the cache is full and nobody holds that
    /// page any more.
    fn make_room(&mut self, page_size: usize) -> Option<Rc<[u8]>> {
        while self.pages.len() >= self.capacity {
            let old = self.order.pop_front()?;
            if let Some(mut buf) = self.pages.remove(&old) {
                if Rc::get_mut(&mut buf).is_some() && buf.len() == page_size {
                    return Some(buf);
                }
            }
        }
        None
    }
}

impl Pager {
    pub(crate) fn new(storage: Box<dyn Storage>, page_size: usize, page_count: u32, capacity: usize) -> Pager {
        let capacity = capacity.max(READ_AHEAD as usize * 2);
        Pager {
            storage,
            page_size,
            page_count: Cell::new(page_count),
            orig_count: Cell::new(page_count),
            cache: RefCell::new(Cache { pages: HashMap::default(), order: VecDeque::new(), capacity, next_in_order: 0, scratch: Vec::new() }),
            dirty: RefCell::new(HashMap::default()),
            undo: RefCell::new(None),
            wal: RefCell::new(None),
            codec: None,
            ptrmap: Cell::new(0),
        }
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
        let mut c = self.cache.borrow_mut();
        c.pages.retain(|&p, _| p <= n);
        c.order.retain(|&p| p <= n);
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

    /// Sets page `n` to `data` within the write transaction.
    pub(crate) fn put(&self, n: u32, data: Vec<u8>) {
        debug_assert_eq!(data.len(), self.page_size);
        self.cache.borrow_mut().pages.remove(&n);
        let before = self.dirty.borrow_mut().insert(n, Rc::from(data));
        if let Some((pages, _)) = self.undo.borrow_mut().as_mut() {
            pages.entry(n).or_insert(before);
        }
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
        let mut v = self.page(n)?.to_vec();
        f(&mut v);
        self.put(n, v);
        Ok(())
    }

    /// A new page at the end of the file, all zeros (the lock page is skipped).
    pub(crate) fn append(&self) -> u32 {
        let mut n = self.page_count.get() + 1;
        // The lock page, and an auto-vacuum file's pointer-map pages, aren't for content.
        while n == lock_page(self.page_size) || self.auto_vacuum().is_some_and(|u| crate::file::autovac::is_ptrmap(n, u, self.page_size)) {
            self.put(n, vec![0; self.page_size]);
            n += 1;
        }
        self.page_count.set(n);
        self.put(n, vec![0; self.page_size]);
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
            Some(w) if !w.reading() => w.begin_read(),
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

    /// Commits the transaction's pages as WAL frames.
    pub(crate) fn wal_commit(&self, pages: &[(u32, Rc<[u8]>)]) -> Result<()> {
        let encrypted: Vec<(u32, Rc<[u8]>)>;
        let pages = match &self.codec {
            Some(c) => {
                encrypted = pages.iter().map(|(n, p)| Ok((*n, Rc::from(c.encrypted(*n, p)?)))).collect::<Result<_>>()?;
                &encrypted
            }
            None => pages,
        };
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
        *self.wal.borrow_mut() = None;
    }

    pub(crate) fn wal_page_count(&self) -> Option<u32> {
        self.wal.borrow().as_ref().and_then(|w| w.page_count())
    }

    /// Another program changed the file: every cached page goes, and the file now has `count`
    /// pages.
    pub(crate) fn reset(&self, count: u32) {
        debug_assert!(self.dirty.borrow().is_empty());
        let mut c = self.cache.borrow_mut();
        c.pages.clear();
        c.order.clear();
        c.next_in_order = 0;
        self.page_count.set(count);
        self.orig_count.set(count);
    }

    /// The transaction's pages, in page order (kept in a hash map for speed, sorted here once).
    pub(crate) fn dirty_pages(&self) -> Vec<(u32, Rc<[u8]>)> {
        let mut v: Vec<(u32, Rc<[u8]>)> = self.dirty.borrow().iter().map(|(n, p)| (*n, p.clone())).collect();
        v.sort_unstable_by_key(|(n, _)| *n);
        v
    }

    pub(crate) fn has_changes(&self) -> bool {
        !self.dirty.borrow().is_empty()
    }

    /// Page `n` as the file holds it, before this transaction.
    pub(crate) fn original(&self, n: u32) -> Result<Vec<u8>> {
        let mut buf = vec![0u8; self.page_size];
        self.storage.read_at(u64::from(n - 1) * self.page_size as u64, &mut buf)?;
        Ok(buf)
    }

    /// The transaction reached the file: its pages become ordinary cached pages.
    pub(crate) fn committed(&self) {
        let dirty = std::mem::take(&mut *self.dirty.borrow_mut());
        let mut c = self.cache.borrow_mut();
        for (n, p) in dirty {
            if c.pages.len() < c.capacity {
                c.pages.insert(n, p);
                c.order.push_back(n);
            }
        }
        self.orig_count.set(self.page_count.get());
    }

    /// The transaction is dropped: its pages are forgotten.
    pub(crate) fn rolled_back(&self) {
        let dirty = std::mem::take(&mut *self.dirty.borrow_mut());
        let mut c = self.cache.borrow_mut();
        for n in dirty.keys() {
            c.pages.remove(n);
        }
        c.order.retain(|n| !dirty.contains_key(n));
        self.page_count.set(self.orig_count.get());
    }

    /// Starts remembering what this statement changes, so it alone can be undone.
    pub(crate) fn begin_statement(&self) {
        *self.undo.borrow_mut() = Some((HashMap::default(), self.page_count.get()));
    }

    /// The transaction's pages as they are now, for a SAVEPOINT. Cheap: the pages are shared, and
    /// one changed later is copied first (it is no longer held only by the transaction).
    pub(crate) fn snapshot(&self) -> Snapshot {
        Snapshot { dirty: self.dirty.borrow().clone(), count: self.page_count.get() }
    }

    /// ROLLBACK TO: the transaction's pages as they were at `s`. A page changed only since then
    /// isn't in the cache (it left it when first changed), so it is read from the file again.
    pub(crate) fn restore(&self, s: &Snapshot) {
        let mut dirty = self.dirty.borrow_mut();
        let mut c = self.cache.borrow_mut();
        for n in dirty.keys().chain(s.dirty.keys()) {
            c.pages.remove(n);
        }
        c.order.retain(|n| !dirty.contains_key(n) && !s.dirty.contains_key(n));
        *dirty = s.dirty.clone();
        self.page_count.set(s.count);
    }

    /// The statement succeeded: forget how to undo it.
    pub(crate) fn end_statement(&self) {
        *self.undo.borrow_mut() = None;
    }

    /// The statement failed: every page it changed goes back to what it was before it.
    pub(crate) fn undo_statement(&self) {
        let Some((pages, count)) = self.undo.borrow_mut().take() else { return };
        let mut dirty = self.dirty.borrow_mut();
        let mut c = self.cache.borrow_mut();
        for (n, before) in pages {
            c.pages.remove(&n);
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
    }

    /// Page `n`, counting from 1.
    pub(crate) fn page(&self, n: u32) -> Result<Rc<[u8]>> {
        let count = self.page_count.get();
        if n == 0 || n > count {
            return Err(corrupt(format!("page {n} is outside the file's {count} pages")));
        }
        if let Some(p) = self.dirty.borrow().get(&n) {
            return Ok(p.clone());
        }
        let mut c = self.cache.borrow_mut();
        if let Some(p) = c.pages.get(&n) {
            return Ok(p.clone());
        }
        let wal = self.wal.borrow();
        if let Some(w) = wal.as_ref() {
            if let Some(at) = w.frame_of(n) {
                let mut buf = match c.make_room(self.page_size) {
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
                c.pages.insert(n, buf.clone());
                c.order.push_back(n);
                c.next_in_order = 0;
                return Ok(buf);
            }
        }
        let in_wal = |p: u32| wal.as_ref().is_some_and(|w| w.frame_of(p).is_some());
        // How many pages to read: more when reading goes forward in order, up to a page that is
        // already here.
        let mut count = 1;
        if n == c.next_in_order {
            let dirty = self.dirty.borrow();
            while count < READ_AHEAD && n + count <= self.orig_count.get() && !c.pages.contains_key(&(n + count)) && !dirty.contains_key(&(n + count)) && !in_wal(n + count) {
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
            return self.page(n);
        }
        let mut first = None;
        for k in 0..count {
            let bytes = &scratch[k as usize * ps..(k as usize + 1) * ps];
            let mut page: Rc<[u8]> = match c.make_room(ps) {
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
            c.pages.insert(n + k, page.clone());
            c.order.push_back(n + k);
            if k == 0 {
                first = Some(page);
            }
        }
        c.scratch = scratch;
        Ok(first.expect("at least one page was read"))
    }
}
