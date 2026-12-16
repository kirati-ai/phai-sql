//! The schema: sqlite_schema's rows, and from each `CREATE TABLE` the columns' names, declared
//! types, defaults and primary key. This is not the SQL parser of stage 2, only enough of
//! `CREATE TABLE` to read rows correctly. Anything it isn't sure of marks the table unsupported
//! instead of guessing.

use crate::sql::ast::Conflict;
use crate::value::Value;

/// The type affinity of a column, from its declared type (sqlite.org/datatype3.html, 3.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Affinity {
    Integer,
    Text,
    Blob,
    Real,
    Numeric,
}

/// The affinity SQLite gives a declared type, by its five rules in order.
pub fn affinity_of(decl: &str) -> Affinity {
    let u = decl.to_ascii_uppercase();
    if u.contains("INT") {
        Affinity::Integer
    } else if u.contains("CHAR") || u.contains("CLOB") || u.contains("TEXT") {
        Affinity::Text
    } else if u.contains("BLOB") || u.trim().is_empty() {
        Affinity::Blob
    } else if u.contains("REAL") || u.contains("FLOA") || u.contains("DOUB") {
        Affinity::Real
    } else {
        Affinity::Numeric
    }
}

/// A generated column: computed, and stored or not.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Generated {
    Virtual,
    Stored,
}

#[derive(Clone, Debug)]
pub struct Column {
    pub name: String,
    pub decl_type: String,
    pub affinity: Affinity,
    /// The DEFAULT, with the column's affinity applied. Rows written before an
    /// `ALTER TABLE ADD COLUMN` don't store the column and read as this.
    pub default: Option<Value>,
    /// A DEFAULT this stage can't evaluate (an expression); reading a row that needs it fails.
    pub(crate) default_unreadable: bool,
    pub primary_key: bool,
    pub generated: Option<Generated>,
    /// A generated column's expression, as written between its parentheses.
    pub generated_expr: Option<String>,
    /// COLLATE on the column, if any (BINARY when None).
    pub collation: Option<String>,
    pub not_null: bool,
    /// NOT NULL's ON CONFLICT clause (None: none written, SQLite's OE_Default). A STRICT or
    /// WITHOUT ROWID table's key columns are NOT NULL as OE_Abort.
    pub not_null_conflict: Option<Conflict>,
}

#[derive(Clone, Debug)]
pub struct Table {
    pub name: String,
    pub root: u32,
    pub columns: Vec<Column>,
    pub without_rowid: bool,
    pub strict: bool,
    /// The column that is the rowid (`INTEGER PRIMARY KEY`): stored as NULL, read as the rowid.
    pub rowid_alias: Option<usize>,
    /// For each value in a stored record, which column it is.
    pub(crate) storage: Vec<usize>,
    /// Why this stage can't read the table, if it can't.
    pub unsupported: Option<String>,
    /// For a virtual table, its module (`fts5`, `rtree` ...).
    pub virtual_module: Option<String>,
    /// The column sets SQLite keeps its own indexes for (`sqlite_autoindex_<table>_<n>`, n from
    /// 1 in this order): UNIQUE constraints and a PRIMARY KEY that isn't the rowid.
    pub uniques: Vec<Vec<String>>,
    /// The PRIMARY KEY's columns in its order (empty: none declared).
    pub primary_key: Vec<String>,
    /// Which of them are DESC (a WITHOUT ROWID table is ordered so).
    pub pk_desc: Vec<bool>,
    /// Their collations as written (None: BINARY).
    pub pk_collations: Vec<Option<String>>,
    /// SQLite's own indexes for the UNIQUE and PRIMARY KEY constraints, as it makes them; a
    /// WITHOUT ROWID table's key's is the table itself and has no row in sqlite_schema.
    pub autoindexes: Vec<AutoIndex>,
    /// A TEMP table: in the connection's temporary database, not in the file.
    pub temp: bool,
    /// Which of the connection's databases holds it, as SQLite numbers them (iDb): 0 main,
    /// 1 temp, 2 and on the attached ones in the order they came (`temp` is `db == 1`).
    pub db: u8,
    /// The table's foreign keys, in the order written.
    pub foreign_keys: Vec<ForeignKey>,
    /// The INTEGER PRIMARY KEY's ON CONFLICT clause (SQLite's keyConf; None: OE_Default).
    pub key_conflict: Option<Conflict>,
    /// Two constraints making the same index have different ON CONFLICT clauses (CREATE TABLE
    /// fails: "conflicting ON CONFLICT clauses specified").
    pub(crate) conflicting_clauses: bool,
    pub sql: String,
}

/// What happens to the child rows when their parent row is deleted or its key changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FkAction {
    NoAction,
    Restrict,
    SetNull,
    SetDefault,
    Cascade,
}

impl FkAction {
    /// As PRAGMA foreign_key_list names it.
    pub fn name(self) -> &'static str {
        match self {
            FkAction::NoAction => "NO ACTION",
            FkAction::Restrict => "RESTRICT",
            FkAction::SetNull => "SET NULL",
            FkAction::SetDefault => "SET DEFAULT",
            FkAction::Cascade => "CASCADE",
        }
    }
}

/// `FOREIGN KEY (columns) REFERENCES parent (parent_columns) ...`, or `REFERENCES` on a column.
#[derive(Clone, Debug)]
pub struct ForeignKey {
    /// `CONSTRAINT name FOREIGN KEY ...`: the name given, if one was.
    pub name: Option<String>,
    pub columns: Vec<String>,
    pub parent: String,
    /// Empty: the parent's PRIMARY KEY.
    pub parent_columns: Vec<String>,
    pub on_delete: FkAction,
    pub on_update: FkAction,
    /// `DEFERRABLE INITIALLY DEFERRED`: checked at COMMIT, not at the end of each statement.
    pub deferred: bool,
}

