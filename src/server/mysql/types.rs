//! The type MySQL gives each column of a SELECT's result, worked out from the statement as MySQL
//! wrote it (before translation: after it, `2.50` and `2.5` are one REAL, and `a / b` reads as
//! `a * 1.0 / b`). The server announces each column in that type and sends its values so
//! (session.rs), in both protocols, instead of guessing from the first row: an expression whose
//! first row is 30 was announced as an integer, and PHP with native types then made a later 5.5
//! into 5 (HANDOFF, 2026-12-06).
//!
//! The rules are MySQL 8.0's, each checked against MySQL 8.0.27 (the `types` test below holds
//! its answers):
//! - a column: its declared type (DECIMAL(p,s), the integers, DOUBLE / FLOAT / REAL, the texts);
//! - literals: `3` an integer, `2.50` DECIMAL(3,2), `1e2` DOUBLE, `'x'` text;
//! - `+ -`: the larger scale; `*`: the scales added; `/`: the dividend's scale + 4
//!   (div_precision_increment); `%`, MOD: the larger scale; `DIV` an integer; a DOUBLE or a text
//!   on either side makes a DOUBLE;
//! - ROUND / TRUNCATE(x, n): the scale min(n, x's), at least 0; CEIL / FLOOR of a DECIMAL an
//!   integer; ABS, MIN, MAX, unary minus: as x;
//! - SUM: DECIMAL with x's scale (an integer's SUM too: DECIMAL(p+22, 0)); AVG: x's scale + 4;
//!   COUNT an integer; SUM / AVG of a DOUBLE a DOUBLE;
//! - IF, IFNULL, COALESCE, CASE, GREATEST, LEAST: the types of their results joined (a text
//!   among them makes a text, a DOUBLE a DOUBLE, else the largest integer part and scale);
//!   NULLIF as its first argument;
//! - CAST(x AS DECIMAL(p,s) / SIGNED / UNSIGNED / CHAR / DOUBLE);
//! - comparisons, AND / OR / NOT, IS, LIKE, IN, BETWEEN, EXISTS: an integer;
//! - a scalar subquery: its column's type.
//!
//! What it can't tell (a date, a user variable, a parameter, a function not listed, a view's or
//! derived table's column, a UNION) is None, and the server keeps its own way for that column.
//! Precision past 65 and scale past 30 are cut there, as MySQL's are.
//!
//! One difference left, said in docs/dialect.md (row 25): IF and CASE send each row in its own
//! branch's form in MySQL (`IF(c, 1, 2.5)` gives `1` and `2.5`), here in the column's scale
//! (`1.0`, `2.5`).

use super::{Tok, K};

/// A result column's type, as MySQL works it out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Ty {
    /// An integer of so many digits (sent as BIGINT).
    Int(u32),
    /// DECIMAL(precision, scale).
    Dec(u32, u8),
    Double,
    Text,
    /// NULL written as such: takes the type of what it is joined with.
    Null,
}

const MAX_PRECISION: u32 = 65;
const MAX_SCALE: u32 = 30;
/// MySQL's div_precision_increment (its default; the server has no way to change it).
const DIV_INCREMENT: u32 = 4;
/// Deeper than this (parentheses, subqueries, unary operators), the type isn't worked out: the
/// stack stays small whatever the statement.
const MAX_DEPTH: u32 = 600;

fn dec(p: u32, s: u32) -> Ty {
    let s = s.min(MAX_SCALE);
    Ty::Dec(p.min(MAX_PRECISION).max(s).max(1), s as u8)
}

impl Ty {
    /// (precision, scale) of an integer or a DECIMAL.
    fn ps(self) -> Option<(u32, u32)> {
        match self {
            Ty::Int(p) => Some((p, 0)),
            Ty::Dec(p, s) => Some((p, u32::from(s))),
            _ => None,
        }
    }
}

/// A declared type's: DECIMAL(p,s), an integer, a DOUBLE, a text; None for any other.
pub(crate) fn declared(decl: &str) -> Option<Ty> {
    if let Some((p, s)) = crate::server::origin::decimal_of(decl) {
        return Some(Ty::Dec(p, s));
    }
    let d = decl.trim().to_ascii_lowercase();
    let word: String = d.chars().take_while(|c| c.is_ascii_alphabetic() || *c == '_').collect();
    Some(match word.as_str() {
        "tinyint" => Ty::Int(3),
        "smallint" => Ty::Int(5),
        "mediumint" => Ty::Int(8),
        "int" | "integer" => Ty::Int(10),
        "bigint" => Ty::Int(19),
        "signed" | "unsigned" => Ty::Int(20),
        "double" | "float" | "real" => Ty::Double,
        "char" | "nchar" | "varchar" | "nvarchar" | "text" | "tinytext" | "mediumtext" | "longtext" | "enum" | "set" => Ty::Text,
        _ => return None,
    })
}

/// The types of `a` and `b` under an arithmetic operator (`+ - * / % DIV`).
fn arith(op: &str, a: Option<Ty>, b: Option<Ty>) -> Option<Ty> {
    let (a, b) = (a?, b?);
    if a == Ty::Null || b == Ty::Null {
        return None;
    }
    if op == "DIV" {
        return Some(Ty::Int(20));
    }
    let (Some((p1, s1)), Some((p2, s2))) = (a.ps(), b.ps()) else { return Some(Ty::Double) };
    let ints = s1 == 0 && s2 == 0 && matches!(a, Ty::Int(_)) && matches!(b, Ty::Int(_));
    let (i1, i2) = (p1 - s1, p2 - s2);
    Some(match op {
        "+" | "-" if ints => Ty::Int((i1.max(i2) + 1).min(20)),
        "+" | "-" => {
            let s = s1.max(s2);
            dec(i1.max(i2) + 1 + s, s)
        }
        "*" if ints => Ty::Int((p1 + p2).min(20)),
        "*" => dec(p1 + p2, s1 + s2),
        "/" => dec(p1 + s2 + DIV_INCREMENT, s1 + DIV_INCREMENT),
        "%" if ints => Ty::Int(i1.max(i2)),
        "%" => {
            let s = s1.max(s2);
            dec(i1.max(i2) + s, s)
        }
        _ => return None,
    })
}

