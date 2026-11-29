//! Sorting more rows than memory allows: rows are held up to a budget (`temp_memory`), then
//! sorted and written to a temporary file as a run; at the end the runs are merged. Memory then
//! follows the budget, not the number of rows.
//!
//! The temporary files are not encrypted yet; that comes with encryption (stage 4.5).

use std::cmp::Ordering;
use std::collections::BinaryHeap;
use std::fs::File;
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::PathBuf;

use crate::error::Result;
use crate::value::Value;

type Item = (Vec<Value>, Vec<Value>);

pub(crate) struct Sorter<'a> {
    cmp: &'a dyn Fn(&[Value], &[Value]) -> Ordering,
    buf: Vec<Item>,
    bytes: usize,
    budget: usize,
    runs: Vec<Run>,
}

struct Run {
    path: PathBuf,
}

impl Drop for Run {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

/// What a value costs in memory: its 32-byte slot, and for text and blobs their bytes plus the
/// allocator's overhead (measured: the first estimate let a 64 MB budget reach about 110 MB).
fn size(v: &Value) -> usize {
    32 + match v {
        Value::Text(s) => s.capacity() + 32,
        Value::Blob(b) => b.capacity() + 32,
        _ => 0,
    }
}

fn write_value(w: &mut impl Write, v: &Value) -> std::io::Result<()> {
    match v {
        Value::Null => w.write_all(&[0]),
        Value::Integer(i) => {
            w.write_all(&[1])?;
            w.write_all(&i.to_le_bytes())
        }
        Value::Real(r) => {
            w.write_all(&[2])?;
            w.write_all(&r.to_bits().to_le_bytes())
        }
        Value::Text(s) => {
            w.write_all(&[3])?;
            w.write_all(&(s.len() as u64).to_le_bytes())?;
            w.write_all(s.as_bytes())
        }
        Value::Blob(b) => {
            w.write_all(&[4])?;
            w.write_all(&(b.len() as u64).to_le_bytes())?;
            w.write_all(b)
        }
    }
}

fn read_u64(r: &mut impl Read) -> std::io::Result<u64> {
    let mut b = [0u8; 8];
    r.read_exact(&mut b)?;
    Ok(u64::from_le_bytes(b))
}

fn read_value(r: &mut impl Read) -> std::io::Result<Value> {
    let mut tag = [0u8; 1];
    r.read_exact(&mut tag)?;
    Ok(match tag[0] {
        0 => Value::Null,
        1 => Value::Integer(read_u64(r)? as i64),
        2 => Value::Real(f64::from_bits(read_u64(r)?)),
        3 | 4 => {
            let n = read_u64(r)? as usize;
            let mut b = vec![0u8; n];
            r.read_exact(&mut b)?;
            if tag[0] == 3 {
                Value::Text(String::from_utf8(b).map_err(|_| std::io::Error::other("a sort run is damaged"))?)
            } else {
                Value::Blob(b)
            }
        }
        _ => return Err(std::io::Error::other("a sort run is damaged")),
    })
}

fn read_item(r: &mut impl Read) -> std::io::Result<Option<Item>> {
    let mut nk = [0u8; 4];
    match r.read_exact(&mut nk) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(e) => return Err(e),
    }
    let mut nv = [0u8; 4];
    r.read_exact(&mut nv)?;
    let keys = (0..u32::from_le_bytes(nk)).map(|_| read_value(r)).collect::<std::io::Result<Vec<_>>>()?;
    let vals = (0..u32::from_le_bytes(nv)).map(|_| read_value(r)).collect::<std::io::Result<Vec<_>>>()?;
    Ok(Some((keys, vals)))
}

/// The next item of each run, for the merge: the smallest first, and among equals the earlier
/// run first (rows keep their arrival order, as an in-memory stable sort would).
struct Head<'c> {
    item: Item,
    run: usize,
    cmp: &'c dyn Fn(&[Value], &[Value]) -> Ordering,
}

