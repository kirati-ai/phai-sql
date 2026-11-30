//! Walking a B-tree in order: a table B-tree (rows by rowid, data only in the leaves) or an index
//! B-tree (keys in every page). Payloads too big for their page are joined from overflow pages.

use std::rc::Rc;

use super::pager::Pager;
use super::{u16_at, u32_at, varint};
use crate::error::{corrupt, Result};

/// One entry: a table row's rowid and record, or an index key's record (rowid 0).
pub(crate) struct Entry {
    pub rowid: i64,
    pub payload: Payload,
}

/// A record's bytes: still in its page when it fits there (no copy), or joined from overflow
/// pages.
pub(crate) enum Payload {
    Local(Rc<[u8]>, usize, usize),
    Owned(Vec<u8>),
}

impl std::ops::Deref for Payload {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        match self {
            Payload::Local(page, start, end) => &page[*start..*end],
            Payload::Owned(v) => v,
        }
    }
}

/// How much of a payload of `p` bytes stays on its page, with `u` usable bytes per page.
pub(crate) fn local_size(p: usize, u: usize, table_leaf: bool) -> usize {
    let x = if table_leaf { u - 35 } else { (u - 12) * 64 / 255 - 23 };
    if p <= x {
        return p;
    }
    let m = (u - 12) * 32 / 255 - 23;
    let k = m + (p - m) % (u - 4);
    if k <= x {
        k
    } else {
        m
    }
}

struct Frame {
    page: Rc<[u8]>,
    /// Where the B-tree header starts: 100 on page 1, else 0.
    hdr: usize,
    leaf: bool,
    cells: usize,
    /// The next cell to visit; for an interior page, `cells` means the right-most child.
    next: usize,
    /// An index interior cell whose left subtree is done and whose own key is due next.
    key_due: bool,
}

impl Frame {
    fn cell_offset(&self, i: usize) -> Result<usize> {
        let at = self.hdr + if self.leaf { 8 } else { 12 } + 2 * i;
        let off = usize::from(u16_at(&self.page, at).ok_or_else(|| corrupt("a cell pointer is past the page"))?);
        if off < at || off >= self.page.len() {
            return Err(corrupt(format!("a cell pointer ({off}) points outside the cells")));
        }
        Ok(off)
    }
}

/// Every entry of one B-tree, in key order.
pub(crate) struct Scan<'a> {
    pager: &'a Pager,
    usable: usize,
    index: bool,
    root: u32,
    stack: Vec<Frame>,
    started: bool,
    failed: bool,
    /// Pages entered so far: a correct tree enters each page once, so more than the file has
    /// means a loop.
    entered: u32,
    /// The record of the last overflowing row next_row gave.
    overflow: Vec<u8>,
}

