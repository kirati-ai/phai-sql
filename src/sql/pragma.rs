//! The pragmas that tell what a database holds (sqlite.org/pragma.html): table_info,
//! table_xinfo, index_list, index_info, index_xinfo, table_list, database_list. Each answers with
//! SQLite's columns, and each can be read in FROM as `pragma_name(args)` too.
//!
//! A column's type and DEFAULT are given as the CREATE TABLE wrote them, cut from its text with
//! the lexer (SQLite keeps those spans): `decimal(10, 2)`, `'abc'` with its quotes, `1 + 2` for
//! `DEFAULT (1 + 2)`.

use std::cell::RefCell;
use std::rc::Rc;

use super::ast::{Core, Expr, ResultCol, Select, Source};
use super::lexer::{tokenize, Token, K};
use crate::database::{Database, QueryResult};
use crate::error::Result;
use crate::schema::{Generated, Index, Table};
use crate::value::Value;

fn result(cols: &[&str], rows: Vec<Vec<Value>>) -> QueryResult {
    QueryResult { columns: cols.iter().map(|c| c.to_string()).collect(), rows }
}

/// The columns each such pragma answers with (also its columns as a table-valued function).
pub(crate) fn columns_of(name: &str) -> Option<&'static [&'static str]> {
    Some(match name {
        "table_info" => &["cid", "name", "type", "notnull", "dflt_value", "pk"],
        "table_xinfo" => &["cid", "name", "type", "notnull", "dflt_value", "pk", "hidden"],
        "index_list" => &["seq", "name", "unique", "origin", "partial"],
        "index_info" => &["seqno", "cid", "name"],
        "index_xinfo" => &["seqno", "cid", "name", "desc", "coll", "key"],
        "table_list" => &["schema", "name", "type", "ncol", "wr", "strict"],
        "database_list" => &["seq", "name", "file"],
        "foreign_key_list" => &["id", "seq", "table", "from", "to", "on_update", "on_delete", "match"],
        _ => return None,
    })
}

fn is_kw(t: &Token, w: &str) -> bool {
    t.k == K::Word && t.text.eq_ignore_ascii_case(w)
}

fn is_op(t: Option<&Token>, o: &str) -> bool {
    t.is_some_and(|t| t.k == K::Op && t.text == o)
}

/// Each column definition's type text and DEFAULT text, by column name, from a CREATE TABLE.
fn column_texts(sql: &str) -> Vec<(String, Option<String>, Option<String>)> {
    let Ok(toks) = tokenize(sql) else { return Vec::new() };
    let Some(open) = toks.iter().position(|t| is_op(Some(t), "(")) else { return Vec::new() };
    let mut items = Vec::new();
    let (mut depth, mut start) = (0, open + 1);
    for i in open..toks.len() {
        if is_op(toks.get(i), "(") {
            depth += 1;
        } else if is_op(toks.get(i), ")") {
            depth -= 1;
            if depth == 0 {
                items.push((start, i));
                break;
            }
        } else if depth == 1 && is_op(toks.get(i), ",") {
            items.push((start, i));
            start = i + 1;
        }
    }
    const CONS: [&str; 11] = ["CONSTRAINT", "PRIMARY", "NOT", "NULL", "UNIQUE", "CHECK", "DEFAULT", "COLLATE", "REFERENCES", "GENERATED", "AS"];
    let mut out = Vec::new();
    for (a, b) in items {
        if a >= b || ["CONSTRAINT", "PRIMARY", "UNIQUE", "CHECK", "FOREIGN"].iter().any(|w| is_kw(&toks[a], w)) {
            continue;
        }
        let name = toks[a].text.clone();
        let mut k = a + 1;
        while k < b && !CONS.iter().any(|w| is_kw(&toks[k], w)) {
            if is_op(toks.get(k), "(") {
                // A type's arguments: VARCHAR(50), DECIMAL(10, 2).
                let mut d = 0;
                while k < b {
                    if is_op(toks.get(k), "(") {
                        d += 1;
                    } else if is_op(toks.get(k), ")") {
                        d -= 1;
                        if d == 0 {
                            break;
                        }
                    }
                    k += 1;
                }
            }
            k += 1;
        }
        let ty = (k > a + 1).then(|| sql[toks[a + 1].start..toks[(k - 1).min(b - 1)].end].to_string());
        let mut dflt = None;
        let mut i = k;
        let mut d = 0;
        while i < b {
            if is_op(toks.get(i), "(") {
                d += 1;
            } else if is_op(toks.get(i), ")") {
                d -= 1;
            } else if d == 0 && is_kw(&toks[i], "DEFAULT") && i + 1 < b {
                let n = i + 1;
                dflt = Some(if is_op(toks.get(n), "(") {
                    // DEFAULT ( expr ): the text inside.
                    let mut e = n;
                    let mut dd = 0;
                    while e < b {
                        if is_op(toks.get(e), "(") {
                            dd += 1;
                        } else if is_op(toks.get(e), ")") {
                            dd -= 1;
                            if dd == 0 {
                                break;
                            }
                        }
                        e += 1;
                    }
                    sql[toks[n].end..toks[e.min(b - 1)].start].trim().to_string()
                } else if (is_op(toks.get(n), "-") || is_op(toks.get(n), "+")) && n + 1 < b {
                    sql[toks[n].start..toks[n + 1].end].to_string()
                } else {
                    sql[toks[n].start..toks[n].end].to_string()
                });
                break;
            }
            i += 1;
        }
        out.push((name, ty, dflt));
    }
    out
}