#[derive(Clone, Debug)]
pub struct Index {
    pub name: String,
    pub table: String,
    pub root: u32,
    /// None for the indexes SQLite makes itself for UNIQUE and PRIMARY KEY constraints.
    pub sql: Option<String>,
    /// The indexed columns with their COLLATE and DESC, when they are plain columns (None for
    /// SQLite's own indexes and indexes on expressions).
    pub columns: Option<Vec<IndexColumn>>,
    /// A partial index (with WHERE): it holds only some rows.
    pub partial: bool,
}

/// One of SQLite's own indexes, `sqlite_autoindex_<table>_<n>`.
#[derive(Clone, Debug)]
pub struct AutoIndex {
    pub n: usize,
    /// Each column with its collation as written, or the column's (None: BINARY), and DESC.
    pub columns: Vec<IndexColumn>,
    /// The PRIMARY KEY's.
    pub pk: bool,
    /// The constraint's ON CONFLICT clause (None: OE_Default), or the one of two constraints
    /// making the same index that has one.
    pub on_conflict: Option<Conflict>,
}

impl Table {
    /// SQLite's own index of this name.
    pub fn autoindex(&self, name: &str) -> Option<&AutoIndex> {
        let n: usize = name.rsplit('_').next()?.parse().ok()?;
        let prefix = format!("sqlite_autoindex_{}_", self.name);
        if !name.get(..prefix.len()).is_some_and(|p| p.eq_ignore_ascii_case(&prefix)) {
            return None;
        }
        self.autoindexes.iter().find(|a| a.n == n)
    }
}

#[derive(Clone, Debug)]
pub struct IndexColumn {
    pub name: String,
    pub collation: Option<String>,
    pub desc: bool,
}

/// The columns of a `CREATE INDEX`, and whether it has a WHERE.
pub(crate) fn parse_index(sql: &str) -> (Option<Vec<IndexColumn>>, bool) {
    let Ok(toks) = tokenize(sql) else { return (None, false) };
    let Some(open) = toks.iter().position(|t| *t == Tok::P('(')) else { return (None, false) };
    let partial = toks.iter().any(|t| is(Some(t), "WHERE"));
    let mut cols = Vec::new();
    let mut k = open + 1;
    loop {
        let Some(name) = ident(toks.get(k)) else { return (None, partial) };
        k += 1;
        let mut col = IndexColumn { name, collation: None, desc: false };
        loop {
            match toks.get(k) {
                Some(Tok::P(',')) => {
                    k += 1;
                    break;
                }
                Some(Tok::P(')')) => {
                    cols.push(col);
                    return (Some(cols), partial);
                }
                Some(t) if is(Some(t), "COLLATE") => {
                    col.collation = ident(toks.get(k + 1));
                    k += 2;
                }
                Some(t) if is(Some(t), "DESC") => {
                    col.desc = true;
                    k += 1;
                }
                Some(t) if is(Some(t), "ASC") => k += 1,
                // An expression, not a plain column.
                _ => return (None, partial),
            }
        }
        cols.push(col);
    }
}

#[derive(Clone, Debug)]
pub struct View {
    pub name: String,
    pub sql: String,
}

// ---- Tokens ----

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    /// A bare word: a keyword or an identifier.
    Word(String),
    /// "x", [x] or `x`.
    Quoted(String),
    /// 'x'
    Str(String),
    Num(String),
    Blob(Vec<u8>),
    P(char),
}

fn tokenize(s: &str) -> Result<Vec<Tok>, String> {
    let c: Vec<char> = s.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    let quoted = |i: &mut usize, close: char| -> Result<String, String> {
        let mut v = String::new();
        *i += 1;
        loop {
            match c.get(*i) {
                None => return Err("a quote is not closed".into()),
                Some(&ch) if ch == close => {
                    if close != ']' && c.get(*i + 1) == Some(&close) {
                        v.push(close);
                        *i += 2;
                    } else {
                        *i += 1;
                        return Ok(v);
                    }
                }
                Some(&ch) => {
                    v.push(ch);
                    *i += 1;
                }
            }
        }
    };
    while i < c.len() {
        let ch = c[i];
        if ch.is_whitespace() {
            i += 1;
        } else if ch == '-' && c.get(i + 1) == Some(&'-') {
            while i < c.len() && c[i] != '\n' {
                i += 1;
            }
        } else if ch == '/' && c.get(i + 1) == Some(&'*') {
            i += 2;
            while i < c.len() && !(c[i] == '*' && c.get(i + 1) == Some(&'/')) {
                i += 1;
            }
            i += 2;
        } else if ch == '\'' {
            out.push(Tok::Str(quoted(&mut i, '\'')?));
        } else if ch == '"' {
            out.push(Tok::Quoted(quoted(&mut i, '"')?));
        } else if ch == '`' {
            out.push(Tok::Quoted(quoted(&mut i, '`')?));
        } else if ch == '[' {
            out.push(Tok::Quoted(quoted(&mut i, ']')?));
        } else if (ch == 'x' || ch == 'X') && c.get(i + 1) == Some(&'\'') {
            i += 1;
            let hex = quoted(&mut i, '\'')?;
            if hex.len() % 2 != 0 || !hex.chars().all(|h| h.is_ascii_hexdigit()) {
                return Err("a blob literal is not hex".into());
            }
            out.push(Tok::Blob((0..hex.len()).step_by(2).map(|k| u8::from_str_radix(&hex[k..k + 2], 16).expect("hex")).collect()));
        } else if ch.is_ascii_digit() || (ch == '.' && c.get(i + 1).is_some_and(|d| d.is_ascii_digit())) {
            let start = i;
            if ch == '0' && matches!(c.get(i + 1), Some('x' | 'X')) {
                i += 2;
                while i < c.len() && c[i].is_ascii_hexdigit() {
                    i += 1;
                }
            } else {
                while i < c.len() && (c[i].is_ascii_digit() || c[i] == '.') {
                    i += 1;
                }
                if matches!(c.get(i), Some('e' | 'E')) {
                    i += 1;
                    if matches!(c.get(i), Some('+' | '-')) {
                        i += 1;
                    }
                    while i < c.len() && c[i].is_ascii_digit() {
                        i += 1;
                    }
                }
            }
            out.push(Tok::Num(c[start..i].iter().collect()));
        } else if ch.is_alphanumeric() || ch == '_' || !ch.is_ascii() {
            let start = i;
            while i < c.len() && (c[i].is_alphanumeric() || c[i] == '_' || c[i] == '$' || !c[i].is_ascii()) {
                i += 1;
            }
            out.push(Tok::Word(c[start..i].iter().collect()));
        } else {
            out.push(Tok::P(ch));
            i += 1;
        }
    }
    Ok(out)
}