/// The type of IF's, CASE's, COALESCE's... results joined.
fn join_types(all: &[Option<Ty>]) -> Option<Ty> {
    let mut seen: Vec<Ty> = Vec::with_capacity(all.len());
    for t in all {
        match t {
            None => return None,
            Some(Ty::Null) => {}
            Some(t) => seen.push(*t),
        }
    }
    if seen.is_empty() {
        return None;
    }
    if seen.contains(&Ty::Text) {
        return Some(Ty::Text);
    }
    if seen.contains(&Ty::Double) {
        return Some(Ty::Double);
    }
    if seen.iter().all(|t| matches!(t, Ty::Int(_))) {
        return seen.iter().filter_map(|t| t.ps()).map(|(p, _)| p).max().map(Ty::Int);
    }
    let int = seen.iter().filter_map(|t| t.ps()).map(|(p, s)| p - s).max()?;
    let s = seen.iter().filter_map(|t| t.ps()).map(|(_, s)| s).max()?;
    Some(dec(int + s, s))
}

const INT_FNS: &[&str] = &[
    "LENGTH", "CHAR_LENGTH", "CHARACTER_LENGTH", "OCTET_LENGTH", "BIT_LENGTH", "LOCATE", "INSTR", "POSITION", "ASCII", "ORD", "SIGN", "YEAR", "MONTH", "DAY", "DAYOFMONTH", "HOUR", "MINUTE", "SECOND", "DAYOFWEEK", "DAYOFYEAR", "WEEKDAY", "WEEK", "WEEKOFYEAR", "QUARTER", "DATEDIFF", "TO_DAYS", "FIELD", "FIND_IN_SET", "CRC32",
    "LAST_INSERT_ID", "ROW_COUNT", "FOUND_ROWS", "CONNECTION_ID", "ROW_NUMBER", "RANK", "DENSE_RANK", "NTILE", "BIT_COUNT", "STRCMP", "ISNULL", "COUNT", "EXTRACT", "PHAI_SIGNED",
];
const DOUBLE_FNS: &[&str] = &[
    "POW", "POWER", "SQRT", "EXP", "LN", "LOG", "LOG2", "LOG10", "SIN", "COS", "TAN", "ASIN", "ACOS", "ATAN", "ATAN2", "COT", "RAND", "DEGREES", "RADIANS", "STD", "STDDEV", "STDDEV_POP", "STDDEV_SAMP", "VARIANCE", "VAR_POP", "VAR_SAMP",
];
const TEXT_FNS: &[&str] = &[
    "CONCAT", "CONCAT_WS", "GROUP_CONCAT", "UPPER", "LOWER", "UCASE", "LCASE", "SUBSTRING", "SUBSTR", "MID", "LEFT", "RIGHT", "TRIM", "LTRIM", "RTRIM", "REPLACE", "LPAD", "RPAD", "REPEAT", "REVERSE", "HEX", "FORMAT", "DATE_FORMAT", "TIME_FORMAT", "MD5", "SHA", "SHA1", "SHA2", "UUID", "SPACE", "QUOTE", "ELT", "INSERT",
    "DATABASE", "SCHEMA", "USER", "CURRENT_USER", "SESSION_USER", "SYSTEM_USER", "VERSION", "MONTHNAME", "DAYNAME",
];
/// Words that end a SELECT's list of columns, or its FROM.
const CLAUSES: &[&str] = &["FROM", "INTO", "WHERE", "GROUP", "HAVING", "ORDER", "LIMIT", "WINDOW", "FOR", "LOCK", "PROCEDURE", "UNION", "EXCEPT", "INTERSECT"];
/// Words that are never a table's alias.
const NOT_ALIAS: &[&str] = &[
    "ON", "USING", "JOIN", "INNER", "LEFT", "RIGHT", "CROSS", "NATURAL", "STRAIGHT_JOIN", "OUTER", "USE", "IGNORE", "FORCE", "PARTITION", "WHERE", "GROUP", "HAVING", "ORDER", "LIMIT", "WINDOW", "FOR", "LOCK", "INTO", "PROCEDURE", "UNION", "EXCEPT", "INTERSECT", "LATERAL",
];

/// A table of FROM: its name or alias, and its columns (name, declared type); None for one whose
/// columns aren't known here (a derived table, a view, a CTE).
struct Source {
    alias: String,
    cols: Option<Vec<(String, String)>>,
}
type Scope = Vec<Source>;
type Res = Result<Option<Ty>, ()>;

struct Reader<'a> {
    s: Vec<&'a Tok>,
    /// For each `(`, where its `)` is (usize::MAX where none).
    close: Vec<usize>,
    table: &'a dyn Fn(&str) -> Option<Vec<(String, String)>>,
}

fn name_of(t: &Tok) -> String {
    match t.k {
        K::Name => t.t[1..t.t.len() - 1].replace("\"\"", "\""),
        _ => t.t.clone(),
    }
}

/// Each result column's type, for a SELECT (None for any other statement, a UNION, or a SELECT
/// of plain columns, which need nothing more than their tables give). `table(name)`: a table's
/// columns, (name, declared type).
pub(crate) fn result_types(t: &[Tok], table: &dyn Fn(&str) -> Option<Vec<(String, String)>>) -> Option<Vec<Option<Ty>>> {
    let s: Vec<&Tok> = t.iter().filter(|x| x.k != K::Space).collect();
    if !s.first()?.is("SELECT") {
        return None;
    }
    let mut close = vec![usize::MAX; s.len()];
    let mut stack = Vec::new();
    for (i, x) in s.iter().enumerate() {
        if x.k == K::Punct && x.t == "(" {
            stack.push(i);
        } else if x.k == K::Punct && x.t == ")" {
            close[stack.pop()?] = i;
        }
    }
    if !stack.is_empty() {
        return None;
    }
    let n = s.len();
    let r = Reader { s, close, table };
    r.select(0, n, &[], true, 0)
}

