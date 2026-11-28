//! Auto-vacuum files: their pointer-map pages, kept as SQLite keeps them (fileformat2.html,
//! "Pointer Map or Ptrmap Pages"), and the packing FULL mode does at each commit and
//! `PRAGMA incremental_vacuum` does on asking.
//!
//! A pointer-map page holds, for each of the pages after it, what the page is (a B-tree root, a
//! free page, the first page of an overflow chain, a later one, or another B-tree page) and the
//! page that points to it. phai-sql doesn't track that through every change: at commit the
//! whole map is worked out again from the B-trees, their overflow chains and the freelist
//! (`map`), and the pointer-map pages are written from it (`write_ptrmap`). That costs a walk of
//! the file at each commit, and leaves no change to the B-tree code where a missed update could
//! hide.
//!
//! Packing moves the last page into a free one, fixing the one pointer to it (its parent's
//! child pointer, the cell's overflow pointer, or the previous overflow page's), until the last
//! page is free, then cuts it off. A root page never moves, so new roots are put just after the
//! last root (`alloc_root`), moving what is there, as SQLite does: the roots stay at the front.

use std::collections::{BTreeSet, HashMap};

use crate::error::{Error, Result};
use crate::file::btree::{local_size, Scan};
use crate::file::pager::{lock_page, Pager};
use crate::file::record;
use crate::file::varint;

const ROOT: u8 = 1;
const FREE: u8 = 2;
const OVERFLOW1: u8 = 3;
const OVERFLOW2: u8 = 4;
const BTREE: u8 = 5;

fn corrupt(s: impl Into<String>) -> Error {
    Error::Corrupt(s.into())
}

/// A u32 read from a page: past its end, the file is damaged (an error, not a panic).
fn be32(b: &[u8], at: usize) -> Result<u32> {
    crate::file::u32_at(b, at).ok_or_else(|| corrupt("a pointer is past the end of its page"))
}

/// A u16 read from a page, the same way.
fn be16(b: &[u8], at: usize) -> Result<usize> {
    crate::file::u16_at(b, at).map(usize::from).ok_or_else(|| corrupt("a page is cut short"))
}

fn set32(b: &mut [u8], at: usize, v: u32) {
    b[at..at + 4].copy_from_slice(&v.to_be_bytes());
}

/// The pointer-map page that covers page `n` (SQLite's ptrmapPageno).
fn ptrmap_page(n: u32, usable: usize, page_size: usize) -> u32 {
    if n < 2 {
        return 0;
    }
    let per = (usable / 5) as u32 + 1;
    let mut p = (n - 2) / per * per + 2;
    if p == lock_page(page_size) {
        p += 1;
    }
    p
}

/// Whether page `n` is a pointer-map page.
pub(crate) fn is_ptrmap(n: u32, usable: usize, page_size: usize) -> bool {
    n >= 2 && ptrmap_page(n, usable, page_size) == n
}

/// What each page is, and the page pointing to it.
pub(crate) type Map = HashMap<u32, (u8, u32)>;

fn walk_tree(pager: &Pager, usable: usize, root: u32, out: &mut Map) -> Result<()> {
    out.insert(root, (ROOT, 0));
    let mut stack = vec![root];
    let limit = pager.page_count() as usize * 4 + 16;
    let mut steps = 0;
    while let Some(pg) = stack.pop() {
        steps += 1;
        if steps > limit {
            return Err(corrupt("a B-tree loops"));
        }
        let p = pager.page(pg)?;
        let hdr = if pg == 1 { 100 } else { 0 };
        let kind = *p.get(hdr).ok_or_else(|| corrupt("a page is cut short"))?;
        let (interior, index) = match kind {
            13 => (false, false),
            5 => (true, false),
            10 => (false, true),
            2 => (true, true),
            _ => return Err(corrupt(format!("page {pg} has type {kind}"))),
        };
        let n = be16(&p, hdr + 3)?;
        let hsize = if interior { 12 } else { 8 };
        if interior {
            let right = be32(&p, hdr + 8)?;
            out.insert(right, (BTREE, pg));
            stack.push(right);
        }
        for i in 0..n {
            let at0 = hdr + hsize + 2 * i;
            let mut at = be16(&p, at0)?;
            if interior {
                let child = be32(&p, at)?;
                out.insert(child, (BTREE, pg));
                stack.push(child);
                at += 4;
                if !index {
                    continue;
                }
            }
            let (size, k) = varint::read(p.get(at..).unwrap_or(&[])).ok_or_else(|| corrupt("a cell is cut short"))?;
            at += k;
            if !index {
                let (_, k2) = varint::read(p.get(at..).unwrap_or(&[])).ok_or_else(|| corrupt("a cell is cut short"))?;
                at += k2;
            }
            let size = size as usize;
            let local = local_size(size, usable, !interior && !index);
            if local < size {
                let mut ov = be32(&p, at + local)?;
                out.insert(ov, (OVERFLOW1, pg));
                let mut hops = 0;
                loop {
                    hops += 1;
                    if hops > limit {
                        return Err(corrupt("an overflow chain loops"));
                    }
                    let next = be32(&pager.page(ov)?, 0)?;
                    if next == 0 {
                        break;
                    }
                    out.insert(next, (OVERFLOW2, ov));
                    ov = next;
                }
            }
        }
    }
    Ok(())
}

