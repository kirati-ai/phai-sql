//! A value going into a DATE, DATETIME, TIMESTAMP or DECIMAL column, stored as MySQL stores it
//! (docs/dialect.md, 3 and 25). SQLite stores what it is given, so the server writes each such
//! value in MySQL's form before the statement runs ([`store_values`]):
//! - dates: MySQL takes '2026-12-06' into a DATETIME and keeps '2026-12-06 00:00:00', takes
//!   '2026/12/6', '20261206' and 20261206, rounds a fraction to the column's digits, and drops a
//!   time going into a DATE. A value that isn't a date is left as it is: the column's CHECK
//!   refuses it with MySQL's error 1292;
//! - DECIMAL(p,s): MySQL rounds to s digits, half away from zero (0.125 into DECIMAL(10,2) is
//!   0.13, and every sum after it adds 0.13), refuses a number past p - s digits before the point
//!   (1264) and a text that isn't a number (1366); with IGNORE it keeps the nearest end, or a
//!   text's leading number, instead (mysqlfn.rs `store_decimal`).
//!
//! A literal ('2026-12-06', 20261206, 0.125) is written out again, already in that form, so the
//! statement stays plain SQLite; anything else (a `?`, an expression) is wrapped in
//! `phai_store_date(value, fsp)` or `phai_store_decimal(value, p, s, 'column', ignore)`, which do
//! the same when the statement runs. The places a value meets a column: INSERT / REPLACE's VALUES
//! rows (with or without a column list), its SET form and its SELECT's list (not through `*` or a
//! UNION: what a SELECT reads from a column of the same kind is already in its form), ON
//! DUPLICATE KEY UPDATE's and UPDATE's SET lists.

use super::{args, next_solid, punct, word, Tok, K};
use crate::error::Result;
use crate::value::Value;

/// How a column keeps what goes into it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Store {
    /// A DATE (-1), or a DATETIME / TIMESTAMP with so many digits of a second.
    Date(i64),
    /// DECIMAL(precision, scale).
    Dec(u32, u8),
}

/// A table's columns in order, each with how it stores a value (None: as given).
pub(crate) type Cols<'a> = &'a dyn Fn(&str) -> Vec<(String, Option<Store>)>;

/// How a column of this declared type stores ("datetime(3)", "timestamp phai_on_update", "date",
/// "decimal(10,2)").
pub(crate) fn kind(decl: &str) -> Option<Store> {
    if let Some((p, s)) = crate::server::origin::decimal_of(decl) {
        return Some(Store::Dec(p, s));
    }
    let d = decl.trim().to_ascii_lowercase();
    let word: String = d.chars().take_while(|c| c.is_ascii_alphabetic()).collect();
    let fsp = || d.find('(').and_then(|o| d[o + 1..].split(')').next()).and_then(|n| n.trim().parse::<i64>().ok()).unwrap_or(0);
    match word.as_str() {
        "date" => Some(Store::Date(-1)),
        "datetime" | "timestamp" => Some(Store::Date(fsp())),
        _ => None,
    }
}

fn top_from(t: &[Tok], from: usize, f: impl Fn(&Tok) -> bool) -> Option<usize> {
    let mut d = 0i32;
    for (i, x) in t.iter().enumerate().skip(from) {
        if x.k == K::Punct && x.t == "(" {
            d += 1;
        } else if x.k == K::Punct && x.t == ")" {
            d -= 1;
        } else if d == 0 && f(x) {
            return Some(i);
        }
    }
    None
}

fn close(t: &[Tok], open: usize) -> Option<usize> {
    let mut d = 0i32;
    for (i, x) in t.iter().enumerate().skip(open) {
        if x.k == K::Punct && x.t == "(" {
            d += 1;
        } else if x.k == K::Punct && x.t == ")" {
            d -= 1;
            if d == 0 {
                return Some(i);
            }
        }
    }
    None
}

fn bare(x: &Tok) -> String {
    x.t.trim_matches('"').to_string()
}

/// A literal's value: a string (in SQLite's form by now) or a whole number.
fn literal(x: &Tok) -> Option<Value> {
    match x.k {
        K::Str => {
            let inner = x.t.strip_prefix('\'')?.strip_suffix('\'')?;
            Some(Value::Text(inner.replace("''", "'")))
        }
        K::Num => x.t.parse::<i64>().ok().map(Value::Integer),
        _ => None,
    }
}