impl Ord for Head<'_> {
    fn cmp(&self, o: &Head) -> Ordering {
        // BinaryHeap is a max-heap: reverse.
        (self.cmp)(&o.item.0, &self.item.0).then(o.run.cmp(&self.run))
    }
}

impl PartialOrd for Head<'_> {
    fn partial_cmp(&self, o: &Head) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}

impl PartialEq for Head<'_> {
    fn eq(&self, o: &Head) -> bool {
        self.cmp(o) == Ordering::Equal
    }
}

impl Eq for Head<'_> {}

impl<'a> Sorter<'a> {
    pub(crate) fn new(budget: usize, cmp: &'a dyn Fn(&[Value], &[Value]) -> Ordering) -> Sorter<'a> {
        Sorter { cmp, buf: Vec::new(), bytes: 0, budget: budget.max(1 << 16), runs: Vec::new() }
    }

    pub(crate) fn push(&mut self, keys: Vec<Value>, vals: Vec<Value>) -> Result<()> {
        // Two vectors per row, with their headers and allocations.
        self.bytes += 112 + keys.iter().chain(&vals).map(size).sum::<usize>();
        self.buf.push((keys, vals));
        if self.bytes > self.budget {
            self.spill()?;
        }
        Ok(())
    }

    fn sort_buf(&mut self) {
        let cmp = self.cmp;
        self.buf.sort_by(|a, b| cmp(&a.0, &b.0));
    }

    fn spill(&mut self) -> Result<()> {
        self.sort_buf();
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("phai-sort-{}-{n}.tmp", std::process::id()));
        let run = Run { path };
        let mut w = BufWriter::new(File::create(&run.path)?);
        for (k, v) in self.buf.drain(..) {
            w.write_all(&(k.len() as u32).to_le_bytes())?;
            w.write_all(&(v.len() as u32).to_le_bytes())?;
            for x in k.iter().chain(&v) {
                write_value(&mut w, x)?;
            }
        }
        w.flush()?;
        self.runs.push(run);
        self.bytes = 0;
        Ok(())
    }

    /// Hands every row out in order until `f` returns false.
    pub(crate) fn finish(mut self, f: &mut dyn FnMut(Vec<Value>) -> Result<bool>) -> Result<()> {
        crate::counters::add(&crate::counters::SORTS, 1);
        crate::counters::add(&crate::counters::TMP_TABLES, 1);
        if self.runs.is_empty() {
            crate::counters::add(&crate::counters::SORT_ROWS, self.buf.len() as u64);
            self.sort_buf();
            for (_, v) in self.buf.drain(..) {
                if !f(v)? {
                    break;
                }
            }
            return Ok(());
        }
        if !self.buf.is_empty() {
            self.spill()?;
        }
        crate::counters::add(&crate::counters::SORT_MERGES, 1);
        crate::counters::add(&crate::counters::TMP_DISK_TABLES, 1);
        let mut readers = self.runs.iter().map(|r| File::open(&r.path).map(BufReader::new)).collect::<std::io::Result<Vec<_>>>()?;
        let mut heap = BinaryHeap::new();
        for (i, r) in readers.iter_mut().enumerate() {
            if let Some(item) = read_item(r)? {
                heap.push(Head { item, run: i, cmp: self.cmp });
            }
        }
        while let Some(Head { item, run, .. }) = heap.pop() {
            if !f(item.1)? {
                break;
            }
            if let Some(next) = read_item(&mut readers[run])? {
                heap.push(Head { item: next, run, cmp: self.cmp });
            }
        }
        Ok(())
    }

    #[allow(dead_code)]
    pub(crate) fn spilled(&self) -> usize {
        self.runs.len()
    }
}

/// Rows kept in the order they come, past a budget in a temporary file (an UPDATE's or DELETE's
/// rows, all picked before any is changed, as SQLite keeps them in an ephemeral table). With
/// `to_disk` false (an encrypted database: its rows must not reach a plain file) they all stay in
/// memory.
pub(crate) struct RowList {
    /// The rows in memory one after another, and each one's length.
    flat: Vec<Value>,
    lens: Vec<u32>,
    bytes: usize,
    budget: usize,
    to_disk: bool,
    file: Option<(Run, BufWriter<File>)>,
    on_disk: usize,
}