fn is(t: Option<&Tok>, kw: &str) -> bool {
    matches!(t, Some(Tok::Word(w)) if w.eq_ignore_ascii_case(kw))
}

/// An identifier's text: a bare word, a quoted name, or (as SQLite allows) a string.
fn ident(t: Option<&Tok>) -> Option<String> {
    match t? {
        Tok::Word(w) | Tok::Quoted(w) | Tok::Str(w) => Some(w.clone()),
        _ => None,
    }
}

/// Moves `j` past a parenthesised group starting at `toks[j]` (which is '(').
fn skip_group(toks: &[Tok], j: &mut usize) {
    let mut depth = 0;
    while *j < toks.len() {
        match toks[*j] {
            Tok::P('(') => depth += 1,
            Tok::P(')') => {
                depth -= 1;
                if depth == 0 {
                    *j += 1;
                    return;
                }
            }
            _ => {}
        }
        *j += 1;
    }
}

fn number(n: &str) -> Option<Value> {
    if let Some(hex) = n.strip_prefix("0x").or_else(|| n.strip_prefix("0X")) {
        return u64::from_str_radix(hex, 16).ok().map(|v| Value::Integer(v as i64));
    }
    if !n.contains(['.', 'e', 'E']) {
        if let Ok(v) = n.parse::<i64>() {
            return Some(Value::Integer(v));
        }
    }
    n.parse::<f64>().ok().map(Value::Real)
}

/// A literal at `toks[*j]`, signed or not. None if it isn't one.
fn literal(toks: &[Tok], j: &mut usize) -> Option<Value> {
    let neg = match toks.get(*j) {
        Some(Tok::P('-')) => true,
        Some(Tok::P('+')) => false,
        _ => {
            let v = match toks.get(*j)? {
                Tok::Num(n) => number(n)?,
                Tok::Str(s) => Value::Text(s.clone()),
                Tok::Blob(b) => Value::Blob(b.clone()),
                Tok::Word(w) if w.eq_ignore_ascii_case("NULL") => Value::Null,
                Tok::Word(w) if w.eq_ignore_ascii_case("TRUE") => Value::Integer(1),
                Tok::Word(w) if w.eq_ignore_ascii_case("FALSE") => Value::Integer(0),
                _ => return None,
            };
            *j += 1;
            return Some(v);
        }
    };
    let Some(Tok::Num(n)) = toks.get(*j + 1) else { return None };
    let v = number(n)?;
    *j += 2;
    Some(match (neg, v) {
        (true, Value::Integer(i)) => match i.checked_neg() {
            Some(x) => Value::Integer(x),
            None => Value::Real(-(i as f64)),
        },
        (true, Value::Real(r)) => Value::Real(-r),
        (_, v) => v,
    })
}

/// A constant as sqlite3ValueFromExpr works one out: a literal, one in brackets, and signs in
/// front of either (a plus left out; a minus making the value a number first, as
/// sqlite3VdbeMemNumerify does, then negating it). None for anything else.
fn const_value(toks: &[Tok], j: &mut usize) -> Option<Value> {
    match toks.get(*j)? {
        Tok::P('(') => {
            let mut k = *j + 1;
            let v = const_value(toks, &mut k)?;
            if !matches!(toks.get(k), Some(Tok::P(')'))) {
                return None;
            }
            *j = k + 1;
            Some(v)
        }
        Tok::P('+') => {
            let mut k = *j + 1;
            let v = const_value(toks, &mut k)?;
            *j = k;
            Some(v)
        }
        Tok::P('-') => {
            // -5 and -1.5 as literals (the smallest integer included).
            if matches!(toks.get(*j + 1), Some(Tok::Num(_))) {
                return literal(toks, j);
            }
            let mut k = *j + 1;
            let v = const_value(toks, &mut k)?;
            *j = k;
            Some(match crate::sql::convert::numeric(&v) {
                Value::Integer(i) => match i.checked_neg() {
                    Some(x) => Value::Integer(x),
                    None => Value::Real(-(i as f64)),
                },
                Value::Real(r) => Value::Real(-r),
                other => other,
            })
        }
        _ => literal(toks, j),
    }
}