/// The freelist's pages: each trunk and its leaves.
fn freelist(pager: &Pager) -> Result<Vec<u32>> {
    let p1 = pager.page(1)?;
    let mut trunk = be32(&p1, 32)?;
    let mut out = Vec::new();
    let mut hops = 0;
    while trunk != 0 {
        hops += 1;
        if hops > pager.page_count() {
            return Err(corrupt("the freelist loops"));
        }
        out.push(trunk);
        let t = pager.page(trunk)?;
        let n = be32(&t, 4)? as usize;
        for i in 0..n {
            out.push(be32(&t, 8 + 4 * i)?);
        }
        trunk = be32(&t, 0)?;
    }
    Ok(out)
}

/// The roots of every table and index, from sqlite_schema.
fn roots(pager: &Pager, usable: usize) -> Result<Vec<u32>> {
    let mut out = Vec::new();
    for e in Scan::new(pager, usable, 1, false) {
        let e = e?;
        let v = record::decode(&e.payload, crate::file::header::TextEncoding::Utf8)?;
        if let Some(crate::value::Value::Integer(r)) = v.get(3) {
            if *r > 0 {
                out.push(*r as u32);
            }
        }
    }
    Ok(out)
}

/// Every page's owner, worked out from the file as it is in this transaction.
pub(crate) fn map(pager: &Pager, usable: usize) -> Result<Map> {
    let mut m = Map::new();
    walk_tree(pager, usable, 1, &mut m)?;
    for r in roots(pager, usable)? {
        walk_tree(pager, usable, r, &mut m)?;
    }
    for f in freelist(pager)? {
        m.insert(f, (FREE, 0));
    }
    Ok(m)
}

/// The pointer-map pages written from `m` (only those that change).
pub(crate) fn write_ptrmap(pager: &Pager, usable: usize, m: &Map) -> Result<()> {
    let ps = pager.page_size();
    let count = pager.page_count();
    let per = (usable / 5) as u32;
    let mut p = 2;
    while p <= count {
        let pm = ptrmap_page(p, usable, ps);
        if pm != p {
            p += 1;
            continue;
        }
        let mut b = vec![0u8; ps];
        for n in pm + 1..=(pm + per).min(count) {
            if ptrmap_page(n, usable, ps) != pm {
                continue;
            }
            if let Some(&(t, parent)) = m.get(&n) {
                let off = 5 * (n - pm - 1) as usize;
                b[off] = t;
                set32(&mut b, off + 1, parent);
            }
        }
        if *pager.page(pm)? != b[..] {
            pager.put(pm, b);
        }
        p = pm + per + 1;
    }
    Ok(())
}

