//! ANALYZE as SQLite 3.54.1 does it when built with SQLITE_ENABLE_STAT4 (analyze.c), so the
//! file gets the same sqlite_stat1 and sqlite_stat4 rows: each index scanned in its order, the
//! stat1 line from its distinct counts, up to 24 samples kept for stat4 by SQLite's choice
//! (periodic samples, and the best ones for each prefix by how often they repeat, ties broken by
//! its pseudo-random hash). PRAGMA analysis_limit (a partial scan, no samples) and PRAGMA
//! optimize (pragma.c) are here too.
//!
//! The tables are visited in the order SQLite's schema hash keeps them (hash.c), which decides
//! the rowids of the rows written: `TblHash` follows that hash as the connection changes the
//! schema, and is built again (as SQLite reads the schema again) after ALTER TABLE, a rollback
//! of a transaction that changed the schema, or another connection's change.

use super::*;

// ------------------------------------------------------------ the schema's table hash

/// SQLite's Hash of a schema's tables (hash.c): its elements in one list, grouped by bucket once
/// there are buckets, each new one put at the head of its bucket's group (at the head of the
/// list without buckets). Its list order is the order ANALYZE and PRAGMA optimize visit tables.
#[derive(Clone)]
pub(crate) struct TblHash {
    elems: Vec<Option<HElem>>,
    first: Option<usize>,
    count: u32,
    /// The buckets: how many elements, and the first of them in the list.
    ht: Vec<(u32, Option<usize>)>,
}

#[derive(Clone)]
struct HElem {
    name: String,
    h: u32,
    prev: Option<usize>,
    next: Option<usize>,
}

/// hash.c's strHash: case left out (0xdf), Knuth's multiplier.
fn str_hash(z: &str) -> u32 {
    let mut h: u32 = 0;
    for b in z.bytes() {
        h = h.wrapping_add(u32::from(b & 0xdf)).wrapping_mul(0x9e37_79b1);
    }
    h
}

impl TblHash {
    fn new() -> TblHash {
        TblHash { elems: Vec::new(), first: None, count: 0, ht: Vec::new() }
    }

    fn el(&self, i: usize) -> &HElem {
        self.elems[i].as_ref().expect("a live element")
    }

    fn el_mut(&mut self, i: usize) -> &mut HElem {
        self.elems[i].as_mut().expect("a live element")
    }

    fn find(&self, name: &str) -> Option<usize> {
        self.elems.iter().position(|e| e.as_ref().is_some_and(|e| e.name.eq_ignore_ascii_case(name)))
    }

    /// insertElement.
    fn link(&mut self, bucket: Option<usize>, new: usize) {
        let head = match bucket {
            Some(b) => {
                let (n, chain) = self.ht[b];
                self.ht[b] = (n + 1, Some(new));
                if n > 0 {
                    chain
                } else {
                    None
                }
            }
            None => None,
        };
        match head {
            Some(hd) => {
                let hp = self.el(hd).prev;
                {
                    let e = self.el_mut(new);
                    e.next = Some(hd);
                    e.prev = hp;
                }
                match hp {
                    Some(p) => self.el_mut(p).next = Some(new),
                    None => self.first = Some(new),
                }
                self.el_mut(hd).prev = Some(new);
            }
            None => {
                let f = self.first;
                {
                    let e = self.el_mut(new);
                    e.next = f;
                    e.prev = None;
                }
                if let Some(f) = f {
                    self.el_mut(f).prev = Some(new);
                }
                self.first = Some(new);
            }
        }
    }

    fn order(&self) -> Vec<usize> {
        let mut v = Vec::new();
        let mut at = self.first;
        while let Some(i) = at {
            v.push(i);
            at = self.el(i).next;
        }
        v
    }

    /// rehash: no more than SQLITE_MALLOC_SOFT_LIMIT (1024 bytes) of 16-byte buckets.
    fn rehash(&mut self, new_size: usize) {
        let new_size = new_size.min(64);
        if new_size == self.ht.len() {
            return;
        }
        let order = self.order();
        self.ht = vec![(0, None); new_size];
        self.first = None;
        for i in order {
            let b = self.el(i).h as usize % new_size;
            self.link(Some(b), i);
        }
    }

    /// sqlite3HashInsert of a new name (an old one keeps its place).
    pub(crate) fn insert(&mut self, name: &str) {
        if let Some(i) = self.find(name) {
            self.el_mut(i).name = name.to_string();
            return;
        }
        let h = str_hash(name);
        let i = self.elems.len();
        self.elems.push(Some(HElem { name: name.to_string(), h, prev: None, next: None }));
        self.count += 1;
        if self.count >= 5 && self.count as usize > 2 * self.ht.len() {
            self.rehash(self.count as usize * 3);
        }
        let b = if self.ht.is_empty() { None } else { Some(h as usize % self.ht.len()) };
        self.link(b, i);
    }

