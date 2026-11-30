//! Window functions (sqlite.org/windowfunctions.html).
//!
//! A SELECT with window calls is rewritten into two (`rewrite`):
//! - an **inner** SELECT: the FROM, WHERE, GROUP BY and HAVING, giving out every part of the
//!   result that holds no window call, and each window's arguments, PARTITION BY, ORDER BY and
//!   FILTER, as columns named `_win_c<k>`;
//! - a **window stage** over its rows (`Source::Window`, run by `compute`), which adds each
//!   window's value as a column `_win_w<i>`;
//! - an **outer** SELECT over that stage: the result with each window call replaced by its
//!   column, then DISTINCT, ORDER BY and LIMIT, which come after windows in SQL.
//!
//! The helper columns are hidden, so `SELECT *, row_number() OVER () ...` shows the table's
//! columns only.
//!
//! Done: row_number, rank, dense_rank, percent_rank, cume_dist, ntile, lag, lead, first_value,
//! last_value, nth_value, and the aggregates as windows; PARTITION BY, ORDER BY, frames in ROWS,
//! RANGE and GROUPS with UNBOUNDED / N PRECEDING / CURRENT ROW / N FOLLOWING, EXCLUDE; FILTER;
//! named windows (WINDOW w AS ...). Not done: windows in a compound SELECT's cores,
//! `t.*` beside a window.

use std::cmp::Ordering;
use std::collections::BTreeSet;

use super::ast::*;
use super::convert::{compare, truth, Coll};
use super::func::AggState;
use crate::error::{Error, Result};
use crate::value::Value;

/// The window stage's name as a source.
pub(crate) const STAGE: &str = "(window)";

fn sql_err(s: impl Into<String>) -> Error {
    Error::Sql(s.into())
}

/// The functions that exist only as windows.
pub(crate) fn window_only(name: &str) -> bool {
    matches!(name, "row_number" | "rank" | "dense_rank" | "percent_rank" | "cume_dist" | "ntile" | "lag" | "lead" | "first_value" | "last_value" | "nth_value")
}

/// Whether `e` holds a window call (not looking into subqueries, whose windows are their own).
pub(crate) fn has_window(e: &Expr) -> bool {
    match e {
        Expr::Window { .. } => true,
        Expr::Unary(_, a) | Expr::Cast(a, _) | Expr::Collate(a, _) => has_window(a),
        Expr::Bin(_, a, b) | Expr::Is { l: a, r: b, .. } => has_window(a) || has_window(b),
        Expr::Between { e, lo, hi, .. } => has_window(e) || has_window(lo) || has_window(hi),
        Expr::InList { e, list, .. } => has_window(e) || list.iter().any(has_window),
        Expr::InSelect { e, .. } => has_window(e),
        Expr::Like { e, pat, esc, .. } => has_window(e) || has_window(pat) || esc.as_deref().is_some_and(has_window),
        Expr::Case { base, whens, otherwise } => base.as_deref().is_some_and(has_window) || whens.iter().any(|(a, b)| has_window(a) || has_window(b)) || otherwise.as_deref().is_some_and(has_window),
        Expr::Func { args, .. } => args.iter().any(has_window),
        Expr::Row(p) => p.iter().any(has_window),
        _ => false,
    }
}

/// Named windows (WINDOW w AS (...)) put in place of the names, each spec built on its base.
pub(crate) fn resolve_named(e: &mut Expr, defs: &[(String, WindowSpec)]) -> Result<()> {
    let each = |x: &mut Expr| resolve_named(x, defs);
    match e {
        Expr::Window { over, func, filter } => {
            each(func)?;
            if let Some(f) = filter {
                each(f)?;
            }
            let spec = match over {
                WindowOver::Named(n) => defs.iter().find(|(d, _)| d.eq_ignore_ascii_case(n)).map(|(_, s)| s.clone()).ok_or_else(|| sql_err(format!("no such window: {n}")))?,
                WindowOver::Spec(s) => (**s).clone(),
            };
            *over = WindowOver::Spec(Box::new(based(spec, defs)?));
        }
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
        Expr::InSelect { e, .. } => each(e)?,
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
        Expr::Row(p) => {
            for x in p {
                each(x)?;
            }
        }
        _ => {}
    }
    Ok(())
}