/// One value (its tokens, spaces included) as it goes into the column `col`, of kind `kind`.
/// `ignore`: the statement says IGNORE.
fn value(v: &[Tok], kind: Store, col: &str, ignore: bool) -> Vec<Tok> {
    match kind {
        Store::Date(fsp) => date_value(v, fsp),
        Store::Dec(p, s) => decimal_value(v, p, s, col, ignore),
    }
}

fn decimal_value(v: &[Tok], p: u32, s: u8, col: &str, ignore: bool) -> Vec<Tok> {
    let lead = v.iter().take_while(|x| x.k == K::Space).count();
    let solid: Vec<&Tok> = v.iter().filter(|x| x.k != K::Space).collect();
    // A number's digits as written (a text to store_decimal), so 12345678901234567.89 is not
    // first read as the REAL 12345678901234568.
    let number = match solid.as_slice() {
        [x] if x.k == K::Num => Some(x.t.clone()),
        [m, x] if m.k == K::Punct && m.t == "-" && x.k == K::Num => Some(format!("-{}", x.t)),
        _ => None,
    };
    let lit = match solid.as_slice() {
        [] => return v.to_vec(),
        [x] if x.is("DEFAULT") || x.is("NULL") => return v.to_vec(),
        _ if number.is_some() => number.clone().map(Value::Text),
        [x] if x.k == K::Str => literal(x),
        _ => None,
    };
    let mut out: Vec<Tok> = v[..lead].to_vec();
    if let Some(stored) = lit.and_then(|l| crate::sql::mysqlfn::store_decimal(&l, p, s, ignore).ok()) {
        // A whole number as an integer: `12345678901234567.00` would be read as a REAL, and lose
        // its last digit.
        let t = match stored {
            Value::Integer(i) => i.to_string(),
            _ => crate::sql::mysqlfn::decimal_text(&stored, s),
        };
        out.push(Tok { k: K::Num, t });
        return out;
    }
    // Worked out as the statement runs (a literal that is refused, too: the error then comes
    // with MySQL's number). A number goes as its text, so its digits still arrive as written.
    out.extend([word("phai_store_decimal"), punct("(")]);
    match number {
        Some(n) => out.push(Tok { k: K::Str, t: format!("'{n}'") }),
        None => out.extend(v[lead..].iter().cloned()),
    }
    for x in [Tok { k: K::Num, t: p.to_string() }, Tok { k: K::Num, t: s.to_string() }, Tok { k: K::Str, t: format!("'{}'", col.replace('\'', "''")) }, Tok { k: K::Num, t: u8::from(ignore).to_string() }] {
        out.push(punct(","));
        out.push(x);
    }
    out.push(punct(")"));
    out
}

fn date_value(v: &[Tok], fsp: i64) -> Vec<Tok> {
    let solid: Vec<&Tok> = v.iter().filter(|x| x.k != K::Space).collect();
    if solid.is_empty() {
        return v.to_vec();
    }
    if solid.len() == 1 {
        let x = solid[0];
        if x.is("DEFAULT") || x.is("NULL") {
            return v.to_vec();
        }
        if let Some(lit) = literal(x) {
            return match crate::sql::mysqlfn::store(&lit, fsp) {
                Some(s) => {
                    let lead: Vec<Tok> = v.iter().take_while(|x| x.k == K::Space).cloned().collect();
                    let mut out = lead;
                    out.push(Tok { k: K::Str, t: format!("'{s}'") });
                    out
                }
                None => v.to_vec(),
            };
        }
    }
    let lead = v.iter().take_while(|x| x.k == K::Space).count();
    let mut out: Vec<Tok> = v[..lead].to_vec();
    out.extend([word("phai_store_date"), punct("(")]);
    out.extend(v[lead..].iter().cloned());
    out.extend([punct(","), Tok { k: K::Num, t: fsp.to_string() }, punct(")")]);
    out
}

