//! The B-tree half of PRAGMA integrity_check (sqlite.org/pragma.html#pragma_integrity_check),
//! worded as SQLite's btree.c words it: every page of every tree visited once, cells inside their
//! page and in rowid order, children at one depth, overflow chains and the freelist as long as
//! they say, every byte of a page used once, and every page of the file used.

use super::pager::Pager;
use super::{u16_at, u32_at, varint};
use crate::file::btree::local_size;

pub(crate) struct Check<'a> {
    pager: &'a Pager,
    usable: usize,
    pages: u32,
    seen: Vec<bool>,
    pub errs: Vec<String>,
    /// Messages still allowed (the N of integrity_check(N)).
    pub left: usize,
}

impl<'a> Check<'a> {
    pub(crate) fn new(pager: &'a Pager, usable: usize, max: usize) -> Check<'a> {
        let pages = pager.page_count();
        Check { pager, usable, pages, seen: vec![false; pages as usize + 1], errs: Vec::new(), left: max }
    }

    fn msg(&mut self, s: String) {
        if self.left > 0 {
            self.left -= 1;
            self.errs.push(s);
        }
    }

    /// Marks page `pg` as used: false (with a message) if it can't be, or already was.
    fn mark(&mut self, ctx: &str, pg: u32) -> bool {
        if pg == 0 || pg > self.pages {
            self.msg(format!("{ctx}invalid page number {pg}"));
            return false;
        }
        if self.seen[pg as usize] {
            self.msg(format!("{ctx}2nd reference to page {pg}"));
            return false;
        }
        self.seen[pg as usize] = true;
        true
    }

    /// Pages that aren't the file's to check (the lock-byte page, the pointer map's).
    pub(crate) fn reserve(&mut self, pg: u32) {
        if let Some(s) = self.seen.get_mut(pg as usize) {
            *s = true;
        }
    }

    /// An overflow chain or the freelist: `n` pages (for the freelist, trunk pages) from
    /// `first`.
    fn list(&mut self, ctx: &str, free: bool, mut pg: u32, n: u32) {
        // As SQLite's checkList: the whole chain is walked, whatever its length should be, and
        // the length is told only when nothing else was wrong on the way.
        let expected = n;
        let mut n = n;
        let errs_before = self.errs.len();
        while pg != 0 && self.left > 0 {
            if !self.mark(ctx, pg) {
                break;
            }
            n = n.wrapping_sub(1);
            let Ok(page) = self.pager.page(pg) else {
                self.msg(format!("{ctx}failed to get page {pg}"));
                break;
            };
            if free {
                let leaves = u32_at(&page, 4).unwrap_or(0);
                if leaves as usize > self.usable / 4 - 2 {
                    self.msg(format!("{ctx}freelist leaf count too big on page {pg}"));
                    n = n.wrapping_sub(1);
                } else {
                    for k in 0..leaves as usize {
                        let leaf = u32_at(&page, 8 + 4 * k).unwrap_or(0);
                        self.mark(ctx, leaf);
                    }
                    n = n.wrapping_sub(leaves);
                }
            }
            pg = u32_at(&page, 0).unwrap_or(0);
        }
        if n != 0 && self.errs.len() == errs_before && self.left > 0 {
            let what = if free { "size" } else { "overflow list length" };
            self.msg(format!("{ctx}{what} is {} but should be {expected}", expected.wrapping_sub(n)));
        }
    }

    /// The freelist from the header: its first trunk page and its page count.
    pub(crate) fn freelist(&mut self, trunk: u32, count: u32) {
        self.list("Freelist: ", true, trunk, count);
    }

    /// One B-tree from its root.
    pub(crate) fn tree(&mut self, root: u32) {
        if root == 0 {
            return;
        }
        let mut m = None;
        self.page("", root, root, None, &mut m);
    }

    /// A page of tree `root` and what's under it, its rowids at most `hi`; `min_key` gets the
    /// smallest. Its depth, or None when it couldn't be read.
    fn page(&mut self, from: &str, root: u32, pg: u32, hi: Option<i64>, min_key: &mut Option<i64>) -> Option<u32> {
        if self.left == 0 {
            return None;
        }
        let ctx = format!("Tree {root} page {pg}: ");
        // A bad page number is told in the words of the cell (or tree) pointing to it.
        if !self.mark(from, pg) {
            return None;
        }
        let page = match self.pager.page(pg) {
            Ok(p) => p,
            Err(_) => {
                self.msg(format!("{ctx}unable to get the page. error code=11"));
                return None;
            }
        };
        let hdr = if pg == 1 { 100 } else { 0 };
        let kind = page.get(hdr).copied().unwrap_or(0);
        let (leaf, table) = match kind {
            13 => (true, true),
            5 => (false, true),
            10 => (true, false),
            2 => (false, false),
            _ => {
                self.msg(format!("{ctx}btreeInitPage() returns error code 11"));
                return None;
            }
        };
        let u = self.usable;
        let cells = usize::from(u16_at(&page, hdr + 3).unwrap_or(0));
        let ptrs = hdr + if leaf { 8 } else { 12 };
        let content = match u16_at(&page, hdr + 5).unwrap_or(0) {
            0 => 65536,
            c => usize::from(c),
        };
        if ptrs + 2 * cells > content.min(u) {
            self.msg(format!("{ctx}btreeInitPage() returns error code 11"));
            return None;
        }
        // Which bytes are used: the header and pointers, each cell, each freeblock.
        let mut used = vec![false; u];
        let mut overlap = None;
        let mut take = |used: &mut Vec<bool>, from: usize, len: usize| {
            for b in from..(from + len).min(u) {
                if used[b] && overlap.is_none() {
                    overlap = Some(b);
                }
                used[b] = true;
            }
        };
        take(&mut used, 0, ptrs + 2 * cells);
        // As SQLite walks it: the right-most child first, then the cells last to first, each
        // rowid below the one after it (the first one seen may equal the bound from above).
        let mut depth: Option<u32> = None;
        let mut max_key = hi;
        let mut can_eq = true;
        if !leaf {
            let right = u32_at(&page, hdr + 8).unwrap_or(0);
            let mut m = max_key;
            depth = self.page(&format!("Tree {root} page {pg} right child: "), root, right, max_key, &mut m);
            max_key = m;
            can_eq = false;
        }
        for i in (0..cells).rev() {
            let cctx = format!("Tree {root} page {pg} cell {i}: ");
            let off = usize::from(u16_at(&page, ptrs + 2 * i).unwrap_or(0));
            if off < ptrs + 2 * cells || off + 4 > u {
                self.msg(format!("{cctx}Offset {off} out of range {}..{u}", ptrs + 2 * cells));
                continue;
            }
            let mut at = off;
            let mut child = 0;
            if !leaf {
                child = u32_at(&page, at).unwrap_or(0);
                at += 4;
            }
            let (mut payload, mut key) = (0u64, None);
            if table && !leaf {
                let Some((k, n)) = varint::read(&page[at..]) else { continue };
                key = Some(k as i64);
                at += n;
            } else {
                let Some((p, n)) = varint::read(&page[at..]) else { continue };
                payload = p;
                at += n;
                if table {
                    let Some((k, n)) = varint::read(&page[at..]) else { continue };
                    key = Some(k as i64);
                    at += n;
                }
            }
            let mut size = at - off;
            if !(table && !leaf) {
                let local = local_size(payload as usize, u, table && leaf);
                size += local;
                if (local as u64) < payload {
                    if at + local + 4 > u {
                        self.msg(format!("{cctx}Extends off end of page"));
                        continue;
                    }
                    let first = u32_at(&page, at + local).unwrap_or(0);
                    size += 4;
                    let n = (payload as usize - local).div_ceil(u - 4) as u32;
                    self.list(&cctx, false, first, n);
                }
            }
            size = size.max(4);
            if off + size > u {
                self.msg(format!("{cctx}Extends off end of page"));
                continue;
            }
            take(&mut used, off, size);
            if let (Some(k), true) = (key, table) {
                let bad = max_key.is_some_and(|m| if can_eq { k > m } else { k >= m });
                if bad {
                    self.msg(format!("{cctx}Rowid {k} out of order"));
                }
                max_key = Some(k);
                can_eq = false;
            }
            if !leaf {
                let mut m = max_key;
                let d = self.page(&cctx, root, child, max_key, &mut m);
                max_key = m;
                can_eq = false;
                if let Some(d) = d {
                    match depth {
                        Some(e) if e != d => {
                            self.msg(format!("{cctx}Child page depth differs"));
                            depth = Some(d);
                        }
                        _ => depth = Some(d),
                    }
                }
            }
        }
        *min_key = max_key;
        // Freeblocks, in order, inside the content area.
        let mut fb = usize::from(u16_at(&page, hdr + 1).unwrap_or(0));
        let mut hops = 0;
        while fb != 0 && hops < u {
            hops += 1;
            if fb + 4 > u {
                self.msg(format!("{ctx}free space corruption"));
                break;
            }
            let next = usize::from(u16_at(&page, fb).unwrap_or(0));
            let size = usize::from(u16_at(&page, fb + 2).unwrap_or(0));
            if fb + size > u || (next != 0 && next <= fb + size) {
                self.msg(format!("{ctx}free space corruption"));
                break;
            }
            take(&mut used, fb, size);
            fb = next;
        }
        if let Some(b) = overlap {
            self.msg(format!("Multiple uses for byte {b} of page {pg}"));
        } else {
            // Bytes in no cell or freeblock past the pointers are fragments; the header counts them.
            let frag = used[content.min(u)..].iter().filter(|x| !**x).count();
            let said = usize::from(page.get(hdr + 7).copied().unwrap_or(0));
            if frag != said {
                self.msg(format!("Fragmentation of {frag} bytes reported as {said} on page {pg}"));
            }
        }
        Some(depth.map_or(0, |d| d + 1))
    }

    /// Pages no tree, overflow chain or freelist took.
    pub(crate) fn unused(&mut self) {
        for i in 1..=self.pages {
            if !self.seen[i as usize] {
                self.msg(format!("Page {i}: never used"));
            }
        }
    }
}
