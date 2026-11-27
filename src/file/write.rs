//! Changing B-trees: inserting and deleting cells, with pages split and merged by redistributing
//! cells among siblings, as SQLite's balance does; overflow pages; the freelist.
//!
//! A page is read into a `Node` (its cells as byte strings), changed, and written back whole. This
//! is simpler to get right than editing a page in place, and a page is at most 64 KB.
//! Everything goes through the pager's write transaction; nothing reaches the file before the
//! commit.

use std::cmp::Ordering;

use super::btree::local_size;
use super::pager::Pager;
use super::{u16_at, u32_at, varint};
use crate::error::{corrupt, Error, Result};

/// Compares two index entries' payloads.
pub(crate) type Cmp<'a> = &'a dyn Fn(&[u8], &[u8]) -> Result<Ordering>;

fn be32(b: &[u8], at: usize) -> u32 {
    u32_at(b, at).expect("in the page")
}

fn set32(b: &mut [u8], at: usize, v: u32) {
    b[at..at + 4].copy_from_slice(&v.to_be_bytes());
}

// ---------------------------------------------------------------- free pages

/// A page for new content: from the freelist if it has one, else at the end of the file.
pub(crate) fn alloc(pager: &Pager) -> Result<u32> {
    let p1 = pager.page(1)?;
    let trunk = be32(&p1, 32);
    let count = be32(&p1, 36);
    if trunk == 0 || count == 0 {
        return Ok(pager.append());
    }
    let t = pager.page(trunk)?;
    let next = be32(&t, 0);
    let leaves = be32(&t, 4) as usize;
    let mut h = p1.to_vec();
    set32(&mut h, 36, count - 1);
    let got = if leaves > 0 {
        let leaf = be32(&t, 8 + 4 * (leaves - 1));
        let mut tb = t.to_vec();
        set32(&mut tb, 4, (leaves - 1) as u32);
        pager.put(trunk, tb);
        leaf
    } else {
        // The trunk itself, emptied: the next trunk takes its place.
        set32(&mut h, 32, next);
        trunk
    };
    pager.put(1, h);
    if got == 0 || got > pager.page_count() {
        return Err(corrupt(format!("the freelist names page {got}")));
    }
    pager.put(got, vec![0; pager.page_size()]);
    Ok(got)
}

/// Puts a page on the freelist.
pub(crate) fn free(pager: &Pager, usable: usize, pgno: u32) -> Result<()> {
    let p1 = pager.page(1)?;
    let trunk = be32(&p1, 32);
    let count = be32(&p1, 36);
    let mut h = p1.to_vec();
    set32(&mut h, 36, count + 1);
    if trunk != 0 {
        let t = pager.page(trunk)?;
        let leaves = be32(&t, 4) as usize;
        // Older SQLites read at most usable/4 - 8 leaves per trunk; stay within that.
        if leaves < usable / 4 - 8 {
            let mut tb = t.to_vec();
            set32(&mut tb, 8 + 4 * leaves, pgno);
            set32(&mut tb, 4, (leaves + 1) as u32);
            pager.put(trunk, tb);
            pager.put(1, h);
            return Ok(());
        }
    }
    // The freed page becomes the first trunk.
    let mut nb = vec![0u8; pager.page_size()];
    set32(&mut nb, 0, trunk);
    pager.put(pgno, nb);
    set32(&mut h, 32, pgno);
    pager.put(1, h);
    Ok(())
}

// ---------------------------------------------------------------- nodes

#[derive(Clone, Debug)]
pub(crate) struct Node {
    pub pgno: u32,
    pub leaf: bool,
    pub cells: Vec<Vec<u8>>,
    pub right: u32,
}

pub(crate) struct Tree<'a> {
    pub pager: &'a Pager,
    pub usable: usize,
    pub root: u32,
    pub index: bool,
}

