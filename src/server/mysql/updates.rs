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
fn number_params(t: &mut [Tok]) {
    let mut n = 0;
    for x in t.iter_mut().filter(|x| x.k == K::Param) {
        n += 1;
        x.t = format!("?{n}");
    }
}

/// The first token from `from` to `to` at the top level (outside parentheses) that `f` takes.
fn top(t: &[Tok], from: usize, to: usize, f: impl Fn(&Tok) -> bool) -> Option<usize> {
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

fn bare(x: &Tok) -> String {
    x.t.trim_matches('"').to_string()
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

const NOT_ALIAS: [&str; 10] = ["SET", "JOIN", "INNER", "LEFT", "RIGHT", "CROSS", "STRAIGHT_JOIN", "NATURAL", "OUTER", "ON"];

/// An alias after a table at `i` (`[AS] alias`): the alias token and the index after it.
fn alias_at(t: &[Tok], i: usize) -> (Option<Tok>, usize) {
    let Some(k) = next_solid(t, i).filter(|_| i < t.len()) else { return (None, t.len()) };
    let k = if t[k].is("AS") { match next_solid(t, k + 1) { Some(n) => n, None => return (None, t.len()) } } else { k };
    if matches!(t[k].k, K::Word | K::Name) && !NOT_ALIAS.iter().any(|w| t[k].is(w)) {
        (Some(t[k].clone()), k + 1)
    } else {
        (None, i)
    }
}

/// One `col = expr` of a SET list: the column's tokens, the column's name, the expression.
fn assignment(a: &[Tok]) -> Result<(Vec<Tok>, String, Vec<Tok>)> {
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
