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
use super::convert::{apply_affinity, compare, numeric, to_int, truth, Coll};
use super::func::AggState;
use crate::error::{Error, Result};
use crate::schema::Affinity;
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

/// The name of the first window function in `e` (not in its subqueries).
fn first_window(e: &Expr) -> Option<String> {
    match e {
        Expr::Window { func, .. } => match &**func {
            Expr::Func { name, .. } => Some(name.clone()),
            _ => None,
        },
        Expr::Unary(_, a) | Expr::Cast(a, _) | Expr::Collate(a, _) => first_window(a),
        Expr::Bin(_, a, b) | Expr::Is { l: a, r: b, .. } => first_window(a).or_else(|| first_window(b)),
        Expr::Between { e, lo, hi, .. } => first_window(e).or_else(|| first_window(lo)).or_else(|| first_window(hi)),
        Expr::InList { e, list, .. } => first_window(e).or_else(|| list.iter().find_map(first_window)),
        Expr::InSelect { e, .. } => first_window(e),
        Expr::Like { e, pat, esc, .. } => first_window(e).or_else(|| first_window(pat)).or_else(|| esc.as_deref().and_then(first_window)),
        Expr::Case { base, whens, otherwise } => base.as_deref().and_then(first_window).or_else(|| whens.iter().find_map(|(a, b)| first_window(a).or_else(|| first_window(b)))).or_else(|| otherwise.as_deref().and_then(first_window)),
        Expr::Func { args, .. } | Expr::Row(args) => args.iter().find_map(first_window),
        _ => None,
    }
}

/// A window's spec with its name and its base put in place.
fn spec_of(over: &WindowOver, defs: &[(String, WindowSpec)]) -> Result<Box<WindowSpec>> {
    let spec = match over {
        WindowOver::Named(n) => named(defs, n)?,
        WindowOver::Spec(s) => (**s).clone(),
    };
    Ok(Box::new(based(spec, defs)?))
}

/// Named windows (WINDOW w AS (...)) put in place of the names, each spec built on its base.
/// It walks every expression a statement has, windows or not, so it checks the stack as it goes
/// down (as the parser does) and keeps its frame small (the spec is built apart, in `spec_of`).
pub(crate) fn resolve_named(e: &mut Expr, defs: &[(String, WindowSpec)]) -> Result<()> {
    crate::stack::check()?;
    let each = |x: &mut Expr| resolve_named(x, defs);
    match e {
        Expr::Window { over, func, filter } => {
            each(func)?;
            if let Some(f) = filter {
                each(f)?;
            }
            *over = WindowOver::Spec(spec_of(over, defs)?);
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

/// The window named `n`; a name defined twice is its later definition, as in SQLite.
fn named(defs: &[(String, WindowSpec)], n: &str) -> Result<WindowSpec> {
    defs.iter().rev().find(|(d, _)| d.eq_ignore_ascii_case(n)).map(|(_, s)| s.clone()).ok_or_else(|| sql_err(format!("no such window: {n}")))
}

/// A spec on its base window: the base's PARTITION BY, and its ORDER BY unless this has one
/// (SQLite's rules: the base may have no frame).
fn based(spec: WindowSpec, defs: &[(String, WindowSpec)]) -> Result<WindowSpec> {
    let Some(b) = &spec.base else { return Ok(spec) };
    let base = based(named(defs, b)?, defs)?;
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
            Expr::Func { name, args, star, distinct, order, filter } => {
                // A window inside an aggregate's arguments (resolve.c: NC_AllowWin is off there).
                if super::func::is_aggregate(name, args.len(), *star) {
                    if let Some(w) = args.iter().find_map(first_window) {
                        return Err(sql_err(format!("misuse of window function {w}()")));
                    }
                }
                Expr::Func {
                    name: name.clone(),
                    args: args.iter().map(|x| self.rw(x)).collect::<Result<_>>()?,
                    star: *star,
                    distinct: *distinct,
                    order: order.iter().map(|t| Ok(OrderTerm { e: self.rw(&t.e)?, desc: t.desc, nulls_first: t.nulls_first })).collect::<Result<_>>()?,
                    filter: filter.as_deref().map(|x| self.rw(x).map(Box::new)).transpose()?,
                }
            }
            Expr::Row(p) => Expr::Row(p.iter().map(|x| self.rw(x)).collect::<Result<_>>()?),
            other => other.clone(),
        })
    }
}