/// A DEFAULT's value: Some(value), or None when it is an expression this stage can't evaluate.
fn default_value(toks: &[Tok], j: &mut usize) -> Option<Value> {
    let mut k = *j;
    if let Some(v) = const_value(toks, &mut k) {
        // The value ends the DEFAULT (else it is an expression, such as (1 + 1)).
        let ends = match toks.get(k) {
            None | Some(Tok::P(',')) | Some(Tok::P(')')) => true,
            Some(Tok::Word(w)) => COLUMN_CONSTRAINTS.iter().any(|c| c.eq_ignore_ascii_case(w)),
            _ => false,
        };
        if ends || !matches!(toks.get(*j), Some(Tok::P('('))) {
            *j = k;
            return Some(v);
        }
    }
    match toks.get(*j) {
        Some(Tok::P('(')) => {
            skip_group(toks, j);
            None
        }
        Some(Tok::Word(w)) if w.to_ascii_uppercase().starts_with("CURRENT_") => {
            *j += 1;
            None
        }
        // A bare name is taken as a string, as SQLite does.
        Some(Tok::Word(w)) | Some(Tok::Quoted(w)) => {
            let v = Value::Text(w.clone());
            *j += 1;
            Some(v)
        }
        _ => {
            *j += 1;
            None
        }
    }
}

/// A value with an affinity applied, as SQLite does to a DEFAULT and to what it stores.
pub(crate) fn apply_affinity(v: Value, a: Affinity) -> Value {
    match (a, v) {
        (Affinity::Real, Value::Integer(i)) => Value::Real(i as f64),
        (Affinity::Text, Value::Integer(i)) => Value::Text(i.to_string()),
        (Affinity::Integer | Affinity::Numeric, Value::Text(s)) => match s.trim().parse::<i64>() {
            Ok(i) => Value::Integer(i),
            Err(_) => match s.trim().parse::<f64>() {
                Ok(r) if r.fract() == 0.0 && r.abs() < 9.2e18 => Value::Integer(r as i64),
                Ok(r) => Value::Real(r),
                Err(_) => Value::Text(s),
            },
        },
        (Affinity::Real, Value::Text(s)) => match s.trim().parse::<f64>() {
            Ok(r) => Value::Real(r),
            Err(_) => Value::Text(s),
        },
        (_, v) => v,
    }
}

const COLUMN_CONSTRAINTS: &[&str] = &["CONSTRAINT", "PRIMARY", "NOT", "NULL", "UNIQUE", "CHECK", "DEFAULT", "COLLATE", "REFERENCES", "GENERATED", "AS"];
const TABLE_CONSTRAINTS: &[&str] = &["CONSTRAINT", "PRIMARY", "UNIQUE", "CHECK", "FOREIGN"];

pub(crate) struct Parsed {
    pub columns: Vec<Column>,
    /// The PRIMARY KEY's columns in order, from a column or the table constraint, with DESC.
    pub pk: Vec<(usize, bool)>,
    /// Whether the PRIMARY KEY came from a column's own constraint.
    pub pk_on_column: bool,
    /// The PRIMARY KEY's ON CONFLICT clause.
    pub pk_conflict: Option<Conflict>,
    pub without_rowid: bool,
    pub strict: bool,
    /// PRIMARY KEY (true) and UNIQUE constraints in the order written: SQLite makes its own
    /// indexes for them, numbered in that order. Each column with its COLLATE (None: the
    /// column's own) and DESC, and the constraint's ON CONFLICT clause.
    pub uniques: Vec<(Vec<IndexColumn>, bool, Option<Conflict>)>,
    pub foreign_keys: Vec<ForeignKey>,
}

/// The rest of a foreign key from `REFERENCES` (at `item[k]`): the parent, its columns, and the
/// clauses after them (ON DELETE / ON UPDATE actions, MATCH, [NOT] DEFERRABLE [INITIALLY ...]),
/// as foreignkeys.html gives them. Gives where it stopped.
fn references(item: &[Tok], mut k: usize, columns: Vec<String>) -> Result<(ForeignKey, usize), String> {
    k += 1;
    let parent = ident(item.get(k)).ok_or("REFERENCES names no table")?;
    k += 1;
    let mut parent_columns = Vec::new();
    if item.get(k) == Some(&Tok::P('(')) {
        parent_columns = name_list(item, k + 1)?.into_iter().map(|c| c.name).collect();
        while k < item.len() && item[k] != Tok::P(')') {
            k += 1;
        }
        k += 1;
    }
    let mut fk = ForeignKey { name: None, columns, parent, parent_columns, on_delete: FkAction::NoAction, on_update: FkAction::NoAction, deferred: false };
    loop {
        if is(item.get(k), "ON") && (is(item.get(k + 1), "DELETE") || is(item.get(k + 1), "UPDATE")) {
            let delete = is(item.get(k + 1), "DELETE");
            k += 2;
            let action = if is(item.get(k), "SET") && is(item.get(k + 1), "NULL") {
                k += 2;
                FkAction::SetNull
            } else if is(item.get(k), "SET") && is(item.get(k + 1), "DEFAULT") {
                k += 2;
                FkAction::SetDefault
            } else if is(item.get(k), "CASCADE") {
                k += 1;
                FkAction::Cascade
            } else if is(item.get(k), "RESTRICT") {
                k += 1;
                FkAction::Restrict
            } else if is(item.get(k), "NO") && is(item.get(k + 1), "ACTION") {
                k += 2;
                FkAction::NoAction
            } else {
                return Err("has a foreign key action this stage doesn't know".into());
            };
            if delete {
                fk.on_delete = action;
            } else {
                fk.on_update = action;
            }
        } else if is(item.get(k), "MATCH") {
            k += 2;
        } else if is(item.get(k), "NOT") && is(item.get(k + 1), "DEFERRABLE") {
            // NOT DEFERRABLE [INITIALLY DEFERRED] is still immediate.
            k += 2;
            if is(item.get(k), "INITIALLY") {
                k += 2;
            }
        } else if is(item.get(k), "DEFERRABLE") {
            k += 1;
            if is(item.get(k), "INITIALLY") {
                fk.deferred = is(item.get(k + 1), "DEFERRED");
                k += 2;
            }
        } else {
            return Ok((fk, k));
        }
    }
}