/// `CAST(x AS SIGNED / UNSIGNED)` written as `phai_signed(x, how, unsigned)` (mysqlfn.rs), `how`
/// from x's type: 1 a DECIMAL or an integer (MySQL rounds half away from zero), 2 a DOUBLE (half to
/// even), 0 a text (its leading integer), 3 not known. x's names are looked up among all the
/// tables the statement names (a name two of them have is not known). The translator does those
/// left (mysql.rs), knowing only literals.
pub(crate) fn signed_casts(t: Vec<Tok>, table: &dyn Fn(&str) -> Option<Vec<(String, String)>>) -> Vec<Tok> {
    let at: Vec<usize> = (0..t.len()).filter(|&i| t[i].k != K::Space).collect();
    let s: Vec<&Tok> = at.iter().map(|&i| &t[i]).collect();
    let mut close = vec![usize::MAX; s.len()];
    let mut stack = Vec::new();
    for (i, x) in s.iter().enumerate() {
        if x.k == K::Punct && x.t == "(" {
            stack.push(i);
        } else if x.k == K::Punct && x.t == ")" {
            let Some(o) = stack.pop() else { return t };
            close[o] = i;
        }
    }
    if !stack.is_empty() {
        return t;
    }
    let n = s.len();
    let r = Reader { s, close, table };
    let scope = r.all_tables();
    let chain = [&scope];
    // Each such CAST: its word, and its `AS ... ` up to the `)`, replaced (solid indices).
    let mut edits: Vec<(usize, usize, u8, bool)> = Vec::new();
    for k in 0..n.saturating_sub(1) {
        if !(r.s[k].is("CAST") && r.punct(k + 1, "(")) {
            continue;
        }
        let c = r.close[k + 1];
        let a = r.find(k + 2, c, &["AS"]);
        if a >= c || !(r.is(a + 1, "SIGNED") || r.is(a + 1, "UNSIGNED")) {
            continue;
        }
        let e = Expr { r: &r, chain: &chain, pos: k + 2, end: a, depth: 0 };
        let how = match e.whole(k + 2, a) {
            Ok(Some(Ty::Dec(..) | Ty::Int(_) | Ty::Null)) => 1,
            Ok(Some(Ty::Double)) => 2,
            Ok(Some(Ty::Text)) => 0,
            _ => 3,
        };
        edits.push((k, a, how, r.is(a + 1, "UNSIGNED")));
    }
    if edits.is_empty() {
        return t;
    }
    let mut word_at = std::collections::HashMap::new();
    let mut tail_at = std::collections::HashMap::new();
    for &(k, a, how, u) in &edits {
        word_at.insert(at[k], ());
        tail_at.insert(at[a], (at[r.close[k + 1]], how, u));
    }
    let num = |v: String| Tok { k: K::Num, t: v };
    let mut out = Vec::with_capacity(t.len() + edits.len() * 4);
    let mut i = 0;
    while i < t.len() {
        if word_at.contains_key(&i) {
            out.push(Tok { k: K::Word, t: "phai_signed".into() });
        } else if let Some(&(end, how, u)) = tail_at.get(&i) {
            while out.last().is_some_and(|x: &Tok| x.k == K::Space) {
                out.pop();
            }
            out.extend([Tok { k: K::Punct, t: ",".into() }, num(how.to_string()), Tok { k: K::Punct, t: ",".into() }, num(u8::from(u).to_string())]);
            i = end;
            continue;
        } else {
            out.push(t[i].clone());
        }
        i += 1;
    }
    out
}

impl<'a> Reader<'a> {
    /// Every table the statement names, in one scope: each FROM's (to its own level's end) and
    /// UPDATE's.
    fn all_tables(&self) -> Scope {
        let mut scope = Vec::new();
        let mut open: Vec<usize> = Vec::new();
        for k in 0..self.s.len() {
            if self.punct(k, "(") {
                open.push(k);
            } else if self.punct(k, ")") {
                open.pop();
            }
            let end = open.last().map_or(self.s.len(), |&o| self.close[o]);
            if self.is(k, "FROM") {
                scope.extend(self.from(k + 1, end));
            } else if self.is(k, "UPDATE") {
                let mut a = k + 1;
                while self.is(a, "LOW_PRIORITY") || self.is(a, "IGNORE") {
                    a += 1;
                }
                let set = self.find(a, end, &["SET"]);
                scope.extend(self.from(a, set));
            }
        }
        scope
    }

    fn is(&self, k: usize, w: &str) -> bool {
        self.s.get(k).is_some_and(|x| x.is(w))
    }

    fn punct(&self, k: usize, p: &str) -> bool {
        self.s.get(k).is_some_and(|x| x.k == K::Punct && x.t == p)
    }

    fn is_name(&self, k: usize) -> bool {
        self.s.get(k).is_some_and(|x| matches!(x.k, K::Word | K::Name))
    }

    /// The first of `words` at this level of [a, b), or b.
    fn find(&self, a: usize, b: usize, words: &[&str]) -> usize {
        let mut k = a;
        while k < b {
            if self.punct(k, "(") {
                k = self.close[k] + 1;
                continue;
            }
            if self.s[k].k == K::Word && words.iter().any(|w| self.s[k].is(w)) {
                return k;
            }
            k += 1;
        }
        b
    }

    /// [a, b) split at its own commas.
    fn parts(&self, a: usize, b: usize) -> Vec<(usize, usize)> {
        let mut out = Vec::new();
        let (mut from, mut k) = (a, a);
        while k < b {
            if self.punct(k, "(") {
                k = self.close[k] + 1;
                continue;
            }
            if self.punct(k, ",") {
                out.push((from, k));
                from = k + 1;
            }
            k += 1;
        }
        out.push((from, b));
        out
    }