    /// sqlite3HashInsert with no data: removeElement.
    pub(crate) fn remove(&mut self, name: &str) {
        let Some(i) = self.find(name) else { return };
        let (prev, next, h) = {
            let e = self.el(i);
            (e.prev, e.next, e.h)
        };
        match prev {
            Some(p) => self.el_mut(p).next = next,
            None => self.first = next,
        }
        if let Some(n) = next {
            self.el_mut(n).prev = prev;
        }
        if !self.ht.is_empty() {
            let b = h as usize % self.ht.len();
            if self.ht[b].1 == Some(i) {
                self.ht[b].1 = next;
            }
            self.ht[b].0 -= 1;
        }
        self.elems[i] = None;
        self.count -= 1;
        if self.count == 0 {
            *self = TblHash::new();
        }
    }

    pub(crate) fn names(&self) -> Vec<String> {
        self.order().into_iter().map(|i| self.el(i).name.clone()).collect()
    }
}

/// sqlite3LogEst: about 10 times the base-2 logarithm.
pub(crate) fn log_est(mut x: u64) -> i32 {
    const A: [i32; 8] = [0, 2, 3, 5, 6, 7, 8, 9];
    let mut y: i32 = 40;
    if x < 8 {
        if x < 2 {
            return 0;
        }
        while x < 8 {
            y -= 10;
            x <<= 1;
        }
    } else {
        while x > 255 {
            y += 40;
            x >>= 4;
        }
        while x > 15 {
            y += 10;
            x >>= 1;
        }
    }
    A[(x & 7) as usize] + y - 10
}

impl<'d> W<'d> {
    /// The schema's hash as SQLite has it in this connection, built from the schema when it is
    /// not kept (sqlite3InitOne: sqlite_master, then the tables and views in rowid order).
    /// Each database has its own (the TEMP one's begins with sqlite_temp_master).
    pub(crate) fn tbl_hash(&self) -> Result<TblHash> {
        let db = self.target();
        if let Some(h) = db.tbl_hash.borrow().as_ref() {
            return Ok(h.clone());
        }
        let mut h = TblHash::new();
        h.insert(if db.slot() == 1 { "sqlite_temp_master" } else { "sqlite_master" });
        for (_, v) in self.schema_rows()? {
            if matches!(v.first(), Some(Value::Text(k)) if k == "table" || k == "view") {
                if let Some(Value::Text(n)) = v.get(1) {
                    h.insert(n);
                }
            }
        }
        *db.tbl_hash.borrow_mut() = Some(h.clone());
        Ok(h)
    }

    /// A table or view made: into the hash (if it is kept; else it is read with the rest).
    pub(super) fn tbl_created(&self, name: &str) {
        if let Some(h) = self.target().tbl_hash.borrow_mut().as_mut() {
            h.insert(name);
        }
    }

    /// A table or view dropped (the hash read before the drop by `tbl_hash`).
    pub(super) fn tbl_dropped(&self, name: &str) {
        if let Some(h) = self.target().tbl_hash.borrow_mut().as_mut() {
            h.remove(name);
        }
    }

    // ------------------------------------------------------------ ANALYZE

    /// ANALYZE, ANALYZE schema, ANALYZE [schema.]table-or-index (sqlite3Analyze).
    pub(super) fn analyze(&self, schema: Option<&str>, name: Option<&str>) -> Result<usize> {
        let (changes, total) = (self.db.changes.get(), self.db.total_changes.get());
        let r = self.analyze_inner(schema, name);
        self.db.changes.set(changes);
        self.db.total_changes.set(total);
        self.db.stat1_stale.set(false);
        r.map(|()| 0)
    }