/// Each `col = expr` from `from` to `to` whose column is one of `cols` that stores in its own way
/// (named alone, or with `qual`, the table's name or alias): its value written as MySQL stores it.
fn set_list(t: &[Tok], from: usize, to: usize, cols: &[(String, Option<Store>)], qual: &[String], ignore: bool) -> Vec<Tok> {
    let mut out = Vec::new();
    for (n, a) in args(t, from, to).into_iter().enumerate() {
        if n > 0 {
            out.push(punct(","));
        }
        let Some(eq) = top_from(&a, 0, |x| x.k == K::Punct && x.t == "=") else {
            out.extend(a);
            continue;
        };
        let lhs: Vec<&Tok> = a[..eq].iter().filter(|x| x.k != K::Space).collect();
        let col = match lhs.as_slice() {
            [c] => Some(bare(c)),
            [q, d, c] if d.t == "." && qual.iter().any(|n| n.eq_ignore_ascii_case(&bare(q))) => Some(bare(c)),
            _ => None,
        };
        let found = col.and_then(|c| cols.iter().find(|(n, _)| n.eq_ignore_ascii_case(&c)).and_then(|(n, k)| k.map(|k| (n.clone(), k))));
        match found {
            Some((name, k)) => {
                out.extend(a[..=eq].iter().cloned());
                out.extend(value(&a[eq + 1..], k, &name, ignore));
            }
            None => out.extend(a),
        }
    }
    out
}

/// A table named at `i` (`name` or `db.name`): its name and the index after it.
fn table_at(t: &[Tok], i: usize) -> Option<(String, usize)> {
    let mut name = i;
    let mut after = next_solid(t, i + 1);
    if let Some(dot) = after.filter(|&d| t[d].t == ".") {
        name = next_solid(t, dot + 1)?;
        after = next_solid(t, name + 1);
    }
    matches!(t[name].k, K::Word | K::Name).then(|| (bare(&t[name]), after.unwrap_or(t.len())))
}

/// A SELECT's list (from its SELECT at `sel` to `end`), each item whose place is a column of
/// `kinds` written as that column stores it. Through `*` or a UNION, as it is.
fn select_list(t: &[Tok], sel: usize, end: usize, kinds: &[Option<(String, Store)>], ignore: bool) -> Vec<Tok> {
    let as_is = || t[sel..end].to_vec();
    if top_from(t, sel, |x| x.is("UNION") || x.is("EXCEPT") || x.is("INTERSECT")).is_some_and(|u| u < end) {
        return as_is();
    }
    let mut start = sel + 1;
    while let Some(m) = next_solid(t, start).filter(|&m| m < end && ["DISTINCT", "ALL", "DISTINCTROW", "HIGH_PRIORITY", "STRAIGHT_JOIN", "SQL_SMALL_RESULT", "SQL_BIG_RESULT", "SQL_BUFFER_RESULT", "SQL_NO_CACHE"].iter().any(|w| t[m].is(w))) {
        start = m + 1;
    }
    let list_end = top_from(t, start, |x| ["FROM", "INTO", "WHERE", "GROUP", "HAVING", "ORDER", "LIMIT", "WINDOW", "FOR", "LOCK"].iter().any(|w| x.is(w))).map_or(end, |e| e.min(end));
    let mut out = t[sel..start].to_vec();
    for (n, a) in args(t, start, list_end).into_iter().enumerate() {
        if n > 0 {
            out.push(punct(","));
        }
        let solid: Vec<&Tok> = a.iter().filter(|x| x.k != K::Space).collect();
        if solid.last().is_some_and(|x| x.k == K::Punct && x.t == "*") {
            // Past a star, the places aren't known.
            out.extend(a);
            out.extend(t[list_end..end].iter().cloned());
            return out;
        }
        let Some((name, k)) = kinds.get(n).cloned().flatten() else {
            out.extend(a);
            continue;
        };
        // The expression without its alias (`x AS a`, `x a`).
        let cut = if a.iter().any(|x| x.is("INTERVAL")) {
            None
        } else {
            super::updates::alias_of(&a, 0, a.len()).map(|al| {
                let p = a[..al].iter().rposition(|x| x.k != K::Space).expect("an expression before it");
                if a[p].is("AS") {
                    p
                } else {
                    al
                }
            })
        };
        let cut = cut.unwrap_or(a.len());
        let expr_end = a[..cut].iter().rposition(|x| x.k != K::Space).map_or(cut, |p| p + 1);
        out.extend(value(&a[..expr_end], k, &name, ignore));
        out.extend(a[expr_end..].iter().cloned());
    }
    out.extend(t[list_end..end].iter().cloned());
    out
}

