//! PRAGMA integrity_check and quick_check (sqlite.org/pragma.html#pragma_integrity_check): the
//! B-trees page by page (`file::check`), then each table's rows against their constraints and
//! indexes, with SQLite's wording, "ok" when nothing is wrong.
//!
//! - B-tree messages come as one row, "*** in database main ***" and one line each.
//! - Then, for every table, "wrong # of entries in index i" where an index (not a partial
//!   one) holds more or fewer entries than its table has rows.
//! - Then, row by row: "NULL value in t.c", in a STRICT table "non-INT value in t.c" (each
//!   column's in turn), "CHECK constraint failed in t", "row N missing from index i" (not
//!   quick_check).
//! - integrity_check(N) stops at N messages; integrity_check(t) checks only table t (and its
//!   indexes), with no look at unused pages or the freelist.
//! Not done: the temporary database, WITHOUT ROWID tables' index contents.

use std::collections::HashMap;

use super::dml::{quote_pub as quote, W};
use crate::database::{Database, QueryResult};
use crate::error::Result;
use crate::file::check::Check;
use crate::file::record;
use crate::value::Value;

/// A value as an index holds it, comparable whatever its storage (a whole REAL may be kept as
/// an integer).
fn norm(v: &Value, out: &mut String) {
    use std::fmt::Write;
    match v {
        Value::Null => out.push_str("n;"),
        Value::Integer(i) => {
            let _ = write!(out, "i{i};");
        }
        Value::Real(r) if r.fract() == 0.0 && r.abs() < 9.0e18 => {
            let _ = write!(out, "i{};", *r as i64);
        }
        Value::Real(r) => {
            let _ = write!(out, "r{};", r.to_bits());
        }
        Value::Text(t) => {
            let _ = write!(out, "t{}:{t};", t.len());
        }
        Value::Blob(b) => {
            let _ = write!(out, "b{}:{b:?};", b.len());
        }
    }
}

fn key_of(vals: &[Value]) -> String {
    let mut s = String::new();
    for v in vals {
        norm(v, &mut s);
    }
    s
}