    fn analyze_inner(&self, schema: Option<&str>, name: Option<&str>) -> Result<()> {
        // An attached database's statistics: its own tables' order and sqlite_stat1, and with no
        // name every database at once (one file a transaction until phase 3): a later stage,
        // refused before anything is written, never main's alone in their place.
        if self.db.has_attached() {
            let later = |what: &str| Err(Error::Unsupported(format!("ANALYZE of {what} (a later stage: docs/attach.md)")));
            let attached = |s: &str| self.db.slot_named(s).is_some_and(|k| k >= 2);
            if schema.is_some_and(attached) || (schema.is_none() && name.is_some_and(|n| attached(n) && self.db.table_rc(n).is_none())) {
                return later("an attached database");
            }
            if schema.is_none() && name.is_none() {
                return later("every database while files are attached (ANALYZE main does main's)");
            }
            if schema.is_none() && name.is_some_and(|n| self.db.table_rc(n).is_some_and(|t| t.db >= 2) || (self.db.cached_index(n).is_none() && self.db.attached_dbs().iter().any(|a| a.schema().indexes.iter().any(|i| i.name.eq_ignore_ascii_case(n))))) {
                return later("a table or index of an attached database");
            }
        }
        let main = |s: &str| s.eq_ignore_ascii_case("main");
        let temp = |s: &str| s.eq_ignore_ascii_case("temp");
        match (schema, name) {
            (None, None) => self.analyze_database(),
            (None, Some(n)) if main(n) => self.analyze_database(),
            (None, Some(n)) | (Some(_), Some(n)) if temp(n) && schema.is_none() || schema.is_some_and(temp) => {
                let _ = n;
                Err(Error::Unsupported("ANALYZE of the TEMP schema (a later stage)".into()))
            }
            (Some(s), _) if !main(s) => Err(sql_err(format!("unknown database {s}"))),
            (_, Some(n)) => {
                let s = self.db.schema();
                if let Some(ix) = s.indexes.iter().find(|i| i.name.eq_ignore_ascii_case(n)) {
                    let t = self.cached_table(&ix.table).ok_or_else(|| sql_err(format!("no such table: {}", ix.table)))?;
                    return self.analyze_table(&t, Some(&ix.name));
                }
                if let Some(t) = self.cached_table(n).filter(|t| !t.temp) {
                    return self.analyze_table(&t, None);
                }
                // A view: the statistics tables made and its rows (none) cleared, nothing scanned.
                if let Some(v) = s.views.iter().find(|v| v.name.eq_ignore_ascii_case(n)) {
                    return self.open_stat_tables(Some((&v.name, "tbl")));
                }
                Err(sql_err(match schema {
                    Some(sc) => format!("no such table: {sc}.{n}"),
                    None => format!("no such table: {n}"),
                }))
            }
            (Some(_), None) => self.analyze_database(),
        }
    }

    fn analyze_database(&self) -> Result<()> {
        let order = self.tbl_hash()?.names();
        self.open_stat_tables(None)?;
        for name in order {
            if let Some(t) = self.cached_table(&name).filter(|t| !t.temp) {
                self.analyze_one_table(&t, None)?;
            }
        }
        Ok(())
    }

    fn analyze_table(&self, t: &Table, only: Option<&str>) -> Result<()> {
        match only {
            Some(ix) => self.open_stat_tables(Some((ix, "idx")))?,
            None => self.open_stat_tables(Some((&t.name, "tbl")))?,
        }
        self.analyze_one_table(t, only)
    }

    /// openStatTable: sqlite_stat1 and sqlite_stat4 made when missing; when there, their rows
    /// for the table or index deleted (all of them for a whole database). sqlite_stat3 is
    /// cleared the same way when a file has one.
    fn open_stat_tables(&self, only: Option<(&str, &str)>) -> Result<()> {
        for (name, cols, make) in [("sqlite_stat1", "tbl,idx,stat", true), ("sqlite_stat4", "tbl,idx,neq,nlt,ndlt,sample", true), ("sqlite_stat3", "", false)] {
            match self.own_table(name) {
                None if make => {
                    let root = self.alloc_root()?;
                    self.tree(root, false).init_root(root)?;
                    self.insert_schema_row("table", name, name, root, Some(&format!("CREATE TABLE {name}({cols})")))?;
                    self.schema_changed()?;
                    self.tbl_created(name);
                }
                None => {}
                Some(t) => match only {
                    Some((key, col)) => {
                        let at = if col == "tbl" { 0 } else { 1 };
                        let mut gone = Vec::new();
                        for e in Scan::new(self.pager(), self.usable.get(), t.root, false) {
                            let e = e?;
                            let v = assemble(&t, e.rowid, record::decode(&e.payload, self.enc)?)?.values;
                            if matches!(v.get(at), Some(Value::Text(s)) if s == key) {
                                gone.push(e.rowid);
                            }
                        }
                        for rowid in gone {
                            self.delete_full(&t, &[], rowid)?;
                        }
                    }
                    None => self.tree(t.root, false).clear()?,
                },
            }
        }
        Ok(())
    }

    /// A row into a statistics table at the next rowid (OP_NewRowid).
    fn stat_row(&self, table: &str, vals: &[Value]) -> Result<()> {
        let t = self.own_table(table).ok_or_else(|| sql_err(format!("no such table: {table}")))?;
        let mut last = 0i64;
        for e in Scan::new(self.pager(), self.usable.get(), t.root, false) {
            last = last.max(e?.rowid);
        }
        self.tree(t.root, false).insert_row(last + 1, &self.encode(vals))?;
        Ok(())
    }