impl<'a> Scan<'a> {
    pub(crate) fn new(pager: &'a Pager, usable: usize, root: u32, index: bool) -> Scan<'a> {
        Scan { pager, usable, index, root, stack: Vec::new(), started: false, failed: false, entered: 0, overflow: Vec::new() }
    }

    fn enter(&mut self, pgno: u32) -> Result<()> {
        self.entered += 1;
        if self.entered > self.pager.page_count() {
            return Err(corrupt("a B-tree loops back on itself or shares pages"));
        }
        if self.stack.len() >= 64 {
            return Err(corrupt("a B-tree is deeper than any real one"));
        }
        let page = self.pager.page(pgno)?;
        let hdr = if pgno == 1 { 100 } else { 0 };
        let kind = *page.get(hdr).ok_or_else(|| corrupt("a page is too short"))?;
        let leaf = match (kind, self.index) {
            (13, false) | (10, true) => true,
            (5, false) | (2, true) => false,
            _ => {
                let want = if self.index { "an index" } else { "a table" };
                return Err(corrupt(format!("page {pgno} has type {kind}, not {want} B-tree page")));
            }
        };
        let cells = usize::from(u16_at(&page, hdr + 3).ok_or_else(|| corrupt("a page header is cut short"))?);
        if hdr + if leaf { 8 } else { 12 } + 2 * cells > page.len() {
            return Err(corrupt(format!("page {pgno} claims {cells} cells, more than fit")));
        }
        self.stack.push(Frame { page, hdr, leaf, cells, next: 0, key_due: false });
        Ok(())
    }

    /// A payload of `p` bytes starting at `start`, joined with its overflow pages.
    fn payload(&self, page: &Rc<[u8]>, start: usize, p: u64, table_leaf: bool) -> Result<Payload> {
        let u = self.usable;
        let limit = self.pager.page_count() as u64 * u as u64;
        if p > limit {
            return Err(corrupt(format!("a payload of {p} bytes is bigger than the file")));
        }
        let p = p as usize;
        let local = local_size(p, u, table_leaf);
        let end = start.checked_add(local).filter(|&e| e <= page.len()).ok_or_else(|| corrupt("a payload runs past its page"))?;
        if local == p {
            return Ok(Payload::Local(page.clone(), start, end));
        }
        let mut out = Vec::with_capacity(p);
        out.extend_from_slice(&page[start..end]);
        if local < p {
            let mut next = u32_at(page, end).ok_or_else(|| corrupt("an overflow pointer is past the page"))?;
            let mut hops = 0u32;
            while out.len() < p {
                if next == 0 {
                    return Err(corrupt("an overflow chain ends before its payload does"));
                }
                hops += 1;
                if hops > self.pager.page_count() {
                    return Err(corrupt("an overflow chain loops"));
                }
                let ov = self.pager.page(next)?;
                let take = (p - out.len()).min(u - 4);
                out.extend_from_slice(&ov[4..4 + take]);
                next = u32_at(&ov, 0).expect("a page is longer than 4 bytes");
            }
        }
        Ok(Payload::Owned(out))
    }

    fn leaf_entry(&self, page: &Rc<[u8]>, off: usize) -> Result<Entry> {
        let short = || corrupt("a cell is cut short");
        let (p, n1) = varint::read(&page[off..]).ok_or_else(short)?;
        if self.index {
            return Ok(Entry { rowid: 0, payload: self.payload(page, off + n1, p, false)? });
        }
        let (rowid, n2) = varint::read(&page[off + n1..]).ok_or_else(short)?;
        Ok(Entry { rowid: rowid as i64, payload: self.payload(page, off + n1 + n2, p, true)? })
    }

    fn interior_key(&self, page: &Rc<[u8]>, off: usize) -> Result<Entry> {
        let (p, n) = varint::read(page.get(off + 4..).unwrap_or(&[])).ok_or_else(|| corrupt("a cell is cut short"))?;
        Ok(Entry { rowid: 0, payload: self.payload(page, off + 4 + n, p, false)? })
    }

    /// The rowid of a table cell, or (for an interior page) its key.
    fn table_key(page: &[u8], off: usize, leaf: bool) -> Result<i64> {
        let at = if leaf {
            let (_, n) = varint::read(&page[off..]).ok_or_else(|| corrupt("a cell is cut short"))?;
            off + n
        } else {
            off + 4
        };
        let (k, _) = varint::read(page.get(at..).unwrap_or(&[])).ok_or_else(|| corrupt("a cell is cut short"))?;
        Ok(k as i64)
    }

    /// The first cell of the top page for which `ge` holds (cells are in key order, so `ge` is
    /// false and then true), or the cell count if none.
    fn first_ge(&self, ge: &mut dyn FnMut(&Scan<'a>, &Frame, usize) -> Result<bool>) -> Result<usize> {
        let f = self.stack.last().expect("a page was entered");
        let (mut lo, mut hi) = (0, f.cells);
        while lo < hi {
            let mid = (lo + hi) / 2;
            if ge(self, f, mid)? {
                hi = mid;
            } else {
                lo = mid + 1;
            }
        }
        Ok(lo)
    }

    /// Places a table scan so that it goes on from the first row whose rowid is at least `start`.
    pub(crate) fn seek_rowid(&mut self, start: i64) -> Result<()> {
        self.stack.clear();
        self.entered = 0;
        self.started = true;
        self.failed = false;
        self.enter(self.root)?;
        loop {
            let leaf = self.stack.last().expect("entered").leaf;
            let i = self.first_ge(&mut |_, f, i| Ok(Self::table_key(&f.page, f.cell_offset(i)?, f.leaf)? >= start))?;
            let f = self.stack.last_mut().expect("entered");
            if leaf {
                f.next = i;
                return Ok(());
            }
            let child = if i < f.cells {
                let off = f.cell_offset(i)?;
                u32_at(&f.page, off).ok_or_else(|| corrupt("a child pointer is past the page"))?
            } else {
                u32_at(&f.page, f.hdr + 8).expect("checked when the page was entered")
            };
            f.next = i + 1;
            self.enter(child)?;
        }
    }

    /// Places an index scan so that it goes on from the first entry that `cmp` doesn't put
    /// before the key (`cmp` compares an entry's values with the key).
    pub(crate) fn seek_index(&mut self, cmp: &dyn Fn(&[u8]) -> Result<std::cmp::Ordering>) -> Result<()> {
        self.stack.clear();
        self.entered = 0;
        self.started = true;
        self.failed = false;
        self.enter(self.root)?;
        loop {
            let leaf = self.stack.last().expect("entered").leaf;
            let i = self.first_ge(&mut |s, f, i| {
                let off = f.cell_offset(i)?;
                let e = if f.leaf { s.leaf_entry(&f.page, off)? } else { s.interior_key(&f.page, off)? };
                Ok(cmp(&e.payload)? != std::cmp::Ordering::Less)
            })?;
            let f = self.stack.last_mut().expect("entered");
            if leaf {
                f.next = i;
                return Ok(());
            }
            let child = if i < f.cells {
                let off = f.cell_offset(i)?;
                f.key_due = true;
                u32_at(&f.page, off).ok_or_else(|| corrupt("a child pointer is past the page"))?
            } else {
                u32_at(&f.page, f.hdr + 8).expect("checked when the page was entered")
            };
            f.next = i + 1;
            self.enter(child)?;
        }
    }

    /// How many entries the tree holds, counted from the page headers without reading a
    /// payload.
    pub(crate) fn count_entries(&mut self) -> Result<u64> {
        self.entered = 0;
        self.started = true;
        let mut todo = vec![self.root];
        let mut n = 0u64;
        while let Some(pgno) = todo.pop() {
            self.stack.clear();
            self.enter(pgno)?;
            let f = self.stack.pop().expect("just entered");
            if f.leaf || self.index {
                n += f.cells as u64;
            }
            if !f.leaf {
                // Pushed right to left, so they come off left to right: in file order for a tree
                // built by appends, which lets the pager read ahead.
                todo.push(u32_at(&f.page, f.hdr + 8).expect("checked when the page was entered"));
                for i in (0..f.cells).rev() {
                    let off = f.cell_offset(i)?;
                    todo.push(u32_at(&f.page, off).ok_or_else(|| corrupt("a child pointer is past the page"))?);
                }
            }
        }
        self.stack.clear();
        Ok(n)
    }

    /// The next row of a table B-tree, without building an Entry or touching a reference count:
    /// its rowid and its record, borrowed from the page - or, for a row that overflows, from a
    /// buffer the Scan keeps.
    pub(crate) fn next_row(&mut self) -> Result<Option<(i64, &[u8])>> {
        debug_assert!(!self.index);
        self.next_payload()
    }

    /// Visits every row of a table B-tree leaf-by-leaf in a tight monomorphized inner loop,
    /// avoiding per-row stack/header dispatch across multi-million-row scans. Stops early and
    /// returns `Ok(false)` when `visit` returns `Ok(false)`.
    pub(crate) fn for_each_table_row<F>(&mut self, mut visit: F) -> Result<bool>
    where
        F: FnMut(i64, &[u8]) -> Result<bool>,
    {
        debug_assert!(!self.index);
        if !self.started {
            self.started = true;
            self.enter(self.root)?;
        }
        let max_local = self.usable - 35;
        let short = || corrupt("a cell is cut short");
        loop {
            let is_leaf = match self.stack.last() {
                Some(f) => f.leaf,
                None => return Ok(true),
            };
            if !is_leaf {
                let f = self.stack.last_mut().expect("non-empty");
                let child = if f.next < f.cells {
                    let off = f.cell_offset(f.next)?;
                    u32_at(&f.page, off).ok_or_else(|| corrupt("a child pointer is past the page"))?
                } else if f.next == f.cells {
                    u32_at(&f.page, f.hdr + 8).expect("checked when the page was entered")
                } else {
                    self.stack.pop();
                    continue;
                };
                f.next += 1;
                self.enter(child)?;
                continue;
            }
            let f = self.stack.pop().expect("leaf");
            let page: &[u8] = &f.page;
            let page_len = page.len();
            let ptr_base = f.hdr + 8;
            for i in f.next..f.cells {
                let ptr_at = ptr_base + 2 * i;
                let off = usize::from(u16::from_be_bytes([page[ptr_at], page[ptr_at + 1]]));
                if off < ptr_at || off >= page_len {
                    return Err(corrupt(format!("a cell pointer ({off}) points outside the cells")));
                }
                let b0 = page[off];
                if b0 < 0x80 {
                    let p = usize::from(b0);
                    let (r, n2) = varint::read(&page[off + 1..]).ok_or_else(short)?;
                    let start = off + 1 + n2;
                    let end = start + p;
                    if end > page_len {
                        return Err(corrupt("a payload runs past its page"));
                    }
                    if !visit(r as i64, &page[start..end])? {
                        return Ok(false);
                    }
                    continue;
                }
                let (p, n1) = varint::read(&page[off..]).ok_or_else(short)?;
                let (r, n2) = varint::read(page.get(off + n1..).unwrap_or(&[])).ok_or_else(short)?;
                let start = off + n1 + n2;
                if (p as usize) <= max_local {
                    let end = start + p as usize;
                    if end > page_len {
                        return Err(corrupt("a payload runs past its page"));
                    }
                    if !visit(r as i64, &page[start..end])? {
                        return Ok(false);
                    }
                } else {
                    let ov = match self.payload(&f.page, start, p, true)? {
                        Payload::Owned(v) => v,
                        Payload::Local(pg, s, e) => pg[s..e].to_vec(),
                    };
                    if !visit(r as i64, &ov)? {
                        return Ok(false);
                    }
                }
            }
        }
    }

    /// The next entry in key order, borrowed as next_row's are: for a table its rowid and record,
    /// for an index (rowid 0) the entry, interior keys included, in order. Follows the same steps
    /// as `step`, so it goes on from a seek.
    pub(crate) fn next_payload(&mut self) -> Result<Option<(i64, &[u8])>> {
        if !self.started {
            self.started = true;
            self.enter(self.root)?;
        }
        let u = self.usable;
        // The most a cell keeps on its page (fileformat2.html, 1.6).
        let max_local = if self.index { (u - 12) * 64 / 255 - 23 } else { u - 35 };
        loop {
            let Some(f) = self.stack.last_mut() else { return Ok(None) };
            let (off, interior) = if f.leaf {
                if f.next < f.cells {
                    let off = f.cell_offset(f.next)?;
                    f.next += 1;
                    (off, false)
                } else {
                    self.stack.pop();
                    continue;
                }
            } else if f.key_due {
                f.key_due = false;
                (f.cell_offset(f.next - 1)?, true)
            } else {
                let child = if f.next < f.cells {
                    let off = f.cell_offset(f.next)?;
                    f.key_due = self.index;
                    u32_at(&f.page, off).ok_or_else(|| corrupt("a child pointer is past the page"))?
                } else if f.next == f.cells {
                    u32_at(&f.page, f.hdr + 8).expect("checked when the page was entered")
                } else {
                    self.stack.pop();
                    continue;
                };
                f.next += 1;
                self.enter(child)?;
                continue;
            };
            let page: &[u8] = &f.page;
            let short = || corrupt("a cell is cut short");
            let at = if interior { off + 4 } else { off };
            let (p, n1) = varint::read(page.get(at..).unwrap_or(&[])).ok_or_else(short)?;
            let (rowid, start) = if self.index {
                (0, at + n1)
            } else {
                let (r, n2) = varint::read(page.get(at + n1..).unwrap_or(&[])).ok_or_else(short)?;
                (r as i64, at + n1 + n2)
            };
            if p as usize <= max_local {
                let end = start + p as usize;
                if end > page.len() {
                    return Err(corrupt("a payload runs past its page"));
                }
                let page: &[u8] = &self.stack.last().expect("on a page").page;
                return Ok(Some((rowid, &page[start..end])));
            }
            let page = f.page.clone();
            self.overflow = match self.payload(&page, start, p, !self.index)? {
                Payload::Owned(v) => v,
                Payload::Local(pg, s, e) => pg[s..e].to_vec(),
            };
            return Ok(Some((rowid, &self.overflow)));
        }
    }

    /// The row with this rowid, if there is one.
    pub(crate) fn lookup(&mut self, rowid: i64) -> Result<Option<Entry>> {
        self.seek_rowid(rowid)?;
        match self.step()? {
            Some(e) if e.rowid == rowid => Ok(Some(e)),
            _ => Ok(None),
        }
    }

    fn step(&mut self) -> Result<Option<Entry>> {
        if !self.started {
            self.started = true;
            self.enter(self.root)?;
        }
        loop {
            let Some(f) = self.stack.last_mut() else { return Ok(None) };
            if f.leaf {
                if f.next < f.cells {
                    let off = f.cell_offset(f.next)?;
                    f.next += 1;
                    let page = f.page.clone();
                    return self.leaf_entry(&page, off).map(Some);
                }
                self.stack.pop();
                continue;
            }
            if f.key_due {
                f.key_due = false;
                let off = f.cell_offset(f.next - 1)?;
                let page = f.page.clone();
                return self.interior_key(&page, off).map(Some);
            }
            let child = if f.next < f.cells {
                let off = f.cell_offset(f.next)?;
                f.key_due = self.index;
                u32_at(&f.page, off).ok_or_else(|| corrupt("a child pointer is past the page"))?
            } else if f.next == f.cells {
                u32_at(&f.page, f.hdr + 8).expect("checked when the page was entered")
            } else {
                self.stack.pop();
                continue;
            };
            f.next += 1;
            self.enter(child)?;
        }
    }
}

impl Iterator for Scan<'_> {
    type Item = Result<Entry>;

    fn next(&mut self) -> Option<Result<Entry>> {
        if self.failed {
            return None;
        }
        match self.step() {
            Ok(Some(e)) => Some(Ok(e)),
            Ok(None) => None,
            Err(e) => {
                self.failed = true;
                Some(Err(e))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::local_size;

    #[test]
    fn local_sizes_follow_the_spec() {
        // 4096-byte pages: a table leaf keeps up to U-35 = 4061 bytes.
        assert_eq!(local_size(4061, 4096, true), 4061);
        // Past that, M = (4084*32/255)-23 = 489; K = M + (P-M) % (U-4).
        let p = 5000;
        let m = 489;
        let k = m + (p - m) % 4092;
        assert_eq!(local_size(p, 4096, true), if k <= 4061 { k } else { m });
        // Index pages keep less: X = (4084*64/255)-23 = 1002.
        assert_eq!(local_size(1002, 4096, false), 1002);
        assert!(local_size(1003, 4096, false) <= 1002);
    }
}
