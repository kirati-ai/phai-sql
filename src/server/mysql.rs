//! MySQL's SQL turned into phai-sql's (SQLite's), following docs/dialect.md. Each rewrite is one
//! of the contract's rows; whatever can't be kept as MySQL means it is refused, never changed in
//! silence.
//!
//! Done here, on tokens:
//! - strings: `'...'` and `"..."` are both strings, with MySQL's backslash escapes; `` `x` `` is a
//!   name (rows 11)
//! - comments `#`, `-- `, `/* */`; `/*!NNNNN ... */` runs its contents, as MySQL 8 does
//! - `||` refused (row 12); `CONCAT(a, b)` as `(a || b)` (NULL if any is NULL, as MySQL)
//! - `LENGTH()` counts bytes, as MySQL's; `NOW()`, `CURDATE()`, `CURTIME()`, `UNIX_TIMESTAMP()` in
//!   UTC (row 19); `LCASE`/`UCASE`, `LOCATE`, `GROUP_CONCAT(x SEPARATOR s)`
//! - `START TRANSACTION`, `INSERT IGNORE`, `ON DUPLICATE KEY UPDATE ... VALUES(c)`,
//!   `TRUNCATE TABLE`
//! - `CREATE TABLE`: `AUTO_INCREMENT` (row 9), `ENUM` (row 8), `KEY` / `INDEX` / `UNIQUE KEY`
//!   inside it (made into CREATE INDEX after it), table options (`ENGINE`, row 21; charsets,
//!   row 22; collations, row 2), `COMMENT`, `ON UPDATE CURRENT_TIMESTAMP` refused (row 20)

use crate::error::{Error, Result};

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum K {
    Space,
    Word,
    /// `` `name` ``
    Name,
    /// A string literal, already in SQLite's form ('...' with '' for a quote).
    Str,
    Num,
    Param,
    /// The contents of `/*!NNNNN ... */`: tokens of their own, spliced in.
    Punct,
}

#[derive(Clone, Debug)]
pub(crate) struct Tok {
    pub(crate) k: K,
    pub(crate) t: String,
}

impl Tok {
    fn is(&self, w: &str) -> bool {
        self.k == K::Word && self.t.eq_ignore_ascii_case(w)
    }
}

fn unsupported(what: impl Into<String>) -> Error {
    Error::Unsupported(what.into())
}

fn syntax(what: impl Into<String>) -> Error {
    Error::Sql(what.into())
}

/// A MySQL string's contents (between its quotes) as a SQLite literal.
fn string_literal(raw: &str) -> String {
    let mut out = String::from("'");
    let mut it = raw.chars().peekable();
    while let Some(c) = it.next() {
        match c {
            '\\' => match it.next() {
                Some('0') => out.push('\0'),
                Some('\'') => out.push_str("''"),
                Some('"') => out.push('"'),
                Some('b') => out.push('\u{8}'),
                Some('n') => out.push('\n'),
                Some('r') => out.push('\r'),
                Some('t') => out.push('\t'),
                Some('Z') => out.push('\u{1a}'),
                Some('\\') => out.push('\\'),
                // LIKE's escapes keep their backslash, as MySQL keeps them.
                Some('%') => out.push_str("\\%"),
                Some('_') => out.push_str("\\_"),
                Some(o) => out.push(o),
                None => {}
            },
            '\'' => out.push_str("''"),
            o => out.push(o),
        }
    }
    out.push('\'');
    out
}

/// The digits of b'...' as a decimal number: up to 64 of them (BIT(64)), none read as 0.
fn bits(d: &str) -> Result<String> {
    if d.len() > 64 || !d.bytes().all(|x| x == b'0' || x == b'1') {
        return Err(syntax("b'...' takes up to 64 digits 0 and 1"));
    }
    Ok(d.bytes().fold(0u64, |n, x| (n << 1) | u64::from(x - b'0')).to_string())
}

/// The tokens of MySQL text. Comments go; `/*!NNNNN ... */` keeps its contents.
pub(crate) fn tokens(sql: &str) -> Result<Vec<Tok>> {
    let b = sql.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    let push = |out: &mut Vec<Tok>, k: K, t: &str| out.push(Tok { k, t: t.to_string() });
    while i < b.len() {
        let c = b[i];
        if c.is_ascii_whitespace() {
            let s = i;
            while i < b.len() && b[i].is_ascii_whitespace() {
                i += 1;
            }
            push(&mut out, K::Space, &sql[s..i]);
        } else if c == b'#' || (c == b'-' && b.get(i + 1) == Some(&b'-') && b.get(i + 2).is_none_or(|c| c.is_ascii_whitespace())) {
            while i < b.len() && b[i] != b'\n' {
                i += 1;
            }
            push(&mut out, K::Space, " ");
        } else if c == b'/' && b.get(i + 1) == Some(&b'*') {
            let end = sql[i + 2..].find("*/").map(|e| i + 2 + e).ok_or_else(|| syntax("unterminated comment"))?;
            if b.get(i + 2) == Some(&b'!') {
                // Executable: its version digits skipped, its contents read as SQL.
                let mut s = i + 3;
                while s < end && b[s].is_ascii_digit() {
                    s += 1;
                }
                push(&mut out, K::Space, " ");
                out.extend(tokens(&sql[s..end])?);
                push(&mut out, K::Space, " ");
            } else {
                push(&mut out, K::Space, " ");
            }
            i = end + 2;
        } else if (c == b'b' || c == b'B') && b.get(i + 1) == Some(&b'\'') {
            // b'0101': a bit-value literal (BIT columns' defaults, mysqldump's rows), a number here
            let end = sql[i + 2..].find('\'').map(|e| i + 2 + e).ok_or_else(|| syntax("unterminated b'...'"))?;
            push(&mut out, K::Num, &bits(&sql[i + 2..end])?);
            i = end + 1;
        } else if c == b'\'' || c == b'"' {
            let q = c;
            let mut j = i + 1;
            let mut raw = String::new();
            loop {
                let Some(&d) = b.get(j) else { return Err(syntax("unterminated string")) };
                if d == b'\\' && j + 1 < b.len() {
                    let n = sql[j + 1..].chars().next().expect("a char").len_utf8();
                    raw.push_str(&sql[j..j + 1 + n]);
                    j += 1 + n;
                } else if d == q && b.get(j + 1) == Some(&q) {
                    raw.push(q as char);
                    j += 2;
                } else if d == q {
                    break;
                } else {
                    let n = sql[j..].chars().next().expect("a char").len_utf8();
                    raw.push_str(&sql[j..j + n]);
                    j += n;
                }
            }
            push(&mut out, K::Str, &string_literal(&raw));
            i = j + 1;
        } else if c == b'`' {
            let mut j = i + 1;
            let mut name = String::new();
            loop {
                let Some(&d) = b.get(j) else { return Err(syntax("unterminated quoted name")) };
                if d == b'`' && b.get(j + 1) == Some(&b'`') {
                    name.push('`');
                    j += 2;
                } else if d == b'`' {
                    break;
                } else {
                    let n = sql[j..].chars().next().expect("a char").len_utf8();
                    name.push_str(&sql[j..j + n]);
                    j += n;
                }
            }
            out.push(Tok { k: K::Name, t: format!("\"{}\"", name.replace('"', "\"\"")) });
            i = j + 1;
        } else if c.is_ascii_digit() || (c == b'.' && b.get(i + 1).is_some_and(u8::is_ascii_digit)) {
            let s = i;
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'.' || ((b[i] == b'+' || b[i] == b'-') && matches!(b[i - 1], b'e' | b'E'))) {
                i += 1;
            }
            let n = &sql[s..i];
            // 0b0101, as b'0101'
            if let Some(d) = n.strip_prefix("0b").filter(|d| !d.is_empty() && d.bytes().all(|x| x == b'0' || x == b'1')) {
                push(&mut out, K::Num, &bits(d)?);
            } else {
                push(&mut out, K::Num, n);
            }
        } else if c.is_ascii_alphabetic() || c == b'_' || c == b'@' || c == b'$' || c >= 0x80 {
            let s = i;
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_' || b[i] == b'@' || b[i] == b'$' || b[i] == b'.' && s < i && b[s] == b'@' || b[i] >= 0x80) {
                i += 1;
            }
            push(&mut out, K::Word, &sql[s..i]);
        } else if c == b'?' {
            push(&mut out, K::Param, "?");
            i += 1;
        } else {
            let two = sql.get(i..i + 2).unwrap_or("");
            if ["||", "<=", ">=", "<>", "!=", "==", "<<", ">>", ":="].contains(&two) {
                push(&mut out, K::Punct, two);
                i += 2;
            } else {
                let n = sql[i..].chars().next().expect("a char").len_utf8();
                push(&mut out, K::Punct, &sql[i..i + n]);
                i += n;
            }
        }
    }
    Ok(out)
}

/// The statements of a text, split at `;` (inside CREATE TRIGGER, only after its END).
pub(crate) fn split(toks: Vec<Tok>) -> Vec<Vec<Tok>> {
    let mut out = Vec::new();
    let mut cur: Vec<Tok> = Vec::new();
    let mut depth = 0i32;
    let mut trigger = false;
    for t in toks {
        if t.k == K::Word {
            if t.is("TRIGGER") && cur.iter().filter(|t| t.k != K::Space).take(3).any(|t| t.is("CREATE")) {
                trigger = true;
            }
            if trigger && (t.is("BEGIN") || t.is("CASE")) {
                depth += 1;
            } else if trigger && t.is("END") {
                depth -= 1;
            }
        }
        if t.k == K::Punct && t.t == ";" && depth <= 0 {
            if cur.iter().any(|t| t.k != K::Space) {
                out.push(std::mem::take(&mut cur));
            }
            cur.clear();
            trigger = false;
            depth = 0;
            continue;
        }
        cur.push(t);
    }
    if cur.iter().any(|t| t.k != K::Space) {
        out.push(cur);
    }
    out
}

/// Tokens (after the rewrite of strings and names) as MySQL text again: names in backticks,
/// strings in MySQL's escapes.
pub(crate) fn mysql_text(toks: &[Tok]) -> String {
    toks.iter()
        .map(|t| match t.k {
            K::Name => format!("`{}`", t.t[1..t.t.len() - 1].replace("\"\"", "\"").replace('`', "``")),
            K::Str => {
                let inner = t.t[1..t.t.len() - 1].replace("''", "'");
                format!("'{}'", inner.replace('\\', "\\\\").replace('\'', "\\'"))
            }
            _ => t.t.clone(),
        })
        .collect::<String>()
        .trim()
        .to_string()
}

pub(crate) fn join(toks: &[Tok]) -> String {
    toks.iter().map(|t| t.t.as_str()).collect::<String>().trim().to_string()
}

/// The words of a statement, upper-cased, without spaces (to recognise its form).
pub(crate) fn words(toks: &[Tok]) -> Vec<String> {
    toks.iter().filter(|t| t.k != K::Space).map(|t| if t.k == K::Word { t.t.to_ascii_uppercase() } else { t.t.clone() }).collect()
}

/// Session values the rewrite puts in place of MySQL's functions about the connection.
pub(crate) struct Ctx<'a> {
    pub(crate) db: Option<&'a str>,
    pub(crate) user: &'a str,
    pub(crate) conn_id: u32,
    pub(crate) last_id: u64,
    pub(crate) version: &'a str,
    /// The statement writes (INSERT, UPDATE, REPLACE): divisions are checked for zero.
    pub(crate) write: bool,
}

fn lit(s: &str) -> Tok {
    Tok { k: K::Str, t: string_literal(s) }
}