    /// analyzeOneTable: each index of the table (or the one named) in the table's list.
    fn analyze_one_table(&self, t: &Table, only: Option<&str>) -> Result<()> {
        if t.virtual_module.is_some() || t.name.to_ascii_lowercase().starts_with("sqlite_") {
            return Ok(());
        }
        let info = self.info(&t.name)?;
        let wr = if t.without_rowid { Some(self.wr(t)?) } else { None };
        // pTab->pIndex: the indexes as SQLite links them, the WITHOUT ROWID key among them.
        let mut list: Vec<Option<&Ix>> = info.ixs.iter().map(Some).collect();
        if wr.is_some() {
            list.insert(info.pk_at.min(list.len()), None);
        }
        let limit = self.db.analysis_limit.get();
        let mut need_table_count = true;
        for ix in list {
            let name = ix.map_or(t.name.as_str(), |x| x.name.as_str());
            if only.is_some_and(|o| !o.eq_ignore_ascii_case(name)) {
                continue;
            }
            let partial = ix.and_then(|x| x.computed.as_ref()).is_some_and(|c| c.partial);
            if !partial {
                need_table_count = false;
            }
            self.analyze_index(t, &info, wr.as_ref(), ix, name, partial, limit)?;
        }
        if only.is_none() && need_table_count {
            let n = Scan::new(self.pager(), self.usable.get(), t.root, t.without_rowid).count() as i64;
            if n > 0 {
                self.stat_row("sqlite_stat1", &[Value::Text(t.name.clone()), Value::Null, Value::Text(n.to_string())])?;
            }
        }
        Ok(())
    }

    /// One index's scan (the loop around stat_push), its stat1 row and its stat4 rows.
    #[allow(clippy::too_many_arguments)]
    fn analyze_index(&self, t: &Table, info: &Info, wr: Option<&Wr>, ix: Option<&Ix>, name: &str, partial: bool, limit: i32) -> Result<()> {
        let _ = info;
        // N, K, the columns compared for change and their collations.
        let (root, n_key, n_col, colls, descs, unique, uniq_not_null) = match (ix, wr) {
            (Some(x), _) => {
                let n_key = match &x.computed {
                    Some(_) => self.index_terms(&x.name)?.len(),
                    None => x.cols.len(),
                };
                let n_col = n_key + if wr.is_some() { x.tail.len() } else { 1 };
                let not_null = match &x.computed {
                    None => x.cols.iter().all(|&c| t.columns[c].not_null),
                    Some(_) => self.index_terms(&x.name)?.iter().all(|term| t.columns.iter().any(|c| c.not_null && c.name.eq_ignore_ascii_case(term))),
                };
                let mut colls = x.colls.clone();
                let mut descs = x.descs.clone();
                colls.resize(n_col, Coll::Binary);
                descs.resize(n_col, false);
                (x.root, n_key, n_col, colls, descs, x.unique, x.unique && not_null)
            }
            (None, Some(w)) => (t.root, w.pk.len(), w.pk.len(), w.colls.clone(), w.descs.clone(), true, true),
            (None, None) => return Ok(()),
        };
        let is_pk = ix.is_none();
        // nColTest: the key's columns less one for a UNIQUE NOT NULL index (its last column
        // always differs), all but the rowid otherwise; a WITHOUT ROWID key's all but its last.
        let n_col_test = if !is_pk && uniq_not_null { n_key.saturating_sub(1) } else { n_col.saturating_sub(1) };
        let single_unique = n_col_test == 1 && n_key == 1 && unique;
        let n_est = Scan::new(self.pager(), self.usable.get(), root, true).count() as u64;
        let mut acc = Accum::new(n_col, n_key, n_est, limit);
        let mut scan = Scan::new(self.pager(), self.usable.get(), root, true);
        let mut prev: Vec<Value> = vec![Value::Null; n_col_test];
        let mut chng = 0usize;
        let mut first = true;
        let mut empty = true;
        let pk_pos: Vec<usize> = match (wr, ix) {
            (Some(w), Some(x)) => w.pk.iter().map(|c| x.cols.iter().position(|k| k == c).unwrap_or_else(|| x.cols.len() + x.tail.iter().position(|k| k == c).unwrap_or(0))).collect(),
            (Some(w), None) => (0..w.pk.len()).collect(),
            _ => Vec::new(),
        };
        while let Some((_, payload)) = scan.next_payload()? {
            empty = false;
            let e = record::decode(payload, self.enc)?;
            let at = |i: usize| e.get(i).cloned().unwrap_or(Value::Null);
            if first {
                for (i, p) in prev.iter_mut().enumerate() {
                    *p = at(i);
                }
                chng = 0;
                first = false;
            } else if single_unique && !matches!(prev[0], Value::Null) {
                // A one-column UNIQUE index: past its NULLs every entry is new.
            } else {
                let mut changed = None;
                for i in 0..n_col_test {
                    let (x, y) = (at(i), &prev[i]);
                    let same = match (&x, y) {
                        (Value::Null, Value::Null) => true,
                        (Value::Null, _) | (_, Value::Null) => false,
                        _ => compare(&x, y, colls[i]) == Ordering::Equal,
                    };
                    if !same {
                        changed = Some(i);
                        break;
                    }
                }
                match changed {
                    Some(i) => {
                        chng = i;
                        for (j, p) in prev.iter_mut().enumerate().skip(i) {
                            *p = at(j);
                        }
                    }
                    None => chng = n_col_test,
                }
            }
            let rowid = if wr.is_some() {
                let key: Vec<Value> = pk_pos.iter().map(|&k| at(k)).collect();
                Value::Blob(record::encode(&key, self.enc, self.small_ints.get()))
            } else {
                at(n_col - 1)
            };
            if let Some(stop) = acc.push(chng, rowid) {
                if stop {
                    break;
                }
                // OP_SeekGT past the first column's value, then OP_Next.
                let key = prev.first().cloned().unwrap_or(Value::Null);
                let (c0, d0, enc) = (colls[0], descs[0], self.enc);
                scan.seek_index(&|p: &[u8]| {
                    let v = record::decode(p, enc)?;
                    let x = v.first().cloned().unwrap_or(Value::Null);
                    let mut o = compare(&x, &key, c0);
                    if d0 {
                        o = o.reverse();
                    }
                    Ok(if o == Ordering::Greater { Ordering::Greater } else { Ordering::Less })
                })?;
                if scan.next_payload()?.is_none() {
                    break;
                }
            }
        }
        if empty && !partial {
            return Ok(());
        }
        let stat1 = acc.stat1();
        self.stat_row("sqlite_stat1", &[Value::Text(t.name.clone()), Value::Text(name.to_string()), Value::Text(stat1.clone())])?;
        if limit != 0 || empty {
            return Ok(());
        }
        // stat4: each sample's row read again from the table and its index columns recorded.
        loop {
            let Some(rowid) = acc.sample_rowid() else { break };
            let (neq, nlt, ndlt) = acc.sample_counts();
            let row: Option<(Vec<Value>, i64)> = match (&rowid, wr) {
                (Value::Integer(id), None) => self.read_row(t, *id)?.map(|r| (r, *id)),
                (Value::Blob(b), Some(w)) => {
                    let key = record::decode(b, self.enc)?;
                    self.wr_find(t, w, &key)?.map(|r| (r, 0))
                }
                _ => None,
            };
            let Some((row, id)) = row else { continue };
            let realify = |v: Value, real: bool| match (v, real) {
                (Value::Integer(i), true) => Value::Real(i as f64),
                (v, _) => v,
            };
            let vals: Vec<Value> = match (ix, wr) {
                (Some(x), None) => {
                    let key = self.ix_key(x, &row, id)?.unwrap_or_default();
                    let mut v: Vec<Value> = key.into_iter().enumerate().map(|(i, v)| realify(v, x.reals.get(i).copied().unwrap_or(false))).collect();
                    v.push(Value::Integer(id));
                    v
                }
                (Some(x), Some(_)) => x.cols.iter().chain(&x.tail).map(|&c| realify(row[c].clone(), t.columns[c].affinity == Affinity::Real)).collect(),
                (None, Some(w)) => w.pk.iter().map(|&c| realify(row[c].clone(), t.columns[c].affinity == Affinity::Real)).collect(),
                (None, None) => Vec::new(),
            };
            let sample = record::encode(&vals, self.enc, self.small_ints.get());
            self.stat_row("sqlite_stat4", &[Value::Text(t.name.clone()), Value::Text(name.to_string()), Value::Text(neq), Value::Text(nlt), Value::Text(ndlt), Value::Blob(sample)])?;
        }
        Ok(())
    }

