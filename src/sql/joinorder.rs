//! The order inner joins run in. phai-sql joins in nested loops, in the order FROM names the
//! tables, each condition checked at the first level that has its tables. A table with nothing
//! tying it to the ones before it is a cross product there, and a long FROM written in a scattered
//! order (sqllogictest's select5: 13 to 64 tables) multiplies out before any condition prunes it.
//!
//! So, as SQLite's planner would, a join of only inner joins goes in this order: the tables are
//! taken as FROM names them, except that when the next one is tied by no condition to those
//! already taken, the first later one that is goes before it. FROM's order is kept wherever it
//! already works (every two-table join, every chain written in order), so results come in the
//! same order as before. SELECT * and t.* keep FROM's order too: they aren't reordered at all.

use super::ast::*;
use crate::database::Database;

/// The tables each source is, and their columns; None for one this can't see (a subquery, a
/// CTE, a view, a table-valued function).
fn columns(db: &Database, src: &Source, is_cte: &dyn Fn(&str) -> bool) -> Option<(String, Vec<String>)> {
    let Source::Table { name, alias, .. } = src else { return None };
    if is_cte(name) {
        return None;
    }
    let t = db.table_rc(name)?;
    Some((alias.clone().unwrap_or_else(|| name.clone()), t.columns.iter().map(|c| c.name.clone()).collect()))
}

/// The sources an expression reads (by position), or None: one it can't tell (a subquery, a
/// name no source or more than one has).
fn refs(e: &Expr, srcs: &[(String, Vec<String>)], out: &mut Vec<usize>) -> Option<()> {
    let mut each = |x: &Expr| refs(x, srcs, out);
    match e {
        Expr::Col { table: Some(t), .. } => {
            let i = srcs.iter().position(|(a, _)| a.eq_ignore_ascii_case(t))?;
            out.push(i);
        }
        Expr::Col { table: None, name, .. } => {
            let mut found = srcs.iter().enumerate().filter(|(_, (_, cols))| cols.iter().any(|c| c.eq_ignore_ascii_case(name)));
            let (i, _) = found.next()?;
            if found.next().is_some() {
                return None;
            }
            out.push(i);
        }
        Expr::Lit(_) | Expr::Param(_) => {}
        Expr::Unary(_, a) | Expr::Cast(a, _) | Expr::Collate(a, _) => each(a)?,
        Expr::Bin(_, a, b) | Expr::Is { l: a, r: b, .. } => {
            each(a)?;
            each(b)?;
        }
        Expr::Between { e, lo, hi, .. } => {
            each(e)?;
            each(lo)?;
            each(hi)?;
        }
        Expr::InList { e, list, .. } => {
            each(e)?;
            for x in list {
                each(x)?;
            }
        }
        Expr::Like { e, pat, esc, .. } => {
            each(e)?;
            each(pat)?;
            if let Some(x) = esc {
                each(x)?;
            }
        }
        Expr::Case { base, whens, otherwise } => {
            if let Some(b) = base {
                each(b)?;
            }
            for (a, b) in whens {
                each(a)?;
                each(b)?;
            }
            if let Some(o) = otherwise {
                each(o)?;
            }
        }
        Expr::Func { args, .. } => {
            for a in args {
                each(a)?;
            }
        }
        _ => return None,
    }
    Some(())
}

fn split(e: &Expr, out: &mut Vec<Expr>) {
    match e {
        Expr::Bin(BinOp::And, a, b) => {
            split(a, out);
            split(b, out);
        }
        e => out.push(e.clone()),
    }
}

/// The core with its inner joins in a better order, or None to keep it as it is.
pub(crate) fn reorder(db: &Database, c: &Core, is_cte: &dyn Fn(&str) -> bool) -> Option<Core> {
    let Core::Select { distinct, cols, from: Some(f), filter, group, having } = c else { return None };
    if f.joins.len() < 2 || cols.iter().any(|c| matches!(c, ResultCol::Star | ResultCol::TableStar(_))) {
        return None;
    }
    if f.joins.iter().any(|j| j.kind != JoinKind::Inner || j.natural || !j.using.is_empty()) {
        return None;
    }
    let all: Vec<&Source> = std::iter::once(&f.first).chain(f.joins.iter().map(|j| &j.src)).collect();
    let srcs: Vec<(String, Vec<String>)> = all.iter().map(|s| columns(db, s, is_cte)).collect::<Option<_>>()?;
    // Each name once (a self-join needs its aliases).
    for (i, (a, _)) in srcs.iter().enumerate() {
        if srcs[..i].iter().any(|(b, _)| a.eq_ignore_ascii_case(b)) {
            return None;
        }
    }
    let mut conds = Vec::new();
    if let Some(w) = filter {
        split(w, &mut conds);
    }
    for j in &f.joins {
        if let Some(on) = &j.on {
            split(on, &mut conds);
        }
    }
    // What each condition reads; one it can't tell keeps the order as it is.
    let mut reads: Vec<Vec<usize>> = Vec::new();
    for e in &conds {
        let mut r = Vec::new();
        refs(e, &srcs, &mut r)?;
        reads.push(r);
    }
    let n = all.len();
    let mut taken: Vec<usize> = Vec::new();
    let mut left: Vec<usize> = (0..n).collect();
    let tied = |s: usize, taken: &[usize]| reads.iter().any(|r| r.contains(&s) && r.iter().all(|x| *x == s || taken.contains(x)) && (taken.is_empty() || r.iter().any(|x| taken.contains(x))));
    while !left.is_empty() {
        let pick = if taken.is_empty() || tied(left[0], &taken) { 0 } else { left.iter().position(|&s| tied(s, &taken)).unwrap_or(0) };
        taken.push(left.remove(pick));
    }
    if taken.iter().enumerate().all(|(i, &s)| i == s) {
        return None;
    }
    let mut it = taken.iter().map(|&i| all[i].clone());
    let first = it.next()?;
    let joins = it.map(|src| Join { kind: JoinKind::Inner, natural: false, src, on: None, using: Vec::new() }).collect();
    let filter = conds.into_iter().reduce(|a, b| Expr::Bin(BinOp::And, Box::new(a), Box::new(b)));
    Some(Core::Select { distinct: *distinct, cols: cols.clone(), from: Some(From { first, joins }), filter, group: group.clone(), having: having.clone() })
}