/// `name` is the alias of a window function among the first SELECT's results.
pub(crate) fn is_window_alias(s: &Select, name: &str) -> bool {
    let Core::Select { cols, .. } = &s.first else { return false };
    cols.iter().any(|c| matches!(c, ResultCol::Expr(e, Some(a), _) if a.eq_ignore_ascii_case(name) && has_window(e)))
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

/// A frame offset (N PRECEDING / FOLLOWING) as SQLite checks it (windowCheckValue): for ROWS
/// and GROUPS an integer (text that is one will do, as OP_MustBeInt takes it), for RANGE any
/// number (text that is one too); never negative, never NULL.
fn offset(e: &Expr, unit: FrameUnit, is_start: bool) -> Result<Value> {
    let v = match e {
        Expr::Lit(v) => v.clone(),
        Expr::Unary(UnOp::Neg, a) => match &**a {
            Expr::Lit(Value::Integer(i)) => i.checked_neg().map_or(Value::Real(-(*i as f64)), Value::Integer),
            Expr::Lit(Value::Real(r)) => Value::Real(-r),
            _ => return Err(Error::Unsupported("a frame offset that isn't a number".into())),
        },
        _ => return Err(Error::Unsupported("a frame offset that isn't a number".into())),
    };
    let which = if is_start { "starting" } else { "ending" };
    let n = apply_affinity(v.clone(), Affinity::Numeric);
    if unit == FrameUnit::Range {
        match num(&n) {
            // The value as the arithmetic will see it ('1.0' a real, as OP_Add makes it).
            Some(x) if x >= 0.0 => Ok(numeric(&v)),
            _ => Err(sql_err(format!("frame {which} offset must be a non-negative number"))),
        }
    } else {
        match n {
            Value::Integer(i) if i >= 0 => Ok(Value::Integer(i)),
            _ => Err(sql_err(format!("frame {which} offset must be a non-negative integer"))),
        }
    }
}

/// A window definition with its columns found in the stage's rows.
pub(crate) struct Bound {
    pub def: WinDef,
    pub args: Vec<usize>,
    pub partition: Vec<usize>,
    pub order: Vec<(usize, bool, Option<bool>)>,
    pub filter: Option<usize>,
    /// Each stage column's collation (an explicit COLLATE's or the column's own), as the
    /// compiler worked it out for the input's results.
    pub colls: Vec<Option<Coll>>,
}

/// The collation of stage column `col`: BINARY unless it has one.
fn coll_of(w: &Bound, col: usize) -> Coll {
    w.colls.get(col).copied().flatten().unwrap_or(Coll::Binary)
}

/// One key column: the stage column, DESC, NULLS FIRST as written, its collation.
#[derive(Clone, Copy)]
struct KeyCol {
    col: usize,
    desc: bool,
    nulls_first: Option<bool>,
    coll: Coll,
}

impl KeyCol {
    /// NULLs first (ascending) or last (descending), unless written.
    fn nulls_first(&self) -> bool {
        self.nulls_first.unwrap_or(!self.desc)
    }

    /// NULLS LAST ascending or NULLS FIRST descending: SQLite's KEYINFO_ORDER_BIGNULL, NULLs
    /// greater than every value.
    fn bignull(&self) -> bool {
        self.nulls_first() == self.desc
    }
}

/// Two rows' keys at these columns, in window order.
fn cmp_keys(a: &[Value], b: &[Value], cols: &[KeyCol]) -> Ordering {
    for k in cols {
        let (x, y) = (&a[k.col], &b[k.col]);
        let nf = k.nulls_first();
        let o = match (matches!(x, Value::Null), matches!(y, Value::Null)) {
            (true, true) => Ordering::Equal,
            (true, false) => if nf { Ordering::Less } else { Ordering::Greater },
            (false, true) => if nf { Ordering::Greater } else { Ordering::Less },
            _ => {
                let o = compare(x, y, k.coll);
                if k.desc { o.reverse() } else { o }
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

fn same(a: &[Value], b: &[Value], cols: &[KeyCol]) -> bool {
    cols.iter().all(|k| compare(&a[k.col], &b[k.col], k.coll) == Ordering::Equal)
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
    // Windows alike (sqlite3WindowLink's sqlite3WindowCompare: PARTITION BY, ORDER BY with
    // their collations, the frame; not the FILTER) are one pass. SQLite runs the passes from the
    // last window's to the first's, each sorting what the one before gave out (stably): that
    // order decides ties, and the rows come out in the first pass's order.
    let key = |w: &Bound| {
        let pc: Vec<Coll> = w.partition.iter().map(|&c| coll_of(w, c)).collect();
        let oc: Vec<Coll> = w.order.iter().map(|&(c, ..)| coll_of(w, c)).collect();
        let f = |u: FrameUnit, s: FrameBound, e: FrameBound| format!("{u:?}|{s:?}|{e:?}|{:?}", Exclude::NoOthers);
        let one = || Expr::Lit(Value::Integer(1));
        // sqlite3WindowUpdate: the built-in window functions' own frames; none given is RANGE
        // BETWEEN UNBOUNDED PRECEDING AND CURRENT ROW.
        let frame = match w.def.func.as_str() {
            "row_number" | "lag" => f(FrameUnit::Rows, FrameBound::UnboundedPreceding, FrameBound::CurrentRow),
            "rank" | "dense_rank" => f(FrameUnit::Range, FrameBound::UnboundedPreceding, FrameBound::CurrentRow),
            "percent_rank" => f(FrameUnit::Groups, FrameBound::CurrentRow, FrameBound::UnboundedFollowing),
            "cume_dist" => f(FrameUnit::Groups, FrameBound::Following(one()), FrameBound::UnboundedFollowing),
            "ntile" => f(FrameUnit::Rows, FrameBound::CurrentRow, FrameBound::UnboundedFollowing),
            "lead" => f(FrameUnit::Rows, FrameBound::UnboundedPreceding, FrameBound::UnboundedFollowing),
            _ => match &w.def.frame {
                Some(fr) => format!("{:?}|{:?}|{:?}|{:?}", fr.unit, fr.start, fr.end, fr.exclude),
                None => f(FrameUnit::Range, FrameBound::UnboundedPreceding, FrameBound::CurrentRow),
            },
        };
        format!("{:?}|{:?}|{:?}|{:?}|{frame}", w.partition, pc, w.order, oc)
    };
    let mut groups: Vec<(String, Vec<usize>)> = Vec::new();
    for (i, w) in wins.iter().enumerate() {
        let k = key(w);
        match groups.iter_mut().find(|g| g.0 == k) {
            Some(g) => g.1.push(i),
            None => groups.push((k, vec![i])),
        }
    }
    let mut arrangement: Vec<usize> = (0..rows.len()).collect();
    let mut vals: Vec<Vec<Value>> = vec![Vec::new(); wins.len()];
    for (_, members) in groups.iter().rev() {
        let mut sorted = None;
        for &i in members {
            let (v, idx) = one(rows, &wins[i], &arrangement)?;
            vals[i] = v;
            sorted = Some(idx);
        }
        if let Some(s) = sorted {
            arrangement = s;
        }
    }
    for v in vals {
        for (r, x) in rows.iter_mut().zip(v) {
            r.push(x);
        }
    }
    let out: Vec<Vec<Value>> = arrangement.iter().map(|&i| std::mem::take(&mut rows[i])).collect();
    for (k, r) in out.into_iter().enumerate() {
        rows[k] = r;
    }
    Ok(())
}

/// A row position `rowid + off` (lead) or `rowid - off` (lag), as SQLite's OP_Add / OP_Subtract
/// and OP_SeekRowid find it: text taken as a number, a sum that overflows a real, and a real that
/// isn't a whole number no row.
fn lag_target(rowid: i64, off: &Value, lag: bool) -> Option<i64> {
    let t = match numeric(off) {
        Value::Integer(o) => match if lag { rowid.checked_sub(o) } else { rowid.checked_add(o) } {
            Some(t) => return Some(t),
            None => Value::Real(if lag { rowid as f64 - o as f64 } else { rowid as f64 + o as f64 }),
        },
        Value::Real(r) => Value::Real(if lag { rowid as f64 - r } else { rowid as f64 + r }),
        _ => return None,
    };
    match apply_affinity(t, Affinity::Numeric) {
        Value::Integer(t) => Some(t),
        _ => None,
    }
}

/// One window's values (by row), and the rows in its order: `input` stably sorted by its
/// PARTITION BY and ORDER BY.
fn one(rows: &[Vec<Value>], w: &Bound, input: &[usize]) -> Result<(Vec<Value>, Vec<usize>)> {
    let n = rows.len();
    let mut out = vec![Value::Null; n];
    let pcols: Vec<KeyCol> = w.partition.iter().map(|&col| KeyCol { col, desc: false, nulls_first: None, coll: coll_of(w, col) }).collect();
    let ocols: Vec<KeyCol> = w.order.iter().map(|&(col, desc, nulls_first)| KeyCol { col, desc, nulls_first, coll: coll_of(w, col) }).collect();
    let acoll = w.args.first().map_or(Coll::Binary, |&a| coll_of(w, a));
    let mut idx: Vec<usize> = input.to_vec();
    idx.sort_by(|&a, &b| cmp_keys(&rows[a], &rows[b], &pcols).then_with(|| cmp_keys(&rows[a], &rows[b], &ocols)));
    let name = w.def.func.as_str();
    let uses_frame = !matches!(name, "row_number" | "rank" | "dense_rank" | "percent_rank" | "cume_dist" | "ntile" | "lag" | "lead");
    let exclude = w.def.frame.as_ref().map_or(Exclude::NoOthers, |f| f.exclude);
    let mut start = 0;
    while start < n {
        let mut end = start + 1;
        while end < n && same(&rows[idx[start]], &rows[idx[end]], &pcols) {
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
        let frames = if uses_frame { frames(rows, part, &group, &firsts, w, &ocols)? } else { Vec::new() };
        // The positions in row i's frame, after EXCLUDE.
        let positions = |i: usize| -> Vec<usize> {
            let Some((s, e)) = frames[i] else { return Vec::new() };
            let g = group[i];
            (s..=e)
                .filter(|&j| match exclude {
                    Exclude::NoOthers => true,
                    Exclude::CurrentRow => j != i,
                    Exclude::Group => group[j] != g,
                    Exclude::Ties => j == i || group[j] != g,
                })
                .collect()
        };
        let arg = |i: usize, k: usize| -> Value { w.args.get(k).map_or(Value::Null, |&c| rows[part[i]][c].clone()) };
        // A running frame (from the partition's start, growing): kept as it grows.
        let running = w.def.frame.as_ref().is_none_or(|f| matches!(f.start, FrameBound::UnboundedPreceding) && f.exclude == Exclude::NoOthers);
        let mut run: Option<(AggState, Option<BTreeSet<WKey>>, usize)> = None;
        // ntile's bucket count: its argument on the partition's first row (sqlite3_value_int64).
        let buckets = if name == "ntile" {
            match to_int(&arg(0, 0)) {
                Some(k) if k > 0 => k as u64 as usize,
                _ => return Err(sql_err("argument of ntile must be a positive integer")),
            }
        } else {
            0
        };
        for i in 0..len {
            let v = match name {
                "row_number" => Value::Integer(i as i64 + 1),
                "rank" => Value::Integer(firsts[group[i]] as i64 + 1),
                "dense_rank" => Value::Integer(group[i] as i64 + 1),
                "percent_rank" => Value::Real(if len > 1 { firsts[group[i]] as f64 / (len - 1) as f64 } else { 0.0 }),
                "cume_dist" => Value::Real((last_of(group[i]) + 1) as f64 / len as f64),
                "ntile" => {
                    let k = buckets;
                    let (size, extra) = (len / k, len % k);
                    // The first `extra` buckets hold one more row.
                    let big = extra * (size + 1);
                    let b = if i < big { i / (size + 1) } else if size == 0 { i } else { extra + (i - big) / size };
                    Value::Integer(b as i64 + 1)
                }
                "lag" | "lead" => {
                    let rowid = i as i64 + 1;
                    let at = match w.args.get(1) {
                        Some(_) => lag_target(rowid, &arg(i, 1), name == "lag"),
                        None => Some(if name == "lag" { rowid - 1 } else { rowid + 1 }),
                    };
                    match at {
                        Some(t) if t >= 1 && t <= len as i64 => arg(t as usize - 1, 0),
                        _ => arg(i, 2),
                    }
                }
                "first_value" | "last_value" | "nth_value" => {
                    let f = positions(i);
                    let pick = match name {
                        "first_value" => f.first().copied(),
                        "last_value" => f.last().copied(),
                        _ => match apply_affinity(arg(i, 1), Affinity::Numeric) {
                            Value::Integer(k) if k >= 1 => usize::try_from(k - 1).ok().and_then(|k| f.get(k).copied()),
                            _ => return Err(sql_err("second argument to nth_value must be a positive integer")),
                        },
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
                        st.step(agg, &a, acoll);
                    };
                    if running {
                        let (st, dset, upto) = run.get_or_insert_with(|| (AggState::new(agg), w.def.distinct.then(BTreeSet::new), 0));
                        if let Some((_, e)) = frames[i] {
                            while *upto <= e {
                                step(st, dset, *upto);
                                *upto += 1;
                            }
                        }
                        st.finish()?
                    } else if matches!(agg, "min" | "max") && w.args.len() == 1 && exclude == Exclude::NoOthers {
                        // SQLite keeps such a frame in an index of (value, arrival) and reads its
                        // last entry (min's index descending by value): of equal values, the
                        // latest row's.
                        let mut best: Option<Value> = None;
                        for j in positions(i) {
                            let a = arg(j, 0);
                            if !take(j) || matches!(a, Value::Null) {
                                continue;
                            }
                            let o = best.as_ref().map_or(Ordering::Equal, |b| compare(&a, b, acoll));
                            if best.is_none() || if agg == "min" { o != Ordering::Greater } else { o != Ordering::Less } {
                                best = Some(a);
                            }
                        }
                        best.unwrap_or(Value::Null)
                    } else {
                        let mut st = AggState::new(agg);
                        let mut dset = w.def.distinct.then(BTreeSet::new);
                        for j in positions(i) {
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
    Ok((out, idx))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Op {
    Ge,
    Gt,
    Le,
    Lt,
}

/// SQLite's windowCodeRangeTest: whether `v1 + n  op  v2` (`v1 - n`, the operator turned round,
/// when the ORDER BY is descending). The offset is added to a number only (a text, blob or NULL
/// stays as it is); NULLs are least, or greatest under NULLS LAST ascending / NULLS FIRST
/// descending; text compares by the ORDER BY's collation.
fn range_test(op: Op, v1: &Value, n: &Value, v2: &Value, k: &KeyCol) -> bool {
    let (op, sub) = if k.desc {
        (match op { Op::Ge => Op::Le, Op::Gt => Op::Lt, Op::Le => Op::Ge, Op::Lt => Op::Gt }, true)
    } else {
        (op, false)
    };
    let (null1, null2) = (matches!(v1, Value::Null), matches!(v2, Value::Null));
    if k.bignull() && (null1 || null2) {
        return if null1 {
            match op {
                Op::Ge => true,
                Op::Gt => !null2,
                Op::Le => null2,
                Op::Lt => false,
            }
        } else {
            matches!(op, Op::Le | Op::Lt)
        };
    }
    let holds = |a: &Value| -> bool {
        let o = match (matches!(a, Value::Null), null2) {
            (true, true) => Ordering::Equal,
            (true, false) => Ordering::Less,
            (false, true) => Ordering::Greater,
            _ => compare(a, v2, k.coll),
        };
        match op {
            Op::Ge => o != Ordering::Less,
            Op::Gt => o == Ordering::Greater,
            Op::Le => o != Ordering::Greater,
            Op::Lt => o == Ordering::Less,
        }
    };
    let lhs = match v1 {
        Value::Integer(_) | Value::Real(_) => {
            // Taken before the arithmetic when it already holds (no NULL matches here).
            if ((op == Op::Ge && !sub) || (op == Op::Le && sub)) && !null2 && holds(v1) {
                return true;
            }
            match (v1, n) {
                (Value::Integer(x), Value::Integer(y)) => match if sub { x.checked_sub(*y) } else { x.checked_add(*y) } {
                    Some(r) => Value::Integer(r),
                    None => Value::Real(if sub { *x as f64 - *y as f64 } else { *x as f64 + *y as f64 }),
                },
                _ => {
                    let (x, y) = (num(v1).unwrap_or(0.0), num(n).unwrap_or(0.0));
                    let r = if sub { x - y } else { x + y };
                    if r.is_nan() { Value::Null } else { Value::Real(r) }
                }
            }
        }
        _ => v1.clone(),
    };
    holds(&lhs)
}

/// Every row's frame in a partition (positions; None when empty), before EXCLUDE.
fn frames(rows: &[Vec<Value>], part: &[usize], group: &[usize], firsts: &[usize], w: &Bound, ocols: &[KeyCol]) -> Result<Vec<Option<(usize, usize)>>> {
    let len = part.len();
    let last_of = |g: usize| firsts.get(g + 1).map_or(len - 1, |&f| f - 1);
    let f = match &w.def.frame {
        Some(f) => f.clone(),
        // No frame: RANGE UNBOUNDED PRECEDING to the current row's last peer (no ORDER BY: every
        // row a peer, so the whole partition).
        None => Frame { unit: FrameUnit::Range, start: FrameBound::UnboundedPreceding, end: FrameBound::CurrentRow, exclude: Exclude::NoOthers },
    };
    let ngroups = firsts.len() as i64;
    // The offsets, checked as SQLite does on a partition's first row: the start's, then the end's.
    let off = |b: &FrameBound, is_start: bool| -> Result<Option<Value>> {
        match b {
            FrameBound::Preceding(e) | FrameBound::Following(e) => offset(e, f.unit, is_start).map(Some),
            _ => Ok(None),
        }
    };
    let (soff, eoff) = (off(&f.start, true)?, off(&f.end, false)?);
    let int = |o: &Option<Value>| match o {
        Some(Value::Integer(i)) => *i,
        _ => 0,
    };
    // A bound by position (ROWS, GROUPS, UNBOUNDED, CURRENT ROW): the start's first or the end's
    // last position, outside 0..len when the frame is empty.
    let at = |b: &FrameBound, o: &Option<Value>, i: usize, is_start: bool| -> i64 {
        let g = group[i];
        let n = int(o);
        match (b, f.unit) {
            (FrameBound::UnboundedPreceding, _) => 0,
            (FrameBound::UnboundedFollowing, _) => len as i64 - 1,
            (FrameBound::CurrentRow, FrameUnit::Rows) => i as i64,
            (FrameBound::CurrentRow, _) => if is_start { firsts[g] as i64 } else { last_of(g) as i64 },
            (FrameBound::Preceding(_), FrameUnit::Rows) => (i as i64).saturating_sub(n),
            (FrameBound::Following(_), FrameUnit::Rows) => (i as i64).saturating_add(n),
            (FrameBound::Preceding(_) | FrameBound::Following(_), _) => {
                let tg = if matches!(b, FrameBound::Preceding(_)) { (g as i64).saturating_sub(n) } else { (g as i64).saturating_add(n) };
                if tg < 0 {
                    if is_start { 0 } else { -1 }
                } else if tg >= ngroups {
                    if is_start { len as i64 } else { len as i64 - 1 }
                } else if is_start {
                    firsts[tg as usize] as i64
                } else {
                    last_of(tg as usize) as i64
                }
            }
        }
    };
    let range_off = |b: &FrameBound| f.unit == FrameUnit::Range && matches!(b, FrameBound::Preceding(_) | FrameBound::Following(_));
    let (srange, erange) = (range_off(&f.start), range_off(&f.end));
    if (srange || erange) && ocols.len() != 1 {
        return Err(sql_err("RANGE with offset PRECEDING/FOLLOWING requires one ORDER BY expression"));
    }
    let key = |j: usize| -> &Value { &rows[part[j]][ocols[0].col] };
    // RANGE with an offset: SQLite's start and end cursors, which only move forward, each stopping
    // where windowCodeRangeTest says (end: the position after the frame).
    let (mut sptr, mut eptr) = (0usize, 0usize);
    let same_kind = matches!((&f.start, &f.end), (FrameBound::Preceding(_), FrameBound::Preceding(_)) | (FrameBound::Following(_), FrameBound::Following(_)));
    let mut out = Vec::with_capacity(len);
    for i in 0..len {
        let e = if erange {
            let n = eoff.as_ref().expect("an offset");
            let k = &ocols[0];
            match f.end {
                FrameBound::Preceding(_) => {
                    while eptr < len && !range_test(Op::Gt, key(eptr), n, key(i), k) {
                        eptr += 1;
                    }
                }
                _ => {
                    while eptr < len && range_test(Op::Ge, key(i), n, key(eptr), k) {
                        eptr += 1;
                    }
                }
            }
            eptr as i64 - 1
        } else {
            at(&f.end, &eoff, i, false)
        };
        let s = if srange {
            let n = soff.as_ref().expect("an offset");
            let k = &ocols[0];
            // The start never passes the end's cursor when both are PRECEDING or both FOLLOWING.
            let lim = if same_kind && erange { eptr } else { len };
            match f.start {
                FrameBound::Preceding(_) => {
                    while sptr < lim && !range_test(Op::Ge, key(sptr), n, key(i), k) {
                        sptr += 1;
                    }
                }
                _ => {
                    while sptr < lim && !range_test(Op::Le, key(i), n, key(sptr), k) {
                        sptr += 1;
                    }
                }
            }
            sptr as i64
        } else {
            at(&f.start, &soff, i, true)
        };
        out.push(if s > e || s >= len as i64 || e < 0 { None } else { Some((s.max(0) as usize, (e as usize).min(len - 1))) });
    }
    Ok(out)
}
