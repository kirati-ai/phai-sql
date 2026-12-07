//! Two of MySQL's UPDATE forms SQLite has no word for (docs/dialect.md, 20 and 24):
//! - **`ON UPDATE CURRENT_TIMESTAMP`**: the column is set to now when an UPDATE (or an `ON
//!   DUPLICATE KEY UPDATE`) changes another column of the row from its value, unless the statement
//!   sets this column itself. The server adds `col = CASE WHEN <another column changes> THEN
//!   CURRENT_TIMESTAMP ELSE col END` to the SET list ([`on_update`]), which is MySQL's rule
//!   exactly; the columns are marked in the table's declared type (`phai_on_update`).
//! - **`UPDATE t1 [AS] a JOIN t2 [AS] b ON ... SET a.x = ... [WHERE ...]`**: SQLite's `UPDATE t1 AS
//!   a SET x = ... FROM t2 AS b WHERE (on) AND (where)` ([`update_join`]), the first table's alias
//!   written as its name (phai-sql's UPDATE takes no alias yet). Only the first table's columns may
//!   be set; a LEFT / RIGHT join first is refused (the FROM form is an inner join).

use super::{args, next_solid, punct, sp, syntax, unsupported, word, Tok, K};
use crate::error::Result;

/// The marker in a column's declared type: `timestamp phai_on_update`.
pub(crate) const MARK: &str = "phai_on_update";

/// Each `?` numbered in order (`?1`, `?2`, ...), so a part of the statement written twice still
/// takes the same value (SQLite's `?NNN`).
/// Done once: a statement already numbered is left as it is.
fn number_params(t: &mut [Tok]) {
    if t.iter().any(|x| x.k == K::Param && x.t != "?") {
        return;
    }
    let mut n = 0;
    for x in t.iter_mut().filter(|x| x.k == K::Param) {
        n += 1;
        x.t = format!("?{n}");
    }
}