fn word(s: &str) -> Tok {
    Tok { k: K::Word, t: s.to_string() }
}

fn space() -> Tok {
    Tok { k: K::Space, t: " ".into() }
}

fn punct(s: &str) -> Tok {
    Tok { k: K::Punct, t: s.to_string() }
}

fn sp() -> Tok {
    Tok { k: K::Space, t: " ".into() }
}

/// Index of the token closing the parenthesis opened at `open`.
fn close_of(t: &[Tok], open: usize) -> Result<usize> {
    let mut d = 0;
    for (i, x) in t.iter().enumerate().skip(open) {
        if x.k == K::Punct && x.t == "(" {
            d += 1;
        } else if x.k == K::Punct && x.t == ")" {
            d -= 1;
            if d == 0 {
                return Ok(i);
            }
        }
    }
    Err(syntax("a parenthesis is not closed"))
}

/// The next token that isn't space, from `i`.
fn next_solid(t: &[Tok], mut i: usize) -> Option<usize> {
    while i < t.len() {
        if t[i].k != K::Space {
            return Some(i);
        }
        i += 1;
    }
    None
}

/// Splits the tokens between `from` and `to` (exclusive) at top-level commas.
fn args(t: &[Tok], from: usize, to: usize) -> Vec<Vec<Tok>> {
    let mut out = vec![Vec::new()];
    let mut d = 0;
    for x in &t[from..to] {
        if x.k == K::Punct && x.t == "(" {
            d += 1;
        } else if x.k == K::Punct && x.t == ")" {
            d -= 1;
        }
        if d == 0 && x.k == K::Punct && x.t == "," {
            out.push(Vec::new());
        } else {
            out.last_mut().expect("one").push(x.clone());
        }
    }
    out
}

/// One statement of MySQL's dialect as phai-sql's statements (a CREATE TABLE with indexes
/// inside becomes several).
/// `db.table` and `db.table.column` naming the current database: the database part goes (MySQL
/// allows it anywhere; to SQLite it would be an attached schema). Another database's name stays,
/// and SQLite then answers that there is no such database: queries across databases aren't
/// done here.
pub(crate) fn strip_current_db(mut t: Vec<Tok>, db: Option<&str>) -> Vec<Tok> {
    let Some(db) = db else { return t };
    let mut i = 0;
    while i + 2 < t.len() {
        let names_db = matches!(t[i].k, K::Word | K::Name) && t[i].t.trim_matches('"').replace("\"\"", "\"").eq_ignore_ascii_case(db);
        let qualifies = t[i + 1].k == K::Punct && t[i + 1].t == "." && matches!(t[i + 2].k, K::Word | K::Name);
        let after_dot = i > 0 && t[i - 1].t == ".";
        if names_db && qualifies && !after_dot {
            t.drain(i..i + 2);
            continue;
        }
        i += 1;
    }
    t
}

/// MySQL's compound SELECT with its parts in parentheses (`(SELECT ...) UNION (SELECT ...)
/// ORDER BY ...`), which SQLite's grammar doesn't take: each part becomes `SELECT * FROM (SELECT
/// ...)`, the same rows.
fn compound_parts(t: &mut Vec<Tok>) -> Result<()> {
    let mut i = 0;
    let mut depth = 0i32;
    // The last solid word at the top level: a part may start the statement or follow
    // UNION / INTERSECT / EXCEPT [ALL | DISTINCT].
    let mut after_op = true;
    while i < t.len() {
        if t[i].k == K::Space {
            i += 1;
            continue;
        }
        if depth == 0 && t[i].t == "(" && after_op {
            let close = close_of(t, i)?;
            let inner = next_solid(t, i + 1).map(|j| t[j].t.to_ascii_uppercase()).unwrap_or_default();
            if (inner == "SELECT" || inner == "WITH") && close > i {
                t.splice(i..i, [word("SELECT"), space(), word("*"), space(), word("FROM"), space()]);
                i = close + 6 + 1;
                after_op = false;
                continue;
            }
        }
        if t[i].t == "(" {
            depth += 1;
        } else if t[i].t == ")" {
            depth -= 1;
        }
        if depth == 0 {
            let u = t[i].t.to_ascii_uppercase();
            after_op = t[i].k == K::Word && matches!(u.as_str(), "UNION" | "INTERSECT" | "EXCEPT" | "ALL" | "DISTINCT") && (after_op || matches!(u.as_str(), "UNION" | "INTERSECT" | "EXCEPT"));
        }
        i += 1;
    }
    Ok(())
}

mod dates;
mod decimals;
mod limits;
mod types;
mod updates;
pub(crate) use dates::{kind as store_kind, store_values, Store};
pub(crate) use limits::{info_of as limit_info, order_limit};
pub(crate) use decimals::concat_decimals;
pub(crate) use types::{result_types, signed_casts, Ty};

/// The DECIMAL scale of the column `col` (named with `q`, a table, or alone) among the tables a
/// statement names: None when it isn't a DECIMAL, or the tables named disagree.
pub(crate) fn decimal_scale(db: &crate::Database, st: &[Tok], q: Option<&str>, col: &str) -> Option<u8> {
    let of = |t: &crate::schema::Table| t.columns.iter().find(|c| c.name.eq_ignore_ascii_case(col)).map(|c| super::origin::decimal_of(&c.decl_type).map(|(_, s)| s));
    if let Some(t) = q.and_then(|q| db.table(q)) {
        return of(&t).flatten();
    }
    let mut found: Option<Option<u8>> = None;
    let mut seen: Vec<String> = Vec::new();
    for x in st.iter().filter(|x| matches!(x.k, K::Word | K::Name)) {
        let n = x.t.trim_matches(['"', '`']);
        if seen.iter().any(|s| s.eq_ignore_ascii_case(n)) {
            continue;
        }
        seen.push(n.to_string());
        if let Some(s) = db.table(n).as_ref().and_then(of) {
            if found.is_some_and(|f| f != s) {
                return None;
            }
            found = Some(s);
        }
    }
    found.flatten()
}
pub(crate) use updates::{having_alone, left_to_right, on_update, MARK as ON_UPDATE_MARK};

/// An index's name as MySQL knows it: without the `table.` its file name starts with (the name a
/// MySQL KEY gets, see create_table); an older file's own name as it is.
pub(crate) fn key_name(table: &str, index: &str) -> String {
    match index.get(..table.len() + 1) {
        Some(p) if p.len() == table.len() + 1 && p[..table.len()].eq_ignore_ascii_case(table) && p.ends_with('.') => index[table.len() + 1..].to_string(),
        _ => index.to_string(),
    }
}

/// A locking read, `SELECT ... FOR UPDATE` / `FOR SHARE` / `LOCK IN SHARE MODE` (with `OF t`):
/// the words taken off; whether there were. The server then takes the write lock before the read
/// inside a transaction (phai-sql locks the file, not rows), so another connection waits as it
/// would for MySQL's row lock, and reads what was committed (docs/dialect.md, 15). NOWAIT and
/// SKIP LOCKED are refused (another connection's answer would not be MySQL's).
pub(crate) fn locking_read(t: &mut Vec<Tok>) -> Result<bool> {
    let Some(f) = next_solid(t, 0) else { return Ok(false) };
    if !(t[f].is("SELECT") || t[f].is("WITH") || t[f].t == "(") {
        return Ok(false);
    }
    let mut d = 0i32;
    let mut at = None;
    for i in 0..t.len() {
        if t[i].k == K::Punct && t[i].t == "(" {
            d += 1;
        } else if t[i].k == K::Punct && t[i].t == ")" {
            d -= 1;
        } else if d == 0 && ((t[i].is("FOR") && next_solid(t, i + 1).is_some_and(|j| t[j].is("UPDATE") || t[j].is("SHARE"))) || (t[i].is("LOCK") && next_solid(t, i + 1).is_some_and(|j| t[j].is("IN")))) {
            at = Some(i);
        }
    }
    let Some(at) = at else { return Ok(false) };
    if t[at..].iter().any(|x| x.is("NOWAIT") || x.is("SKIP")) {
        return Err(unsupported("FOR UPDATE NOWAIT / SKIP LOCKED"));
    }
    t.truncate(at);
    Ok(true)
}

/// An argument of CONCAT / CONCAT_WS made text as MySQL makes it, not as SQLite's || does (a
/// REAL 7.0 is `7` in MySQL, `7.0` in SQLite): a string as it is, a whole number as it is, a
/// decimal literal as written (MySQL keeps 2.50's digits), anything else through phai_text
/// (src/sql/mysqlfn.rs).
fn as_text(solid: Vec<Tok>) -> Vec<Tok> {
    match solid.as_slice() {
        [x] if x.k == K::Str => solid,
        [x] if x.k == K::Num && x.t.bytes().all(|b| b.is_ascii_digit()) => solid,
        [x] if x.k == K::Num && x.t.bytes().all(|b| b.is_ascii_digit() || b == b'.') => vec![Tok { k: K::Str, t: format!("'{}'", x.t) }],
        // Already text: a DECIMAL column (mysql/decimals.rs).
        [x, ..] if x.k == K::Word && x.t.eq_ignore_ascii_case("phai_decimal") => solid,
        _ => {
            let mut r = vec![word("phai_text"), punct("(")];
            r.extend(solid);
            r.push(punct(")"));
            r
        }
    }
}