/// A spec on its base window: the base's PARTITION BY, and its ORDER BY unless this has one
/// (SQLite's rules: the base may have no frame).
fn based(spec: WindowSpec, defs: &[(String, WindowSpec)]) -> Result<WindowSpec> {
    let Some(b) = &spec.base else { return Ok(spec) };
    let base = defs.iter().find(|(d, _)| d.eq_ignore_ascii_case(b)).map(|(_, s)| s.clone()).ok_or_else(|| sql_err(format!("no such window: {b}")))?;
    let base = based(base, defs)?;
    if !spec.partition.is_empty() {
        return Err(sql_err(format!("cannot override PARTITION clause of window: {b}")));
    }
    if !base.order.is_empty() && !spec.order.is_empty() {
        return Err(sql_err(format!("cannot override ORDER BY clause of window: {b}")));
    }
    if base.frame.is_some() {
        return Err(sql_err(format!("cannot override frame specification of window: {b}")));
    }
    Ok(WindowSpec { base: None, partition: base.partition, order: if spec.order.is_empty() { base.order } else { spec.order }, frame: spec.frame })
}

/// Builds the inner SELECT's columns and the window definitions while rewriting.
struct Rw {
    inner: Vec<ResultCol>,
    seen: Vec<(String, String)>,
    defs: Vec<WinDef>,
}

impl Rw {
    /// A part with no window: a column of the inner SELECT (the same part once).
    fn leaf(&mut self, e: &Expr) -> String {
        self.leaf_as(e, None)
    }

    /// The same, the inner column named `alias` (so HAVING may use the alias); the stage still
    /// calls it `_win_c<k>`.
    fn leaf_as(&mut self, e: &Expr, alias: Option<&str>) -> String {
        let key = format!("{e:?}");
        if let Some((_, n)) = self.seen.iter().find(|(k, _)| *k == key) {
            return n.clone();
        }
        let n = format!("_win_c{}", self.seen.len());
        let shown = alias.map_or_else(|| n.clone(), str::to_string);
        self.inner.push(ResultCol::Expr(e.clone(), Some(shown.clone()), shown));
        self.seen.push((key, n.clone()));
        n
    }

    /// A column of the window stage (named by its source: hidden columns must be).
    fn col(n: String) -> Expr {
        Expr::Col { table: Some(STAGE.into()), name: n, dq: false }
    }