    /// The types of a SELECT's columns, [a, b) being `SELECT ...`. `plain_none`: None when all
    /// its columns are plain (the statement's own SELECT; a subquery's column is wanted).
    fn select(&self, a: usize, b: usize, outer: &[&Scope], plain_none: bool, depth: u32) -> Option<Vec<Option<Ty>>> {
        if depth > MAX_DEPTH || !self.is(a, "SELECT") || self.find(a, b, &["UNION", "EXCEPT", "INTERSECT"]) < b {
            return None;
        }
        let mut start = a + 1;
        while ["DISTINCT", "ALL", "DISTINCTROW", "HIGH_PRIORITY", "STRAIGHT_JOIN", "SQL_SMALL_RESULT", "SQL_BIG_RESULT", "SQL_BUFFER_RESULT", "SQL_NO_CACHE", "SQL_CACHE"].iter().any(|w| self.is(start, w)) {
            start += 1;
        }
        let end = self.find(start, b, CLAUSES);
        let items = self.parts(start, end);
        let plain = |&(x, y): &(usize, usize)| {
            (x..y).all(|k| if (k - x) % 2 == 0 { self.is_name(k) || self.punct(k, "*") } else { self.punct(k, ".") }) && (y - x) % 2 == 1 && !self.is(x, "NULL") && !self.is(x, "TRUE") && !self.is(x, "FALSE")
        };
        if plain_none && items.iter().all(plain) {
            return None;
        }
        let scope = if self.is(end, "FROM") { self.from(end + 1, b) } else { Vec::new() };
        let mut chain: Vec<&Scope> = outer.to_vec();
        chain.push(&scope);
        let mut out = Vec::with_capacity(items.len());
        for (x, y) in items {
            if y == x {
                return None;
            }
            // `*`, `t.*`: every column of the tables, none of them worked out here.
            if self.punct(y - 1, "*") && (y - x == 1 || self.punct(y - 2, ".")) {
                let q = (y - x >= 3).then(|| name_of(self.s[y - 3]));
                for src in scope.iter().filter(|s| q.as_ref().is_none_or(|q| q.eq_ignore_ascii_case(&s.alias))) {
                    out.extend(std::iter::repeat_n(None, src.cols.as_ref()?.len()));
                }
                continue;
            }
            let mut p = Expr { r: self, chain: &chain, pos: x, end: y, depth };
            let ty = p.expr(0);
            // Then an alias, or nothing.
            let rest = y - p.pos;
            let alias = rest == 0 || (rest == 1 && matches!(self.s[p.pos].k, K::Word | K::Name | K::Str)) || (rest == 2 && self.is(p.pos, "AS"));
            out.push(if alias { ty.ok().flatten() } else { None });
        }
        Some(out)
    }

    /// The tables of a FROM, [a, b) after the word.
    fn from(&self, a: usize, b: usize) -> Scope {
        let b = self.find(a, b, &CLAUSES[1..]);
        let mut scope = Vec::new();
        let mut table_next = true;
        let mut k = a;
        while k < b {
            let x = self.s[k];
            if self.punct(k, "(") {
                if table_next && (self.is(k + 1, "SELECT") || self.is(k + 1, "WITH")) {
                    // A derived table: its alias, its columns unknown.
                    k = self.close[k] + 1;
                    if self.is(k, "AS") {
                        k += 1;
                    }
                    let alias = if k < b && self.is_name(k) && !NOT_ALIAS.iter().any(|w| self.is(k, w)) {
                        k += 1;
                        name_of(self.s[k - 1])
                    } else {
                        String::new()
                    };
                    if k < b && self.punct(k, "(") {
                        k = self.close[k] + 1;
                    }
                    scope.push(Source { alias, cols: None });
                    table_next = false;
                } else if table_next {
                    k += 1; // a join in parentheses: its tables are this FROM's
                } else {
                    k = self.close[k] + 1;
                }
                continue;
            }
            if self.punct(k, ",") || x.is("JOIN") || x.is("STRAIGHT_JOIN") {
                table_next = true;
                k += 1;
                continue;
            }
            if x.is("ON") || x.is("USING") {
                table_next = false;
                k += 1;
                continue;
            }
            if table_next && self.is_name(k) && !x.is("LATERAL") {
                // [db.]table [AS] [alias] [index hints]
                let mut name = name_of(x);
                k += 1;
                while k + 1 < b && self.punct(k, ".") && self.is_name(k + 1) {
                    name = name_of(self.s[k + 1]);
                    k += 2;
                }
                if k < b && self.is(k, "AS") {
                    k += 1;
                }
                let alias = if k < b && self.is_name(k) && !NOT_ALIAS.iter().any(|w| self.is(k, w)) {
                    k += 1;
                    name_of(self.s[k - 1])
                } else {
                    name.clone()
                };
                scope.push(Source { alias, cols: (self.table)(&name) });
                table_next = false;
                continue;
            }
            k += 1;
        }
        scope
    }

    /// The type of the column `c` (of the table or alias `q`), innermost scope first.
    fn column(&self, chain: &[&Scope], q: Option<&str>, c: &str) -> Option<Ty> {
        for scope in chain.iter().rev() {
            if let Some(q) = q {
                if let Some(src) = scope.iter().find(|s| s.alias.eq_ignore_ascii_case(q)) {
                    return src.cols.as_ref()?.iter().find(|(n, _)| n.eq_ignore_ascii_case(c)).and_then(|(_, d)| declared(d));
                }
                continue;
            }
            let mut found: Option<Option<Ty>> = None;
            for src in scope.iter() {
                // A table whose columns aren't known may hold it.
                let cols = src.cols.as_ref()?;
                if let Some((_, d)) = cols.iter().find(|(n, _)| n.eq_ignore_ascii_case(c)) {
                    if found.is_some() {
                        return None;
                    }
                    found = Some(declared(d));
                }
            }
            if let Some(f) = found {
                return f;
            }
        }
        None
    }
}

/// An expression of [pos, end), read left to right by MySQL's precedence.
struct Expr<'r, 'a> {
    r: &'r Reader<'a>,
    chain: &'r [&'r Scope],
    pos: usize,
    end: usize,
    depth: u32,
}

