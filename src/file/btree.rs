//! Walking a B-tree in order: a table B-tree (rows by rowid, data only in the leaves) or an index
//! B-tree (keys in every page). Payloads too big for their page are joined from overflow pages.

use std::rc::Rc;

use super::pager::Pager;
use super::{u16_at, u32_at, varint};
use crate::error::{corrupt, Result};

/// One entry: a table row's rowid and record, or an index key's record (rowid 0).
pub(crate) struct Entry {
    pub rowid: i64,
    pub payload: Vec<u8>,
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
}

impl<'a> Scan<'a> {
    pub(crate) fn new(pager: &'a Pager, usable: usize, root: u32, index: bool) -> Scan<'a> {
        Scan { pager, usable, index, root, stack: Vec::new(), started: false, failed: false, entered: 0 }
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
    fn payload(&self, page: &[u8], start: usize, p: u64, table_leaf: bool) -> Result<Vec<u8>> {
        let u = self.usable;
        let limit = self.pager.page_count() as u64 * u as u64;
        if p > limit {
            return Err(corrupt(format!("a payload of {p} bytes is bigger than the file")));
        }
        let p = p as usize;
        let local = local_size(p, u, table_leaf);
        let end = start.checked_add(local).filter(|&e| e <= page.len()).ok_or_else(|| corrupt("a payload runs past its page"))?;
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
        Ok(out)
    }

    fn leaf_entry(&self, page: &[u8], off: usize) -> Result<Entry> {
        let short = || corrupt("a cell is cut short");
        let (p, n1) = varint::read(&page[off..]).ok_or_else(short)?;
        if self.index {
            return Ok(Entry { rowid: 0, payload: self.payload(page, off + n1, p, false)? });
        }
        let (rowid, n2) = varint::read(&page[off + n1..]).ok_or_else(short)?;
        Ok(Entry { rowid: rowid as i64, payload: self.payload(page, off + n1 + n2, p, true)? })
    }

    fn interior_key(&self, page: &[u8], off: usize) -> Result<Entry> {
        let (p, n) = varint::read(page.get(off + 4..).unwrap_or(&[])).ok_or_else(|| corrupt("a cell is cut short"))?;
        Ok(Entry { rowid: 0, payload: self.payload(page, off + 4 + n, p, false)? })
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
