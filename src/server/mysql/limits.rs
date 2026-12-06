//! `UPDATE t SET ... [WHERE w] [ORDER BY o] [LIMIT n]` and `DELETE FROM t [WHERE w] [ORDER BY o]
//! [LIMIT n]` of one table, as MySQL runs them. SQLite takes ORDER BY and LIMIT there only when
//! built with SQLITE_ENABLE_UPDATE_DELETE_LIMIT, which phai-sql's referee isn't, so the server
//! writes the rows to change as a subquery ([`order_limit`]):
//!
//! `UPDATE t SET ... WHERE rowid IN (SELECT rowid FROM t WHERE w ORDER BY o LIMIT n)`
//!
//! - The same rows are changed: the n first by ORDER BY. Without ORDER BY, MySQL's manual says
//!   the rows are those of its scan, in no promised order; InnoDB scans a table by its primary
//!   key (else its first UNIQUE key of NOT NULL columns, else in the order rows came), so that
//!   order is written in.
//! - What ORDER BY changes besides which rows: the order the rows are changed in. Here they are
//!   changed in rowid order, so where that order can show, the statement is refused rather than
//!   run differently: a table with triggers (they would fire in another order), and an UPDATE
//!   setting a column of a PRIMARY KEY or UNIQUE key (`SET pos = pos + 1 ORDER BY pos DESC`
//!   exists to step past duplicates one row at a time). ORDER BY without LIMIT otherwise only
//!   goes.
//! - MySQL takes `LIMIT n` alone here (no offset): anything else is its syntax error.
//! - An alias (`UPDATE t AS x ... WHERE x.a = 1 LIMIT 1`) is written as the table's name, as
//!   one_table does; refused when the table is named again inside (the name would mean that).
//! - Not a table this database knows (a view), several tables, a WITHOUT ROWID table: left as
//!   it is or refused, never guessed.

use super::updates::{assignment, bare, table_at, top};
use super::{args, next_solid, punct, sp, syntax, unsupported, word, Tok, K};
use crate::error::Result;

/// What a table's rows to change need from its definition.
pub(crate) struct Info {
    pub(crate) columns: Vec<String>,
    /// The order InnoDB keeps the table in: its PRIMARY KEY's columns, else its first UNIQUE
    /// key's when all are NOT NULL; empty: the order rows came in (the rowid's).
    pub(crate) clustered: Vec<String>,
    /// The column sets of its PRIMARY KEY and UNIQUE keys and indexes (None: a unique index on
    /// expressions, which any column may be in).
    pub(crate) uniques: Vec<Option<Vec<String>>>,
    pub(crate) triggers: bool,
    pub(crate) without_rowid: bool,
}

/// A table's [`Info`] from the database (None: not a table of it).
pub(crate) fn info_of(db: &crate::Database, name: &str) -> Option<Info> {
    let t = db.table(name)?;
    let not_null = |c: &str| t.columns.iter().any(|x| x.name.eq_ignore_ascii_case(c) && (x.not_null || t.rowid_alias.is_some_and(|a| t.columns[a].name.eq_ignore_ascii_case(c))));
    let clustered = if !t.primary_key.is_empty() {
        t.primary_key.clone()
    } else {
        t.uniques.iter().find(|u| u.iter().all(|c| not_null(c))).cloned().unwrap_or_default()
    };
    let mut uniques: Vec<Option<Vec<String>>> = Vec::new();
    if !t.primary_key.is_empty() {
        uniques.push(Some(t.primary_key.clone()));
    }
    if let Some(a) = t.rowid_alias {
        uniques.push(Some(vec![t.columns[a].name.clone()]));
    }
    uniques.extend(t.uniques.iter().cloned().map(Some));
    for ix in db.indexes().into_iter().filter(|ix| ix.table.eq_ignore_ascii_case(&t.name)) {
        let unique = ix.sql.as_deref().is_some_and(|s| s.split_whitespace().nth(1).is_some_and(|w| w.eq_ignore_ascii_case("UNIQUE")));
        if unique {
            uniques.push(ix.columns.map(|cs| cs.into_iter().map(|c| c.name).collect()));
        }
    }
    let triggers = db
        .query("SELECT 1 FROM sqlite_schema WHERE type = 'trigger' AND tbl_name = ?1 COLLATE NOCASE", &[crate::value::Value::Text(t.name.clone())])
        .map_or(true, |r| !r.rows.is_empty());
    Some(Info { columns: t.columns.iter().map(|c| c.name.clone()).collect(), clustered, uniques, triggers, without_rowid: t.without_rowid })
}

