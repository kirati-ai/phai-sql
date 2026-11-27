//! Pages read from storage, kept in a cache of a fixed number of pages: memory follows the
//! budget, never the size of the file.

use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::io::ErrorKind;
use std::rc::Rc;

use crate::error::{corrupt, Error, Result};
use crate::storage::Storage;

pub(crate) struct Pager {
    storage: Box<dyn Storage>,
    page_size: usize,
    page_count: u32,
    cache: RefCell<Cache>,
}

struct Cache {
    pages: HashMap<u32, Rc<[u8]>>,
    /// The order pages came in; the oldest goes first when the cache is full.
    order: VecDeque<u32>,
    capacity: usize,
}

impl Pager {
    pub(crate) fn new(storage: Box<dyn Storage>, page_size: usize, page_count: u32, capacity: usize) -> Pager {
        let capacity = capacity.max(8);
        Pager {
            storage,
            page_size,
            page_count,
            cache: RefCell::new(Cache { pages: HashMap::new(), order: VecDeque::new(), capacity }),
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
        if let Some(p) = self.cache.borrow().pages.get(&n) {
            return Ok(p.clone());
        }
        let mut buf = vec![0u8; self.page_size];
        self.storage.read_at(u64::from(n - 1) * self.page_size as u64, &mut buf).map_err(|e| {
            if e.kind() == ErrorKind::UnexpectedEof {
                corrupt(format!("page {n} is past the end of the file"))
            } else {
                Error::Io(e)
            }
        })?;
        let page: Rc<[u8]> = buf.into();
        let mut c = self.cache.borrow_mut();
        while c.pages.len() >= c.capacity {
            match c.order.pop_front() {
                Some(old) => {
                    c.pages.remove(&old);
                }
                None => break,
            }
        }
        c.pages.insert(n, page.clone());
        c.order.push_back(n);
        Ok(page)
    }
}