/// `ON CONFLICT ROLLBACK | ABORT | FAIL | IGNORE | REPLACE` at `item[k]`, if there: the mode,
/// `k` moved past it.
fn on_conflict(item: &[Tok], k: &mut usize) -> Option<Conflict> {
    if !(is(item.get(*k), "ON") && is(item.get(*k + 1), "CONFLICT")) {
        return None;
    }
    let mode = [("ROLLBACK", Conflict::Rollback), ("ABORT", Conflict::Abort), ("FAIL", Conflict::Fail), ("IGNORE", Conflict::Ignore), ("REPLACE", Conflict::Replace)].into_iter().find(|(w, _)| is(item.get(*k + 2), w)).map(|(_, c)| c)?;
    *k += 3;
    Some(mode)
}

/// A table constraint's ON CONFLICT clause after its column list.
fn conflict_after_list(item: &[Tok]) -> Option<Conflict> {
    let close = item.iter().position(|t| *t == Tok::P(')'))?;
    let mut k = close + 1;
    on_conflict(item, &mut k)
}

/// The column names in `( a COLLATE x DESC, b ... )` starting at `item[k]` (just after '(').
fn name_list(item: &[Tok], mut k: usize) -> Result<Vec<IndexColumn>, String> {
    let mut out = Vec::new();
    loop {
        let name = ident(item.get(k)).ok_or("a constraint names no column")?;
        k += 1;
        let (mut desc, mut collation) = (false, None);
        while k < item.len() && item[k] != Tok::P(',') && item[k] != Tok::P(')') {
            if is(item.get(k), "DESC") {
                desc = true;
            } else if is(item.get(k), "COLLATE") {
                collation = ident(item.get(k + 1));
                k += 1;
            }
            k += 1;
        }
        out.push(IndexColumn { name, collation, desc });
        if item.get(k) == Some(&Tok::P(',')) {
            k += 1;
        } else {
            return Ok(out);
        }
    }
}