    /// The terms of an index on expressions (or a partial one), as written.
    fn index_terms(&self, name: &str) -> Result<Vec<String>> {
        let s = self.db.schema();
        let Some(sql) = s.indexes.iter().find(|i| i.name.eq_ignore_ascii_case(name)).and_then(|i| i.sql.clone()) else { return Ok(Vec::new()) };
        let (terms, _) = index_parts(&sql)?;
        Ok(terms.into_iter().map(|(text, _, _)| text.trim().trim_matches(|c| c == '"' || c == '`' || c == '[' || c == ']').to_string()).collect())
    }

    // ------------------------------------------------------------ PRAGMA optimize

    /// PRAGMA optimize[(MASK)] (pragma.c): the tables that may gain from ANALYZE analyzed again,
    /// with an analysis_limit of 2000 (0x10). What SQLite decides by its query planner having
    /// used a table's statistics in this connection (TF_MaybeReanalyze) can't be known here: a
    /// table whose choice hangs on it is refused.
    pub(super) fn optimize(&self, arg: Option<&str>) -> Result<Vec<String>> {
        let mask: u32 = match arg {
            Some(a) => atoi(a) as u32,
            None => 0xfffe,
        };
        if mask & 0x02 == 0 {
            return Ok(Vec::new());
        }
        let cur = self.db.analysis_limit.get();
        let mut limit: i32 = if mask & 0x10 == 0 || (cur > 0 && cur < 2000) { 0 } else { 2000 };
        if self.db.stat1_stale.get() {
            return Err(Error::Unsupported("PRAGMA optimize after sqlite_stat1 was changed by hand (SQLite goes by the statistics it read last)".into()));
        }
        // The statistics as SQLite loaded them (analysisLoader): which indexes have a stat1
        // row, and each table's row count as a LogEst (200 when none).
        let mut has_stat1: Vec<String> = Vec::new();
        let mut row_log: Vec<(String, i32)> = Vec::new();
        if let Some(st) = self.own_table("sqlite_stat1") {
            for e in Scan::new(self.pager(), self.usable.get(), st.root, false) {
                let e = e?;
                let v = assemble(&st, e.rowid, record::decode(&e.payload, self.enc)?)?.values;
                let (Some(Value::Text(tbl)), Some(stat)) = (v.first(), v.get(2)) else { continue };
                if matches!(stat, Value::Null) {
                    continue;
                }
                let Some(table) = self.cached_table(tbl) else { continue };
                let first: u64 = match stat {
                    Value::Text(s) => s.bytes().take_while(u8::is_ascii_digit).fold(0u64, |a, d| a.wrapping_mul(10).wrapping_add(u64::from(d - b'0'))),
                    Value::Integer(i) => *i as u64,
                    _ => 0,
                };
                let set_rows = |row_log: &mut Vec<(String, i32)>| {
                    row_log.retain(|(n, _)| !n.eq_ignore_ascii_case(&table.name));
                    row_log.push((table.name.clone(), log_est(first)));
                };
                match v.get(1) {
                    Some(Value::Text(idx)) => {
                        let s = self.db.schema();
                        let ix = if idx.eq_ignore_ascii_case(tbl) && table.without_rowid { Some((table.name.clone(), false)) } else { s.indexes.iter().find(|i| i.name.eq_ignore_ascii_case(idx)).map(|i| (i.name.clone(), i.partial)) };
                        if let Some((n, partial)) = ix {
                            has_stat1.push(n.to_ascii_lowercase());
                            if !partial {
                                set_rows(&mut row_log);
                            }
                        }
                    }
                    _ => set_rows(&mut row_log),
                }
            }
        }
        // The tables to look at, then the limit scaled to how many B-trees that is.
        let mut todo: Vec<(Table, i32)> = Vec::new();
        let mut n_btree = 0usize;
        for name in self.tbl_hash()?.names() {
            let Some(t) = self.cached_table(&name).filter(|t| !t.temp && t.virtual_module.is_none()) else { continue };
            if t.name.len() >= 7 && t.name[..7].eq_ignore_ascii_case("sqlite_") {
                continue;
            }
            let info = self.info(&t.name)?;
            let mut names: Vec<String> = info.ixs.iter().map(|x| x.name.to_ascii_lowercase()).collect();
            if t.without_rowid {
                names.push(t.name.to_ascii_lowercase());
            }
            let n_index = names.len();
            let mut threshold = row_log.iter().find(|(n, _)| n.eq_ignore_ascii_case(&t.name)).map_or(200, |(_, l)| *l);
            if names.iter().any(|n| !has_stat1.contains(n)) {
                threshold = -1;
            }
            let decided = mask & 0x10000 != 0 || (n_index > 0 && threshold < 0);
            if !decided {
                if n_index == 0 {
                    continue;
                }
                // Analyzed already: SQLite looks again only if its planner used the statistics;
                // a table whose size hasn't moved 10-fold is left alone either way.
                if !self.size_moved(&t, threshold)? {
                    continue;
                }
                return Err(Error::Unsupported(format!("PRAGMA optimize: whether table {} is analyzed again depends on SQLite's query planner having used its statistics in this connection", t.name)));
            }
            n_btree += n_index + 1;
            todo.push((t, threshold));
        }
        if limit > 0 && n_btree > 100 {
            limit = (100 * limit as usize / n_btree).max(100) as i32;
        }
        let mut out = Vec::new();
        for (t, threshold) in todo {
            let go = if threshold >= 0 { self.size_moved(&t, threshold)? } else { Scan::new(self.pager(), self.usable.get(), t.root, t.without_rowid).next().is_some() };
            if !go {
                continue;
            }
            let sql = format!("ANALYZE \"main\".\"{}\"", t.name.replace('"', "\"\""));
            if mask & 0x01 != 0 {
                out.push(sql);
                continue;
            }
            let saved = self.db.analysis_limit.get();
            if limit > 0 {
                self.db.analysis_limit.set(limit);
            }
            // OP_SqlExec: the ANALYZE as a statement of its own.
            let r = self.db.execute(&sql, &[]);
            self.db.analysis_limit.set(saved);
            self.db.stat1_stale.set(false);
            r?;
        }
        Ok(out)
    }