/// A column's declared type as SQLite keeps it (sqlite3AddColumn): one quoted name without its
/// quotes, and one of the standard names (INT, INTEGER, REAL, TEXT, BLOB, ANY) in capitals.
fn declared_type(ty: &str) -> String {
    let b = ty.as_bytes();
    let quote = |c: u8| matches!(c, b'"' | b'\'' | b'`' | b'[');
    let mut s = ty;
    if b.len() >= 3 && quote(b[0]) && !b[1..b.len() - 1].iter().any(|&c| quote(c)) {
        s = &ty[1..ty.len() - 1];
    }
    if b.len() >= 3 {
        if let Some(std) = ["ANY", "BLOB", "INT", "INTEGER", "REAL", "TEXT"].iter().find(|t| t.eq_ignore_ascii_case(s)) {
            return std.to_string();
        }
    }
    s.to_string()
}

/// A view's columns' declared types: a result that is a table's column (or all of a table's
/// columns, by `*`) has that column's type, anything else none.
fn view_types(db: &Database, sel: &Select) -> Vec<Option<String>> {
    let Core::Select { cols, from, .. } = &sel.first else { return Vec::new() };
    let mut tables: Vec<(String, Rc<Table>)> = Vec::new();
    if let Some(f) = from {
        for s in std::iter::once(&f.first).chain(f.joins.iter().map(|j| &j.src)) {
            if let Source::Table { name, alias, .. } = s {
                if let Some(t) = db.table_rc(name) {
                    tables.push((alias.clone().unwrap_or_else(|| t.name.clone()), t));
                }
            }
        }
    }
    let texts: Vec<Vec<(String, Option<String>, Option<String>)>> = tables.iter().map(|(_, t)| column_texts(&t.sql)).collect();
    let type_of = |k: usize, col: &str| Some(texts[k].iter().find(|(n, _, _)| n.eq_ignore_ascii_case(col)).and_then(|(_, t, _)| t.as_deref().map(declared_type)).unwrap_or_default());
    let mut out = Vec::new();
    for c in cols {
        match c {
            ResultCol::Star => {
                for (k, (_, t)) in tables.iter().enumerate() {
                    out.extend(t.columns.iter().filter(|c| c.generated.is_none()).map(|c| type_of(k, &c.name)));
                }
            }
            ResultCol::TableStar(q) => {
                if let Some(k) = tables.iter().position(|(a, _)| a.eq_ignore_ascii_case(q)) {
                    out.extend(tables[k].1.columns.iter().filter(|c| c.generated.is_none()).map(|c| type_of(k, &c.name)));
                }
            }
            ResultCol::Expr(Expr::Col { table, name, .. }, ..) => {
                let k = tables.iter().position(|(a, t)| table.as_ref().map_or_else(|| t.columns.iter().any(|c| c.name.eq_ignore_ascii_case(name)), |q| a.eq_ignore_ascii_case(q)));
                out.push(k.and_then(|k| type_of(k, name)));
            }
            _ => out.push(None),
        }
    }
    out
}