impl<'a> Tree<'a> {
    pub(crate) fn new(pager: &'a Pager, usable: usize, root: u32, index: bool) -> Tree<'a> {
        Tree { pager, usable, root, index }
    }

    fn hdr(pgno: u32) -> usize {
        if pgno == 1 {
            100
        } else {
            0
        }
    }

    fn kind(&self, leaf: bool) -> u8 {
        match (self.index, leaf) {
            (false, true) => 13,
            (false, false) => 5,
            (true, true) => 10,
            (true, false) => 2,
        }
    }

    /// The length of the cell at `off`.
    fn cell_len(&self, page: &[u8], off: usize, leaf: bool) -> Result<usize> {
        let short = || corrupt("a cell is cut short");
        let mut at = off;
        if !leaf {
            at += 4;
            if !self.index {
                let (_, n) = varint::read(page.get(at..).unwrap_or(&[])).ok_or_else(short)?;
                return Ok(4 + n);
            }
        }
        let (p, n) = varint::read(page.get(at..).unwrap_or(&[])).ok_or_else(short)?;
        at += n;
        if !self.index {
            let (_, n2) = varint::read(page.get(at..).unwrap_or(&[])).ok_or_else(short)?;
            at += n2;
        }
        let p = usize::try_from(p).map_err(|_| short())?;
        let local = local_size(p, self.usable, leaf && !self.index);
        at += local;
        if local < p {
            at += 4;
        }
        if at > page.len() {
            return Err(short());
        }
        Ok(at - off)
    }

    pub(crate) fn read(&self, pgno: u32) -> Result<Node> {
        let page = self.pager.page(pgno)?;
        let hdr = Self::hdr(pgno);
        let kind = page[hdr];
        let leaf = match (kind, self.index) {
            (13, false) | (10, true) => true,
            (5, false) | (2, true) => false,
            _ => return Err(corrupt(format!("page {pgno} has type {kind}"))),
        };
        let n = usize::from(u16_at(&page, hdr + 3).ok_or_else(|| corrupt("a page header is cut short"))?);
        let hsize = if leaf { 8 } else { 12 };
        let right = if leaf { 0 } else { be32(&page, hdr + 8) };
        let mut cells = Vec::with_capacity(n);
        for i in 0..n {
            let off = usize::from(u16_at(&page, hdr + hsize + 2 * i).ok_or_else(|| corrupt("a cell pointer is cut short"))?);
            let len = self.cell_len(&page, off, leaf)?;
            cells.push(page[off..off + len].to_vec());
        }
        Ok(Node { pgno, leaf, cells, right })
    }

    fn room(&self, pgno: u32, leaf: bool) -> usize {
        self.usable - Self::hdr(pgno) - if leaf { 8 } else { 12 }
    }

    fn used(cells: &[Vec<u8>]) -> usize {
        cells.iter().map(|c| c.len() + 2).sum()
    }

    fn fits(&self, n: &Node) -> bool {
        Self::used(&n.cells) <= self.room(n.pgno, n.leaf)
    }

    pub(crate) fn write(&self, n: &Node) -> Result<()> {
        if !self.fits(n) {
            return Err(Error::Corrupt(format!("internal: page {} written over full", n.pgno)));
        }
        let ps = self.pager.page_size();
        let mut b = vec![0u8; ps];
        let hdr = Self::hdr(n.pgno);
        if n.pgno == 1 {
            b[..100].copy_from_slice(&self.pager.page(1)?[..100]);
        }
        b[hdr] = self.kind(n.leaf);
        let hsize = if n.leaf { 8 } else { 12 };
        let mut end = self.usable;
        for (i, c) in n.cells.iter().enumerate() {
            end -= c.len();
            b[end..end + c.len()].copy_from_slice(c);
            b[hdr + hsize + 2 * i..hdr + hsize + 2 * i + 2].copy_from_slice(&(end as u16).to_be_bytes());
        }
        b[hdr + 3..hdr + 5].copy_from_slice(&(n.cells.len() as u16).to_be_bytes());
        // The start of the cell content area; 0 stands for 65536.
        let start = if end == 65536 { 0 } else { end as u16 };
        b[hdr + 5..hdr + 7].copy_from_slice(&start.to_be_bytes());
        if !n.leaf {
            set32(&mut b, hdr + 8, n.right);
        }
        self.pager.put(n.pgno, b);
        Ok(())
    }

    /// An empty root page of this kind.
    pub(crate) fn init_root(&self, pgno: u32) -> Result<()> {
        self.write(&Node { pgno, leaf: true, cells: Vec::new(), right: 0 })
    }

    // ------------------------------------------------------------ cells

    /// A rowid table's leaf cell, or an index's leaf cell (`rowid` None), with overflow pages for
    /// what doesn't fit.
    pub(crate) fn make_cell(&self, rowid: Option<i64>, payload: &[u8]) -> Result<Vec<u8>> {
        let p = payload.len();
        let mut c = varint::write(p as u64);
        if let Some(r) = rowid {
            c.extend_from_slice(&varint::write(r as u64));
        }
        let local = local_size(p, self.usable, !self.index);
        c.extend_from_slice(&payload[..local]);
        if local < p {
            let first = self.write_overflow(&payload[local..])?;
            c.extend_from_slice(&first.to_be_bytes());
        }
        Ok(c)
    }

    fn write_overflow(&self, mut rest: &[u8]) -> Result<u32> {
        let chunk = self.usable - 4;
        let first = alloc(self.pager)?;
        let mut pg = first;
        loop {
            let take = rest.len().min(chunk);
            let mut b = vec![0u8; self.pager.page_size()];
            b[4..4 + take].copy_from_slice(&rest[..take]);
            rest = &rest[take..];
            let next = if rest.is_empty() { 0 } else { alloc(self.pager)? };
            set32(&mut b, 0, next);
            self.pager.put(pg, b);
            if next == 0 {
                return Ok(first);
            }
            pg = next;
        }
    }

    /// Where a cell's payload starts, its size, and its first overflow page (0 if none).
    fn payload_parts(&self, cell: &[u8], leaf: bool) -> Result<(usize, usize, u32)> {
        let short = || corrupt("a cell is cut short");
        let mut at = if leaf { 0 } else { 4 };
        let (p, n) = varint::read(&cell[at..]).ok_or_else(short)?;
        at += n;
        if !self.index {
            let (_, n2) = varint::read(&cell[at..]).ok_or_else(short)?;
            at += n2;
        }
        let p = p as usize;
        let local = local_size(p, self.usable, leaf && !self.index);
        let ovfl = if local < p { u32_at(cell, at + local).ok_or_else(short)? } else { 0 };
        Ok((at, p, ovfl))
    }

    /// A cell's whole payload.
    pub(crate) fn payload(&self, cell: &[u8], leaf: bool) -> Result<Vec<u8>> {
        let (at, p, mut ovfl) = self.payload_parts(cell, leaf)?;
        let local = local_size(p, self.usable, leaf && !self.index);
        let mut out = cell[at..at + local].to_vec();
        let mut hops = 0;
        while out.len() < p {
            hops += 1;
            if ovfl == 0 || hops > self.pager.page_count() {
                return Err(corrupt("an overflow chain is broken"));
            }
            let pg = self.pager.page(ovfl)?;
            let take = (p - out.len()).min(self.usable - 4);
            out.extend_from_slice(&pg[4..4 + take]);
            ovfl = be32(&pg, 0);
        }
        Ok(out)
    }

    /// Frees a cell's overflow pages.
    fn free_overflow(&self, cell: &[u8], leaf: bool) -> Result<()> {
        if !leaf && !self.index {
            return Ok(());
        }
        let (_, _, mut ovfl) = self.payload_parts(cell, leaf)?;
        let mut hops = 0;
        while ovfl != 0 {
            hops += 1;
            if hops > self.pager.page_count() {
                return Err(corrupt("an overflow chain loops"));
            }
            let next = be32(&self.pager.page(ovfl)?, 0);
            free(self.pager, self.usable, ovfl)?;
            ovfl = next;
        }
        Ok(())
    }

    fn rowid_of(cell: &[u8], leaf: bool) -> i64 {
        if leaf {
            let (_, n) = varint::read(cell).expect("a cell");
            varint::read(&cell[n..]).expect("a rowid").0 as i64
        } else {
            varint::read(&cell[4..]).expect("a key").0 as i64
        }
    }

    fn child(n: &Node, i: usize) -> u32 {
        if i < n.cells.len() {
            be32(&n.cells[i], 0)
        } else {
            n.right
        }
    }

    // ------------------------------------------------------------ finding

    /// The path from the root to the leaf where `key` belongs: each interior node with the child
    /// taken. For an index, `Err(path)` ends at an interior node holding the key itself.
    fn descend(&self, key: &Key, cmp: Option<Cmp>) -> Result<(Vec<(Node, usize)>, Node, Option<usize>)> {
        let mut path = Vec::new();
        let mut pg = self.root;
        for _ in 0..64 {
            let node = self.read(pg)?;
            let (i, hit) = self.position(&node, key, cmp)?;
            if node.leaf || hit {
                return Ok((path, node, hit.then_some(i)));
            }
            pg = Self::child(&node, i);
            path.push((node, i));
        }
        Err(corrupt("a B-tree is deeper than any real one"))
    }

    /// The first cell at or after `key` in a node, and whether it equals the key.
    fn position(&self, node: &Node, key: &Key, cmp: Option<Cmp>) -> Result<(usize, bool)> {
        let (mut lo, mut hi) = (0, node.cells.len());
        while lo < hi {
            let mid = (lo + hi) / 2;
            let o = match key {
                Key::Rowid(r) => Self::rowid_of(&node.cells[mid], node.leaf).cmp(r),
                Key::Entry(p) => (cmp.expect("an index has a comparison"))(&self.payload(&node.cells[mid], node.leaf)?, p)?,
            };
            if o == Ordering::Less {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        let hit = lo < node.cells.len()
            && match key {
                Key::Rowid(r) => node.leaf && Self::rowid_of(&node.cells[lo], true) == *r,
                Key::Entry(p) => (cmp.expect("an index has a comparison"))(&self.payload(&node.cells[lo], node.leaf)?, p)? == Ordering::Equal,
            };
        Ok((lo, hit))
    }

    /// The largest rowid in the table, if it has rows.
    pub(crate) fn max_rowid(&self) -> Result<Option<i64>> {
        let mut pg = self.root;
        for _ in 0..64 {
            let n = self.read(pg)?;
            if n.leaf {
                return Ok(n.cells.last().map(|c| Self::rowid_of(c, true)));
            }
            pg = n.right;
        }
        Err(corrupt("a B-tree is deeper than any real one"))
    }

    // ------------------------------------------------------------ changing

    /// Inserts a table row, replacing one with the same rowid.
    pub(crate) fn insert_row(&self, rowid: i64, record: &[u8]) -> Result<()> {
        let (path, mut leaf, _) = self.descend(&Key::Rowid(rowid), None)?;
        let (i, hit) = self.position(&leaf, &Key::Rowid(rowid), None)?;
        let cell = self.make_cell(Some(rowid), record)?;
        if hit {
            let old = std::mem::replace(&mut leaf.cells[i], cell);
            self.free_overflow(&old, true)?;
        } else {
            leaf.cells.insert(i, cell);
        }
        self.settle(leaf, path)
    }

    /// Inserts an index entry (its payload ends with the rowid, so entries are unique).
    pub(crate) fn insert_entry(&self, entry: &[u8], cmp: Cmp) -> Result<()> {
        let key = Key::Entry(entry.to_vec());
        let (path, mut leaf, hit) = self.descend(&key, Some(cmp))?;
        if hit.is_some() {
            return Ok(()); // already there
        }
        let (i, _) = self.position(&leaf, &key, Some(cmp))?;
        leaf.cells.insert(i, self.make_cell(None, entry)?);
        self.settle(leaf, path)
    }

    /// Deletes a table row. Gives whether it was there.
    pub(crate) fn delete_row(&self, rowid: i64) -> Result<bool> {
        let (path, mut leaf, _) = self.descend(&Key::Rowid(rowid), None)?;
        let (i, hit) = self.position(&leaf, &Key::Rowid(rowid), None)?;
        if !hit {
            return Ok(false);
        }
        let old = leaf.cells.remove(i);
        self.free_overflow(&old, true)?;
        self.settle(leaf, path)?;
        Ok(true)
    }

    /// Deletes an index entry. Gives whether it was there.
    pub(crate) fn delete_entry(&self, entry: &[u8], cmp: Cmp) -> Result<bool> {
        let key = Key::Entry(entry.to_vec());
        for _ in 0..64 {
            let (path, mut node, hit) = self.descend(&key, Some(cmp))?;
            let Some(i) = hit else { return Ok(false) };
            if node.leaf {
                let old = node.cells.remove(i);
                self.free_overflow(&old, true)?;
                self.settle(node, path)?;
                return Ok(true);
            }
            // In an interior page: take the entry just before it (the largest in its left
            // subtree, always in a leaf) out first, then put that in its place.
            let mut pg = be32(&node.cells[i], 0);
            let pred = loop {
                let n = self.read(pg)?;
                if n.leaf {
                    let last = n.cells.last().ok_or_else(|| corrupt("an empty leaf under an index entry"))?;
                    break self.payload(last, true)?;
                }
                pg = n.right;
            };
            self.delete_entry(&pred, cmp)?;
            // The tree may have changed shape; find the entry again.
            let (path, mut node, hit) = self.descend(&key, Some(cmp))?;
            let Some(i) = hit else { return Ok(false) };
            if node.leaf {
                let old = node.cells.remove(i);
                self.free_overflow(&old, true)?;
                self.settle(node, path)?;
                // The predecessor came out, but the entry itself was in a leaf after all: put the
                // predecessor back.
                self.insert_entry(&pred, cmp)?;
                return Ok(true);
            }
            let child = be32(&node.cells[i], 0);
            let old = std::mem::replace(&mut node.cells[i], {
                let mut c = child.to_be_bytes().to_vec();
                c.extend_from_slice(&self.make_cell(None, &pred)?);
                c
            });
            self.free_overflow(&old, false)?;
            self.settle(node, path)?;
            return Ok(true);
        }
        Err(corrupt("deleting an index entry did not settle"))
    }

    /// Writes a changed node, balancing it with its siblings if it no longer fits or is empty.
    fn settle(&self, node: Node, mut path: Vec<(Node, usize)>) -> Result<()> {
        let root = path.is_empty();
        if self.fits(&node) && (!node.cells.is_empty() || root) {
            if root && !node.leaf && node.cells.is_empty() {
                return self.shallower(node);
            }
            return self.write(&node);
        }
        if root {
            if self.fits(&node) {
                return self.write(&node);
            }
            // The root is full: its cells move to a new child, and the root holds just a
            // pointer to it - then that child splits like any other page.
            let child = alloc(self.pager)?;
            let moved = Node { pgno: child, leaf: node.leaf, cells: node.cells, right: node.right };
            let new_root = Node { pgno: node.pgno, leaf: false, cells: Vec::new(), right: child };
            path.push((new_root, 0));
            return self.balance(moved, path);
        }
        self.balance(node, path)
    }

    /// A root with no cells and one child takes the child's content, if it fits.
    fn shallower(&self, root: Node) -> Result<()> {
        let child = self.read(root.right)?;
        let lifted = Node { pgno: root.pgno, leaf: child.leaf, cells: child.cells, right: child.right };
        if self.fits(&lifted) {
            self.write(&lifted)?;
            free(self.pager, self.usable, child.pgno)?;
            Ok(())
        } else {
            self.write(&root)
        }
    }

    /// Redistributes the cells of `node` and up to two siblings among as many pages as they
    /// need, and puts the new dividers into the parent (which is then settled in turn).
    fn balance(&self, node: Node, mut path: Vec<(Node, usize)>) -> Result<()> {
        let (mut parent, idx) = path.pop().expect("a non-root page has a parent");
        let kids_n = parent.cells.len() + 1;
        let mut lo = idx.saturating_sub(1);
        let hi = (lo + 2).min(kids_n - 1);
        if hi - lo < 2 {
            lo = hi.saturating_sub(2);
        }
        let leaf = node.leaf;
        // Gather the siblings' cells, with the dividers between them where they carry entries.
        let mut all: Vec<Vec<u8>> = Vec::new();
        let mut old_pages = Vec::new();
        let mut last_right = 0;
        for k in lo..=hi {
            let sib = if k == idx { node.clone() } else { self.read(Self::child(&parent, k))? };
            if sib.leaf != leaf {
                return Err(corrupt("siblings of different kinds"));
            }
            old_pages.push(sib.pgno);
            all.extend(sib.cells.iter().cloned());
            if k < hi {
                let div = &parent.cells[k];
                match (self.index, leaf) {
                    (false, true) => {}
                    (false, false) | (true, false) => {
                        let mut c = sib.right.to_be_bytes().to_vec();
                        c.extend_from_slice(&div[4..]);
                        all.push(c);
                    }
                    (true, true) => all.push(div[4..].to_vec()),
                }
            } else {
                last_right = sib.right;
            }
        }
        // Cut into pages. A table leaf divides by key; every other kind gives up one cell between
        // pages to the parent.
        let promote = self.index || !leaf;
        let room = self.room(2, leaf); // siblings are never page 1
        let mut groups: Vec<Vec<Vec<u8>>> = Vec::new();
        let mut divs: Vec<Vec<u8>> = Vec::new(); // promoted cells (child level format)
        let mut cur: Vec<Vec<u8>> = Vec::new();
        let mut cur_used = 0;
        let mut iter = all.into_iter().peekable();
        while let Some(c) = iter.next() {
            if cur_used + c.len() + 2 > room && !cur.is_empty() {
                groups.push(std::mem::take(&mut cur));
                cur_used = 0;
                if promote {
                    divs.push(c);
                    continue;
                }
            }
            cur_used += c.len() + 2;
            cur.push(c);
            let _ = iter.peek();
        }
        if !cur.is_empty() {
            groups.push(cur);
        } else if promote && divs.len() == groups.len() && !divs.is_empty() {
            // The last cell went up as a divider with nothing after it: it becomes the last page,
            // and the cell before it goes up instead.
            let d = divs.pop().expect("one");
            let before = groups.last_mut().and_then(Vec::pop).ok_or_else(|| corrupt("internal: nothing to divide"))?;
            if groups.last().is_some_and(Vec::is_empty) {
                return Err(corrupt("internal: a page left empty in balancing"));
            }
            divs.push(before);
            groups.push(vec![d]);
        }
        // Pages: the old ones first, new ones if needed, leftovers freed.
        let mut pages = Vec::new();
        for g in 0..groups.len() {
            pages.push(if g < old_pages.len() { old_pages[g] } else { alloc(self.pager)? });
        }
        for &p in old_pages.iter().skip(groups.len()) {
            free(self.pager, self.usable, p)?;
        }
        // Write the pages and make the parent's dividers.
        let mut new_divs: Vec<Vec<u8>> = Vec::new(); // parent cells without the child pointer
        for (g, cells) in groups.iter().enumerate() {
            let right = if leaf {
                0
            } else if g + 1 < groups.len() {
                be32(&divs[g], 0)
            } else {
                last_right
            };
            if g + 1 < groups.len() {
                new_divs.push(match (self.index, leaf) {
                    (false, true) => varint::write(Self::rowid_of(cells.last().expect("a cell"), true) as u64),
                    (false, false) | (true, false) => divs[g][4..].to_vec(),
                    (true, true) => divs[g].clone(),
                });
            }
            self.write(&Node { pgno: pages[g], leaf, cells: cells.clone(), right })?;
        }
        // The parent: its children lo..=hi become `pages`, its dividers lo..hi become `new_divs`.
        let mut kids: Vec<u32> = (0..kids_n).map(|k| Self::child(&parent, k)).collect();
        let mut pdivs: Vec<Vec<u8>> = parent.cells.iter().map(|c| c[4..].to_vec()).collect();
        if pages.is_empty() {
            // Every cell is gone: the children leave, with one divider beside them.
            kids.drain(lo..=hi);
            if hi < pdivs.len() {
                pdivs.drain(lo..=hi);
            } else {
                pdivs.drain(lo.saturating_sub(1)..hi);
            }
        } else {
            kids.splice(lo..=hi, pages.iter().copied());
            pdivs.splice(lo..hi, new_divs);
        }
        if kids.is_empty() {
            return Err(corrupt("internal: a parent lost every child"));
        }
        parent.right = *kids.last().expect("checked");
        parent.cells = pdivs
            .into_iter()
            .enumerate()
            .map(|(j, d)| {
                let mut c = kids[j].to_be_bytes().to_vec();
                c.extend_from_slice(&d);
                c
            })
            .collect();
        self.settle(parent, path)
    }

    /// Frees every page of the tree (DROP).
    pub(crate) fn free_all(&self) -> Result<()> {
        let mut todo = vec![self.root];
        let mut seen = 0u32;
        while let Some(pg) = todo.pop() {
            seen += 1;
            if seen > self.pager.page_count() {
                return Err(corrupt("a B-tree loops"));
            }
            let n = self.read(pg)?;
            for c in &n.cells {
                if n.leaf || self.index {
                    self.free_overflow(c, n.leaf)?;
                }
                if !n.leaf {
                    todo.push(be32(c, 0));
                }
            }
            if !n.leaf {
                todo.push(n.right);
            }
            free(self.pager, self.usable, pg)?;
        }
        Ok(())
    }
}

enum Key {
    Rowid(i64),
    Entry(Vec<u8>),
}