    /// OP_IfSizeBetween's test failed: the table's estimated size (sqlite3BtreeRowCountEst
    /// along its first leaf's path) is more than 10 times above or below `threshold`.
    fn size_moved(&self, t: &Table, threshold: i32) -> Result<bool> {
        let mut pg = t.root;
        let mut n: i64 = 1;
        let sz = loop {
            let page = self.pager().page(pg)?;
            let hdr = if pg == 1 { 100 } else { 0 };
            let kind = page.get(hdr).copied().unwrap_or(0);
            let cells = i64::from(u16::from_be_bytes([page.get(hdr + 3).copied().unwrap_or(0), page.get(hdr + 4).copied().unwrap_or(0)]));
            if matches!(kind, 10 | 13) {
                if cells == 0 && pg == t.root {
                    break -1;
                }
                break log_est((n * cells) as u64);
            }
            n *= cells;
            let at = usize::from(u16::from_be_bytes([page[hdr + 12], page[hdr + 13]]));
            pg = if cells > 0 { u32::from_be_bytes(page[at..at + 4].try_into().expect("4 bytes")) } else { u32::from_be_bytes(page[hdr + 8..hdr + 12].try_into().expect("4 bytes")) };
        };
        let lo = if threshold >= 33 { threshold - 33 } else { -1 };
        Ok(!(sz >= lo && sz <= threshold + 33))
    }
}