/// The statement (MySQL's tokens, before translation) with every value going into a DATE,
/// DATETIME, TIMESTAMP or DECIMAL column written as MySQL stores it. `cols` gives a table's
/// columns.
pub(crate) fn store_values(t: Vec<Tok>, cols: Cols) -> Result<Vec<Tok>> {
    let Some(f) = next_solid(&t, 0) else { return Ok(t) };
    let ignore = top_from(&t, f + 1, |x| x.k != K::Space && !x.is("LOW_PRIORITY") && !x.is("DELAYED") && !x.is("HIGH_PRIORITY")).is_some_and(|k| t[k].is("IGNORE"));
    if t[f].is("UPDATE") {
        let Some(set) = top_from(&t, f + 1, |x| x.is("SET")) else { return Ok(t) };
        let mut k = match next_solid(&t, f + 1) {
            Some(k) => k,
            None => return Ok(t),
        };
        while t[k].is("LOW_PRIORITY") || t[k].is("IGNORE") {
            k = match next_solid(&t, k + 1) {
                Some(k) => k,
                None => return Ok(t),
            };
        }
        let Some((table, after)) = table_at(&t, k) else { return Ok(t) };
        let c = cols(&table);
        if !c.iter().any(|(_, k)| k.is_some()) {
            return Ok(t);
        }
        let mut qual = vec![table];
        if let Some(a) = next_solid(&t, after).filter(|&a| a < set) {
            let a = if t[a].is("AS") { next_solid(&t, a + 1).unwrap_or(a) } else { a };
            if matches!(t[a].k, K::Word | K::Name) && !t[a].is("SET") && !t[a].is("JOIN") {
                qual.push(bare(&t[a]));
            }
        }
        let end = top_from(&t, set + 1, |x| x.is("WHERE") || x.is("ORDER") || x.is("LIMIT")).unwrap_or(t.len());
        let mut end = end;
        while end > set + 1 && (t[end - 1].k == K::Space || t[end - 1].t == ";") {
            end -= 1;
        }
        let mut out = t[..=set].to_vec();
        out.extend(set_list(&t, set + 1, end, &c, &qual, ignore));
        out.extend(t[end..].iter().cloned());
        return Ok(out);
    }
    if !(t[f].is("INSERT") || t[f].is("REPLACE")) {
        return Ok(t);
    }
    let Some(into) = top_from(&t, f + 1, |x| matches!(x.k, K::Word | K::Name) && !["LOW_PRIORITY", "DELAYED", "HIGH_PRIORITY", "IGNORE", "INTO"].iter().any(|w| x.is(w))) else { return Ok(t) };
    let Some((table, after)) = table_at(&t, into) else { return Ok(t) };
    let c = cols(&table);
    if !c.iter().any(|(_, k)| k.is_some()) {
        return Ok(t);
    }
    let mut out: Vec<Tok> = t[..after.min(t.len())].to_vec();
    let mut i = after;
    // The column list, or the table's columns in order.
    let with_kind = |(n, k): &(String, Option<Store>)| k.map(|k| (n.clone(), k));
    let mut kinds: Vec<Option<(String, Store)>> = c.iter().map(with_kind).collect();
    if let Some(o) = next_solid(&t, i).filter(|&o| t[o].k == K::Punct && t[o].t == "(") {
        let Some(cl) = close(&t, o) else { return Ok(t) };
        kinds = args(&t, o + 1, cl).iter().map(|a| a.iter().rev().find(|x| x.k != K::Space).and_then(|x| c.iter().find(|(n, _)| n.eq_ignore_ascii_case(&bare(x))).and_then(with_kind))).collect();
        out.extend(t[i..=cl].iter().cloned());
        i = cl + 1;
    }
    let dup = top_from(&t, i, |x| x.is("DUPLICATE"));
    let body_end = dup.map(|d| (i..d).rev().find(|&j| t[j].is("ON")).unwrap_or(d)).unwrap_or(t.len());
    let Some(w) = next_solid(&t, i).filter(|&w| w < body_end) else { return Ok(t) };
    if t[w].is("VALUES") || t[w].is("VALUE") {
        out.extend(t[i..=w].iter().cloned());
        let mut j = w + 1;
        while j < body_end {
            if t[j].k == K::Punct && t[j].t == "(" {
                let Some(cl) = close(&t, j) else { return Ok(t) };
                out.push(t[j].clone());
                for (n, a) in args(&t, j + 1, cl).into_iter().enumerate() {
                    if n > 0 {
                        out.push(punct(","));
                    }
                    match kinds.get(n).cloned().flatten() {
                        Some((name, k)) => out.extend(value(&a, k, &name, ignore)),
                        None => out.extend(a),
                    }
                }
                out.push(t[cl].clone());
                j = cl + 1;
            } else if t[j].k == K::Punct && t[j].t == "," || t[j].k == K::Space {
                out.push(t[j].clone());
                j += 1;
            } else {
                // AS alias (MySQL 8.0.19's row alias) and the rest, as written.
                out.extend(t[j..body_end].iter().cloned());
                j = body_end;
            }
        }
    } else if t[w].is("SET") {
        let mut end = body_end;
        while end > w + 1 && (t[end - 1].k == K::Space || t[end - 1].t == ";") {
            end -= 1;
        }
        out.extend(t[i..=w].iter().cloned());
        out.extend(set_list(&t, w + 1, end, &c, std::slice::from_ref(&table), ignore));
        out.extend(t[end..body_end].iter().cloned());
    } else if t[w].is("SELECT") {
        out.extend(t[i..w].iter().cloned());
        out.extend(select_list(&t, w, body_end, &kinds, ignore));
    } else {
        out.extend(t[i..body_end].iter().cloned());
    }
    if let Some(d) = dup {
        // ON DUPLICATE KEY UPDATE's SET list.
        let Some(u) = top_from(&t, d, |x| x.is("UPDATE")) else { return Ok(t) };
        let mut end = t.len();
        while end > u + 1 && (t[end - 1].k == K::Space || t[end - 1].t == ";") {
            end -= 1;
        }
        out.extend(t[body_end..=u].iter().cloned());
        out.extend(set_list(&t, u + 1, end, &c, std::slice::from_ref(&table), ignore));
        out.extend(t[end..].iter().cloned());
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::super::{join, split, tokens};
    use super::*;

    fn cols(name: &str) -> Vec<(String, Option<Store>)> {
        match name {
            "t" => vec![("id".into(), None), ("d".into(), Some(Store::Date(0))), ("day".into(), Some(Store::Date(-1))), ("ms".into(), Some(Store::Date(3))), ("note".into(), None)],
            "m" => vec![("id".into(), None), ("amt".into(), Some(Store::Dec(5, 2))), ("n".into(), Some(Store::Dec(4, 0))), ("note".into(), None)],
            _ => vec![("x".into(), None)],
        }
    }

    fn st(sql: &str) -> String {
        let t = split(tokens(sql).unwrap()).remove(0);
        join(&store_values(t, &cols).unwrap())
    }

    #[test]
    fn decimals() {
        // Literals stored already rounded; anything else through phai_store_decimal.
        assert_eq!(st("INSERT INTO m VALUES (1, 0.125, 0.5, '0.125'), (2, -0.125, '7.5', 1)"), "INSERT INTO m VALUES (1, 0.13, 1, '0.125'), (2, -0.13, 8, 1)");
        assert_eq!(st("INSERT INTO m (amt) VALUES (?), (1.005e0), (NULL), (DEFAULT), (999.995), ('abc')"), "INSERT INTO m (amt) VALUES (phai_store_decimal(?,5,2,'amt',0)), (1.01), (NULL), (DEFAULT), (phai_store_decimal('999.995',5,2,'amt',0)), (phai_store_decimal('abc',5,2,'amt',0))");
        assert_eq!(st("INSERT IGNORE INTO m (amt) VALUES (999.995), (?)"), "INSERT IGNORE INTO m (amt) VALUES (999.99), (phai_store_decimal(?,5,2,'amt',1))");
        assert_eq!(st("UPDATE m SET amt = amt / 3, note = 0.125 WHERE id = 1"), "UPDATE m SET amt = phai_store_decimal(amt / 3,5,2,'amt',0), note = 0.125 WHERE id = 1");
        assert_eq!(st("UPDATE IGNORE m SET amt = 2.555"), "UPDATE IGNORE m SET amt = 2.56");
        assert_eq!(st("INSERT INTO m SET amt = 1.234, id = 1 ON DUPLICATE KEY UPDATE amt = amt + VALUES(amt)"), "INSERT INTO m SET amt = 1.23, id = 1 ON DUPLICATE KEY UPDATE amt = phai_store_decimal(amt + VALUES(amt),5,2,'amt',0)");
        // INSERT ... SELECT: each item by its place, its alias kept; not past a star or a UNION.
        assert_eq!(st("INSERT INTO m (id, amt) SELECT id, x * 1.1 AS a FROM o WHERE 1"), "INSERT INTO m (id, amt) SELECT id, phai_store_decimal(x * 1.1,5,2,'amt',0) AS a FROM o WHERE 1");
        assert_eq!(st("INSERT INTO m (amt, n) SELECT DISTINCT 0.125 v, `q` FROM o"), "INSERT INTO m (amt, n) SELECT DISTINCT 0.13 v, phai_store_decimal(\"q\",4,0,'n',0) FROM o");
        assert_eq!(st("INSERT INTO m SELECT * FROM o"), "INSERT INTO m SELECT * FROM o");
        assert_eq!(st("INSERT INTO m (amt) SELECT x FROM o UNION SELECT y FROM p"), "INSERT INTO m (amt) SELECT x FROM o UNION SELECT y FROM p");
        assert_eq!(st("INSERT INTO t (d) SELECT x FROM o"), "INSERT INTO t (d) SELECT phai_store_date(x,0) FROM o");
        assert_eq!(kind("decimal(10,2)"), Some(Store::Dec(10, 2)));
        assert_eq!(kind("numeric"), None);
    }

    #[test]
    fn values_rows() {
        assert_eq!(st("INSERT INTO t VALUES (1, '2026-12-06', '2026-12-06 10:00', '2026-12-06 10:00:00.1234', '2026-12-06')"), "INSERT INTO t VALUES (1, '2026-12-06 00:00:00', '2026-12-06', '2026-12-06 10:00:00.123', '2026-12-06')");
        assert_eq!(st("INSERT INTO t (note, d) VALUES ('2026-12-06', 20261206), ('x', ?)"), "INSERT INTO t (note, d) VALUES ('2026-12-06', '2026-12-06 00:00:00'), ('x', phai_store_date(?,0))");
        assert_eq!(st("INSERT IGNORE INTO `t` (`d`) VALUES (NULL), (DEFAULT), ('2026-02-30'), (NOW())"), "INSERT IGNORE INTO \"t\" (\"d\") VALUES (NULL), (DEFAULT), ('2026-02-30'), (phai_store_date(NOW(),0))");
        assert_eq!(st("REPLACE INTO t (id, d) VALUES (1, '2026/12/6')"), "REPLACE INTO t (id, d) VALUES (1, '2026-12-06 00:00:00')");
        assert_eq!(st("INSERT INTO other VALUES ('2026-12-06')"), "INSERT INTO other VALUES ('2026-12-06')");
    }

    #[test]
    fn set_lists() {
        assert_eq!(st("UPDATE t SET d = '2026-12-06', note = '2026-12-06' WHERE id = 1"), "UPDATE t SET d = '2026-12-06 00:00:00', note = '2026-12-06' WHERE id = 1");
        assert_eq!(st("UPDATE t AS a JOIN o ON o.x = a.id SET a.d = o.x, o.x = 1"), "UPDATE t AS a JOIN o ON o.x = a.id SET a.d = phai_store_date(o.x,0), o.x = 1");
        assert_eq!(st("INSERT INTO t SET id = 1, day = '2026-12-06 10:00'"), "INSERT INTO t SET id = 1, day = '2026-12-06'");
        assert_eq!(st("INSERT INTO t (id, d) VALUES (1, '2026-12-06') ON DUPLICATE KEY UPDATE d = VALUES(d), day = '2026-12-07 01:02:03';"), "INSERT INTO t (id, d) VALUES (1, '2026-12-06 00:00:00') ON DUPLICATE KEY UPDATE d = phai_store_date(VALUES(d),0), day = '2026-12-07'");
        assert_eq!(st("INSERT INTO t (id, d) SELECT id, d FROM t"), "INSERT INTO t (id, d) SELECT id, phai_store_date(d,0) FROM t");
    }

    #[test]
    fn kinds() {
        assert_eq!(kind("datetime"), Some(Store::Date(0)));
        assert_eq!(kind("DATETIME(3)"), Some(Store::Date(3)));
        assert_eq!(kind("timestamp phai_on_update(6)"), Some(Store::Date(6)));
        assert_eq!(kind("date"), Some(Store::Date(-1)));
        assert_eq!(kind("varchar(10)"), None);
        assert_eq!(kind("dates"), None);
    }
}