/// PRAGMA table_info(t) / table_xinfo(t). Generated columns are hidden from table_info, as in
/// SQLite.
pub(crate) fn table_info(db: &Database, name: &str, x: bool) -> Result<QueryResult> {
    let cols = columns_of(if x { "table_xinfo" } else { "table_info" }).expect("known");
    let mut rows = Vec::new();
    if let Some(t) = db.table_rc(name) {
        let texts = column_texts(&t.sql);
        let mut cid = 0;
        for c in &t.columns {
            let hidden = match c.generated {
                Some(Generated::Virtual) => 2,
                Some(Generated::Stored) => 3,
                None => 0,
            };
            if hidden != 0 && !x {
                continue;
            }
            let (ty, dflt) = texts.iter().find(|(n, _, _)| n.eq_ignore_ascii_case(&c.name)).map_or((None, None), |(_, t, d)| (t.as_deref().map(declared_type), d.clone()));
            let pk = t.primary_key.iter().position(|p| p.eq_ignore_ascii_case(&c.name)).map_or(0, |i| i + 1);
            let mut row = vec![
                Value::Integer(cid),
                Value::Text(c.name.clone()),
                Value::Text(ty.unwrap_or_default()),
                // A WITHOUT ROWID table's key is NOT NULL, as SQLite enforces it.
                Value::Integer((c.not_null || (t.without_rowid && pk > 0)) as i64),
                dflt.map_or(Value::Null, Value::Text),
                Value::Integer(pk as i64),
            ];
            if x {
                row.push(Value::Integer(hidden));
            }
            rows.push(row);
            cid += 1;
        }
    } else if ["sqlite_schema", "sqlite_master", "sqlite_temp_schema", "sqlite_temp_master"].iter().any(|s| s.eq_ignore_ascii_case(name)) {
        // The schema table, as SQLite declares it.
        for (i, (n, ty)) in [("type", "TEXT"), ("name", "TEXT"), ("tbl_name", "TEXT"), ("rootpage", "INT"), ("sql", "TEXT")].into_iter().enumerate() {
            let mut row = vec![Value::Integer(i as i64), Value::Text(n.into()), Value::Text(ty.into()), Value::Integer(0), Value::Null, Value::Integer(0)];
            if x {
                row.push(Value::Integer(0));
            }
            rows.push(row);
        }
    } else if let Some(v) = db.cached_views().iter().find(|v| v.name.eq_ignore_ascii_case(name)) {
        // A view: its columns' names, and the declared type of each that is a table's column.
        let (vcols, sel) = super::parser::parse_view(&v.sql)?;
        let plan = super::exec::compile_select(db, &sel)?;
        let (names, _) = plan.result_columns();
        let types = view_types(db, &sel);
        let affs = plan.result_columns().1;
        for (i, n) in names.iter().enumerate() {
            // sqlite3SubqueryColumnTypes: a column's declared type, else the standard name of
            // the result's affinity (NUM for NUMERIC), else none.
            let ty = match types.get(i).cloned().flatten().filter(|t| !t.is_empty()) {
                Some(t) => t,
                None => match (types.get(i).is_some_and(Option::is_some), affs.get(i).copied().flatten()) {
                    (true, _) | (false, Some(crate::schema::Affinity::Blob)) => "BLOB".into(),
                    (false, Some(crate::schema::Affinity::Integer)) => "INT".into(),
                    (false, Some(crate::schema::Affinity::Text)) => "TEXT".into(),
                    (false, Some(crate::schema::Affinity::Real)) => "REAL".into(),
                    (false, Some(crate::schema::Affinity::Numeric)) => "NUM".into(),
                    (false, None) => String::new(),
                },
            };
            let mut row = vec![Value::Integer(i as i64), Value::Text(vcols.get(i).cloned().unwrap_or_else(|| n.clone())), Value::Text(ty), Value::Integer(0), Value::Null, Value::Integer(0)];
            if x {
                row.push(Value::Integer(0));
            }
            rows.push(row);
        }
    }
    Ok(result(cols, rows))
}

