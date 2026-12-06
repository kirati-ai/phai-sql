//! A value going into a DATE, DATETIME or TIMESTAMP column, stored as MySQL stores it
//! (docs/dialect.md, 3): MySQL takes '2026-12-06' into a DATETIME and keeps '2026-12-06
//! 00:00:00', takes '2026/12/6', '20261206' and 20261206, rounds a fraction to the column's
//! digits, and drops a time going into a DATE. SQLite stores what it is given, so the server
//! writes each such value in MySQL's form before the statement runs ([`store_dates`]):
//! - a literal ('2026-12-06', 20261206) is written out again, already in that form, so the
//!   statement stays plain SQLite;
//! - anything else (a `?`, an expression) is wrapped in `phai_store_date(value, fsp)`
//!   (src/sql/mysqlfn.rs), which does the same when the statement runs.
//!
//! A value that isn't a date is left as it is: the column's CHECK refuses it with MySQL's error
//! 1292, as before. The places a value meets a column: INSERT / REPLACE's VALUES rows (with or
//! without a column list) and SET form, ON DUPLICATE KEY UPDATE's and UPDATE's SET lists.
//! INSERT ... SELECT is left to the CHECK (a date alone from a SELECT is refused, not stored
//! differently).

use super::{args, next_solid, punct, word, Tok, K};
use crate::error::Result;
use crate::value::Value;

/// A table's columns in order, each with its date kind: None (not a date column), Some(-1) a
/// DATE, Some(n) a DATETIME or TIMESTAMP with n digits of a second.
pub(crate) type Cols<'a> = &'a dyn Fn(&str) -> Vec<(String, Option<i64>)>;

/// The date kind of a declared type ("datetime(3)", "timestamp phai_on_update", "date").
pub(crate) fn kind(decl: &str) -> Option<i64> {
    let d = decl.trim().to_ascii_lowercase();
    let word: String = d.chars().take_while(|c| c.is_ascii_alphabetic()).collect();
    let fsp = || d.find('(').and_then(|o| d[o + 1..].split(')').next()).and_then(|n| n.trim().parse::<i64>().ok()).unwrap_or(0);
    match word.as_str() {
        "date" => Some(-1),
        "datetime" | "timestamp" => Some(fsp()),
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

/// One value (its tokens, spaces included) as it goes into a column of kind `fsp`.
fn value(v: &[Tok], fsp: i64) -> Vec<Tok> {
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

/// Each `col = expr` from `from` to `to` whose column is a date column of `cols` (named alone,
/// or with `qual`, the table's name or alias): its value written as MySQL stores it.
fn set_list(t: &[Tok], from: usize, to: usize, cols: &[(String, Option<i64>)], qual: &[String]) -> Vec<Tok> {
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
        let fsp = col.and_then(|c| cols.iter().find(|(n, _)| n.eq_ignore_ascii_case(&c)).and_then(|(_, k)| *k));
        match fsp {
            Some(f) => {
                out.extend(a[..=eq].iter().cloned());
                out.extend(value(&a[eq + 1..], f));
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

/// The statement (MySQL's tokens, before translation) with every value going into a DATE,
/// DATETIME or TIMESTAMP column written as MySQL stores it. `cols` gives a table's columns.
pub(crate) fn store_dates(t: Vec<Tok>, cols: Cols) -> Result<Vec<Tok>> {
    let Some(f) = next_solid(&t, 0) else { return Ok(t) };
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
        out.extend(set_list(&t, set + 1, end, &c, &qual));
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
    let mut kinds: Vec<Option<i64>> = c.iter().map(|(_, k)| *k).collect();
    if let Some(o) = next_solid(&t, i).filter(|&o| t[o].k == K::Punct && t[o].t == "(") {
        let Some(cl) = close(&t, o) else { return Ok(t) };
        kinds = args(&t, o + 1, cl)
            .iter()
            .map(|a| a.iter().rev().find(|x| x.k != K::Space).and_then(|x| c.iter().find(|(n, _)| n.eq_ignore_ascii_case(&bare(x))).and_then(|(_, k)| *k)))
            .collect();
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
                    match kinds.get(n).copied().flatten() {
                        Some(fsp) => out.extend(value(&a, fsp)),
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
        out.extend(set_list(&t, w + 1, end, &c, std::slice::from_ref(&table)));
        out.extend(t[end..body_end].iter().cloned());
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
        out.extend(set_list(&t, u + 1, end, &c, std::slice::from_ref(&table)));
        out.extend(t[end..].iter().cloned());
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::super::{join, split, tokens};
    use super::*;

    fn cols(name: &str) -> Vec<(String, Option<i64>)> {
        match name {
            "t" => vec![("id".into(), None), ("d".into(), Some(0)), ("day".into(), Some(-1)), ("ms".into(), Some(3)), ("note".into(), None)],
            _ => vec![("x".into(), None)],
        }
    }

    fn st(sql: &str) -> String {
        let t = split(tokens(sql).unwrap()).remove(0);
        join(&store_dates(t, &cols).unwrap())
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
        assert_eq!(st("INSERT INTO t (id, d) SELECT id, d FROM t"), "INSERT INTO t (id, d) SELECT id, d FROM t");
    }

    #[test]
    fn kinds() {
        assert_eq!(kind("datetime"), Some(0));
        assert_eq!(kind("DATETIME(3)"), Some(3));
        assert_eq!(kind("timestamp phai_on_update(6)"), Some(6));
        assert_eq!(kind("date"), Some(-1));
        assert_eq!(kind("varchar(10)"), None);
        assert_eq!(kind("dates"), None);
    }
}