/// The columns of a `CREATE TABLE` statement.
pub(crate) fn parse_create_table(sql: &str) -> Result<Parsed, String> {
    let toks = tokenize(sql)?;
    let mut i = 0;
    if !is(toks.get(i), "CREATE") {
        return Err("does not start with CREATE".into());
    }
    i += 1;
    if is(toks.get(i), "TEMP") || is(toks.get(i), "TEMPORARY") {
        i += 1;
    }
    if !is(toks.get(i), "TABLE") {
        return Err("is not CREATE TABLE".into());
    }
    i += 1;
    if is(toks.get(i), "IF") {
        i += 3;
    }
    ident(toks.get(i)).ok_or("has no table name")?;
    i += 1;
    if toks.get(i) == Some(&Tok::P('.')) {
        i += 2;
    }
    if toks.get(i) != Some(&Tok::P('(')) {
        return Err("has no column list".into());
    }
    i += 1;
    // The items between the parentheses, split at top-level commas.
    let mut items: Vec<Vec<Tok>> = vec![Vec::new()];
    let mut depth = 0;
    loop {
        let t = toks.get(i).ok_or("the column list is not closed")?;
        i += 1;
        match t {
            Tok::P('(') => depth += 1,
            Tok::P(')') if depth == 0 => break,
            Tok::P(')') => depth -= 1,
            Tok::P(',') if depth == 0 => {
                items.push(Vec::new());
                continue;
            }
            _ => {}
        }
        items.last_mut().expect("one").push(t.clone());
    }
    let (mut without_rowid, mut strict) = (false, false);
    while i < toks.len() {
        if is(toks.get(i), "WITHOUT") && is(toks.get(i + 1), "ROWID") {
            without_rowid = true;
            i += 2;
        } else if is(toks.get(i), "STRICT") {
            strict = true;
            i += 1;
        } else if toks.get(i) == Some(&Tok::P(',')) || toks.get(i) == Some(&Tok::P(';')) {
            i += 1;
        } else {
            return Err("has words after the column list that this stage doesn't know".into());
        }
    }

    let mut columns: Vec<Column> = Vec::new();
    let mut column_pk: Vec<(usize, bool)> = Vec::new();
    let mut table_pk: Vec<(String, bool)> = Vec::new();
    let mut uniques: Vec<(Vec<IndexColumn>, bool, Option<Conflict>)> = Vec::new();
    let mut foreign_keys: Vec<ForeignKey> = Vec::new();
    let mut table_pk_conflict = None;
    let mut column_pk_conflict = None;
    for item in &items {
        if item.is_empty() {
            return Err("has an empty item in its column list".into());
        }
        let mut k = 0;
        let starts_constraint = |t: Option<&Tok>| TABLE_CONSTRAINTS.iter().any(|kw| is(t, kw));
        if starts_constraint(item.first()) {
            if is(item.get(k), "CONSTRAINT") {
                k += 2;
            }
            if is(item.get(k), "PRIMARY") && is(item.get(k + 1), "KEY") && item.get(k + 2) == Some(&Tok::P('(')) {
                let names = name_list(item, k + 3)?;
                table_pk.extend(names.iter().map(|c| (c.name.clone(), c.desc)));
                table_pk_conflict = conflict_after_list(item);
                uniques.push((names, true, table_pk_conflict));
            } else if is(item.get(k), "UNIQUE") && item.get(k + 1) == Some(&Tok::P('(')) {
                uniques.push((name_list(item, k + 2)?, false, conflict_after_list(item)));
            } else if is(item.get(k), "FOREIGN") && is(item.get(k + 1), "KEY") && item.get(k + 2) == Some(&Tok::P('(')) {
                let names: Vec<String> = name_list(item, k + 3)?.into_iter().map(|c| c.name).collect();
                let at = item.iter().position(|t| is(Some(t), "REFERENCES")).ok_or("has FOREIGN KEY without REFERENCES")?;
                let mut fk = references(item, at, names)?.0;
                if is(item.first(), "CONSTRAINT") {
                    fk.name = ident(item.get(1));
                }
                foreign_keys.push(fk);
            }
            continue;
        }
        let name = ident(item.first()).ok_or("a column has no name")?;
        k = 1;
        let mut decl = String::new();
        while k < item.len() && !COLUMN_CONSTRAINTS.iter().any(|kw| is(item.get(k), kw)) {
            match &item[k] {
                Tok::Word(w) | Tok::Quoted(w) => {
                    if !decl.is_empty() && !decl.ends_with('(') && !decl.ends_with(',') {
                        decl.push(' ');
                    }
                    decl.push_str(w);
                }
                Tok::Num(n) => decl.push_str(n),
                Tok::P(p) => decl.push(*p),
                Tok::Str(s) => decl.push_str(s),
                Tok::Blob(_) => {}
            }
            k += 1;
        }
        // A STRICT table's ANY column keeps each value as it comes, without NUMERIC's
        // conversions (SQLite gives it no affinity); in any other table ANY is NUMERIC.
        let affinity = if strict && decl.eq_ignore_ascii_case("ANY") { Affinity::Blob } else { affinity_of(&decl) };
        let mut col = Column {
            name,
            affinity,
            decl_type: decl,
            default: None,
            default_unreadable: false,
            primary_key: false,
            generated: None,
            generated_expr: None,
            collation: None,
            not_null: false,
            not_null_conflict: None,
        };
        while k < item.len() {
            if is(item.get(k), "PRIMARY") {
                k += 2;
                let desc = is(item.get(k), "DESC");
                if desc || is(item.get(k), "ASC") {
                    k += 1;
                }
                let conf = on_conflict(item, &mut k);
                col.primary_key = true;
                column_pk.push((columns.len(), desc));
                column_pk_conflict = conf;
                uniques.push((vec![IndexColumn { name: col.name.clone(), collation: None, desc }], true, conf));
            } else if is(item.get(k), "UNIQUE") {
                k += 1;
                let conf = on_conflict(item, &mut k);
                uniques.push((vec![IndexColumn { name: col.name.clone(), collation: None, desc: false }], false, conf));
            } else if is(item.get(k), "DEFAULT") {
                k += 1;
                match default_value(item, &mut k) {
                    Some(v) => col.default = Some(v),
                    None => col.default_unreadable = true,
                }
            } else if is(item.get(k), "COLLATE") {
                col.collation = ident(item.get(k + 1));
                k += 2;
            } else if is(item.get(k), "NOT") && is(item.get(k + 1), "NULL") {
                col.not_null = true;
                k += 2;
                col.not_null_conflict = on_conflict(item, &mut k);
            } else if is(item.get(k), "REFERENCES") {
                // Read whole, so that its SET NULL / SET DEFAULT / NOT DEFERRABLE aren't taken
                // for the column's own NOT NULL or DEFAULT.
                let (fk, next) = references(item, k, vec![col.name.clone()])?;
                foreign_keys.push(fk);
                k = next;
            } else if is(item.get(k), "AS") {
                k += 1;
                if item.get(k) == Some(&Tok::P('(')) {
                    skip_group(item, &mut k);
                }
                col.generated = Some(if is(item.get(k), "STORED") { Generated::Stored } else { Generated::Virtual });
            } else if item.get(k) == Some(&Tok::P('(')) {
                skip_group(item, &mut k);
            } else {
                k += 1;
            }
        }
        if let Some(v) = col.default.take() {
            col.default = Some(apply_affinity(v, col.affinity));
        }
        columns.push(col);
    }

    let (pk, pk_on_column) = if !table_pk.is_empty() {
        let mut pk = Vec::new();
        for (name, desc) in table_pk {
            let at = columns.iter().position(|c| c.name.eq_ignore_ascii_case(&name)).ok_or_else(|| format!("its PRIMARY KEY names {name}, which is not a column"))?;
            columns[at].primary_key = true;
            pk.push((at, desc));
        }
        (pk, false)
    } else {
        (column_pk, true)
    };
    let pk_conflict = if pk_on_column { column_pk_conflict } else { table_pk_conflict };
    Ok(Parsed { columns, pk, pk_on_column, pk_conflict, without_rowid, strict, uniques, foreign_keys })
}