    fn rw(&mut self, e: &Expr) -> Result<Expr> {
        if !has_window(e) {
            return Ok(Self::col(self.leaf(e)));
        }
        let b = |x: Expr| Box::new(x);
        Ok(match e {
            Expr::Window { func, filter, over } => {
                let Expr::Func { name, args, distinct, .. } = &**func else { return Err(sql_err("a window function")) };
                let WindowOver::Spec(spec) = over else { return Err(sql_err("an unresolved window")) };
                // Only an aggregate or a window function has a window (SQLite's resolver).
                if !window_only(name) && !super::func::is_aggregate(name, 1, true) && !super::func::is_aggregate(name, 2, false) {
                    return Err(sql_err(if super::func::exists(name) { format!("{name}() may not be used as a window function") } else { format!("no such function: {name}") }));
                }
                if *distinct {
                    return Err(sql_err("DISTINCT is not supported for window functions"));
                }
                if args.iter().any(has_window) || spec.partition.iter().any(has_window) || spec.order.iter().any(|t| has_window(&t.e)) {
                    return Err(sql_err("misuse of window function: windows inside a window"));
                }
                let def = WinDef {
                    func: name.clone(),

                    distinct: *distinct,
                    args: args.iter().map(|a| self.leaf(a)).collect(),
                    partition: spec.partition.iter().map(|p| self.leaf(p)).collect(),
                    order: spec.order.iter().map(|t| (self.leaf(&t.e), t.desc, t.nulls_first)).collect(),
                    filter: filter.as_ref().map(|f| self.leaf(f)),
                    frame: spec.frame.clone(),
                };
                self.defs.push(def);
                Self::col(format!("_win_w{}", self.defs.len() - 1))
            }
            Expr::Unary(op, a) => Expr::Unary(*op, b(self.rw(a)?)),
            Expr::Cast(a, t) => Expr::Cast(b(self.rw(a)?), t.clone()),
            Expr::Collate(a, c) => Expr::Collate(b(self.rw(a)?), c.clone()),
            Expr::Bin(op, x, y) => Expr::Bin(*op, b(self.rw(x)?), b(self.rw(y)?)),
            Expr::Is { l, r, not } => Expr::Is { l: b(self.rw(l)?), r: b(self.rw(r)?), not: *not },
            Expr::Between { e, lo, hi, not } => Expr::Between { e: b(self.rw(e)?), lo: b(self.rw(lo)?), hi: b(self.rw(hi)?), not: *not },
            Expr::InList { e, list, not } => Expr::InList { e: b(self.rw(e)?), list: list.iter().map(|x| self.rw(x)).collect::<Result<_>>()?, not: *not },
            Expr::InSelect { e, sel, not } => Expr::InSelect { e: b(self.rw(e)?), sel: sel.clone(), not: *not },
            Expr::Like { e, pat, esc, not, glob } => Expr::Like { e: b(self.rw(e)?), pat: b(self.rw(pat)?), esc: esc.as_deref().map(|x| self.rw(x).map(b)).transpose()?, not: *not, glob: *glob },
            Expr::Case { base, whens, otherwise } => Expr::Case {
                base: base.as_deref().map(|x| self.rw(x).map(b)).transpose()?,
                whens: whens.iter().map(|(x, y)| Ok((self.rw(x)?, self.rw(y)?))).collect::<Result<_>>()?,
                otherwise: otherwise.as_deref().map(|x| self.rw(x).map(b)).transpose()?,
            },
            Expr::Func { name, args, star, distinct } => Expr::Func { name: name.clone(), args: args.iter().map(|x| self.rw(x)).collect::<Result<_>>()?, star: *star, distinct: *distinct },
            Expr::Row(p) => Expr::Row(p.iter().map(|x| self.rw(x)).collect::<Result<_>>()?),
            other => other.clone(),
        })
    }
}