fn indexes_of(db: &Database, t: &Table) -> Vec<Rc<Index>> {
    db.schema_for(t.temp).indexes.iter().filter(|i| i.table.eq_ignore_ascii_case(&t.name)).cloned().collect()
}

/// An index's key columns: (table column number, or -1 the rowid / -2 an expression; name;
/// DESC; collation).
fn index_keys(t: &Table, ix: &Index) -> Vec<(i64, Option<String>, bool, String)> {
    // As written (sqlite3CreateIndex keeps the name it was given), BINARY when none.
    let coll_of = |ci: Option<usize>, named: Option<&str>| named.map(str::to_string).or(ci.and_then(|c| t.columns[c].collation.clone())).unwrap_or_else(|| "BINARY".into());
    let col = |n: &str| t.columns.iter().position(|c| c.name.eq_ignore_ascii_case(n));
    if let Some(cols) = &ix.columns {
        return cols.iter().map(|c| {
            let ci = col(&c.name);
            (ci.map_or(-2, |i| i as i64), ci.map(|i| t.columns[i].name.clone()), c.desc, coll_of(ci, c.collation.as_deref()))
        }).collect();
    }
    if ix.sql.is_none() {
        // SQLite's own index for UNIQUE / PRIMARY KEY n.
        let Some(a) = t.autoindex(&ix.name) else { return Vec::new() };
        return a.columns.iter().map(|c| {
            let ci = col(&c.name);
            (ci.map_or(-2, |i| i as i64), ci.map(|i| t.columns[i].name.clone()), c.desc, coll_of(ci, c.collation.as_deref()))
        }).collect();
    }
    // An index on expressions: its terms, from its text.
    let Ok(toks) = tokenize(ix.sql.as_deref().unwrap_or("")) else { return Vec::new() };
    let Some(on) = toks.iter().position(|t| is_kw(t, "ON")) else { return Vec::new() };
    let Some(open) = (on..toks.len()).find(|&i| is_op(toks.get(i), "(")) else { return Vec::new() };
    // The terms between the parentheses, split at their top-level commas.
    let mut items = Vec::new();
    let (mut depth, mut start) = (0, open + 1);
    for i in open..toks.len() {
        if is_op(toks.get(i), "(") {
            depth += 1;
        } else if is_op(toks.get(i), ")") {
            depth -= 1;
            if depth == 0 {
                items.push((start, i));
                break;
            }
        } else if depth == 1 && is_op(toks.get(i), ",") {
            items.push((start, i));
            start = i + 1;
        }
    }
    let mut out = Vec::new();
    for (a, mut b) in items {
        let desc = b > a && is_kw(&toks[b - 1], "DESC");
        if b > a && (is_kw(&toks[b - 1], "DESC") || is_kw(&toks[b - 1], "ASC")) {
            b -= 1;
        }
        let mut coll = None;
        if b >= a + 2 && is_kw(&toks[b - 2], "COLLATE") {
            coll = Some(toks[b - 1].text.clone());
            b -= 2;
        }
        let plain = if b == a + 1 { col(&toks[a].text) } else { None };
        out.push((plain.map_or(-2, |i| i as i64), plain.map(|i| t.columns[i].name.clone()), desc, coll_of(plain, coll.as_deref())));
    }
    out
}