pub(crate) fn translate(toks: Vec<Tok>, cx: &Ctx) -> Result<Vec<String>> {
    let toks = strip_current_db(toks, cx.db);
    // Phai's own table is not the client's: answered as a table that isn't there.
    if toks.iter().any(|x| matches!(x.k, K::Word | K::Name) && x.t.trim_matches(['"', '`']).eq_ignore_ascii_case(super::SETTINGS_TABLE)) {
        return Err(Error::Sql(format!("no such table: {}", super::SETTINGS_TABLE)));
    }
    let w0 = toks.iter().find(|t| t.k != K::Space).map(|t| t.t.to_ascii_uppercase()).unwrap_or_default();
    let cx = &Ctx { write: matches!(w0.as_str(), "INSERT" | "UPDATE" | "REPLACE"), ..*cx };
    let mut t = expressions(toks, cx)?;
    compound_parts(&mut t)?;
    updates::update_join(&mut t)?;
    let w = words(&t);
    let first = |n: usize| w.get(n).map(String::as_str).unwrap_or("");
    // START TRANSACTION [READ WRITE | READ ONLY | WITH CONSISTENT SNAPSHOT], BEGIN WORK.
    if (first(0) == "START" && first(1) == "TRANSACTION") || (first(0) == "BEGIN" && (first(1) == "WORK" || first(1).is_empty())) {
        if w.iter().any(|x| x == "ONLY") {
            return Err(unsupported("START TRANSACTION READ ONLY"));
        }
        return Ok(vec!["BEGIN".into()]);
    }
    if (first(0) == "COMMIT" || first(0) == "ROLLBACK") && first(1) == "WORK" {
        return Ok(vec![first(0).to_string()]);
    }
    if first(0) == "TRUNCATE" {
        let name = t.iter().filter(|x| x.k != K::Space).nth(if first(1) == "TABLE" { 2 } else { 1 }).ok_or_else(|| syntax("TRUNCATE needs a table"))?.t.clone();
        // MySQL's TRUNCATE also starts AUTO_INCREMENT over.
        return Ok(vec![format!("DELETE FROM {name}"), format!("DELETE FROM sqlite_sequence WHERE name = {}", string_literal(name.trim_matches('"')))]);
    }
    if first(0) == "INSERT" && first(1) == "IGNORE" {
        let i = t.iter().position(|x| x.is("IGNORE")).expect("seen");
        t[i] = Tok { k: K::Word, t: "OR IGNORE".into() };
    }
    if first(0) == "INSERT" || first(0) == "REPLACE" {
        duplicate_key(&mut t)?;
    }
    // CREATE [DEFINER = ...] TRIGGER t ... FOR EACH ROW <one statement | BEGIN ... END>: the
    // DEFINER dropped, one statement put in BEGIN ... END as SQLite's triggers need.
    if first(0) == "CREATE" && w.iter().take(8).any(|x| x == "TRIGGER") {
        let at = t.iter().position(|x| x.is("TRIGGER")).expect("seen");
        let mut out: Vec<Tok> = vec![word("CREATE"), sp()];
        out.extend(t[at..].iter().cloned());
        let fer = (0..out.len()).find(|&i| out[i].is("FOR") && next_solid(&out, i + 1).is_some_and(|j| out[j].is("EACH"))).ok_or_else(|| syntax("CREATE TRIGGER needs FOR EACH ROW"))?;
        let row = next_solid(&out, next_solid(&out, fer + 1).expect("EACH") + 1).filter(|&j| out[j].is("ROW")).ok_or_else(|| syntax("CREATE TRIGGER needs FOR EACH ROW"))?;
        let first_body = next_solid(&out, row + 1).ok_or_else(|| syntax("a trigger needs a body"))?;
        if out[first_body].is("FOLLOWS") || out[first_body].is("PRECEDES") {
            return Err(unsupported("FOLLOWS / PRECEDES in a trigger"));
        }
        if !out[first_body].is("BEGIN") {
            out.insert(first_body, sp());
            out.insert(first_body, word("BEGIN"));
            out.push(punct(";"));
            out.push(sp());
            out.push(word("END"));
        } else if out.iter().any(|x| x.is("DECLARE") || x.is("SIGNAL") || x.is("LOOP") || x.is("WHILE")) {
            return Err(unsupported("MySQL's compound statements in a trigger (DECLARE, SIGNAL, loops)"));
        }
        return Ok(vec![join(&out)]);
    }
    if first(0) == "CREATE" && w.iter().take(24).any(|x| x == "VIEW") && w.iter().position(|x| x == "VIEW").is_some_and(|v| w[1..v].iter().all(|x| matches!(x.as_str(), "ALGORITHM" | "=" | "UNDEFINED" | "MERGE" | "TEMPTABLE" | "DEFINER" | "SQL" | "SECURITY" | "INVOKER" | "OR" | "REPLACE" | "@" | "CURRENT_USER") || x.starts_with('"') || x.starts_with('@') || x.starts_with('`'))) {
        return create_view(t);
    }
    if first(0) == "CREATE" && (first(1) == "TABLE" || (first(1) == "TEMPORARY" && first(2) == "TABLE")) {
        return create_table(t);
    }
    if first(0) == "CREATE" && first(1) == "DATABASE" || first(0) == "CREATE" && first(1) == "SCHEMA" {
        return Err(unsupported("CREATE DATABASE here (the server handles it)"));
    }
    Ok(vec![join(&t)])
}

