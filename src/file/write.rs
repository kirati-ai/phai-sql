//! Changing B-trees: inserting and deleting cells, with pages split and merged by redistributing
//! cells among siblings, as SQLite's balance does; overflow pages; the freelist.
//!
//! A page is read into a `Node` (its cells as byte strings), changed, and written back whole. This
//! is simpler to get right than editing a page in place, and a page is at most 64 KB.
//! Everything goes through the pager's write transaction; nothing reaches the file before the
//! commit.

use std::cmp::Ordering;
use std::rc::Rc;

use super::btree::local_size;
use super::pager::Pager;
use super::{u16_at, u32_at, varint};
use crate::error::{corrupt, Error, Result};

/// Compares two index entries' payloads.
pub(crate) type Cmp<'a> = &'a dyn Fn(&[u8], &[u8]) -> Result<Ordering>;

/// The interior pages `locate` passed on its way down, with the child taken in each: kept in
/// place, not on the heap (`locate` runs several times for every row written). SQLite takes a
/// B-tree deeper than 20 as damaged; deeper than this is refused the same way.
#[derive(Clone, Copy)]
pub(crate) struct Path {
    steps: [(u32, usize); 24],
    n: usize,
}

impl Path {
    fn new() -> Path {
        Path { steps: [(0, 0); 24], n: 0 }
    }

    fn push(&mut self, step: (u32, usize)) -> Result<()> {
        let slot = self.steps.get_mut(self.n).ok_or_else(|| corrupt("a B-tree is deeper than any real one"))?;
        *slot = step;
        self.n += 1;
        Ok(())
    }

    fn pop(&mut self) -> Option<(u32, usize)> {
        if self.n == 0 {
            None
        } else {
            self.n -= 1;
            Some(self.steps[self.n])
        }
    }
}

impl Default for Path {
    fn default() -> Path {
        Path::new()
    }
}

impl std::ops::Deref for Path {
    type Target = [(u32, usize)];
    fn deref(&self) -> &[(u32, usize)] {
        &self.steps[..self.n]
    }
}

/// A u32 read from a page: past its end, the file is damaged (an error, not a panic).
fn be32(b: &[u8], at: usize) -> Result<u32> {
    u32_at(b, at).ok_or_else(|| corrupt("a pointer is past the end of its page"))
}

/// A u32 at the start of a cell already read whole (a child pointer: every interior cell has
/// one).
fn cell32(b: &[u8], at: usize) -> u32 {
    u32_at(b, at).expect("an interior cell starts with its child")
}

fn set32(b: &mut [u8], at: usize, v: u32) {
    b[at..at + 4].copy_from_slice(&v.to_be_bytes());
}

// ---------------------------------------------------------------- free pages