/// PRAGMA index_list(t).
pub(crate) fn index_list(db: &Database, name: &str) -> Result<QueryResult> {
    let mut rows = Vec::new();
    if let Some(t) = db.table_rc(name) {
        // SQLite's own indexes in the order it made them (a WITHOUT ROWID table's key's too,
        // which is the table itself), then those of CREATE INDEX; listed the newest first.
        let mut list: Vec<(String, i64, &str, bool)> = t.autoindexes.iter().map(|a| (format!("sqlite_autoindex_{}_{}", t.name, a.n), 1, if a.pk { "pk" } else { "u" }, false)).collect();
        for ix in indexes_of(db, &t) {
            if let Some(sql) = &ix.sql {
                list.push((ix.name.clone(), sql.trim_start().to_ascii_uppercase().starts_with("CREATE UNIQUE") as i64, "c", ix.partial));
            }
        }
        for (seq, (name, unique, origin, partial)) in list.into_iter().rev().enumerate() {
            rows.push(vec![Value::Integer(seq as i64), Value::Text(name), Value::Integer(unique), Value::Text(origin.into()), Value::Integer(partial as i64)]);
        }
    }
    Ok(result(columns_of("index_list").expect("known"), rows))
}

/// PRAGMA index_info(i) / index_xinfo(i): xinfo adds the rowid (or a WITHOUT ROWID table's
/// key) after the key columns, and each column's DESC and collation.
pub(crate) fn index_info(db: &Database, name: &str, x: bool) -> Result<QueryResult> {
    let cols = columns_of(if x { "index_xinfo" } else { "index_info" }).expect("known");
    let mut rows = Vec::new();
    if db.cached_index(name).is_none() {
        // A WITHOUT ROWID table's key's index, named or by the table's name: its key columns,
        // then (xinfo) the table's other stored columns.
        let schema = db.schema();
        let wr = schema.tables.iter().find(|t| t.without_rowid && (t.name.eq_ignore_ascii_case(name) || t.autoindex(name).is_some_and(|a| a.pk))).cloned();
        if let Some(a) = wr.as_ref().and_then(|t| t.autoindexes.iter().find(|a| a.pk).map(|a| (t, a))) {
            let (t, a) = a;
            let mut k = 0;
            for c in &a.columns {
                let ci = t.columns.iter().position(|x| x.name.eq_ignore_ascii_case(&c.name)).unwrap_or(0);
                let coll = c.collation.clone().unwrap_or_else(|| "BINARY".into());
                rows.push(if x {
                    vec![Value::Integer(k), Value::Integer(ci as i64), Value::Text(t.columns[ci].name.clone()), Value::Integer(c.desc as i64), Value::Text(coll), Value::Integer(1)]
                } else {
                    vec![Value::Integer(k), Value::Integer(ci as i64), Value::Text(t.columns[ci].name.clone())]
                });
                k += 1;
            }
            if x {
                for (ci, col) in t.columns.iter().enumerate() {
                    if col.generated == Some(crate::schema::Generated::Virtual) || a.columns.iter().any(|c| c.name.eq_ignore_ascii_case(&col.name)) {
                        continue;
                    }
                    let coll = col.collation.clone().unwrap_or_else(|| "BINARY".into());
                    rows.push(vec![Value::Integer(k), Value::Integer(ci as i64), Value::Text(col.name.clone()), Value::Integer(0), Value::Text(coll), Value::Integer(0)]);
                    k += 1;
                }
            }
            return Ok(result(cols, rows));
        }
    }
    if let Some(ix) = db.cached_index(name) {
        if let Some(t) = db.table_rc(&ix.table) {
            let keys = index_keys(&t, &ix);
            for (i, (cid, n, desc, coll)) in keys.iter().enumerate() {
                let name = n.clone().map_or(Value::Null, Value::Text);
                rows.push(if x {
                    vec![Value::Integer(i as i64), Value::Integer(*cid), name, Value::Integer(*desc as i64), Value::Text(coll.clone()), Value::Integer(1)]
                } else {
                    vec![Value::Integer(i as i64), Value::Integer(*cid), name]
                });
            }
            if x {
                let mut k = keys.len();
                if t.without_rowid {
                    for (j, p) in t.primary_key.iter().enumerate() {
                        let ci = t.columns.iter().position(|c| c.name.eq_ignore_ascii_case(p)).unwrap_or(0);
                        if keys.iter().any(|(c, ..)| *c == ci as i64) {
                            continue;
                        }
                        let coll = t.pk_collations.get(j).cloned().flatten().or_else(|| t.columns[ci].collation.clone()).unwrap_or_else(|| "BINARY".into());
                        rows.push(vec![Value::Integer(k as i64), Value::Integer(ci as i64), Value::Text(t.columns[ci].name.clone()), Value::Integer(t.pk_desc.get(j).copied().unwrap_or(false) as i64), Value::Text(coll), Value::Integer(0)]);
                        k += 1;
                    }
                } else {
                    rows.push(vec![Value::Integer(k as i64), Value::Integer(-1), Value::Null, Value::Integer(0), Value::Text("BINARY".into()), Value::Integer(0)]);
                }
            }
        }
    }
    Ok(result(cols, rows))
}