/// Rewrites inside expressions, anywhere in a statement.
fn expressions(toks: Vec<Tok>, cx: &Ctx) -> Result<Vec<Tok>> {
    let mut t = toks;
    let mut i = 0;
    while i < t.len() {
        if t[i].k == K::Punct && t[i].t == "||" {
            return Err(unsupported("|| (in MySQL it is OR, in SQLite it joins text): write OR, or CONCAT()"));
        }
        // `/` divides as reals, as MySQL's does (7 / 2 is 3.5, not 3): `a * 1.0 / b` keeps the
        // precedence, * and / being one level, left to right (docs/dialect.md, 4). In a write,
        // the divisor is checked too: MySQL's strict mode refuses a division by zero there (5).
        if t[i].k == K::Punct && t[i].t == "/" {
            t.splice(i..=i, [punct("*"), sp(), Tok { k: K::Num, t: "1.0".into() }, sp(), word("/")]);
            i += 5;
            if cx.write {
                if let Some(end) = operand_end(&t, i)? {
                    let start = next_solid(&t, i).expect("an operand");
                    t.insert(end, punct(")"));
                    t.splice(start..start, [word("phai_nonzero"), punct("(")]);
                }
            }
            continue;
        }
        // MySQL's unary BINARY (compare as bytes): text is compared as bytes here already.
        if t[i].is("BINARY") {
            let prev = t[..i].iter().rposition(|x| x.k != K::Space).map(|p| &t[p]);
            let operator_place = prev.is_none_or(|p| p.k == K::Punct && p.t != ")" || ["SELECT", "BY", "WHERE", "AND", "OR", "NOT", "ON", "DISTINCT", "HAVING", "WHEN", "THEN", "ELSE", "IN", "LIKE", "IS"].iter().any(|w| p.is(w)));
            let next_ok = next_solid(&t, i + 1).is_some_and(|n| t[n].t != ")" && t[n].t != ",");
            if operator_place && next_ok {
                t.remove(i);
                continue;
            }
        }
        // CHARACTER SET x / CHARSET x inside an expression (CAST(x AS CHAR CHARACTER SET utf8)):
        // text is UTF-8 here; anything else is refused.
        if t[i].is("CHARACTER") || t[i].is("CHARSET") {
            let set = if t[i].is("CHARACTER") { next_solid(&t, i + 1).filter(|&j| t[j].is("SET")) } else { Some(i) };
            let v = set.and_then(|j| next_solid(&t, j + 1)).and_then(|v| if t[v].t == "=" { next_solid(&t, v + 1) } else { Some(v) });
            if let Some(v) = v {
                let name = t[v].t.trim_matches('\'').to_ascii_lowercase();
                if !(name.starts_with("utf8") || name == "binary") {
                    return Err(unsupported(format!("CHARACTER SET {name} (only utf8mb4)")));
                }
                t.drain(i..=v);
                continue;
            }
        }
        // CONVERT(x USING utf8mb4): x.
        if t[i].is("CONVERT") {
            if let Some(open) = next_solid(&t, i + 1).filter(|&j| t[j].t == "(") {
                let close = close_of(&t, open)?;
                if let Some(u) = (open..close).find(|&k| t[k].is("USING")) {
                    let name = next_solid(&t, u + 1).map(|k| t[k].t.to_ascii_lowercase()).unwrap_or_default();
                    if !name.starts_with("utf8") {
                        return Err(unsupported(format!("CONVERT ... USING {name} (only utf8mb4)")));
                    }
                    let inner: Vec<Tok> = t[open + 1..u].to_vec();
                    let mut r = vec![punct("(")];
                    r.extend(inner);
                    r.push(punct(")"));
                    t.splice(i..=close, r);
                    continue;
                }
            }
        }
        // A character set introducer before a string (`_utf8mb4'x'`, `_latin1 ''`, `_binary 'x'`):
        // utf8 ones dropped; latin1 / ascii dropped when the string is ASCII (the same bytes),
        // refused otherwise; _binary makes the string's bytes a BLOB, as MySQL's binary string.
        if t[i].k == K::Word && t[i].t.starts_with('_') {
            if let Some(v) = next_solid(&t, i + 1).filter(|&j| t[j].k == K::Str) {
                let cs = t[i].t[1..].to_ascii_lowercase();
                match cs.as_str() {
                    "utf8" | "utf8mb4" | "utf8mb3" => {
                        t.drain(i..v);
                        continue;
                    }
                    "latin1" | "ascii" => {
                        if !t[v].t.is_ascii() {
                            return Err(unsupported(format!("a _{cs} string with characters past ASCII (only utf8mb4)")));
                        }
                        t.drain(i..v);
                        continue;
                    }
                    "binary" => {
                        let inner = t[v].t[1..t[v].t.len() - 1].replace("''", "'");
                        let hex: String = inner.bytes().map(|b| format!("{b:02x}")).collect();
                        t[v] = word(&format!("x'{hex}'"));
                        t.drain(i..v);
                        continue;
                    }
                    _ => {}
                }
            }
        }
        // COLLATE utf8mb4_bin: BINARY. A case-insensitive one (_ci): NOCASE, which folds only
        // ASCII letters (docs/dialect.md, 2).
        if t[i].is("COLLATE") {
            if let Some(v) = next_solid(&t, i + 1) {
                let name = t[v].t.trim_matches(|c| c == '\'' || c == '"').to_ascii_lowercase();
                if name.starts_with("utf8") || name == "binary" {
                    t[v] = word(if name.ends_with("_ci") { "NOCASE" } else { "BINARY" });
                }
            }
        }
        // Query cache hints (mysqldump's SELECT /*!40001 SQL_NO_CACHE */): there is no cache.
        if t[i].is("SQL_NO_CACHE") || t[i].is("SQL_CACHE") {
            t.remove(i);
            continue;
        }
        if t[i].is("SQL_CALC_FOUND_ROWS") {
            return Err(unsupported("SQL_CALC_FOUND_ROWS"));
        }
        // a DIV b: MySQL's integer division, truncating toward zero (NULL for a zero divisor), as
        // CAST(a / b AS INTEGER) does with the real division above.
        // a % b, a MOD b: MySQL's remainder, of fractions too (phai_mod, src/sql/mysqlfn.rs);
        // SQLite's % takes both sides as integers (0.13 % 7 would be 0).
        if (t[i].k == K::Punct && t[i].t == "%") || (t[i].is("MOD") && !next_solid(&t, i + 1).is_some_and(|j| t[j].t == "(")) {
            let ls = term_start(&t, i).ok_or_else(|| unsupported("% whose left side can't be told"))?;
            let re = operand_end(&t, i + 1)?.ok_or_else(|| unsupported("% whose right side can't be told"))?;
            let left: Vec<Tok> = t[ls..i].to_vec();
            let right: Vec<Tok> = t[i + 1..re].to_vec();
            let mut r = vec![word("phai_mod"), punct("(")];
            let n = left.len();
            r.extend(left);
            r.push(punct(","));
            r.extend(right);
            r.push(punct(")"));
            t.splice(ls..re, r);
            // The right side is looked at next (it may hold more to rewrite; the left one was).
            i = ls + 2 + n + 1;
            continue;
        }
        if t[i].is("MOD") {
            t[i] = word("phai_mod");
        }
        if t[i].is("DIV") {
            let ls = term_start(&t, i).ok_or_else(|| unsupported("DIV whose left side can't be told"))?;
            let re = operand_end(&t, i + 1)?.ok_or_else(|| unsupported("DIV whose right side can't be told"))?;
            let left: Vec<Tok> = t[ls..i].to_vec();
            let right: Vec<Tok> = t[i + 1..re].to_vec();
            let mut r = vec![word("CAST"), punct("("), punct("(")];
            r.extend(left);
            r.extend([punct(")"), sp(), punct("*"), sp(), Tok { k: K::Num, t: "1.0".into() }, sp(), word("/"), sp(), punct("(")]);
            r.extend(right);
            r.extend([punct(")"), sp(), word("AS"), sp(), word("INTEGER"), punct(")")]);
            let n = r.len();
            t.splice(ls..re, r);
            i = ls + n;
            continue;
        }
        if t[i].k == K::Word {
            let call = next_solid(&t, i + 1).filter(|&j| t[j].k == K::Punct && t[j].t == "(");
            let up = t[i].t.to_ascii_uppercase();
            if let Some(open) = call {
                let close = close_of(&t, open)?;
                let empty = next_solid(&t, open + 1) == Some(close);
                let replace: Option<Vec<Tok>> = match up.as_str() {
                    "CONCAT" if !empty => {
                        let parts = args(&t, open + 1, close);
                        // Parentheses only where they change something: around an argument of more
                        // than one token or group, and around the whole unless it stands alone
                        // between ( or , and ) or , (|| binds tighter than all but COLLATE and
                        // the unary operators). So the text given back as CONCAT, and taken again,
                        // comes out the same.
                        let alone = i.checked_sub(1).and_then(|p| t[..=p].iter().rposition(|x| x.k != K::Space)).is_some_and(|p| t[p].t == "(" || t[p].t == ",")
                            && next_solid(&t, close + 1).is_some_and(|n| t[n].t == ")" || t[n].t == ",");
                        let mut r = Vec::new();
                        if !alone {
                            r.push(punct("("));
                        }
                        for (k, a) in parts.into_iter().enumerate() {
                            if k > 0 {
                                // A word, not punctuation: the check for a written || passes it by.
                                r.extend([sp(), word("||"), sp()]);
                            }
                            let solid: Vec<Tok> = a.into_iter().skip_while(|x| x.k == K::Space).collect();
                            let solid: Vec<Tok> = {
                                let end = solid.iter().rposition(|x| x.k != K::Space).map_or(0, |e| e + 1);
                                solid[..end].to_vec()
                            };
                            // A number becomes text as MySQL writes it, not as SQLite's || does
                            // (a REAL 7.0 is `7` in MySQL, `7.0` in SQLite): a string as it is, a
                            // decimal literal as written (MySQL keeps 2.50's digits), anything
                            // else through phai_text (src/sql/mysqlfn.rs).
                            r.extend(as_text(solid));
                        }
                        if !alone {
                            r.push(punct(")"));
                        }
                        Some(r)
                    }
                    // CONCAT_WS: SQLite's concat_ws (NULLs skipped, as MySQL), each argument as
                    // MySQL writes it into text, as for CONCAT.
                    "CONCAT_WS" if !empty => {
                        let mut r = vec![word("concat_ws"), punct("(")];
                        for (k, a) in args(&t, open + 1, close).into_iter().enumerate() {
                            if k > 0 {
                                r.extend([punct(","), sp()]);
                            }
                            let solid: Vec<Tok> = a.into_iter().skip_while(|x| x.k == K::Space).collect();
                            let end = solid.iter().rposition(|x| x.k != K::Space).map_or(0, |e| e + 1);
                            r.extend(as_text(solid[..end].to_vec()));
                        }
                        r.push(punct(")"));
                        Some(r)
                    }
                    "LENGTH" | "OCTET_LENGTH" => {
                        t[i].t = "octet_length".into();
                        None
                    }
                    "CHAR_LENGTH" | "CHARACTER_LENGTH" => {
                        t[i].t = "length".into();
                        None
                    }
                    "LCASE" => {
                        t[i].t = "lower".into();
                        None
                    }
                    "UCASE" => {
                        t[i].t = "upper".into();
                        None
                    }
                    "NOW" | "CURRENT_TIMESTAMP" | "LOCALTIME" | "LOCALTIMESTAMP" | "SYSDATE" if empty => Some(vec![word("datetime"), punct("("), lit("now"), punct(")")]),
                    "CURDATE" | "CURRENT_DATE" if empty => Some(vec![word("date"), punct("("), lit("now"), punct(")")]),
                    "CURTIME" | "CURRENT_TIME" if empty => Some(vec![word("time"), punct("("), lit("now"), punct(")")]),
                    // Seconds since 1970 UTC: 'now' and a date written are in the server's time
                    // zone, as MySQL reads them in the session's, so the zone comes off.
                    "UNIX_TIMESTAMP" if empty => Some(tokens("(unixepoch() - phai_tz_offset())")?),
                    // UTC's time whatever the server's zone.
                    "UTC_TIMESTAMP" if empty => Some(tokens("datetime(unixepoch() - phai_tz_offset(), 'unixepoch')")?),
                    "UTC_DATE" if empty => Some(tokens("date(unixepoch() - phai_tz_offset(), 'unixepoch')")?),
                    "UTC_TIME" if empty => Some(tokens("time(unixepoch() - phai_tz_offset(), 'unixepoch')")?),
                    "UNIX_TIMESTAMP" => {
                        let a = args(&t, open + 1, close).remove(0);
                        let mut r = vec![punct("("), word("unixepoch"), punct("(")];
                        r.extend(a);
                        r.extend([punct(")"), sp(), punct("-"), sp(), word("phai_tz_offset"), punct("("), punct(")"), punct(")")]);
                        Some(r)
                    }
                    "LOCATE" => {
                        let a = args(&t, open + 1, close);
                        if a.len() != 2 {
                            return Err(unsupported("LOCATE with a start position"));
                        }
                        let mut r = vec![word("instr"), punct("(")];
                        r.extend(a[1].clone());
                        r.push(punct(","));
                        r.extend(a[0].clone());
                        r.push(punct(")"));
                        Some(r)
                    }
                    "GROUP_CONCAT" if !empty => {
                        // GROUP_CONCAT([DISTINCT] x [, y ...] [ORDER BY ...] [SEPARATOR s]) as
                        // SQLite's group_concat([DISTINCT] x', s ORDER BY ...):
                        // - the expressions made text as MySQL makes them (as_text: ROUND's 1.0
                        //   is `1`); several are joined (MySQL concatenates them, where SQLite
                        //   would take the second as the separator; a NULL in any skips the
                        //   row in both);
                        // - the separator before ORDER BY (after it, SQLite would read it as a
                        //   second ORDER BY term); none written is MySQL's `,`, SQLite's too.
                        let sep = updates::top(&t, open + 1, close, |x| x.is("SEPARATOR"));
                        let s = match sep {
                            Some(sep) => Some(next_solid(&t, sep + 1).filter(|&k| k < close && t[k].k == K::Str).ok_or_else(|| syntax("SEPARATOR needs a string"))?),
                            None => None,
                        };
                        let body_end = sep.unwrap_or(close);
                        let order = updates::top(&t, open + 1, body_end, |x| x.is("ORDER"));
                        let mut from = next_solid(&t, open + 1).unwrap_or(close);
                        let distinct = from < body_end && t[from].is("DISTINCT");
                        if distinct {
                            from = next_solid(&t, from + 1).unwrap_or(close);
                        }
                        let expr_end = order.unwrap_or(body_end);
                        let mut r = vec![t[i].clone(), punct("(")];
                        if distinct {
                            r.extend([word("DISTINCT"), sp()]);
                        }
                        let parts = args(&t, from, expr_end);
                        let several = parts.len() > 1;
                        if several {
                            r.push(punct("("));
                        }
                        for (k, a) in parts.into_iter().enumerate() {
                            if k > 0 {
                                r.extend([sp(), word("||"), sp()]);
                            }
                            let solid: Vec<Tok> = a.into_iter().skip_while(|x| x.k == K::Space).collect();
                            let end = solid.iter().rposition(|x| x.k != K::Space).map_or(0, |e| e + 1);
                            r.extend(as_text(solid[..end].to_vec()));
                        }
                        if several {
                            r.push(punct(")"));
                        }
                        if let Some(s) = s {
                            r.push(punct(","));
                            r.push(t[s].clone());
                        }
                        if let Some(o) = order {
                            r.push(sp());
                            r.extend(t[o..body_end].iter().cloned());
                            while r.last().is_some_and(|x| x.k == K::Space) {
                                r.pop();
                            }
                        }
                        r.push(punct(")"));
                        Some(r)
                    }
                    "DATABASE" | "SCHEMA" if empty => Some(vec![cx.db.map_or(word("NULL"), lit)]),
                    "USER" | "CURRENT_USER" | "SESSION_USER" | "SYSTEM_USER" if empty => Some(vec![lit(&format!("{}@localhost", cx.user))]),
                    "VERSION" if empty => Some(vec![lit(cx.version)]),
                    // No roles here: MySQL says NONE when a session has none.
                    "CURRENT_ROLE" if empty => Some(vec![lit("NONE")]),
                    "CONNECTION_ID" if empty => Some(vec![Tok { k: K::Num, t: cx.conn_id.to_string() }]),
                    "LAST_INSERT_ID" if empty => Some(vec![Tok { k: K::Num, t: cx.last_id.to_string() }]),
                    "RAND" if empty => Some(tokens("((random() & 9007199254740991) / 9007199254740992.0)")?),
                    // DATE_ADD(d, INTERVAL n unit), DATE_SUB, ADDDATE, SUBDATE (also with a number
                    // of days, ADDDATE(d, n)): phai_date_add(d, n, 'UNIT'), n negated to go back
                    // (src/sql/mysqlfn.rs). The units of one number only; DAY_HOUR and the like
                    // are refused.
                    "DATE_ADD" | "DATE_SUB" | "ADDDATE" | "SUBDATE" if !empty => {
                        let parts = args(&t, open + 1, close);
                        if parts.len() != 2 {
                            return Err(syntax(format!("{up} needs a date and an INTERVAL")));
                        }
                        let solid: Vec<Tok> = parts[1].iter().filter(|x| x.k != K::Space).cloned().collect();
                        let (amount, unit) = if solid.first().is_some_and(|x| x.is("INTERVAL")) {
                            let unit = solid.last().filter(|x| x.k == K::Word && solid.len() >= 3).ok_or_else(|| syntax("INTERVAL needs an amount and a unit"))?;
                            let u = unit.t.to_ascii_uppercase();
                            if !matches!(u.as_str(), "SECOND" | "MINUTE" | "HOUR" | "DAY" | "WEEK" | "MONTH" | "QUARTER" | "YEAR") {
                                return Err(unsupported(format!("INTERVAL ... {u}")));
                            }
                            let first = parts[1].iter().position(|x| x.is("INTERVAL")).expect("seen") + 1;
                            let last = parts[1].iter().rposition(|x| x.k == K::Word && x.t == unit.t).expect("seen");
                            (parts[1][first..last].to_vec(), u)
                        } else if up == "ADDDATE" || up == "SUBDATE" {
                            (parts[1].clone(), "DAY".to_string())
                        } else {
                            return Err(syntax(format!("{up} needs an INTERVAL")));
                        };
                        let mut r = vec![word("phai_date_add"), punct("(")];
                        r.extend(parts[0].iter().cloned());
                        r.push(punct(","));
                        let back = up == "DATE_SUB" || up == "SUBDATE";
                        if back {
                            r.extend([punct("-"), punct("(")]);
                        }
                        r.extend(amount);
                        if back {
                            r.push(punct(")"));
                        }
                        r.extend([punct(","), sp(), lit(&unit), punct(")")]);
                        Some(r)
                    }
                    // CAST(x AS SIGNED / UNSIGNED): MySQL rounds a number (a DECIMAL half away from
                    // zero, a DOUBLE half to even) and reads a text's leading integer; SQLite would
                    // keep 2.5 as it is (SIGNED is no type of its own there). phai_signed does
                    // MySQL's, told what x is (mysqlfn.rs): the server's pass with the tables
                    // (mysql/types.rs `signed_casts`) has already written those whose x it could
                    // type; here x is a literal, or not known. CAST(x AS DECIMAL(p,s)): rounded to s
                    // digits as MySQL's, past p its nearest end (MySQL's warning's value).
                    "CAST" if !empty => {
                        let mut d = 0i32;
                        let at = (open + 1..close).find(|&k| {
                            match (&t[k].k, t[k].t.as_str()) {
                                (K::Punct, "(") => d += 1,
                                (K::Punct, ")") => d -= 1,
                                _ => {}
                            }
                            d == 0 && t[k].is("AS")
                        });
                        let ty: Vec<&Tok> = at.map(|a| t[a + 1..close].iter().filter(|x| x.k != K::Space).collect()).unwrap_or_default();
                        let inner: Vec<Tok> = at.map(|a| t[open + 1..a].to_vec()).unwrap_or_default();
                        match (at, ty.first()) {
                            (Some(_), Some(w)) if w.is("SIGNED") || w.is("UNSIGNED") => {
                                let solid: Vec<&Tok> = inner.iter().filter(|x| x.k != K::Space).collect();
                                let how = match solid.as_slice() {
                                    [x] | [_, x] if x.k == K::Num && (solid.len() == 1 || solid[0].t == "-") => {
                                        if x.t.contains(['e', 'E']) && !x.t.starts_with("0x") {
                                            2
                                        } else {
                                            1
                                        }
                                    }
                                    [x] if x.k == K::Str => 0,
                                    [x] if x.is("NULL") => 1,
                                    _ => 3,
                                };
                                let mut r = vec![word("phai_signed"), punct("(")];
                                r.extend(inner);
                                r.extend([punct(","), Tok { k: K::Num, t: how.to_string() }, punct(","), Tok { k: K::Num, t: u8::from(w.is("UNSIGNED")).to_string() }, punct(")")]);
                                Some(r)
                            }
                            (Some(_), Some(w)) if w.is("DECIMAL") || w.is("DEC") || w.is("FIXED") => {
                                let text: String = ty.iter().map(|x| x.t.as_str()).collect();
                                let (p, s) = super::origin::decimal_of(&text).ok_or_else(|| unsupported(format!("CAST AS {text}: past DECIMAL(65,30), or not a DECIMAL MySQL reads")))?;
                                let mut r = vec![word("phai_store_decimal"), punct("(")];
                                r.extend(inner);
                                for x in [p.to_string(), s.to_string(), "''".to_string(), "1".to_string()] {
                                    r.push(punct(","));
                                    r.push(Tok { k: if x == "''" { K::Str } else { K::Num }, t: x });
                                }
                                r.push(punct(")"));
                                Some(r)
                            }
                            _ => None,
                        }
                    }
                    _ => None,
                };
                if let Some(r) = replace {
                    let n = r.len();
                    t.splice(i..=close, r);
                    // CONCAT's, GROUP_CONCAT's, DATE_ADD's and CAST's arguments are looked at
                    // again (they may hold more to rewrite).
                    if !matches!(up.as_str(), "CONCAT" | "CONCAT_WS" | "GROUP_CONCAT" | "DATE_ADD" | "DATE_SUB" | "ADDDATE" | "SUBDATE" | "CAST") {
                        i += n;
                    } else {
                        i += 1;
                    }
                    continue;
                }
            } else if matches!(up.as_str(), "CURRENT_DATE" | "CURRENT_TIME" | "CURRENT_TIMESTAMP") {
                // As in SQLite (UTC): the same words.
            }
        }
        i += 1;
    }
    Ok(t)
}