/// The SELECT rewritten around its windows (see the module comment), or None if it has none.
pub(crate) fn rewrite(s: &Select) -> Result<Option<Select>> {
    let Core::Select { distinct, cols, from, filter, group, having } = &s.first else { return Ok(None) };
    let in_cols = cols.iter().any(|c| matches!(c, ResultCol::Expr(e, ..) if has_window(e)));
    let in_order = s.order.iter().any(|t| has_window(&t.e));
    if !in_cols && !in_order {
        if s.rest.iter().any(|(_, c)| matches!(c, Core::Select { cols, .. } if cols.iter().any(|c| matches!(c, ResultCol::Expr(e, ..) if has_window(e))))) {
            return Err(Error::Unsupported("window functions in a compound SELECT (a later stage)".into()));
        }
        return Ok(None);
    }
    if !s.rest.is_empty() {
        return Err(Error::Unsupported("window functions in a compound SELECT (a later stage)".into()));
    }
    if let Some(f) = filter {
        if has_window(f) {
            return Err(sql_err("misuse of window function in WHERE"));
        }
    }
    let mut rw = Rw { inner: Vec::new(), seen: Vec::new(), defs: Vec::new() };
    let mut outer = Vec::new();
    let mut aliases = Vec::new();
    let mut star = false;
    for c in cols {
        match c {
            ResultCol::Star => {
                star = true;
                outer.push(ResultCol::Star);
            }
            ResultCol::TableStar(_) => return Err(Error::Unsupported("t.* beside a window function (a later stage)".into())),
            ResultCol::Expr(e, alias, text) => {
                // The column keeps the name it would have had.
                let name = alias.clone().unwrap_or_else(|| match e {
                    Expr::Col { name, .. } => name.clone(),
                    _ => text.clone(),
                });
                if let Some(a) = alias {
                    aliases.push(a.clone());
                    if !has_window(e) {
                        rw.leaf_as(e, Some(a));
                    }
                }
                outer.push(ResultCol::Expr(rw.rw(e)?, Some(name), text.clone()));
            }
        }
    }
    let mut order = Vec::new();
    for t in &s.order {
        // A result column's alias, or its number: the outer SELECT has them.
        let keep = match &t.e {
            Expr::Lit(Value::Integer(_)) => true,
            Expr::Col { table: None, name, .. } => aliases.iter().any(|a| a.eq_ignore_ascii_case(name)),
            _ => false,
        };
        order.push(OrderTerm { e: if keep { t.e.clone() } else { rw.rw(&t.e)? }, desc: t.desc, nulls_first: t.nulls_first });
    }
    // The table's columns after the helpers: the stage's first columns are the helpers.
    let helpers: Vec<String> = rw.seen.iter().map(|(_, n)| n.clone()).collect();
    if star {
        rw.inner.push(ResultCol::Star);
    }
    let inner = Select {
        with: Vec::new(),
        first: Core::Select { distinct: false, cols: rw.inner, from: from.clone(), filter: filter.clone(), group: group.clone(), having: having.clone() },
        rest: Vec::new(),
        order: Vec::new(),
        limit: None,
        offset: None,
    };
    Ok(Some(Select {
        with: s.with.clone(),
        first: Core::Select { distinct: *distinct, cols: outer, from: Some(From { first: Source::Window { input: Box::new(inner), defs: rw.defs, helpers }, joins: Vec::new() }), filter: None, group: Vec::new(), having: None },
        rest: Vec::new(),
        order,
        limit: s.limit.clone(),
        offset: s.offset.clone(),
    }))
}

/// A frame offset (N PRECEDING / FOLLOWING): a constant, as SQLite requires.
fn offset(e: &Expr) -> Result<f64> {
    let v = match e {
        Expr::Lit(v) => v.clone(),
        Expr::Unary(UnOp::Neg, a) => match &**a {
            Expr::Lit(Value::Integer(i)) => Value::Integer(-i),
            Expr::Lit(Value::Real(r)) => Value::Real(-r),
            _ => return Err(Error::Unsupported("a frame offset that isn't a number".into())),
        },
        _ => return Err(Error::Unsupported("a frame offset that isn't a number".into())),
    };
    let x = match v {
        Value::Integer(i) => i as f64,
        Value::Real(r) => r,
        _ => return Err(sql_err("frame starting offset must be a non-negative number")),
    };
    if x < 0.0 {
        return Err(sql_err("frame starting offset must be a non-negative number"));
    }
    Ok(x)
}

/// A window definition with its columns found in the stage's rows.
pub(crate) struct Bound {
    pub def: WinDef,
    pub args: Vec<usize>,
    pub partition: Vec<usize>,
    pub order: Vec<(usize, bool, Option<bool>)>,
    pub filter: Option<usize>,
}