/// A page for new content: from the freelist if it has one, else at the end of the file.
pub(crate) fn alloc(pager: &Pager) -> Result<u32> {
    let p1 = pager.page(1)?;
    let trunk = be32(&p1, 32)?;
    let count = be32(&p1, 36)?;
    if trunk == 0 || count == 0 {
        return Ok(pager.append());
    }
    let t = pager.page(trunk)?;
    let next = be32(&t, 0)?;
    let leaves = be32(&t, 4)? as usize;
    if leaves > pager.page_size() / 4 - 2 {
        return Err(corrupt(format!("freelist trunk page {trunk} claims {leaves} leaves")));
    }
    let mut h = p1.to_vec();
    set32(&mut h, 36, count - 1);
    let got = if leaves > 0 {
        let leaf = be32(&t, 8 + 4 * (leaves - 1))?;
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
    let trunk = be32(&p1, 32)?;
    let count = be32(&p1, 36)?;
    let mut h = p1.to_vec();
    set32(&mut h, 36, count.wrapping_add(1));
    if trunk != 0 {
        let t = pager.page(trunk)?;
        let leaves = be32(&t, 4)? as usize;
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

/// Plans how cells of these sizes go into pages of at most `room` bytes, each filled up to
/// `target` (default: as full as it goes). With `promote`, the cell after each page goes to the
/// parent instead of a page. Gives each page's range of cells and the promoted cells' places.
#[allow(clippy::type_complexity)]
fn cut(sizes: &[usize], room: usize, promote: bool, target: Option<usize>) -> Result<(Vec<(usize, usize)>, Vec<usize>)> {
    let fill = target.unwrap_or(room).min(room);
    let mut groups: Vec<(usize, usize)> = Vec::new();
    let mut divs: Vec<usize> = Vec::new();
    let mut start = 0;
    let mut used = 0;
    let mut i = 0;
    while i < sizes.len() {
        let size = sizes[i];
        if i > start && (used + size > room || used >= fill) {
            groups.push((start, i));
            used = 0;
            if promote {
                divs.push(i);
                i += 1;
                start = i;
                continue;
            }
            start = i;
        }
        used += size;
        i += 1;
    }
    if start < sizes.len() {
        groups.push((start, sizes.len()));
    } else if promote && divs.len() == groups.len() && !divs.is_empty() {
        // The last cell went up as a divider with nothing after it: it becomes the last page,
        // and the cell before it goes up instead.
        let d = divs.pop().expect("one");
        let last = groups.last_mut().expect("one");
        if last.1 - last.0 < 2 {
            return Err(corrupt("internal: a page left empty in balancing"));
        }
        last.1 -= 1;
        divs.push(last.1);
        groups.push((d, d + 1));
    }
    if groups.iter().any(|&(a, b)| sizes[a..b].iter().sum::<usize>() > room) {
        return Err(corrupt("internal: a page over full in balancing"));
    }
    Ok((groups, divs))
}

/// Gives `len` bytes at `off` back to a page, as SQLite's freeSpace() does: as a freeblock in the
/// list kept in order of place, merged with a neighbour it touches or nearly touches (the bytes
/// between were fragments), or added to the free gap if it is at the start of the content area.
/// False if the page's free space doesn't add up (the caller then rewrites the page whole).
fn free_space(b: &mut [u8], hdr: usize, off: usize, len: usize, content: usize, usable: usize) -> bool {
    let rd = |b: &[u8], at: usize| usize::from(u16::from_be_bytes([b[at], b[at + 1]]));
    let mut start = off;
    let mut end = off + len;
    // A freeblock holds at least its own 4-byte header.
    if end > usable || len < 4 {
        return false;
    }
    // The freeblock before the new one (or the header's pointer) and the one after it.
    let mut prev = hdr + 1;
    let mut cur = rd(b, prev);
    let mut hops = 0;
    while cur != 0 && cur < start {
        hops += 1;
        if hops > usable / 4 || cur + 4 > usable {
            return false;
        }
        prev = cur;
        cur = rd(b, cur);
    }
    let mut frag = 0;
    // Joined to the next freeblock if it starts within 3 bytes of the end.
    if cur != 0 {
        if cur < end || cur + 4 > usable {
            return false;
        }
        if cur <= end + 3 {
            frag += cur - end;
            end = cur + rd(b, cur + 2);
            // A damaged page's freeblock may claim to run past the page (found by cargo-fuzz).
            if end > usable {
                return false;
            }
            cur = rd(b, cur);
        }
    }
    // Joined to the previous freeblock if it ends within 3 bytes of the start.
    let mut merged_prev = false;
    if prev > hdr + 1 {
        let prev_end = prev + rd(b, prev + 2);
        if prev_end > start {
            return false;
        }
        if prev_end + 3 >= start {
            frag += start - prev_end;
            start = prev;
            merged_prev = true;
        }
    }
    let have = usize::from(b[hdr + 7]);
    if frag > have || (start == content && merged_prev) {
        return false;
    }
    // Nothing has been changed before this point: a false above leaves the page as it was.
    b[hdr + 7] = (have - frag) as u8;
    if start == content {
        // At the start of the content area: the free gap grows instead.
        b[prev..prev + 2].copy_from_slice(&(cur as u16).to_be_bytes());
        b[start..end].fill(0);
        let c = if end == 65536 { 0 } else { end as u16 };
        b[hdr + 5..hdr + 7].copy_from_slice(&c.to_be_bytes());
        return true;
    }
    b[start + 4..end].fill(0);
    b[start..start + 2].copy_from_slice(&(cur as u16).to_be_bytes());
    b[start + 2..start + 4].copy_from_slice(&((end - start) as u16).to_be_bytes());
    if !merged_prev {
        b[prev..prev + 2].copy_from_slice(&(start as u16).to_be_bytes());
    }
    true
}

// ---------------------------------------------------------------- nodes

/// A cell's bytes: still in the page it was read from (no copy), or newly made.
#[derive(Clone, Debug)]
pub(crate) enum Cell {
    Ref(Rc<[u8]>, usize, usize),
    Own(Vec<u8>),
}

impl std::ops::Deref for Cell {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        match self {
            Cell::Ref(p, a, b) => &p[*a..*b],
            Cell::Own(v) => v,
        }
    }
}

impl From<Vec<u8>> for Cell {
    fn from(v: Vec<u8>) -> Cell {
        Cell::Own(v)
    }
}

/// The leaf page a row was last written on, for writing the next row without walking down from
/// the root (rows an UPDATE changes come in rowid order, so the next is usually on the same
/// leaf), as SQLite's cursor stays on its page. Good only while the pager's `shape` is what it
/// was then: no page written whole, given or freed since, so the page is still that tree's leaf.
#[derive(Clone, Copy, Default)]
pub(crate) struct Hint {
    valid: bool,
    root: u32,
    leaf: u32,
    shape: u64,
    /// The row's position on the leaf.
    pos: usize,
    /// The interior path down to `leaf` while `shape` holds.
    path: Path,
}

/// The index leaf an entry was last deleted from or inserted into, so sorted batch updates stay
/// on the leaf instead of walking down from the root on every entry.
#[derive(Clone, Copy, Default)]
pub(crate) struct IxHint {
    valid: bool,
    root: u32,
    leaf: u32,
    shape: u64,
    pos: usize,
    leftmost: bool,
    rightmost: bool,
}

/// Remembers the rightmost leaf and largest rowid of a rowid table B-tree while `shape` holds,
/// so sequential `INSERT` reads `max_rowid` and appends directly into that leaf's free gap.
#[derive(Clone, Copy, Default)]
pub(crate) struct AppendHint {
    valid: bool,
    empty: bool,
    root: u32,
    leaf: u32,
    shape: u64,
    last_rowid: i64,
}

#[derive(Clone, Debug)]
pub(crate) struct Node {
    pub pgno: u32,
    pub leaf: bool,
    pub cells: Vec<Cell>,
    pub right: u32,
    /// An interior page on the way down not read yet (`nodes`): `balance` reads only the cells
    /// it needs from its page, and the whole page only when the parent has to be made again.
    pub lazy: bool,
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
    #[inline]
    fn cell_len(&self, page: &[u8], off: usize, leaf: bool) -> Result<usize> {
        // Fast path for a standard table leaf cell whose payload is < 128 bytes (never overflows
        // even on 512-byte pages, where max_local = 512 - 35 = 477).
        if leaf && !self.index {
            if let Some(rest @ &[p, ..]) = page.get(off..) {
                if p < 0x80 {
                    let n2 = match rest.get(1..) {
                        Some(&[a, ..]) if a < 0x80 => Some(1usize),
                        Some(&[_, b, ..]) if b < 0x80 => Some(2),
                        Some(&[_, _, c, ..]) if c < 0x80 => Some(3),
                        Some(s) => varint::read(s).map(|(_, n)| n),
                        None => None,
                    };
                    if let Some(n2) = n2 {
                        let len = 1 + n2 + usize::from(p);
                        if off + len <= page.len() {
                            return Ok(len);
                        }
                    }
                }
            }
        } else if self.index {
            // Even on a 512-byte encrypted page (usable = 480), index max_local is 94 bytes.
            let hdr_skip = if leaf { 0 } else { 4 };
            if let Some(&p) = page.get(off + hdr_skip) {
                if p < 94 {
                    let len = hdr_skip + 1 + usize::from(p);
                    if off + len <= page.len() {
                        return Ok(len);
                    }
                }
            }
        }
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
        let right = if leaf { 0 } else { be32(&page, hdr + 8)? };
        let mut cells = Vec::with_capacity(n);
        for i in 0..n {
            let off = usize::from(u16_at(&page, hdr + hsize + 2 * i).ok_or_else(|| corrupt("a cell pointer is cut short"))?);
            let len = self.cell_len(&page, off, leaf)?;
            cells.push(Cell::Ref(page.clone(), off, off + len));
        }
        Ok(Node { pgno, leaf, cells, right, lazy: false })
    }

    fn room(&self, pgno: u32, leaf: bool) -> usize {
        self.usable - Self::hdr(pgno) - if leaf { 8 } else { 12 }
    }

    /// The room cells take: each its bytes (at least 4, as SQLite counts them) and a pointer.
    fn used(cells: &[Cell]) -> usize {
        cells.iter().map(|c| c.len().max(4) + 2).sum()
    }

    fn fits(&self, n: &Node) -> bool {
        Self::used(&n.cells) <= self.room(n.pgno, n.leaf)
    }

    fn fill_page(&self, n: &Node, first: Option<&[u8]>, b: &mut [u8]) {
        let hdr = Self::hdr(n.pgno);
        if let Some(p1) = first {
            b[..100].copy_from_slice(&p1[..100]);
        }
        b[hdr] = self.kind(n.leaf);
        let hsize = if n.leaf { 8 } else { 12 };
        let mut end = self.usable;
        for (i, c) in n.cells.iter().enumerate() {
            end -= c.len().max(4);
            b[end..end + c.len()].copy_from_slice(c);
            b[hdr + hsize + 2 * i..hdr + hsize + 2 * i + 2].copy_from_slice(&(end as u16).to_be_bytes());
        }
        b[hdr + 3..hdr + 5].copy_from_slice(&(n.cells.len() as u16).to_be_bytes());
        // The start of the cell content area; 0 stands for 65536.
        let start = if end == 65536 { 0 } else { end as u16 };
        b[hdr + 5..hdr + 7].copy_from_slice(&start.to_be_bytes());
        if !n.leaf {
            set32(b, hdr + 8, n.right);
        }
    }

    pub(crate) fn write(&self, n: &Node) -> Result<()> {
        if !self.fits(n) {
            return Err(Error::Corrupt(format!("internal: page {} written over full", n.pgno)));
        }
        let ps = self.pager.page_size();
        let first = if n.pgno == 1 { Some(self.pager.page(1)?) } else { None };
        if ps <= 4096 {
            let mut stack = [0u8; 4096];
            self.fill_page(n, first.as_deref(), &mut stack[..ps]);
            drop(first);
            self.pager.put_slice(n.pgno, &stack[..ps]);
            return Ok(());
        }
        let mut rc: Rc<[u8]> = std::iter::repeat_n(0u8, ps).collect();
        let b = Rc::get_mut(&mut rc).expect("just made");
        self.fill_page(n, first.as_deref(), b);
        drop(first);
        self.pager.put_page(n.pgno, rc);
        Ok(())
    }

    /// Writes `n` and drops its `Cell::Ref` handles before storing the page, so `put_slice` can
    /// reuse `n.pgno`'s dirty buffer in place when no other node still borrows from it.
    fn write_node(&self, n: Node) -> Result<()> {
        if !self.fits(&n) {
            return Err(Error::Corrupt(format!("internal: page {} written over full", n.pgno)));
        }
        let ps = self.pager.page_size();
        let pgno = n.pgno;
        let first = if pgno == 1 { Some(self.pager.page(1)?) } else { None };
        if ps <= 4096 {
            let mut stack = [0u8; 4096];
            self.fill_page(&n, first.as_deref(), &mut stack[..ps]);
            drop(first);
            drop(n);
            self.pager.put_slice(pgno, &stack[..ps]);
            return Ok(());
        }
        let mut rc: Rc<[u8]> = std::iter::repeat_n(0u8, ps).collect();
        let b = Rc::get_mut(&mut rc).expect("just made");
        self.fill_page(&n, first.as_deref(), b);
        drop(first);
        drop(n);
        self.pager.put_page(pgno, rc);
        Ok(())
    }

    /// An empty root page of this kind.
    pub(crate) fn init_root(&self, pgno: u32) -> Result<()> {
        self.write(&Node { pgno, leaf: true, cells: Vec::new(), right: 0, lazy: false })
    }

    // ------------------------------------------------------------ cells

    /// A rowid table's leaf cell, or an index's leaf cell (`rowid` None), with overflow pages for
    /// what doesn't fit.
    pub(crate) fn make_cell(&self, rowid: Option<i64>, payload: &[u8]) -> Result<Vec<u8>> {
        let p = payload.len();
        let mut c = Vec::with_capacity(p.min(self.usable) + 18);
        varint::push(&mut c, p as u64);
        if let Some(r) = rowid {
            varint::push(&mut c, r as u64);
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
            ovfl = be32(&pg, 0)?;
        }
        Ok(out)
    }

    /// Frees a cell's overflow pages.
    fn free_overflow(&self, cell: &[u8], leaf: bool) -> Result<()> {
        if !leaf && !self.index {
            return Ok(());
        }
        let (_, _, ovfl) = self.payload_parts(cell, leaf)?;
        self.free_overflow_chain(ovfl)
    }

    /// Frees an overflow chain starting at `ovfl` (`0` = none).
    pub(crate) fn free_overflow_chain(&self, mut ovfl: u32) -> Result<()> {
        let mut hops = 0;
        while ovfl != 0 {
            hops += 1;
            if hops > self.pager.page_count() {
                return Err(corrupt("an overflow chain loops"));
            }
            let next = be32(&self.pager.page(ovfl)?, 0)?;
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
            cell32(&n.cells[i], 0)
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

    // ------------------------------------------------------------ in place
    //
    // Walking down, and changing a leaf when the change fits it, without taking pages apart:
    // keys are read where they are, a cell goes into the page's free gap, a removed cell's room
    // becomes a freeblock. Splits and merges still go through `settle` and `balance`.

    /// The page header's place, whether it is a leaf, its cell count and the header's size.
    fn head(page: &[u8], pgno: u32) -> Result<(usize, bool, usize, usize)> {
        let hdr = Self::hdr(pgno);
        let leaf = matches!(page.get(hdr), Some(13 | 10));
        let n = usize::from(u16_at(page, hdr + 3).ok_or_else(|| corrupt("a page header is cut short"))?);
        Ok((hdr, leaf, n, if leaf { 8 } else { 12 }))
    }

    fn cell_at(page: &[u8], hdr: usize, hsize: usize, i: usize) -> Result<usize> {
        let off = usize::from(u16_at(page, hdr + hsize + 2 * i).ok_or_else(|| corrupt("a cell pointer is cut short"))?);
        if off >= page.len() {
            return Err(corrupt("a cell pointer points past the page"));
        }
        Ok(off)
    }

    /// A table cell's rowid (leaf) or key (interior), read in place.
    fn key_at(page: &[u8], off: usize, leaf: bool) -> Result<i64> {
        let short = || corrupt("a cell is cut short");
        let at = if leaf { off + varint::read(&page[off..]).ok_or_else(short)?.1 } else { off + 4 };
        Ok(varint::read(page.get(at..).unwrap_or(&[])).ok_or_else(short)?.0 as i64)
    }

    /// A cell against the key being looked for.
    #[inline]
    fn cmp_at(&self, page: &[u8], off: usize, leaf: bool, key: &Key, cmp: Option<Cmp>) -> Result<Ordering> {
        match key {
            Key::Rowid(r) => Ok(Self::key_at(page, off, leaf)?.cmp(r)),
            Key::Entry(p) => {
                let cmp = cmp.expect("an index has a comparison");
                let mut at = off + if leaf { 0 } else { 4 };
                if let Some(&sz) = page.get(at) {
                    if sz < 94 {
                        let s = at + 1;
                        let e = s + usize::from(sz);
                        if let Some(slice) = page.get(s..e) {
                            return cmp(slice, p);
                        }
                    }
                }
                let short = || corrupt("a cell is cut short");
                let (size, n) = varint::read(page.get(at..).unwrap_or(&[])).ok_or_else(short)?;
                at += n;
                let size = size as usize;
                let local = local_size(size, self.usable, false);
                if local == size {
                    cmp(page.get(at..at + local).ok_or_else(short)?, p)
                } else {
                    cmp(&self.payload(&page[off..], leaf)?, p)
                }
            }
        }
    }

    /// Walks from the root to where `key` belongs: the interior pages passed (with the child
    /// taken), the page it ends on, the position there, and whether that position holds the key
    /// (for an index, possibly on an interior page).
    fn locate(&self, key: &Key, cmp: Option<Cmp>) -> Result<(Path, u32, usize, bool, bool)> {
        enum Step {
            Done(usize, bool, bool),
            Down(usize, u32),
            Overflow,
        }
        let mut path = Path::new();
        let mut pg = self.root;
        for _ in 0..64 {
            // Fast zero-clone borrow when `pg` is already in `dirty` or `cache` and all compared
            // cells are local (avoids 60,000+ `Rc::clone` + `Rc::drop` pairs during index updates).
            let fast = self.pager.with_resident_page(pg, |page| -> Result<Step> {
                let (hdr, leaf, n, hsize) = Self::head(page, pg)?;
                let can_hit = leaf || self.index;
                let cmp_local = |off: usize| -> Result<Option<Ordering>> {
                    match key {
                        Key::Rowid(r) => Ok(Some(Self::key_at(page, off, leaf)?.cmp(r))),
                        Key::Entry(p) => {
                            let cmp = cmp.expect("an index has a comparison");
                            let mut at = off + if leaf { 0 } else { 4 };
                            if let Some(&sz) = page.get(at) {
                                if sz < 94 {
                                    let s = at + 1;
                                    let e = s + usize::from(sz);
                                    if let Some(slice) = page.get(s..e) {
                                        return Ok(Some(cmp(slice, p)?));
                                    }
                                }
                            }
                            let short = || corrupt("a cell is cut short");
                            let (size, nb) = varint::read(page.get(at..).unwrap_or(&[])).ok_or_else(short)?;
                            at += nb;
                            let size = size as usize;
                            let local = local_size(size, self.usable, false);
                            if local == size {
                                Ok(Some(cmp(page.get(at..at + local).ok_or_else(short)?, p)?))
                            } else {
                                Ok(None)
                            }
                        }
                    }
                };
                let (mut lo, mut hi) = (0, n);
                if n > 0 && matches!(key, Key::Rowid(_)) {
                    match cmp_local(Self::cell_at(page, hdr, hsize, n - 1)?)? {
                        Some(Ordering::Less) => {
                            lo = n;
                            hi = n;
                        }
                        None => return Ok(Step::Overflow),
                        _ => {}
                    }
                }
                while lo < hi {
                    let mid = (lo + hi) / 2;
                    match cmp_local(Self::cell_at(page, hdr, hsize, mid)?)? {
                        Some(Ordering::Less) => lo = mid + 1,
                        Some(Ordering::Equal) if can_hit => return Ok(Step::Done(mid, true, leaf)),
                        Some(Ordering::Equal | Ordering::Greater) => hi = mid,
                        None => return Ok(Step::Overflow),
                    }
                }
                if leaf {
                    return Ok(Step::Done(lo, false, true));
                }
                let child = if lo < n { be32(page, Self::cell_at(page, hdr, hsize, lo)?)? } else { be32(page, hdr + 8)? };
                Ok(Step::Down(lo, child))
            })?;
            if let Some(step) = fast {
                match step? {
                    Step::Done(pos, hit, leaf) => return Ok((path, pg, pos, hit, leaf)),
                    Step::Down(pos, child) => {
                        path.push((pg, pos))?;
                        pg = child;
                        continue;
                    }
                    Step::Overflow => {}
                }
            }
            let page = self.pager.page(pg)?;
            let (hdr, leaf, n, hsize) = Self::head(&page, pg)?;
            let (mut lo, mut hi) = (0, n);
            if n > 0 && matches!(key, Key::Rowid(_)) && self.cmp_at(&page, Self::cell_at(&page, hdr, hsize, n - 1)?, leaf, key, cmp)? == Ordering::Less {
                lo = n;
                hi = n;
            }
            let can_hit = leaf || self.index;
            while lo < hi {
                let mid = (lo + hi) / 2;
                match self.cmp_at(&page, Self::cell_at(&page, hdr, hsize, mid)?, leaf, key, cmp)? {
                    Ordering::Less => lo = mid + 1,
                    Ordering::Equal if can_hit => return Ok((path, pg, mid, true, leaf)),
                    Ordering::Equal | Ordering::Greater => hi = mid,
                }
            }
            if leaf {
                return Ok((path, pg, lo, false, true));
            }
            let child = if lo < n { be32(&page, Self::cell_at(&page, hdr, hsize, lo)?)? } else { be32(&page, hdr + 8)? };
            path.push((pg, lo))?;
            pg = child;
        }
        Err(corrupt("a B-tree is deeper than any real one"))
    }

    /// Puts a cell into a leaf where it is, as SQLite's allocateSpace does: into the free gap, else
    /// into a freeblock big enough, else into the gap after the page is defragmented in place.
    /// False only when the page hasn't the room at all (then `settle` balances it).
    fn insert_in_place(&self, pgno: u32, i: usize, cell: &[u8]) -> Result<bool> {
        let usable = self.usable;
        if let Some(res) = self.pager.try_modify(pgno, |b| -> Result<Option<bool>> {
            let (hdr, _, n, hsize) = Self::head(b, pgno)?;
            let rd = |x: &[u8], at: usize| usize::from(u16::from_be_bytes([x[at], x[at + 1]]));
            let content = match rd(b, hdr + 5) {
                0 => 65536,
                c => c,
            };
            let ptr_end = hdr + hsize + 2 * n;
            let space = cell.len().max(4);
            if content > usable || content < ptr_end {
                return Ok(Some(false));
            }
            if content >= ptr_end + 2 + space {
                let at = hdr + hsize + 2 * i;
                let start = content - space;
                b[start..start + cell.len()].copy_from_slice(cell);
                b.copy_within(at..ptr_end, at + 2);
                b[at..at + 2].copy_from_slice(&(start as u16).to_be_bytes());
                b[hdr + 3..hdr + 5].copy_from_slice(&((n + 1) as u16).to_be_bytes());
                b[hdr + 5..hdr + 7].copy_from_slice(&(start as u16).to_be_bytes());
                return Ok(Some(true));
            }
            Ok(None)
        }) {
            if let Some(done) = res? {
                return Ok(done);
            }
        }
        let page = self.pager.page(pgno)?;
        let (hdr, _, n, hsize) = Self::head(&page, pgno)?;
        let rd = |b: &[u8], at: usize| usize::from(u16::from_be_bytes([b[at], b[at + 1]]));
        let content = match rd(&page, hdr + 5) {
            0 => 65536,
            c => c,
        };
        let ptr_end = hdr + hsize + 2 * n;
        let space = cell.len().max(4);
        if content > self.usable || content < ptr_end {
            return Ok(false);
        }
        let at = hdr + hsize + 2 * i;
        // Writes the cell at `start` and its pointer at `at`; `content` is the new content start.
        let put = |b: &mut [u8], start: usize, content: usize| {
            b[start..start + cell.len()].copy_from_slice(cell);
            b.copy_within(at..ptr_end, at + 2);
            b[at..at + 2].copy_from_slice(&(start as u16).to_be_bytes());
            b[hdr + 3..hdr + 5].copy_from_slice(&((n + 1) as u16).to_be_bytes());
            b[hdr + 5..hdr + 7].copy_from_slice(&(content as u16).to_be_bytes());
        };
        // 1. The free gap between the pointers and the cells.
        if content >= ptr_end + 2 + space {
            drop(page);
            let start = content - space;
            self.pager.modify(pgno, |b| put(b, start, start))?;
            return Ok(true);
        }
        // The freeblocks, checked as they are walked (a damaged chain means: leave it to settle).
        let mut blocks = 0usize;
        let mut found = None;
        let mut first = None;
        let (mut prev, mut fb) = (hdr + 1, rd(&page, hdr + 1));
        let mut guard = 0;
        while fb != 0 {
            guard += 1;
            if fb < ptr_end || fb + 4 > self.usable || guard > 2000 {
                return Ok(false);
            }
            let (next, size) = (rd(&page, fb), rd(&page, fb + 2));
            if size < 4 || fb + size > self.usable || (next != 0 && next <= fb + size) {
                return Ok(false);
            }
            if found.is_none() && size >= space {
                found = Some((prev, fb, next, size));
            }
            if guard == 1 {
                first = Some((fb, size));
            }
            blocks += size;
            prev = fb;
            fb = next;
        }
        let frag = usize::from(page[hdr + 7]);
        // 2. A freeblock big enough (the pointer array still grows by two bytes into the gap).
        if let (Some((prev, fb, next, size)), true) = (found, content >= ptr_end + 2) {
            let left = size - space;
            if left >= 4 || frag + left <= 60 {
                drop(page);
                self.pager.modify(pgno, |b| {
                    let start = if left >= 4 {
                        b[fb + 2..fb + 4].copy_from_slice(&(left as u16).to_be_bytes());
                        fb + left
                    } else {
                        // The whole block, its last few bytes left as a fragment.
                        b[prev..prev + 2].copy_from_slice(&(next as u16).to_be_bytes());
                        b[hdr + 7] = (frag + left) as u8;
                        fb
                    };
                    put(b, start, content);
                })?;
                return Ok(true);
            }
        }
        // 3. Just one freeblock, and it with the gap is room enough: the cells before it move up
        // over it in one move, so it joins the gap (as SQLite's defragmentPage does in this case).
        // This is the usual case of a row grown by a few bytes: its old place is the one block.
        // Fragments stay where they are, and counted.
        if let (1, Some((fb, size))) = (guard, first) {
            if fb >= content && (content - ptr_end) + size >= space + 2 {
                drop(page);
                self.pager.modify(pgno, |b| {
                    b.copy_within(content..fb, content + size);
                    for k in 0..n {
                        let p = hdr + hsize + 2 * k;
                        let off = usize::from(u16::from_be_bytes([b[p], b[p + 1]]));
                        if off < fb {
                            b[p..p + 2].copy_from_slice(&((off + size) as u16).to_be_bytes());
                        }
                    }
                    b[hdr + 1..hdr + 3].fill(0);
                    b[ptr_end..content + size].fill(0);
                    let start = content + size - space;
                    put(b, start, start);
                })?;
                return Ok(true);
            }
        }
        // 4. Room enough in all: the cells moved together at the end of the page, then the gap.
        if (content - ptr_end) + blocks + frag < space + 2 {
            return Ok(false);
        }
        let mut cells = Vec::with_capacity(n);
        let mut sum_cells = 0usize;
        for k in 0..n {
            let off = Self::cell_at(&page, hdr, hsize, k)?;
            let len = self.cell_len(&page, off, true)?;
            sum_cells += len.max(4);
            cells.push((off, len));
        }
        let usable = self.usable;
        if ptr_end + 2 + space + sum_cells > usable {
            return Ok(false);
        }
        if usable <= 4096 {
            let mut stack = [0u8; 4096];
            stack[..usable].copy_from_slice(&page[..usable]);
            drop(page);
            self.pager.modify(pgno, |b| {
                let mut top = usable;
                for (k, &(off, len)) in cells.iter().enumerate() {
                    top -= len.max(4);
                    b[top..top + len].copy_from_slice(&stack[off..off + len]);
                    if len < 4 {
                        b[top + len..top + 4].fill(0);
                    }
                    let p = hdr + hsize + 2 * k;
                    b[p..p + 2].copy_from_slice(&(top as u16).to_be_bytes());
                }
                b[hdr + 1..hdr + 3].fill(0);
                b[hdr + 7] = 0;
                b[ptr_end..top].fill(0);
                let start = top - space;
                put(b, start, start);
            })?;
            return Ok(true);
        }
        let old = page.to_vec();
        drop(page);
        self.pager.modify(pgno, |b| {
            let mut top = usable;
            for (k, &(off, len)) in cells.iter().enumerate() {
                top -= len.max(4);
                b[top..top + len].copy_from_slice(&old[off..off + len]);
                if len < 4 {
                    b[top + len..top + 4].fill(0);
                }
                let p = hdr + hsize + 2 * k;
                b[p..p + 2].copy_from_slice(&(top as u16).to_be_bytes());
            }
            b[hdr + 1..hdr + 3].fill(0);
            b[hdr + 7] = 0;
            b[ptr_end..top].fill(0);
            let start = top - space;
            put(b, start, start);
        })?;
        Ok(true)
    }

    /// Replaces cell `i` on leaf `pgno` in place (same size, shrunk, or grown) in a single pager
    /// modification, without shifting the cell pointer array out and back in. Returns `Ok(false)`
    /// (leaving the page untouched) when either cell has overflow pages or the leaf lacks room.
    pub(crate) fn replace_cell_in_place(&self, pgno: u32, i: usize, cell: &[u8]) -> Result<bool> {
        let page = self.pager.page(pgno)?;
        if page.get(Self::hdr(pgno)) != Some(&self.kind(true)) {
            return Ok(false);
        }
        let (hdr, leaf, n, hsize) = Self::head(&page, pgno)?;
        if !leaf || i >= n {
            return Ok(false);
        }
        let old_off = Self::cell_at(&page, hdr, hsize, i)?;
        let old_len = self.cell_len(&page, old_off, true)?;
        if old_off + old_len > self.usable || self.payload_parts(&page[old_off..old_off + old_len], true)?.2 != 0 || self.payload_parts(cell, true)?.2 != 0 {
            return Ok(false);
        }
        if old_len == cell.len() {
            if &page[old_off..old_off + old_len] == cell {
                return Ok(true);
            }
            drop(page);
            self.pager.modify(pgno, |b| b[old_off..old_off + cell.len()].copy_from_slice(cell))?;
            return Ok(true);
        }
        let rd = |b: &[u8], at: usize| usize::from(u16::from_be_bytes([b[at], b[at + 1]]));
        let content = match rd(&page, hdr + 5) {
            0 => 65536,
            c => c,
        };
        let ptr_end = hdr + hsize + 2 * n;
        if content > self.usable || content < ptr_end {
            return Ok(false);
        }
        let old_space = old_len.max(4);
        let new_space = cell.len().max(4);
        let ptr_at = hdr + hsize + 2 * i;
        // Fast shrink at the start of the content area: the free gap grows directly.
        if new_space < old_space && old_off == content {
            drop(page);
            let start = old_off + (old_space - new_space);
            self.pager.modify(pgno, |b| {
                b[old_off..start].fill(0);
                b[start..start + cell.len()].copy_from_slice(cell);
                if cell.len() < new_space {
                    b[start + cell.len()..start + new_space].fill(0);
                }
                b[ptr_at..ptr_at + 2].copy_from_slice(&(start as u16).to_be_bytes());
                let c = if start == 65536 { 0 } else { start as u16 };
                b[hdr + 5..hdr + 7].copy_from_slice(&c.to_be_bytes());
            })?;
            return Ok(true);
        }
        // Validate the freeblock list and sum free room before mutating anything.
        let mut blocks = 0usize;
        let mut has_fit_fb = false;
        let (mut fb, mut guard) = (rd(&page, hdr + 1), 0usize);
        while fb != 0 {
            guard += 1;
            if fb < ptr_end || fb + 4 > self.usable || guard > 2000 {
                return Ok(false);
            }
            let (next, size) = (rd(&page, fb), rd(&page, fb + 2));
            if size < 4 || fb + size > self.usable || (next != 0 && next <= fb + size) {
                return Ok(false);
            }
            if size >= new_space + 4 {
                has_fit_fb = true;
            }
            blocks += size;
            fb = next;
        }
        let frag = usize::from(page[hdr + 7]);
        if (content - ptr_end) + blocks + frag + old_space < new_space {
            return Ok(false);
        }
        let usable = self.usable;
        let put_at = |b: &mut [u8], start: usize| {
            b[start..start + cell.len()].copy_from_slice(cell);
            if cell.len() < new_space {
                b[start + cell.len()..start + new_space].fill(0);
            }
            b[ptr_at..ptr_at + 2].copy_from_slice(&(start as u16).to_be_bytes());
        };
        // Step 1/2/3 are guaranteed to place the cell without full compaction whenever the gap
        // already fits `new_space`, a freeblock fits `new_space + 4`, or there are no prior
        // freeblocks and `gap + old_space >= new_space`. Only collect cell spans in the rare
        // multi-freeblock / fragment-compaction case.
        let no_compact = (content - ptr_end) >= new_space || has_fit_fb || (guard == 0 && (content - ptr_end) + old_space >= new_space);
        let cells_if_compact = if no_compact {
            None
        } else {
            let mut cs = Vec::with_capacity(n);
            let mut sum = new_space;
            for k in 0..n {
                if k == i {
                    cs.push((0, 0));
                    continue;
                }
                let off = Self::cell_at(&page, hdr, hsize, k)?;
                let len = self.cell_len(&page, off, true)?;
                sum += len.max(4);
                cs.push((off, len));
            }
            if ptr_end + sum > usable {
                return Ok(false);
            }
            Some(cs)
        };
        drop(page);
        let mut done = false;
        self.pager.modify(pgno, |b| {
            if !free_space(b, hdr, old_off, old_space, content, usable) {
                return;
            }
            let c_now = match rd(b, hdr + 5) {
                0 => 65536,
                c => c,
            };
            let frag_now = usize::from(b[hdr + 7]);
            // 1. Fits in the unallocated gap.
            if c_now >= ptr_end + new_space {
                let start = c_now - new_space;
                put_at(b, start);
                b[hdr + 5..hdr + 7].copy_from_slice(&(start as u16).to_be_bytes());
                done = true;
                return;
            }
            // 2. Fits in a freeblock, or 3. One freeblock merged into the gap.
            let mut found = None;
            let mut first_fb = None;
            let (mut prev, mut cur, mut cnt) = (hdr + 1, rd(b, hdr + 1), 0usize);
            while cur != 0 {
                cnt += 1;
                let (next, size) = (rd(b, cur), rd(b, cur + 2));
                if found.is_none() && size >= new_space {
                    found = Some((prev, cur, next, size));
                }
                if cnt == 1 {
                    first_fb = Some((cur, size));
                }
                prev = cur;
                cur = next;
            }
            if let Some((prev, fb, next, size)) = found {
                let left = size - new_space;
                if left >= 4 {
                    b[fb + 2..fb + 4].copy_from_slice(&(left as u16).to_be_bytes());
                    put_at(b, fb + left);
                    done = true;
                    return;
                }
                if frag_now + left <= 60 {
                    b[prev..prev + 2].copy_from_slice(&(next as u16).to_be_bytes());
                    b[hdr + 7] = (frag_now + left) as u8;
                    put_at(b, fb);
                    done = true;
                    return;
                }
            }
            if let (1, Some((fb, size))) = (cnt, first_fb) {
                if fb >= c_now && (c_now - ptr_end) + size >= new_space {
                    b.copy_within(c_now..fb, c_now + size);
                    for k in 0..n {
                        if k == i {
                            continue;
                        }
                        let p = hdr + hsize + 2 * k;
                        let off = rd(b, p);
                        if off < fb {
                            b[p..p + 2].copy_from_slice(&((off + size) as u16).to_be_bytes());
                        }
                    }
                    b[hdr + 1..hdr + 3].fill(0);
                    let start = c_now + size - new_space;
                    b[ptr_end..start].fill(0);
                    put_at(b, start);
                    b[hdr + 5..hdr + 7].copy_from_slice(&(start as u16).to_be_bytes());
                    done = true;
                    return;
                }
            }
            // 4. Compact all remaining cells at the top of the page.
            let Some(cs) = &cells_if_compact else { return };
            if usable <= 4096 {
                let mut stack = [0u8; 4096];
                stack[..usable].copy_from_slice(&b[..usable]);
                let mut top = usable;
                for (k, &(off, len)) in cs.iter().enumerate() {
                    if k == i {
                        continue;
                    }
                    top -= len.max(4);
                    b[top..top + len].copy_from_slice(&stack[off..off + len]);
                    if len < 4 {
                        b[top + len..top + 4].fill(0);
                    }
                    let p = hdr + hsize + 2 * k;
                    b[p..p + 2].copy_from_slice(&(top as u16).to_be_bytes());
                }
                let start = top - new_space;
                b[hdr + 1..hdr + 3].fill(0);
                b[hdr + 7] = 0;
                b[ptr_end..start].fill(0);
                put_at(b, start);
                b[hdr + 5..hdr + 7].copy_from_slice(&(start as u16).to_be_bytes());
                done = true;
            } else {
                let old = b[..usable].to_vec();
                let mut top = usable;
                for (k, &(off, len)) in cs.iter().enumerate() {
                    if k == i {
                        continue;
                    }
                    top -= len.max(4);
                    b[top..top + len].copy_from_slice(&old[off..off + len]);
                    if len < 4 {
                        b[top + len..top + 4].fill(0);
                    }
                    let p = hdr + hsize + 2 * k;
                    b[p..p + 2].copy_from_slice(&(top as u16).to_be_bytes());
                }
                let start = top - new_space;
                b[hdr + 1..hdr + 3].fill(0);
                b[hdr + 7] = 0;
                b[ptr_end..start].fill(0);
                put_at(b, start);
                b[hdr + 5..hdr + 7].copy_from_slice(&(start as u16).to_be_bytes());
                done = true;
            }
        })?;
        Ok(done)
    }

    /// The nodes along a path, for `settle`: not read yet (see `Node::lazy`).
    fn nodes(&self, path: &[(u32, usize)]) -> Result<Vec<(Node, usize)>> {
        Ok(path.iter().map(|&(pg, k)| (Node { pgno: pg, leaf: false, cells: Vec::new(), right: 0, lazy: true }, k)).collect())
    }

    /// The largest rowid in the table, if it has rows.
    pub(crate) fn max_rowid(&self) -> Result<Option<i64>> {
        let mut pg = self.root;
        for _ in 0..64 {
            let page = self.pager.page(pg)?;
            let (hdr, leaf, n, hsize) = Self::head(&page, pg)?;
            if leaf {
                return if n == 0 { Ok(None) } else { Self::key_at(&page, Self::cell_at(&page, hdr, hsize, n - 1)?, true).map(Some) };
            }
            pg = be32(&page, hdr + 8)?;
        }
        Err(corrupt("a B-tree is deeper than any real one"))
    }

    /// `max_rowid` answered in O(1) from `hint` while `shape` holds, else walked down once and
    /// remembered in `hint`.
    #[inline]
    pub(crate) fn max_rowid_hinted(&self, hint: &std::cell::Cell<AppendHint>) -> Result<Option<i64>> {
        let h = hint.get();
        if h.valid && h.root == self.root && h.shape == self.pager.shape() {
            // The leaf is still the table's last one (the shape hasn't moved), but other statements
            // may have changed it in place (another INSERT's plan, a DELETE, a savepoint rolled
            // back): its last key is read from the page, never taken from memory.
            let got = self.pager.with_resident_page(h.leaf, |page| -> Result<Option<Option<i64>>> {
                let (hdr, leaf, n, hsize) = Self::head(page, h.leaf)?;
                if !leaf {
                    return Ok(None);
                }
                if n == 0 {
                    return Ok((h.leaf == self.root).then_some(None));
                }
                Ok(Some(Some(Self::key_at(page, Self::cell_at(page, hdr, hsize, n - 1)?, true)?)))
            })?;
            if let Some(Some(last)) = got.transpose()? {
                hint.set(AppendHint { empty: last.is_none(), last_rowid: last.unwrap_or(0), ..h });
                return Ok(last);
            }
        }
        let mut pg = self.root;
        for _ in 0..64 {
            let step = self.pager.with_resident_page(pg, |page| -> Result<(bool, usize, i64, u32)> {
                let (hdr, leaf, n, hsize) = Self::head(page, pg)?;
                if leaf {
                    let last = if n == 0 { 0 } else { Self::key_at(page, Self::cell_at(page, hdr, hsize, n - 1)?, true)? };
                    Ok((true, n, last, 0))
                } else {
                    Ok((false, 0, 0, be32(page, hdr + 8)?))
                }
            })?;
            let (leaf, n, last, next_pg) = match step {
                Some(r) => r?,
                None => {
                    let page = self.pager.page(pg)?;
                    let (hdr, leaf, n, hsize) = Self::head(&page, pg)?;
                    if leaf {
                        let last = if n == 0 { 0 } else { Self::key_at(&page, Self::cell_at(&page, hdr, hsize, n - 1)?, true)? };
                        (true, n, last, 0)
                    } else {
                        (false, 0, 0, be32(&page, hdr + 8)?)
                    }
                }
            };
            if leaf {
                if n == 0 {
                    if pg == self.root {
                        hint.set(AppendHint { valid: true, empty: true, root: self.root, leaf: pg, shape: self.pager.shape(), last_rowid: 0 });
                    }
                    return Ok(None);
                }
                hint.set(AppendHint { valid: true, empty: false, root: self.root, leaf: pg, shape: self.pager.shape(), last_rowid: last });
                return Ok(Some(last));
            }
            pg = next_pg;
        }
        Err(corrupt("a B-tree is deeper than any real one"))
    }

    // ------------------------------------------------------------ changing

    /// Inserts a table row, replacing one with the same rowid.
    pub(crate) fn insert_row(&self, rowid: i64, record: &[u8]) -> Result<()> {
        let cell = self.make_cell(Some(rowid), record)?;
        self.insert_row_cell(rowid, cell, None)
    }

    /// insert_row with the cell already made by record::encode_cell (`at`: where the record
    /// starts in it): used whole when it fits its page, else made again with overflow pages.
    pub(crate) fn insert_row_encoded(&self, rowid: i64, cell: Vec<u8>, at: usize) -> Result<()> {
        let cell = if cell.len() - at <= self.usable - 35 { cell } else { self.make_cell(Some(rowid), &cell[at..])? };
        self.insert_row_cell(rowid, cell, None)
    }

    /// Appends or inserts a table row using `hint` for O(1) rightmost-leaf placement when `rowid`
    /// grows monotonically, falling back to `locate` + `settle` on splits or out-of-order rowids.
    #[inline]
    pub(crate) fn append_row_hinted(&self, rowid: i64, cell: &[u8], at: usize, hint: &std::cell::Cell<AppendHint>) -> Result<()> {
        let local_fit = cell.len() - at <= self.usable - 35;
        let h = hint.get();
        if local_fit && h.valid && h.root == self.root && h.shape == self.pager.shape() && (h.empty || rowid > h.last_rowid) {
            let usable = self.usable;
            if let Some(res) = self.pager.try_modify(h.leaf, |b| -> Result<bool> {
                let hdr = Self::hdr(h.leaf);
                if b.get(hdr) != Some(&13) {
                    return Ok(false);
                }
                let n = usize::from(u16::from_be_bytes([b[hdr + 3], b[hdr + 4]]));
                if (h.empty && n != 0) || (!h.empty && n == 0) {
                    return Ok(false);
                }
                let content = match usize::from(u16::from_be_bytes([b[hdr + 5], b[hdr + 6]])) {
                    0 => 65536,
                    c => c,
                };
                // The rowid must still be past the leaf's last key: another statement may have
                // added rows here in place since the hint was taken.
                if n > 0 && rowid <= Self::key_at(b, Self::cell_at(b, hdr, 8, n - 1)?, true)? {
                    return Ok(false);
                }
                let ptr_end = hdr + 8 + 2 * n;
                let space = cell.len().max(4);
                if content > usable || content < ptr_end + 2 + space {
                    return Ok(false);
                }
                let start = content - space;
                b[start..start + cell.len()].copy_from_slice(cell);
                if cell.len() < space {
                    b[start + cell.len()..start + space].fill(0);
                }
                b[ptr_end..ptr_end + 2].copy_from_slice(&(start as u16).to_be_bytes());
                b[hdr + 3..hdr + 5].copy_from_slice(&((n + 1) as u16).to_be_bytes());
                b[hdr + 5..hdr + 7].copy_from_slice(&(start as u16).to_be_bytes());
                Ok(true)
            }) {
                if res? {
                    hint.set(AppendHint { empty: false, last_rowid: rowid, ..h });
                    return Ok(());
                }
            }
            let pos = self.pager.with_resident_page(h.leaf, |page| -> Result<Option<usize>> {
                let hdr = Self::hdr(h.leaf);
                if page.get(hdr) != Some(&13) {
                    return Ok(None);
                }
                let n = usize::from(u16_at(page, hdr + 3).ok_or_else(|| corrupt("a page header is cut short"))?);
                if n == 0 {
                    return Ok(if h.leaf == self.root { Some(0) } else { None });
                }
                let last = Self::key_at(page, Self::cell_at(page, hdr, 8, n - 1)?, true)?;
                Ok((rowid > last).then_some(n))
            })?;
            if let Some(Some(ins_i)) = pos.transpose()? {
                if self.insert_in_place(h.leaf, ins_i, cell)? {
                    hint.set(AppendHint { empty: false, last_rowid: rowid, shape: self.pager.shape(), ..h });
                    return Ok(());
                }
            }
        }
        let made;
        let final_cell: &[u8] = if local_fit {
            cell
        } else {
            made = self.make_cell(Some(rowid), &cell[at..])?;
            &made
        };
        let key = Key::Rowid(rowid);
        let (path, leaf_pg, i, hit, _) = self.locate(&key, None)?;
        let (_, rightmost) = self.span_flags(&path);
        if !hit && self.insert_in_place(leaf_pg, i, final_cell)? {
            let at_end = rightmost
                && self
                    .pager
                    .with_resident_page(leaf_pg, |p| Self::head(p, leaf_pg).map(|(_, _, n, _)| i + 1 == n))
                    .ok()
                    .flatten()
                    .and_then(Result::ok)
                    .unwrap_or(false);
            if at_end {
                hint.set(AppendHint { valid: true, empty: false, root: self.root, leaf: leaf_pg, shape: self.pager.shape(), last_rowid: rowid });
            } else {
                hint.set(AppendHint::default());
            }
            return Ok(());
        }
        hint.set(AppendHint::default());
        if hit && self.replace_cell_in_place(leaf_pg, i, final_cell)? {
            return Ok(());
        }
        let nodes = self.nodes(&path)?;
        let mut leaf = self.read(leaf_pg)?;
        if hit {
            let old = std::mem::replace(&mut leaf.cells[i], final_cell.to_vec().into());
            self.free_overflow(&old, true)?;
        } else {
            leaf.cells.insert(i, final_cell.to_vec().into());
        }
        self.settle(leaf, nodes)
    }

    /// Rebalances an emptied non-root table leaf (`0` cells left after a bulk leaf delete).
    pub(crate) fn empty_table_leaf(&self, path: &Path, leaf_pg: u32) -> Result<()> {
        let nodes = self.nodes(path)?;
        self.settle(Node { pgno: leaf_pg, leaf: true, cells: Vec::new(), right: 0, lazy: false }, nodes)
    }

    /// A row written over the one with its rowid (UPDATE), on the leaf `hint` remembers when it
    /// still holds the row, else as `insert_row_encoded` does; `hint` is then the row's leaf.
    pub(crate) fn update_row_encoded(&self, rowid: i64, cell: &[u8], at: usize, hint: &std::cell::Cell<Hint>) -> Result<()> {
        let made;
        let cell: &[u8] = if cell.len() - at <= self.usable - 35 {
            cell
        } else {
            made = self.make_cell(Some(rowid), &cell[at..])?;
            &made
        };
        let h = hint.get();
        if h.valid && h.root == self.root && h.shape == self.pager.shape() {
            let (found, done) = self.overwrite_hinted(h.leaf, h.pos, rowid, cell)?;
            if done {
                return Ok(());
            }
            if let Some(i) = found {
                if self.replace_cell_in_place(h.leaf, i, cell)? {
                    hint.set(Hint { pos: i, shape: self.pager.shape(), ..h });
                    return Ok(());
                }
                let nodes = self.nodes(&h.path)?;
                let mut leaf = self.read(h.leaf)?;
                let old = std::mem::replace(&mut leaf.cells[i], cell.to_vec().into());
                self.free_overflow(&old, true)?;
                self.settle(leaf, nodes)?;
                if let Ok((p2, l2, i2, true, _)) = self.locate(&Key::Rowid(rowid), None) {
                    hint.set(Hint { valid: true, root: self.root, leaf: l2, shape: self.pager.shape(), pos: i2, path: p2 });
                } else {
                    hint.set(Hint::default());
                }
                return Ok(());
            }
        }
        self.insert_row_cell(rowid, cell.to_vec(), Some(hint))
    }

    /// The row `rowid` on the hinted leaf `pgno` (looked for at `pos`, just after, then by a
    /// search), written over with `cell` when the sizes match and neither has overflow pages: its
    /// position (None: not there) and whether it was written. One look at the page for both.
    fn overwrite_hinted(&self, pgno: u32, pos: usize, rowid: i64, cell: &[u8]) -> Result<(Option<usize>, bool)> {
        let page = self.pager.page(pgno)?;
        if page.get(Self::hdr(pgno)) != Some(&13) {
            return Ok((None, false));
        }
        let (hdr, _, n, hsize) = Self::head(&page, pgno)?;
        let key = |i: usize| -> Result<i64> { Self::key_at(&page, Self::cell_at(&page, hdr, hsize, i)?, true) };
        let mut found = None;
        for i in [pos, pos + 1] {
            if i < n && key(i)? == rowid {
                found = Some(i);
                break;
            }
        }
        if found.is_none() {
            let (mut lo, mut hi) = (0, n);
            while lo < hi {
                let mid = (lo + hi) / 2;
                match key(mid)?.cmp(&rowid) {
                    Ordering::Less => lo = mid + 1,
                    Ordering::Greater => hi = mid,
                    Ordering::Equal => {
                        found = Some(mid);
                        break;
                    }
                }
            }
        }
        let Some(i) = found else { return Ok((None, false)) };
        let off = Self::cell_at(&page, hdr, hsize, i)?;
        let len = self.cell_len(&page, off, true)?;
        if len != cell.len() || off + len > self.usable || self.payload_parts(&page[off..off + len], true)?.2 != 0 || self.payload_parts(cell, true)?.2 != 0 {
            return Ok((Some(i), false));
        }
        if &page[off..off + len] == cell {
            return Ok((Some(i), true));
        }
        drop(page);
        self.pager.modify(pgno, |b| b[off..off + len].copy_from_slice(cell))?;
        Ok((Some(i), true))
    }


    /// The record of the row `rowid` copied into `buf` (false: no such row), found on the leaf
    /// `hint` remembers when it still holds the row, else from the root; `hint` is then its leaf.
    pub(crate) fn row_payload(&self, rowid: i64, hint: &std::cell::Cell<Hint>, buf: &mut Vec<u8>) -> Result<bool> {
        let h = hint.get();
        // On the hinted leaf: at the next position, at the same, else by a search there.
        let mut on_leaf = None;
        if h.valid && h.root == self.root && h.shape == self.pager.shape() {
            let page = self.pager.page(h.leaf)?;
            if page.get(Self::hdr(h.leaf)) == Some(&13) {
                let (hdr, _, n, hsize) = Self::head(&page, h.leaf)?;
                let key = |i: usize| -> Result<i64> { Self::key_at(&page, Self::cell_at(&page, hdr, hsize, i)?, true) };
                let mut found = None;
                for i in [h.pos + 1, h.pos] {
                    if i < n && key(i)? == rowid {
                        found = Some(i);
                        break;
                    }
                }
                if found.is_none() {
                    let (mut lo, mut hi) = (0, n);
                    while lo < hi {
                        let mid = (lo + hi) / 2;
                        match key(mid)?.cmp(&rowid) {
                            Ordering::Less => lo = mid + 1,
                            Ordering::Greater => hi = mid,
                            Ordering::Equal => {
                                found = Some(mid);
                                break;
                            }
                        }
                    }
                }
                if let Some(i) = found {
                    hint.set(Hint { pos: i, ..h });
                    on_leaf = Some((h.leaf, i, page.clone(), hdr, hsize));
                }
            }
        }
        let (pg, i, page, hdr, hsize) = match on_leaf {
            Some(x) => x,
            None => {
                let (path, leaf_pg, i, hit, _) = self.locate(&Key::Rowid(rowid), None)?;
                if !hit {
                    return Ok(false);
                }
                hint.set(Hint { valid: true, root: self.root, leaf: leaf_pg, shape: self.pager.shape(), pos: i, path });
                let page = self.pager.page(leaf_pg)?;
                let (hdr, _, _, hsize) = Self::head(&page, leaf_pg)?;
                (leaf_pg, i, page, hdr, hsize)
            }
        };
        let _ = pg;
        let off = Self::cell_at(&page, hdr, hsize, i)?;
        let len = self.cell_len(&page, off, true)?;
        let cell = page.get(off..off + len).ok_or_else(|| corrupt("a cell is past the end of its page"))?;
        let (at, p, ovfl) = self.payload_parts(cell, true)?;
        buf.clear();
        if ovfl == 0 {
            buf.extend_from_slice(cell.get(at..at + p).ok_or_else(|| corrupt("a cell is cut short"))?);
        } else {
            buf.extend_from_slice(&self.payload(cell, true)?);
        }
        Ok(true)
    }


    fn insert_row_cell(&self, rowid: i64, cell: Vec<u8>, hint: Option<&std::cell::Cell<Hint>>) -> Result<()> {
        let key = Key::Rowid(rowid);
        let (path, leaf_pg, i, hit, _) = self.locate(&key, None)?;
        let remember = |hint: Option<&std::cell::Cell<Hint>>| {
            if let Some(h) = hint {
                h.set(Hint { valid: true, root: self.root, leaf: leaf_pg, shape: self.pager.shape(), pos: i, path });
            }
        };
        if let Some(h) = hint {
            h.set(Hint::default());
        }
        if !hit && self.insert_in_place(leaf_pg, i, &cell)? {
            return Ok(());
        }
        if hit && self.replace_cell_in_place(leaf_pg, i, &cell)? {
            remember(hint);
            return Ok(());
        }
        let nodes = self.nodes(&path)?;
        let mut leaf = self.read(leaf_pg)?;
        if hit {
            let old = std::mem::replace(&mut leaf.cells[i], cell.into());
            self.free_overflow(&old, true)?;
        } else {
            leaf.cells.insert(i, cell.into());
        }
        self.settle(leaf, nodes)?;
        if let Some(h) = hint {
            if let Ok((p2, l2, i2, true, _)) = self.locate(&Key::Rowid(rowid), None) {
                h.set(Hint { valid: true, root: self.root, leaf: l2, shape: self.pager.shape(), pos: i2, path: p2 });
            }
        }
        Ok(())
    }

    /// Leftmost leaf of a table B-tree, with its interior path.
    pub(crate) fn first_leaf(&self) -> Result<(Path, u32)> {
        let mut path = Path::new();
        let mut pg = self.root;
        for _ in 0..64 {
            let page = self.pager.page(pg)?;
            let (hdr, leaf, n, hsize) = Self::head(&page, pg)?;
            if leaf {
                return Ok((path, pg));
            }
            let child = if n > 0 { be32(&page, Self::cell_at(&page, hdr, hsize, 0)?)? } else { be32(&page, hdr + 8)? };
            path.push((pg, 0))?;
            pg = child;
        }
        Err(corrupt("a B-tree is deeper than any real one"))
    }

    /// Next leaf to the right of `path` in a table B-tree, updating `path` in place.
    pub(crate) fn next_leaf(&self, path: &mut Path) -> Result<Option<u32>> {
        while let Some((parent_pg, idx)) = path.pop() {
            let page = self.pager.page(parent_pg)?;
            let (hdr, leaf, n, hsize) = Self::head(&page, parent_pg)?;
            if leaf {
                return Err(corrupt("a leaf is on the interior path"));
            }
            if idx < n {
                let next_idx = idx + 1;
                let mut pg = if next_idx < n { be32(&page, Self::cell_at(&page, hdr, hsize, next_idx)?)? } else { be32(&page, hdr + 8)? };
                drop(page);
                path.push((parent_pg, next_idx))?;
                for _ in 0..64 {
                    let cpage = self.pager.page(pg)?;
                    let (chdr, cleaf, cn, chsize) = Self::head(&cpage, pg)?;
                    if cleaf {
                        return Ok(Some(pg));
                    }
                    let child = if cn > 0 { be32(&cpage, Self::cell_at(&cpage, chdr, chsize, 0)?)? } else { be32(&cpage, chdr + 8)? };
                    path.push((pg, 0))?;
                    pg = child;
                }
                return Err(corrupt("a B-tree is deeper than any real one"));
            }
        }
        Ok(None)
    }

    pub(crate) fn locate_rowid(&self, rowid: i64) -> Result<(Path, u32, usize, bool)> {
        let (path, pg, lo, hit, _) = self.locate(&Key::Rowid(rowid), None)?;
        Ok((path, pg, lo, hit))
    }

    pub(crate) fn table_leaf_head(page: &[u8], pgno: u32) -> Result<(usize, usize, usize)> {
        let hdr = Self::hdr(pgno);
        if page.get(hdr) != Some(&13) {
            return Err(corrupt(format!("page {pgno} is not a table leaf")));
        }
        let n = usize::from(u16_at(page, hdr + 3).ok_or_else(|| corrupt("a page header is cut short"))?);
        Ok((hdr, n, 8))
    }

    /// Reads a table leaf cell's `(cell_off, cell_len, rowid, payload_start, payload_len, ovfl)`
    /// in one pass without re-reading its varints.
    #[inline]
    pub(crate) fn table_leaf_cell(&self, page: &[u8], hdr: usize, hsize: usize, i: usize) -> Result<(usize, usize, i64, usize, usize, u32)> {
        let short = || corrupt("a cell is cut short");
        let off = Self::cell_at(page, hdr, hsize, i)?;
        if let Some(rest @ &[p, ..]) = page.get(off..) {
            if p < 0x80 {
                if let Some((r, n2)) = rest.get(1..).and_then(varint::read) {
                    let p = usize::from(p);
                    let start = off + 1 + n2;
                    let end = start + p;
                    if end <= page.len() {
                        return Ok((off, 1 + n2 + p, r as i64, start, p, 0));
                    }
                }
            }
        }
        let (p, n1) = varint::read(page.get(off..).unwrap_or(&[])).ok_or_else(short)?;
        let (r, n2) = varint::read(page.get(off + n1..).unwrap_or(&[])).ok_or_else(short)?;
        let p = usize::try_from(p).map_err(|_| short())?;
        let start = off + n1 + n2;
        let local = local_size(p, self.usable, true);
        let ovfl = if local < p { u32_at(page, start + local).ok_or_else(short)? } else { 0 };
        // A spilled payload whose first overflow page is 0 (a damaged file): callers read the
        // payload in place when `ovfl` is 0, past the page's end (cargo-fuzz, 2026-12-02).
        if local < p && ovfl == 0 {
            return Err(corrupt("an overflow chain starts at page 0"));
        }
        let end = start + local + if local < p { 4 } else { 0 };
        if end > page.len() {
            return Err(short());
        }
        Ok((off, end - off, r as i64, start, p, ovfl))
    }

    pub(crate) fn leaf_room(&self, pgno: u32) -> usize {
        self.room(pgno, true)
    }

    /// Rewrites table leaf `pgno` in place from contiguous cell bytes in `arena` (`spans`:
    /// `(offset, len)`), leaving a completely defragmented leaf in a single pager modification.
    pub(crate) fn write_table_leaf_spans(&self, pgno: u32, arena: &[u8], spans: &[(u32, u16)]) -> Result<()> {
        let hdr = Self::hdr(pgno);
        let usable = self.usable;
        // The cells came off a page that held them, but a damaged page's cells can overlap (a
        // cell claiming more bytes than it has): together they need not fit (cargo-fuzz, 2026-12-03).
        let used: usize = spans.iter().map(|&(_, len)| (len as usize).max(4) + 2).sum();
        if used > self.room(pgno, true) {
            return Err(corrupt("the cells of a leaf overlap: they do not fit on its page"));
        }
        self.pager.modify(pgno, |b| {
            b[hdr] = 13;
            b[hdr + 1..hdr + 3].fill(0);
            b[hdr + 7] = 0;
            let mut end = usable;
            for (i, &(s, len)) in spans.iter().enumerate() {
                let (s, len) = (s as usize, len as usize);
                let space = len.max(4);
                end -= space;
                b[end..end + len].copy_from_slice(&arena[s..s + len]);
                if len < space {
                    b[end + len..end + space].fill(0);
                }
                let p = hdr + 8 + 2 * i;
                b[p..p + 2].copy_from_slice(&(end as u16).to_be_bytes());
            }
            let ptr_end = hdr + 8 + 2 * spans.len();
            b[ptr_end..end].fill(0);
            b[hdr + 3..hdr + 5].copy_from_slice(&(spans.len() as u16).to_be_bytes());
            let start = if end == 65536 { 0 } else { end as u16 };
            b[hdr + 5..hdr + 7].copy_from_slice(&start.to_be_bytes());
        })
    }

    /// Splices updated child pointers `pages` and rowid varint dividers `new_divs` (`lo..=hi` ->
    /// `pages.len()` children) directly into interior table page `parent_pg` without unpacking its
    /// cells into a `Node`, whenever existing dividers keep their varint byte length and the free
    /// gap holds any newly added dividers.
    fn try_splice_table_parent(&self, parent_pg: u32, lo: usize, hi: usize, pages: &[u32], new_divs: &[&[u8]]) -> Result<bool> {
        let old_divs = hi.saturating_sub(lo);
        if self.index || pages.is_empty() || new_divs.len() + 1 != pages.len() || new_divs.len() < old_divs {
            return Ok(false);
        }
        let page = self.pager.page(parent_pg)?;
        let phdr = Self::hdr(parent_pg);
        if page.get(phdr) != Some(&5) {
            return Ok(false);
        }
        let (_, pleaf, pn, phsize) = Self::head(&page, parent_pg)?;
        if pleaf || hi > pn {
            return Ok(false);
        }
        let content = match u16_at(&page, phdr + 5).ok_or_else(|| corrupt("a page header is cut short"))? {
            0 => 65536usize,
            c => usize::from(c),
        };
        let ptr_end_old = phdr + phsize + 2 * pn;
        let added = new_divs.len() - old_divs;
        let ptr_end_new = ptr_end_old + 2 * added;
        if content > self.usable || content < ptr_end_old {
            return Ok(false);
        }
        let mut spots = [0usize; 4];
        if old_divs > spots.len() {
            return Ok(false);
        }
        for k in 0..old_divs {
            let off = Self::cell_at(&page, phdr, phsize, lo + k)?;
            let len = self.cell_len(&page, off, false)?;
            if len != 4 + new_divs[k].len() {
                return Ok(false);
            }
            spots[k] = off;
        }
        let hi_off = if hi < pn { Some(Self::cell_at(&page, phdr, phsize, hi)?) } else { None };
        let mut alloc_bytes = 0usize;
        for d in &new_divs[old_divs..] {
            alloc_bytes += (4 + d.len()).max(4);
        }
        if content < ptr_end_new + alloc_bytes {
            return Ok(false);
        }
        drop(page);
        self.pager.modify(parent_pg, |b| {
            for k in 0..old_divs {
                let off = spots[k];
                let d = new_divs[k];
                b[off..off + 4].copy_from_slice(&pages[k].to_be_bytes());
                b[off + 4..off + 4 + d.len()].copy_from_slice(d);
            }
            let last_pg = pages[pages.len() - 1];
            match hi_off {
                Some(off) => b[off..off + 4].copy_from_slice(&last_pg.to_be_bytes()),
                None => b[phdr + 8..phdr + 12].copy_from_slice(&last_pg.to_be_bytes()),
            }
            if added > 0 {
                let shift_at = phdr + phsize + 2 * (lo + old_divs);
                if shift_at < ptr_end_old {
                    b.copy_within(shift_at..ptr_end_old, shift_at + 2 * added);
                }
                let mut top = content;
                for (m, d) in new_divs[old_divs..].iter().enumerate() {
                    let k = old_divs + m;
                    let clen = 4 + d.len();
                    let space = clen.max(4);
                    top -= space;
                    b[top..top + 4].copy_from_slice(&pages[k].to_be_bytes());
                    b[top + 4..top + clen].copy_from_slice(d);
                    if clen < space {
                        b[top + clen..top + space].fill(0);
                    }
                    let p_at = phdr + phsize + 2 * (lo + k);
                    b[p_at..p_at + 2].copy_from_slice(&(top as u16).to_be_bytes());
                }
                b[phdr + 3..phdr + 5].copy_from_slice(&((pn + added) as u16).to_be_bytes());
                let c = if top == 65536 { 0 } else { top as u16 };
                b[phdr + 5..phdr + 7].copy_from_slice(&c.to_be_bytes());
            }
        })?;
        Ok(true)
    }

    /// Balances an overflowing table leaf whose updated cells are already in `arena`/`spans`
    /// directly from raw sibling slices (no `Node` or per-cell `Rc` clones). When the parent is
    /// spliced in place, updates `path` and returns `Some((next_leaf_pg, next_start_i))` (`(0, 0)`
    /// when the scan has reached the end of the table) so the caller need not walk from the root.
    pub(crate) fn balance_table_leaf_spans(&self, path: &mut Path, leaf_pg: u32, arena: &[u8], spans: &[(u32, u16)], all_spans: &mut Vec<(u8, u32, u16)>, sizes: &mut Vec<usize>) -> Result<Option<(u32, usize)>> {
        fn push_varint_arr(v: u64, out: &mut [u8; 10]) -> usize {
            if v < 0x80 {
                out[0] = v as u8;
                return 1;
            }
            if v < 0x4000 {
                out[0] = ((v >> 7) as u8) | 0x80;
                out[1] = (v & 0x7f) as u8;
                return 2;
            }
            let mut tmp = Vec::with_capacity(9);
            varint::push(&mut tmp, v);
            out[..tmp.len()].copy_from_slice(&tmp);
            tmp.len()
        }

        if path.is_empty() {
            let cells = spans.iter().map(|&(s, l)| Cell::Own(arena[s as usize..s as usize + l as usize].to_vec())).collect();
            self.settle(Node { pgno: leaf_pg, leaf: true, cells, right: 0, lazy: false }, Vec::new())?;
            return Ok(None);
        }
        let &(parent_pg, idx) = path.last().expect("non-empty");
        let pview = self.pager.page(parent_pg)?;
        let (phdr, pleaf, pn, phsize) = Self::head(&pview, parent_pg)?;
        if pleaf {
            return Err(corrupt(format!("page {parent_pg} is a leaf on the way down")));
        }
        let kids_n = pn + 1;
        let mut lo = idx.saturating_sub(1);
        let hi = (lo + 2).min(kids_n - 1);
        if hi - lo < 2 {
            lo = hi.saturating_sub(2);
        }
        let old_len = hi - lo + 1;
        let mut old_pages = [0u32; 3];
        let mut sib_pages: [Option<Rc<[u8]>>; 3] = [None, None, None];
        all_spans.clear();
        sizes.clear();
        let mut done_count = 0usize;
        for k in lo..=hi {
            let slot = k - lo;
            if k == idx {
                old_pages[slot] = leaf_pg;
                for &(s, len) in spans {
                    all_spans.push((3u8, s, len));
                    sizes.push(usize::from(len).max(4) + 2);
                }
                done_count = all_spans.len();
            } else {
                let sib_pg = if k < pn {
                    be32(&pview, Self::cell_at(&pview, phdr, phsize, k)?)?
                } else {
                    be32(&pview, phdr + 8)?
                };
                let sp = self.pager.page(sib_pg)?;
                let (shdr, sn, shsize) = Self::table_leaf_head(&sp, sib_pg)?;
                for si in 0..sn {
                    let off = Self::cell_at(&sp, shdr, shsize, si)?;
                    let clen = self.cell_len(&sp, off, true)?;
                    all_spans.push((slot as u8, off as u32, clen as u16));
                    sizes.push(clen.max(4) + 2);
                }
                old_pages[slot] = sib_pg;
                sib_pages[slot] = Some(sp);
            }
        }
        drop(pview);
        let room = self.room(2, true);
        let appending = hi == kids_n - 1;
        let (mut plan, _) = cut(sizes, room, false, None)?;
        if !appending && plan.len() > 1 {
            let total: usize = sizes.iter().sum();
            let k = plan.len();
            let even = cut(sizes, room, false, Some(total / k + 1))?;
            if even.0.len() == k {
                plan = even.0;
            }
        }
        let npages = plan.len();
        let mut pages = Vec::with_capacity(npages);
        for g in 0..npages {
            pages.push(if g < old_len { old_pages[g] } else { alloc(self.pager)? });
        }
        for &p in old_pages[..old_len].iter().skip(npages) {
            free(self.pager, self.usable, p)?;
        }
        let slice_of = |src: u8, s: u32, l: u16| -> &[u8] {
            let (s, l) = (s as usize, l as usize);
            if src == 3 {
                &arena[s..s + l]
            } else {
                &sib_pages[src as usize].as_ref().expect("sib")[s..s + l]
            }
        };
        let fill_leaf = |b: &mut [u8], pgno: u32, grp: &[(u8, u32, u16)], usable: usize, ps: usize| {
            let hdr = Self::hdr(pgno);
            b[hdr] = 13;
            b[hdr + 1..hdr + 3].fill(0);
            b[hdr + 7] = 0;
            let mut end = usable;
            for (i, &(src, s, len)) in grp.iter().enumerate() {
                let c = slice_of(src, s, len);
                let space = c.len().max(4);
                end -= space;
                b[end..end + c.len()].copy_from_slice(c);
                if c.len() < space {
                    b[end + c.len()..end + space].fill(0);
                }
                let p = hdr + 8 + 2 * i;
                b[p..p + 2].copy_from_slice(&(end as u16).to_be_bytes());
            }
            let ptr_end = hdr + 8 + 2 * grp.len();
            b[ptr_end..end].fill(0);
            if usable < ps {
                b[usable..ps].fill(0);
            }
            b[hdr + 3..hdr + 5].copy_from_slice(&(grp.len() as u16).to_be_bytes());
            let start = if end == 65536 { 0 } else { end as u16 };
            b[hdr + 5..hdr + 7].copy_from_slice(&start.to_be_bytes());
        };
        let mut div_arrs = [[0u8; 10]; 8];
        let mut div_lens = [0usize; 8];
        let mut div_vecs: Vec<Vec<u8>> = Vec::new();
        for g in 0..npages.saturating_sub(1) {
            let (src, s, l) = all_spans[plan[g].1 - 1];
            let rid = Self::rowid_of(slice_of(src, s, l), true) as u64;
            if npages <= 8 {
                div_lens[g] = push_varint_arr(rid, &mut div_arrs[g]);
            } else {
                div_vecs.push(varint::write(rid));
            }
        }
        let ps = self.pager.page_size();
        let usable = self.usable;
        // Fill directly into pooled `Rc<[u8]>` buffers (zeroing only the free gap, not 20 KB of
        // stack memory), then drop `sib_pages` so old dirty buffers recycle cleanly into the pool.
        let mut out_rcs: [Option<Rc<[u8]>>; 8] = Default::default();
        if npages <= 8 {
            for g in 0..npages {
                let (a, b_idx) = plan[g];
                let mut rc = self.pager.take_buf();
                fill_leaf(Rc::get_mut(&mut rc).expect("unique"), pages[g], &all_spans[a..b_idx], usable, ps);
                out_rcs[g] = Some(rc);
            }
            drop(sib_pages);
            for g in 0..npages {
                self.pager.put_page(pages[g], out_rcs[g].take().expect("filled"));
            }
        } else {
            let mut vec_rcs: Vec<Rc<[u8]>> = Vec::with_capacity(npages);
            for g in 0..npages {
                let (a, b_idx) = plan[g];
                let mut rc = self.pager.take_buf();
                fill_leaf(Rc::get_mut(&mut rc).expect("unique"), pages[g], &all_spans[a..b_idx], usable, ps);
                vec_rcs.push(rc);
            }
            drop(sib_pages);
            for (g, rc) in vec_rcs.into_iter().enumerate() {
                self.pager.put_page(pages[g], rc);
            }
        }
        if !pages.is_empty() && npages <= 8 {
            let mut refs: [&[u8]; 8] = [&[]; 8];
            let nd = npages - 1;
            for g in 0..nd {
                refs[g] = &div_arrs[g][..div_lens[g]];
            }
            if self.try_splice_table_parent(parent_pg, lo, hi, &pages, &refs[..nd])? {
                if done_count < all_spans.len() {
                    if let Some(g) = plan.iter().position(|&(a, b)| done_count >= a && done_count < b) {
                        path.pop();
                        path.push((parent_pg, lo + g))?;
                        return Ok(Some((pages[g], done_count - plan[g].0)));
                    }
                } else {
                    path.pop();
                    path.push((parent_pg, lo + npages - 1))?;
                    return match self.next_leaf(path)? {
                        Some(next_pg) => Ok(Some((next_pg, 0))),
                        None => Ok(Some((0, 0))),
                    };
                }
                return Ok(None);
            }
        }
        let psli: &[(u32, usize)] = path;
        let parent_path = self.nodes(&psli[..psli.len() - 1])?;
        let mut parent = self.read(parent_pg)?;
        let new_divs: Vec<Vec<u8>> = if npages <= 8 {
            (0..npages.saturating_sub(1)).map(|g| div_arrs[g][..div_lens[g]].to_vec()).collect()
        } else {
            div_vecs
        };
        if !pages.is_empty() {
            let n = parent.cells.len();
            let g = pages.len();
            let mut cells: Vec<Cell> = Vec::with_capacity(n + g);
            cells.extend(parent.cells.drain(..lo));
            let mut rest = parent.cells.split_off(hi.min(n) - lo);
            for (k, d) in new_divs.into_iter().enumerate() {
                let mut c = pages[k].to_be_bytes().to_vec();
                c.extend_from_slice(&d);
                cells.push(Cell::Own(c));
            }
            if hi < n {
                let old = rest.remove(0);
                let mut c = pages[g - 1].to_be_bytes().to_vec();
                c.extend_from_slice(&old[4..]);
                cells.push(Cell::Own(c));
            } else {
                parent.right = pages[g - 1];
            }
            cells.extend(rest);
            parent.cells = cells;
            self.settle(parent, parent_path)?;
        }
        Ok(None)
    }

    pub(crate) fn split_replace_row(&self, path: &Path, leaf_pg: u32, i: usize, cell: Vec<u8>) -> Result<()> {
        let nodes = self.nodes(path)?;
        let mut leaf = self.read(leaf_pg)?;
        let old = std::mem::replace(&mut leaf.cells[i], cell.into());
        self.free_overflow(&old, true)?;
        self.settle(leaf, nodes)
    }

    #[inline]
    fn cmp_local_ix(&self, page: &[u8], off: usize, entry: &[u8], cmp: Cmp) -> Result<Option<Ordering>> {
        if let Some(&sz) = page.get(off) {
            if sz < 94 {
                let s = off + 1;
                let e = s + usize::from(sz);
                if let Some(slice) = page.get(s..e) {
                    return cmp(slice, entry).map(Some);
                }
            }
        }
        let short = || corrupt("a cell is cut short");
        let (size, n) = varint::read(page.get(off..).unwrap_or(&[])).ok_or_else(short)?;
        let size = size as usize;
        if local_size(size, self.usable, false) != size {
            return Ok(None);
        }
        let s = off + n;
        cmp(page.get(s..s + size).ok_or_else(short)?, entry).map(Some)
    }

    fn span_flags(&self, path: &Path) -> (bool, bool) {
        let leftmost = path.iter().all(|&(_, idx)| idx == 0);
        let rightmost = path.iter().all(|&(ppg, idx)| {
            self.pager
                .with_resident_page(ppg, |p| Self::head(p, ppg).map(|(_, _, pn, _)| idx == pn))
                .ok()
                .flatten()
                .and_then(Result::ok)
                .unwrap_or(false)
        });
        (leftmost, rightmost)
    }

    /// Inserts an index entry using `hint` when `entry` belongs strictly on the remembered leaf.
    pub(crate) fn insert_entry_hinted(&self, cell: Option<&[u8]>, entry: &[u8], cmp: Cmp, hint: &std::cell::Cell<IxHint>) -> Result<()> {
        let max_local = (self.usable - 12) * 64 / 255 - 23;
        let h = hint.get();
        if h.valid && h.root == self.root && h.shape == self.pager.shape() && entry.len() <= max_local {
            let found = self.pager.with_resident_page(h.leaf, |page| -> Result<Option<(usize, bool)>> {
                let hdr = Self::hdr(h.leaf);
                if page.get(hdr) != Some(&10) {
                    return Ok(None);
                }
                let n = usize::from(u16_at(page, hdr + 3).ok_or_else(|| corrupt("a page header is cut short"))?);
                if n == 0 {
                    return Ok(if h.leftmost && h.rightmost { Some((0, false)) } else { None });
                }
                let cmp_k = |k: usize| -> Result<Option<Ordering>> {
                    let off = Self::cell_at(page, hdr, 8, k)?;
                    self.cmp_local_ix(page, off, entry, cmp)
                };
                if h.rightmost {
                    match cmp_k(n - 1)? {
                        Some(Ordering::Less) => return Ok(Some((n, false))),
                        Some(Ordering::Equal) => return Ok(Some((n - 1, true))),
                        Some(Ordering::Greater) => {}
                        None => return Ok(None),
                    }
                } else {
                    match cmp_k(n - 1)? {
                        Some(Ordering::Greater) => {}
                        Some(Ordering::Equal) => return Ok(Some((n - 1, true))),
                        _ => return Ok(None),
                    }
                }
                match cmp_k(0)? {
                    Some(Ordering::Less) => {}
                    Some(Ordering::Equal) => return Ok(Some((0, true))),
                    Some(Ordering::Greater) if h.leftmost => return Ok(Some((0, false))),
                    _ => return Ok(None),
                }
                let mut lo = 1usize;
                let mut hi = n - 1;
                if h.pos >= 1 && h.pos <= hi {
                    match cmp_k(h.pos - 1)? {
                        Some(Ordering::Less) => {
                            lo = h.pos;
                            if lo < hi {
                                match cmp_k(lo)? {
                                    Some(Ordering::Greater) => return Ok(Some((lo, false))),
                                    Some(Ordering::Equal) => return Ok(Some((lo, true))),
                                    Some(Ordering::Less) => lo += 1,
                                    None => return Ok(None),
                                }
                            }
                        }
                        Some(Ordering::Equal) => return Ok(Some((h.pos - 1, true))),
                        Some(Ordering::Greater) => hi = h.pos - 1,
                        None => return Ok(None),
                    }
                }
                while lo < hi {
                    let mid = (lo + hi) / 2;
                    match cmp_k(mid)? {
                        Some(Ordering::Less) => lo = mid + 1,
                        Some(Ordering::Equal) => return Ok(Some((mid, true))),
                        Some(Ordering::Greater) => hi = mid,
                        None => return Ok(None),
                    }
                }
                Ok(Some((lo, false)))
            })?;
            if let Some(res) = found {
                if let Some((ins_i, hit)) = res? {
                    if hit {
                        return Ok(());
                    }
                    let made;
                    let c: &[u8] = match cell {
                        Some(c) => c,
                        None => {
                            made = self.make_cell(None, entry)?;
                            &made
                        }
                    };
                    if self.insert_in_place(h.leaf, ins_i, c)? {
                        hint.set(IxHint { pos: ins_i + 1, ..h });
                        return Ok(());
                    }
                }
            }
        }
        let key = Key::Entry(entry);
        let (path, leaf_pg, i, hit, _) = self.locate(&key, Some(cmp))?;
        if hit {
            return Ok(());
        }
        let (leftmost, rightmost) = self.span_flags(&path);
        let cell_vec = match cell {
            Some(c) if entry.len() <= max_local => {
                if self.insert_in_place(leaf_pg, i, c)? {
                    hint.set(IxHint { valid: true, root: self.root, leaf: leaf_pg, shape: self.pager.shape(), pos: i + 1, leftmost, rightmost });
                    return Ok(());
                }
                c.to_vec()
            }
            _ => {
                let c = self.make_cell(None, entry)?;
                if self.insert_in_place(leaf_pg, i, &c)? {
                    hint.set(IxHint { valid: true, root: self.root, leaf: leaf_pg, shape: self.pager.shape(), pos: i + 1, leftmost, rightmost });
                    return Ok(());
                }
                c
            }
        };
        hint.set(IxHint::default());
        let nodes = self.nodes(&path)?;
        let mut leaf = self.read(leaf_pg)?;
        leaf.cells.insert(i, cell_vec.into());
        self.settle(leaf, nodes)
    }

    /// Deletes an index entry using `hint` when `entry` is on the remembered leaf.
    pub(crate) fn delete_entry_hinted(&self, entry: &[u8], cmp: Cmp, hint: &std::cell::Cell<IxHint>) -> Result<bool> {
        let h = hint.get();
        if h.valid && h.root == self.root && h.shape == self.pager.shape() {
            let found = self.pager.with_resident_page(h.leaf, |page| -> Result<Option<(usize, usize, usize, usize, usize)>> {
                let hdr = Self::hdr(h.leaf);
                if page.get(hdr) != Some(&10) {
                    return Ok(None);
                }
                let n = usize::from(u16_at(page, hdr + 3).ok_or_else(|| corrupt("a page header is cut short"))?);
                if (n <= 1 && h.leaf != self.root) || h.pos >= n {
                    return Ok(None);
                }
                let cmp_k = |k: usize| -> Result<Option<(Ordering, usize, usize)>> {
                    let off = Self::cell_at(page, hdr, 8, k)?;
                    let Some(&sz) = page.get(off) else { return Ok(None) };
                    if sz >= 94 {
                        return Ok(None);
                    }
                    let len = usize::from(sz);
                    let Some(slice) = page.get(off + 1..off + 1 + len) else { return Ok(None) };
                    Ok(Some((cmp(slice, entry)?, off, 1 + len)))
                };
                let hit_info = match cmp_k(h.pos)? {
                    Some((Ordering::Equal, off, clen)) => Some((h.pos, off, clen)),
                    Some((Ordering::Greater, _, _)) => {
                        let (mut lo, mut hi) = (0usize, h.pos);
                        let mut found = None;
                        while lo < hi {
                            let mid = (lo + hi) / 2;
                            match cmp_k(mid)? {
                                Some((Ordering::Less, _, _)) => lo = mid + 1,
                                Some((Ordering::Greater, _, _)) => hi = mid,
                                Some((Ordering::Equal, off, clen)) => {
                                    found = Some((mid, off, clen));
                                    break;
                                }
                                None => return Ok(None),
                            }
                        }
                        found
                    }
                    Some((Ordering::Less, _, _)) => match cmp_k(n - 1)? {
                        Some((Ordering::Less, _, _)) | None => return Ok(None),
                        Some((Ordering::Equal, off, clen)) => Some((n - 1, off, clen)),
                        Some((Ordering::Greater, _, _)) => {
                            let (mut lo, mut hi) = (h.pos + 1, n - 1);
                            let mut found = None;
                            while lo < hi {
                                let mid = (lo + hi) / 2;
                                match cmp_k(mid)? {
                                    Some((Ordering::Less, _, _)) => lo = mid + 1,
                                    Some((Ordering::Greater, _, _)) => hi = mid,
                                    Some((Ordering::Equal, off, clen)) => {
                                        found = Some((mid, off, clen));
                                        break;
                                    }
                                    None => return Ok(None),
                                }
                            }
                            found
                        }
                    },
                    None => return Ok(None),
                };
                Ok(hit_info.map(|(idx, off, clen)| (hdr, n, idx, off, clen)))
            })?;
            if let Some(res) = found {
                if let Some((hdr, n, hit_i, off, clen)) = res? {
                    let at = hdr + 8 + 2 * hit_i;
                    let ptr_end = hdr + 8 + 2 * n;
                    let usable = self.usable;
                    let mut done = false;
                    self.pager.modify(h.leaf, |b| {
                        let content = match usize::from(u16::from_be_bytes([b[hdr + 5], b[hdr + 6]])) {
                            0 => 65536,
                            c => c,
                        };
                        if free_space(b, hdr, off, clen.max(4), content, usable) {
                            b.copy_within(at + 2..ptr_end, at);
                            b[ptr_end - 2..ptr_end].fill(0);
                            b[hdr + 3..hdr + 5].copy_from_slice(&((n - 1) as u16).to_be_bytes());
                            done = true;
                        }
                    })?;
                    if done {
                        hint.set(IxHint { pos: hit_i, ..h });
                        return Ok(true);
                    }
                }
            }
        }
        let key = Key::Entry(entry);
        {
            let (path, pg, i, hit, leaf) = self.locate(&key, Some(cmp))?;
            if !hit {
                return Ok(false);
            }
            if leaf {
                let s0 = self.pager.shape();
                self.remove_leaf_cell(path, pg, i)?;
                let s1 = self.pager.shape();
                if s1 == s0 {
                    hint.set(IxHint { valid: true, root: self.root, leaf: pg, shape: s1, pos: i, leftmost: false, rightmost: false });
                } else {
                    hint.set(IxHint::default());
                }
                return Ok(true);
            }
        }
        hint.set(IxHint::default());
        self.delete_entry_slow(&key, cmp)
    }

    /// Inserts an index entry (its payload ends with the rowid, so entries are unique).
    pub(crate) fn insert_entry(&self, entry: &[u8], cmp: Cmp) -> Result<()> {
        self.insert_entry_encoded(None, entry, cmp)
    }

    /// insert_entry with the cell possibly made already by record::encode_cell (`cell` and
    /// where the entry starts in it): used whole when it fits its page.
    pub(crate) fn insert_entry_encoded(&self, cell: Option<&[u8]>, entry: &[u8], cmp: Cmp) -> Result<()> {
        let key = Key::Entry(entry);
        let (path, leaf_pg, i, hit, _) = self.locate(&key, Some(cmp))?;
        if hit {
            return Ok(()); // already there
        }
        let max_local = (self.usable - 12) * 64 / 255 - 23;
        // The cell already made is tried in place as it is; copied only for settle.
        let cell = match cell {
            Some(c) if entry.len() <= max_local => {
                if self.insert_in_place(leaf_pg, i, c)? {
                    return Ok(());
                }
                c.to_vec()
            }
            _ => {
                let c = self.make_cell(None, entry)?;
                if self.insert_in_place(leaf_pg, i, &c)? {
                    return Ok(());
                }
                c
            }
        };
        let nodes = self.nodes(&path)?;
        let mut leaf = self.read(leaf_pg)?;
        leaf.cells.insert(i, cell.into());
        self.settle(leaf, nodes)
    }

    /// Monomorphized index `locate`: `cmp_probe` compares a cell's payload slice directly against
    /// the caller's pre-unpacked key with zero `&dyn Fn` virtual dispatch.
    #[inline]
    pub(crate) fn locate_entry_by<F>(&self, cmp_probe: &F) -> Result<(Path, u32, usize, bool, bool)>
    where
        F: Fn(&[u8]) -> Result<Ordering>,
    {
        enum Step {
            Done(usize, bool, bool),
            Down(usize, u32),
            Overflow,
        }
        let usable = self.usable;
        let mut path = Path::new();
        let mut pg = self.root;
        for _ in 0..64 {
            let fast = self.pager.with_resident_page(pg, |page| -> Result<Step> {
                let (hdr, leaf, n, hsize) = Self::head(page, pg)?;
                let ptr_base = hdr + hsize;
                if ptr_base + 2 * n > page.len() {
                    return Err(corrupt("a cell pointer is cut short"));
                }
                let cmp_mid = |mid: usize| -> Result<Option<Ordering>> {
                    let p_at = ptr_base + 2 * mid;
                    let off = usize::from(u16::from_be_bytes([page[p_at], page[p_at + 1]]));
                    let mut at = off + if leaf { 0 } else { 4 };
                    if let Some(&sz) = page.get(at) {
                        if sz < 94 {
                            let s = at + 1;
                            let e = s + usize::from(sz);
                            if let Some(slice) = page.get(s..e) {
                                return cmp_probe(slice).map(Some);
                            }
                        }
                    }
                    let short = || corrupt("a cell is cut short");
                    let (size, nb) = varint::read(page.get(at..).unwrap_or(&[])).ok_or_else(short)?;
                    at += nb;
                    let size = size as usize;
                    let local = local_size(size, usable, false);
                    if local == size {
                        Ok(Some(cmp_probe(page.get(at..at + local).ok_or_else(short)?)?))
                    } else {
                        Ok(None)
                    }
                };
                let (mut lo, mut hi) = (0, n);
                while lo < hi {
                    let mid = (lo + hi) >> 1;
                    match cmp_mid(mid)? {
                        Some(Ordering::Less) => lo = mid + 1,
                        Some(Ordering::Equal) => return Ok(Step::Done(mid, true, leaf)),
                        Some(Ordering::Greater) => hi = mid,
                        None => return Ok(Step::Overflow),
                    }
                }
                if leaf {
                    return Ok(Step::Done(lo, false, true));
                }
                let child = if lo < n {
                    let p_at = ptr_base + 2 * lo;
                    let off = usize::from(u16::from_be_bytes([page[p_at], page[p_at + 1]]));
                    be32(page, off)?
                } else {
                    be32(page, hdr + 8)?
                };
                Ok(Step::Down(lo, child))
            })?;
            if let Some(step) = fast {
                match step? {
                    Step::Done(pos, hit, leaf) => return Ok((path, pg, pos, hit, leaf)),
                    Step::Down(pos, child) => {
                        path.push((pg, pos))?;
                        pg = child;
                        continue;
                    }
                    Step::Overflow => {}
                }
            }
            let page = self.pager.page(pg)?;
            let (hdr, leaf, n, hsize) = Self::head(&page, pg)?;
            let (mut lo, mut hi) = (0, n);
            while lo < hi {
                let mid = (lo + hi) >> 1;
                let off = Self::cell_at(&page, hdr, hsize, mid)?;
                let mut at = off + if leaf { 0 } else { 4 };
                let ord = if let Some(&sz) = page.get(at) {
                    if sz < 94 && at + 1 + usize::from(sz) <= page.len() {
                        cmp_probe(&page[at + 1..at + 1 + usize::from(sz)])?
                    } else {
                        let short = || corrupt("a cell is cut short");
                        let (size, nb) = varint::read(page.get(at..).unwrap_or(&[])).ok_or_else(short)?;
                        at += nb;
                        let size = size as usize;
                        let local = local_size(size, usable, false);
                        if local == size {
                            cmp_probe(page.get(at..at + local).ok_or_else(short)?)?
                        } else {
                            cmp_probe(&self.payload(&page[off..], leaf)?)?
                        }
                    }
                } else {
                    return Err(corrupt("a cell is cut short"));
                };
                match ord {
                    Ordering::Less => lo = mid + 1,
                    Ordering::Equal => return Ok((path, pg, mid, true, leaf)),
                    Ordering::Greater => hi = mid,
                }
            }
            if leaf {
                return Ok((path, pg, lo, false, true));
            }
            let child = if lo < n { be32(&page, Self::cell_at(&page, hdr, hsize, lo)?)? } else { be32(&page, hdr + 8)? };
            path.push((pg, lo))?;
            pg = child;
        }
        Err(corrupt("a B-tree is deeper than any real one"))
    }

    #[inline]
    pub(crate) fn insert_entry_by<F>(&self, cell: Option<&[u8]>, entry: &[u8], cmp_probe: F) -> Result<()>
    where
        F: Fn(&[u8]) -> Result<Ordering>,
    {
        let (path, leaf_pg, i, hit, _) = self.locate_entry_by(&cmp_probe)?;
        if hit {
            return Ok(());
        }
        let max_local = (self.usable - 12) * 64 / 255 - 23;
        let cell = match cell {
            Some(c) if entry.len() <= max_local => {
                if self.insert_in_place(leaf_pg, i, c)? {
                    return Ok(());
                }
                c.to_vec()
            }
            _ => {
                let c = self.make_cell(None, entry)?;
                if self.insert_in_place(leaf_pg, i, &c)? {
                    return Ok(());
                }
                c
            }
        };
        let nodes = self.nodes(&path)?;
        let mut leaf = self.read(leaf_pg)?;
        leaf.cells.insert(i, cell.into());
        self.settle(leaf, nodes)
    }

    /// Takes the cell at `i` out of leaf `leaf_pg`, its overflow pages freed.
    fn remove_leaf_cell(&self, path: Path, leaf_pg: u32, i: usize) -> Result<()> {
        let root = path.is_empty();
        let (hdr, n, off, len, ovfl_cell) = {
            let page = self.pager.page(leaf_pg)?;
            let (hdr, _, n, hsize) = Self::head(&page, leaf_pg)?;
            let off = Self::cell_at(&page, hdr, hsize, i)?;
            let len = self.cell_len(&page, off, true)?;
            let maybe_ovfl = if self.index {
                page.get(off).is_none_or(|&p| p >= 94)
            } else {
                page.get(off).is_none_or(|&p| p >= 0x80)
            };
            let ovfl_cell = if maybe_ovfl && self.payload_parts(&page[off..off + len], true)?.2 != 0 {
                Some(page[off..off + len].to_vec())
            } else {
                None
            };
            (hdr, n, off, len, ovfl_cell)
        };
        if let Some(cell) = ovfl_cell {
            self.free_overflow(&cell, true)?;
        }
        if n > 1 || root {
            let at = hdr + 8 + 2 * i;
            let ptr_end = hdr + 8 + 2 * n;
            let usable = self.usable;
            let mut done = false;
            self.pager.modify(leaf_pg, |b| {
                let content = match usize::from(u16::from_be_bytes([b[hdr + 5], b[hdr + 6]])) {
                    0 => 65536,
                    c => c,
                };
                if free_space(b, hdr, off, len.max(4), content, usable) {
                    b.copy_within(at + 2..ptr_end, at);
                    b[ptr_end - 2..ptr_end].fill(0);
                    b[hdr + 3..hdr + 5].copy_from_slice(&((n - 1) as u16).to_be_bytes());
                    done = true;
                }
            })?;
            if done {
                return Ok(());
            }
        }
        let nodes = self.nodes(&path)?;
        let mut leaf = self.read(leaf_pg)?;
        leaf.cells.remove(i);
        self.settle(leaf, nodes)
    }

    /// Deletes a table row whose leaf path and cell index were already found by `locate_rowid`.
    pub(crate) fn remove_table_leaf_cell(&self, path: Path, leaf_pg: u32, i: usize) -> Result<()> {
        self.remove_leaf_cell(path, leaf_pg, i)
    }

    /// Deletes a table row. Gives whether it was there.
    pub(crate) fn delete_row(&self, rowid: i64) -> Result<bool> {
        let (path, leaf_pg, i, hit, _) = self.locate(&Key::Rowid(rowid), None)?;
        if !hit {
            return Ok(false);
        }
        self.remove_leaf_cell(path, leaf_pg, i)?;
        Ok(true)
    }

    /// Deletes an index entry. Gives whether it was there.
    pub(crate) fn delete_entry(&self, entry: &[u8], cmp: Cmp) -> Result<bool> {
        let key = Key::Entry(entry);
        {
            let (path, pg, i, hit, leaf) = self.locate(&key, Some(cmp))?;
            if !hit {
                return Ok(false);
            }
            if leaf {
                self.remove_leaf_cell(path, pg, i)?;
                return Ok(true);
            }
        }
        self.delete_entry_slow(&key, cmp)
    }

    fn delete_entry_slow(&self, key: &Key, cmp: Cmp) -> Result<bool> {
        let (path, mut node, hit) = self.descend(key, Some(cmp))?;
        let Some(i) = hit else { return Ok(false) };
        if node.leaf {
            let old = node.cells.remove(i);
            self.free_overflow(&old, true)?;
            self.settle(node, path)?;
            return Ok(true);
        }
        // In an interior page: take the entry just before it (the largest in its left
        // subtree, always in a leaf) out first, then put that in its place.
        let mut pg = cell32(&node.cells[i], 0);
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
        let (path, mut node, hit) = self.descend(key, Some(cmp))?;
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
        let child = cell32(&node.cells[i], 0);
        let old = std::mem::replace(&mut node.cells[i], {
            let mut c = child.to_be_bytes().to_vec();
            c.extend_from_slice(&self.make_cell(None, &pred)?);
            Cell::Own(c)
        });
        self.free_overflow(&old, false)?;
        self.settle(node, path)?;
        Ok(true)
    }

    /// Writes a changed node, balancing it with its siblings if it no longer fits or is empty.
    fn settle(&self, node: Node, mut path: Vec<(Node, usize)>) -> Result<()> {
        let root = path.is_empty();
        if self.fits(&node) && (!node.cells.is_empty() || root) {
            if root && !node.leaf && node.cells.is_empty() {
                return self.shallower(node);
            }
            return self.write_node(node);
        }
        if root {
            if self.fits(&node) {
                return self.write_node(node);
            }
            // The root is full: its cells move to a new child, and the root holds just a
            // pointer to it - then that child splits like any other page.
            let child = alloc(self.pager)?;
            let moved = Node { pgno: child, leaf: node.leaf, cells: node.cells, right: node.right, lazy: false };
            let new_root = Node { pgno: node.pgno, leaf: false, cells: Vec::new(), right: child, lazy: false };
            path.push((new_root, 0));
            return self.balance(moved, path);
        }
        self.balance(node, path)
    }

    /// A root with no cells and one child takes the child's content, if it fits.
    fn shallower(&self, root: Node) -> Result<()> {
        let child = self.read(root.right)?;
        let lifted = Node { pgno: root.pgno, leaf: child.leaf, cells: child.cells, right: child.right, lazy: false };
        if self.fits(&lifted) {
            self.write_node(lifted)?;
            free(self.pager, self.usable, child.pgno)?;
            Ok(())
        } else {
            self.write_node(root)
        }
    }

    /// Redistributes the cells of `node` and up to two siblings among as many pages as they
    /// need, and puts the new dividers into the parent (which is then settled in turn).
    fn balance(&self, node: Node, mut path: Vec<(Node, usize)>) -> Result<()> {
        let (mut parent, idx) = path.pop().expect("a non-root page has a parent");
        // A parent not read yet: its children and dividers read from its page, as they are now
        // (the snapshot held stays as it is even when the page is changed after).
        let pview = if parent.lazy { Some(self.pager.page(parent.pgno)?) } else { None };
        let pmeta = match &pview {
            Some(pg) => {
                let (h, pleaf, n, hs) = Self::head(pg, parent.pgno)?;
                if pleaf {
                    return Err(corrupt(format!("page {} is a leaf on the way down", parent.pgno)));
                }
                Some((h, n, hs))
            }
            None => None,
        };
        let kids_n = match pmeta {
            Some((_, n, _)) => n + 1,
            None => parent.cells.len() + 1,
        };
        let child_of = |parent: &Node, k: usize| -> Result<u32> {
            match (&pview, pmeta) {
                (Some(pg), Some((h, n, hs))) => {
                    if k < n {
                        be32(pg, Self::cell_at(pg, h, hs, k)?)
                    } else {
                        be32(pg, h + 8)
                    }
                }
                _ => Ok(Self::child(parent, k)),
            }
        };
        let divider = |parent: &Node, k: usize| -> Result<Vec<u8>> {
            match (&pview, pmeta) {
                (Some(pg), Some((h, _, hs))) => {
                    let off = Self::cell_at(pg, h, hs, k)?;
                    let len = self.cell_len(pg, off, false)?;
                    Ok(pg.get(off..off + len).ok_or_else(|| corrupt("a cell is past the end of its page"))?.to_vec())
                }
                _ => Ok(parent.cells[k].to_vec()),
            }
        };
        let mut lo = idx.saturating_sub(1);
        let hi = (lo + 2).min(kids_n - 1);
        if hi - lo < 2 {
            lo = hi.saturating_sub(2);
        }
        let leaf = node.leaf;
        let node_pgno = node.pgno;
        let _ = node_pgno;
        // Gather the siblings' cells, with the dividers between them where they carry entries.
        let mut all: Vec<Cell> = Vec::new();
        let mut old_pages = Vec::new();
        let mut last_right = 0;
        let mut node = Some(node);
        for k in lo..=hi {
            let sib = if k == idx { node.take().expect("once") } else { self.read(child_of(&parent, k)?)? };
            if sib.leaf != leaf {
                return Err(corrupt("siblings of different kinds"));
            }
            old_pages.push(sib.pgno);
            let sib_right = sib.right;
            all.extend(sib.cells);
            if k < hi {
                let div = divider(&parent, k)?;
                match (self.index, leaf) {
                    (false, true) => {}
                    (false, false) | (true, false) => {
                        let mut c = sib_right.to_be_bytes().to_vec();
                        c.extend_from_slice(&div[4..]);
                        all.push(Cell::Own(c));
                    }
                    (true, true) => all.push(Cell::Own(div[4..].to_vec())),
                }
            } else {
                last_right = sib_right;
            }
        }
        drop(pview);
        // Cut into pages. A table leaf divides by key; every other kind gives up one cell between
        // pages to the parent.
        let promote = self.index || !leaf;
        let room = self.room(2, leaf); // siblings are never page 1
        // Rows appended at the right end of a table fill pages to the brim (the left page stays
        // full, the new one starts with the newest rows), as SQLite's quick balance does. Anywhere
        // else the cells are spread evenly, so each page keeps room and the next insert there
        // doesn't split it again.
        let appending = !self.index && leaf && hi == kids_n - 1;
        let sizes: Vec<usize> = all.iter().map(|c| c.len().max(4) + 2).collect();
        let (mut plan, mut div_at) = cut(&sizes, room, promote, None)?;
        if !appending && plan.len() > 1 {
            let total: usize = sizes.iter().sum();
            // In an index, when the pages would come out more than 90% full, one more page leaves
            // each some room, so the next inserts (which land anywhere in an index) don't balance
            // them again at once. A table's leaves get no extra page: rows mostly come at the end,
            // and a row that grows by a byte shouldn't turn three full pages into five at 60%
            // (measured: that made the file 28% bigger than SQLite's after an UPDATE).
            let extra = self.index && total * 10 > plan.len() * room * 9;
            let k = if extra { plan.len() + 1 } else { plan.len() };
            let even = cut(&sizes, room, promote, Some(total / k + 1))?;
            if even.0.len() == k || even.0.len() == plan.len() {
                (plan, div_at) = even;
            }
        }
        // The cells moved into their pages and the promoted ones.
        let mut groups: Vec<Vec<Cell>> = plan.iter().map(|&(a, b)| Vec::with_capacity(b - a)).collect();
        let mut divs: Vec<Cell> = Vec::with_capacity(div_at.len());
        let mut g = 0;
        for (i, c) in all.into_iter().enumerate() {
            while g < plan.len() && i >= plan[g].1 {
                g += 1;
            }
            if g < plan.len() && i >= plan[g].0 {
                groups[g].push(c);
            } else {
                divs.push(c);
            }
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
        let ngroups = groups.len();
        for (g, cells) in groups.iter_mut().enumerate() {
            let right = if leaf {
                0
            } else if g + 1 < ngroups {
                cell32(&divs[g], 0)
            } else {
                last_right
            };
            if g + 1 < ngroups {
                new_divs.push(match (self.index, leaf) {
                    (false, true) => varint::write(Self::rowid_of(cells.last().expect("a cell"), true) as u64),
                    (false, false) | (true, false) => divs[g][4..].to_vec(),
                    (true, true) => divs[g].to_vec(),
                });
            }
            self.write_node(Node { pgno: pages[g], leaf, cells: std::mem::take(cells), right, lazy: false })?;
        }
        // A table's leaves spread over the same or more pages: splice the updated child pointers
        // and dividers into the parent page in place when its free gap fits, leaving upper levels
        // untouched.
        if parent.lazy && !self.index && leaf && !pages.is_empty() && new_divs.len() >= hi - lo {
            let refs: Vec<&[u8]> = new_divs.iter().map(Vec::as_slice).collect();
            if self.try_splice_table_parent(parent.pgno, lo, hi, &pages, &refs)? {
                return Ok(());
            }
        }
        // The parent made again: read whole now (its page hasn't changed since).
        if parent.lazy {
            parent = self.read(parent.pgno)?;
        }
        // The parent: its children lo..=hi become `pages`, its dividers lo..hi become `new_divs`.
        // Usually only the cells around the window change; the others stay as they are.
        if !pages.is_empty() {
            let n = parent.cells.len();
            let g = pages.len();
            let mut cells: Vec<Cell> = Vec::with_capacity(n + g);
            cells.extend(parent.cells.drain(..lo));
            let mut rest = parent.cells.split_off(hi.min(n) - lo);
            for (k, d) in new_divs.into_iter().enumerate() {
                let mut c = pages[k].to_be_bytes().to_vec();
                c.extend_from_slice(&d);
                cells.push(Cell::Own(c));
            }
            if hi < n {
                // The old cell at `hi` kept its divider; its child is now the last new page.
                let old = rest.remove(0);
                let mut c = pages[g - 1].to_be_bytes().to_vec();
                c.extend_from_slice(&old[4..]);
                cells.push(Cell::Own(c));
            } else {
                parent.right = pages[g - 1];
            }
            cells.extend(rest);
            parent.cells = cells;
            return self.settle(parent, path);
        }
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
                Cell::Own(c)
            })
            .collect();
        self.settle(parent, path)
    }

    /// Frees every page of the tree (DROP).
    /// Every page but the root freed, and the root left an empty leaf: DELETE without WHERE
    /// (SQLite's truncate optimization).
    pub(crate) fn clear(&self) -> Result<()> {
        let n = self.read(self.root)?;
        for c in &n.cells {
            if n.leaf || self.index {
                self.free_overflow(c, n.leaf)?;
            }
            if !n.leaf {
                Tree::new(self.pager, self.usable, cell32(c, 0), self.index).free_all()?;
            }
        }
        if !n.leaf {
            Tree::new(self.pager, self.usable, n.right, self.index).free_all()?;
        }
        self.init_root(self.root)
    }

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
                    todo.push(cell32(c, 0));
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

enum Key<'k> {
    Rowid(i64),
    Entry(&'k [u8]),
}