/// Where the left side of the `*`, `/`, `%`, DIV or MOD at `i` starts: MySQL's operators of one
/// level, left to right (`a * b DIV c` is `(a * b) DIV c`), so it runs back over the operands and
/// operators of that level before it.
fn term_start(t: &[Tok], i: usize) -> Option<usize> {
    let mut s = operand_start(t, i)?;
    while let Some(p) = t[..s].iter().rposition(|x| x.k != K::Space) {
        // (A `/` already rewritten is a word: `* 1.0 /`.)
        let same_level = (t[p].k != K::Str && matches!(t[p].t.as_str(), "*" | "/" | "%")) || t[p].is("DIV") || t[p].is("MOD");
        match operand_start(t, p).filter(|_| same_level) {
            Some(n) => s = n,
            None => break,
        }
    }
    Some(s)
}

/// Where the operand ending just before `i` starts: a parenthesized group (and the function
/// before it), a (qualified) name, a number, string or parameter.
fn operand_start(t: &[Tok], i: usize) -> Option<usize> {
    let mut j = t[..i].iter().rposition(|x| x.k != K::Space)?;
    if t[j].t == ")" {
        let mut depth = 0;
        loop {
            if t[j].t == ")" {
                depth += 1;
            } else if t[j].t == "(" {
                depth -= 1;
                if depth == 0 {
                    break;
                }
            }
            j = j.checked_sub(1)?;
        }
        // The function the group belongs to; a keyword before it (`SELECT (a) DIV 2`, `WHERE
        // (a) % 2`) is no function.
        const NOT_CALLS: &[&str] = &[
            "SELECT", "WHERE", "AND", "OR", "XOR", "NOT", "ON", "BY", "HAVING", "WHEN", "THEN", "ELSE", "CASE", "IN", "IS", "LIKE", "AS", "DISTINCT", "ALL", "BETWEEN", "SET", "FROM", "JOIN", "USING", "LIMIT", "OFFSET", "DIV", "MOD", "INTERVAL", "BINARY", "RETURN", "ESCAPE", "REGEXP", "RLIKE", "ANY", "SOME",
        ];
        if let Some(f) = t[..j].iter().rposition(|x| x.k != K::Space).filter(|&f| t[f].k == K::Word && !NOT_CALLS.iter().any(|w| t[f].is(w))) {
            j = f;
        }
        return Some(j);
    }
    if !matches!(t[j].k, K::Word | K::Name | K::Num | K::Str | K::Param) {
        return None;
    }
    while j >= 2 && t[j - 1].t == "." && matches!(t[j - 2].k, K::Word | K::Name) {
        j -= 2;
    }
    Some(j)
}

/// Where the operand starting at the first solid token from `i` ends (exclusive): a sign, then a
/// number, string, parameter, (qualified) name, a call, or a parenthesized group. None when it
/// isn't one of these (the check is then left out, never guessed).
fn operand_end(t: &[Tok], i: usize) -> Result<Option<usize>> {
    let Some(mut j) = next_solid(t, i) else { return Ok(None) };
    while t[j].k == K::Punct && (t[j].t == "-" || t[j].t == "+") {
        let Some(n) = next_solid(t, j + 1) else { return Ok(None) };
        j = n;
    }
    Ok(Some(match t[j].k {
        K::Num | K::Str | K::Param => j + 1,
        K::Punct if t[j].t == "(" => close_of(t, j)? + 1,
        K::Word | K::Name => {
            let mut end = j + 1;
            // table.column
            while end + 1 < t.len() && t[end].t == "." && matches!(t[end + 1].k, K::Word | K::Name) {
                end += 2;
            }
            match next_solid(t, end) {
                Some(p) if t[p].k == K::Punct && t[p].t == "(" => close_of(t, p)? + 1,
                _ => end,
            }
        }
        _ => return Ok(None),
    }))
}

/// `INSERT ... ON DUPLICATE KEY UPDATE c = VALUES(c)` as SQLite's upsert.
fn duplicate_key(t: &mut Vec<Tok>) -> Result<()> {
    let Some(on) = (0..t.len()).find(|&i| t[i].is("ON") && next_solid(t, i + 1).is_some_and(|j| t[j].is("DUPLICATE"))) else { return Ok(()) };
    let dup = next_solid(t, on + 1).expect("seen");
    let key = next_solid(t, dup + 1).filter(|&j| t[j].is("KEY")).ok_or_else(|| syntax("ON DUPLICATE needs KEY UPDATE"))?;
    let upd = next_solid(t, key + 1).filter(|&j| t[j].is("UPDATE")).ok_or_else(|| syntax("ON DUPLICATE KEY needs UPDATE"))?;
    let mut r = vec![word("ON"), sp(), word("CONFLICT"), sp(), word("DO"), sp(), word("UPDATE"), sp(), word("SET")];
    let mut rest: Vec<Tok> = t[upd + 1..].to_vec();
    let mut i = 0;
    while i < rest.len() {
        if rest[i].is("VALUES") {
            if let Some(open) = next_solid(&rest, i + 1).filter(|&j| rest[j].k == K::Punct && rest[j].t == "(") {
                let close = close_of(&rest, open)?;
                let inner: Vec<Tok> = rest[open + 1..close].iter().filter(|x| x.k != K::Space).cloned().collect();
                if inner.len() == 1 {
                    let col = Tok { k: K::Word, t: format!("excluded.{}", inner[0].t) };
                    rest.splice(i..=close, [col]);
                }
            }
        }
        i += 1;
    }
    r.extend(rest);
    t.truncate(on);
    t.extend(r);
    Ok(())
}

/// CREATE [OR REPLACE] [ALGORITHM = ...] [DEFINER = ...] [SQL SECURITY ...] VIEW v AS ...: MySQL's
/// clauses about how and as whom the view runs mean nothing here (it runs as the connection, as
/// SQLite's do) and are dropped; OR REPLACE drops the view first. WITH CHECK OPTION is refused.
fn create_view(t: Vec<Tok>) -> Result<Vec<String>> {
    let v = t.iter().position(|x| x.is("VIEW")).expect("seen");
    let replace = t[..v].iter().any(|x| x.is("REPLACE"));
    if t.iter().any(|x| x.is("CHECK")) && t.windows(3).any(|w| w[0].is("WITH") && (w[2].is("CHECK") || w[2].is("CASCADED") || w[2].is("LOCAL"))) {
        return Err(unsupported("a view WITH CHECK OPTION"));
    }
    let name = next_solid(&t, v + 1).map(|i| t[i].t.clone()).ok_or_else(|| syntax("CREATE VIEW needs a name"))?;
    let mut out = Vec::new();
    if replace {
        out.push(format!("DROP VIEW IF EXISTS {name}"));
    }
    out.push(format!("CREATE VIEW {}", join(&t[v + 1..])));
    Ok(out)
}

/// The integer types AUTO_INCREMENT may be on.
const INT_TYPES: [&str; 7] = ["INT", "INTEGER", "BIGINT", "SMALLINT", "TINYINT", "MEDIUMINT", "SERIAL"];