/// Two rows' keys at these columns, in window order (NULLs first ascending, last descending,
/// unless written).
fn cmp_keys(a: &[Value], b: &[Value], cols: &[(usize, bool, Option<bool>)]) -> Ordering {
    for &(c, desc, nulls_first) in cols {
        let (x, y) = (&a[c], &b[c]);
        let nf = nulls_first.unwrap_or(!desc);
        let o = match (matches!(x, Value::Null), matches!(y, Value::Null)) {
            (true, true) => Ordering::Equal,
            (true, false) => if nf { Ordering::Less } else { Ordering::Greater },
            (false, true) => if nf { Ordering::Greater } else { Ordering::Less },
            _ => {
                let o = compare(x, y, Coll::Binary);
                if desc { o.reverse() } else { o }
            }
        };
        if o != Ordering::Equal {
            return o;
        }
    }
    Ordering::Equal
}

/// Values compared one by one in BINARY order: DISTINCT's key.
struct WKey(Vec<Value>);

impl Ord for WKey {
    fn cmp(&self, o: &WKey) -> Ordering {
        for (a, b) in self.0.iter().zip(&o.0) {
            let c = compare(a, b, Coll::Binary);
            if c != Ordering::Equal {
                return c;
            }
        }
        self.0.len().cmp(&o.0.len())
    }
}

impl PartialOrd for WKey {
    fn partial_cmp(&self, o: &WKey) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}

impl PartialEq for WKey {
    fn eq(&self, o: &WKey) -> bool {
        self.cmp(o) == Ordering::Equal
    }
}

impl Eq for WKey {}

fn same(a: &[Value], b: &[Value], cols: &[usize]) -> bool {
    cols.iter().all(|&c| compare(&a[c], &b[c], Coll::Binary) == Ordering::Equal)
}

fn num(v: &Value) -> Option<f64> {
    match v {
        Value::Integer(i) => Some(*i as f64),
        Value::Real(r) => Some(*r),
        _ => None,
    }
}

/// Adds each window's value to the rows, as a column after theirs.
pub(crate) fn compute(rows: &mut [Vec<Value>], wins: &[Bound]) -> Result<()> {
    for w in wins {
        let vals = one(rows, w)?;
        for (r, v) in rows.iter_mut().zip(vals) {
            r.push(v);
        }
    }
    Ok(())
}