/// Moves page `from` to the free page `to`, and fixes what pointed to it.
fn move_page(pager: &Pager, usable: usize, m: &mut Map, from: u32, to: u32) -> Result<()> {
    let (t, parent) = *m.get(&from).ok_or_else(|| corrupt(format!("page {from} belongs to nothing")))?;
    if t == ROOT {
        return Err(corrupt("a root page can't be moved"));
    }
    pager.put(to, pager.page(from)?.to_vec());
    let point = |b: &mut Vec<u8>| -> Result<bool> {
        match t {
            OVERFLOW2 => {
                if be32(b, 0)? == from {
                    set32(b, 0, to);
                    return Ok(true);
                }
                Ok(false)
            }
            _ => {
                // A B-tree page: a child pointer, its right pointer, or a cell's overflow pointer.
                let hdr = if parent == 1 { 100 } else { 0 };
                let kind = *b.get(hdr).ok_or_else(|| corrupt("a page is cut short"))?;
                let interior = kind == 2 || kind == 5;
                let index = kind == 2 || kind == 10;
                let n = be16(b, hdr + 3)?;
                let hsize = if interior { 12 } else { 8 };
                if t == BTREE && interior && be32(b, hdr + 8)? == from {
                    set32(b, hdr + 8, to);
                    return Ok(true);
                }
                for i in 0..n {
                    let at0 = hdr + hsize + 2 * i;
                    let mut at = be16(b, at0)?;
                    if interior {
                        if t == BTREE && be32(b, at)? == from {
                            set32(b, at, to);
                            return Ok(true);
                        }
                        at += 4;
                        if !index {
                            continue;
                        }
                    }
                    if t != OVERFLOW1 {
                        continue;
                    }
                    let (size, k) = varint::read(b.get(at..).unwrap_or(&[])).ok_or_else(|| corrupt("a cell is cut short"))?;
                    at += k;
                    if !index {
                        let (_, k2) = varint::read(b.get(at..).unwrap_or(&[])).ok_or_else(|| corrupt("a cell is cut short"))?;
                        at += k2;
                    }
                    let size = size as usize;
                    let local = local_size(size, usable, !interior && !index);
                    if local < size && be32(b, at + local)? == from {
                        set32(b, at + local, to);
                        return Ok(true);
                    }
                }
                Ok(false)
            }
        }
    };
    let mut pb = pager.page(parent)?.to_vec();
    if !point(&mut pb)? {
        return Err(corrupt(format!("page {parent} doesn't point to page {from}, as the pointer map says")));
    }
    pager.put(parent, pb);
    m.remove(&from);
    m.insert(to, (t, parent));
    for v in m.values_mut() {
        if v.1 == from && v.0 != FREE {
            v.1 = to;
        }
    }
    m.insert(from, (FREE, 0));
    Ok(())
}

/// The freelist written again holding exactly `free`.
fn rebuild_freelist(pager: &Pager, usable: usize, free: &BTreeSet<u32>) -> Result<()> {
    let ps = pager.page_size();
    let per = usable / 4 - 8;
    let pages: Vec<u32> = free.iter().copied().collect();
    let mut first = 0u32;
    // Trunks from the last chunk back, so each points to the next.
    for chunk in pages.chunks(per + 1).rev() {
        let mut b = vec![0u8; ps];
        set32(&mut b, 0, first);
        set32(&mut b, 4, (chunk.len() - 1) as u32);
        for (i, &leaf) in chunk[1..].iter().enumerate() {
            set32(&mut b, 8 + 4 * i, leaf);
        }
        pager.put(chunk[0], b);
        first = chunk[0];
    }
    let mut h = pager.page(1)?.to_vec();
    set32(&mut h, 32, first);
    set32(&mut h, 36, pages.len() as u32);
    pager.put(1, h);
    Ok(())
}