/// CREATE TABLE in MySQL's form: the table, then CREATE INDEX for each KEY / INDEX inside it.
fn create_table(t: Vec<Tok>) -> Result<Vec<String>> {
    let open = t.iter().position(|x| x.k == K::Punct && x.t == "(").ok_or_else(|| unsupported("CREATE TABLE ... LIKE / AS without columns"))?;
    let head: Vec<Tok> = t[..open].to_vec();
    if head.iter().any(|x| x.is("LIKE")) {
        return Err(unsupported("CREATE TABLE ... LIKE"));
    }
    let close = close_of(&t, open)?;
    let table = head.iter().rev().find(|x| x.k == K::Word || x.k == K::Name).ok_or_else(|| syntax("CREATE TABLE needs a name"))?.t.clone();
    let after: Vec<Tok> = t[close + 1..].to_vec();
    // Table options after the columns.
    let mut extra_index = Vec::new();
    let mut auto_next: Option<i64> = None;
    let mut opts = after.iter().filter(|x| x.k != K::Space).peekable();
    let mut select_tail = Vec::new();
    let mut seen_select = false;
    for x in after.iter() {
        if x.is("SELECT") || x.is("AS") {
            seen_select = true;
        }
        if seen_select {
            select_tail.push(x.clone());
        }
    }
    if seen_select {
        return Err(unsupported("CREATE TABLE ... SELECT with column definitions"));
    }
    while let Some(o) = opts.next() {
        let up = o.t.to_ascii_uppercase();
        fn value<'a>(opts: &mut impl Iterator<Item = &'a Tok>) -> Option<String> {
            let mut v = opts.next()?;
            if v.t == "=" {
                v = opts.next()?;
            }
            Some(v.t.trim_matches('\'').to_ascii_uppercase())
        }
        match up.as_str() {
            "ENGINE" | "TYPE" => {
                let v = value(&mut opts).unwrap_or_default();
                if v != "INNODB" {
                    return Err(unsupported(format!("ENGINE={v} (phai-sql's tables are transactional, as InnoDB's)")));
                }
            }
            "DEFAULT" | "," => {}
            "CHARSET" | "CHARACTER" => {
                if up == "CHARACTER" {
                    opts.next();
                }
                let v = value(&mut opts).unwrap_or_default();
                if !v.starts_with("UTF8") {
                    return Err(unsupported(format!("CHARACTER SET {v} (only utf8mb4)")));
                }
            }
            "COLLATE" | "COMMENT" | "ROW_FORMAT" | "STATS_PERSISTENT" | "KEY_BLOCK_SIZE" => {
                value(&mut opts);
            }
            // AUTO_INCREMENT = n (mysqldump writes the next id): the counter starts there.
            "AUTO_INCREMENT" => {
                let v = value(&mut opts).unwrap_or_default();
                auto_next = Some(v.parse::<i64>().map_err(|_| syntax(format!("AUTO_INCREMENT = {v}")))?);
            }
            _ => return Err(unsupported(format!("table option {}", o.t))),
        }
    }
    let defs = args(&t, open + 1, close);
    // Which column is the PRIMARY KEY of a table-level PRIMARY KEY (col), to move AUTO_INCREMENT's.
    let mut table_pk: Option<String> = None;
    for d in &defs {
        let w = words(d);
        if w.first().map(String::as_str) == Some("PRIMARY") && w.get(1).map(String::as_str) == Some("KEY") {
            let cols: Vec<&String> = w.iter().skip(2).filter(|s| *s != "(" && *s != ")").collect();
            if cols.len() == 1 {
                table_pk = Some(cols[0].trim_matches('"').to_ascii_uppercase());
            }
        }
    }
    // The columns of a table-level PRIMARY KEY as written, and the columns that have a UNIQUE key
    // of their own: an AUTO_INCREMENT column that is one of those, under a PRIMARY KEY of other
    // columns, becomes the rowid (below).
    let mut pk_cols: Vec<String> = Vec::new();
    let mut unique_alone: Vec<String> = Vec::new();
    for d in &defs {
        let s: Vec<&Tok> = d.iter().filter(|x| x.k != K::Space).collect();
        let Some(o) = s.iter().position(|x| x.t == "(") else { continue };
        let cols: Vec<String> = s[o + 1..].iter().take_while(|x| x.t != ")").filter(|x| x.t != ",").map(|x| x.t.clone()).collect();
        if s.len() > 1 && s[0].is("PRIMARY") && s[1].is("KEY") {
            pk_cols = cols;
        } else if s[0].is("UNIQUE") && cols.len() == 1 {
            unique_alone.push(cols[0].trim_matches('"').to_ascii_uppercase());
        }
    }
    let mut moved_pk: Vec<String> = Vec::new();
    let mut out_defs: Vec<String> = Vec::new();
    let mut auto_pk_done = false;
    for d in defs {
        let solid: Vec<&Tok> = d.iter().filter(|x| x.k != K::Space).collect();
        let Some(first) = solid.first() else { continue };
        let up = first.t.to_ascii_uppercase();
        let is_word = first.k == K::Word;
        // KEY name (cols), INDEX name (cols), UNIQUE [KEY|INDEX] name (cols), FULLTEXT ...
        if is_word && (up == "KEY" || up == "INDEX" || up == "FULLTEXT" || up == "SPATIAL" || (up == "UNIQUE" && solid.get(1).is_some_and(|x| x.is("KEY") || x.is("INDEX")))) {
            if up == "FULLTEXT" || up == "SPATIAL" {
                return Err(unsupported(format!("{up} indexes")));
            }
            let unique = up == "UNIQUE";
            let p = d.iter().position(|x| x.k == K::Punct && x.t == "(").ok_or_else(|| syntax("an index needs columns"))?;
            let name = d[..p].iter().filter(|x| x.k != K::Space).last().filter(|x| !(x.is("KEY") || x.is("INDEX"))).map(|x| x.t.clone());
            let c = close_of(&d, p)?;
            let cols = args(&d, p + 1, c);
            let mut list = Vec::new();
            for col in cols {
                let mut s: Vec<Tok> = col.into_iter().filter(|x| x.k != K::Space).collect();
                // A prefix length, col(10): the whole column is indexed instead, which a UNIQUE
                // index can't do (it would refuse rows MySQL takes).
                if s.len() >= 4 && s[1].t == "(" {
                    if unique {
                        return Err(unsupported("a UNIQUE index on a prefix of a column"));
                    }
                    s.drain(1..4);
                }
                list.push(s.iter().map(|x| x.t.as_str()).collect::<Vec<_>>().join(" "));
            }
            // MySQL's index names are the table's own; SQLite's share one name space with every
            // table and index of the file (a foreign key's index named for its column often names
            // another table). So the index is `table.name` in the file, and shown as `name`
            // (key_name below). A key without a name is named for its first column, as MySQL does.
            let key = name.map_or_else(|| list[0].trim_matches('"').to_string(), |n| n.trim_matches('"').to_string());
            let iname = format!("\"{}.{}\"", table.trim_matches('"').replace('"', "\"\""), key.replace('"', "\"\""));
            extra_index.push(format!("CREATE {}INDEX {iname} ON {table}({})", if unique { "UNIQUE " } else { "" }, list.join(", ")));
            continue;
        }
        if is_word && (up == "CONSTRAINT" || up == "PRIMARY" || up == "UNIQUE" || up == "FOREIGN" || up == "CHECK") {
            // A table constraint: as written (SQLite takes these), but the PRIMARY KEY of an
            // AUTO_INCREMENT column moves onto the column.
            if up == "PRIMARY" && auto_pk_done {
                continue;
            }
            out_defs.push(join(&d));
            continue;
        }
        // A column: name, type, attributes.
        let mut cd: Vec<Tok> = d.clone();
        let has = |cd: &[Tok], w: &str| cd.iter().any(|x| x.is(w));
        // ON UPDATE CURRENT_TIMESTAMP (or CURRENT_TIMESTAMP(), NOW(), by here datetime('now')):
        // taken out, the column marked in its declared type; the server sets it in each UPDATE
        // (mysql/updates.rs; docs/dialect.md, 20).
        let mut on_update = false;
        if let Some(on) = (0..cd.len()).find(|&k| cd[k].is("ON") && next_solid(&cd, k + 1).is_some_and(|u| cd[u].is("UPDATE"))) {
            let u = next_solid(&cd, on + 1).expect("seen");
            let v = next_solid(&cd, u + 1).ok_or_else(|| syntax("ON UPDATE needs CURRENT_TIMESTAMP"))?;
            let end = if ["CURRENT_TIMESTAMP", "NOW", "LOCALTIME", "LOCALTIMESTAMP"].iter().any(|w| cd[v].is(w)) {
                match next_solid(&cd, v + 1).filter(|&o| cd[o].t == "(") {
                    Some(o) => {
                        let c = close_of(&cd, o)?;
                        if next_solid(&cd, o + 1) != Some(c) {
                            return Err(unsupported("ON UPDATE CURRENT_TIMESTAMP(n) with fractions of a second"));
                        }
                        c
                    }
                    None => v,
                }
            } else if cd[v].is("datetime") && next_solid(&cd, v + 1).is_some_and(|o| cd[o].t == "(") {
                let o = next_solid(&cd, v + 1).expect("seen");
                if next_solid(&cd, o + 1).map(|a| cd[a].t.as_str()) != Some("'now'") {
                    return Err(syntax("ON UPDATE needs CURRENT_TIMESTAMP"));
                }
                close_of(&cd, o)?
            } else {
                return Err(syntax("ON UPDATE needs CURRENT_TIMESTAMP"));
            };
            let ty = solid.get(1).map(|x| x.t.to_ascii_uppercase()).unwrap_or_default();
            if !matches!(ty.as_str(), "TIMESTAMP" | "DATETIME") {
                return Err(syntax(format!("Invalid ON UPDATE clause for '{}' column", solid[0].t.trim_matches('"'))));
            }
            cd.drain(on..=end);
            on_update = true;
        }
        // Column COMMENT 'x', CHARACTER SET x, COLLATE x: dropped (docs/dialect.md, 2 and 22).
        let mut k = 0;
        while k < cd.len() {
            if cd[k].is("COMMENT") || cd[k].is("COLLATE") {
                let v = next_solid(&cd, k + 1).ok_or_else(|| syntax("COMMENT / COLLATE needs a value"))?;
                cd.drain(k..=v);
                continue;
            }
            if cd[k].is("CHARACTER") || cd[k].is("CHARSET") {
                let mut end = next_solid(&cd, k + 1).ok_or_else(|| syntax("CHARACTER SET needs a value"))?;
                if cd[k].is("CHARACTER") {
                    end = next_solid(&cd, end + 1).ok_or_else(|| syntax("CHARACTER SET needs a value"))?;
                }
                if !cd[end].t.to_ascii_uppercase().trim_matches('\'').starts_with("UTF8") && !cd[end].t.eq_ignore_ascii_case("binary") {
                    return Err(unsupported(format!("CHARACTER SET {} (only utf8mb4)", cd[end].t)));
                }
                cd.drain(k..=end);
                continue;
            }
            k += 1;
        }
        // DEFAULT CURRENT_TIMESTAMP() / NOW() / LOCALTIMESTAMP() (as MariaDB's dumps write
        // them, and MySQL takes; by here datetime('now')): SQLite's DEFAULT CURRENT_TIMESTAMP,
        // the same value. With a precision, (n), the fraction of a second would be lost: refused.
        if let Some(d) = cd.iter().position(|x| x.is("DEFAULT")) {
            let f = next_solid(&cd, d + 1);
            let o = f.and_then(|f| next_solid(&cd, f + 1));
            let a = o.and_then(|o| next_solid(&cd, o + 1));
            let c = a.and_then(|a| next_solid(&cd, a + 1));
            if let (Some(f), Some(o), Some(a), Some(c)) = (f, o, a, c) {
                if cd[f].is("datetime") && cd[o].t == "(" && cd[a].k == K::Str && cd[a].t == "'now'" && cd[c].t == ")" {
                    cd.splice(f..=c, [word("CURRENT_TIMESTAMP")]);
                }
            }
            if let Some(f) = next_solid(&cd, d + 1).filter(|&f| ["CURRENT_TIMESTAMP", "NOW", "LOCALTIME", "LOCALTIMESTAMP"].iter().any(|w| cd[f].is(w))) {
                if let Some(o) = next_solid(&cd, f + 1).filter(|&o| cd[o].t == "(") {
                    let c = close_of(&cd, o)?;
                    if next_solid(&cd, o + 1) != Some(c) {
                        return Err(unsupported("DEFAULT CURRENT_TIMESTAMP(n) with fractions of a second"));
                    }
                    cd.splice(f..=c, [word("CURRENT_TIMESTAMP")]);
                } else if cd[f].is("NOW") || cd[f].is("LOCALTIME") || cd[f].is("LOCALTIMESTAMP") {
                    cd[f] = word("CURRENT_TIMESTAMP");
                }
            }
        }
        // ENUM('a', 'b'): TEXT with a CHECK of the values (docs/dialect.md, 8).
        if let Some(e) = cd.iter().position(|x| x.is("ENUM") || x.is("SET")) {
            if cd[e].is("SET") {
                return Err(unsupported("SET columns (docs/dialect.md, 8)"));
            }
            let p = next_solid(&cd, e + 1).filter(|&j| cd[j].t == "(").ok_or_else(|| syntax("ENUM needs its values"))?;
            let c = close_of(&cd, p)?;
            let values = join(&cd[p + 1..c]);
            let colname = solid[0].t.clone();
            let cname = format!("\"phai_enum_{}\"", colname.trim_matches('"').replace('"', ""));
            cd.splice(e..=c, [word("TEXT"), sp(), word("CONSTRAINT"), sp(), word(&cname), sp(), word("CHECK"), sp(), punct("("), word(&colname), sp(), word("IN"), sp(), punct("("), Tok { k: K::Punct, t: values }, punct(")"), punct(")")]);
        }
        if has(&cd, "AUTO_INCREMENT") {
            let name = solid[0].t.trim_matches('"').to_ascii_uppercase();
            let ty = solid.get(1).map(|x| x.t.to_ascii_uppercase()).unwrap_or_default();
            if !INT_TYPES.contains(&ty.as_str()) {
                return Err(unsupported(format!("AUTO_INCREMENT on a {ty} column")));
            }
            let inline_pk = cd.windows(3).any(|w| w[0].is("PRIMARY") && w[2].is("KEY")) || cd.iter().zip(cd.iter().skip(1)).any(|(a, b)| a.is("PRIMARY") && b.is("KEY"));
            if !inline_pk && table_pk.as_deref() != Some(name.as_str()) {
                // AUTO_INCREMENT on a column with a UNIQUE key of its own, under a PRIMARY KEY of
                // other columns (Phai ERP's ld_det): the counter becomes the rowid, and the PRIMARY
                // KEY's columns a UNIQUE key, NOT NULL (docs/dialect.md, 23). The same rows are
                // taken and refused; SHOW CREATE TABLE shows the swap.
                if !unique_alone.contains(&name) {
                    return Err(unsupported("AUTO_INCREMENT on a column that isn't the whole PRIMARY KEY and has no UNIQUE key of its own"));
                }
                moved_pk = pk_cols.clone();
            }
            // INTEGER PRIMARY KEY AUTOINCREMENT, keeping NOT NULL / DEFAULT / CHECK after it.
            let mut rest: Vec<Tok> = Vec::new();
            let mut skip_ty = true;
            let mut j = 0;
            let body: Vec<Tok> = cd.iter().skip_while(|x| x.k == K::Space).skip(1).cloned().collect();
            while j < body.len() {
                let x = &body[j];
                if skip_ty && x.k == K::Space {
                    j += 1;
                    continue;
                }
                if skip_ty {
                    // The type and its (n), UNSIGNED, SIGNED, ZEROFILL.
                    if INT_TYPES.contains(&x.t.to_ascii_uppercase().as_str()) || x.is("UNSIGNED") || x.is("SIGNED") || x.is("ZEROFILL") {
                        j += 1;
                        continue;
                    }
                    if x.t == "(" {
                        j = close_of(&body, j)? + 1;
                        continue;
                    }
                    skip_ty = false;
                }
                if x.is("AUTO_INCREMENT") || x.is("PRIMARY") || x.is("KEY") || (x.is("NOT") && body.get(j + 2).is_some_and(|n| n.is("NULL"))) {
                    if x.is("NOT") {
                        j += 3;
                        continue;
                    }
                    j += 1;
                    continue;
                }
                rest.push(x.clone());
                j += 1;
            }
            let r = join(&rest);
            out_defs.push(format!("{} INTEGER PRIMARY KEY AUTOINCREMENT{}{}", solid[0].t, if r.is_empty() { "" } else { " " }, r));
            auto_pk_done = true;
            continue;
        }
        let checks = type_checks(&cd)?;
        // An integer's display width before UNSIGNED / SIGNED / ZEROFILL, int(11) unsigned:
        // SQLite's type names can't go on after the (n), and the width means nothing (MySQL 8
        // drops it too), so it goes; the CHECK above has the range already.
        let ty = cd.iter().position(|x| x.k != K::Space).and_then(|n| next_solid(&cd, n + 1));
        if let Some(ty) = ty.filter(|&ty| INT_TYPES.contains(&cd[ty].t.to_ascii_uppercase().as_str())) {
            if let Some(o) = next_solid(&cd, ty + 1).filter(|&o| cd[o].t == "(") {
                let c = close_of(&cd, o)?;
                if next_solid(&cd, c + 1).is_some_and(|m| cd[m].is("UNSIGNED") || cd[m].is("SIGNED") || cd[m].is("ZEROFILL")) {
                    cd.drain(o..=c);
                }
            }
        }
        if on_update {
            let ty = cd.iter().position(|x| x.k != K::Space).and_then(|n| next_solid(&cd, n + 1)).expect("a type");
            cd.splice(ty + 1..ty + 1, [sp(), word(updates::MARK)]);
        }
        out_defs.push(format!("{}{checks}", join(&cd)));
    }
    // A table-level PRIMARY KEY seen before the AUTO_INCREMENT column: dropped above only when it
    // came after; take it out here too.
    if auto_pk_done {
        out_defs.retain(|d| !d.to_ascii_uppercase().starts_with("PRIMARY KEY"));
    }
    if !moved_pk.is_empty() {
        for d in out_defs.iter_mut() {
            let first = d.split_whitespace().next().unwrap_or("").to_string();
            if moved_pk.iter().any(|c| c.eq_ignore_ascii_case(&first)) && !d.to_ascii_uppercase().contains("NOT NULL") {
                d.push_str(" NOT NULL");
            }
        }
        out_defs.push(format!("UNIQUE ({})", moved_pk.join(", ")));
    }
    let mut out = vec![format!("{} ({})", join(&head), out_defs.join(", "))];
    out.extend(extra_index);
    // The counter's next value, as SQLite keeps it: the last one given, in sqlite_sequence.
    if let Some(n) = auto_next.filter(|&n| n > 1 && auto_pk_done) {
        out.push(format!("INSERT INTO sqlite_sequence(name, seq) VALUES ({}, {})", string_literal(table.trim_matches('"')), n - 1));
    }
    Ok(out)
}