/// The first token from `from` to `to` at the top level (outside parentheses) that `f` takes.
pub(super) fn top(t: &[Tok], from: usize, to: usize, f: impl Fn(&Tok) -> bool) -> Option<usize> {
    let mut d = 0i32;
    for (i, x) in t.iter().enumerate().take(to).skip(from) {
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

pub(super) fn bare(x: &Tok) -> String {
    x.t.trim_matches('"').to_string()
}

/// A table named at `i` (`name` or `db.name`): its name and the index after it.
pub(super) fn table_at(t: &[Tok], i: usize) -> Option<(String, usize)> {
    let mut name = i;
    let mut after = next_solid(t, i + 1);
    if let Some(dot) = after.filter(|&d| t[d].t == ".") {
        name = next_solid(t, dot + 1)?;
        after = next_solid(t, name + 1);
    }
    matches!(t[name].k, K::Word | K::Name).then(|| (bare(&t[name]), after.unwrap_or(t.len())))
}

const NOT_ALIAS: [&str; 10] = ["SET", "JOIN", "INNER", "LEFT", "RIGHT", "CROSS", "STRAIGHT_JOIN", "NATURAL", "OUTER", "ON"];

/// An alias after a table at `i` (`[AS] alias`): the alias token and the index after it.
pub(super) fn alias_at(t: &[Tok], i: usize) -> (Option<Tok>, usize) {
    let Some(k) = next_solid(t, i).filter(|_| i < t.len()) else { return (None, t.len()) };
    let k = if t[k].is("AS") { match next_solid(t, k + 1) { Some(n) => n, None => return (None, t.len()) } } else { k };
    if matches!(t[k].k, K::Word | K::Name) && !NOT_ALIAS.iter().any(|w| t[k].is(w)) {
        (Some(t[k].clone()), k + 1)
    } else {
        (None, i)
    }
}

/// One `col = expr` of a SET list: the column's tokens, the column's name, the expression.
pub(super) fn assignment(a: &[Tok]) -> Result<(Vec<Tok>, String, Vec<Tok>)> {
    let eq = top(a, 0, a.len(), |x| x.k == K::Punct && x.t == "=").ok_or_else(|| syntax("SET needs column = value"))?;
    let lhs: Vec<Tok> = a[..eq].iter().filter(|x| x.k != K::Space).cloned().collect();
    let col = lhs.last().filter(|x| matches!(x.k, K::Word | K::Name)).ok_or_else(|| syntax("SET needs a column"))?;
    Ok((lhs.clone(), bare(col).to_ascii_uppercase(), a[eq + 1..].to_vec()))
}

/// Adds each `ON UPDATE CURRENT_TIMESTAMP` column the statement doesn't set to its SET list
/// (an UPDATE, or an INSERT's ON DUPLICATE KEY UPDATE), in MySQL's tokens before they are
/// translated. `cols` gives a table's such columns.
pub(crate) fn on_update(mut t: Vec<Tok>, cols: &dyn Fn(&str) -> Vec<String>) -> Result<Vec<Tok>> {
    let Some(f) = next_solid(&t, 0) else { return Ok(t) };
    let (table, qual, set, end) = if t[f].is("UPDATE") {
        let Some(set) = top(&t, f + 1, t.len(), |x| x.is("SET")) else { return Ok(t) };
        let mut k = next_solid(&t, f + 1).ok_or_else(|| syntax("UPDATE needs a table"))?;
        while t[k].is("LOW_PRIORITY") || t[k].is("IGNORE") {
            k = next_solid(&t, k + 1).ok_or_else(|| syntax("UPDATE needs a table"))?;
        }
        let Some((table, after)) = table_at(&t, k) else { return Ok(t) };
        let (alias, _) = alias_at(&t, after);
        let joined = top(&t, k, set, |x| x.is("JOIN") || x.k == K::Punct && x.t == ",").is_some();
        // With other tables in the statement, the added column is named with its table.
        let qual = if joined { Some(alias.unwrap_or(Tok { k: K::Name, t: format!("\"{table}\"") })) } else { None };
        let end = top(&t, set + 1, t.len(), |x| x.is("WHERE") || x.is("ORDER") || x.is("LIMIT")).unwrap_or(t.len());
        (table, qual, set, end)
    } else if t[f].is("INSERT") {
        let Some(on) = top(&t, f, t.len(), |x| x.is("DUPLICATE")) else { return Ok(t) };
        let upd = next_solid(&t, on + 1).and_then(|k| next_solid(&t, k + 1)).filter(|&u| t[u].is("UPDATE")).ok_or_else(|| syntax("ON DUPLICATE KEY needs UPDATE"))?;
        let into = top(&t, f, on, |x| x.is("INTO")).and_then(|i| next_solid(&t, i + 1)).ok_or_else(|| syntax("INSERT needs INTO a table"))?;
        let Some((table, _)) = table_at(&t, into) else { return Ok(t) };
        (table, None, upd, t.len())
    } else {
        return Ok(t);
    };
    let auto = cols(&table);
    if auto.is_empty() {
        return Ok(t);
    }
    number_params(&mut t);
    let mut set_cols = Vec::new();
    let mut changes: Vec<Tok> = Vec::new();
    for a in args(&t, set + 1, end) {
        let (lhs, col, rhs) = assignment(&a)?;
        set_cols.push(col);
        if !changes.is_empty() {
            changes.extend([sp(), word("OR"), sp()]);
        }
        changes.push(punct("("));
        changes.extend(lhs);
        changes.extend([sp(), word("IS"), sp(), word("NOT"), sp(), punct("(")]);
        changes.extend(rhs);
        changes.extend([punct(")"), punct(")")]);
    }
    let mut add: Vec<Tok> = Vec::new();
    for c in auto.iter().filter(|c| !set_cols.contains(&c.to_ascii_uppercase())) {
        let name = |q: &Option<Tok>| -> Vec<Tok> {
            let mut v = Vec::new();
            if let Some(q) = q {
                v.extend([q.clone(), punct(".")]);
            }
            v.push(Tok { k: K::Name, t: format!("\"{c}\"") });
            v
        };
        add.extend([punct(","), sp()]);
        add.extend(name(&qual));
        add.extend([sp(), punct("="), sp(), word("CASE"), sp(), word("WHEN"), sp()]);
        add.extend(changes.iter().cloned());
        add.extend([sp(), word("THEN"), sp(), word("CURRENT_TIMESTAMP"), sp(), word("ELSE"), sp()]);
        add.extend(name(&qual));
        add.extend([sp(), word("END"), sp()]);
    }
    // After the list's last token (before WHERE, or before a trailing space or ;).
    let mut at = end;
    while at > set + 1 && (t[at - 1].k == K::Space || t[at - 1].t == ";") {
        at -= 1;
    }
    t.splice(at..at, add);
    Ok(t)
}

/// `UPDATE t [AS] a SET a.x = ... WHERE a.y = ...` (one table, with an alias or its columns named
/// with their table): `UPDATE t SET x = ... WHERE "t".y = ...`, as phai-sql's UPDATE takes no alias.
/// Refused when the table is named again inside (a subquery of it): the name would then mean that.
fn one_table(t: &mut Vec<Tok>, f: usize, set: usize) -> Result<()> {
    let mut k = next_solid(t, f + 1).ok_or_else(|| syntax("UPDATE needs a table"))?;
    while t[k].is("LOW_PRIORITY") || t[k].is("IGNORE") || t[k].is("OR") || t[k].is("REPLACE") || t[k].is("ROLLBACK") || t[k].is("ABORT") || t[k].is("FAIL") {
        k = next_solid(t, k + 1).ok_or_else(|| syntax("UPDATE needs a table"))?;
    }
    let Some((table, after)) = table_at(t, k) else { return Ok(()) };
    let (alias, after_alias) = alias_at(t, after);
    let qualified = |t: &[Tok], i: usize| matches!(t[i].k, K::Word | K::Name) && t.get(i + 1).is_some_and(|x| x.t == ".") && (i == 0 || t[i - 1].t != ".");
    let names = |t: &[Tok], i: usize, n: &str| bare(&t[i]).eq_ignore_ascii_case(n);
    let table_qualified = (set..t.len()).any(|i| qualified(t, i) && names(t, i, &table));
    if alias.is_none() && !table_qualified {
        return Ok(());
    }
    if let Some(a) = &alias {
        if (after_alias..t.len()).any(|i| matches!(t[i].k, K::Word | K::Name) && names(t, i, &table) && !qualified(t, i)) {
            return Err(unsupported("UPDATE with an alias whose table is named again inside it"));
        }
        let name = Tok { k: K::Name, t: format!("\"{table}\"") };
        for i in set..t.len() {
            if qualified(t, i) && names(t, i, &bare(a)) {
                t[i] = name.clone();
            }
        }
    }
    // SET's columns bare: `"t".x = ` becomes `x = `.
    let end = top(t, set + 1, t.len(), |x| x.is("WHERE") || x.is("ORDER") || x.is("LIMIT")).unwrap_or(t.len());
    let mut d = 0i32;
    let mut at_start = true;
    let mut drop_at = Vec::new();
    for i in set + 1..end {
        if t[i].k == K::Space {
            continue;
        }
        if t[i].t == "(" {
            d += 1;
        } else if t[i].t == ")" {
            d -= 1;
        }
        if d == 0 && at_start && qualified(t, i) && names(t, i, &table) {
            drop_at.push(i);
        }
        at_start = d == 0 && t[i].t == ",";
    }
    for i in drop_at.into_iter().rev() {
        t.drain(i..i + 2);
    }
    // The alias itself goes.
    if alias.is_some() {
        t.drain(after..after_alias);
        t.insert(after, sp());
    }
    Ok(())
}

/// `UPDATE t1 [AS] a [INNER] JOIN t2 [AS] b ON c [JOIN ...] SET ... [WHERE w]` as SQLite's
/// `UPDATE t1 AS a SET ... FROM t2 AS b [JOIN ...] WHERE (c) AND (w)`, in translated tokens.
pub(crate) fn update_join(t: &mut Vec<Tok>) -> Result<()> {
    let Some(f) = next_solid(t, 0).filter(|&f| t[f].is("UPDATE")) else { return Ok(()) };
    let Some(set) = top(t, f + 1, t.len(), |x| x.is("SET")) else { return Ok(()) };
    let Some(join) = top(t, f + 1, set, |x| x.is("JOIN") || x.is("STRAIGHT_JOIN")) else {
        if top(t, f + 1, set, |x| x.k == K::Punct && x.t == ",").is_some() {
            return Err(unsupported("UPDATE of several tables written with commas (write them with JOIN ... ON)"));
        }
        return one_table(t, f, set);
    };
    let mut k = next_solid(t, f + 1).ok_or_else(|| syntax("UPDATE needs a table"))?;
    while t[k].is("LOW_PRIORITY") || t[k].is("IGNORE") {
        if t[k].is("IGNORE") {
            return Err(unsupported("UPDATE IGNORE of several tables"));
        }
        k = next_solid(t, k + 1).ok_or_else(|| syntax("UPDATE needs a table"))?;
    }
    let (table, after) = table_at(t, k).ok_or_else(|| syntax("UPDATE needs a table"))?;
    let (alias, after_alias) = alias_at(t, after);
    // The words before JOIN: INNER or CROSS (an inner join); LEFT, RIGHT, NATURAL refused.
    let mut jstart = join;
    while let Some(p) = (after_alias..jstart).rev().find(|&i| t[i].k != K::Space) {
        if t[p].is("INNER") || t[p].is("CROSS") {
            jstart = p;
        } else if t[p].is("LEFT") || t[p].is("RIGHT") || t[p].is("OUTER") || t[p].is("NATURAL") {
            return Err(unsupported("UPDATE with a LEFT, RIGHT or NATURAL JOIN"));
        } else {
            break;
        }
    }
    if top(t, after_alias, jstart, |x| x.k != K::Space).is_some() {
        return Err(syntax("UPDATE ... JOIN: something between the table and JOIN"));
    }
    // The first joined table up to its ON; the ON's condition up to the next join or SET.
    let on = top(t, join + 1, set, |x| x.is("ON"));
    let first_end = on.unwrap_or(set);
    let cond_end = match on {
        Some(on) => top(t, on + 1, set, |x| ["JOIN", "INNER", "LEFT", "RIGHT", "CROSS", "STRAIGHT_JOIN", "NATURAL"].iter().any(|w| x.is(w))).unwrap_or(set),
        None => set,
    };
    let target = alias.as_ref().map_or(table.clone(), bare);
    let end = top(t, set + 1, t.len(), |x| x.is("WHERE") || x.is("ORDER") || x.is("LIMIT")).unwrap_or(t.len());
    if end < t.len() && !t[end].is("WHERE") {
        return Err(unsupported("ORDER BY or LIMIT in an UPDATE of several tables"));
    }
    // SET: each column the first table's, its table name dropped (SQLite's SET names bare columns).
    let mut sets: Vec<Tok> = Vec::new();
    for (n, a) in args(t, set + 1, end).into_iter().enumerate() {
        let (lhs, _, rhs) = assignment(&a)?;
        if lhs.len() == 3 && lhs[1].t == "." && !bare(&lhs[0]).eq_ignore_ascii_case(&target) {
            return Err(unsupported("UPDATE setting columns of more than one table"));
        }
        if n > 0 {
            sets.extend([punct(","), sp()]);
        }
        sets.push(lhs.last().expect("a column").clone());
        sets.extend([sp(), punct("=")]);
        sets.extend(rhs);
    }
    let mut r: Vec<Tok> = vec![word("UPDATE"), sp()];
    r.extend(t[k..after].iter().cloned());
    r.extend([sp(), word("SET"), sp()]);
    while sets.last().is_some_and(|x| x.k == K::Space) {
        sets.pop();
    }
    r.extend(sets);
    r.extend([sp(), word("FROM"), sp()]);
    r.extend(t[join + 1..first_end].iter().cloned());
    r.extend(t[cond_end..set].iter().cloned());
    let mut conds: Vec<Vec<Tok>> = Vec::new();
    if let Some(on) = on {
        conds.push(t[on + 1..cond_end].to_vec());
    }
    if end < t.len() {
        conds.push(t[end + 1..].to_vec());
    }
    for (n, c) in conds.into_iter().enumerate() {
        r.extend([sp(), word(if n == 0 { "WHERE" } else { "AND" }), sp(), punct("(")]);
        let c: Vec<Tok> = c.into_iter().filter(|x| x.t != ";").collect();
        r.extend(c);
        r.push(punct(")"));
    }
    // The alias as the table's name: `h.x` becomes `ih_mstr.x`.
    if let Some(a) = &alias {
        let name = Tok { k: K::Name, t: format!("\"{table}\"") };
        for i in 0..r.len() {
            if matches!(r[i].k, K::Word | K::Name) && bare(&r[i]).eq_ignore_ascii_case(&bare(a)) && r.get(i + 1).is_some_and(|x| x.t == ".") && (i == 0 || r[i - 1].t != ".") {
                r[i] = name.clone();
            }
        }
    }
    *t = r;
    Ok(())
}

/// MySQL's order for a SET list: "single-table UPDATE assignments are generally evaluated from
/// left to right", and so are ON DUPLICATE KEY UPDATE's. `SET a = a + 1, b = a` gives b the new
/// a. SQLite reads every column of the SET list from the row as it was, so each column an
/// assignment names that an earlier one set is written as that assignment's expression.
/// - A name inside a subquery is found as MySQL finds it, from the innermost SELECT outwards
///   (`scope`): a column of the subquery's own tables stays; one none of them has is the row's,
///   and MySQL reads the row's new value there too (`b = (SELECT a FROM o)` after `a = a + 10`).
///   `cols` gives a table's columns (None: not a table this database knows). When a subquery
///   reads a table whose columns can't be known here (a view, a CTE, `*` from a derived table),
///   the statement is refused rather than read differently. One named with the table or its
///   alias (`t.a`) is the row's unless a subquery's own table goes by that name.
/// - `VALUES(a)` is the row the INSERT gave, left as it is.
/// - An UPDATE of several tables is left as it is (MySQL promises no order for it).
pub(crate) fn left_to_right(mut t: Vec<Tok>, cols: &dyn Fn(&str) -> Option<Vec<String>>) -> Result<Vec<Tok>> {
    let Some(f) = next_solid(&t, 0) else { return Ok(t) };
    let (names, set, end) = if t[f].is("UPDATE") {
        let Some(set) = top(&t, f + 1, t.len(), |x| x.is("SET")) else { return Ok(t) };
        let Some(mut k) = next_solid(&t, f + 1) else { return Ok(t) };
        while t[k].is("LOW_PRIORITY") || t[k].is("IGNORE") {
            let Some(n) = next_solid(&t, k + 1) else { return Ok(t) };
            k = n;
        }
        let Some((table, after)) = table_at(&t, k) else { return Ok(t) };
        if top(&t, k, set, |x| x.is("JOIN") || x.k == K::Punct && x.t == ",").is_some() {
            return Ok(t);
        }
        let (alias, _) = alias_at(&t, after);
        let mut names = vec![table];
        names.extend(alias.map(|a| bare(&a)));
        let end = top(&t, set + 1, t.len(), |x| x.is("WHERE") || x.is("ORDER") || x.is("LIMIT")).unwrap_or(t.len());
        (names, set, end)
    } else if t[f].is("INSERT") {
        let Some(on) = top(&t, f, t.len(), |x| x.is("DUPLICATE")) else { return Ok(t) };
        let Some(upd) = next_solid(&t, on + 1).and_then(|k| next_solid(&t, k + 1)).filter(|&u| t[u].is("UPDATE")) else { return Ok(t) };
        let Some(into) = top(&t, f, on, |x| x.is("INTO")).and_then(|i| next_solid(&t, i + 1)) else { return Ok(t) };
        let Some((table, _)) = table_at(&t, into) else { return Ok(t) };
        (vec![table], upd, t.len())
    } else {
        return Ok(t);
    };
    let mut end = end;
    while end > set + 1 && (t[end - 1].k == K::Space || t[end - 1].t == ";") {
        end -= 1;
    }
    let is_ours = |q: &Tok| names.iter().any(|n| n.eq_ignore_ascii_case(&bare(q)));
    // Whether any assignment names a column set before it (outside subqueries and VALUES()).
    let list = args(&t, set + 1, end);
    let mut seen: Vec<String> = Vec::new();
    let mut needed = false;
    for a in &list {
        let (_, col, rhs) = assignment(a)?;
        if !seen.is_empty() && refs(&rhs, &|x| seen.contains(&x.to_ascii_uppercase()), &is_ours, cols)?.iter().any(|r| r.is_some()) {
            needed = true;
            break;
        }
        seen.push(col);
    }
    if !needed {
        return Ok(t);
    }
    number_params(&mut t);
    let list = args(&t, set + 1, end);
    let mut known: Vec<(String, Vec<Tok>)> = Vec::new();
    let mut out: Vec<Tok> = Vec::new();
    let given = end - set;
    for (n, a) in list.iter().enumerate() {
        let (_, col, rhs) = assignment(a)?;
        let eq = top(a, 0, a.len(), |x| x.k == K::Punct && x.t == "=").expect("assignment has =");
        let marks = refs(&rhs, &|x| known.iter().any(|(k, _)| k.eq_ignore_ascii_case(x)), &is_ours, cols)?;
        let mut new_rhs: Vec<Tok> = Vec::new();
        let mut i = 0;
        while i < rhs.len() {
            match marks[i] {
                Some(len) => {
                    let name = bare(&rhs[i + len - 1]).to_ascii_uppercase();
                    let e = &known.iter().find(|(k, _)| *k == name).expect("known").1;
                    if new_rhs.len() + out.len() + e.len() > given + MAX_WRITTEN {
                        return Err(unsupported(format!("a SET list whose assignments, written out left to right, would grow by more than {MAX_WRITTEN} tokens")));
                    }
                    new_rhs.extend(e.iter().cloned());
                    i += len;
                }
                None => {
                    new_rhs.push(rhs[i].clone());
                    i += 1;
                }
            }
        }
        if n > 0 {
            out.push(punct(","));
        }
        out.extend(a[..=eq].iter().cloned());
        out.extend(new_rhs.iter().cloned());
        let mut e = vec![punct("(")];
        let first = new_rhs.iter().position(|x| x.k != K::Space).unwrap_or(new_rhs.len());
        let last = new_rhs.iter().rposition(|x| x.k != K::Space).map_or(first, |l| l + 1);
        e.extend(new_rhs[first..last].iter().cloned());
        e.push(punct(")"));
        known.retain(|(k, _)| *k != col);
        known.push((col, e));
    }
    t.splice(set + 1..end, out);
    Ok(t)
}

/// The most tokens a SET list may grow by when each column set earlier is written as its
/// expression: `SET a = a + a, a = a + a, ...` doubles at each step, so a list of a few dozen
/// would otherwise take all memory. Refused past it (no real SET list comes near).
const MAX_WRITTEN: usize = 100_000;

/// For each token of an expression: Some(n) where a column `is_set` takes starts, n tokens long
/// (`a`, or `t.a` / `t . a` with `ours` taking the qualifier), where it means the row being
/// updated: outside subqueries and VALUES(), and inside a subquery where `scope` finds it is
/// the row's; None elsewhere. Refused where a subquery's tables can't be known.
fn refs(e: &[Tok], is_set: &dyn Fn(&str) -> bool, ours: &dyn Fn(&Tok) -> bool, cols: &dyn Fn(&str) -> Option<Vec<String>>) -> Result<Vec<Option<usize>>> {
    let mut out = vec![None; e.len()];
    let closes = closes(e);
    // For each open parenthesis: what it opens.
    let mut stack: Vec<Paren> = Vec::new();
    let mut blocks = Blocks::default();
    let solid_before = |i: usize| e[..i].iter().rposition(|x| x.k != K::Space);
    let solid_after = |i: usize| e.iter().enumerate().skip(i + 1).find(|(_, x)| x.k != K::Space).map(|(j, _)| j);
    let mut i = 0;
    while i < e.len() {
        let x = &e[i];
        if x.k == K::Punct && x.t == "(" {
            let p = if solid_after(i).is_some_and(|j| e[j].is("SELECT") || e[j].is("WITH")) {
                Paren::Sub(i)
            } else if solid_before(i).is_some_and(|j| e[j].is("VALUES")) {
                Paren::Values
            } else {
                Paren::Plain
            };
            stack.push(p);
        } else if x.k == K::Punct && x.t == ")" {
            stack.pop();
        } else if matches!(x.k, K::Word | K::Name) {
            let in_values = stack.iter().any(|p| matches!(p, Paren::Values));
            let subs = || -> Vec<usize> { stack.iter().rev().filter_map(|p| if let Paren::Sub(o) = p { Some(*o) } else { None }).collect() };
            let before = solid_before(i);
            let after = solid_after(i);
            let call = after.is_some_and(|j| e[j].k == K::Punct && e[j].t == "(");
            let dotted_after = after.is_some_and(|j| e[j].t == ".");
            let dotted_before = before.is_some_and(|j| e[j].t == ".");
            let after_as = before.is_some_and(|j| e[j].is("AS"));
            if dotted_after {
                // A qualifier: `t.a`.
                if let (true, Some(d)) = (ours(x), after) {
                    if let Some(c) = solid_after(d).filter(|&c| matches!(e[c].k, K::Word | K::Name) && is_set(&bare(&e[c]))) {
                        if !dotted_before && !in_values && scope(e, &closes, i, &subs(), Name::Qualifier(&bare(x)), cols, &mut blocks)? == Scope::Row {
                            out[i] = Some(c - i + 1);
                            i = c + 1;
                            continue;
                        }
                    }
                }
            } else if !in_values && !call && !dotted_before && !after_as && is_set(&bare(x)) && scope(e, &closes, i, &subs(), Name::Column(&bare(x)), cols, &mut blocks)? == Scope::Row {
                out[i] = Some(1);
            }
        }
        i += 1;
    }
    Ok(out)
}

#[derive(Clone, Copy)]
enum Paren {
    Plain,
    /// A subquery, opened at this index.
    Sub(usize),
    Values,
}

#[derive(Clone, Copy)]
enum Name<'a> {
    Column(&'a str),
    Qualifier(&'a str),
}

#[derive(PartialEq, Debug)]
enum Scope {
    /// The row being updated.
    Row,
    /// A subquery's own.
    Own,
}

/// One SELECT of a subquery, as far as finding a name in it needs.
struct Block {
    /// The names its tables go by (alias, else the table's name), upper case.
    names: Vec<String>,
    /// Each table's columns, upper case; None when they can't be known here.
    cols: Vec<Option<Vec<String>>>,
    /// Tokens that are names of tables, aliases or USING's columns, not columns of an expression.
    skip: std::collections::HashSet<usize>,
    /// The select list's aliases, upper case, and where the select list ends.
    aliases: Vec<String>,
    list_end: usize,
}

/// The SELECTs of each subquery already read (by the index of its `(`), each with where it
/// starts and ends: read once however many names inside it are looked up.
#[derive(Default)]
struct Blocks(std::collections::HashMap<usize, Vec<(usize, usize, Block)>>);

/// What the name at `i` means, looked up through the subqueries around it (`subs`, the
/// innermost first, each the index of its `(`), as MySQL looks it up: the innermost SELECT's
/// tables (and select-list aliases, after the select list) first, then each SELECT outside it;
/// the row being updated when none has it.
fn scope(e: &[Tok], closes: &[usize], i: usize, subs: &[usize], name: Name, cols: &dyn Fn(&str) -> Option<Vec<String>>, blocks: &mut Blocks) -> Result<Scope> {
    for &open in subs {
        if !blocks.0.contains_key(&open) {
            let mut parts = Vec::new();
            for (bs, be) in segments(e, open + 1, close(closes, open)) {
                parts.push((bs, be, block(e, closes, bs, be, cols)?));
            }
            blocks.0.insert(open, parts);
        }
        let parts = &blocks.0[&open];
        let Some((_, _, b)) = parts.iter().find(|(bs, be, _)| (*bs..*be).contains(&i)).or(parts.last()) else { continue };
        if b.skip.contains(&i) {
            return Ok(Scope::Own);
        }
        match name {
            Name::Qualifier(q) => {
                if b.names.iter().any(|n| n.eq_ignore_ascii_case(q)) {
                    return Ok(Scope::Own);
                }
            }
            Name::Column(c) => {
                let c = c.to_ascii_uppercase();
                if i > b.list_end && b.aliases.contains(&c) {
                    return Ok(Scope::Own);
                }
                if b.cols.iter().any(|t| t.as_ref().is_some_and(|t| t.contains(&c))) {
                    return Ok(Scope::Own);
                }
                if b.cols.iter().any(|t| t.is_none()) {
                    return Err(unsupported(format!(
                        "a column set earlier in the SET list ({c}) named inside a subquery that reads a view, a CTE or a table whose columns aren't known (MySQL reads the new value when the subquery has no such column)"
                    )));
                }
            }
        }
    }
    Ok(Scope::Row)
}

/// For each `(`, the index of the `)` that closes it (usize::MAX elsewhere, and for one never
/// closed): found in one pass.
fn closes(e: &[Tok]) -> Vec<usize> {
    let mut out = vec![usize::MAX; e.len()];
    let mut open = Vec::new();
    for (k, x) in e.iter().enumerate() {
        if x.k == K::Punct && x.t == "(" {
            open.push(k);
        } else if x.k == K::Punct && x.t == ")" {
            if let Some(o) = open.pop() {
                out[o] = k;
            }
        }
    }
    out
}

/// The `)` that closes the `(` at `open`; the end when there is none.
fn close(closes: &[usize], open: usize) -> usize {
    closes.get(open).copied().filter(|&c| c != usize::MAX).unwrap_or(closes.len())
}

/// The parts of `from..to` between UNION / INTERSECT / EXCEPT at its own level.
fn segments(e: &[Tok], from: usize, to: usize) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut d = 0i32;
    let mut start = from;
    for (k, x) in e.iter().enumerate().take(to).skip(from) {
        if x.k == K::Punct && x.t == "(" {
            d += 1;
        } else if x.k == K::Punct && x.t == ")" {
            d -= 1;
        } else if d == 0 && (x.is("UNION") || x.is("INTERSECT") || x.is("EXCEPT")) {
            out.push((start, k));
            start = k + 1;
        }
    }
    out.push((start, to));
    out
}

const CLAUSES: [&str; 7] = ["WHERE", "GROUP", "HAVING", "ORDER", "LIMIT", "WINDOW", "FOR"];

/// A table's alias in FROM (`[AS] a`) from `at`, before `fe`: the alias's index, and the index
/// after it.
fn from_alias(e: &[Tok], at: usize, fe: usize) -> (Option<usize>, usize) {
    let Some(k) = next_solid(e, at).filter(|&k| k < fe) else { return (None, at) };
    let k2 = if e[k].is("AS") { match next_solid(e, k + 1).filter(|&n| n < fe) { Some(n) => n, None => return (None, at) } } else { k };
    let x = &e[k2];
    let ok = x.k == K::Name || x.k == K::Word && !crate::sql::lexer::is_keyword(&x.t) && !x.is("STRAIGHT_JOIN") && !x.is("LATERAL");
    if ok { (Some(k2), k2 + 1) } else { (None, at) }
}

/// Reads the SELECT in `e[bs..be]`: its tables (FROM's names, derived tables and joins) and its
/// select list's aliases. A WITH in front makes every table unknown (a CTE's name may be any).
fn block(e: &[Tok], closes: &[usize], bs: usize, be: usize, cols: &dyn Fn(&str) -> Option<Vec<String>>) -> Result<Block> {
    let mut b = Block { names: Vec::new(), cols: Vec::new(), skip: Default::default(), aliases: Vec::new(), list_end: be };
    let with = next_solid(e, bs).is_some_and(|k| k < be && e[k].is("WITH"));
    let Some(sel) = top(e, bs, be, |x| x.is("SELECT")) else {
        b.cols.push(None);
        return Ok(b);
    };
    let from = top(e, sel + 1, be, |x| x.is("FROM"));
    let list_end = from.or_else(|| top(e, sel + 1, be, |x| CLAUSES.iter().any(|w| x.is(w)))).unwrap_or(be);
    b.list_end = list_end;
    for (a, z) in items(e, sel + 1, list_end) {
        if let Some(k) = alias_of(e, a, z) {
            b.aliases.push(bare(&e[k]).to_ascii_uppercase());
            b.skip.insert(k);
        }
    }
    if with {
        b.cols.push(None);
    }
    let Some(from) = from else { return Ok(b) };
    let fe = top(e, from + 1, be, |x| CLAUSES.iter().any(|w| x.is(w))).unwrap_or(be);
    let mut expect = true;
    let mut k = from + 1;
    while let Some(n) = next_solid(e, k).filter(|&n| n < fe) {
        let x = &e[n];
        if expect {
            expect = false;
            let (tcols, after) = if x.k == K::Punct && x.t == "(" {
                let c = close(closes, n);
                let tc = if next_solid(e, n + 1).is_some_and(|s| e[s].is("SELECT")) { select_names(e, n + 1, c) } else { None };
                (tc, c + 1)
            } else if let Some((name, after)) = table_at(e, n).filter(|_| matches!(x.k, K::Word | K::Name)) {
                b.skip.extend(n..after.min(fe));
                b.names.push(name.to_ascii_uppercase());
                if let Some(o) = next_solid(e, after).filter(|&a| a < fe && e[a].k == K::Punct && e[a].t == "(") {
                    // A table function (JSON_TABLE(...)), LATERAL (...): columns not known here.
                    (None, close(closes, o) + 1)
                } else if x.is("DUAL") {
                    (Some(Vec::new()), after)
                } else {
                    (cols(&name).map(|v| v.iter().map(|c| c.to_ascii_uppercase()).collect()), after)
                }
            } else {
                b.cols.push(None);
                k = n + 1;
                continue;
            };
            b.cols.push(tcols);
            let (al, after) = from_alias(e, after, fe);
            if let Some(al) = al {
                b.names.push(bare(&e[al]).to_ascii_uppercase());
                b.skip.insert(al);
            }
            k = after;
            continue;
        }
        if x.k == K::Punct && x.t == "," || x.is("JOIN") || x.is("STRAIGHT_JOIN") {
            expect = true;
        } else if x.is("USING") {
            if let Some(o) = next_solid(e, n + 1).filter(|&o| e[o].k == K::Punct && e[o].t == "(") {
                let c = close(closes, o);
                b.skip.extend(o..=c.min(e.len() - 1));
                k = c + 1;
                continue;
            }
        } else if x.k == K::Punct && x.t == "(" {
            // An ON condition's parenthesis (a subquery there is a level of its own).
            k = close(closes, n) + 1;
            continue;
        }
        k = n + 1;
    }
    Ok(b)
}

/// The select list's items in `from..to`, each as its token range.
fn items(e: &[Tok], from: usize, to: usize) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut d = 0i32;
    let mut a = from;
    for (k, x) in e.iter().enumerate().take(to).skip(from) {
        if x.k == K::Punct && x.t == "(" {
            d += 1;
        } else if x.k == K::Punct && x.t == ")" {
            d -= 1;
        } else if d == 0 && x.k == K::Punct && x.t == "," {
            out.push((a, k));
            a = k + 1;
        }
    }
    out.push((a, to));
    out
}

/// The alias token of a select-list item (`expr AS a`, `expr a`), if it has one.
pub(super) fn alias_of(e: &[Tok], a: usize, z: usize) -> Option<usize> {
    let last = e[a..z].iter().rposition(|x| x.k != K::Space).map(|p| a + p)?;
    if !matches!(e[last].k, K::Word | K::Name) || e[last].k == K::Word && crate::sql::lexer::is_keyword(&e[last].t) {
        return None;
    }
    let prev = e[a..last].iter().rposition(|x| x.k != K::Space).map(|p| a + p)?;
    let p = &e[prev];
    let ends_expr = p.is("AS")
        || matches!(p.k, K::Name | K::Num | K::Str | K::Param)
        || p.k == K::Punct && p.t == ")"
        || p.k == K::Word && !crate::sql::lexer::is_keyword(&p.t) && !["DISTINCT", "ALL", "DISTINCTROW", "HIGH_PRIORITY", "SQL_CALC_FOUND_ROWS", "SQL_NO_CACHE", "BINARY", "INTERVAL"].iter().any(|w| p.is(w));
    ends_expr.then_some(last)
}

/// The names of the columns a derived table's SELECT gives (its first SELECT's, for a UNION):
/// each item's alias, else the column it names (`x`, `q.x`), else its text; None for `*`.
fn select_names(e: &[Tok], from: usize, to: usize) -> Option<Vec<String>> {
    let (bs, be) = segments(e, from, to)[0];
    let sel = top(e, bs, be, |x| x.is("SELECT"))?;
    let list_end = top(e, sel + 1, be, |x| x.is("FROM") || CLAUSES.iter().any(|w| x.is(w))).unwrap_or(be);
    let mut out = Vec::new();
    for (a, z) in items(e, sel + 1, list_end) {
        let solid: Vec<&Tok> = e[a..z].iter().filter(|x| x.k != K::Space).collect();
        if solid.last().is_some_and(|x| x.k == K::Punct && x.t == "*") {
            return None;
        }
        if let Some(k) = alias_of(e, a, z) {
            out.push(bare(&e[k]).to_ascii_uppercase());
        } else if let Some(x) = solid.last().filter(|x| matches!(x.k, K::Word | K::Name) && (solid.len() == 1 || solid.len() == 3 && solid[1].t == ".")) {
            out.push(bare(x).to_ascii_uppercase());
        } else {
            out.push(solid.iter().map(|x| x.t.as_str()).collect::<String>());
        }
    }
    Some(out)
}

const AGGREGATE_WORDS: [&str; 9] = ["COUNT", "SUM", "AVG", "MIN", "MAX", "GROUP_CONCAT", "BIT_AND", "BIT_OR", "STD"];

/// `SELECT ... HAVING c` with no GROUP BY and no aggregate (MySQL takes it: a filter that may
/// name the SELECT list's aliases; SQLite refuses it): the HAVING joins the WHERE, each alias it
/// names written as its expression. `is_col` says whether a name is a column of a table the
/// statement reads: MySQL takes such a name as the column, not the alias, so that is refused.
pub(crate) fn having_alone(mut t: Vec<Tok>, is_col: &dyn Fn(&str) -> bool) -> Result<Vec<Tok>> {
    let Some(f) = next_solid(&t, 0).filter(|&f| t[f].is("SELECT")) else { return Ok(t) };
    let Some(h) = top(&t, f + 1, t.len(), |x| x.is("HAVING")) else { return Ok(t) };
    if top(&t, f + 1, h, |x| x.is("GROUP") || x.is("UNION")).is_some() {
        return Ok(t);
    }
    // An aggregate outside subqueries: SQLite takes HAVING then.
    let mut stack: Vec<bool> = Vec::new();
    for i in 0..t.len() {
        if t[i].k == K::Punct && t[i].t == "(" {
            stack.push(next_solid(&t, i + 1).is_some_and(|j| t[j].is("SELECT")));
        } else if t[i].k == K::Punct && t[i].t == ")" {
            stack.pop();
        } else if !stack.iter().any(|s| *s) && AGGREGATE_WORDS.iter().any(|w| t[i].is(w)) && next_solid(&t, i + 1).is_some_and(|j| t[j].t == "(") {
            return Ok(t);
        }
    }
    number_params(&mut t);
    let from = top(&t, f + 1, h, |x| x.is("FROM")).unwrap_or(h);
    let mut aliases: Vec<(String, Vec<Tok>)> = Vec::new();
    for item in args(&t, f + 1, from) {
        let s: Vec<Tok> = item.iter().filter(|x| x.k != K::Space).cloned().collect();
        let n = s.len();
        if n >= 3 && s[n - 2].is("AS") && matches!(s[n - 1].k, K::Word | K::Name) {
            let at = item.iter().rposition(|x| x.is("AS")).expect("seen");
            aliases.push((bare(&s[n - 1]).to_ascii_lowercase(), item[..at].to_vec()));
        } else if n >= 2 && matches!(s[n - 1].k, K::Word | K::Name) && matches!(s[n - 2].k, K::Word | K::Name | K::Num | K::Str) && s[n - 2].t != "." {
            let at = item.iter().rposition(|x| x.k != K::Space).expect("seen");
            aliases.push((bare(&s[n - 1]).to_ascii_lowercase(), item[..at].to_vec()));
        }
    }
    let end = top(&t, h + 1, t.len(), |x| x.is("ORDER") || x.is("LIMIT") || x.t == ";").unwrap_or(t.len());
    let mut cond: Vec<Tok> = Vec::new();
    let body = &t[h + 1..end];
    for (i, x) in body.iter().enumerate() {
        let qualified = (i > 0 && body[i - 1].t == ".") || body.get(i + 1).is_some_and(|y| y.t == "." || y.t == "(");
        if matches!(x.k, K::Word | K::Name) && !qualified {
            if let Some((name, e)) = aliases.iter().find(|(a, _)| *a == bare(x).to_ascii_lowercase()) {
                if is_col(name) {
                    return Err(unsupported(format!("HAVING without GROUP BY naming '{name}', both a column and the SELECT list's alias")));
                }
                cond.push(punct("("));
                cond.extend(e.iter().cloned());
                cond.push(punct(")"));
                continue;
            }
        }
        cond.push(x.clone());
    }
    let mut add = Vec::new();
    match top(&t, f + 1, h, |x| x.is("WHERE")) {
        Some(w) => {
            add.extend([punct(")"), sp(), word("AND"), sp(), punct("(")]);
            add.extend(cond);
            add.extend([punct(")"), sp()]);
            t.splice(h..end, add);
            t.insert(w + 1, punct("("));
        }
        None => {
            add.extend([word("WHERE"), sp(), punct("(")]);
            add.extend(cond);
            add.extend([punct(")"), sp()]);
            t.splice(h..end, add);
        }
    }
    Ok(t)
}

#[cfg(test)]
mod tests {
    use super::super::{join, split, tokens, translate, Ctx};
    use super::*;

    fn tr(sql: &str) -> String {
        let cx = Ctx { db: None, user: "u", conn_id: 1, last_id: 0, version: "v", write: false };
        translate(split(tokens(sql).unwrap()).remove(0), &cx).unwrap().join("; ")
    }

    fn with_on_update(sql: &str) -> String {
        let cols = |t: &str| if t.eq_ignore_ascii_case("ih") { vec!["updated_at".to_string()] } else { Vec::new() };
        join(&on_update(tokens(sql).unwrap(), &cols).unwrap())
    }

    /// The tables these tests know: w(id, a, b, c), o(id, z), p(id, a), pod_det.
    fn known(name: &str) -> Option<Vec<String>> {
        let c: &[&str] = match name.to_ascii_lowercase().as_str() {
            "w" => &["id", "a", "b", "c"],
            "o" => &["id", "z"],
            "p" => &["id", "a"],
            "pod_det" => &["n", "q", "o", "st", "by"],
            _ => return None,
        };
        Some(c.iter().map(|s| s.to_string()).collect())
    }

    fn ltr_result(sql: &str) -> Result<String> {
        let t = split(tokens(sql).unwrap()).remove(0);
        left_to_right(t, &known).map(|t| join(&t))
    }

    fn ltr(sql: &str) -> String {
        ltr_result(sql).unwrap()
    }

    /// Each as MySQL 8.0.27 evaluates it (the mysql client, 2026-12-06): `UPDATE w SET a = a + 1,
    /// b = a * 10, a = a + 100, c = (SELECT a FROM (SELECT 7 AS a) x) + a` gives 102, 20, 109.
    #[test]
    fn set_left_to_right() {
        assert_eq!(ltr("UPDATE w SET a = a + 1, b = a * 10, a = a + 100, c = (SELECT a FROM (SELECT 7 AS a) x) + a WHERE id = 1"), "UPDATE w SET a = a + 1, b = (a + 1) * 10, a = (a + 1) + 100, c = (SELECT a FROM (SELECT 7 AS a) x) + ((a + 1) + 100) WHERE id = 1");
        assert_eq!(ltr("UPDATE pod_det SET q = q + ?, st = IF(q >= o, 'C', 'O'), by = ? WHERE n = ?"), "UPDATE pod_det SET q = q + ?1, st = IF((q + ?1) >= o, 'C', 'O'), by = ?2 WHERE n = ?3");
        assert_eq!(ltr("INSERT INTO w VALUES (1, 0, 0, 0) ON DUPLICATE KEY UPDATE a = a + 1, b = a, c = VALUES(a)"), "INSERT INTO w VALUES (1, 0, 0, 0) ON DUPLICATE KEY UPDATE a = a + 1, b = (a + 1), c = VALUES(a)");
        assert_eq!(ltr("UPDATE w t SET t.a = 9, b = t.a + a WHERE id = 1"), "UPDATE w t SET t.a = 9, b = (9) + (9) WHERE id = 1");
        assert_eq!(ltr("UPDATE w SET a = 5, b = w.a, c = CAST(x AS a)"), "UPDATE w SET a = 5, b = (5), c = CAST(x AS a)");
        // Nothing to do: as it was, `?` not numbered.
        assert_eq!(ltr("UPDATE w SET a = ?, b = c WHERE a = 1"), "UPDATE w SET a = ?, b = c WHERE a = 1");
        assert_eq!(ltr("UPDATE w JOIN v ON v.id = w.id SET w.a = 1, w.b = w.a"), "UPDATE w JOIN v ON v.id = w.id SET w.a = 1, w.b = w.a");
    }

    /// A column set earlier, named inside a subquery: each as MySQL 8.0.27 evaluates it (the
    /// mysql client, 2026-12-06; w = (1, 1, 0, 0), o = (1, 5)): the row's new value where the
    /// subquery's tables have no such column, the subquery's own where they have.
    #[test]
    fn set_left_to_right_in_subqueries() {
        // MySQL: 11, 11, 16.
        assert_eq!(
            ltr("UPDATE w SET a = a + 10, b = (SELECT a FROM o WHERE o.id = w.id), c = (SELECT z + a FROM o LIMIT 1) WHERE id = 1"),
            "UPDATE w SET a = a + 10, b = (SELECT (a + 10) FROM o WHERE o.id = w.id), c = (SELECT z + (a + 10) FROM o LIMIT 1) WHERE id = 1"
        );
        // MySQL: 100, 100, 5.
        assert_eq!(
            ltr("UPDATE w SET a = 100, b = (SELECT w.a FROM o LIMIT 1), c = (SELECT max(o.z) FROM o WHERE o.z < a) WHERE id = 1"),
            "UPDATE w SET a = 100, b = (SELECT (100) FROM o LIMIT 1), c = (SELECT max(o.z) FROM o WHERE o.z < (100)) WHERE id = 1"
        );
        // MySQL: 7, 8 (a derived table without a column a).
        assert_eq!(ltr("UPDATE w SET a = 7, b = (SELECT a + q FROM (SELECT 1 AS q) x) WHERE id = 1"), "UPDATE w SET a = 7, b = (SELECT (7) + q FROM (SELECT 1 AS q) x) WHERE id = 1");
        // MySQL: 3, 3 (two levels of subquery, neither with a column a).
        assert_eq!(ltr("UPDATE w SET a = 3, b = (SELECT (SELECT a FROM o LIMIT 1) FROM o LIMIT 1)"), "UPDATE w SET a = 3, b = (SELECT (SELECT (3) FROM o LIMIT 1) FROM o LIMIT 1)");
        // MySQL: 50, 50.
        assert_eq!(
            ltr("INSERT INTO w VALUES (1,0,0,0) ON DUPLICATE KEY UPDATE a = 50, b = (SELECT a FROM o LIMIT 1)"),
            "INSERT INTO w VALUES (1,0,0,0) ON DUPLICATE KEY UPDATE a = 50, b = (SELECT (50) FROM o LIMIT 1)"
        );
        // The subquery's own: p has a column a; `w` as p's alias; an alias of the select list
        // (MySQL: 42, 42 for the first and third; 5, 5 for the aliases; 47 for the join).
        for own in [
            "UPDATE w SET a = 1, b = (SELECT max(a) FROM p)",
            "UPDATE w SET a = 1, b = (SELECT max(a) FROM o JOIN p ON p.id = o.id)",
            "UPDATE w SET a = 1, b = (SELECT w.a FROM p w LIMIT 1)",
            "UPDATE w SET a = 1, b = (SELECT z AS a FROM o ORDER BY a LIMIT 1)",
            "UPDATE w SET a = 1, b = (SELECT z a FROM o LIMIT 1)",
            "UPDATE w SET a = 1, b = (SELECT a FROM (SELECT 7 AS a) x)",
            "UPDATE w SET a = 1, b = (SELECT o.z + a FROM o JOIN p USING (id) LIMIT 1)",
        ] {
            assert_eq!(ltr(own), own);
        }
        // A UNION's parts each look in their own tables (MySQL, with ORDER BY 1 LIMIT 1: 1).
        assert_eq!(ltr("UPDATE w SET a = 1, b = (SELECT a FROM p UNION SELECT a FROM o)"), "UPDATE w SET a = 1, b = (SELECT a FROM p UNION SELECT (1) FROM o)");
        // Tables whose columns aren't known here: refused, not read differently.
        for unknown in [
            "UPDATE w SET a = 1, b = (SELECT a FROM v LIMIT 1)",
            "UPDATE w SET a = 1, b = (SELECT a FROM (SELECT * FROM o) x)",
            "UPDATE w SET a = 1, b = (WITH k AS (SELECT 1 AS q) SELECT a FROM k)",
        ] {
            assert!(matches!(ltr_result(unknown), Err(crate::error::Error::Unsupported(_))), "{unknown}");
        }
        // A name none sets is never looked up: an unknown table is fine then.
        assert_eq!(ltr("UPDATE w SET a = 1, b = (SELECT z FROM v)"), "UPDATE w SET a = 1, b = (SELECT z FROM v)");

        // What it must bear: a list that doubles at each step is refused, not grown until memory
        // runs out; thousands of subqueries in one list are read once each.
        let doubling = format!("UPDATE w SET {}", vec!["a = a + a"; 40].join(", "));
        assert!(matches!(ltr_result(&doubling), Err(crate::error::Error::Unsupported(_))));
        let many = format!("UPDATE w SET a = 1, {}", (0..3000).map(|_| "b = (SELECT a + z FROM o JOIN p ON p.id = o.id UNION SELECT a FROM o)").collect::<Vec<_>>().join(", "));
        let started = std::time::Instant::now();
        let out = ltr(&many);
        assert_eq!(out.matches("SELECT a + z").count(), 3000);
        assert_eq!(out.matches("SELECT (1) FROM o").count(), 3000);
        assert!(started.elapsed() < std::time::Duration::from_secs(5), "{:?}", started.elapsed());
    }

    #[test]
    fn on_update_added() {
        // Not set: added, the ? numbered so the copy takes the same value.
        assert_eq!(
            with_on_update("UPDATE ih SET tot = ?, st = 'P' WHERE inv = ?"),
            r#"UPDATE ih SET tot = ?1, st = 'P', "updated_at" = CASE WHEN (tot IS NOT ( ?1)) OR (st IS NOT ( 'P' )) THEN CURRENT_TIMESTAMP ELSE "updated_at" END  WHERE inv = ?2"#
        );
        // Set by the statement: left alone; another table: left alone.
        assert_eq!(with_on_update("UPDATE ih SET updated_at = NOW()"), "UPDATE ih SET updated_at = NOW()");
        assert_eq!(with_on_update("UPDATE other SET a = 1"), "UPDATE other SET a = 1");
        // An upsert's UPDATE list; a join's added column named with its table.
        assert!(with_on_update("INSERT INTO ih (inv) VALUES (?) ON DUPLICATE KEY UPDATE st = VALUES(st)").ends_with(r#"st = VALUES(st), "updated_at" = CASE WHEN (st IS NOT ( VALUES(st))) THEN CURRENT_TIMESTAMP ELSE "updated_at" END"#));
        assert!(with_on_update("UPDATE ih h JOIN ar a ON a.n = h.inv SET h.st = a.st").contains(r#"h."updated_at" = CASE WHEN (h.st IS NOT ( a.st))"#));
    }

    #[test]
    fn update_with_join() {
        assert_eq!(
            tr("UPDATE ih h JOIN ar a ON a.nbr = h.inv SET h.paid = a.paid, h.st = 'P' WHERE h.inv = ?"),
            r#"UPDATE ih  SET paid = a.paid, st = 'P' FROM  ar a  WHERE ( a.nbr = "ih".inv ) AND ( "ih".inv = ?)"#
        );
        let cx = Ctx { db: None, user: "u", conn_id: 1, last_id: 0, version: "v", write: false };
        for bad in ["UPDATE a LEFT JOIN b ON 1 SET a.x = 1", "UPDATE a JOIN b ON 1 SET b.x = 1", "UPDATE a, b SET a.x = 1"] {
            assert!(translate(split(tokens(bad).unwrap()).remove(0), &cx).is_err(), "{bad}");
        }
    }

    #[test]
    fn one_table_with_alias() {
        assert_eq!(
            tr("UPDATE bl_mstr b SET b.paid = (SELECT SUM(d.x) FROM bld_det d WHERE d.nbr = b.nbr), b.st = 'P' WHERE b.nbr = ?"),
            r#"UPDATE bl_mstr   SET paid = (SELECT SUM(d.x) FROM bld_det d WHERE d.nbr = "bl_mstr".nbr), st = 'P' WHERE "bl_mstr".nbr = ?"#
        );
        assert_eq!(tr("UPDATE t SET t.a = 1 WHERE t.b = 2"), "UPDATE t SET a = 1 WHERE t.b = 2");
        assert_eq!(tr("UPDATE t SET a = 1"), "UPDATE t SET a = 1");
        let cx = Ctx { db: None, user: "u", conn_id: 1, last_id: 0, version: "v", write: false };
        assert!(translate(split(tokens("UPDATE t x SET x.a = (SELECT max(a) FROM t)").unwrap()).remove(0), &cx).is_err());
    }

    #[test]
    fn having_without_group_by() {
        let none = |_: &str| false;
        let h = |sql: &str| join(&having_alone(tokens(sql).unwrap(), &none).unwrap());
        assert_eq!(
            h("SELECT a AS x, (SELECT SUM(q) FROM t) AS oh FROM p WHERE a > ? HAVING oh < x ORDER BY oh LIMIT 5"),
            "SELECT a AS x, (SELECT SUM(q) FROM t) AS oh FROM p WHERE( a > ?1 ) AND ( ( (SELECT SUM(q) FROM t) ) < ( a ) ) ORDER BY oh LIMIT 5"
        );
        assert_eq!(h("SELECT a AS x FROM p HAVING x > 1"), "SELECT a AS x FROM p WHERE ( ( a ) > 1)");
        // With GROUP BY or an aggregate: as it was.
        assert_eq!(h("SELECT a, COUNT(*) AS n FROM p HAVING n > 1"), "SELECT a, COUNT(*) AS n FROM p HAVING n > 1");
        let col = |n: &str| n == "x";
        assert!(having_alone(tokens("SELECT a AS x FROM p HAVING x > 1").unwrap(), &col).is_err());
    }

    #[test]
    fn locking_reads() {
        let l = |sql: &str| {
            let mut t = tokens(sql).unwrap();
            let r = super::super::locking_read(&mut t).unwrap();
            (join(&t), r)
        };
        assert_eq!(l("SELECT n FROM c WHERE id = 1 FOR UPDATE"), ("SELECT n FROM c WHERE id = 1".into(), true));
        assert_eq!(l("SELECT n FROM c FOR SHARE OF c"), ("SELECT n FROM c".into(), true));
        assert_eq!(l("SELECT n FROM c LOCK IN SHARE MODE"), ("SELECT n FROM c".into(), true));
        assert_eq!(l("SELECT (SELECT 1 FOR UPDATE)"), ("SELECT (SELECT 1 FOR UPDATE)".into(), false));
        assert!(super::super::locking_read(&mut tokens("SELECT 1 FOR UPDATE NOWAIT").unwrap()).is_err());
    }
}