/// A table from its sqlite_schema row.
pub(crate) fn table(name: String, root: u32, sql: String) -> Table {
    let mut t = Table {
        name,
        root,
        columns: Vec::new(),
        without_rowid: false,
        strict: false,
        rowid_alias: None,
        storage: Vec::new(),
        unsupported: None,
        virtual_module: None,
        uniques: Vec::new(),
        primary_key: Vec::new(),
        pk_desc: Vec::new(),
        pk_collations: Vec::new(),
        autoindexes: Vec::new(),
        temp: false,
        db: 0,
        foreign_keys: Vec::new(),
        key_conflict: None,
        conflicting_clauses: false,
        sql: sql.clone(),
    };
    if let Ok(toks) = tokenize(&sql) {
        if is(toks.first(), "CREATE") && is(toks.get(1), "VIRTUAL") {
            let module = toks.iter().position(|t| is(Some(t), "USING")).and_then(|u| ident(toks.get(u + 1))).unwrap_or_default();
            t.unsupported = Some(format!("it is a virtual table ({module}), which this stage doesn't read"));
            t.virtual_module = Some(module);
            return t;
        }
    }
    let p = match parse_create_table(&sql) {
        Ok(p) => p,
        Err(why) => {
            t.unsupported = Some(format!("its CREATE TABLE {why}"));
            return t;
        }
    };
    t.without_rowid = p.without_rowid;
    t.strict = p.strict;
    let mut p = p;
    for (name, expr) in generated_texts(&sql) {
        if let Some(c) = p.columns.iter_mut().find(|c| c.name.eq_ignore_ascii_case(&name)) {
            c.generated_expr = Some(expr);
        }
    }
    if p.without_rowid {
        if p.pk.is_empty() {
            t.unsupported = Some("it is WITHOUT ROWID but has no PRIMARY KEY".into());
        }
        // The primary key's columns first, in its order, then the rest in table order.
        let key: Vec<usize> = p.pk.iter().map(|&(c, _)| c).collect();
        let rest = (0..p.columns.len()).filter(|c| !key.contains(c));
        t.storage = key.iter().copied().chain(rest).collect();
    } else {
        if let [(c, desc)] = p.pk[..] {
            let integer = p.columns[c].decl_type.eq_ignore_ascii_case("INTEGER");
            // `INTEGER PRIMARY KEY DESC` on the column itself is not a rowid alias (a quirk SQLite
            // keeps); in a table constraint DESC doesn't matter.
            if integer && !(p.pk_on_column && desc) {
                t.rowid_alias = Some(c);
                t.key_conflict = p.pk_conflict;
            }
        }
        t.storage = (0..p.columns.len()).filter(|&c| p.columns[c].generated != Some(Generated::Virtual)).collect();
    }
    // SQLite's own indexes, as sqlite3CreateIndex makes them while the CREATE TABLE is read:
    // each column's collation the one written or else the column's, an index the same as one
    // before it (the same columns and collations) not made again (a PRIMARY KEY's makes the
    // earlier one the key's), and each numbered by how many the table has so far. A key that
    // would be the rowid gets no index; in a WITHOUT ROWID table it gets one at the end
    // (convertToWithoutRowidTable), on the bare column.
    let ipk = match p.pk[..] {
        [(c, desc)] => p.columns[c].decl_type.eq_ignore_ascii_case("INTEGER") && !(p.pk_on_column && desc),
        _ => false,
    };
    let resolve = |cols: Vec<IndexColumn>, columns: &[Column]| -> Vec<IndexColumn> {
        cols.into_iter()
            .map(|mut c| {
                if c.collation.is_none() {
                    c.collation = columns.iter().find(|x| x.name.eq_ignore_ascii_case(&c.name)).and_then(|x| x.collation.clone());
                }
                c
            })
            .collect()
    };
    let mut autos: Vec<AutoIndex> = Vec::new();
    let mut clash = false;
    let mut add = |columns: Vec<IndexColumn>, pk: bool, conf: Option<Conflict>| {
        let same = |a: &AutoIndex| {
            a.columns.len() == columns.len()
                && a.columns.iter().zip(&columns).all(|(x, y)| x.name.eq_ignore_ascii_case(&y.name) && x.collation.as_deref().unwrap_or("BINARY").eq_ignore_ascii_case(y.collation.as_deref().unwrap_or("BINARY")))
        };
        if let Some(a) = autos.iter_mut().find(|a| same(a)) {
            a.pk |= pk;
            // The same index as an earlier constraint's: the ON CONFLICT clause either has.
            if a.on_conflict.is_none() {
                a.on_conflict = conf;
            } else if conf.is_some() && conf != a.on_conflict {
                clash = true;
            }
            return;
        }
        let n = autos.len() + 1;
        autos.push(AutoIndex { n, columns, pk, on_conflict: conf });
    };
    let mut late_pk = None;
    for (cols, pk, conf) in p.uniques {
        if pk && ipk {
            if p.without_rowid {
                late_pk = Some((cols.into_iter().map(|c| IndexColumn { collation: None, ..c }).collect::<Vec<_>>(), conf));
            }
            continue;
        }
        add(resolve(cols, &p.columns), pk, conf);
    }
    if let Some((cols, conf)) = late_pk {
        add(resolve(cols, &p.columns), true, conf);
    }
    t.conflicting_clauses = clash;
    // A STRICT table's PRIMARY KEY columns other than the rowid's, and every key column of a
    // WITHOUT ROWID table, are NOT NULL (sqlite3EndTable, convertToWithoutRowidTable).
    if p.strict || p.without_rowid {
        for (i, c) in p.columns.iter_mut().enumerate() {
            if c.primary_key && t.rowid_alias != Some(i) && !c.not_null {
                c.not_null = true;
                c.not_null_conflict = Some(Conflict::Abort);
            }
        }
    }
    t.uniques = autos.iter().filter(|a| !(a.pk && t.without_rowid)).map(|a| a.columns.iter().map(|c| c.name.clone()).collect()).collect();
    t.primary_key = p.pk.iter().map(|&(c, _)| p.columns[c].name.clone()).collect();
    t.pk_desc = p.pk.iter().map(|&(_, d)| d).collect();
    t.pk_collations = p.pk.iter().map(|&(c, _)| p.columns[c].collation.clone()).collect();
    // A WITHOUT ROWID table is ordered by its key's index: its columns' DESC and collations.
    if let Some(a) = autos.iter().find(|a| a.pk) {
        if t.without_rowid && a.columns.len() == t.primary_key.len() {
            t.primary_key = a.columns.iter().map(|c| c.name.clone()).collect();
            t.pk_desc = a.columns.iter().map(|c| c.desc).collect();
            t.pk_collations = a.columns.iter().map(|c| c.collation.clone()).collect();
        }
    }
    t.autoindexes = autos;
    t.foreign_keys = p.foreign_keys;
    t.columns = p.columns;
    t
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn affinities() {
        assert_eq!(affinity_of("INTEGER"), Affinity::Integer);
        assert_eq!(affinity_of("BIGINT UNSIGNED"), Affinity::Integer);
        assert_eq!(affinity_of("VARCHAR(50)"), Affinity::Text);
        assert_eq!(affinity_of(""), Affinity::Blob);
        assert_eq!(affinity_of("DOUBLE PRECISION"), Affinity::Real);
        assert_eq!(affinity_of("DECIMAL(10,2)"), Affinity::Numeric);
        // The rules go in order: "POINT" contains INT.
        assert_eq!(affinity_of("FLOATING POINT"), Affinity::Integer);
    }

    #[test]
    fn columns_names_types_defaults() {
        let t = table(
            "ลูกค้า".into(),
            2,
            "CREATE TABLE \"ลูกค้า\" ( -- customers\n id INTEGER PRIMARY KEY, [ชื่อ] VARCHAR(50) NOT NULL DEFAULT 'ไม่มีชื่อ', `score` REAL DEFAULT (-1), note /* free */ TEXT CHECK (length(note) < 100), n DEFAULT 0x10, CONSTRAINT u UNIQUE (\"ชื่อ\"))".into(),
        );
        assert_eq!(t.unsupported, None);
        let names: Vec<_> = t.columns.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["id", "ชื่อ", "score", "note", "n"]);
        assert_eq!(t.rowid_alias, Some(0));
        assert_eq!(t.columns[1].decl_type, "VARCHAR(50)");
        assert_eq!(t.columns[1].default, Some(Value::Text("ไม่มีชื่อ".into())));
        assert_eq!(t.columns[2].default, Some(Value::Real(-1.0)));
        assert_eq!(t.columns[4].default, Some(Value::Integer(16)));
        assert_eq!(t.storage, [0, 1, 2, 3, 4]);
    }

    #[test]
    fn rowid_alias_rules() {
        assert_eq!(table("t".into(), 2, "CREATE TABLE t(a INTEGER PRIMARY KEY DESC, b)".into()).rowid_alias, None);
        assert_eq!(table("t".into(), 2, "CREATE TABLE t(a INTEGER, b, PRIMARY KEY(a DESC))".into()).rowid_alias, Some(0));
        assert_eq!(table("t".into(), 2, "CREATE TABLE t(a INT PRIMARY KEY, b)".into()).rowid_alias, None);
        assert_eq!(table("t".into(), 2, "CREATE TABLE t(a INTEGER, b, PRIMARY KEY(a, b))".into()).rowid_alias, None);
    }

    #[test]
    fn without_rowid_stores_the_key_first() {
        let t = table("w".into(), 2, "CREATE TABLE w(b TEXT, a INTEGER, c REAL, PRIMARY KEY(a, b)) WITHOUT ROWID".into());
        assert!(t.without_rowid);
        assert_eq!(t.storage, [1, 0, 2]);
        assert_eq!(t.rowid_alias, None);
    }

    #[test]
    fn what_this_stage_refuses() {
        assert!(table("v".into(), 0, "CREATE VIRTUAL TABLE v USING fts5(a)".into()).unsupported.is_some());
        // A VIRTUAL generated column is read since 2026-11-28: its expression is kept.
        assert_eq!(table("g".into(), 2, "CREATE TABLE g(a, b AS (a * 2))".into()).columns[1].generated_expr.as_deref(), Some("a * 2"));
        assert!(table("g".into(), 2, "CREATE TABLE g(a, b AS (a * 2) STORED)".into()).unsupported.is_none());
        assert!(table("x".into(), 2, "CREATE TABLE x(a".into()).unsupported.is_some());
        let t = table("d".into(), 2, "CREATE TABLE d(a, b DEFAULT (1 + 1))".into());
        assert!(t.columns[1].default_unreadable);
    }
}