/// MySQL's strict mode for a column's type, as named CHECK constraints kept in the table
/// (docs/dialect.md, 1, 3 and 6): a text longer than VARCHAR(n) / CHAR(n), an integer column
/// given something that isn't an integer or is out of its type's range, a DATE / DATETIME that
/// isn't a valid date in MySQL's form. The names say which rule (phai_len_, phai_int_,
/// phai_date_), so the error can carry MySQL's number. SQLite enforces them too, for whoever
/// opens the file.
fn type_checks(cd: &[Tok]) -> Result<String> {
    let solid: Vec<&Tok> = cd.iter().filter(|x| x.k != K::Space).collect();
    let (Some(name), Some(ty)) = (solid.first(), solid.get(1)) else { return Ok(String::new()) };
    // An ENUM already has its CHECK of the values.
    if ty.k != K::Word || solid.iter().any(|x| x.t.starts_with("\"phai_enum_")) {
        return Ok(String::new());
    }
    let col = &name.t;
    let bare = col.trim_matches('"').replace('"', "");
    let ty = ty.t.to_ascii_uppercase();
    let arg = (solid.get(2).is_some_and(|x| x.t == "(")).then(|| solid.get(3).and_then(|x| x.t.parse::<u64>().ok())).flatten();
    let unsigned = solid.iter().any(|x| x.is("UNSIGNED"));
    let named = |kind: &str, cond: String| format!(" CONSTRAINT \"phai_{kind}_{bare}\" CHECK ({cond})");
    let int = |lo: i128, hi: i128| {
        let (lo, hi) = if unsigned { (0, hi * 2 + 1) } else { (lo, hi) };
        let range = if hi > i64::MAX as i128 { format!("{col} >= 0") } else if lo < i64::MIN as i128 + 1 { "1".to_string() } else { format!("{col} BETWEEN {lo} AND {hi}") };
        named("int", format!("{col} IS NULL OR (typeof({col}) = 'integer' AND {range})"))
    };
    Ok(match ty.as_str() {
        "VARCHAR" | "CHAR" | "NVARCHAR" | "NCHAR" | "VARBINARY" | "BINARY" => match arg {
            Some(n) => named("len", format!("length({col}) <= {n}")),
            None if ty == "CHAR" || ty == "BINARY" => named("len", format!("length({col}) <= 1")),
            None => return Err(syntax(format!("{ty} needs a length"))),
        },
        "TINYTEXT" | "TINYBLOB" => named("len", format!("length(CAST({col} AS BLOB)) <= 255")),
        "TEXT" | "BLOB" => named("len", format!("length(CAST({col} AS BLOB)) <= 65535")),
        "MEDIUMTEXT" | "MEDIUMBLOB" => named("len", format!("length(CAST({col} AS BLOB)) <= 16777215")),
        "TINYINT" | "BOOL" | "BOOLEAN" => int(-128, 127),
        "SMALLINT" => int(-32768, 32767),
        "MEDIUMINT" => int(-8_388_608, 8_388_607),
        "INT" | "INTEGER" => int(-2_147_483_648, 2_147_483_647),
        "BIGINT" => {
            if unsigned {
                named("int", format!("{col} IS NULL OR (typeof({col}) = 'integer' AND {col} >= 0)"))
            } else {
                named("int", format!("{col} IS NULL OR typeof({col}) = 'integer'"))
            }
        }
        "DATE" => named("date", format!("{col} IS NULL OR (typeof({col}) = 'text' AND date({col}) IS NOT NULL AND date({col}) = {col})")),
        "DATETIME" | "TIMESTAMP" => named("date", format!("{col} IS NULL OR (typeof({col}) = 'text' AND datetime({col}) IS NOT NULL AND (datetime({col}) = {col} OR (length({col}) > 20 AND datetime({col}) = substr({col}, 1, 19) AND substr({col}, 20, 1) = '.')))")),
        "YEAR" => named("int", format!("{col} IS NULL OR (typeof({col}) = 'integer' AND ({col} = 0 OR {col} BETWEEN 1901 AND 2155))")),
        "TIME" => named("date", format!("{col} IS NULL OR (typeof({col}) = 'text' AND time({col}) IS NOT NULL)")),
        _ => String::new(),
    })
}