impl RowList {
    pub(crate) fn new(budget: usize, to_disk: bool) -> RowList {
        crate::counters::add(&crate::counters::TMP_TABLES, 1);
        RowList { flat: Vec::new(), lens: Vec::new(), bytes: 0, budget: budget.max(1 << 16), to_disk, file: None, on_disk: 0 }
    }

    /// `push` of a row lent (its values copied in).
    pub(crate) fn push_slice(&mut self, row: &[Value]) -> Result<()> {
        self.bytes += 8 + row.iter().map(size).sum::<usize>();
        self.lens.push(row.len() as u32);
        self.flat.extend_from_slice(row);
        self.after_push()
    }

    fn after_push(&mut self) -> Result<()> {
        if self.to_disk && self.bytes > self.budget {
            if self.file.is_none() {
                crate::counters::add(&crate::counters::TMP_DISK_TABLES, 1);
                static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
                let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let run = Run { path: std::env::temp_dir().join(format!("phai-rows-{}-{n}.tmp", std::process::id())) };
                let w = BufWriter::new(File::create(&run.path)?);
                self.file = Some((run, w));
            }
            let (_, w) = self.file.as_mut().expect("made");
            let mut at = 0;
            for &n in &self.lens {
                w.write_all(&n.to_le_bytes())?;
                for v in &self.flat[at..at + n as usize] {
                    write_value(w, v)?;
                }
                at += n as usize;
                self.on_disk += 1;
            }
            self.flat.clear();
            self.lens.clear();
            self.bytes = 0;
        }
        Ok(())
    }

    /// The rows, in the order they were pushed.
    pub(crate) fn into_rows(self) -> Result<RowIter> {
        let file = match self.file {
            Some((run, mut w)) => {
                w.flush()?;
                drop(w);
                let r = BufReader::new(File::open(&run.path)?);
                Some((run, r))
            }
            None => None,
        };
        Ok(RowIter { file, on_disk: self.on_disk, flat: self.flat.into_iter(), lens: self.lens.into_iter() })
    }
}

pub(crate) struct RowIter {
    file: Option<(Run, BufReader<File>)>,
    on_disk: usize,
    flat: std::vec::IntoIter<Value>,
    lens: std::vec::IntoIter<u32>,
}

impl RowIter {
    /// The next row moved into `row` (its room used again): false when there are no more.
    pub(crate) fn next_into(&mut self, row: &mut Vec<Value>) -> Result<bool> {
        row.clear();
        if self.on_disk > 0 {
            self.on_disk -= 1;
            let (_, r) = self.file.as_mut().expect("rows on disk");
            let mut n = [0u8; 4];
            r.read_exact(&mut n)?;
            for _ in 0..u32::from_le_bytes(n) {
                row.push(read_value(r)?);
            }
            return Ok(true);
        }
        self.file = None;
        let Some(n) = self.lens.next() else { return Ok(false) };
        row.extend(self.flat.by_ref().take(n as usize));
        Ok(true)
    }
}

impl Iterator for RowIter {
    type Item = Result<Vec<Value>>;

    fn next(&mut self) -> Option<Result<Vec<Value>>> {
        let mut row = Vec::new();
        match self.next_into(&mut row) {
            Ok(true) => Some(Ok(row)),
            Ok(false) => None,
            Err(e) => Some(Err(e)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_keep_their_order_through_the_file() {
        let mut l = RowList::new(0, true);
        for i in 0..10_000 {
            l.push_slice(&[Value::Integer(i), Value::Text(format!("แถว {i}"))]).unwrap();
        }
        assert!(l.on_disk > 0);
        let got: Vec<i64> = l.into_rows().unwrap().map(|r| match r.unwrap()[0] { Value::Integer(i) => i, _ => -1 }).collect();
        assert_eq!(got, (0..10_000).collect::<Vec<_>>());
    }
}