/// sqlite3Atoi as PRAGMA optimize reads its mask: a decimal or 0x number, with a sign.
fn atoi(s: &str) -> i64 {
    let s = s.trim();
    let (neg, s) = match s.strip_prefix('-') {
        Some(r) => (true, r),
        None => (false, s.strip_prefix('+').unwrap_or(s)),
    };
    let v = if let Some(h) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        i64::from_str_radix(&h.chars().take_while(char::is_ascii_hexdigit).collect::<String>(), 16).unwrap_or(0) as u32 as i32 as i64
    } else {
        s.chars().take_while(char::is_ascii_digit).collect::<String>().parse::<i64>().unwrap_or(0)
    };
    if neg {
        -v
    } else {
        v
    }
}

// ------------------------------------------------------------ stat_init / stat_push / stat_get

#[derive(Clone)]
struct Sample {
    eq: Vec<u64>,
    lt: Vec<u64>,
    dlt: Vec<u64>,
    rowid: Value,
    periodic: bool,
    col: usize,
    hash: u32,
}

impl Sample {
    fn new(n: usize) -> Sample {
        Sample { eq: vec![0; n], lt: vec![0; n], dlt: vec![0; n], rowid: Value::Null, periodic: false, col: 0, hash: 0 }
    }
}

/// StatAccum.
struct Accum {
    n_est: u64,
    n_row: u64,
    n_limit: i64,
    n_col: usize,
    n_key: usize,
    skip_ahead: u64,
    cur: Sample,
    p_sample: u64,
    mx: usize,
    prn: u32,
    best: Vec<Sample>,
    i_min: usize,
    a: Vec<Sample>,
    max_eq_zero: usize,
    get: i64,
}

impl Accum {
    /// statInit.
    fn new(n_col: usize, n_key: usize, n_est: u64, limit: i32) -> Accum {
        let mx = if limit == 0 { 24 } else { 0 };
        let best = (0..n_col).map(|i| Sample { col: i, ..Sample::new(n_col) }).collect();
        Accum {
            n_est,
            n_row: 0,
            n_limit: i64::from(limit),
            n_col,
            n_key,
            skip_ahead: 0,
            cur: Sample::new(n_col),
            p_sample: n_est / (24 / 3 + 1) + 1,
            mx,
            prn: 0x689e_962du32.wrapping_mul(n_col as u32) ^ 0xd094_4565u32.wrapping_mul(n_est as i64 as i32 as u32),
            best,
            i_min: 0,
            a: Vec::new(),
            max_eq_zero: 0,
            get: -1,
        }
    }

    /// sampleIsBetterPost.
    fn better_post(&self, new: &Sample, old: &Sample) -> bool {
        for i in new.col + 1..self.n_col {
            if new.eq[i] > old.eq[i] {
                return true;
            }
            if new.eq[i] < old.eq[i] {
                return false;
            }
        }
        new.hash > old.hash
    }

    /// sampleIsBetter.
    fn better(&self, new: &Sample, old: &Sample) -> bool {
        let (n, o) = (new.eq[new.col], old.eq[old.col]);
        if n > o {
            return true;
        }
        if n == o {
            if new.col < old.col {
                return true;
            }
            return new.col == old.col && self.better_post(new, old);
        }
        false
    }