/// The number of `?` in a statement.
pub(crate) fn params(toks: &[Tok]) -> usize {
    toks.iter().filter(|t| t.k == K::Param).count()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tr(sql: &str) -> Vec<String> {
        let cx = Ctx { db: Some("shop"), user: "root", conn_id: 7, last_id: 42, version: "8.0.0-phai-sql", write: false };
        let mut out = Vec::new();
        for s in split(tokens(sql).unwrap()) {
            out.extend(translate(s, &cx).unwrap());
        }
        out
    }

    #[test]
    fn strings_and_names() {
        assert_eq!(tr("SELECT b'101', B'0', b'', 0b11, 0bz"), ["SELECT 5, 0, 0, 3, 0bz"], "bit-value literals as numbers");
        assert_eq!(tr(r#"SELECT "a""b", 'it\'s', 'x\ny', `col``1` FROM `t`"#), [r#"SELECT 'a"b', 'it''s', 'x
y', "col`1" FROM "t""#]);
        assert_eq!(tr("SELECT 1 # comment\n, 2 -- more\n"), ["SELECT 1  \n, 2"]);
        assert_eq!(tr("/*!40101 SET NAMES utf8 */; SELECT 1"), ["SET NAMES utf8", "SELECT 1"]);
    }

    #[test]
    fn functions() {
        assert_eq!(tr("SELECT CONCAT(a, 'x', b), LENGTH(n), NOW(), DATABASE(), LAST_INSERT_ID()"), ["SELECT (phai_text(a) || 'x' || phai_text(b)), octet_length(n), datetime('now'), 'shop', 42"]);
        assert_eq!(tr("SELECT f(CONCAT(a + 1, t.c)), -CONCAT(x, y)"), ["SELECT f(phai_text(a + 1) || phai_text(t.c)), -(phai_text(x) || phai_text(y))"]);
        assert_eq!(tr("SELECT CONCAT('n', 7, 2.50, 1e3)"), ["SELECT ('n' || 7 || '2.50' || phai_text(1e3))"]);
        assert_eq!(tr("SELECT CONCAT_WS('-', a, 2.50, phai_decimal(b, 2))"), ["SELECT concat_ws('-', phai_text(a), '2.50', phai_decimal(b, 2))"]);
        assert_eq!(tr("SELECT GROUP_CONCAT(name SEPARATOR '; ') FROM t"), ["SELECT GROUP_CONCAT(phai_text(name),'; ') FROM t"]);
        assert_eq!(tr("SELECT GROUP_CONCAT(DISTINCT name ORDER BY n DESC SEPARATOR ';') FROM t"), ["SELECT GROUP_CONCAT(DISTINCT phai_text(name),';' ORDER BY n DESC) FROM t"]);
        assert_eq!(tr("SELECT GROUP_CONCAT(ROUND(p) ORDER BY n), GROUP_CONCAT(a, '-', b)"), ["SELECT GROUP_CONCAT(phai_text(ROUND(p)) ORDER BY n), GROUP_CONCAT((phai_text(a) || '-' || phai_text(b)))"]);
        assert_eq!(
            tr("SELECT DATE_ADD(?, INTERVAL 30 DAY), DATE_SUB(CURDATE(), INTERVAL n + 1 MONTH), ADDDATE(d, 2), date_add(d, interval '3' hour)"),
            ["SELECT phai_date_add(?, 30 , 'DAY'), phai_date_add(date('now'),-( n + 1 ), 'MONTH'), phai_date_add(d, 2, 'DAY'), phai_date_add(d, '3' , 'HOUR')"]
        );
        let cx = Ctx { db: None, user: "u", conn_id: 1, last_id: 0, version: "v", write: false };
        for bad in ["SELECT DATE_ADD(d, INTERVAL '1 2' DAY_HOUR)", "SELECT DATE_ADD(d, 1)", "SELECT DATE_ADD(d)"] {
            assert!(translate(split(tokens(bad).unwrap()).remove(0), &cx).is_err(), "{bad}");
        }
        assert_eq!(tr("SELECT 7 / 2, a/b"), ["SELECT 7 * 1.0 / 2, a* 1.0 /b"]);
        // One level, left to right: `a * b DIV c` is `(a * b) DIV c`; % and MOD keep fractions.
        assert_eq!(tr("SELECT a * b DIV c, a % b, a / b MOD c * d, MOD(a, 2), x - a % CONCAT(b, 'c') FROM t"), ["SELECT CAST((a * b ) * 1.0 / ( c) AS INTEGER), phai_mod(a , b), phai_mod(a * 1.0 / b , c) * d, phai_mod(a, 2), x - phai_mod(a , phai_text(b) || 'c') FROM t"]);
        assert_eq!(tr("SELECT (a + 1) % 24 = 7 FROM t WHERE (b) DIV 2 > 1"), ["SELECT phai_mod((a + 1) , 24) = 7 FROM t WHERE CAST(((b) ) * 1.0 / ( 2) AS INTEGER) > 1"]);
        assert_eq!(tr("SELECT (COUNT(x) DIV 100) * 100, -7 DIV 2, t.a DIV t.b FROM t"), ["SELECT (CAST((COUNT(x) ) * 1.0 / ( 100) AS INTEGER)) * 100, -CAST((7 ) * 1.0 / ( 2) AS INTEGER), CAST((t.a ) * 1.0 / ( t.b) AS INTEGER) FROM t"]);
        assert_eq!(tr("UPDATE t SET a = b / (c - 1), d = e / -f.g, h = 1 / sum(x)"), ["UPDATE t SET a = b * 1.0 / phai_nonzero((c - 1)), d = e * 1.0 / phai_nonzero(-f.g), h = 1 * 1.0 / phai_nonzero(sum(x))"]);
        let cx = Ctx { db: None, user: "u", conn_id: 1, last_id: 0, version: "v", write: false };
        assert!(translate(split(tokens("SELECT a || b").unwrap()).remove(0), &cx).is_err());
    }

    #[test]
    fn create_table() {
        assert_eq!(
            tr("CREATE TABLE `items` (`id` int(11) unsigned NOT NULL AUTO_INCREMENT, `name` varchar(50) NOT NULL DEFAULT '' COMMENT 'ชื่อ', `kind` enum('a','b') DEFAULT 'a', PRIMARY KEY (`id`), KEY `items_name` (`name`(10)), UNIQUE KEY `u` (`kind`, `name`)) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_0900_ai_ci"),
            [
                r#"CREATE TABLE "items" ("id" INTEGER PRIMARY KEY AUTOINCREMENT, "name" varchar(50) NOT NULL DEFAULT '' CONSTRAINT "phai_len_name" CHECK (length("name") <= 50), "kind" TEXT CONSTRAINT "phai_enum_kind" CHECK ("kind" IN ('a','b')) DEFAULT 'a')"#,
                r#"CREATE INDEX "items.items_name" ON "items"("name")"#,
                r#"CREATE UNIQUE INDEX "items.u" ON "items"("kind", "name")"#,
            ]
        );
        // AUTO_INCREMENT with a UNIQUE key of its own under a PRIMARY KEY of other columns.
        assert_eq!(
            tr("CREATE TABLE `ld` (`id` bigint(20) NOT NULL AUTO_INCREMENT, `site` varchar(5) NOT NULL, `part` varchar(5), `qty` int, PRIMARY KEY (`site`,`part`), UNIQUE KEY `uk_id` (`id`), KEY `k` (`part`))"),
            [
                r#"CREATE TABLE "ld" ("id" INTEGER PRIMARY KEY AUTOINCREMENT, "site" varchar(5) NOT NULL CONSTRAINT "phai_len_site" CHECK (length("site") <= 5), "part" varchar(5) CONSTRAINT "phai_len_part" CHECK (length("part") <= 5) NOT NULL, "qty" int CONSTRAINT "phai_int_qty" CHECK ("qty" IS NULL OR (typeof("qty") = 'integer' AND "qty" BETWEEN -2147483648 AND 2147483647)), UNIQUE ("site", "part"))"#,
                r#"CREATE UNIQUE INDEX "ld.uk_id" ON "ld"("id")"#,
                r#"CREATE INDEX "ld.k" ON "ld"("part")"#,
            ]
        );
        // ON UPDATE CURRENT_TIMESTAMP: the column marked.
        let t = tr("CREATE TABLE t (`u` timestamp NOT NULL DEFAULT current_timestamp() ON UPDATE current_timestamp(), `v` datetime(3) ON UPDATE NOW())").remove(0);
        assert!(t.contains(r#""u" timestamp phai_on_update NOT NULL DEFAULT CURRENT_TIMESTAMP CONSTRAINT"#), "{t}");
        assert!(t.contains(r#""v" datetime phai_on_update(3) CONSTRAINT"#), "{t}");
        // MariaDB's dumps: a display width before UNSIGNED, DEFAULT current_timestamp().
        let t = tr("CREATE TABLE t (`a` tinyint(3) unsigned NOT NULL DEFAULT 1, `b` int(11) DEFAULT NULL, `c` timestamp NULL DEFAULT current_timestamp(), `d` datetime DEFAULT NOW(), `e` smallint(5) zerofill)").remove(0);
        for part in [r#""a" tinyint unsigned NOT NULL DEFAULT 1 CONSTRAINT "phai_int_a" CHECK ("a" IS NULL OR (typeof("a") = 'integer' AND "a" BETWEEN 0 AND 255))"#, r#""b" int(11) DEFAULT NULL"#, r#""c" timestamp NULL DEFAULT CURRENT_TIMESTAMP CONSTRAINT"#, r#""d" datetime DEFAULT CURRENT_TIMESTAMP CONSTRAINT"#, r#""e" smallint zerofill"#] {
            assert!(t.contains(part), "{part} in {t}");
        }
        let cx = Ctx { db: None, user: "u", conn_id: 1, last_id: 0, version: "v", write: false };
        for bad in ["CREATE TABLE t(a INT) ENGINE=MyISAM", "CREATE TABLE t(a VARCHAR(5) ON UPDATE CURRENT_TIMESTAMP)", "CREATE TABLE t(a TIMESTAMP(6) ON UPDATE CURRENT_TIMESTAMP(6))", "CREATE TABLE t(a INT AUTO_INCREMENT)", "CREATE TABLE t(a INT AUTO_INCREMENT, b INT, PRIMARY KEY (b), KEY (a))", "CREATE TABLE t(a DATETIME(6) DEFAULT CURRENT_TIMESTAMP(6))"] {
            assert!(translate(split(tokens(bad).unwrap()).remove(0), &cx).is_err(), "{bad}");
        }
    }

    #[test]
    fn statements() {
        assert_eq!(tr("START TRANSACTION; COMMIT WORK"), ["BEGIN", "COMMIT"]);
        assert_eq!(tr("INSERT IGNORE INTO t VALUES (1)"), ["INSERT OR IGNORE INTO t VALUES (1)"]);
        assert_eq!(tr("INSERT INTO t(a, b) VALUES (1, 2) ON DUPLICATE KEY UPDATE b = VALUES(b) + 1"), ["INSERT INTO t(a, b) VALUES (1, 2) ON CONFLICT DO UPDATE SET b = excluded.b + 1"]);
        assert_eq!(tr("SELECT shop.t.a, `shop`.`t`.b FROM `shop`.`t` JOIN other.u ON 1"), [r#"SELECT t.a, "t".b FROM "t" JOIN other.u ON 1"#]);
        assert_eq!(tr("SELECT _utf8mb4'ก', _latin1 '', _binary 'ab', x = _latin1'a'"), ["SELECT 'ก', '', x'6162', x = 'a'"]);
        let cx = Ctx { db: None, user: "u", conn_id: 1, last_id: 0, version: "v", write: false };
        assert!(translate(split(tokens("SELECT _latin1 'ก'").unwrap()).remove(0), &cx).is_err());
        assert_eq!(tr("(SELECT a FROM t) UNION (SELECT b FROM u) ORDER BY a"), ["SELECT * FROM (SELECT a FROM t) UNION SELECT * FROM (SELECT b FROM u) ORDER BY a"]);
        assert_eq!(tr("SELECT (SELECT 1) UNION ALL (SELECT 2)"), ["SELECT (SELECT 1) UNION ALL SELECT * FROM (SELECT 2)"]);
        assert_eq!(tr("TRUNCATE TABLE `t`"), [r#"DELETE FROM "t""#, "DELETE FROM sqlite_sequence WHERE name = 't'"]);
        assert_eq!(tr("CREATE TRIGGER x AFTER INSERT ON t FOR EACH ROW BEGIN UPDATE u SET n = n + 1; END; SELECT 1").len(), 2);
    }
}