/// An alias after the table at `at` (`[AS] a`), before `end`: its index and the index after it.
fn alias(t: &[Tok], at: usize, end: usize) -> Option<(usize, usize)> {
    let k = next_solid(t, at).filter(|&k| k < end)?;
    let k = if t[k].is("AS") { next_solid(t, k + 1).filter(|&n| n < end)? } else { k };
    let x = &t[k];
    (x.k == K::Name || x.k == K::Word && !crate::sql::lexer::is_keyword(&x.t) && !["SET", "STRAIGHT_JOIN", "QUICK", "LOW_PRIORITY", "IGNORE"].iter().any(|w| x.is(w))).then_some((k, k + 1))
}

/// The statement (MySQL's tokens, before translation) with ORDER BY and LIMIT written as the
/// rows they pick (see the module's notes). `info` gives a table's definition (None: not a table).
pub(crate) fn order_limit(t: Vec<Tok>, info: &dyn Fn(&str) -> Option<Info>) -> Result<Vec<Tok>> {
    let Some(f) = next_solid(&t, 0) else { return Ok(t) };
    let update = t[f].is("UPDATE");
    if !update && !t[f].is("DELETE") {
        return Ok(t);
    }
    let mut end = t.len();
    while end > 0 && (t[end - 1].k == K::Space || t[end - 1].t == ";") {
        end -= 1;
    }
    let is = |w: &'static str| move |x: &Tok| x.is(w);
    // The table, and where its clauses start.
    let (k, body) = if update {
        let Some(set) = top(&t, f + 1, end, is("SET")) else { return Ok(t) };
        let mut k = next_solid(&t, f + 1).ok_or_else(|| syntax("UPDATE needs a table"))?;
        while t[k].is("LOW_PRIORITY") || t[k].is("IGNORE") {
            k = next_solid(&t, k + 1).ok_or_else(|| syntax("UPDATE needs a table"))?;
        }
        (k, set)
    } else {
        let Some(from) = top(&t, f + 1, end, is("FROM")) else { return Ok(t) };
        // `DELETE t1 FROM ...` names its tables before FROM: several tables.
        if top(&t, f + 1, from, |x| !(x.is("LOW_PRIORITY") || x.is("QUICK") || x.is("IGNORE")) && x.k != K::Space).is_some() {
            return Ok(t);
        }
        let k = next_solid(&t, from + 1).ok_or_else(|| syntax("DELETE needs a table"))?;
        (k, from)
    };
    let Some((table, after)) = table_at(&t, k) else { return Ok(t) };
    let clause = |w: &str, from: usize| top(&t, from, end, |x| x.is(w));
    let search_from = if update { body + 1 } else { after };
    let order = clause("ORDER", search_from);
    let limit = clause("LIMIT", search_from);
    if order.is_none() && limit.is_none() {
        return Ok(t);
    }
    // Several tables: JOIN, a comma or USING before the clauses (update_join refuses them).
    let first_clause = [clause("WHERE", search_from), order, limit].into_iter().flatten().min().expect("one");
    let head_end = if update { body } else { first_clause };
    if top(&t, after, head_end, |x| x.is("JOIN") || x.is("STRAIGHT_JOIN") || x.is("USING") || x.k == K::Punct && x.t == ",").is_some() {
        return Ok(t);
    }
    // MySQL's grammar here: ORDER BY before LIMIT, and LIMIT a row count alone.
    if let (Some(o), Some(l)) = (order, limit) {
        if l < o {
            return Err(syntax("near \"ORDER\": syntax error"));
        }
    }
    let mut count: Option<Tok> = None;
    if let Some(l) = limit {
        let rest: Vec<&Tok> = t[l + 1..end].iter().filter(|x| x.k != K::Space).collect();
        match rest.as_slice() {
            [n] if n.k == K::Num && n.t.bytes().all(|b| b.is_ascii_digit()) => {
                // A count past i64 (MySQL takes up to 2^64 - 1) is every row.
                let v = n.t.parse::<i64>().map_or(i64::MAX.to_string(), |v| v.to_string());
                count = Some(Tok { k: K::Num, t: v });
            }
            [p] if p.k == K::Param => count = Some((*p).clone()),
            [] => return Err(syntax("near \"LIMIT\": syntax error")),
            [_, x, ..] => return Err(syntax(format!("near \"{}\": syntax error", x.t))),
            [x] => return Err(syntax(format!("near \"{}\": syntax error", x.t))),
        }
    }
    let Some(def) = info(&table) else { return Ok(t) };
    let what = if update { "UPDATE" } else { "DELETE" };
    if def.without_rowid {
        return Err(unsupported(format!("{what} ... ORDER BY / LIMIT of a WITHOUT ROWID table")));
    }
    let Some(rowid) = ["rowid", "_rowid_", "oid"].into_iter().find(|r| !def.columns.iter().any(|c| c.eq_ignore_ascii_case(r))) else {
        return Err(unsupported(format!("{what} ... ORDER BY / LIMIT of a table with columns named rowid, _rowid_ and oid")));
    };
    if order.is_some() {
        if def.triggers {
            return Err(unsupported(format!("{what} ... ORDER BY of a table with triggers (here the rows are changed in another order, so the triggers would fire in another order)")));
        }
        if update {
            let set_end = [clause("WHERE", body + 1), order, limit].into_iter().flatten().min().unwrap_or(end);
            for a in args(&t, body + 1, set_end) {
                let (_, col, _) = assignment(&a)?;
                if def.uniques.iter().any(|u| u.as_ref().is_none_or(|u| u.iter().any(|c| c.eq_ignore_ascii_case(&col)))) {
                    return Err(unsupported(format!(
                        "UPDATE ... ORDER BY setting {col}, a column of a PRIMARY KEY or UNIQUE key (here the rows are changed in another order, so a duplicate met on the way would differ)"
                    )));
                }
            }
        }
    }
    // The alias goes: `x.a` is written `t.a`.
    let head_end_alias = if update { body } else { first_clause };
    if let Some((a, a_end)) = alias(&t, after, head_end_alias) {
        let name = bare(&t[a]);
        let named_again = (a_end..end).any(|i| matches!(t[i].k, K::Word | K::Name) && bare(&t[i]).eq_ignore_ascii_case(&table) && !(t.get(i + 1).is_some_and(|x| x.t == ".") || i > 0 && t[i - 1].t == "."));
        if named_again {
            return Err(unsupported(format!("{what} ... ORDER BY / LIMIT with an alias whose table is named again inside it")));
        }
        let mut out: Vec<Tok> = t[..after].to_vec();
        while out.last().is_some_and(|x| x.k == K::Space) {
            out.pop();
        }
        for i in a_end..t.len() {
            let x = &t[i];
            let qualifier = matches!(x.k, K::Word | K::Name) && bare(x).eq_ignore_ascii_case(&name) && next_solid(&t, i + 1).is_some_and(|d| t[d].t == ".") && !(i > 0 && t[i - 1].t == ".");
            out.push(if qualifier { t[k..after].iter().rfind(|x| x.k != K::Space).cloned().expect("the table") } else { x.clone() });
        }
        return order_limit(out, info);
    }
    let where_ = clause("WHERE", search_from);
    let cond_end = order.or(limit).unwrap_or(end);
    // ORDER BY alone (its order can't show): it goes.
    let Some(count) = count else {
        let mut out = t[..order.expect("ORDER")].to_vec();
        while out.last().is_some_and(|x| x.k == K::Space) {
            out.pop();
        }
        out.extend(t[end..].iter().cloned());
        return Ok(out);
    };
    let mut out: Vec<Tok> = t[..where_.unwrap_or(cond_end)].to_vec();
    while out.last().is_some_and(|x| x.k == K::Space) {
        out.pop();
    }
    out.extend([sp(), word("WHERE"), sp(), word(rowid), sp(), word("IN"), sp(), punct("("), word("SELECT"), sp(), word(rowid), sp(), word("FROM"), sp()]);
    out.extend(t[k..after].iter().cloned());
    while out.last().is_some_and(|x| x.k == K::Space) {
        out.pop();
    }
    if let Some(w) = where_ {
        out.push(sp());
        out.extend(t[w..cond_end].iter().cloned());
    }
    while out.last().is_some_and(|x| x.k == K::Space) {
        out.pop();
    }
    match order {
        Some(o) => {
            out.push(sp());
            out.extend(t[o..limit.expect("LIMIT")].iter().cloned());
            while out.last().is_some_and(|x| x.k == K::Space) {
                out.pop();
            }
        }
        None if !def.clustered.is_empty() => {
            out.extend([sp(), word("ORDER"), sp(), word("BY"), sp()]);
            for (n, c) in def.clustered.iter().enumerate() {
                if n > 0 {
                    out.extend([punct(","), sp()]);
                }
                out.push(Tok { k: K::Name, t: format!("\"{}\"", c.replace('"', "\"\"")) });
            }
        }
        None => {}
    }
    out.extend([sp(), word("LIMIT"), sp(), count, punct(")")]);
    out.extend(t[end..].iter().cloned());
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::super::{split, tokens};
    use super::*;

    fn join(t: &[Tok]) -> String {
        t.iter().map(|x| x.t.as_str()).collect()
    }

    fn known(name: &str) -> Option<Info> {
        let s = |v: &[&str]| v.iter().map(|c| c.to_string()).collect::<Vec<_>>();
        match name.to_ascii_lowercase().as_str() {
            // envh_hist(envh_id INT PRIMARY KEY AUTO_INCREMENT, envh_nbr, envh_event, envh_ip)
            "envh_hist" => Some(Info { columns: s(&["envh_id", "envh_nbr", "envh_event", "envh_ip"]), clustered: s(&["envh_id"]), uniques: vec![Some(s(&["envh_id"]))], triggers: false, without_rowid: false }),
            // q(code VARCHAR PRIMARY KEY, pos INT UNIQUE, v)
            "q" => Some(Info { columns: s(&["code", "pos", "v"]), clustered: s(&["code"]), uniques: vec![Some(s(&["code"])), Some(s(&["pos"]))], triggers: false, without_rowid: false }),
            // h(a, b): no keys
            "h" => Some(Info { columns: s(&["a", "b"]), clustered: Vec::new(), uniques: Vec::new(), triggers: false, without_rowid: false }),
            "trg" => Some(Info { columns: s(&["a"]), clustered: Vec::new(), uniques: Vec::new(), triggers: true, without_rowid: false }),
            "wr" => Some(Info { columns: s(&["a"]), clustered: s(&["a"]), uniques: vec![Some(s(&["a"]))], triggers: false, without_rowid: true }),
            "r" => Some(Info { columns: s(&["rowid", "x"]), clustered: Vec::new(), uniques: Vec::new(), triggers: false, without_rowid: false }),
            _ => None,
        }
    }

    fn ol(sql: &str) -> Result<String> {
        let t = split(tokens(sql).unwrap()).remove(0);
        order_limit(t, &known).map(|t| join(&t))
    }

    #[test]
    fn rows_picked_as_mysql_picks_them() {
        // Phai ERP's tests/e2e/14-envelopes.php.
        assert_eq!(
            ol("UPDATE envh_hist SET envh_ip = '10.9.9.9' WHERE envh_nbr = 'E1' AND envh_event = 'opened' LIMIT 1").unwrap(),
            "UPDATE envh_hist SET envh_ip = '10.9.9.9' WHERE rowid IN (SELECT rowid FROM envh_hist WHERE envh_nbr = 'E1' AND envh_event = 'opened' ORDER BY \"envh_id\" LIMIT 1)"
        );
        assert_eq!(ol("DELETE FROM h ORDER BY b DESC LIMIT ?;").unwrap(), "DELETE FROM h WHERE rowid IN (SELECT rowid FROM h ORDER BY b DESC LIMIT ?)");
        assert_eq!(ol("DELETE FROM h WHERE a > 1 LIMIT 2").unwrap(), "DELETE FROM h WHERE rowid IN (SELECT rowid FROM h WHERE a > 1 LIMIT 2)");
        assert_eq!(ol("UPDATE q SET v = v + 1 WHERE v < ? ORDER BY pos LIMIT 3").unwrap(), "UPDATE q SET v = v + 1 WHERE rowid IN (SELECT rowid FROM q WHERE v < ? ORDER BY pos LIMIT 3)");
        // ORDER BY alone, where its order can't show: it goes.
        assert_eq!(ol("UPDATE h SET b = 1 WHERE a = 2 ORDER BY a").unwrap(), "UPDATE h SET b = 1 WHERE a = 2");
        assert_eq!(ol("DELETE FROM h ORDER BY a").unwrap(), "DELETE FROM h");
        // An alias, written as the table's name.
        assert_eq!(ol("UPDATE h AS x SET x.b = 2 WHERE x.a = 1 LIMIT 1").unwrap(), "UPDATE h SET h.b = 2 WHERE rowid IN (SELECT rowid FROM h WHERE h.a = 1 LIMIT 1)");
        assert_eq!(ol("DELETE FROM h x WHERE x.a = 1 LIMIT 1").unwrap(), "DELETE FROM h WHERE rowid IN (SELECT rowid FROM h WHERE h.a = 1 LIMIT 1)");
        // A column named rowid: another of SQLite's names for it.
        assert_eq!(ol("DELETE FROM r LIMIT 1").unwrap(), "DELETE FROM r WHERE _rowid_ IN (SELECT _rowid_ FROM r LIMIT 1)");
        // A count past i64: every row.
        assert_eq!(ol("DELETE FROM h LIMIT 18446744073709551615").unwrap(), "DELETE FROM h WHERE rowid IN (SELECT rowid FROM h LIMIT 9223372036854775807)");
        // Nothing to do, or not ours: as it was.
        for same in ["UPDATE h SET b = 1 WHERE a = 2", "DELETE FROM h", "UPDATE v SET b = 1 LIMIT 1", "DELETE h FROM h JOIN q ON q.v = h.a LIMIT 1", "SELECT * FROM h LIMIT 1"] {
            assert_eq!(ol(same).unwrap(), same);
        }
        // Refused: where the order the rows are changed in would show, a WITHOUT ROWID table.
        for refused in [
            "UPDATE q SET pos = pos + 1 ORDER BY pos DESC",
            "UPDATE q SET code = 'x' ORDER BY v LIMIT 1",
            "DELETE FROM trg ORDER BY a LIMIT 1",
            "UPDATE wr SET a = 1 LIMIT 1",
            "UPDATE h x SET b = (SELECT max(a) FROM h) LIMIT 1",
        ] {
            assert!(matches!(ol(refused), Err(crate::error::Error::Unsupported(_))), "{refused}");
        }
        // MySQL's syntax errors: an offset, LIMIT before ORDER BY.
        for bad in ["DELETE FROM h LIMIT 1, 2", "DELETE FROM h LIMIT 1 OFFSET 2", "DELETE FROM h LIMIT 1 ORDER BY a", "UPDATE h SET a = 1 LIMIT"] {
            assert!(matches!(ol(bad), Err(crate::error::Error::Sql(_))), "{bad}");
        }
        // Without ORDER BY, a unique column set and a table with triggers are not refused here:
        // the order rows are changed in is that of any UPDATE / DELETE (rowid order).
        assert_eq!(ol("UPDATE q SET pos = pos + 1 LIMIT 2").unwrap(), "UPDATE q SET pos = pos + 1 WHERE rowid IN (SELECT rowid FROM q ORDER BY \"code\" LIMIT 2)");
        assert_eq!(ol("DELETE FROM trg LIMIT 1").unwrap(), "DELETE FROM trg WHERE rowid IN (SELECT rowid FROM trg LIMIT 1)");
    }
}