    /// sampleInsert.
    fn insert(&mut self, new: Sample, eq_zero: usize) {
        if eq_zero > self.max_eq_zero {
            self.max_eq_zero = eq_zero;
        }
        let mut upgraded = false;
        if !new.periodic {
            let mut up: Option<usize> = None;
            for i in (0..self.a.len()).rev() {
                if self.a[i].eq[new.col] == 0 {
                    if self.a[i].periodic {
                        return;
                    }
                    if up.is_none_or(|u| self.better(&self.a[i], &self.a[u])) {
                        up = Some(i);
                    }
                }
            }
            if let Some(u) = up {
                self.a[u].col = new.col;
                let c = self.a[u].col;
                self.a[u].eq[c] = new.eq[c];
                upgraded = true;
            }
        }
        if !upgraded {
            if self.a.len() >= self.mx {
                self.a.remove(self.i_min);
            }
            let mut s = new;
            for e in s.eq.iter_mut().take(eq_zero) {
                *e = 0;
            }
            self.a.push(s);
        }
        // find_new_min
        if self.a.len() >= self.mx {
            let mut i_min: Option<usize> = None;
            for i in 0..self.mx {
                if self.a[i].periodic {
                    continue;
                }
                if i_min.is_none_or(|m| self.better(&self.a[m], &self.a[i])) {
                    i_min = Some(i);
                }
            }
            self.i_min = i_min.unwrap_or(0);
        }
    }

    /// samplePushPrevious.
    fn push_previous(&mut self, chng: usize) {
        if self.n_col >= 2 {
            let mut i = self.n_col - 2;
            loop {
                if i < chng {
                    break;
                }
                self.best[i].eq[i] = self.cur.eq[i];
                let take = self.a.len() < self.mx || self.better(&self.best[i], &self.a[self.i_min]);
                if take {
                    let b = self.best[i].clone();
                    self.insert(b, i);
                }
                if i == 0 {
                    break;
                }
                i -= 1;
            }
        }
        if chng < self.max_eq_zero {
            for s in self.a.iter_mut().rev() {
                for j in chng..self.n_col {
                    if s.eq[j] == 0 {
                        s.eq[j] = self.cur.eq[j];
                    }
                }
            }
            self.max_eq_zero = chng;
        }
    }

    /// statPush: Some(stop) when analysis_limit says to skip ahead (stop: end the scan).
    fn push(&mut self, chng: usize, rowid: Value) -> Option<bool> {
        if self.n_row == 0 {
            for e in self.cur.eq.iter_mut() {
                *e = 1;
            }
        } else {
            if self.mx > 0 {
                self.push_previous(chng);
            }
            for i in 0..chng {
                self.cur.eq[i] += 1;
            }
            for i in chng..self.n_col {
                self.cur.dlt[i] += 1;
                if self.mx > 0 {
                    self.cur.lt[i] += self.cur.eq[i];
                }
                self.cur.eq[i] = 1;
            }
        }
        self.n_row += 1;
        if self.mx > 0 {
            self.cur.rowid = rowid;
            self.prn = self.prn.wrapping_mul(1_103_515_245).wrapping_add(12345);
            self.cur.hash = self.prn;
            let lt = self.cur.lt[self.n_col - 1];
            if lt / self.p_sample != (lt + 1) / self.p_sample {
                self.cur.periodic = true;
                self.cur.col = 0;
                let s = self.cur.clone();
                self.insert(s, self.n_col - 1);
                self.cur.periodic = false;
            }
            for i in 0..self.n_col.saturating_sub(1) {
                self.cur.col = i;
                if i >= chng || self.better_post(&self.cur, &self.best[i]) {
                    let mut b = self.cur.clone();
                    b.col = i;
                    self.best[i] = b;
                }
            }
            None
        } else if self.n_limit > 0 && self.n_row as i64 > self.n_limit * (self.skip_ahead as i64 + 1) {
            self.skip_ahead += 1;
            Some(self.cur.dlt[0] > 0)
        } else {
            None
        }
    }

    /// statGet(STAT_GET_STAT1).
    fn stat1(&self) -> String {
        let mut s = (if self.skip_ahead > 0 { self.n_est } else { self.n_row }).to_string();
        for i in 0..self.n_key {
            let distinct = self.cur.dlt[i] + 1;
            let mut v = (self.n_row + distinct - 1) / distinct;
            if v == 2 && self.n_row * 10 <= distinct * 11 {
                v = 1;
            }
            s.push_str(&format!(" {v}"));
        }
        s
    }

    /// statGet(STAT_GET_ROWID): the next sample's rowid (or key record), None past the last.
    fn sample_rowid(&mut self) -> Option<Value> {
        if self.get < 0 {
            self.push_previous(0);
            self.get = 0;
        }
        self.a.get(self.get as usize).map(|s| s.rowid.clone())
    }

    /// statGet(NEQ, NLT, NDLT) of the sample, the last moving on to the next.
    fn sample_counts(&mut self) -> (String, String, String) {
        let s = &self.a[self.get as usize];
        let line = |v: &[u64]| v.iter().map(u64::to_string).collect::<Vec<_>>().join(" ");
        let r = (line(&s.eq), line(&s.lt), line(&s.dlt));
        self.get += 1;
        r
    }
}
