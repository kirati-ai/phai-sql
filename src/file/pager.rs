//! Pages read from storage, kept in a cache of a fixed number of pages: memory follows the
//! budget, never the size of the file.
//!
//! Three things keep reading cheap:
//! - **A full cache recycles the evicted page's buffer** instead of allocating a new one.
//! - **A scan that reads pages in order gets them 16 at a time** in one read from the operating
//!   system.
//! - **Page numbers are hashed with one multiplication.**

use std::cell::RefCell;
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

pub(crate) struct Pager {
    storage: Box<dyn Storage>,
    page_size: usize,
    page_count: u32,
    cache: RefCell<Cache>,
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
            page_count,
            cache: RefCell::new(Cache { pages: HashMap::default(), order: VecDeque::new(), capacity, next_in_order: 0, scratch: Vec::new() }),
        }
    }

    pub(crate) fn page_count(&self) -> u32 {
        self.page_count
    }

    /// Page `n`, counting from 1.
    pub(crate) fn page(&self, n: u32) -> Result<Rc<[u8]>> {
        if n == 0 || n > self.page_count {
            return Err(corrupt(format!("page {n} is outside the file's {} pages", self.page_count)));
        }
        let mut c = self.cache.borrow_mut();
        if let Some(p) = c.pages.get(&n) {
            return Ok(p.clone());
        }
        // How many pages to read: more when reading goes forward in order, up to a page that is
        // already here.
        let mut count = 1;
        if n == c.next_in_order {
            while count < READ_AHEAD && n + count <= self.page_count && !c.pages.contains_key(&(n + count)) {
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
            return self.page(n);
        }
        let mut first = None;
        for k in 0..count {
            let bytes = &scratch[k as usize * ps..(k as usize + 1) * ps];
            let page: Rc<[u8]> = match c.make_room(ps) {
                Some(mut buf) => {
                    Rc::get_mut(&mut buf).expect("checked unique").copy_from_slice(bytes);
                    buf
                }
                None => Rc::from(bytes),
            };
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