/// PRAGMA table_list: every table and view, the schema tables too.
pub(crate) fn table_list(db: &Database) -> Result<QueryResult> {
    let rows = RefCell::new(Vec::new());
    // Each database's tables and views in the order of its schema hash, as pragma.c walks it.
    let add = |schema: &str, d: &Database| -> Result<()> {
        let mut rows = rows.borrow_mut();
        let s = d.schema();
        for name in super::dml::W::new(d).tbl_hash()?.names() {
            let lower = name.to_ascii_lowercase();
            if lower == "sqlite_master" || lower == "sqlite_temp_master" {
                let master = if lower == "sqlite_master" { "sqlite_schema" } else { "sqlite_temp_schema" };
                rows.push(vec![Value::Text(schema.into()), Value::Text(master.into()), Value::Text("table".into()), Value::Integer(5), Value::Integer(0), Value::Integer(0)]);
            } else if let Some(t) = s.tables.iter().find(|t| t.name.eq_ignore_ascii_case(&name)) {
                let ty = if t.virtual_module.is_some() { "virtual" } else { "table" };
                rows.push(vec![Value::Text(schema.into()), Value::Text(t.name.clone()), Value::Text(ty.into()), Value::Integer(t.columns.len() as i64), Value::Integer(t.without_rowid as i64), Value::Integer(t.strict as i64)]);
            } else if let Some(v) = s.views.iter().find(|v| v.name.eq_ignore_ascii_case(&name)) {
                let n = super::parser::parse_view(&v.sql).ok().and_then(|(cols, sel)| if cols.is_empty() { super::exec::compile_select(d, &sel).ok().map(|p| p.result_columns().0.len()) } else { Some(cols.len()) }).unwrap_or(0);
                rows.push(vec![Value::Text(schema.into()), Value::Text(v.name.clone()), Value::Text("view".into()), Value::Integer(n as i64), Value::Integer(0), Value::Integer(0)]);
            }
        }
        Ok(())
    };
    add("main", db)?;
    // The TEMP schema is always there in SQLite, its own table at least (not made here for it).
    match db.temp() {
        Some(t) => add("temp", t)?,
        None => rows.borrow_mut().push(vec![Value::Text("temp".into()), Value::Text("sqlite_temp_schema".into()), Value::Text("table".into()), Value::Integer(5), Value::Integer(0), Value::Integer(0)]),
    }
    for (name, _) in db.attached_names() {
        if let Some(a) = db.attached_dbs().into_iter().find(|a| db.slot_name(a.slot()).is_some_and(|n| n == name)) {
            db.read_attached(&a)?;
            add(&name, &a)?;
        }
    }
    Ok(result(columns_of("table_list").expect("known"), rows.into_inner()))
}