/// Each generated column's expression (`[GENERATED ALWAYS] AS ( expr )`), by column name, cut
/// from the CREATE TABLE's text.
fn generated_texts(sql: &str) -> Vec<(String, String)> {
    use crate::sql::lexer::{tokenize as lex, K};
    let Ok(toks) = lex(sql) else { return Vec::new() };
    let op = |i: usize, o: &str| toks.get(i).is_some_and(|t| t.k == K::Op && t.text == o);
    let Some(open) = (0..toks.len()).find(|&i| op(i, "(")) else { return Vec::new() };
    let mut out = Vec::new();
    let mut depth = 0;
    let mut item_start = open + 1;
    let mut i = open;
    while i < toks.len() {
        if op(i, "(") {
            depth += 1;
        } else if op(i, ")") {
            depth -= 1;
            if depth == 0 {
                break;
            }
        } else if depth == 1 && op(i, ",") {
            item_start = i + 1;
        } else if depth == 1 && toks[i].k == K::Word && toks[i].text.eq_ignore_ascii_case("AS") && op(i + 1, "(") {
            // The expression between this parenthesis and its match.
            let mut d = 0;
            let mut e = i + 1;
            while e < toks.len() {
                if op(e, "(") {
                    d += 1;
                } else if op(e, ")") {
                    d -= 1;
                    if d == 0 {
                        break;
                    }
                }
                e += 1;
            }
            if e < toks.len() {
                out.push((toks[item_start].text.clone(), sql[toks[i + 1].end..toks[e].start].trim().to_string()));
            }
            i = e;
        }
        i += 1;
    }
    out
}