/// Packs the file: the last page moved into a free one until the last page is free, which is
/// then cut off; at most `limit` pages given back (None: all). Gives the map as it ends.
pub(crate) fn pack(pager: &Pager, usable: usize, limit: Option<usize>) -> Result<Map> {
    let ps = pager.page_size();
    let lock = lock_page(ps);
    let mut m = map(pager, usable)?;
    let mut free: BTreeSet<u32> = m.iter().filter(|(_, v)| v.0 == FREE).map(|(&k, _)| k).collect();
    if free.is_empty() {
        return Ok(m);
    }
    let mut given = 0;
    loop {
        // Pointer-map and lock pages at the end go when nothing after them needs them.
        let mut last = pager.page_count();
        while last > 1 && (is_ptrmap(last, usable, ps) || last == lock) {
            last -= 1;
        }
        if last < pager.page_count() {
            pager.set_page_count(last);
        }
        if free.is_empty() || limit.is_some_and(|l| given >= l) || last <= 1 {
            break;
        }
        if free.remove(&last) {
            m.remove(&last);
            pager.set_page_count(last - 1);
            given += 1;
            continue;
        }
        let Some(&(t, _)) = m.get(&last) else { break };
        let Some(&to) = free.iter().next().filter(|&&f| f < last) else { break };
        if t == ROOT {
            break;
        }
        move_page(pager, usable, &mut m, last, to)?;
        free.remove(&to);
        free.insert(last);
    }
    rebuild_freelist(pager, usable, &free)?;
    for &f in &free {
        m.insert(f, (FREE, 0));
    }
    Ok(m)
}

/// A page for a new table's or index's root: the one after the last root (skipping pointer-map
/// and lock pages), what is there moved elsewhere first, as SQLite places roots in auto-vacuum
/// files. The header's largest root is updated.
pub(crate) fn alloc_root(pager: &Pager, usable: usize) -> Result<u32> {
    let ps = pager.page_size();
    let lock = lock_page(ps);
    let largest = be32(&pager.page(1)?, 52)?;
    // The largest root is a page of the file; past its end, the header is damaged (and going on
    // would grow the file to reach it).
    if largest > pager.page_count() {
        return Err(crate::error::corrupt(format!("the header's largest root page ({largest}) is past the end of the file")));
    }
    let mut target = largest + 1;
    while is_ptrmap(target, usable, ps) || target == lock {
        target += 1;
    }
    while pager.page_count() < target {
        pager.append();
    }
    let mut m = map(pager, usable)?;
    match m.get(&target).copied() {
        None => {}
        Some((FREE, _)) => {
            let mut free: BTreeSet<u32> = m.iter().filter(|(_, v)| v.0 == FREE).map(|(&k, _)| k).collect();
            free.remove(&target);
            rebuild_freelist(pager, usable, &free)?;
        }
        Some(_) => {
            // In use: moved to a page of its own (a free one, or one more at the end).
            let free: BTreeSet<u32> = m.iter().filter(|(&k, v)| v.0 == FREE && k != target).map(|(&k, _)| k).collect();
            let to = match free.first() {
                Some(&f) => {
                    let mut rest = free.clone();
                    rest.remove(&f);
                    rebuild_freelist(pager, usable, &rest)?;
                    f
                }
                None => pager.append(),
            };
            move_page(pager, usable, &mut m, target, to)?;
            m.remove(&target);
        }
    }
    pager.put(target, vec![0; ps]);
    let mut h = pager.page(1)?.to_vec();
    set32(&mut h, 52, target);
    pager.put(1, h);
    Ok(target)
}

/// After root `r` was freed (DROP): the last root moved into its place (when it isn't the last
/// itself) and the header's largest root lowered, as SQLite keeps the roots together. Gives the
/// move made (from, to): sqlite_schema's row for that root must name the new page.
pub(crate) fn drop_root(pager: &Pager, usable: usize, r: u32) -> Result<Option<(u32, u32)>> {
    let ps = pager.page_size();
    let lock = lock_page(ps);
    let mut largest = be32(&pager.page(1)?, 52)?;
    if r > largest || largest <= 1 {
        return Ok(None);
    }
    let mut moved = None;
    if r < largest {
        let m = map(pager, usable)?;
        let mut free: BTreeSet<u32> = m.iter().filter(|(_, v)| v.0 == FREE).map(|(&k, _)| k).collect();
        // `r` was freed with its table; the last root takes its place, and its own page is free.
        free.remove(&r);
        pager.put(r, pager.page(largest)?.to_vec());
        free.insert(largest);
        rebuild_freelist(pager, usable, &free)?;
        moved = Some((largest, r));
    }
    largest -= 1;
    while largest > 1 && (largest == lock || is_ptrmap(largest, usable, ps)) {
        largest -= 1;
    }
    let mut h = pager.page(1)?.to_vec();
    set32(&mut h, 52, largest.max(1));
    pager.put(1, h);
    Ok(moved)
}