fn one(rows: &[Vec<Value>], w: &Bound) -> Result<Vec<Value>> {
    let n = rows.len();
    let mut out = vec![Value::Null; n];
    let pcols: Vec<(usize, bool, Option<bool>)> = w.partition.iter().map(|&c| (c, false, None)).collect();
    let mut idx: Vec<usize> = (0..n).collect();
    idx.sort_by(|&a, &b| cmp_keys(&rows[a], &rows[b], &pcols).then_with(|| cmp_keys(&rows[a], &rows[b], &w.order)));
    let ocols: Vec<usize> = w.order.iter().map(|o| o.0).collect();
    let name = w.def.func.as_str();
    let mut start = 0;
    while start < n {
        let mut end = start + 1;
        while end < n && same(&rows[idx[start]], &rows[idx[end]], &w.partition) {
            end += 1;
        }
        let part = &idx[start..end];
        let len = part.len();
        // Peer groups: rows with equal ORDER BY keys (all one group with no ORDER BY).
        let mut group = vec![0usize; len];
        let mut firsts = vec![0usize];
        for i in 1..len {
            if same(&rows[part[i - 1]], &rows[part[i]], &ocols) {
                group[i] = group[i - 1];
            } else {
                group[i] = group[i - 1] + 1;
                firsts.push(i);
            }
        }
        let last_of = |g: usize| firsts.get(g + 1).map_or(len - 1, |&f| f - 1);
        let frame = |i: usize| -> Result<(usize, usize, Vec<usize>)> { frame_of(rows, part, i, &group, &firsts, w) };
        let arg = |i: usize, k: usize| -> Value { w.args.get(k).map_or(Value::Null, |&c| rows[part[i]][c].clone()) };
        let positive = |v: &Value, what: &str| -> Result<usize> {
            match num(v) {
                Some(x) if x >= 1.0 && x.fract() == 0.0 => Ok(x as usize),
                _ => Err(sql_err(what.to_string())),
            }
        };
        // A running frame (from the partition's start, growing): kept as it grows.
        let running = w.def.frame.as_ref().is_none_or(|f| matches!(f.start, FrameBound::UnboundedPreceding) && f.exclude == Exclude::NoOthers);
        let mut run: Option<(AggState, Option<BTreeSet<WKey>>, usize)> = None;
        for i in 0..len {
            let v = match name {
                "row_number" => Value::Integer(i as i64 + 1),
                "rank" => Value::Integer(firsts[group[i]] as i64 + 1),
                "dense_rank" => Value::Integer(group[i] as i64 + 1),
                "percent_rank" => Value::Real(if len > 1 { firsts[group[i]] as f64 / (len - 1) as f64 } else { 0.0 }),
                "cume_dist" => Value::Real((last_of(group[i]) + 1) as f64 / len as f64),
                "ntile" => {
                    let k = positive(&arg(i, 0), "argument of ntile must be a positive integer")?;
                    let (size, extra) = (len / k, len % k);
                    // The first `extra` buckets hold one more row.
                    let big = extra * (size + 1);
                    let b = if i < big { i / (size + 1) } else if size == 0 { i } else { extra + (i - big) / size };
                    Value::Integer(b as i64 + 1)
                }
                "lag" | "lead" => {
                    let off = match w.args.get(1) {
                        Some(_) => match num(&arg(i, 1)) {
                            Some(x) => x as i64,
                            None => return Err(sql_err(format!("second argument to {name} must be an integer"))),
                        },
                        None => 1,
                    };
                    let at = if name == "lag" { i as i64 - off } else { i as i64 + off };
                    if at >= 0 && (at as usize) < len { arg(at as usize, 0) } else { arg(i, 2) }
                }
                "first_value" | "last_value" | "nth_value" => {
                    let (_, _, f) = frame(i)?;
                    let pick = match name {
                        "first_value" => f.first().copied(),
                        "last_value" => f.last().copied(),
                        _ => {
                            let k = positive(&arg(i, 1), "second argument to nth_value must be a positive integer")?;
                            f.get(k - 1).copied()
                        }
                    };
                    pick.map_or(Value::Null, |j| arg(j, 0))
                }
                agg => {
                    let take = |j: usize| -> bool { w.filter.is_none_or(|fc| truth(&rows[part[j]][fc]) == Some(true)) };
                    let step = |st: &mut AggState, dset: &mut Option<BTreeSet<WKey>>, j: usize| {
                        if !take(j) {
                            return;
                        }
                        let a: Vec<Value> = (0..w.args.len()).map(|k| arg(j, k)).collect();
                        if let Some(set) = dset {
                            if a.first().is_some_and(|x| matches!(x, Value::Null)) || !set.insert(WKey(a.clone())) {
                                return;
                            }
                        }
                        st.step(agg, &a, Coll::Binary);
                    };
                    if running {
                        let (_, e, _) = frame(i)?;
                        let (st, dset, upto) = run.get_or_insert_with(|| (AggState::new(agg), w.def.distinct.then(BTreeSet::new), 0));
                        while *upto <= e && *upto < len {
                            step(st, dset, *upto);
                            *upto += 1;
                        }
                        st.finish()?
                    } else {
                        let (_, _, f) = frame(i)?;
                        let mut st = AggState::new(agg);
                        let mut dset = w.def.distinct.then(BTreeSet::new);
                        for j in f {
                            step(&mut st, &mut dset, j);
                        }
                        st.finish()?
                    }
                }
            };
            out[part[i]] = v;
        }
        start = end;
    }
    Ok(out)
}