impl<'r, 'a> Expr<'r, 'a> {
    /// The token at pos + `ahead`, if it is still this expression's.
    fn at(&self, ahead: usize) -> Option<&'a Tok> {
        (self.pos + ahead < self.end).then(|| self.r.s[self.pos + ahead])
    }

    fn word(&self, w: &str) -> bool {
        self.pos < self.end && self.r.is(self.pos, w)
    }

    fn punct(&self, p: &str) -> bool {
        self.pos < self.end && self.r.punct(self.pos, p)
    }

    /// Past the parenthesised group at pos.
    fn skip_group(&mut self) -> Result<(), ()> {
        if !self.punct("(") || self.r.close[self.pos] >= self.end {
            return Err(());
        }
        self.pos = self.r.close[self.pos] + 1;
        Ok(())
    }

    fn sub(&self, a: usize, b: usize) -> Expr<'r, 'a> {
        Expr { r: self.r, chain: self.chain, pos: a, end: b, depth: self.depth + 1 }
    }

    /// An expression that is all of [a, b) (after DISTINCT / ALL).
    fn whole(&self, a: usize, b: usize) -> Res {
        let mut e = self.sub(a, b);
        if e.word("DISTINCT") || e.word("ALL") {
            e.pos += 1;
        }
        let t = e.expr(0)?;
        if e.pos != b {
            return Err(());
        }
        Ok(t)
    }

    fn expr(&mut self, min: u8) -> Res {
        self.depth += 1;
        let r = self.expr_at(min);
        self.depth -= 1;
        r
    }

    fn expr_at(&mut self, min: u8) -> Res {
        if self.depth > MAX_DEPTH {
            return Err(());
        }
        let mut left = if self.word("NOT") {
            if min > 4 {
                return Err(());
            }
            self.pos += 1;
            self.expr(4)?;
            Some(Ty::Int(1))
        } else {
            self.unary()?
        };
        while self.pos < self.end {
            let x = self.r.s[self.pos];
            let up = if x.k == K::Word { x.t.to_ascii_uppercase() } else if x.k == K::Punct { x.t.clone() } else { break };
            let next_and = self.at(1).is_some_and(|n| n.k == K::Punct && n.t == "&");
            let prec: u8 = match up.as_str() {
                "OR" | "||" => 1,
                "XOR" => 2,
                "AND" => 3,
                "&" if next_and => 3,
                "=" | "==" | "<" | ">" | "<=" | ">=" | "<>" | "!=" | "IS" | "LIKE" | "REGEXP" | "RLIKE" | "IN" | "BETWEEN" | "SOUNDS" => 5,
                "NOT" if self.at(1).is_some_and(|n| ["LIKE", "IN", "BETWEEN", "REGEXP", "RLIKE"].iter().any(|w| n.is(w))) => 5,
                "|" => 6,
                "&" => 7,
                "<<" | ">>" => 8,
                "+" | "-" => 9,
                "*" | "/" | "%" | "DIV" | "MOD" => 10,
                "^" => 11,
                "COLLATE" => 13,
                _ => break,
            };
            if prec < min {
                break;
            }
            self.pos += 1;
            left = match up.as_str() {
                "OR" | "||" | "XOR" | "AND" | "&" if prec == 3 || prec < 3 => {
                    if up == "&" {
                        self.pos += 1;
                    }
                    self.expr(prec + 1)?;
                    Some(Ty::Int(1))
                }
                "COLLATE" => {
                    self.pos += 1;
                    left
                }
                "|" | "&" | "<<" | ">>" | "^" => {
                    self.expr(prec + 1)?;
                    Some(Ty::Int(20))
                }
                "+" | "-" | "*" | "/" | "%" | "DIV" | "MOD" => {
                    let right = self.expr(prec + 1)?;
                    let op = match up.as_str() {
                        "MOD" => "%",
                        o => o,
                    };
                    arith(op, left, right)
                }
                _ => {
                    self.compare(&up)?;
                    Some(Ty::Int(1))
                }
            };
        }
        Ok(left)
    }

    /// The right side of a comparison whose operator (`up`) was just passed.
    fn compare(&mut self, up: &str) -> Result<(), ()> {
        let mut up = up.to_string();
        if up == "NOT" {
            up = self.r.s[self.pos].t.to_ascii_uppercase();
            self.pos += 1;
        }
        match up.as_str() {
            "IS" => {
                if self.word("NOT") {
                    self.pos += 1;
                }
                if !["NULL", "TRUE", "FALSE", "UNKNOWN"].iter().any(|w| self.word(w)) {
                    return Err(());
                }
                self.pos += 1;
            }
            "IN" => self.skip_group()?,
            "BETWEEN" => {
                self.expr(6)?;
                if !self.word("AND") {
                    return Err(());
                }
                self.pos += 1;
                self.expr(6)?;
            }
            "LIKE" | "SOUNDS" => {
                if up == "SOUNDS" {
                    if !self.word("LIKE") {
                        return Err(());
                    }
                    self.pos += 1;
                }
                self.expr(6)?;
                if self.word("ESCAPE") {
                    self.pos += 1;
                    self.expr(6)?;
                }
            }
            _ => {
                // `<=>` comes as `<=` and `>`.
                if up == "<=" && self.punct(">") {
                    self.pos += 1;
                }
                if (self.word("ANY") || self.word("SOME") || self.word("ALL")) && self.r.punct(self.pos + 1, "(") {
                    self.pos += 1;
                    self.skip_group()?;
                } else {
                    self.expr(6)?;
                }
            }
        }
        Ok(())
    }

    fn unary(&mut self) -> Res {
        self.depth += 1;
        let r = if self.depth > MAX_DEPTH { Err(()) } else { self.unary_at() };
        self.depth -= 1;
        r
    }

    fn unary_at(&mut self) -> Res {
        if self.punct("-") {
            self.pos += 1;
            return Ok(match self.unary()? {
                Some(Ty::Text) => Some(Ty::Double),
                Some(Ty::Null) => None,
                t => t,
            });
        }
        if self.punct("+") || self.word("BINARY") {
            let binary = self.word("BINARY");
            self.pos += 1;
            let t = self.unary()?;
            return Ok(if binary { None } else { t });
        }
        if self.punct("~") || self.punct("!") {
            let bits = self.punct("~");
            self.pos += 1;
            self.unary()?;
            return Ok(Some(Ty::Int(if bits { 20 } else { 1 })));
        }
        self.primary()
    }

    fn primary(&mut self) -> Res {
        if self.pos >= self.end {
            return Err(());
        }
        let x = self.r.s[self.pos];
        match x.k {
            K::Num => {
                self.pos += 1;
                let t = x.t.to_ascii_lowercase();
                if t.starts_with("0x") || t.starts_with("0b") {
                    return Ok(None);
                }
                if t.contains('e') {
                    return Ok(Some(Ty::Double));
                }
                if !t.bytes().all(|b| b.is_ascii_digit() || b == b'.') {
                    return Err(());
                }
                Ok(Some(match t.split_once('.') {
                    Some((i, f)) => dec(i.len().max(1) as u32 + f.len() as u32, f.len() as u32),
                    None if t.len() > 19 => dec(t.len() as u32, 0),
                    None => Ty::Int(t.len() as u32),
                }))
            }
            K::Str => {
                while self.pos < self.end && self.r.s[self.pos].k == K::Str {
                    self.pos += 1;
                }
                Ok(Some(Ty::Text))
            }
            K::Param => {
                self.pos += 1;
                Ok(None)
            }
            K::Punct if x.t == "(" => {
                let close = self.r.close[self.pos];
                if close >= self.end {
                    return Err(());
                }
                let open = self.pos;
                self.pos = close + 1;
                if self.r.is(open + 1, "SELECT") {
                    let cols = self.r.select(open + 1, close, self.chain, false, self.depth + 1);
                    return Ok(cols.filter(|c| c.len() == 1).and_then(|c| c[0]));
                }
                self.whole(open + 1, close)
            }
            K::Word | K::Name => {
                let up = x.t.to_ascii_uppercase();
                if x.k == K::Word {
                    match up.as_str() {
                        "NULL" => {
                            self.pos += 1;
                            return Ok(Some(Ty::Null));
                        }
                        "TRUE" | "FALSE" => {
                            self.pos += 1;
                            return Ok(Some(Ty::Int(1)));
                        }
                        "CASE" => return self.case(),
                        "EXISTS" => {
                            self.pos += 1;
                            self.skip_group()?;
                            return Ok(Some(Ty::Int(1)));
                        }
                        "DATE" | "TIME" | "TIMESTAMP" if self.r.s.get(self.pos + 1).is_some_and(|n| n.k == K::Str) => {
                            self.pos += 2;
                            return Ok(None);
                        }
                        _ if up.starts_with('_') && self.r.s.get(self.pos + 1).is_some_and(|n| n.k == K::Str) => {
                            self.pos += 2;
                            return Ok(Some(Ty::Text));
                        }
                        _ if up.starts_with('@') => {
                            self.pos += 1;
                            return Ok(None);
                        }
                        _ if CLAUSES.contains(&up.as_str()) || ["SELECT", "INTERVAL", "AND", "OR", "NOT", "AS", "WHEN", "THEN", "ELSE", "END", "ROW"].contains(&up.as_str()) => return Err(()),
                        _ => {}
                    }
                    if self.r.punct(self.pos + 1, "(") {
                        self.pos += 1;
                        return self.call(&up);
                    }
                }
                // A column: [db.][table.]column
                let mut parts = vec![name_of(x)];
                self.pos += 1;
                while self.punct(".") && self.pos + 1 < self.end && self.r.is_name(self.pos + 1) {
                    parts.push(name_of(self.r.s[self.pos + 1]));
                    self.pos += 2;
                }
                let c = parts.pop().expect("a name");
                Ok(self.r.column(self.chain, parts.last().map(String::as_str), &c))
            }
            _ => Err(()),
        }
    }

    fn case(&mut self) -> Res {
        self.pos += 1;
        if !self.word("WHEN") {
            self.expr(0)?;
        }
        let mut results = Vec::new();
        while self.word("WHEN") {
            self.pos += 1;
            self.expr(0)?;
            if !self.word("THEN") {
                return Err(());
            }
            self.pos += 1;
            results.push(self.expr(0)?);
        }
        if self.word("ELSE") {
            self.pos += 1;
            results.push(self.expr(0)?);
        }
        if !self.word("END") || results.is_empty() {
            return Err(());
        }
        self.pos += 1;
        Ok(join_types(&results))
    }

    /// A function call, pos at its `(`.
    fn call(&mut self, up: &str) -> Res {
        let open = self.pos;
        self.skip_group()?;
        let close = self.pos - 1;
        // A window: OVER (...) or OVER name.
        if self.word("OVER") {
            self.pos += 1;
            if self.punct("(") {
                self.skip_group()?;
            } else if self.pos < self.end {
                self.pos += 1;
            }
        }
        if INT_FNS.contains(&up) {
            return Ok(Some(Ty::Int(21)));
        }
        if DOUBLE_FNS.contains(&up) {
            return Ok(Some(Ty::Double));
        }
        if TEXT_FNS.contains(&up) {
            return Ok(Some(Ty::Text));
        }
        let parts = if close == open + 1 { Vec::new() } else { self.r.parts(open + 1, close) };
        let args = |e: &Self| -> Result<Vec<Option<Ty>>, ()> { parts.iter().map(|&(a, b)| e.whole(a, b)).collect() };
        let r = self.r;
        // An integer written as such, `2` or `-1`.
        let int_lit = |(a, b): (usize, usize)| -> Option<i64> {
            let neg = r.punct(a, "-");
            let n = r.s.get(a + usize::from(neg)).filter(|t| t.k == K::Num && a + usize::from(neg) + 1 == b)?;
            let v: i64 = n.t.parse().ok()?;
            Some(if neg { -v } else { v })
        };
        Ok(match up {
            "CAST" | "CONVERT" => {
                let at = if up == "CAST" { self.r.find(open + 1, close, &["AS"]) } else { parts.get(1).map_or(close, |p| p.0 - 1) };
                if up == "CONVERT" && self.r.find(open + 1, close, &["USING"]) < close {
                    return Ok(Some(Ty::Text));
                }
                if at >= close {
                    return Err(());
                }
                let words: String = (at + 1..close).map(|k| self.r.s[k].t.as_str()).collect();
                declared(&words).filter(|t| *t != Ty::Text || words.to_ascii_lowercase().starts_with("char"))
            }
            "ABS" | "MIN" | "MAX" | "ANY_VALUE" => match args(self)?.as_slice() {
                [Some(Ty::Text)] if up == "ABS" => Some(Ty::Double),
                [Some(Ty::Null)] => None,
                [t] => *t,
                _ => None,
            },
            "ROUND" | "TRUNCATE" => {
                let a = args(self)?;
                let n = match parts.get(1) {
                    Some(&p) => int_lit(p),
                    None if up == "ROUND" => Some(0),
                    None => None,
                };
                match (a.first().copied().flatten(), n) {
                    (Some(Ty::Int(p)), _) => Some(Ty::Int(p)),
                    (Some(Ty::Double | Ty::Text), _) => Some(Ty::Double),
                    (Some(Ty::Dec(p, s)), Some(n)) if n >= i64::from(s) => Some(Ty::Dec(p, s)),
                    (Some(Ty::Dec(p, s)), Some(n)) => {
                        let to = n.max(0) as u32;
                        let int = p - u32::from(s);
                        Some(dec(int + u32::from(up == "ROUND") + to, to))
                    }
                    _ => None,
                }
            }
            "CEIL" | "CEILING" | "FLOOR" => match args(self)?.as_slice() {
                [Some(Ty::Int(p))] => Some(Ty::Int(*p)),
                [Some(Ty::Dec(p, s))] => Some(Ty::Int(p - u32::from(*s) + 1)),
                [Some(Ty::Double | Ty::Text)] => Some(Ty::Double),
                _ => None,
            },
            "SUM" | "AVG" => match args(self)?.as_slice() {
                [Some(t @ (Ty::Int(_) | Ty::Dec(..)))] => {
                    let (p, s) = t.ps().expect("a number");
                    Some(if up == "SUM" { dec(p + 22, s) } else { dec(p + DIV_INCREMENT, s + DIV_INCREMENT) })
                }
                [Some(Ty::Double | Ty::Text)] => Some(Ty::Double),
                _ => None,
            },
            "MOD" => match args(self)?.as_slice() {
                [a, b] => arith("%", *a, *b),
                _ => None,
            },
            "IF" => match args(self)?.as_slice() {
                [_, a, b] => join_types(&[*a, *b]),
                _ => None,
            },
            "IFNULL" | "COALESCE" | "GREATEST" | "LEAST" => {
                let a = args(self)?;
                if a.is_empty() {
                    None
                } else {
                    join_types(&a)
                }
            }
            "NULLIF" => match args(self)?.as_slice() {
                [Some(Ty::Null), _] => None,
                [a, _] => *a,
                _ => None,
            },
            _ => None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::super::{split, tokens};
    use super::*;

    /// MySQL 8.0.27's answers, through PHP's mysqli: the type, and the scale of a DECIMAL.
    /// Table t: id INT, i INT, d DECIMAL(10,2), q DECIMAL(15,5), n DECIMAL(10,0), f DOUBLE,
    /// v VARCHAR(10); u: id INT, d DECIMAL(8,3).
    fn of(list: &str) -> Vec<Option<Ty>> {
        let sql = if list.contains("FROM") { format!("SELECT {list}") } else { format!("SELECT {list} FROM t") };
        let t = split(tokens(&sql).unwrap()).remove(0);
        let table = |name: &str| -> Option<Vec<(String, String)>> {
            let cols: &[(&str, &str)] = match name.to_ascii_lowercase().as_str() {
                "t" => &[("id", "int"), ("i", "int"), ("d", "decimal(10,2)"), ("q", "decimal(15,5)"), ("n", "decimal(10,0)"), ("f", "double"), ("v", "varchar(10)"), ("dt", "date")],
                "u" => &[("id", "int"), ("d", "decimal(8,3)")],
                _ => return None,
            };
            Some(cols.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect())
        };
        result_types(&t, &table).unwrap_or_default()
    }

    fn one(e: &str) -> Option<Ty> {
        let v = of(e);
        assert_eq!(v.len(), 1, "{e}");
        v[0]
    }

    #[test]
    fn types_as_mysql_gives_them() {
        use Ty::*;
        // (expression, MySQL's type): DECIMAL's precision as MySQL's column length says
        // (length = precision + sign + point).
        let cases: &[(&str, Option<Ty>)] = &[
            ("d * 2", Some(Dec(11, 2))),
            ("d * 1.5", Some(Dec(12, 3))),
            ("q * d", Some(Dec(25, 7))),
            ("d + 1", Some(Dec(11, 2))),
            ("d + 1.5", Some(Dec(11, 2))),
            ("d + i", Some(Dec(13, 2))),
            ("d + f", Some(Double)),
            ("d - q", Some(Dec(16, 5))),
            ("d / 3", Some(Dec(14, 6))),
            ("i / 3", Some(Dec(14, 4))),
            ("d / q", Some(Dec(19, 6))),
            ("i DIV 3", Some(Int(20))),
            ("d DIV 3", Some(Int(20))),
            ("d % 7", Some(Dec(10, 2))),
            ("MOD(d, 3)", Some(Dec(10, 2))),
            ("-d", Some(Dec(10, 2))),
            ("ABS(d)", Some(Dec(10, 2))),
            ("ROUND(d)", Some(Dec(9, 0))),
            ("ROUND(d, 1)", Some(Dec(10, 1))),
            ("ROUND(d, 2)", Some(Dec(10, 2))),
            ("ROUND(d, 4)", Some(Dec(10, 2))),
            ("ROUND(q, 2)", Some(Dec(13, 2))),
            ("ROUND(d, -1)", Some(Dec(9, 0))),
            ("ROUND(i, 2)", Some(Int(10))),
            ("ROUND(f, 1)", Some(Double)),
            ("ROUND(i / 3, 2)", Some(Dec(13, 2))),
            ("TRUNCATE(d, 1)", Some(Dec(9, 1))),
            ("TRUNCATE(q, 2)", Some(Dec(12, 2))),
            ("CEIL(f)", Some(Double)),
            ("SUM(d)", Some(Dec(32, 2))),
            ("SUM(i)", Some(Dec(32, 0))),
            ("SUM(q * 2)", Some(Dec(38, 5))),
            ("SUM(f)", Some(Double)),
            ("AVG(d)", Some(Dec(14, 6))),
            ("AVG(i)", Some(Dec(14, 4))),
            ("AVG(f)", Some(Double)),
            ("MIN(d)", Some(Dec(10, 2))),
            ("MAX(q)", Some(Dec(15, 5))),
            ("IF(id = 1, 1, 2.5)", Some(Dec(2, 1))),
            ("IF(id = 1, d, q)", Some(Dec(15, 5))),
            ("IF(id = 1, i, d)", Some(Dec(12, 2))),
            ("IF(id = 1, i, f)", Some(Double)),
            ("IF(id = 1, d, 'x')", Some(Text)),
            ("IFNULL(d, 0)", Some(Dec(10, 2))),
            ("IFNULL(q, 1.5)", Some(Dec(15, 5))),
            ("COALESCE(d, q, 0)", Some(Dec(15, 5))),
            ("CASE WHEN id = 1 THEN d ELSE 0 END", Some(Dec(10, 2))),
            ("CASE id WHEN 1 THEN 1 WHEN 2 THEN 2.25 END", Some(Dec(3, 2))),
            ("NULLIF(d, 0)", Some(Dec(10, 2))),
            ("GREATEST(d, q)", Some(Dec(15, 5))),
            ("LEAST(i, d)", Some(Dec(12, 2))),
            ("CAST(i AS DECIMAL(10,3))", Some(Dec(10, 3))),
            ("CAST(f AS DECIMAL(8,1))", Some(Dec(8, 1))),
            ("CAST(d AS SIGNED)", Some(Int(20))),
            ("CAST(d AS CHAR)", Some(Text)),
            ("1.5", Some(Dec(2, 1))),
            ("2.50", Some(Dec(3, 2))),
            ("1e2", Some(Double)),
            ("0.1 + 0.2", Some(Dec(3, 1))),
            ("i * 1.0", Some(Dec(12, 1))),
            ("d * f", Some(Double)),
            ("v + 1", Some(Double)),
            ("v * d", Some(Double)),
            ("(SELECT d FROM t WHERE id = 1)", Some(Dec(10, 2))),
            ("(SELECT SUM(d) FROM t)", Some(Dec(32, 2))),
            ("POW(d, 2)", Some(Double)),
            ("SQRT(d)", Some(Double)),
        ];
        for (e, want) in cases {
            assert_eq!(one(e), *want, "{e}");
        }
        // Integers and comparisons: an integer, whatever its digits.
        for e in ["3", "CEIL(d)", "FLOOR(q)", "COUNT(d)", "d = 200", "d > 1", "i % 7", "d <=> 1", "d IS NULL", "v LIKE 'x%'", "i IN (1, 2)", "i NOT BETWEEN 1 AND 3", "NOT i", "EXISTS (SELECT 1)", "i > 1 AND i < 3"] {
            assert!(matches!(one(e), Some(Int(_))), "{e}");
        }
    }

    #[test]
    fn names_and_scopes() {
        use Ty::*;
        // Aliases, qualifiers, joins, a correlated subquery.
        assert_eq!(of("x.d * 2 AS a, u.d + 0 b FROM t x JOIN u ON u.id = x.id"), vec![Some(Dec(11, 2)), Some(Dec(9, 3))]);
        assert_eq!(of("`x`.`d` * 2 FROM t AS `x`"), vec![Some(Dec(11, 2))]);
        assert_eq!(of("(SELECT SUM(u.d) FROM u WHERE u.id = t.id) * 1 FROM t"), vec![Some(Dec(31, 3))]);
        // A name both tables have, unqualified: can't be told.
        assert_eq!(of("d * 2 FROM t, u"), vec![None]);
        // Stars: each table's columns, as they come.
        assert_eq!(of("*, d * 2 FROM u"), vec![None, None, Some(Dec(9, 3))]);
        assert_eq!(of("u.*, i + 1 FROM t JOIN u USING (id)"), vec![None, None, Some(Int(11))]);
        // A derived table's columns aren't known; a star over one, nothing.
        assert_eq!(of("s * 2 FROM (SELECT d AS s FROM t) z"), vec![None]);
        assert_eq!(of("*, 1 FROM (SELECT d FROM t) z"), Vec::<Option<Ty>>::new());
        // Plain columns only, a UNION, not a SELECT: nothing to add.
        assert_eq!(of("d, x.q FROM t x"), Vec::<Option<Ty>>::new());
        assert_eq!(of("d * 2 FROM t UNION SELECT 1"), Vec::<Option<Ty>>::new());
        // What it can't read is None for that column only.
        assert_eq!(of("d + INTERVAL 1 DAY, d * 2, @v, ?, NOW(), dt FROM t"), vec![None, Some(Dec(11, 2)), None, None, None, None]);
        assert_eq!(of("1 + 1, 'a' 'b', NULL, SUM(d) OVER (PARTITION BY i) FROM t"), vec![Some(Int(2)), Some(Text), Some(Null), Some(Dec(32, 2))]);
    }

    #[test]
    fn signed_casts_told_what_x_is() {
        let cast = |sql: &str| {
            let t = split(tokens(sql).unwrap()).remove(0);
            let table = |name: &str| -> Option<Vec<(String, String)>> {
                (name == "t").then(|| [("d", "decimal(10,2)"), ("f", "double"), ("v", "varchar(9)"), ("i", "int")].iter().map(|(a, b)| (a.to_string(), b.to_string())).collect())
            };
            super::super::join(&signed_casts(t, &table))
        };
        assert_eq!(cast("SELECT CAST(d AS SIGNED), CAST(f AS SIGNED INTEGER), CAST(v AS UNSIGNED), CAST(x.i * 2 AS SIGNED) FROM t x"), "SELECT phai_signed(d,1,0), phai_signed(f,2,0), phai_signed(v,0,1), phai_signed(x.i * 2,1,0) FROM t x");
        assert_eq!(cast("UPDATE t SET i = CAST(f AS SIGNED) WHERE CAST(CAST(v AS SIGNED) AS UNSIGNED) > 1"), "UPDATE t SET i = phai_signed(f,2,0) WHERE phai_signed(phai_signed(v,0,0),1,1) > 1");
        // Not known (a name no table named has, a parameter): 3; another CAST: as it is.
        assert_eq!(cast("SELECT CAST(zz AS SIGNED), CAST(? AS SIGNED), CAST(d AS CHAR) FROM t"), "SELECT phai_signed(zz,3,0), phai_signed(?,3,0), CAST(d AS CHAR) FROM t");
        assert_eq!(cast("SELECT CAST(d AS SIGNED"), "SELECT CAST(d AS SIGNED");
    }

    #[test]
    fn large_and_odd_input() {
        // Deep nesting and long lists: each token read once or twice (no square of the count).
        let deep = |n: usize| format!("{}d{}", "(".repeat(n), ")".repeat(n));
        assert_eq!(one(&deep(100)), Some(Ty::Dec(10, 2)));
        assert_eq!(one(&deep(100_000)), None);
        assert_eq!(one(&format!("{}d", "-".repeat(100_000))), None);
        assert_eq!(one(&format!("{}1", "NOT ".repeat(100_000))), None);
        let nested = format!("{}d{}", "(SELECT ".repeat(1000), " FROM t)".repeat(1000));
        assert_eq!(one(&nested), None);
        let wide: Vec<String> = (0..5000).map(|k| format!("d * {k}")).collect();
        let start = std::time::Instant::now();
        assert_eq!(of(&wide.join(", ")).len(), 5000);
        assert!(start.elapsed().as_secs() < 5);
        // Unbalanced or cut short: nothing, never a panic.
        for bad in ["d * (2", "d *", "CASE WHEN 1 THEN END", "CAST(d AS)", "ROUND(", "x.", "IF(1, 2)", "d BETWEEN 1", "CASE"] {
            let _ = of(bad);
        }
        // Precision and scale stop at 65 and 30, as MySQL's.
        assert_eq!(one("q * q * q * q * q"), Some(Ty::Dec(65, 25)));
        assert_eq!(one("q / 3 / 3 / 3 / 3 / 3 / 3"), Some(Ty::Dec(39, 29)));
        assert_eq!(one("q / 3 / 3 / 3 / 3 / 3 / 3 / 3"), Some(Ty::Dec(43, 30)));
    }
}