pub(crate) fn check(db: &Database, arg: Option<&str>, quick: bool) -> Result<QueryResult> {
    let col = if quick { "quick_check" } else { "integrity_check" };
    let _read = db.begin_read()?;
    let schema = db.schema();
    let h = db.header();
    let (mut max, mut only) = (100usize, None);
    if let Some(a) = arg {
        match a.trim().parse::<i64>() {
            Ok(n) => max = if n <= 0 { 100 } else { n as usize },
            Err(_) => only = Some(a.trim().trim_matches(|c| c == '\'' || c == '"').to_string()),
        }
    }
    // The table named must be one (sqlite3LocateTable: a table, a view, the schema table).
    if let Some(o) = only.as_deref() {
        let known = schema.tables.iter().any(|t| t.name.eq_ignore_ascii_case(o))
            || schema.views.iter().any(|v| v.name.eq_ignore_ascii_case(o))
            || ["sqlite_schema", "sqlite_master", "sqlite_temp_schema", "sqlite_temp_master"].iter().any(|s| s.eq_ignore_ascii_case(o))
            || db.temp().is_some_and(|t| t.schema().tables.iter().any(|x| x.name.eq_ignore_ascii_case(o)));
        if !known {
            return Err(crate::error::Error::Sql(format!("no such table: {o}")));
        }
    }
    let tables: Vec<_> = schema.tables.iter().filter(|t| t.virtual_module.is_none() && only.as_deref().is_none_or(|o| o.eq_ignore_ascii_case(&t.name))).cloned().collect();
    let pager = db.pager();
    let usable = h.usable_size() as usize;
    let mut c = Check::new(pager, usable, max);
    let mut rows = Vec::new();
    // Trees the B-tree check found wrong: their rows aren't read (a table's) or matched (an
    // index's), since they can't be trusted to read.
    let mut broken: Vec<u32> = Vec::new();
    {
        if only.is_none() {
            c.tree(1);
        }
        for t in &tables {
            let before = c.errs.len();
            c.tree(t.root);
            if c.errs.len() > before {
                broken.push(t.root);
            }
            for ix in schema.indexes.iter().filter(|i| i.table.eq_ignore_ascii_case(&t.name)) {
                let before = c.errs.len();
                c.tree(ix.root);
                if c.errs.len() > before {
                    broken.push(ix.root);
                }
            }
        }
        if only.is_none() {
            // Pages the file keeps for itself: the pointer map's, and the one holding the
            // lock bytes at 1 GiB.
            let ps = h.page_size as usize;
            if h.largest_root != 0 {
                for n in 2..=pager.page_count() {
                    if crate::file::autovac::is_ptrmap(n, usable, ps) {
                        c.reserve(n);
                    }
                }
            }
            c.reserve((1_073_741_824 / ps) as u32 + 1);
            c.freelist(h.freelist_trunk, h.freelist_count);
            c.unused();
        }
        if !c.errs.is_empty() {
            rows.push(vec![Value::Text(format!("*** in database main ***\n{}", c.errs.join("\n")))]);
        }
    }
    let left = std::cell::Cell::new(c.left);
    let say = |rows: &mut Vec<Vec<Value>>, m: String| {
        if left.get() > 0 {
            left.set(left.get() - 1);
            rows.push(vec![Value::Text(m)]);
        }
    };
    let w = W::new(db);
    // Each index (but a partial one) holds as many entries as its table has rows: told for all
    // the tables first, as SQLite does.
    for t in &tables {
        if broken.contains(&t.root) || t.root == 0 {
            continue;
        }
        let rows_n = crate::file::btree::Scan::new(pager, usable, t.root, t.without_rowid).count();
        for ix in schema.indexes.iter().filter(|i| i.table.eq_ignore_ascii_case(&t.name) && !i.partial && i.root > 0 && !broken.contains(&i.root)) {
            if crate::file::btree::Scan::new(pager, usable, ix.root, true).count() != rows_n {
                say(&mut rows, format!("wrong # of entries in index {}", ix.name));
            }
        }
    }
    for t in &tables {
        if left.get() == 0 {
            break;
        }
        if t.unsupported.is_some() || broken.contains(&t.root) {
            continue;
        }
        let checks = super::dml::checks_pub(&t.sql);
        let rid = ["_rowid_", "rowid", "oid"].into_iter().find(|n| !t.columns.iter().any(|c| c.name.eq_ignore_ascii_case(n)));
        let mut sel: Vec<String> = Vec::new();
        let with_rowid = !t.without_rowid && rid.is_some();
        if with_rowid {
            sel.push(rid.unwrap_or("rowid").to_string());
        }
        sel.extend(t.columns.iter().map(|c| quote(&c.name)));
        for ch in &checks {
            sel.push(format!("CASE WHEN ({ch}) THEN 0 WHEN ({ch}) IS NULL THEN 0 ELSE 1 END"));
        }
        let sql = format!("SELECT {} FROM main.{}", sel.join(", "), quote(&t.name));
        let found = super::dml::parsed(db, &sql)?;
        let Some(super::ast::Stmt::Select(s)) = found.first() else { continue };
        let all = match super::exec::select_rows(db, s, &[]) {
            Ok(a) => a,
            Err(crate::error::Error::Corrupt(_)) => continue,
            Err(e) => return Err(e),
        };
        // Each index's entries, counted by value (not quick_check).
        let mut ixs = if quick || t.without_rowid { Vec::new() } else { w.indexes_pub(t)? };
        ixs.retain(|ix| !broken.contains(&w.ix_root(ix)));
        let mut entries: Vec<HashMap<String, usize>> = Vec::new();
        for ix in &ixs {
            let mut m = HashMap::new();
            for e in crate::file::btree::Scan::new(pager, usable, w.ix_root(ix), true) {
                let e = e?;
                *m.entry(key_of(&record::decode(&e.payload, h.text_encoding)?)).or_insert(0) += 1;
            }
            entries.push(m);
        }
        let n = t.columns.len();
        let off = usize::from(with_rowid);
        for (k, r) in all.iter().enumerate() {
            let vals = &r[off..off + n];
            for (ci, cdef) in t.columns.iter().enumerate() {
                if cdef.not_null && matches!(vals[ci], Value::Null) {
                    say(&mut rows, format!("NULL value in {}.{}", t.name, cdef.name));
                }
                // A STRICT table's column holds its type or NULL (pragma.c's OP_IsType with
                // aStdTypeMask: a REAL column an integer too).
                if t.strict {
                    let ty = cdef.decl_type.to_ascii_uppercase();
                    let ok = match ty.as_str() {
                        "INT" | "INTEGER" => matches!(vals[ci], Value::Integer(_) | Value::Null),
                        "REAL" => matches!(vals[ci], Value::Real(_) | Value::Integer(_) | Value::Null),
                        "TEXT" => matches!(vals[ci], Value::Text(_) | Value::Null),
                        "BLOB" => matches!(vals[ci], Value::Blob(_) | Value::Null),
                        _ => true,
                    };
                    if !ok {
                        say(&mut rows, format!("non-{ty} value in {}.{}", t.name, cdef.name));
                    }
                }
            }
            if r[off + n..].iter().any(|v| matches!(v, Value::Integer(1))) {
                say(&mut rows, format!("CHECK constraint failed in {}", t.name));
            }
            let rowid = match r.first() {
                Some(Value::Integer(i)) if with_rowid => *i,
                _ => 0,
            };
            for (i, ix) in ixs.iter().enumerate() {
                let Some(mut key) = w.ix_key_pub(ix, vals, rowid)? else { continue };
                key.push(Value::Integer(rowid));
                let k2 = key_of(&key);
                match entries[i].get_mut(&k2) {
                    Some(c) if *c > 0 => *c -= 1,
                    _ => say(&mut rows, format!("row {} missing from index {}", k + 1, w.ix_name(ix))),
                }
            }
        }
    }
    if rows.is_empty() {
        rows.push(vec![Value::Text("ok".into())]);
    }
    Ok(QueryResult { columns: vec![col.into()], rows })
}