/// The frame of row `i` (a position in its partition): its first and last positions, and every
/// position in it after EXCLUDE.
fn frame_of(rows: &[Vec<Value>], part: &[usize], i: usize, group: &[usize], firsts: &[usize], w: &Bound) -> Result<(usize, usize, Vec<usize>)> {
    let len = part.len();
    let last_of = |g: usize| firsts.get(g + 1).map_or(len - 1, |&f| f - 1);
    let g = group[i];
    let default = Frame { unit: FrameUnit::Range, start: FrameBound::UnboundedPreceding, end: FrameBound::CurrentRow, exclude: Exclude::NoOthers };
    let f = match &w.def.frame {
        Some(f) => f.clone(),
        // No ORDER BY: every row a peer, so the default frame is the whole partition.
        None => default,
    };
    let ngroups = firsts.len();
    let clamp = |x: i64| x.clamp(0, len as i64 - 1) as usize;
    // RANGE with an offset: by the one ORDER BY key's value.
    let key = |j: usize| -> Option<f64> { w.order.first().and_then(|&(c, ..)| num(&rows[part[j]][c])) };
    let desc = w.order.first().is_some_and(|o| o.1);
    let bound = |b: &FrameBound, is_start: bool| -> Result<i64> {
        Ok(match (b, &f.unit) {
            (FrameBound::UnboundedPreceding, _) => 0,
            (FrameBound::UnboundedFollowing, _) => len as i64 - 1,
            (FrameBound::CurrentRow, FrameUnit::Rows) => i as i64,
            (FrameBound::CurrentRow, _) => if is_start { firsts[g] as i64 } else { last_of(g) as i64 },
            (FrameBound::Preceding(e) | FrameBound::Following(e), FrameUnit::Rows) => {
                let n = offset(e)? as i64;
                if matches!(b, FrameBound::Preceding(_)) { i as i64 - n } else { i as i64 + n }
            }
            (FrameBound::Preceding(e) | FrameBound::Following(e), FrameUnit::Groups) => {
                let n = offset(e)? as i64;
                let tg = if matches!(b, FrameBound::Preceding(_)) { g as i64 - n } else { g as i64 + n };
                if tg < 0 {
                    if is_start { 0 } else { -1 }
                } else if tg as usize >= ngroups {
                    if is_start { len as i64 } else { len as i64 - 1 }
                } else if is_start {
                    firsts[tg as usize] as i64
                } else {
                    last_of(tg as usize) as i64
                }
            }
            (FrameBound::Preceding(e) | FrameBound::Following(e), FrameUnit::Range) => {
                if w.order.len() != 1 {
                    return Err(sql_err("RANGE with offset PRECEDING/FOLLOWING requires one ORDER BY expression"));
                }
                let n = offset(e)?;
                let Some(k) = key(i) else {
                    // A NULL key: its frame is its peers.
                    return Ok(if is_start { firsts[g] as i64 } else { last_of(g) as i64 });
                };
                // In the window's order, values move up (ascending) or down (descending).
                let toward = if matches!(b, FrameBound::Preceding(_)) != desc { -n } else { n };
                let lim = k + toward;
                let inside = |j: usize| key(j).is_some_and(|x| if desc { if is_start { x <= lim } else { x >= lim } } else if is_start { x >= lim } else { x <= lim });
                if is_start {
                    (0..len).find(|&j| key(j).is_some() && inside(j)).map_or(len as i64, |j| j as i64)
                } else {
                    (0..len).rev().find(|&j| key(j).is_some() && inside(j)).map_or(-1, |j| j as i64)
                }
            }
        })
    };
    let s = bound(&f.start, true)?;
    let e = bound(&f.end, false)?;
    if s > e || s >= len as i64 || e < 0 {
        return Ok((1, 0, Vec::new()));
    }
    let (s, e) = (clamp(s), clamp(e));
    let mut pos: Vec<usize> = (s..=e).collect();
    match f.exclude {
        Exclude::NoOthers => {}
        Exclude::CurrentRow => pos.retain(|&j| j != i),
        Exclude::Group => pos.retain(|&j| group[j] != g),
        Exclude::Ties => pos.retain(|&j| j == i || group[j] != g),
    }
    Ok((s, e, pos))
}
