//! Planning and running a SELECT: names resolved, joins as nested loops with each condition
//! checked at the first loop where it can be, rowid and index seeks where a condition allows,
//! then grouping, DISTINCT, compounds, ORDER BY and LIMIT.
//!
//! Rows are pushed to the caller as they are made: `LIMIT 50` without ORDER BY reads about 50
//! rows. Sorting, grouping and DISTINCT hold their rows in memory for now; spilling to disk is
//! still to come (see HANDOFF.md).

use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::cmp::Ordering;
use std::collections::HashSet;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use super::ast::*;
use super::convert::{apply_affinity, cast, compare, numeric, to_int, to_text, truth, Coll};
use super::func::{self, AggState};
use crate::database::Database;
use crate::error::{Error, Result};
use crate::file::btree::Scan;
use crate::file::record;
use crate::schema::{affinity_of, Affinity, Table};
use crate::value::Value;

/// What a query gives: its columns' names and its rows.
#[derive(Clone, Debug, PartialEq)]
pub struct QueryResult {
    pub columns: Vec<String>,
    pub rows: Vec<Vec<Value>>,
}

/// Whether a column's table qualifier names this source: its alias or its table's name, and
/// with `schema.table` its table in that database too (SQLite's lookupName).
fn names_src(db: &Database, q: &str, src: &SrcInfo) -> bool {
    match split_qualified(q) {
        Some((schema, table)) => table.eq_ignore_ascii_case(&src.name) && src.db.is_some() && db.slot_named(schema) == src.db,
        None => q.eq_ignore_ascii_case(&src.name),
    }
}

fn sql_err(s: impl Into<String>) -> Error {
    Error::Sql(s.into())
}

// ---------------------------------------------------------------- comparisons

/// How two values are compared: the affinity applied to each side first, and the collation.
#[derive(Clone, Copy, Debug)]
struct Cmp {
    l: Option<Affinity>,
    r: Option<Affinity>,
    coll: Coll,
}

fn numeric_aff(a: Option<Affinity>) -> bool {
    matches!(a, Some(Affinity::Integer | Affinity::Real | Affinity::Numeric))
}

/// SQLite's rules for comparing (sqlite.org/datatype3.html, 4.2).
fn cmp_for(la: Option<Affinity>, ra: Option<Affinity>, coll: Coll) -> Cmp {
    let (mut l, mut r) = (None, None);
    if numeric_aff(la) && !numeric_aff(ra) {
        r = Some(Affinity::Numeric);
    } else if numeric_aff(ra) && !numeric_aff(la) {
        l = Some(Affinity::Numeric);
    } else if la == Some(Affinity::Text) && ra.is_none() {
        r = Some(Affinity::Text);
    } else if ra == Some(Affinity::Text) && la.is_none() {
        l = Some(Affinity::Text);
    }
    Cmp { l, r, coll }
}

fn conv(v: Value, a: Option<Affinity>) -> Value {
    match a {
        Some(a) => apply_affinity(v, a),
        None => v,
    }
}

/// Values compared column by column, each with its collation: keys for DISTINCT, GROUP BY,
/// UNION and sorting.
#[derive(Clone, Debug)]
struct Key {
    vals: Vec<Value>,
    colls: Rc<Vec<Coll>>,
}

impl Ord for Key {
    fn cmp(&self, o: &Key) -> Ordering {
        for (i, (a, b)) in self.vals.iter().zip(&o.vals).enumerate() {
            let c = compare(a, b, self.colls.get(i).copied().unwrap_or(Coll::Binary));
            if c != Ordering::Equal {
                return c;
            }
        }
        self.vals.len().cmp(&o.vals.len())
    }
}

impl PartialOrd for Key {
    fn partial_cmp(&self, o: &Key) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}

impl PartialEq for Key {
    fn eq(&self, o: &Key) -> bool {
        self.cmp(o) == Ordering::Equal
    }
}

impl Eq for Key {}

// ---------------------------------------------------------------- plans

#[derive(Clone)]
enum CE {
    Lit(Value),
    /// RAISE(...) in a trigger: fails with what the trigger's caller looks for.
    Raise(RaiseKind, Option<Box<CE>>),
    Param(usize),
    Col { depth: usize, idx: usize },
    Agg(usize),
    Unary(UnOp, Box<CE>),
    Bin(BinOp, Box<CE>, Box<CE>, Cmp),
    Is(Box<CE>, Box<CE>, bool, Cmp),
    Between(Box<CE>, Box<CE>, Box<CE>, bool, Cmp, Cmp),
    InList(Box<CE>, Vec<(CE, Cmp)>, bool),
    /// The last field keeps an uncorrelated subquery's result, with the run that made it: a kept
    /// plan is run again later, when that result may no longer hold.
    InSub(Box<CE>, Rc<SelPlan>, bool, Cmp, RefCell<Option<(u64, Rc<Vec<Value>>)>>),
    /// `(a, b) [NOT] IN (SELECT x, y ...)`: each part compared with its column.
    InRow(Vec<CE>, Rc<SelPlan>, bool, Vec<Cmp>, RefCell<Option<(u64, Rc<Vec<Vec<Value>>>)>>),
    Like { e: Box<CE>, pat: Box<CE>, esc: Option<Box<CE>>, not: bool, glob: bool },
    Case { base: Option<Box<CE>>, whens: Vec<(CE, CE, Cmp)>, otherwise: Option<Box<CE>> },
    Cast(Box<CE>, String),
    Func(String, Vec<CE>),
    Exists(Rc<SelPlan>, RefCell<Option<(u64, bool)>>),
    Scalar(Rc<SelPlan>, RefCell<Option<(u64, Value)>>),
}

struct AggSpec {
    name: String,
    args: Vec<CE>,
    distinct: bool,
    coll: Coll,
    /// The aggregate's own ORDER BY: each row's keys, and how they sort. Its rows are kept per
    /// group and given to it sorted when the group ends (SQLite's iOBTab, ties in the order
    /// they came, its OP_Sequence).
    order: Vec<CE>,
    order_spec: Vec<SortSpec>,
    /// DISTINCT on one argument ordered by itself (bOBUnique): equal rows are one, the last kept
    /// (an ephemeral index's insert replaces an equal key), instead of the first.
    ob_unique: bool,
    /// FILTER (WHERE ...): a row is given to the aggregate only when this is true.
    filter: Option<CE>,
}

/// A recursive CTE's queue: the row the recursive part reads.
type QueueRef = Rc<RefCell<Rc<Vec<Vec<Value>>>>>;

#[derive(Clone)]
enum Src {
    Table(Rc<Table>),
    Sub(Rc<SelPlan>),
    /// A recursive CTE, made when the query runs (`Runner::recursive`).
    Rec(Rc<RecPlan>),
    /// Inside a recursive CTE's recursive part: the CTE itself, which is the one row taken off
    /// the queue.
    Queue(Rc<RefCell<Rc<Vec<Vec<Value>>>>>),
    /// A table-valued function (json_each, json_tree): its rows made from its arguments each
    /// time its level is reached, since they may read the tables before it.
    Tvf(String, Vec<CE>),
    /// A window stage (window.rs): its input's rows, with each window's value added.
    Win(Rc<SelPlan>, Rc<Vec<super::window::Bound>>),
}

/// `WITH RECURSIVE name AS (initial UNION [ALL] recursive ...)` (lang_with.html): the initial
/// part's rows go into a queue; each row taken off it is a row of the result, and the recursive
/// parts run with the CTE standing for that one row, their rows joining the queue (with UNION,
/// only rows not seen before). The CTE's LIMIT ends it; OFFSET skips rows of the result but not
/// their recursion.
struct RecPlan {
    init: Rc<SelPlan>,
    steps: Vec<Rc<SelPlan>>,
    union_all: bool,
    queue: Rc<RefCell<Rc<Vec<Vec<Value>>>>>,
    colls: Rc<Vec<Coll>>,
    limit: Option<CE>,
    offset: Option<CE>,
}

#[derive(Clone)]
enum Access {
    Scan,
    Rowid { eq: Option<CE>, lo: Option<CE>, hi: Option<CE> },
    /// `rowid IN (list)`: each value looked up, in order, once.
    RowidIn(Vec<CE>),
    /// `=` on the index's leading columns, then optionally a range on the next one.
    Index {
        root: u32,
        colls: Vec<Coll>,
        descs: Vec<bool>,
        eq: Vec<(CE, Option<Affinity>)>,
        /// Lower and upper bounds on the next column, with whether each is strict.
        lo: Option<(CE, Option<Affinity>, bool)>,
        hi: Option<(CE, Option<Affinity>, bool)>,
        /// The table column of each value in an entry (before the rowid).
        cols: Vec<usize>,
        /// The entry holds every column the query reads: no visit to the table.
        covering: bool,
        /// The bounds are a LIKE's or GLOB's prefix (`lo` <= column < `hi`, text): the range is
        /// read again with them as BLOBs, which sort after all text and can match too
        /// (SQLite's iLikeRepCntr). The LIKE itself is still checked on each row.
        like: bool,
    },
}

#[derive(Clone)]
struct Level {
    src: Src,
    offset: usize,
    width: usize,
    left: bool,
    /// The right side of a RIGHT or FULL JOIN: the rows that matched (their rowid, or their
    /// place in a subquery's rows), so that afterwards the others can be given with NULLs.
    seen: Option<Rc<RefCell<HashSet<i64>>>>,
    /// That afterwards: the rows to leave out (those that matched).
    skip: Option<Rc<RefCell<HashSet<i64>>>>,
    on: Vec<CE>,
    filters: Vec<CE>,
    access: Access,
    /// For each stored value of the table, whether the query reads it (None: all).
    wanted: Option<Vec<bool>>,
    /// The REAL columns, whose integer-stored values read as reals.
    real_cols: Vec<usize>,
    /// VIRTUAL generated columns: each one's slot, expression and affinity, worked out from the
    /// row once its stored values are in.
    gen: Vec<(usize, CE, Option<Affinity>)>,
}

struct CorePlan {
    values: Option<Vec<Vec<CE>>>,
    levels: Vec<Level>,
    /// For each RIGHT or FULL JOIN, its level and the level that gives its unmatched rows: a
    /// whole scan, the rows that matched left out, the left side all NULL, and the WHERE of the
    /// levels up to it checked (its ON not: those rows matched nothing).
    right: Vec<(usize, Level)>,
    width: usize,
    pre: Vec<CE>,
    result: Vec<CE>,
    distinct: bool,
    result_colls: Rc<Vec<Coll>>,
    group: Vec<CE>,
    group_colls: Rc<Vec<Coll>>,
    having: Option<CE>,
    aggs: Vec<AggSpec>,
    is_agg: bool,
    minmax: Option<usize>,
    /// Whether results read columns of a group's row (bare columns), so it must be kept.
    needs_rep: bool,
    order: Vec<CE>,
    /// Reusable `(row, vbuf)` buffers for `run_core_ref` so repeated executions allocate nothing.
    scratch: RefCell<(Vec<Value>, Vec<Value>)>,
}

#[derive(Clone, Copy)]
struct SortSpec {
    desc: bool,
    nulls_first: bool,
    coll: Coll,
}

pub(crate) struct SelPlan {
    cores: Vec<(Option<Compound>, CorePlan)>,
    names: Vec<String>,
    /// Each column's affinity as a subquery in FROM sees it (sqlite3SubqueryColumnTypes: the
    /// first arm that has one, BLOB when another arm may give the other kind of value).
    affs: Vec<Option<Affinity>>,
    /// The last arm's affinities, which a scalar or IN subquery has (sqlite3ExprAffinity of
    /// TK_SELECT reads the compound's last SELECT).
    last_affs: Vec<Option<Affinity>>,
    last_colls: Vec<Option<Coll>>,
    /// The first arm's collations (a subquery's columns have them).
    colls: Vec<Option<Coll>>,
    /// The collation a compound compares rows and sorts by: the first arm's that has one
    /// (multiSelectCollSeq).
    ccolls: Rc<Vec<Coll>>,
    sort: Vec<SortSpec>,
    /// For a compound, the result column each sort key is.
    sort_cols: Vec<usize>,
    limit: Option<CE>,
    offset: Option<CE>,
    correlated: bool,
    check_vm: RefCell<Option<FlatCheckVm>>,
}

impl SelPlan {
    /// The result's columns: names, and each one's affinity when it is a table's column.
    pub(crate) fn columns(&self) -> Vec<(String, Option<Affinity>)> {
        self.names.iter().cloned().zip(self.affs.iter().copied().chain(std::iter::repeat(None))).collect()
    }
}

// ---------------------------------------------------------------- scopes

#[derive(Clone)]
struct ColInfo {
    name: String,
    aff: Option<Affinity>,
    coll: Option<Coll>,
    /// Hidden from `*` and unqualified names: the right side of USING / NATURAL.
    hidden: bool,
}

struct SrcInfo {
    name: String,
    cols: Vec<ColInfo>,
    offset: usize,
    rowid: bool,
    /// The INTEGER PRIMARY KEY column, which `rowid` is.
    alias: Option<usize>,
    /// Its join's USING (or NATURAL) columns, and whether the join is RIGHT (or FULL) and LEFT
    /// (or FULL): a USING column named alone is the right table's after a RIGHT JOIN and
    /// coalesce() of both after a FULL JOIN (SQLite's lookupName).
    using: Vec<String>,
    /// The database of its table (`Table::db`); None for a subquery, a view or a CTE. A column
    /// named `schema.table.column` must be of a table in that database.
    db: Option<u8>,
    /// INDEXED BY (Some(name)) or NOT INDEXED (Some("")): the indexes the planner may use.
    hint: Option<String>,
    jright: bool,
    jleft: bool,
}

struct Scope<'p> {
    srcs: Vec<SrcInfo>,
    parent: Option<&'p Scope<'p>>,
    outer_used: Cell<bool>,
}

struct Typed {
    e: CE,
    aff: Option<Affinity>,
    /// The collation, and whether it was written with COLLATE.
    coll: Option<(Coll, bool)>,
    /// The column's name, for a plain column reference.
    name: Option<String>,
}

fn typed(e: CE) -> Typed {
    Typed { e, aff: None, coll: None, name: None }
}

/// Where an expression is compiled: its scope, whether aggregates may appear (and where they
/// go), and the result aliases it may use.
struct Cx<'a, 's> {
    scope: &'a Scope<'s>,
    aggs: Option<&'a RefCell<Vec<AggSpec>>>,
    aliases: &'a [(String, Expr)],
    /// Aliases being expanded, so `SELECT a AS a` doesn't loop.
    expanding: &'a RefCell<Vec<String>>,
}

pub(crate) fn is_rowid_name_pub(n: &str) -> bool {
    is_rowid_name(n)
}

fn is_rowid_name(n: &str) -> bool {
    n.eq_ignore_ascii_case("rowid") || n.eq_ignore_ascii_case("oid") || n.eq_ignore_ascii_case("_rowid_")
}

fn coll_of(name: &Option<String>) -> Result<Option<Coll>> {
    match name {
        None => Ok(None),
        Some(n) => Coll::from_name(n).map(Some).ok_or_else(|| sql_err(format!("no such collation sequence: {n}"))),
    }
}

fn has_agg(e: &Expr) -> bool {
    match e {
        Expr::Func { name, args, star, .. } => func::is_aggregate(name, args.len(), *star) || args.iter().any(has_agg),
        Expr::Unary(_, a) | Expr::Cast(a, _) | Expr::Collate(a, _) => has_agg(a),
        Expr::Bin(_, a, b) | Expr::Is { l: a, r: b, .. } => has_agg(a) || has_agg(b),
        Expr::Between { e, lo, hi, .. } => has_agg(e) || has_agg(lo) || has_agg(hi),
        Expr::InList { e, list, .. } => has_agg(e) || list.iter().any(has_agg),
        Expr::InSelect { e, .. } => has_agg(e),
        Expr::Like { e, pat, esc, .. } => has_agg(e) || has_agg(pat) || esc.as_ref().is_some_and(|x| has_agg(x)),
        Expr::Case { base, whens, otherwise } => base.as_ref().is_some_and(|x| has_agg(x)) || whens.iter().any(|(a, b)| has_agg(a) || has_agg(b)) || otherwise.as_ref().is_some_and(|x| has_agg(x)),
        _ => false,
    }
}

fn split_and(e: Expr, out: &mut Vec<Expr>) {
    match e {
        Expr::Bin(BinOp::And, a, b) => {
            split_and(*a, out);
            split_and(*b, out);
        }
        e => out.push(e),
    }
}

/// The highest join level an expression reads from in its own query (`last` if it holds a
/// correlated subquery, None if it reads none).
fn max_level(e: &CE, level_of: &dyn Fn(usize) -> usize, last: usize) -> Option<usize> {
    let mut m: Option<usize> = None;
    fn go(e: &CE, level_of: &dyn Fn(usize) -> usize, last: usize, m: &mut Option<usize>) {
        let mut put = |l: usize| *m = Some(m.map_or(l, |x: usize| x.max(l)));
        match e {
            CE::Col { depth: 0, idx } => put(level_of(*idx)),
            CE::InSub(a, p, ..) => {
                if p.correlated {
                    put(last);
                }
                go(a, level_of, last, m);
            }
            CE::InRow(parts, p, ..) => {
                if p.correlated {
                    put(last);
                }
                for a in parts {
                    go(a, level_of, last, m);
                }
            }
            CE::Exists(p, _) | CE::Scalar(p, _) => {
                if p.correlated {
                    put(last);
                }
            }
            CE::Unary(_, a) | CE::Cast(a, _) => go(a, level_of, last, m),
            CE::Bin(_, a, b, _) | CE::Is(a, b, ..) => {
                go(a, level_of, last, m);
                go(b, level_of, last, m);
            }
            CE::Between(a, b, c, ..) => {
                go(a, level_of, last, m);
                go(b, level_of, last, m);
                go(c, level_of, last, m);
            }
            CE::InList(a, list, _) => {
                go(a, level_of, last, m);
                for (x, _) in list {
                    go(x, level_of, last, m);
                }
            }
            CE::Like { e, pat, esc, .. } => {
                go(e, level_of, last, m);
                go(pat, level_of, last, m);
                if let Some(x) = esc {
                    go(x, level_of, last, m);
                }
            }
            CE::Case { base, whens, otherwise } => {
                if let Some(b) = base {
                    go(b, level_of, last, m);
                }
                for (a, b, _) in whens {
                    go(a, level_of, last, m);
                    go(b, level_of, last, m);
                }
                if let Some(o) = otherwise {
                    go(o, level_of, last, m);
                }
            }
            CE::Func(_, args) => {
                for a in args {
                    go(a, level_of, last, m);
                }
            }
            _ => {}
        }
    }
    go(e, level_of, last, &mut m);
    m
}

/// Whether a core's FROM names `table` (a recursive CTE's recursive part does).
fn reads_table(c: &Core, table: &str) -> bool {
    let Core::Select { from: Some(f), .. } = c else { return false };
    let is = |s: &Source| matches!(s, Source::Table { name, .. } if name.eq_ignore_ascii_case(table));
    is(&f.first) || f.joins.iter().any(|j| is(&j.src))
}

// ---------------------------------------------------------------- compiling

pub(crate) struct Compiler<'d> {
    db: &'d Database,
    /// Compiling a view of main or of an attached file: its names are that database's alone
    /// (SQLite's DbFixer gives each FROM item of a view not TEMP its own schema).
    fixed: Option<u8>,
    ctes: Vec<Rc<Cte>>,
    /// For each of `ctes`, where its WITH's names end: a CTE sees all the names of its own WITH
    /// (later ones too) and those of the WITHs around it.
    cte_ends: Vec<usize>,
    /// The CTEs being compiled, one inside another: met again, a circular reference.
    busy: Vec<Rc<Cte>>,
    /// Recursive CTEs being compiled: their name, their queue and their columns.
    rec: Vec<(String, QueueRef, Vec<ColInfo>, usize)>,
    depth: usize,
    /// The collations of the single core's ORDER BY keys, handed from `core` to `select`.
    order_colls: Vec<Coll>,
    /// Each result column's affinity, data type (sqlite3ExprDataType) and whether it is a
    /// CAST, handed from `core` to `select` for a compound's affinities.
    arm_types: Vec<(Option<Affinity>, u8, bool)>,
    /// A compound's ORDER BY terms not yet matched to a result column (None: matched, or a
    /// number), handed to `core` for one arm; `cmp_found` hands back the columns it matched.
    cmp_terms: Vec<Option<Expr>>,
    cmp_found: Vec<Option<usize>>,
}

impl<'d> Compiler<'d> {
    pub(crate) fn new(db: &'d Database) -> Compiler<'d> {
        Compiler { db, fixed: db.fixed_names.get(), ctes: Vec::new(), cte_ends: Vec::new(), busy: Vec::new(), rec: Vec::new(), depth: 0, order_colls: Vec::new(), arm_types: Vec::new(), cmp_terms: Vec::new(), cmp_found: Vec::new() }
    }

    /// One arm's core compiled, with the compound's ORDER BY terms still unmatched matched
    /// against its results (resolveCompoundOrderBy's step for this arm).
    fn arm(&mut self, c: &Core, parent: Option<&Scope>, order: &[OrderTerm], found: &mut [Option<usize>]) -> Result<(CorePlan, Vec<String>, Vec<Option<Affinity>>, Vec<Option<Coll>>, bool)> {
        self.cmp_terms = order
            .iter()
            .zip(found.iter())
            .map(|(t, f)| {
                let e = match &t.e {
                    Expr::Collate(inner, _) => &**inner,
                    e => e,
                };
                (f.is_none() && !matches!(e, Expr::Lit(Value::Integer(_)))).then(|| e.clone())
            })
            .collect();
        self.cmp_found = vec![None; order.len()];
        let r = self.core(c, parent, &[]);
        self.cmp_terms.clear();
        for (f, g) in found.iter_mut().zip(std::mem::take(&mut self.cmp_found)) {
            if f.is_none() {
                *f = g;
            }
        }
        r
    }

    /// `e` with each column it names written as the place it resolves to in `cx` ("#depth.idx"),
    /// so two expressions naming one column by different spellings compare equal
    /// (sqlite3ExprCompare after resolving).
    fn canonical(&self, e: &Expr, cx: &Cx) -> String {
        let m = super::dml::map_expr(e, &|x| match x {
            Expr::Col { table, name, .. } => match self.resolve(table.as_deref(), name, cx) {
                Ok(Res::Found(Typed { e: CE::Col { depth, idx }, .. })) => Some(Expr::Col { table: None, name: format!("#{depth}.{idx}"), dq: false }),
                _ => None,
            },
            _ => None,
        });
        format!("{m:?}")
    }

    /// A compiler that sees `with` around everything it compiles: the WITH written before an
    /// INSERT, whose SELECT may have a WITH of its own inside it.
    fn with_outer(db: &'d Database, with: &[Cte]) -> Compiler<'d> {
        let mut c = Compiler::new(db);
        for cte in with {
            c.ctes.push(Rc::new(cte.clone()));
            c.cte_ends.push(with.len());
        }
        c
    }

    fn select(&mut self, s: &Select, parent: Option<&Scope>) -> Result<Rc<SelPlan>> {
        if let Some(r) = super::window::rewrite(s)? {
            return match self.select(&r, parent) {
                // A window function's alias read in WHERE, GROUP BY or HAVING (resolve.c's
                // resolveAlias): the rewrite leaves it out of the rows those clauses read.
                Err(Error::Sql(m)) if m.strip_prefix("no such column: ").is_some_and(|n| super::window::is_window_alias(s, n)) => {
                    Err(sql_err(format!("misuse of aliased window function {}", &m["no such column: ".len()..])))
                }
                r => r,
            };
        }
        self.depth += 1;
        if self.depth > 64 {
            return Err(sql_err("the statement nests too deeply"));
        }
        let pushed = s.with.len();
        let end = self.ctes.len() + pushed;
        for c in &s.with {
            self.ctes.push(Rc::new(c.clone()));
            self.cte_ends.push(end);
        }
        let r = self.select_inner(s, parent);
        self.ctes.truncate(self.ctes.len() - pushed);
        self.cte_ends.truncate(self.ctes.len());
        self.depth -= 1;
        r
    }

    fn select_inner(&mut self, s: &Select, parent: Option<&Scope>) -> Result<Rc<SelPlan>> {
        let single = s.rest.is_empty();
        let mut correlated = false;
        let mut cores = Vec::new();
        let mut found: Vec<Option<usize>> = vec![None; s.order.len()];
        let (first, names, mut affs, colls, used) = if single { self.core(&s.first, parent, &s.order)? } else { self.arm(&s.first, parent, &s.order, &mut found)? };
        let mut arms = vec![std::mem::take(&mut self.arm_types)];
        let mut arm_colls = vec![colls.clone()];
        correlated |= used;
        cores.push((None, first));
        for (op, c) in &s.rest {
            let (plan, n, _, c_colls, used) = self.arm(c, parent, &s.order, &mut found)?;
            arms.push(std::mem::take(&mut self.arm_types));
            arm_colls.push(c_colls);
            if n.len() != names.len() {
                let what = match op {
                    Compound::UnionAll => "UNION ALL",
                    Compound::Union => "UNION",
                    Compound::Intersect => "INTERSECT",
                    Compound::Except => "EXCEPT",
                };
                return Err(sql_err(format!("SELECTs to the left and right of {what} do not have the same number of result columns")));
            }
            correlated |= used;
            cores.push((Some(*op), plan));
        }
        let last_affs = arms.last().map(|a| a.iter().map(|t| t.0).collect()).unwrap_or_else(|| affs.clone());
        let last_colls = arm_colls.last().cloned().unwrap_or_else(|| colls.clone());
        if arms.len() > 1 {
            affs = (0..names.len()).map(|i| compound_affinity(&arms, i)).collect();
        }
        let ccolls: Rc<Vec<Coll>> = Rc::new((0..names.len()).map(|i| arm_colls.iter().find_map(|c| c.get(i).copied().flatten()).unwrap_or(Coll::Binary)).collect());
        let mut sort = Vec::new();
        let mut sort_cols = Vec::new();
        for (oi, t) in s.order.iter().enumerate() {
            let coll = match &t.e {
                Expr::Collate(_, c) => coll_of(&Some(c.clone()))?.unwrap_or(Coll::Binary),
                _ => Coll::Binary,
            };
            if !single {
                // In a compound, ORDER BY names a result column: by number, or by an alias or
                // an expression of the first arm that has it (`arm`).
                let nomatch = || sql_err(format!("{} ORDER BY term does not match any column in the result set", ordinal(oi + 1)));
                let inner = match &t.e {
                    Expr::Collate(inner, _) => &**inner,
                    e => e,
                };
                let idx = match inner {
                    Expr::Lit(Value::Integer(k)) if *k >= 1 && (*k as usize) <= names.len() => *k as usize - 1,
                    Expr::Lit(Value::Integer(_)) => return Err(sql_err(format!("{} ORDER BY term out of range - should be between 1 and {}", ordinal(oi + 1), names.len()))),
                    _ => found[oi].ok_or_else(nomatch)?,
                };
                sort_cols.push(idx);
                let coll = if matches!(t.e, Expr::Collate(..)) { coll } else { ccolls[idx] };
                sort.push(SortSpec { desc: t.desc, nulls_first: t.nulls_first.unwrap_or(!t.desc), coll });
            } else {
                sort.push(SortSpec { desc: t.desc, nulls_first: t.nulls_first.unwrap_or(!t.desc), coll });
            }
        }
        // Single core: each sort key's collation is the expression's, unless written.
        if single {
            let order_colls = std::mem::take(&mut self.order_colls);
            for (spec, c) in sort.iter_mut().zip(order_colls) {
                spec.coll = c;
            }
        }
        // LIMIT and OFFSET see no columns, an outer query's neither (SQLite resolves them with
        // an empty name context).
        let _ = parent;
        let empty = Scope { srcs: Vec::new(), parent: None, outer_used: Cell::new(false) };
        let no_aliases: Vec<(String, Expr)> = Vec::new();
        let expanding = RefCell::new(Vec::new());
        let cx = Cx { scope: &empty, aggs: None, aliases: &no_aliases, expanding: &expanding };
        let limit = match &s.limit {
            Some(e) => Some(self.expr(e, &cx)?.e),
            None => None,
        };
        let offset = match &s.offset {
            Some(e) => Some(self.expr(e, &cx)?.e),
            None => None,
        };
        correlated |= empty.outer_used.get();
        Ok(Rc::new(SelPlan { cores, names, affs, last_affs, last_colls, colls, ccolls, sort, sort_cols, limit, offset, correlated, check_vm: RefCell::new(None) }))
    }

    /// A recursive CTE: its initial part (the parts before the first that reads the CTE) and
    /// its recursive parts, compiled with the CTE's name standing for the queue's row.
    fn recursive_cte(&mut self, cte: &Cte) -> Result<(Rc<RecPlan>, Vec<ColInfo>)> {
        let s = &cte.sel;
        if reads_table(&s.first, &cte.name) {
            return Err(sql_err(format!("circular reference: {}", cte.name)));
        }
        if !s.order.is_empty() {
            return Err(Error::Unsupported("ORDER BY in a recursive CTE (a later stage)".into()));
        }
        let k = s.rest.iter().position(|(_, c)| reads_table(c, &cte.name)).expect("a recursive part");
        let union_all = match s.rest[k].0 {
            Compound::UnionAll => true,
            Compound::Union => false,
            _ => return Err(sql_err(format!("recursive reference in a subquery: {}", cte.name))),
        };
        // As SQLite's withExpand and generateWithRecursiveQuery check the recursive parts: one
        // reference to the CTE in each FROM, and no aggregate.
        for (_, core) in &s.rest[k..] {
            let Core::Select { from: Some(f), .. } = core else { continue };
            let is = |src: &Source| matches!(src, Source::Table { name, .. } if name.eq_ignore_ascii_case(&cte.name));
            if is(&f.first) as usize + f.joins.iter().filter(|j| is(&j.src)).count() > 1 {
                return Err(sql_err(format!("multiple references to recursive table: {}", cte.name)));
            }
        }
        for (_, core) in &s.rest[k..] {
            let Core::Select { cols, group, having, .. } = core else { continue };
            if !group.is_empty() || having.as_ref().is_some_and(has_agg) || cols.iter().any(|c| matches!(c, ResultCol::Expr(e, ..) if has_agg(e))) {
                return Err(sql_err("recursive aggregate queries not supported"));
            }
        }
        let init_sel = Select { with: s.with.clone(), first: s.first.clone(), rest: s.rest[..k].to_vec(), order: Vec::new(), limit: None, offset: None };
        let init = self.select(&init_sel, None)?;
        if !cte.columns.is_empty() && cte.columns.len() != init.names.len() {
            return Err(sql_err(format!("table {} has {} values for {} columns", cte.name, init.names.len(), cte.columns.len())));
        }
        let cols: Vec<ColInfo> = (0..init.names.len())
            .map(|i| ColInfo { name: cte.columns.get(i).cloned().unwrap_or_else(|| init.names[i].clone()), aff: init.affs[i], coll: init.colls[i], hidden: false })
            .collect();
        let queue = Rc::new(RefCell::new(Rc::new(Vec::new())));
        self.rec.push((cte.name.clone(), queue.clone(), cols.clone(), self.depth));
        let mut steps = Vec::new();
        let mut r = Ok(());
        for (_, core) in &s.rest[k..] {
            let one = Select { with: s.with.clone(), first: core.clone(), rest: Vec::new(), order: Vec::new(), limit: None, offset: None };
            match self.select(&one, None) {
                Ok(p) if p.names.len() != cols.len() => {
                    r = Err(sql_err("SELECTs to the left and right of UNION do not have the same number of result columns"));
                    break;
                }
                Ok(p) => steps.push(p),
                Err(e) => {
                    r = Err(e);
                    break;
                }
            }
        }
        self.rec.pop();
        r?;
        let empty = Scope { srcs: Vec::new(), parent: None, outer_used: Cell::new(false) };
        let no_aliases: Vec<(String, Expr)> = Vec::new();
        let expanding = RefCell::new(Vec::new());
        let cx = Cx { scope: &empty, aggs: None, aliases: &no_aliases, expanding: &expanding };
        let limit = match &s.limit {
            Some(e) => Some(self.expr(e, &cx)?.e),
            None => None,
        };
        let offset = match &s.offset {
            Some(e) => Some(self.expr(e, &cx)?.e),
            None => None,
        };
        let colls = Rc::new(cols.iter().map(|c| c.coll.unwrap_or(Coll::Binary)).collect());
        Ok((Rc::new(RecPlan { init, steps, union_all, queue, colls, limit, offset }), cols))
    }

    /// A table's VIRTUAL generated columns, compiled against its own columns only.
    fn virtual_columns(&mut self, src: &Src, info: &SrcInfo) -> Result<Vec<(usize, CE, Option<Affinity>)>> {
        let Src::Table(t) = src else { return Ok(Vec::new()) };
        let mut out = Vec::new();
        for (i, c) in t.columns.iter().enumerate() {
            if c.generated != Some(crate::schema::Generated::Virtual) {
                continue;
            }
            let Some(text) = &c.generated_expr else { return Err(Error::Unsupported(format!("generated column {} of {}: its expression couldn't be read", c.name, t.name))) };
            let sel = match super::parser::parse(&format!("SELECT {text}"))? {
                Stmt::Select(s) => s,
                _ => return Err(sql_err("a generated column's expression")),
            };
            let Core::Select { cols, .. } = &sel.first else { return Err(sql_err("a generated column's expression")) };
            let Some(ResultCol::Expr(e, ..)) = cols.first() else { return Err(sql_err("a generated column's expression")) };
            let own = Scope { srcs: vec![SrcInfo { name: info.name.clone(), cols: info.cols.clone(), offset: info.offset, rowid: info.rowid, alias: info.alias, using: Vec::new(), db: info.db, jright: false, jleft: false, hint: None }], parent: None, outer_used: Cell::new(false) };
            let no_aliases: Vec<(String, Expr)> = Vec::new();
            let expanding = RefCell::new(Vec::new());
            let cx = Cx { scope: &own, aggs: None, aliases: &no_aliases, expanding: &expanding };
            out.push((info.offset + 1 + i, self.expr(e, &cx)?.e, Some(c.affinity)));
        }
        Ok(out)
    }

    /// A table, view or CTE by name, as a source.
    fn named_source(&mut self, name: &str, parent: Option<&Scope>) -> Result<(Src, Vec<ColInfo>, bool)> {
        if let Some((_, q, cols, d)) = self.rec.iter().rev().find(|(n, ..)| n.eq_ignore_ascii_case(name)) {
            // In the recursive part's own FROM only: anywhere deeper it is a second reference
            // (withExpand's zCteErr).
            if self.depth != d + 1 {
                return Err(sql_err(format!("multiple recursive references: {name}")));
            }
            return Ok((Src::Queue(q.clone()), cols.clone(), false));
        }
        if let Some(cte) = self.ctes.iter().rev().find(|c| c.name.eq_ignore_ascii_case(name)).cloned() {
            if self.busy.iter().any(|b| Rc::ptr_eq(b, &cte)) {
                return Err(sql_err(format!("circular reference: {}", cte.name)));
            }
            // A CTE sees its own WITH's names and the WITHs' around it, not those of WITHs
            // inside the query that names it.
            let pos = self.ctes.iter().rposition(|c| Rc::ptr_eq(c, &cte)).expect("found");
            let end = self.cte_ends[pos];
            let saved = self.ctes.split_off(end);
            let saved_ends = self.cte_ends.split_off(end);
            self.busy.push(cte.clone());
            let r = self.cte_source(&cte);
            self.busy.pop();
            self.ctes.extend(saved);
            self.cte_ends.extend(saved_ends);
            return r;
        }
        self.table_source(name, parent)
    }

    /// `schema.name` in FROM: a table, a view or the schema table of that database only, never a
    /// CTE (SQLite's sqlite3LocateTableItem with zDatabase).
    fn qualified_source(&mut self, schema: &str, name: &str) -> Result<(Src, Vec<ColInfo>, bool)> {
        let missing = || sql_err(format!("no such table: {schema}.{name}"));
        let k = self.db.slot_named(schema).ok_or_else(missing)?;
        let lower = name.to_ascii_lowercase();
        let schema_table = matches!(lower.as_str(), "sqlite_schema" | "sqlite_master") || (k == 1 && matches!(lower.as_str(), "sqlite_temp_schema" | "sqlite_temp_master"));
        if schema_table {
            let mut t = crate::schema::table(name.to_string(), 1, "CREATE TABLE sqlite_schema(type text, name text, tbl_name text, rootpage int, sql text)".into());
            t.temp = k == 1;
            t.db = k;
            let cols = t.columns.iter().map(|c| ColInfo { name: c.name.clone(), aff: Some(c.affinity), coll: None, hidden: false }).collect();
            return Ok((Src::Table(Rc::new(t)), cols, true));
        }
        if let Some(t) = self.db.table_in(k, name) {
            if let Some(why) = &t.unsupported {
                return Err(Error::Unsupported(format!("table {}: {why}", t.name)));
            }
            let cols = t.columns.iter().map(|c| Ok(ColInfo { name: c.name.clone(), aff: Some(c.affinity), coll: coll_of(&c.collation)?, hidden: false })).collect::<Result<Vec<_>>>()?;
            let rowid = !t.without_rowid;
            return Ok((Src::Table(t), cols, rowid));
        }
        let view = match k {
            1 => self.db.temp().and_then(|t| t.schema().views.iter().find(|v| v.name.eq_ignore_ascii_case(name)).cloned()),
            _ => self.db.schema_of(k).and_then(|s| s.views.iter().find(|v| v.name.eq_ignore_ascii_case(name)).cloned()),
        };
        if let Some(v) = view {
            return self.view_source(k, &v);
        }
        Err(missing())
    }

    /// A view of the database in slot `k`, compiled as a subquery: it sees no WITH of the query
    /// that reads it, and a view not TEMP sees only its own database's names.
    fn view_source(&mut self, k: u8, v: &crate::schema::View) -> Result<(Src, Vec<ColInfo>, bool)> {
        let (vcols, sel) = super::parser::parse_view(&v.sql)?;
        // SQLite: WITH t AS (...) SELECT * FROM v reads the table t in v.
        let ctes = std::mem::take(&mut self.ctes);
        let ends = std::mem::take(&mut self.cte_ends);
        let rec = std::mem::take(&mut self.rec);
        let fixed = std::mem::replace(&mut self.fixed, (k != 1).then_some(k));
        let plan = self.select(&sel, None);
        self.fixed = fixed;
        self.ctes = ctes;
        self.cte_ends = ends;
        self.rec = rec;
        let plan = plan?;
        if !vcols.is_empty() && vcols.len() != plan.names.len() {
            return Err(sql_err(format!("expected {} columns for '{}' but got {}", vcols.len(), v.name, plan.names.len())));
        }
        let cols = (0..plan.names.len())
            .map(|i| ColInfo { name: vcols.get(i).cloned().unwrap_or_else(|| plan.names[i].clone()), aff: plan.affs[i], coll: plan.colls[i], hidden: false })
            .collect();
        Ok((Src::Sub(plan), cols, false))
    }

    /// A CTE as a source (named_source has set what it sees).
    fn cte_source(&mut self, cte: &Rc<Cte>) -> Result<(Src, Vec<ColInfo>, bool)> {
        // A CTE that reads itself is recursive with or without the RECURSIVE keyword (SQLite
        // takes it as optional).
        if reads_table(&cte.sel.first, &cte.name) || cte.sel.rest.iter().any(|(_, c)| reads_table(c, &cte.name)) {
            let (rp, cols) = self.recursive_cte(cte)?;
            return Ok((Src::Rec(rp), cols, false));
        }
        let plan = self.select(&cte.sel, None)?;
        if !cte.columns.is_empty() && cte.columns.len() != plan.names.len() {
            return Err(sql_err(format!("table {} has {} values for {} columns", cte.name, plan.names.len(), cte.columns.len())));
        }
        let cols = (0..plan.names.len())
            .map(|i| ColInfo { name: cte.columns.get(i).cloned().unwrap_or_else(|| plan.names[i].clone()), aff: plan.affs[i], coll: plan.colls[i], hidden: false })
            .collect();
        Ok((Src::Sub(plan), cols, false))
    }

    /// A table or view by name (no CTE), as a source.
    fn table_source(&mut self, name: &str, parent: Option<&Scope>) -> Result<(Src, Vec<ColInfo>, bool)> {
        // Inside a view of main or of an attached file: that database's alone ("no such table:
        // aux.x" when it has none), its pragma functions as anywhere.
        if let Some(k) = self.fixed {
            if !name.to_ascii_lowercase().starts_with("pragma_") {
                let schema = self.db.slot_name(k).unwrap_or_default();
                return self.qualified_source(&schema, name);
            }
        }
        // The databases in SQLite's order, each one's tables and views together: temp, main,
        // then the attached ones (a view of main before an attached file's table of its name).
        if self.db.has_attached() {
            let mut slots: Vec<u8> = Vec::with_capacity(12);
            if self.db.temp().is_some() {
                slots.push(1);
            }
            slots.push(0);
            slots.extend((2u8..).take(self.db.attached_dbs().len()));
            for k in slots {
                let s = if k == 1 { self.db.temp().map(|t| t.schema()) } else { self.db.schema_of(k) };
                let Some(s) = s else { continue };
                let found = s.tables.iter().any(|t| t.name.eq_ignore_ascii_case(name)) || s.views.iter().any(|v| v.name.eq_ignore_ascii_case(name));
                if found {
                    let schema = self.db.slot_name(k).unwrap_or_default();
                    return self.qualified_source(&schema, name);
                }
            }
        }
        if let Some(t) = self.db.table_rc(name) {
            if let Some(why) = &t.unsupported {
                return Err(Error::Unsupported(format!("table {}: {why}", t.name)));
            }
            let cols = t.columns.iter().map(|c| Ok(ColInfo { name: c.name.clone(), aff: Some(c.affinity), coll: coll_of(&c.collation)?, hidden: false })).collect::<Result<Vec<_>>>()?;
            let rowid = !t.without_rowid;
            return Ok((Src::Table(t), cols, rowid));
        }
        let _ = parent;
        let temp_view = self.db.temp().and_then(|t| t.schema().views.iter().find(|v| v.name.eq_ignore_ascii_case(name)).cloned());
        if let Some(v) = temp_view {
            return self.view_source(1, &v);
        }
        let main_view = self.db.schema().views.iter().find(|v| v.name.eq_ignore_ascii_case(name)).cloned();
        if let Some(v) = main_view {
            return self.view_source(0, &v);
        }
        // pragma_table_list and the like named with no arguments.
        if let Some(pcols) = name.to_ascii_lowercase().strip_prefix("pragma_").and_then(super::pragma::columns_of) {
            let mut cols: Vec<ColInfo> = pcols.iter().map(|c| ColInfo { name: c.to_string(), aff: None, coll: None, hidden: false }).collect();
            cols.push(ColInfo { name: "arg".into(), aff: None, coll: None, hidden: true });
            cols.push(ColInfo { name: "schema".into(), aff: None, coll: None, hidden: true });
            return Ok((Src::Tvf(name.to_ascii_lowercase(), Vec::new()), cols, false));
        }
        // sqlite_schema (sqlite_master): an ordinary table at page 1 with SQLite's columns, the
        // temporary database's for sqlite_temp_schema (sqlite_temp_master).
        let lower = name.to_ascii_lowercase();
        if matches!(lower.as_str(), "sqlite_schema" | "sqlite_master" | "sqlite_temp_schema" | "sqlite_temp_master") {
            let mut t = crate::schema::table(name.to_string(), 1, "CREATE TABLE sqlite_schema(type text, name text, tbl_name text, rootpage int, sql text)".into());
            t.temp = lower.contains("temp");
            let cols = t.columns.iter().map(|c| ColInfo { name: c.name.clone(), aff: Some(c.affinity), coll: None, hidden: false }).collect();
            return Ok((Src::Table(Rc::new(t)), cols, true));
        }
        Err(sql_err(format!("no such table: {name}")))
    }

    #[allow(clippy::type_complexity)]
    fn core(&mut self, c: &Core, parent: Option<&Scope>, order: &[OrderTerm]) -> Result<(CorePlan, Vec<String>, Vec<Option<Affinity>>, Vec<Option<Coll>>, bool)> {
        let ctes: Vec<String> = self.ctes.iter().map(|c| c.name.clone()).collect();
        if let Some(better) = super::joinorder::reorder(self.db, c, &|n| ctes.iter().any(|c| c.eq_ignore_ascii_case(n))) {
            return self.core(&better, parent, order);
        }
        let cmp_terms = std::mem::take(&mut self.cmp_terms);
        let no_aliases: Vec<(String, Expr)> = Vec::new();
        let expanding = RefCell::new(Vec::new());
        let (distinct, cols, from, filter, group, having) = match c {
            Core::Values(rows) => {
                // A VALUES as a query (not an INSERT's own row) is a result set.
                if rows.first().is_some_and(|r| r.len() > super::parser::MAX_COLUMN) {
                    return Err(sql_err("too many columns in result set"));
                }
                let scope = Scope { srcs: Vec::new(), parent, outer_used: Cell::new(false) };
                let cx = Cx { scope: &scope, aggs: None, aliases: &no_aliases, expanding: &expanding };
                let mut out = Vec::new();
                let mut affs = Vec::new();
                for (i, r) in rows.iter().enumerate() {
                    let mut row = Vec::new();
                    for e in r {
                        let t = self.expr(e, &cx)?;
                        if i == 0 {
                            affs.push(t.aff);
                        }
                        row.push(t.e);
                    }
                    out.push(row);
                }
                let n = rows.first().map_or(0, Vec::len);
                let names = (1..=n).map(|i| format!("column{i}")).collect();
                self.order_colls = order.iter().map(|_| Coll::Binary).collect();
                let plan = CorePlan {
                    values: Some(out),
                    levels: Vec::new(),
                    right: Vec::new(),
                    width: 0,
                    pre: Vec::new(),
                    result: Vec::new(),
                    distinct: false,
                    result_colls: Rc::new(vec![Coll::Binary; n]),
                    group: Vec::new(),
                    group_colls: Rc::new(Vec::new()),
                    having: None,
                    aggs: Vec::new(),
                    is_agg: false,
                    minmax: None,
                    needs_rep: false,
                    order: Vec::new(),
                    scratch: RefCell::new((Vec::new(), Vec::new())),
                };
                if !order.is_empty() {
                    return Err(Error::Unsupported("ORDER BY on VALUES alone".into()));
                }
                self.arm_types = plan.values.as_ref().and_then(|v| v.first()).map(|r| r.iter().zip(&affs).map(|(e, a)| (*a, data_type(e, *a), matches!(e, CE::Cast(..)))).collect()).unwrap_or_default();
                return Ok((plan, names, affs, vec![None; n], scope.outer_used.get()));
            }
            Core::Select { distinct, cols, from, filter, group, having } => (*distinct, cols, from, filter, group, having),
        };

        // Sources.
        let mut scope = Scope { srcs: Vec::new(), parent, outer_used: Cell::new(false) };
        let mut drafts: Vec<(Src, bool, bool, Vec<Expr>)> = Vec::new();
        let mut width = 0;
        if let Some(f) = from {
            let all: Vec<(&Source, Option<&Join>)> = std::iter::once((&f.first, None)).chain(f.joins.iter().map(|j| (&j.src, Some(j)))).collect();
            // SQLITE_MAX_SRCLIST (a FROM of more than 200 terms: SQLite's list of them grows 1, 3,
            // 7 ... 127, 200 and refuses to grow past 200 as it is parsed) and BMS (more than 64
            // tables in one join, refused as it is planned). Counted here per FROM, before any
            // flattening.
            if all.len() > 200 {
                return Err(sql_err("too many FROM clause terms, max: 200"));
            }
            if all.len() > 64 {
                return Err(sql_err("at most 64 tables in a join"));
            }
            for (src, join) in all {
                let alias_col = match src {
                    Source::Table { name, schema: Some(sc), .. } => self.db.slot_named(sc).and_then(|k| self.db.table_in(k, name)).and_then(|t| t.rowid_alias),
                    Source::Table { name, .. } => match self.fixed {
                        Some(k) => self.db.table_in(k, name),
                        None => self.db.table_rc(name),
                    }
                    .filter(|_| !self.ctes.iter().any(|c| c.name.eq_ignore_ascii_case(name)))
                    .and_then(|t| t.rowid_alias),
                    _ => None,
                };
                let (s, mut cols, rowid, alias) = match src {
                    Source::Table { name, alias, indexed, schema } => {
                        let (s, cols, rowid) = match schema {
                            Some(sc) => self.qualified_source(sc, name)?,
                            None => self.named_source(name, parent)?,
                        };
                        // INDEXED BY must name one of the table's indexes (sqlite3IndexedByLookup).
                        if let Some(ix) = indexed.as_ref().filter(|x| !x.is_empty()) {
                            let known = matches!(&s, Src::Table(t) if self.db.schema_of_table(t).indexes.iter().any(|i| i.name.eq_ignore_ascii_case(ix) && i.table.eq_ignore_ascii_case(&t.name)));
                            if !known {
                                return Err(sql_err(if matches!(&s, Src::Table(_)) { format!("no such index: {ix}") } else { format!("no such index: \"{ix}\"") }));
                            }
                        }
                        (s, cols, rowid, alias.clone().unwrap_or_else(|| name.clone()))
                    }
                    Source::Sub { sel, alias } => {
                        let plan = self.select(sel, parent)?;
                        let cols = (0..plan.names.len()).map(|i| ColInfo { name: plan.names[i].clone(), aff: plan.affs[i], coll: plan.colls[i], hidden: false }).collect();
                        (Src::Sub(plan), cols, false, alias.clone().unwrap_or_else(|| format!("(subquery-{})", drafts.len() + 1)))
                    }
                    Source::Window { input, defs, helpers } => {
                        let plan = self.select(input, parent)?;
                        let mut cols: Vec<ColInfo> = (0..plan.names.len()).map(|i| ColInfo { name: helpers.get(i).cloned().unwrap_or_else(|| plan.names[i].clone()), aff: plan.affs[i], coll: plan.colls[i], hidden: i < helpers.len() }).collect();
                        let find = |n: &str| cols.iter().position(|x| x.name == n).ok_or_else(|| sql_err(format!("window column {n}")));
                        let mut wins = Vec::new();
                        for d in defs {
                            wins.push(super::window::Bound {
                                def: d.clone(),
                                args: d.args.iter().map(|a| find(a)).collect::<Result<_>>()?,
                                partition: d.partition.iter().map(|a| find(a)).collect::<Result<_>>()?,
                                order: d.order.iter().map(|(a, desc, nf)| Ok((find(a)?, *desc, *nf))).collect::<Result<_>>()?,
                                filter: d.filter.as_deref().map(find).transpose()?,
                                colls: plan.colls.clone(),
                            });
                        }
                        for i in 0..defs.len() {
                            cols.push(ColInfo { name: format!("_win_w{i}"), aff: None, coll: None, hidden: true });
                        }
                        (Src::Win(plan, Rc::new(wins)), cols, false, super::window::STAGE.to_string())
                    }
                    Source::Func { name, args, alias } if name.starts_with("pragma_") => {
                        // pragma_table_info('t') and its kin: the pragma's rows, its argument
                        // worked out on the row so far (so it may read the tables before it).
                        let Some(pcols) = super::pragma::columns_of(&name["pragma_".len()..]) else {
                            return Err(sql_err(format!("no such table: {name}")));
                        };
                        let no_aliases: Vec<(String, Expr)> = Vec::new();
                        let expanding = RefCell::new(Vec::new());
                        let cx = Cx { scope: &scope, aggs: None, aliases: &no_aliases, expanding: &expanding };
                        let ce = args.iter().take(1).map(|a| self.expr(a, &cx).map(|t| t.e)).collect::<Result<Vec<_>>>()?;
                        let mut cols: Vec<ColInfo> = pcols.iter().map(|c| ColInfo { name: c.to_string(), aff: None, coll: None, hidden: false }).collect();
                        // SQLite's hidden columns of a pragma used as a table.
                        cols.push(ColInfo { name: "arg".into(), aff: None, coll: None, hidden: true });
                        cols.push(ColInfo { name: "schema".into(), aff: None, coll: None, hidden: true });
                        (Src::Tvf(name.clone(), ce), cols, false, alias.clone().unwrap_or_else(|| name.clone()))
                    }
                    Source::Func { name, args, alias } => {
                        if name != "json_each" && name != "json_tree" {
                            return Err(sql_err(format!("no such table: {name}")));
                        }
                        if args.len() > 2 {
                            return Err(sql_err(format!("wrong number of arguments to function {name}()")));
                        }
                        // Its arguments may read the sources before it.
                        let no_aliases: Vec<(String, Expr)> = Vec::new();
                        let expanding = RefCell::new(Vec::new());
                        let cx = Cx { scope: &scope, aggs: None, aliases: &no_aliases, expanding: &expanding };
                        let ce = args.iter().map(|a| self.expr(a, &cx).map(|t| t.e)).collect::<Result<Vec<_>>>()?;
                        let cols = super::json::EACH_COLUMNS.iter().enumerate().map(|(i, c)| ColInfo { name: c.to_string(), aff: None, coll: None, hidden: i >= 8 }).collect();
                        (Src::Tvf(name.clone(), ce), cols, false, alias.clone().unwrap_or_else(|| name.clone()))
                    }
                };
                let mut on = Vec::new();
                let mut left = false;
                let mut right = false;
                let mut using_names = Vec::new();
                if let Some(j) = join {
                    left = matches!(j.kind, JoinKind::Left | JoinKind::Full);
                    right = matches!(j.kind, JoinKind::Right | JoinKind::Full);
                    let mut using = j.using.clone();
                    if j.natural {
                        for c in &cols {
                            if scope.srcs.iter().any(|s| s.cols.iter().any(|x| !x.hidden && x.name.eq_ignore_ascii_case(&c.name))) {
                                using.push(c.name.clone());
                            }
                        }
                    }
                    for u in &using {
                        let lsrc = scope.srcs.iter().find(|s| s.cols.iter().any(|x| !x.hidden && x.name.eq_ignore_ascii_case(u))).ok_or_else(|| sql_err(format!("cannot join using column {u} - column not present in both tables")))?;
                        let ci = cols.iter().position(|x| x.name.eq_ignore_ascii_case(u)).ok_or_else(|| sql_err(format!("cannot join using column {u} - column not present in both tables")))?;
                        cols[ci].hidden = true;
                        // Each side named with its database too: main.t JOIN aux.t USING (k) has two
                        // sources named t.
                        let rdb = match &s {
                            Src::Table(t) => Some(t.db),
                            _ => None,
                        };
                        let named = |n: &str, db: Option<u8>| match db.and_then(|k| self.db.slot_name(k)) {
                            Some(schema) => schema_qualified(&schema, n),
                            None => n.to_string(),
                        };
                        on.push(Expr::Bin(BinOp::Eq, Box::new(Expr::Col { table: Some(named(&lsrc.name, lsrc.db)), name: u.clone(), dq: false }), Box::new(Expr::Col { table: Some(named(&alias, rdb)), name: u.clone(), dq: false })));
                    }
                    using_names = using;
                    if let Some(e) = &j.on {
                        split_and(e.clone(), &mut on);
                    }
                }
                if let Src::Sub(p) | Src::Win(p, _) = &s {
                    if p.correlated {
                        scope.outer_used.set(true);
                    }
                }
                let n = cols.len();
                let hint = match src {
                    Source::Table { indexed, .. } => indexed.clone(),
                    _ => None,
                };
                let db = match &s {
                    Src::Table(t) => Some(t.db),
                    _ => None,
                };
                scope.srcs.push(SrcInfo { name: alias, cols, offset: width, rowid, alias: alias_col, using: using_names, db, jright: right, jleft: left, hint });
                width += n + 1;
                drafts.push((s, left, right, on));
            }
        }
        let nlevels = drafts.len();
        let offsets: Vec<usize> = scope.srcs.iter().map(|s| s.offset).collect();
        let level_of = |idx: usize| offsets.iter().rposition(|&o| o <= idx).unwrap_or(0);

        // Result columns, expanded.
        let mut items: Vec<(Expr, Option<String>, String)> = Vec::new();
        let mut direct: Vec<(usize, Typed)> = Vec::new();
        for rc in cols {
            match rc {
                ResultCol::Star | ResultCol::TableStar(_) => {
                    let only = match rc {
                        ResultCol::TableStar(t) => Some(t),
                        _ => None,
                    };
                    if scope.srcs.is_empty() {
                        return Err(sql_err("no tables specified"));
                    }
                    let mut any = false;
                    for (si, s) in scope.srcs.iter().enumerate() {
                        if only.is_some_and(|t| !t.eq_ignore_ascii_case(&s.name)) {
                            continue;
                        }
                        any = true;
                        let later = &scope.srcs[si + 1..];
                        for col in &s.cols {
                            if col.hidden && only.is_none() {
                                continue;
                            }
                            // Left of a RIGHT JOIN, a column of a USING to its right is written
                            // without its table, so it is what that name alone is (selectExpander).
                            let bare = only.is_none() && !col.hidden && later.iter().any(|l| l.jright) && later.iter().any(|l| l.using.iter().any(|u| u.eq_ignore_ascii_case(&col.name)));
                            let table = if bare { None } else { Some(s.name.clone()) };
                            items.push((Expr::Col { table, name: col.name.clone(), dq: false }, None, col.name.clone()));
                            // `*` gives each column by its place, two of one name too.
                            if !bare {
                                let ci = s.cols.iter().position(|c| std::ptr::eq(c, col)).expect("its own column");
                                direct.push((items.len() - 1, Typed { e: CE::Col { depth: 0, idx: s.offset + 1 + ci }, aff: col.aff, coll: Some((col.coll.unwrap_or(Coll::Binary), false)), name: Some(col.name.clone()) }));
                            }
                        }
                    }
                    if !any {
                        return Err(sql_err(format!("no such table: {}", only.cloned().unwrap_or_default())));
                    }
                }
                ResultCol::Expr(e, alias, text) => items.push((e.clone(), alias.clone(), text.clone())),
            }
        }
        // SQLITE_MAX_COLUMN, counted after `*` is expanded (sqlite3SelectPrep). The queries the
        // engine makes for itself (an UPDATE's or a DELETE's rows: the rowid, then every column)
        // write no text for their columns and are not counted.
        if items.len() > super::parser::MAX_COLUMN && items.iter().all(|(.., text)| !text.is_empty()) {
            return Err(sql_err("too many columns in result set"));
        }
        let aliases: Vec<(String, Expr)> = items.iter().filter_map(|(e, a, _)| a.as_ref().map(|a| (a.clone(), e.clone()))).collect();
        // An aggregate query: GROUP BY, or an aggregate among the results (resolveSelectStep;
        // one only in HAVING or ORDER BY doesn't make it one).
        let is_agg = !group.is_empty() || items.iter().any(|(e, ..)| has_agg(e));
        if having.is_some() && !is_agg {
            return Err(sql_err("HAVING clause on a non-aggregate query"));
        }
        let item_typed = |items: &[(Expr, Option<String>, String)], k: usize| -> Option<Typed> {
            let _ = items;
            direct.iter().find(|(i, _)| *i == k).map(|(_, t)| Typed { e: t.e.clone(), aff: t.aff, coll: t.coll, name: t.name.clone() })
        };

        // WHERE and ON, split into conditions.
        let row_cx = Cx { scope: &scope, aggs: None, aliases: &aliases, expanding: &expanding };
        let mut conds: Vec<(CE, Option<usize>)> = Vec::new(); // (condition, the join it belongs to)
        if let Some(w) = filter {
            let mut parts = Vec::new();
            split_and(w.clone(), &mut parts);
            for p in parts {
                if has_agg(&p) {
                    // One of an outer query's columns: refused there (see `expr`).
                    if let Err(e @ Error::Unsupported(_)) = self.expr(&p, &row_cx) {
                        return Err(e);
                    }
                    // resolve.c refuses it in a query that is no aggregate ("misuse of aggregate
                    // function f()"); in one that is, it lets it through and the code generator
                    // finds it ("misuse of aggregate: f()"), as it does an alias of one.
                    let n = agg_name(&p);
                    return Err(sql_err(if is_agg { format!("misuse of aggregate: {n}()") } else { format!("misuse of aggregate function {n}()") }));
                }
                conds.push((self.expr(&p, &row_cx)?.e, None));
            }
        }
        for (i, (_, _, _, on)) in drafts.iter().enumerate() {
            for p in on {
                let ce = self.expr(p, &row_cx)?.e;
                if max_level(&ce, &level_of, nlevels.saturating_sub(1)).is_some_and(|m| m > i) {
                    return Err(sql_err("ON clause references tables to its right"));
                }
                conds.push((ce, Some(i)));
            }
        }

        // Results, grouping, HAVING and ORDER BY.
        let aggs = RefCell::new(Vec::new());
        let agg_cx = Cx { scope: &scope, aggs: if is_agg { Some(&aggs) } else { None }, aliases: &aliases, expanding: &expanding };
        let mut result = Vec::new();
        let mut names = Vec::new();
        let mut affs = Vec::new();
        let mut colls = Vec::new();
        for (k, (e, alias, text)) in items.iter().enumerate() {
            let t = match item_typed(&items, k) {
                Some(t) => t,
                None => self.expr(e, &agg_cx)?,
            };
            names.push(alias.clone().or(t.name.clone()).unwrap_or_else(|| text.clone()));
            affs.push(t.aff);
            colls.push(t.coll.map(|c| c.0));
            result.push(t.e);
        }
        // A compound's ORDER BY terms: an AS name of this arm's, else an expression equal to
        // one of its results once both are resolved here (resolveAsName, then
        // resolveOrderByTermToExprList, whose errors only mean "not this arm").
        if cmp_terms.iter().any(Option::is_some) {
            let mut got = vec![None; cmp_terms.len()];
            let item_canon: Vec<String> = items.iter().map(|(e, _, _)| self.canonical(e, &agg_cx)).collect();
            for (i, t) in cmp_terms.iter().enumerate() {
                let Some(t) = t else { continue };
                if let Expr::Col { table: None, name, .. } = t {
                    if let Some(k) = items.iter().position(|(_, a, _)| a.as_ref().is_some_and(|a| a.eq_ignore_ascii_case(name))) {
                        got[i] = Some(k);
                        continue;
                    }
                }
                let c = self.canonical(t, &agg_cx);
                got[i] = item_canon.iter().position(|x| *x == c);
            }
            self.cmp_found = got;
        }
        let group_cx = Cx { scope: &scope, aggs: None, aliases: &aliases, expanding: &expanding };
        let mut group_ce = Vec::new();
        let mut group_colls = Vec::new();
        for (gi, g) in group.iter().enumerate() {
            // GROUP BY 2 means the second result column.
            let mut by_place = None;
            let g = match g {
                Expr::Lit(Value::Integer(k)) => {
                    if *k < 1 || *k as usize > items.len() {
                        return Err(sql_err(format!("{} GROUP BY term out of range - should be between 1 and {}", ordinal(gi + 1), items.len())));
                    }
                    by_place = item_typed(&items, *k as usize - 1);
                    items[*k as usize - 1].0.clone()
                }
                g => g.clone(),
            };
            if has_agg(&g) {
                return Err(sql_err("aggregate functions are not allowed in the GROUP BY clause"));
            }
            let t = match by_place {
                Some(t) => t,
                None => self.expr(&g, &group_cx)?,
            };
            group_colls.push(t.coll.map_or(Coll::Binary, |c| c.0));
            group_ce.push(t.e);
        }
        let having_ce = match having {
            Some(h) => Some(self.expr(h, &agg_cx)?.e),
            None => None,
        };
        let mut order_ce = Vec::new();
        let mut order_colls = Vec::new();
        for (oi, t) in order.iter().enumerate() {
            let (e, explicit) = match &t.e {
                Expr::Collate(inner, c) => (&**inner, Some(coll_of(&Some(c.clone()))?.unwrap_or(Coll::Binary))),
                e => (e, None),
            };
            let target = match e {
                Expr::Lit(Value::Integer(k)) => {
                    if *k < 1 || *k as usize > items.len() {
                        return Err(sql_err(format!("{} ORDER BY term out of range - should be between 1 and {}", ordinal(oi + 1), items.len())));
                    }
                    Some(*k as usize - 1)
                }
                Expr::Col { table: None, name, .. } => items.iter().position(|(_, a, _)| a.as_ref().is_some_and(|a| a.eq_ignore_ascii_case(name))),
                _ => None,
            };
            let (ce, coll) = match target {
                Some(k) => {
                    let t = match item_typed(&items, k) {
                        Some(t) => t,
                        None => self.expr(&items[k].0, &agg_cx)?,
                    };
                    (t.e, t.coll.map(|c| c.0))
                }
                None => {
                    let t = self.expr(e, &agg_cx)?;
                    (t.e, t.coll.map(|c| c.0))
                }
            };
            order_colls.push(explicit.or(coll).unwrap_or(Coll::Binary));
            order_ce.push(ce);
        }
        self.order_colls = order_colls;
        let aggs = aggs.into_inner();
        let minmax = {
            let mm: Vec<usize> = aggs.iter().enumerate().filter(|(_, a)| a.name == "min" || a.name == "max").map(|(i, _)| i).collect();
            if mm.len() == 1 {
                Some(mm[0])
            } else {
                None
            }
        };

        // Each condition goes to the first loop where all it reads is known.
        let last = nlevels.saturating_sub(1);
        let mut pre = Vec::new();
        let mut on_at: Vec<Vec<CE>> = (0..nlevels).map(|_| Vec::new()).collect();
        let mut filters_at: Vec<Vec<CE>> = (0..nlevels).map(|_| Vec::new()).collect();
        for (ce, join) in conds {
            match join {
                Some(i) => on_at[i].push(ce),
                None => match max_level(&ce, &level_of, last) {
                    _ if nlevels == 0 => pre.push(ce),
                    None => pre.push(ce),
                    Some(l) => {
                        // A WHERE condition on the inner side of a LEFT JOIN is checked after the
                        // NULL row is made, at that join's level or later - which `l` already is.
                        filters_at[l].push(ce);
                    }
                },
            }
        }
        let mut levels = Vec::new();
        let rights: Vec<bool> = drafts.iter().map(|d| d.2).collect();
        // A RIGHT or FULL JOIN can make the rows to its left NULL, and its matches are decided by
        // ON alone: a WHERE condition on those rows waits until after the join.
        for l in 0..nlevels {
            if let Some(k) = (l + 1..nlevels).filter(|&k| rights[k]).max() {
                let moved = std::mem::take(&mut filters_at[l]);
                filters_at[k].extend(moved);
            }
        }
        let mut all_filters: Vec<Vec<CE>> = Vec::new();
        for (i, ((src, left, _, _), (on, filters))) in drafts.into_iter().zip(on_at.into_iter().zip(filters_at)).enumerate() {
            let info = &scope.srcs[i];
            let (access, enforced) = match &src {
                Src::Table(t) if !t.without_rowid => {
                    let usable: Vec<&CE> = if left { on.iter().collect() } else { on.iter().chain(filters.iter()).collect() };
                    self.access(t, info, i, &usable, &level_of, last)?
                }
                _ => (Access::Scan, Vec::new()),
            };
            // Conditions the way in already enforces exactly aren't checked again (a RIGHT
            // JOIN's pass for its unmatched rows checks them all: it seeks nothing).
            all_filters.push(filters.clone());
            let (mut on, mut filters) = (on, filters);
            on.retain(|c| !enforced.contains(&(c as *const CE)));
            filters.retain(|c| !enforced.contains(&(c as *const CE)));
            let real_cols = match &src {
                Src::Table(t) => t.columns.iter().enumerate().filter(|(_, c)| c.affinity == Affinity::Real).map(|(i, _)| i).collect(),
                Src::Sub(_) | Src::Rec(_) | Src::Queue(_) | Src::Tvf(..) | Src::Win(..) => Vec::new(),
            };
            let gen = self.virtual_columns(&src, info)?;
            levels.push(Level { src, offset: info.offset, width: info.cols.len() + 1, left, seen: None, skip: None, on, filters, access, wanted: None, real_cols, gen });
        }
        // Which columns each table's rows must give: those any expression of this query reads.
        // A correlated subquery may read any, so then all are read.
        let mut read = vec![false; width];
        let mut all = false;
        {
            let mut mark = |e: &CE| collect_cols(e, &mut read, &mut all);
            for e in result.iter().chain(&order_ce).chain(&group_ce).chain(having_ce.iter()).chain(&pre) {
                mark(e);
            }
            for a in &aggs {
                for e in a.args.iter().chain(&a.order).chain(a.filter.iter()) {
                    mark(e);
                }
            }
            for lv in &levels {
                for e in lv.on.iter().chain(&lv.filters) {
                    mark(e);
                }
                // A table-valued function's arguments read the sources before it.
                if let Src::Tvf(_, args) = &lv.src {
                    for e in args {
                        mark(e);
                    }
                }
                match &lv.access {
                    Access::Rowid { eq, lo, hi } => {
                        for e in eq.iter().chain(lo).chain(hi) {
                            mark(e);
                        }
                    }
                    Access::RowidIn(list) => {
                        for e in list {
                            mark(e);
                        }
                    }
                    Access::Index { eq, lo, hi, .. } => {
                        for (e, _) in eq {
                            mark(e);
                        }
                        for (e, _, _) in lo.iter().chain(hi) {
                            mark(e);
                        }
                    }
                    Access::Scan => {}
                }
            }
        }
        if !all {
            let single = levels.len() == 1;
            // ORDER BY the rowid: the table's own order needs no sort, so SQLite scans it.
            let by_rowid = order.first().is_some_and(|o| match &o.e {
                Expr::Col { name, .. } => is_rowid_name(name) || matches!(&levels[0].src, Src::Table(t) if t.rowid_alias.is_some_and(|a| t.columns[a].name.eq_ignore_ascii_case(name))),
                _ => false,
            });
            for (k, lv) in levels.iter_mut().enumerate().filter(|(_, l)| l.gen.is_empty()) {
                let hint = scope.srcs.get(k).and_then(|s| s.hint.clone());
                if let Src::Table(t) = &lv.src {
                    // Stored order: t.storage maps each stored value to its column.
                    lv.wanted = Some(t.storage.iter().map(|&col| read[lv.offset + 1 + col]).collect());
                    // A covering index read whole instead of the table (whereLoopAddBtree's
                    // "full scan via index"), as SQLite chooses it for one table.
                    // INDEXED BY with nothing to seek: that index read whole (isIndexedBy).
                    let forced = hint.as_deref().is_some_and(|h| !h.is_empty());
                    if (forced || single && !by_rowid && hint.is_none()) && matches!(lv.access, Access::Scan) && self.db.dml_pick.get() == 0 {
                        if let Some(a) = self.cover_scan(t, lv.wanted.as_ref().expect("just set"), hint.as_deref()) {
                            lv.access = a;
                        }
                    }
                    if let Access::Index { cols, covering, .. } = &mut lv.access {
                        let w = lv.wanted.as_ref().expect("just set");
                        *covering = !cols.is_empty() && t.storage.iter().zip(w).all(|(&col, &want)| !want || cols.contains(&col) || t.rowid_alias == Some(col));
                    }
                }
            }
        }
        // RIGHT and FULL JOIN: the pass for their unmatched rows (see CorePlan::right).
        let mut right = Vec::new();
        for (k, is_right) in rights.iter().enumerate() {
            if !*is_right {
                continue;
            }
            let seen = Rc::new(RefCell::new(HashSet::new()));
            levels[k].seen = Some(seen.clone());
            let mut alt = levels[k].clone();
            alt.left = false;
            alt.seen = None;
            alt.skip = Some(seen);
            alt.on = Vec::new();
            alt.filters = all_filters[..=k].iter().flat_map(|f| f.iter().cloned()).collect();
            alt.access = Access::Scan;
            alt.wanted = None;
            right.push((k, alt));
        }
        let needs_rep = {
            let mut cols = vec![false; width];
            let mut any_all = false;
            for e in result.iter().chain(&order_ce).chain(having_ce.iter()) {
                collect_cols(e, &mut cols, &mut any_all);
            }
            any_all || cols.iter().any(|&b| b)
        };
        let used = scope.outer_used.get();
        self.arm_types = result.iter().zip(&affs).map(|(e, a)| (*a, data_type(e, *a), matches!(e, CE::Cast(..)))).collect();
        let plan = CorePlan {
            values: None,
            levels,
            right,
            width,
            pre,
            result,
            distinct,
            result_colls: Rc::new(colls.iter().map(|c| c.unwrap_or(Coll::Binary)).collect()),
            group: group_ce,
            group_colls: Rc::new(group_colls),
            having: having_ce,
            aggs,
            is_agg,
            minmax,
            needs_rep,
            order: order_ce,
            scratch: RefCell::new((Vec::new(), Vec::new())),
        };
        Ok((plan, names, affs, colls, used))
    }

    /// A covering index to read whole in place of the table: one holding every column the query
    /// reads, not partial, narrower than the table by SQLite's estimate (szIdxRow < szTabRow),
    /// the narrowest, the newest on a tie (the first in SQLite's list of the table's indexes).
    fn cover_scan(&self, t: &Table, wanted: &[bool], forced: Option<&str>) -> Option<Access> {
        if t.without_rowid || t.virtual_module.is_some() || t.root == 0 {
            return None;
        }
        let tab = super::dml::log_est(4 * (t.columns.iter().map(|c| sz_est(&c.decl_type)).sum::<u64>() + u64::from(t.rowid_alias.is_none())));
        let schema = self.db.schema_of_table(&t);
        let mut best: Option<(i32, Access)> = None;
        for ix in schema.indexes.iter().rev().filter(|x| x.table.eq_ignore_ascii_case(&t.name) && !x.partial && x.root > 0) {
            let Some(icols) = ix.columns.as_ref().or_else(|| t.autoindex(&ix.name).map(|a| &a.columns)) else { continue };
            let Some(cols) = icols.iter().map(|ic| t.columns.iter().position(|c| c.name.eq_ignore_ascii_case(&ic.name))).collect::<Option<Vec<usize>>>() else { continue };
            let covers = t.storage.iter().zip(wanted).all(|(&col, &want)| !want || cols.contains(&col) || t.rowid_alias == Some(col));
            if let Some(f) = forced {
                if f.eq_ignore_ascii_case(&ix.name) {
                    return Some(Access::Index { root: ix.root, colls: Vec::new(), descs: Vec::new(), eq: Vec::new(), lo: None, hi: None, cols, covering: covers, like: false });
                }
                continue;
            }
            if !covers {
                continue;
            }
            let w = super::dml::log_est(4 * (cols.iter().map(|&c| sz_est(&t.columns[c].decl_type)).sum::<u64>() + 1));
            if w >= tab || best.as_ref().is_some_and(|(b, _)| *b <= w) {
                continue;
            }
            best = Some((w, Access::Index { root: ix.root, colls: Vec::new(), descs: Vec::new(), eq: Vec::new(), lo: None, hi: None, cols, covering: true, like: false }));
        }
        best.map(|(_, a)| a)
    }

    /// The best way into a table at join level `i`, from the conditions usable there, with the
    /// conditions the way in enforces exactly (they needn't be checked again).
    fn access(&self, t: &Table, info: &SrcInfo, i: usize, conds: &[&CE], level_of: &dyn Fn(usize) -> usize, last: usize) -> Result<(Access, Vec<*const CE>)> {
        struct Term<'c> {
            slot: usize,
            op: BinOp,
            key: &'c CE,
            cmp: Cmp,
            col_left: bool,
            cond: *const CE,
            /// One of the two bounds a LIKE or GLOB gives (used only as a pair).
            like: bool,
        }
        let mine_of = |e: &CE| match e {
            CE::Col { depth: 0, idx } if *idx >= info.offset && *idx <= info.offset + info.cols.len() => Some(*idx - info.offset),
            _ => None,
        };
        // `col LIKE 'abc%'` / `col GLOB 'abc*'` on a TEXT column (whereexpr.c's LIKE
        // optimization): the range 'ABC' <= col < 'abd' under NOCASE ('abc' .. 'abd' under BINARY
        // for GLOB), on an index of that collation. Only TEXT columns, so no number is missed;
        // only UTF-8 files, whose text sorts as its code points.
        let mut like_keys: Vec<(usize, CE, CE, Coll)> = Vec::new();
        if self.db.cached_header().text_encoding == crate::file::header::TextEncoding::Utf8 {
            for &c in conds {
                let CE::Like { e, pat, esc, not: false, glob } = c else { continue };
                let Some(slot) = mine_of(e) else { continue };
                if slot == 0 || t.columns.get(slot - 1).is_none_or(|col| col.affinity != Affinity::Text) {
                    continue;
                }
                let CE::Lit(Value::Text(p)) = &**pat else { continue };
                let esc_c = match esc.as_deref() {
                    None => None,
                    Some(CE::Lit(Value::Text(s))) if s.chars().count() == 1 => s.chars().next(),
                    Some(_) => continue,
                };
                if let Some((lo, hi)) = like_bounds(func::until_nul(p), *glob, esc_c) {
                    like_keys.push((slot, CE::Lit(Value::Text(lo)), CE::Lit(Value::Text(hi)), if *glob { Coll::Binary } else { Coll::NoCase }));
                }
            }
        }
        // `col op key` where the key reads only earlier levels.
        let mut terms: Vec<Term> = Vec::new();
        for (slot, lo, hi, coll) in &like_keys {
            let cmp = Cmp { l: None, r: None, coll: *coll };
            terms.push(Term { slot: *slot, op: BinOp::Ge, key: lo, cmp, col_left: true, cond: std::ptr::null(), like: true });
            terms.push(Term { slot: *slot, op: BinOp::Lt, key: hi, cmp, col_left: true, cond: std::ptr::null(), like: true });
        }
        let earlier_of = |e: &CE| keyable(e) && max_level(e, level_of, last).is_none_or(|m| m < i);
        let mut rowid_in: Option<Vec<CE>> = None;
        for &c in conds {
            // `col BETWEEN lo AND hi`: a range of two terms. Its condition stays checked (it is not
            // marked as enforced), so a seek using one end only still checks the other.
            if let CE::Between(a, lo, hi, false, c1, c2) = c {
                if let (Some(slot), true, true) = (mine_of(a), earlier_of(lo), earlier_of(hi)) {
                    terms.push(Term { slot, op: BinOp::Ge, key: lo, cmp: *c1, col_left: true, cond: std::ptr::null(), like: false });
                    terms.push(Term { slot, op: BinOp::Le, key: hi, cmp: *c2, col_left: true, cond: std::ptr::null(), like: false });
                }
                continue;
            }
            // `rowid IN (list)`: looked up value by value (the condition stays checked too).
            if let CE::InList(a, list, false) = c {
                let is_rowid = |slot: usize| slot == 0 || t.rowid_alias.is_some_and(|al| slot == al + 1);
                if rowid_in.is_none() && mine_of(a).is_some_and(is_rowid) && !list.is_empty() && list.iter().all(|(e, _)| earlier_of(e)) {
                    rowid_in = Some(list.iter().map(|(e, _)| clone_key(e)).collect::<Result<_>>()?);
                }
                continue;
            }
            let CE::Bin(op, a, b, cmp) = c else { continue };
            if !matches!(op, BinOp::Eq | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge) {
                continue;
            }
            let earlier = |e: &CE| keyable(e) && max_level(e, level_of, last).is_none_or(|m| m < i);
            let mine = |e: &CE| match e {
                CE::Col { depth: 0, idx } if *idx >= info.offset && *idx <= info.offset + info.cols.len() => Some(*idx - info.offset),
                _ => None,
            };
            if let (Some(slot), true) = (mine(a), earlier(b)) {
                terms.push(Term { slot, op: *op, key: b, cmp: *cmp, col_left: true, cond: c as *const CE, like: false });
            } else if let (Some(slot), true) = (mine(b), earlier(a)) {
                let flipped = match op {
                    BinOp::Lt => BinOp::Gt,
                    BinOp::Le => BinOp::Ge,
                    BinOp::Gt => BinOp::Lt,
                    BinOp::Ge => BinOp::Le,
                    o => *o,
                };
                terms.push(Term { slot, op: flipped, key: a, cmp: *cmp, col_left: false, cond: c as *const CE, like: false });
            }
        }
        // An index is in the order of the stored values, so a term can steer a seek only when the
        // column's value is compared as stored - no affinity applied to the column's side.
        terms.retain(|tm| (if tm.col_left { tm.cmp.l } else { tm.cmp.r }).is_none());
        let key_aff = |tm: &Term| if tm.col_left { tm.cmp.r } else { tm.cmp.l };
        let is_rowid = |slot: usize| slot == 0 || t.rowid_alias.is_some_and(|a| slot == a + 1);
        // rowid = key: exact.
        if let Some(tm) = terms.iter().find(|tm| is_rowid(tm.slot) && tm.op == BinOp::Eq) {
            return Ok((Access::Rowid { eq: Some(clone_key(tm.key)?), lo: None, hi: None }, vec![tm.cond]));
        }
        if let Some(list) = rowid_in {
            return Ok((Access::RowidIn(list), Vec::new()));
        }
        let rlo = terms.iter().find(|tm| is_rowid(tm.slot) && matches!(tm.op, BinOp::Gt | BinOp::Ge));
        let rhi = terms.iter().find(|tm| is_rowid(tm.slot) && matches!(tm.op, BinOp::Lt | BinOp::Le));
        // An index: `=` on its leading columns, then perhaps a range on the next. Scored as two
        // points for each `=` and one for a range.
        let mut best: Option<(usize, Access, Vec<*const CE>)> = None;
        let schema = self.db.schema_of_table(&t);
        // INDEXED BY: that index only; NOT INDEXED: none.
        let allowed = |name: &str| info.hint.as_deref().is_none_or(|h| h.eq_ignore_ascii_case(name));
        for ix in schema.indexes.iter().filter(|x| x.table.eq_ignore_ascii_case(&t.name) && !x.partial && x.root > 0 && allowed(&x.name)) {
            // SQLite's own indexes (a PRIMARY KEY's that isn't the rowid, a UNIQUE's) have no
            // CREATE INDEX: their columns are the constraint's.
            let Some(icols) = ix.columns.as_ref().or_else(|| t.autoindex(&ix.name).map(|a| &a.columns)) else { continue };
            let all_cols: Option<Vec<usize>> = icols.iter().map(|ic| t.columns.iter().position(|c| c.name.eq_ignore_ascii_case(&ic.name))).collect();
            let mut eq = Vec::new();
            let mut colls = Vec::new();
            let mut descs = Vec::new();
            let (mut lo, mut hi) = (None, None);
            let mut used = Vec::new();
            let mut like = false;
            for ic in icols {
                let Some(ci) = t.columns.iter().position(|c| c.name.eq_ignore_ascii_case(&ic.name)) else { break };
                let coll = coll_of(&ic.collation.clone().or(t.columns[ci].collation.clone()))?.unwrap_or(Coll::Binary);
                let usable = |op: BinOp| terms.iter().find(|tm| tm.slot == ci + 1 && tm.op == op && tm.cmp.coll == coll && !tm.like);
                if let Some(tm) = usable(BinOp::Eq) {
                    eq.push((clone_key(tm.key)?, key_aff(tm)));
                    used.push(tm.cond);
                    colls.push(coll);
                    descs.push(ic.desc);
                    continue;
                }
                if !ic.desc {
                    let mut l = usable(BinOp::Gt).map(|tm| (tm, true)).or_else(|| usable(BinOp::Ge).map(|tm| (tm, false)));
                    let mut h = usable(BinOp::Lt).map(|tm| (tm, true)).or_else(|| usable(BinOp::Le).map(|tm| (tm, false)));
                    // A LIKE's two bounds, both or neither, when nothing else bounds the column.
                    if l.is_none() && h.is_none() {
                        let pair = |op: BinOp| terms.iter().find(|tm| tm.slot == ci + 1 && tm.op == op && tm.cmp.coll == coll && tm.like);
                        if let (Some(a), Some(b)) = (pair(BinOp::Ge), pair(BinOp::Lt)) {
                            l = Some((a, false));
                            h = Some((b, true));
                            like = true;
                        }
                    }
                    if l.is_some() || h.is_some() {
                        if let Some((tm, excl)) = l {
                            lo = Some((clone_key(tm.key)?, key_aff(tm), excl));
                            used.push(tm.cond);
                        }
                        if let Some((tm, excl)) = h {
                            hi = Some((clone_key(tm.key)?, key_aff(tm), excl));
                            used.push(tm.cond);
                        }
                        colls.push(coll);
                        descs.push(false);
                    }
                }
                break;
            }
            let score = eq.len() * 2 + usize::from(lo.is_some() || hi.is_some());
            if score > 0 && best.as_ref().is_none_or(|(n, ..)| score > *n) {
                best = Some((score, Access::Index { root: ix.root, colls, descs, eq, lo, hi, cols: all_cols.unwrap_or_default(), covering: false, like }, used));
            }
        }
        match best {
            Some((score, a, used)) if score >= 2 || (rlo.is_none() && rhi.is_none()) => return Ok((a, used)),
            _ => {}
        }
        if rlo.is_some() || rhi.is_some() {
            return Ok((Access::Rowid { eq: None, lo: rlo.map(|tm| clone_key(tm.key)).transpose()?, hi: rhi.map(|tm| clone_key(tm.key)).transpose()? }, Vec::new()));
        }
        Ok((Access::Scan, Vec::new()))
    }

    fn resolve(&self, table: Option<&str>, name: &str, cx: &Cx) -> Result<Res> {
        let mut scope = Some(cx.scope);
        let mut depth = 0;
        let mut walked: Vec<&Scope> = Vec::new();
        while let Some(s) = scope {
            let mut found: Option<Typed> = None;
            let mut count = 0;
            for src in &s.srcs {
                if table.is_some_and(|t| !names_src(self.db, t, src)) {
                    continue;
                }
                let col_typed = |ci: usize, c: &ColInfo| Typed { e: CE::Col { depth, idx: src.offset + 1 + ci }, aff: c.aff, coll: Some((c.coll.unwrap_or(Coll::Binary), false)), name: Some(c.name.clone()) };
                // A USING column of a RIGHT JOIN named alone: the right table's; of a FULL JOIN,
                // coalesce() of the one so far and this one, its affinity and collation the
                // first's (SQLITE_AFF_DEFER).
                if table.is_none() && count == 1 && src.jright && src.using.iter().any(|u| u.eq_ignore_ascii_case(name)) {
                    if let Some((ci, c)) = src.cols.iter().enumerate().find(|(_, c)| c.name.eq_ignore_ascii_case(name)) {
                        let mine = col_typed(ci, c);
                        let prev = found.take().expect("counted");
                        found = Some(if src.jleft {
                            Typed { e: CE::Func("coalesce".into(), vec![prev.e, mine.e]), aff: prev.aff, coll: prev.coll, name: prev.name }
                        } else {
                            mine
                        });
                        continue;
                    }
                }
                // The first column of the name (sqlite3ColumnIndex): a subquery may have two.
                let cols = src.cols.iter().enumerate().filter(|(_, c)| c.name.eq_ignore_ascii_case(name) && (table.is_some() || !c.hidden)).take(1);
                for (ci, c) in cols {
                    count += 1;
                    // A column always has a collation (BINARY unless declared), and it counts
                    // when a comparison picks one.
                    found = Some(col_typed(ci, c));
                }
            }
            if count == 0 && is_rowid_name(name) {
                for src in &s.srcs {
                    if table.is_some_and(|t| !names_src(self.db, t, src)) || !src.rowid {
                        continue;
                    }
                    count += 1;
                    let shown = src.alias.map_or(name.to_string(), |a| src.cols[a].name.clone());
                    found = Some(Typed { e: CE::Col { depth, idx: src.offset }, aff: Some(Affinity::Integer), coll: Some((Coll::Binary, false)), name: Some(shown) });
                }
            }
            if count > 1 {
                return Err(sql_err(format!("ambiguous column name: {}", table.map_or(name.to_string(), |t| format!("{}.{name}", shown_qualified(t))))));
            }
            if let Some(f) = found {
                for w in &walked {
                    w.outer_used.set(true);
                }
                return Ok(Res::Found(f));
            }
            if depth == 0 && table.is_none() {
                // A result alias, as SQLite allows in WHERE, GROUP BY, HAVING and ORDER BY.
                if let Some((a, e)) = cx.aliases.iter().find(|(a, _)| a.eq_ignore_ascii_case(name)) {
                    if !cx.expanding.borrow().iter().any(|x| x.eq_ignore_ascii_case(a)) {
                        return Ok(Res::Alias(a.clone(), e.clone()));
                    }
                }
            }
            walked.push(s);
            scope = s.parent;
            depth += 1;
        }
        Ok(Res::Missing)
    }

    fn expr(&mut self, e: &Expr, cx: &Cx) -> Result<Typed> {
        crate::stack::check()?;
        match e {
            Expr::Row(_) => Err(sql_err("row value misused")),
            Expr::Raise(..) => self.expr_raise(e, cx),
            Expr::Window { .. } => self.expr_window(e, cx),
            Expr::Lit(v) => Ok(typed(CE::Lit(v.clone()))),
            Expr::Param(n) => Ok(typed(CE::Param(*n))),
            Expr::Col { .. } => self.expr_col(e, cx),
            Expr::Unary(..) => self.expr_unary(e, cx),
            Expr::Bin(..) => self.expr_bin(e, cx),
            Expr::Is { .. } => self.expr_is(e, cx),
            Expr::Between { .. } => self.expr_between(e, cx),
            Expr::InList { .. } => self.expr_in_list(e, cx),
            Expr::InSelect { e: inner, .. } if matches!(&**inner, Expr::Row(_)) => self.expr_in_row(e, cx),
            Expr::InSelect { .. } => self.expr_in_select(e, cx),
            Expr::Like { .. } => self.expr_like(e, cx),
            Expr::Case { .. } => self.expr_case(e, cx),
            Expr::Cast(..) => self.expr_cast(e, cx),
            Expr::Collate(..) => self.expr_collate(e, cx),
            Expr::Func { .. } => self.expr_func(e, cx),
            Expr::Exists(..) => self.expr_exists(e, cx),
            Expr::Subquery(..) => self.expr_subquery(e, cx),
        }
    }

    fn expr_col(&mut self, e: &Expr, cx: &Cx) -> Result<Typed> {
        let Expr::Col { table, name, dq } = e else { unreachable!() };
        Ok(match self.resolve(table.as_deref(), name, cx)? {
            Res::Found(t) => t,
            Res::Alias(a, ae) => {
                cx.expanding.borrow_mut().push(a);
                let r = self.expr(&ae, cx);
                cx.expanding.borrow_mut().pop();
                r?
            }
            // A bare "name" that names no column is a string (SQLite's lookupName, with
            // double-quoted strings on, as they are by default).
            Res::Missing if *dq && table.is_none() => typed(CE::Lit(Value::Text(name.clone()))),
            Res::Missing => return Err(sql_err(format!("no such column: {}", table.as_ref().map_or(name.clone(), |t| format!("{}.{name}", shown_qualified(t)))))),
        })
    }

    fn expr_in_select(&mut self, e: &Expr, cx: &Cx) -> Result<Typed> {
        let Expr::InSelect { e, sel, not } = e else { unreachable!() };
        Ok({
            let te = self.expr(e, cx)?;
            let plan = self.select(sel, Some(cx.scope))?;
            if plan.names.len() != 1 {
                return Err(sql_err(format!("sub-select returns {} columns - expected 1", plan.names.len())));
            }
            // Against the compound's last SELECT, as sqlite3CodeRhsOfIN reads it.
            let coll = te.coll.map(|c| c.0).or(plan.last_colls[0]).unwrap_or(Coll::Binary);
            let cmp = cmp_for(te.aff, plan.last_affs[0], coll);
            typed(CE::InSub(Box::new(te.e), plan, *not, cmp, RefCell::new(None)))
        })
    }

    fn expr_like(&mut self, e: &Expr, cx: &Cx) -> Result<Typed> {
        let Expr::Like { e, pat, esc, not, glob } = e else { unreachable!() };
        Ok({
            let te = self.expr(e, cx)?;
            let tp = self.expr(pat, cx)?;
            let esc = match esc {
                Some(x) => Some(Box::new(self.expr(x, cx)?.e)),
                None => None,
            };
            typed(CE::Like { e: Box::new(te.e), pat: Box::new(tp.e), esc, not: *not, glob: *glob })
        })
    }

    fn expr_case(&mut self, e: &Expr, cx: &Cx) -> Result<Typed> {
        let Expr::Case { base, whens, otherwise } = e else { unreachable!() };
        Ok({
            let tb = match base {
                Some(b) => Some(self.expr(b, cx)?),
                None => None,
            };
            let mut ws = Vec::new();
            for (w, t) in whens {
                let tw = self.expr(w, cx)?;
                let cmp = match &tb {
                    Some(b) => cmp_for(b.aff, tw.aff, pick_coll(b, &tw)),
                    None => cmp_for(None, None, Coll::Binary),
                };
                ws.push((tw.e, self.expr(t, cx)?.e, cmp));
            }
            let otherwise = match otherwise {
                Some(o) => Some(Box::new(self.expr(o, cx)?.e)),
                None => None,
            };
            typed(CE::Case { base: tb.map(|b| Box::new(b.e)), whens: ws, otherwise })
        })
    }

    fn expr_cast(&mut self, e: &Expr, cx: &Cx) -> Result<Typed> {
        let Expr::Cast(a, ty) = e else { unreachable!() };
        Ok({
            let t = self.expr(a, cx)?;
            Typed { e: CE::Cast(Box::new(t.e), ty.clone()), aff: Some(affinity_of(ty)), coll: t.coll, name: None }
        })
    }

    fn expr_collate(&mut self, e: &Expr, cx: &Cx) -> Result<Typed> {
        let Expr::Collate(a, c) = e else { unreachable!() };
        Ok({
            let mut t = self.expr(a, cx)?;
            t.coll = Some((coll_of(&Some(c.clone()))?.expect("named"), true));
            t
        })
    }

    fn expr_func(&mut self, e: &Expr, cx: &Cx) -> Result<Typed> {
        let Expr::Func { name, args, star, distinct, order, filter } = e else { unreachable!() };
        Ok({
            let name = match name.as_str() {
                // string_agg(X, SEP) is group_concat(X, SEP); with another count it is neither.
                "string_agg" if args.len() == 2 => "group_concat".to_string(),
                n => n.to_string(),
            };
            if func::is_aggregate(&name, args.len(), *star) {
                let inner = Cx { scope: cx.scope, aggs: None, aliases: cx.aliases, expanding: cx.expanding };
                // An aggregate whose arguments read only an outer query's columns is that
                // query's (SQLite's analyzeAggregate): not done here, so refused.
                if !args.is_empty() && !args.iter().any(has_agg) {
                    let mut least: Option<usize> = None;
                    for a in args {
                        if let Some(d) = least_depth(&self.expr(a, &inner)?.e) {
                            least = Some(least.map_or(d, |l: usize| l.min(d)));
                        }
                    }
                    if least.is_some_and(|d| d >= 1) {
                        return Err(Error::Unsupported(format!("{name}() of an outer query's columns inside a subquery (an aggregate of the outer query)")));
                    }
                }
                let Some(slots) = cx.aggs else {
                    return Err(sql_err(format!("misuse of aggregate: {name}()")));
                };
                let mut ce_args = Vec::new();
                let mut coll = Coll::Binary;
                let mut aff = None;
                for (i, a) in args.iter().enumerate() {
                    if has_agg(a) {
                        return Err(sql_err(format!("misuse of aggregate function {name}()")));
                    }
                    let t = self.expr(a, &inner)?;
                    if i == 0 {
                        coll = t.coll.map_or(Coll::Binary, |c| c.0);
                        aff = t.aff;
                    }
                    ce_args.push(json_arg(&name, a, t.e));
                }
                if *distinct && ce_args.len() != 1 {
                    return Err(sql_err(format!("DISTINCT aggregates must have exactly one argument")));
                }
                let mut ob = Vec::new();
                let mut ob_spec = Vec::new();
                for t in order {
                    if has_agg(&t.e) {
                        return Err(sql_err(format!("misuse of aggregate function {}()", agg_name(&t.e))));
                    }
                    let k = self.expr(&t.e, &inner)?;
                    ob_spec.push(SortSpec { desc: t.desc, nulls_first: t.nulls_first.unwrap_or(!t.desc), coll: k.coll.map_or(Coll::Binary, |c| c.0) });
                    ob.push(k.e);
                }
                // min() and max() take no notice of it (SQLITE_FUNC_NEEDCOLL).
                if matches!(name.as_str(), "min" | "max") {
                    ob.clear();
                    ob_spec.clear();
                }
                let ob_unique = *distinct && !ob.is_empty() && order.len() == 1 && args.len() == 1 && format!("{:?}", order[0].e) == format!("{:?}", args[0]);
                let filter = match filter {
                    Some(f) => {
                        if has_agg(f) {
                            return Err(sql_err(format!("misuse of aggregate function {}()", agg_name(f))));
                        }
                        Some(self.expr(f, &inner)?.e)
                    }
                    None => None,
                };
                let mut v = slots.borrow_mut();
                v.push(AggSpec { name: name.clone(), args: ce_args, distinct: *distinct, coll, order: ob, order_spec: ob_spec, ob_unique, filter });
                // An aggregate's value has no affinity, min() and max() too (sqlite3ExprAffinity
                // of TK_AGG_FUNCTION).
                let _ = aff;
                return Ok(Typed { e: CE::Agg(v.len() - 1), aff: None, coll: None, name: None });
            }
            if *star || *distinct {
                return Err(sql_err(format!("wrong number of arguments to function {name}()")));
            }
            // An aggregate's name with a count of arguments it doesn't take: SQLite's own message
            // (count(1, 2), sum(), string_agg(x)), not "no such function".
            if matches!(name.as_str(), "count" | "sum" | "total" | "avg" | "group_concat" | "string_agg" | "json_group_array" | "json_group_object") {
                return Err(sql_err(format!("wrong number of arguments to function {name}()")));
            }
            if !func::exists(&name) {
                return Err(sql_err(format!("no such function: {name}")));
            }
            let mut ce_args = Vec::new();
            let mut first_coll = None;
            let mut explicit_coll = None;
            for a in args.iter() {
                let t = self.expr(a, cx)?;
                if first_coll.is_none() {
                    first_coll = t.coll;
                }
                if explicit_coll.is_none() {
                    explicit_coll = explicit(&t);
                }
                ce_args.push(json_arg(&name, a, t.e));
            }
            let name = match name.as_str() {
                "if" => "iif".to_string(),
                n => n.to_string(),
            };
            // Check arity now, as SQLite does when preparing.
            if let Err(e) = probe_arity(&name, ce_args.len()) {
                return Err(e);
            }
            // min(), max() and nullif() compare by the first argument's collation that has one
            // (SQLITE_FUNC_NEEDCOLL); the name carries it.
            let name = match first_coll {
                Some((c, _)) if c != Coll::Binary && (matches!(name.as_str(), "nullif") || (matches!(name.as_str(), "min" | "max") && ce_args.len() >= 2)) => format!("{name}:{}", coll_name(c)),
                _ => name,
            };
            let coll = explicit_coll.map(|c| (c, true));
            Typed { e: CE::Func(name, ce_args), aff: None, coll, name: None }
        })
    }

    fn expr_exists(&mut self, e: &Expr, cx: &Cx) -> Result<Typed> {
        let Expr::Exists(sel) = e else { unreachable!() };
        Ok({
            let plan = self.select(sel, Some(cx.scope))?;
            typed(CE::Exists(plan, RefCell::new(None)))
        })
    }

    fn expr_subquery(&mut self, e: &Expr, cx: &Cx) -> Result<Typed> {
        let Expr::Subquery(sel) = e else { unreachable!() };
        Ok({
            let plan = self.select(sel, Some(cx.scope))?;
            // A row value of several columns where one value goes (comparisons of rows were
            // taken apart by the parser).
            if plan.names.len() != 1 {
                return Err(sql_err(format!("sub-select returns {} columns - expected 1", plan.names.len())));
            }
            // Its affinity is its (last arm's) column's; a collation it has none
            // (sqlite3ExprCollSeq stops at TK_SELECT).
            let aff = plan.last_affs.first().copied().flatten();
            Typed { e: CE::Scalar(plan, RefCell::new(None)), aff, coll: None, name: None }
        })
    }

    fn expr_window(&mut self, e: &Expr, _cx: &Cx) -> Result<Typed> {
        let Expr::Window { func, .. } = e else { unreachable!() };
        let name = if let Expr::Func { name, .. } = &**func { name.as_str() } else { "" };
        return Err(sql_err(format!("misuse of window function {name}()")));
    }

    fn expr_unary(&mut self, e: &Expr, cx: &Cx) -> Result<Typed> {
        let Expr::Unary(op, a) = e else { unreachable!() };
        Ok({
            let t = self.expr(a, cx)?;
            // A unary + keeps its operand's collation but not its affinity (datatype3.html:
            // "+a" has no affinity), so `+a = b` compares as the values are.
            let aff = None;
            let coll = if *op == UnOp::Pos { t.coll } else { explicit(&t).map(|c| (c, true)) };
            Typed { e: CE::Unary(*op, Box::new(t.e)), aff, coll, name: None }
        })
    }

    fn expr_bin(&mut self, e: &Expr, cx: &Cx) -> Result<Typed> {
        let Expr::Bin(op, a, b) = e else { unreachable!() };
        // A subquery of several columns compared with one value is a misused row value.
        let cmp_op = matches!(op, BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge);
        let misused = |x: &Expr, e: Error| if cmp_op && matches!(x, Expr::Subquery(_)) && e.to_string().contains("sub-select returns") { sql_err("row value misused") } else { e };
        let ta = self.expr(a, cx).map_err(|e| misused(a, e))?;
        let tb = self.expr(b, cx).map_err(|e| misused(b, e))?;
        Ok(Self::bin_typed(*op, ta, tb))
    }

    /// A binary operator's compiled form from its two compiled sides: apart from `expr_bin`, so
    /// the frame that stays on the stack while the sides compile holds only what they need.
    fn bin_typed(op: BinOp, ta: Typed, tb: Typed) -> Typed {
        let coll = pick_coll(&ta, &tb);
        let mut cmp = cmp_for(ta.aff, tb.aff, coll);
        // A written COLLATE in either operand carries through (left first); a column's
        // own collation does not.

        let carried = explicit(&ta).or(explicit(&tb)).map(|c| (c, true));
        let (mut ea, mut eb) = (ta.e, tb.e);
        // A literal compared with a column takes the column's affinity once, here, instead
        // of on every row (`price > 2000` against a REAL column compares with 2000.0).
        if matches!(op, BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge) {
            for (e, side) in [(&mut ea, &mut cmp.l), (&mut eb, &mut cmp.r)] {
                if let (CE::Lit(v), Some(a)) = (&*e, *side) {
                    *e = CE::Lit(apply_affinity(v.clone(), a));
                    *side = None;
                }
            }
        }
        Typed { e: CE::Bin(op, Box::new(ea), Box::new(eb), cmp), aff: None, coll: carried, name: None }
    }

    fn expr_is(&mut self, e: &Expr, cx: &Cx) -> Result<Typed> {
        let Expr::Is { l, r, not } = e else { unreachable!() };
        Ok({
            let ta = self.expr(l, cx)?;
            let tb = self.expr(r, cx)?;
            let cmp = cmp_for(ta.aff, tb.aff, pick_coll(&ta, &tb));
            typed(CE::Is(Box::new(ta.e), Box::new(tb.e), *not, cmp))
        })
    }

    fn expr_between(&mut self, e: &Expr, cx: &Cx) -> Result<Typed> {
        let Expr::Between { e, lo, hi, not } = e else { unreachable!() };
        Ok({
            let te = self.expr(e, cx)?;
            let tl = self.expr(lo, cx)?;
            let th = self.expr(hi, cx)?;
            let c1 = cmp_for(te.aff, tl.aff, pick_coll(&te, &tl));
            let c2 = cmp_for(te.aff, th.aff, pick_coll(&te, &th));
            typed(CE::Between(Box::new(te.e), Box::new(tl.e), Box::new(th.e), *not, c1, c2))
        })
    }

    fn expr_in_list(&mut self, e: &Expr, cx: &Cx) -> Result<Typed> {
        let Expr::InList { e, list, not } = e else { unreachable!() };
        Ok({
            let te = self.expr(e, cx)?;
            let mut items = Vec::new();
            for x in list {
                let tx = self.expr(x, cx)?;
                let coll = te.coll.map_or(Coll::Binary, |c| c.0);
                // The left side's affinity alone, for both (comparisonAffinity of a list).
                let _ = tx.aff;
                let cmp = cmp_for(te.aff, None, coll);
                items.push((tx.e, cmp));
            }
            typed(CE::InList(Box::new(te.e), items, *not))
        })
    }

    fn expr_in_row(&mut self, e: &Expr, cx: &Cx) -> Result<Typed> {
        let Expr::InSelect { e, sel, not } = e else { unreachable!() };
        Ok({
            let Expr::Row(parts) = &**e else { unreachable!("matched") };
            let tparts = parts.iter().map(|p| self.expr(p, cx)).collect::<Result<Vec<_>>>()?;
            let plan = self.select(sel, Some(cx.scope))?;
            if plan.names.len() != parts.len() {
                return Err(sql_err(format!("sub-select returns {} columns - expected {}", plan.names.len(), parts.len())));
            }
            // Each part with its column of the compound's last SELECT (exprINAffinity,
            // sqlite3BinaryCompareCollSeq).
            let cmps = tparts.iter().enumerate().map(|(i, t)| cmp_for(t.aff, plan.last_affs[i], t.coll.map(|c| c.0).or(plan.last_colls[i]).unwrap_or(Coll::Binary))).collect();
            typed(CE::InRow(tparts.into_iter().map(|t| t.e).collect(), plan, *not, cmps, RefCell::new(None)))
        })
    }

    fn expr_raise(&mut self, e: &Expr, cx: &Cx) -> Result<Typed> {
        let Expr::Raise(k, m) = e else { unreachable!() };
        Ok({
            if self.db.in_trigger.get() == 0 {
                return Err(sql_err("RAISE() may only be used within a trigger-program"));
            }
            let m = match m {
                Some(m) => Some(Box::new(self.expr(m, cx)?.e)),
                None => None,
            };
            typed(CE::Raise(*k, m))
        })
    }
}

enum Res {
    Found(Typed),
    Alias(String, Expr),
    Missing,
}

fn agg_name(e: &Expr) -> String {
    match e {
        Expr::Func { name, args, star, .. } if func::is_aggregate(name, args.len(), *star) => name.clone(),
        Expr::Func { args, .. } => args.iter().find(|a| has_agg(a)).map(agg_name).unwrap_or_default(),
        Expr::Unary(_, a) | Expr::Cast(a, _) | Expr::Collate(a, _) => agg_name(a),
        Expr::Bin(_, a, b) | Expr::Is { l: a, r: b, .. } => {
            if has_agg(a) {
                agg_name(a)
            } else {
                agg_name(b)
            }
        }
        _ => "count".into(),
    }
}

/// An argument of a JSON function that takes JSON from another one (json_array(json('[1]'))):
/// marked so it goes in as JSON, as SQLite's subtype makes it (see sql/json.rs).
fn json_arg(name: &str, a: &Expr, e: CE) -> CE {
    let from_json = matches!(a, Expr::Func { name: f, .. } if super::json::makes_json(f));
    if from_json && super::json::takes_json(name) {
        CE::Func("json_sub".into(), vec![e])
    } else {
        e
    }
}

fn probe_arity(name: &str, n: usize) -> Result<()> {
    let ok = match name {
        "abs" | "length" | "char_length" | "character_length" | "octet_length" | "lower" | "upper" | "lcase" | "ucase" | "hex" | "quote" | "typeof" | "sign" | "unicode" | "zeroblob" | "likely" | "unlikely" | "randomblob" => n == 1,
        "ifnull" | "nullif" | "glob" | "instr" | "likelihood" | "left" | "right" | "timediff" => n == 2,
        "replace" => n == 3,
        // iif(X, Y) is iif(X, Y, NULL); more arguments are pairs, as CASE (SQLite 3.48+).
        "iif" => n >= 2,
        "coalesce" => n >= 2,
        "max" | "min" => n >= 2,
        "substr" | "substring" | "mid" => n == 2 || n == 3,
        "trim" | "ltrim" | "rtrim" | "round" | "unhex" => n == 1 || n == 2,
        "like" => n == 2 || n == 3,
        "random" => n == 0,
        "concat" => n >= 1,
        "concat_ws" => n >= 2,
        n2 if super::vector::is_vec(n2) => super::vector::arity_ok(n2, n),

        _ => true,
    };
    if ok {
        Ok(())
    } else {
        Err(sql_err(format!("wrong number of arguments to function {name}()")))
    }
}

/// What kinds of value an expression may give (sqlite3ExprDataType): 1 a number, 2 text, 4 a
/// blob; 0 only NULL.
fn data_type(e: &CE, aff: Option<Affinity>) -> u8 {
    let by_aff = |a: Option<Affinity>| match a {
        Some(Affinity::Integer | Affinity::Real | Affinity::Numeric) => 0x05,
        Some(Affinity::Text) => 0x06,
        _ => 0x07,
    };
    match e {
        CE::Lit(Value::Null) => 0,
        CE::Lit(Value::Text(_)) => 0x02,
        CE::Lit(Value::Blob(_)) => 0x04,
        CE::Bin(BinOp::Concat, ..) => 0x06,
        CE::Param(_) | CE::Func(..) | CE::Agg(_) => 0x07,
        CE::Col { .. } | CE::Scalar(..) | CE::Cast(..) => by_aff(aff),
        CE::Unary(UnOp::Pos, a) => data_type(a, None),
        CE::Case { whens, otherwise, .. } => whens.iter().fold(otherwise.as_deref().map_or(0, |o| data_type(o, None)), |m, (_, t, _)| m | data_type(t, None)),
        _ => 0x01,
    }
}

/// A compound's column `i` as sqlite3SubqueryColumnTypes types it: the affinity of the first
/// arm that has one; then TEXT that another arm may give a number in, or a number another arm
/// may give text in, is BLOB.
fn compound_affinity(arms: &[Vec<(Option<Affinity>, u8, bool)>], i: usize) -> Option<Affinity> {
    let get = |k: usize| arms[k].get(i).copied().unwrap_or((None, 0x07, false));
    let mut k = 0;
    let mut m = 0u8;
    let mut aff = get(0).0;
    while aff.is_none() && k + 1 < arms.len() {
        m |= get(k).1;
        k += 1;
        aff = get(k).0;
    }
    let a = aff?;
    if a != Affinity::Blob && (k + 1 < arms.len() || k != 0) {
        for j in k + 1..arms.len() {
            m |= get(j).1;
        }
        if a == Affinity::Text && m & 0x01 != 0 {
            return Some(Affinity::Blob);
        }
        if a != Affinity::Text && m & 0x02 != 0 {
            return Some(Affinity::Blob);
        }
        // A CAST in the first arm: SQLITE_AFF_FLEXNUM, numeric in every comparison.
        if a != Affinity::Text && get(0).2 {
            return Some(Affinity::Numeric);
        }
    }
    Some(a)
}

/// "1st", "2nd", "3rd", "4th" ... as SQLite's %r writes them.
fn ordinal(n: usize) -> String {
    let suffix = match (n % 100, n % 10) {
        (11..=13, _) => "th",
        (_, 1) => "st",
        (_, 2) => "nd",
        (_, 3) => "rd",
        _ => "th",
    };
    format!("{n}{suffix}")
}

/// The least depth of the columns an expression reads (its subqueries not looked into).
fn least_depth(e: &CE) -> Option<usize> {
    let mut m: Option<usize> = None;
    let mut put = |d: usize, m: &mut Option<usize>| *m = Some(m.map_or(d, |x| x.min(d)));
    fn go(e: &CE, m: &mut Option<usize>, put: &mut dyn FnMut(usize, &mut Option<usize>)) {
        match e {
            CE::Col { depth, .. } => put(*depth, m),
            CE::Unary(_, a) | CE::Cast(a, _) => go(a, m, put),
            CE::Bin(_, a, b, _) | CE::Is(a, b, ..) => {
                go(a, m, put);
                go(b, m, put);
            }
            CE::Between(a, b, c, ..) => {
                go(a, m, put);
                go(b, m, put);
                go(c, m, put);
            }
            CE::InList(a, list, _) => {
                go(a, m, put);
                for (x, _) in list {
                    go(x, m, put);
                }
            }
            CE::InSub(a, ..) => go(a, m, put),
            CE::InRow(parts, ..) | CE::Func(_, parts) => {
                for a in parts {
                    go(a, m, put);
                }
            }
            CE::Like { e, pat, esc, .. } => {
                go(e, m, put);
                go(pat, m, put);
                if let Some(x) = esc {
                    go(x, m, put);
                }
            }
            CE::Case { base, whens, otherwise } => {
                if let Some(b) = base {
                    go(b, m, put);
                }
                for (a, b, _) in whens {
                    go(a, m, put);
                    go(b, m, put);
                }
                if let Some(o) = otherwise {
                    go(o, m, put);
                }
            }
            _ => {}
        }
    }
    go(e, &mut m, &mut put);
    m
}

fn coll_name(c: Coll) -> &'static str {
    match c {
        Coll::Binary => "BINARY",
        Coll::NoCase => "NOCASE",
        Coll::RTrim => "RTRIM",
        Coll::Thai => "THAI",
    }
}

/// A collation written with COLLATE somewhere in an expression (which carries up through it).
fn explicit(t: &Typed) -> Option<Coll> {
    match t.coll {
        Some((c, true)) => Some(c),
        _ => None,
    }
}

/// The collation of a comparison: COLLATE written on the left, then the right, then the left
/// column's, then the right column's.
fn pick_coll(a: &Typed, b: &Typed) -> Coll {
    match (a.coll, b.coll) {
        (Some((c, true)), _) => c,
        (_, Some((c, true))) => c,
        (Some((c, false)), _) => c,
        (_, Some((c, false))) => c,
        _ => Coll::Binary,
    }
}

/// Keys used by an access path are compiled again from the same expression - CE has caches and
/// isn't Clone, so a key is rebuilt from its parts.
fn keyable(e: &CE) -> bool {
    match e {
        CE::Lit(_) | CE::Param(_) | CE::Col { .. } => true,
        CE::Scalar(p, _) => !p.correlated,
        CE::Unary(_, a) | CE::Cast(a, _) => keyable(a),
        CE::Bin(_, a, b, _) => keyable(a) && keyable(b),
        CE::Func(n, args) => !matches!(n.as_str(), "random" | "randomblob") && args.iter().all(keyable),
        _ => false,
    }
}

fn clone_key(e: &CE) -> Result<CE> {
    Ok(match e {
        CE::Lit(v) => CE::Lit(v.clone()),
        CE::Param(n) => CE::Param(*n),
        CE::Col { depth, idx } => CE::Col { depth: *depth, idx: *idx },
        CE::Unary(op, a) => CE::Unary(*op, Box::new(clone_key(a)?)),
        CE::Bin(op, a, b, c) => CE::Bin(*op, Box::new(clone_key(a)?), Box::new(clone_key(b)?), *c),
        CE::Cast(a, t) => CE::Cast(Box::new(clone_key(a)?), t.clone()),
        CE::Func(n, args) => CE::Func(n.clone(), args.iter().map(clone_key).collect::<Result<_>>()?),
        CE::Scalar(p, _) => CE::Scalar(p.clone(), RefCell::new(None)),
        _ => unreachable!("only keyable expressions are seek keys"),
    })
}

// ---------------------------------------------------------------- running

struct Env<'a> {
    row: &'a [Value],
    aggs: &'a [Value],
    outer: Option<&'a Env<'a>>,
    params: &'a [Value],
}

type Emit<'e> = dyn FnMut(Vec<Value>) -> Result<bool> + 'e;

pub(crate) struct Runner<'d> {
    db: &'d Database,
    /// This run's number: subquery results kept in the plan count only when made in this run.
    run: u64,
    /// count(*) over an index seek: the next index level only counts the entries in range,
    /// with no row filled. Taken (and so turned off) as that level starts.
    counting: Cell<bool>,
    counted: Cell<u64>,
    /// Top-N sort pre-filter on the leading ORDER BY column: `(col_idx, SortSpec, single_key)` and
    /// the current `k`-th worst value, both taken as the outer table scan starts.
    top_raw: Cell<Option<(usize, SortSpec, bool)>>,
    top_worst: RefCell<Option<Rc<RefCell<Option<Value>>>>>,
    /// The attached databases as the run began (slots 2, 3, ...): the run's scans borrow their
    /// pagers from here, so a DETACH meanwhile frees nothing still read (docs/attach.md).
    pin: Vec<Rc<Database>>,
}

static RUNS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

fn rowid_key(v: Value) -> Option<i64> {
    match apply_affinity(v, Affinity::Numeric) {
        Value::Integer(i) => Some(i),
        Value::Real(r) if r.fract() == 0.0 && r.abs() < 9.2e18 => Some(r as i64),
        _ => None,
    }
}

impl<'d> Runner<'d> {
    pub(crate) fn new(db: &'d Database) -> Runner<'d> {
        Runner {
            db,
            run: RUNS.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            counting: Cell::new(false),
            counted: Cell::new(0),
            top_raw: Cell::new(None),
            top_worst: RefCell::new(None),
            pin: db.attached_dbs(),
        }
    }

    #[inline]
    fn light(db: &'d Database) -> Runner<'d> {
        Runner {
            db,
            run: 0,
            counting: Cell::new(false),
            counted: Cell::new(0),
            top_raw: Cell::new(None),
            top_worst: RefCell::new(None),
            pin: db.attached_dbs(),
        }
    }

    /// The pages of a table's database: main's, temp's or an attached one's, whose read is begun
    /// for the statement (held until the connection's own read ends).
    fn pager(&self, t: &Table) -> Result<&crate::file::pager::Pager> {
        // An attached file asked something itself (`PRAGMA aux.integrity_check`): its tables
        // carry its slot in the connection that attached it, and are its own.
        if t.db < 2 || t.db == self.db.slot() {
            return Ok(self.db.pager_for(t.temp));
        }
        let a = self.pin.get(t.db as usize - 2).ok_or_else(|| sql_err(format!("no such table: {}", t.name)))?;
        self.db.read_attached(a)?;
        Ok(a.pager())
    }

    fn eval(&self, e: &CE, env: &Env) -> Result<Value> {
        crate::stack::check()?;
        match e {
            CE::Lit(v) => Ok(v.clone()),
            CE::Raise(..) => self.eval_raise(e, env),
            CE::Param(n) => Ok(env.params.get(*n).cloned().unwrap_or(Value::Null)),
            CE::Col { depth, idx } => {
                let mut en = env;
                for _ in 0..*depth {
                    en = en.outer.expect("resolved against an outer query");
                }
                Ok(en.row.get(*idx).cloned().unwrap_or(Value::Null))
            }
            CE::Agg(i) => Ok(env.aggs.get(*i).cloned().unwrap_or(Value::Null)),
            CE::Unary(..) => self.eval_unary(e, env),
            CE::Bin(op, a, b, cmp) => self.binary(*op, a, b, cmp, env),
            CE::Is(..) => self.eval_is(e, env),
            CE::Between(..) => self.eval_between(e, env),
            CE::InList(..) => self.eval_in_list(e, env),
            CE::InSub(..) => self.eval_in_sub(e, env),
            CE::InRow(..) => self.eval_in_row(e, env),
            CE::Like { .. } => self.eval_like(e, env),
            CE::Case { .. } => self.eval_case(e, env),
            CE::Cast(a, ty) => Ok(cast(&self.eval(a, env)?, ty)),
            CE::Func(..) => self.eval_func(e, env),
            CE::Exists(..) => self.eval_exists(e, env),
            CE::Scalar(..) => self.eval_scalar(e, env),
        }
    }

    fn eval_raise<'a>(&self, e: &'a CE, env: &Env<'a>) -> Result<Value> {
        let CE::Raise(k, m) = e else { unreachable!() };
        use super::trigger::{FAIL, IGNORE, ROLLBACK};
        // OP_Halt's message: the expression's value as text (NULL: none).
        let m = match m {
            Some(m) => super::convert::to_text(&self.eval(m, env)?).unwrap_or_default(),
            None => String::new(),
        };
        return Err(Error::Sql(match k {
            RaiseKind::Ignore => IGNORE.to_string(),
            RaiseKind::Rollback => format!("{ROLLBACK}{m}"),
            RaiseKind::Abort => m,
            RaiseKind::Fail => format!("{FAIL}{m}"),
        }));
    }

    fn eval_unary<'a>(&self, e: &'a CE, env: &Env<'a>) -> Result<Value> {
        let CE::Unary(op, a) = e else { unreachable!() };
        Ok({
            let v = self.eval(a, env)?;
            match op {
                UnOp::Pos => v,
                UnOp::Neg => match numeric(&v) {
                    Value::Integer(i) => i.checked_neg().map_or(Value::Real(-(i as f64)), Value::Integer),
                    Value::Real(r) => Value::Real(-r),
                    _ => Value::Null,
                },
                UnOp::Not => match truth(&v) {
                    None => Value::Null,
                    Some(b) => Value::Integer(!b as i64),
                },
                UnOp::BitNot => to_int(&v).map_or(Value::Null, |i| Value::Integer(!i)),
            }
        })
    }

    fn eval_is<'a>(&self, e: &'a CE, env: &Env<'a>) -> Result<Value> {
        let CE::Is(a, b, not, cmp) = e else { unreachable!() };
        Ok({
            let (x, y) = (conv_cow(self.eval_cow(a, env)?, cmp.l), conv_cow(self.eval_cow(b, env)?, cmp.r));
            let (x, y) = (&*x, &*y);
            let same = match (&x, &y) {
                (Value::Null, Value::Null) => true,
                (Value::Null, _) | (_, Value::Null) => false,
                _ => compare(x, y, cmp.coll) == Ordering::Equal,
            };
            Value::Integer((same != *not) as i64)
        })
    }

    fn eval_between<'a>(&self, e: &'a CE, env: &Env<'a>) -> Result<Value> {
        let CE::Between(x, lo, hi, not, c1, c2) = e else { unreachable!() };
        Ok({
            let v = self.eval_cow(x, env)?;
            let l = self.eval_cow(lo, env)?;
            let h = self.eval_cow(hi, env)?;
            let ge = cmp_op(BinOp::Ge, &conv_cow(Cow::Borrowed(&*v), c1.l), &conv_cow(l, c1.r), c1.coll);
            let le = cmp_op(BinOp::Le, &conv_cow(Cow::Borrowed(&*v), c2.l), &conv_cow(h, c2.r), c2.coll);
            let r = and3(ge, le);
            if *not {
                r.map(|b| !b)
            } else {
                r
            }
            .map_or(Value::Null, |b| Value::Integer(b as i64))
        })
    }

    fn eval_in_list<'a>(&self, e: &'a CE, env: &Env<'a>) -> Result<Value> {
        let CE::InList(x, list, not) = e else { unreachable!() };
        Ok({
            let v = self.eval_cow(x, env)?;
            if list.is_empty() {
                return Ok(Value::Integer(*not as i64));
            }
            if matches!(*v, Value::Null) {
                return Ok(Value::Null);
            }
            let mut saw_null = false;
            for (item, cmp) in list {
                let iv = self.eval_cow(item, env)?;
                let (a, b) = (conv_cow(Cow::Borrowed(&*v), cmp.l), conv_cow(iv, cmp.r));
                if matches!(*b, Value::Null) {
                    saw_null = true;
                } else if compare(&a, &b, cmp.coll) == Ordering::Equal {
                    return Ok(Value::Integer(!*not as i64));
                }
            }
            if saw_null {
                Value::Null
            } else {
                Value::Integer(*not as i64)
            }
        })
    }

    fn eval_in_sub<'a>(&self, e: &'a CE, env: &Env<'a>) -> Result<Value> {
        let CE::InSub(x, plan, not, cmp, cache) = e else { unreachable!() };
        Ok({
            let v = self.eval(x, env)?;
            let cached = cache.borrow().as_ref().filter(|(run, _)| *run == self.run).map(|(_, c)| c.clone());
            let vals = match cached {
                Some(c) => c,
                None => {
                    let mut out = Vec::new();
                    self.run_select(plan, Some(env), env.params, &mut |r| {
                        out.push(r.into_iter().next().unwrap_or(Value::Null));
                        Ok(true)
                    })?;
                    let out = Rc::new(out);
                    if !plan.correlated {
                        *cache.borrow_mut() = Some((self.run, out.clone()));
                    }
                    out
                }
            };
            if vals.is_empty() {
                return Ok(Value::Integer(*not as i64));
            }
            if matches!(v, Value::Null) {
                return Ok(Value::Null);
            }
            let mut saw_null = false;
            for iv in vals.iter() {
                let (a, b) = (conv_cow(Cow::Borrowed(&v), cmp.l), conv_cow(Cow::Borrowed(iv), cmp.r));
                if matches!(*b, Value::Null) {
                    saw_null = true;
                } else if compare(&a, &b, cmp.coll) == Ordering::Equal {
                    return Ok(Value::Integer(!*not as i64));
                }
            }
            if saw_null {
                Value::Null
            } else {
                Value::Integer(*not as i64)
            }
        })
    }

    fn eval_in_row<'a>(&self, e: &'a CE, env: &Env<'a>) -> Result<Value> {
        let CE::InRow(parts, plan, not, cmps, cache) = e else { unreachable!() };
        Ok({
            let cached = cache.borrow().as_ref().filter(|(run, _)| *run == self.run).map(|(_, c)| c.clone());
            let rows = match cached {
                Some(c) => c,
                None => {
                    let mut out = Vec::new();
                    self.run_select(plan, Some(env), env.params, &mut |r| {
                        out.push(r);
                        Ok(true)
                    })?;
                    let out = Rc::new(out);
                    if !plan.correlated {
                        *cache.borrow_mut() = Some((self.run, out.clone()));
                    }
                    out
                }
            };
            if rows.is_empty() {
                return Ok(Value::Integer(*not as i64));
            }
            let lhs = parts.iter().map(|p| self.eval(p, env)).collect::<Result<Vec<_>>>()?;
            // Any row equal: true; else any row that might be (a NULL where no part
            // differs): NULL; else false.
            let mut saw_null = false;
            for r in rows.iter() {
                let mut eq = Some(true);
                for (i, cmp) in cmps.iter().enumerate() {
                    let (a, b) = (conv(lhs[i].clone(), cmp.l), conv(r.get(i).cloned().unwrap_or(Value::Null), cmp.r));
                    if matches!(a, Value::Null) || matches!(b, Value::Null) {
                        eq = None;
                    } else if compare(&a, &b, cmp.coll) != Ordering::Equal {
                        eq = Some(false);
                        break;
                    }
                }
                match eq {
                    Some(true) => return Ok(Value::Integer(!*not as i64)),
                    None => saw_null = true,
                    Some(false) => {}
                }
            }
            if saw_null {
                Value::Null
            } else {
                Value::Integer(*not as i64)
            }
        })
    }

    fn eval_like<'a>(&self, e: &'a CE, env: &Env<'a>) -> Result<Value> {
        let CE::Like { e, pat, esc, not, glob } = e else { unreachable!() };
        Ok({
            let s = self.eval_cow(e, env)?;
            let p = self.eval_cow(pat, env)?;
            // The pattern's length first, as likeFunc checks it (a NULL counts 0 bytes).
            if !matches!(*p, Value::Null) {
                func::pattern_ok(&text_cow(&p))?;
            }
            let esc_v = match esc {
                Some(x) => Some(self.eval(x, env)?),
                None => None,
            };
            if matches!(*s, Value::Null) || matches!(*p, Value::Null) || matches!(esc_v, Some(Value::Null)) {
                return Ok(Value::Null);
            }
            let esc_c = match &esc_v {
                Some(v) => {
                    let t = to_text(v).unwrap_or_default();
                    let mut cs = t.chars();
                    match (cs.next(), cs.next()) {
                        (Some(c), None) => Some(c),
                        _ => return Err(sql_err("ESCAPE expression must be a single character")),
                    }
                }
                None => None,
            };
            let (s, p) = (text_cow(&s), text_cow(&p));
            let m = if *glob { func::glob(&p, &s) } else { func::like(&p, &s, esc_c) };
            Value::Integer((m != *not) as i64)
        })
    }

    fn eval_case<'a>(&self, e: &'a CE, env: &Env<'a>) -> Result<Value> {
        let CE::Case { base, whens, otherwise } = e else { unreachable!() };
        Ok({
            let b = match base {
                Some(b) => Some(self.eval(b, env)?),
                None => None,
            };
            for (w, t, cmp) in whens {
                let wv = self.eval(w, env)?;
                let hit = match &b {
                    Some(bv) => {
                        let (x, y) = (conv(bv.clone(), cmp.l), conv(wv, cmp.r));
                        !matches!(x, Value::Null) && !matches!(y, Value::Null) && compare(&x, &y, cmp.coll) == Ordering::Equal
                    }
                    None => truth(&wv) == Some(true),
                };
                if hit {
                    return self.eval(t, env);
                }
            }
            match otherwise {
                Some(o) => self.eval(o, env)?,
                None => Value::Null,
            }
        })
    }

    fn eval_func<'a>(&self, e: &'a CE, env: &Env<'a>) -> Result<Value> {
        let CE::Func(name, args) = e else { unreachable!() };
        Ok({
            // min(), max() and nullif() with a collation (see `expr`).
            if let Some((base, cn)) = name.split_once(':') {
                let coll = Coll::from_name(cn).unwrap_or(Coll::Binary);
                let vals = args.iter().map(|a| self.eval(a, env)).collect::<Result<Vec<_>>>()?;
                if base == "nullif" {
                    return Ok(if compare(&vals[0], &vals[1], coll) == Ordering::Equal { Value::Null } else { vals[0].clone() });
                }
                if vals.iter().any(|v| matches!(v, Value::Null)) {
                    return Ok(Value::Null);
                }
                let mut best = &vals[0];
                for v in &vals[1..] {
                    // minmaxFunc: min() takes the last of equal values, max() the first.
                    let o = compare(v, best, coll);
                    if (base == "max" && o == Ordering::Greater) || (base == "min" && o != Ordering::Greater) {
                        best = v;
                    }
                }
                return Ok(best.clone());
            }
            // Short-circuit the ones that choose.
            match name.as_str() {
                // The connection's counters (sqlite3_changes, _total_changes,
                // _last_insert_rowid).
                "changes" if args.is_empty() => return Ok(Value::Integer(self.db.changes.get())),
                "total_changes" if args.is_empty() => return Ok(Value::Integer(self.db.total_changes.get())),
                "last_insert_rowid" if args.is_empty() => return Ok(Value::Integer(self.db.last_rowid.get())),
                "coalesce" | "ifnull" => {
                    for a in args {
                        let v = self.eval(a, env)?;
                        if !matches!(v, Value::Null) {
                            return Ok(v);
                        }
                    }
                    return Ok(Value::Null);
                }
                "iif" if args.len() >= 2 => {
                    // Condition and value pairs, then what is left (an ELSE) or NULL.
                    let mut i = 0;
                    while i + 1 < args.len() {
                        if truth(&self.eval(&args[i], env)?) == Some(true) {
                            return self.eval(&args[i + 1], env);
                        }
                        i += 2;
                    }
                    return if i < args.len() { self.eval(&args[i], env) } else { Ok(Value::Null) };
                }
                _ => {}
            }
            // The everyday text functions read their arguments in place; up to 3 arguments stay
            // on the stack so hot loops (typeof, length, substr, lower, upper) never touch the heap.
            if func::has_ref(name) {
                match args.as_slice() {
                    [] => {
                        if let Some(r) = func::call_ref(name, &[]) {
                            return r;
                        }
                        return func::call(name, &[]);
                    }
                    [a] => {
                        let c0 = self.eval_cow(a, env)?;
                        if let Some(r) = func::call_ref(name, &[&*c0]) {
                            return r;
                        }
                        return func::call(name, &[c0.into_owned()]);
                    }
                    [a, b] => {
                        let c0 = self.eval_cow(a, env)?;
                        let c1 = self.eval_cow(b, env)?;
                        if let Some(r) = func::call_ref(name, &[&*c0, &*c1]) {
                            return r;
                        }
                        return func::call(name, &[c0.into_owned(), c1.into_owned()]);
                    }
                    [a, b, c] => {
                        let c0 = self.eval_cow(a, env)?;
                        let c1 = self.eval_cow(b, env)?;
                        let c2 = self.eval_cow(c, env)?;
                        if let Some(r) = func::call_ref(name, &[&*c0, &*c1, &*c2]) {
                            return r;
                        }
                        return func::call(name, &[c0.into_owned(), c1.into_owned(), c2.into_owned()]);
                    }
                    _ => {}
                }
                let cows = args.iter().map(|a| self.eval_cow(a, env)).collect::<Result<Vec<_>>>()?;
                let refs: Vec<&Value> = cows.iter().map(|c| &**c).collect();
                if let Some(r) = func::call_ref(name, &refs) {
                    return r;
                }
                let vals: Vec<Value> = cows.into_iter().map(Cow::into_owned).collect();
                return func::call(name, &vals);
            }
            match args.as_slice() {
                [] => func::call(name, &[])?,
                [a] => func::call(name, &[self.eval(a, env)?])?,
                [a, b] => func::call(name, &[self.eval(a, env)?, self.eval(b, env)?])?,
                [a, b, c] => func::call(name, &[self.eval(a, env)?, self.eval(b, env)?, self.eval(c, env)?])?,
                _ => {
                    let vals = args.iter().map(|a| self.eval(a, env)).collect::<Result<Vec<_>>>()?;
                    func::call(name, &vals)?
                }
            }
        })
    }

    fn eval_exists<'a>(&self, e: &'a CE, env: &Env<'a>) -> Result<Value> {
        let CE::Exists(plan, cache) = e else { unreachable!() };
        Ok({
            if let Some((run, b)) = *cache.borrow() {
                if run == self.run {
                    return Ok(Value::Integer(b as i64));
                }
            }
            let mut any = false;
            self.run_select(plan, Some(env), env.params, &mut |_| {
                any = true;
                Ok(false)
            })?;
            if !plan.correlated {
                *cache.borrow_mut() = Some((self.run, any));
            }
            Value::Integer(any as i64)
        })
    }

    fn eval_scalar<'a>(&self, e: &'a CE, env: &Env<'a>) -> Result<Value> {
        let CE::Scalar(plan, cache) = e else { unreachable!() };
        Ok({
            if let Some(v) = cache.borrow().as_ref().filter(|(run, _)| *run == self.run).map(|(_, v)| v.clone()) {
                return Ok(v);
            }
            let mut first = Value::Null;
            self.run_select(plan, Some(env), env.params, &mut |r| {
                first = r.into_iter().next().unwrap_or(Value::Null);
                Ok(false)
            })?;
            if !plan.correlated {
                *cache.borrow_mut() = Some((self.run, first.clone()));
            }
            first
        })
    }

    /// An expression's value without copying it when it is a column, a literal or a parameter.
    fn eval_cow<'a>(&self, e: &'a CE, env: &Env<'a>) -> Result<Cow<'a, Value>> {
        Ok(match e {
            CE::Lit(v) => Cow::Borrowed(v),
            CE::Param(n) => env.params.get(*n).map_or(Cow::Owned(Value::Null), Cow::Borrowed),
            CE::Col { depth, idx } => {
                let mut en: &Env<'a> = env;
                for _ in 0..*depth {
                    en = en.outer.expect("resolved against an outer query");
                }
                en.row.get(*idx).map_or(Cow::Owned(Value::Null), Cow::Borrowed)
            }
            e => Cow::Owned(self.eval(e, env)?),
        })
    }

    fn binary<'a>(&self, op: BinOp, a: &'a CE, b: &'a CE, cmp: &Cmp, env: &Env<'a>) -> Result<Value> {
        let bool_v = |b: Option<bool>| b.map_or(Value::Null, |b| Value::Integer(b as i64));
        match op {
            BinOp::And => {
                let x = truth(&self.eval(a, env)?);
                if x == Some(false) {
                    return Ok(Value::Integer(0));
                }
                let y = truth(&self.eval(b, env)?);
                return Ok(bool_v(and3(x, y)));
            }
            BinOp::Or => {
                let x = truth(&self.eval(a, env)?);
                if x == Some(true) {
                    return Ok(Value::Integer(1));
                }
                let y = truth(&self.eval(b, env)?);
                return Ok(bool_v(match (x, y) {
                    (_, Some(true)) => Some(true),
                    (Some(false), Some(false)) => Some(false),
                    _ => None,
                }));
            }
            _ => {}
        }
        let x = self.eval_cow(a, env)?;
        let y = self.eval_cow(b, env)?;
        Self::binary_values(op, x, y, cmp)
    }

    /// A binary operator (not AND / OR) on its two values: apart from `binary`, so the frame that
    /// stays on the stack while the sides are worked out holds only what they need.
    fn binary_values(op: BinOp, x: Cow<'_, Value>, y: Cow<'_, Value>, cmp: &Cmp) -> Result<Value> {
        let bool_v = |b: Option<bool>| b.map_or(Value::Null, |b| Value::Integer(b as i64));
        if matches!(op, BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge) {
            // Most comparisons need no affinity (a literal's was applied when compiled).
            if cmp.l.is_none() && cmp.r.is_none() {
                return Ok(bool_v(cmp_op(op, &x, &y, cmp.coll)));
            }
            return Ok(bool_v(cmp_op(op, &conv_cow(x, cmp.l), &conv_cow(y, cmp.r), cmp.coll)));
        }
        if matches!(*x, Value::Null) || matches!(*y, Value::Null) {
            return Ok(Value::Null);
        }
        Ok(match op {
            BinOp::Concat => {
                // Text sides borrowed, not copied first: one string made, of the right size.
                fn side(v: &Value) -> Cow<'_, str> {
                    match v {
                        Value::Text(s) => Cow::Borrowed(s.as_str()),
                        v => Cow::Owned(to_text(v).unwrap_or_default()),
                    }
                }
                let (l, r) = (side(&x), side(&y));
                // SQLITE_MAX_LENGTH, before the joined text is made.
                if l.len() + r.len() > func::MAX_LENGTH {
                    return Err(sql_err("string or blob too big"));
                }
                let mut out = String::with_capacity(l.len() + r.len());
                out.push_str(&l);
                out.push_str(&r);
                Value::Text(out)
            }
            BinOp::BitAnd | BinOp::BitOr | BinOp::Shl | BinOp::Shr => {
                let (i, j) = (to_int(&x).unwrap_or(0), to_int(&y).unwrap_or(0));
                Value::Integer(match op {
                    BinOp::BitAnd => i & j,
                    BinOp::BitOr => i | j,
                    _ => {
                        let (left, n) = if (op == BinOp::Shl) == (j >= 0) { (true, j.unsigned_abs()) } else { (false, j.unsigned_abs()) };
                        if n >= 64 {
                            if left || i >= 0 {
                                0
                            } else {
                                -1
                            }
                        } else if left {
                            i << n
                        } else {
                            i >> n
                        }
                    }
                })
            }
            BinOp::Rem => match (numeric(&x), numeric(&y)) {
                (Value::Integer(i), Value::Integer(j)) => arith(op, Value::Integer(i), Value::Integer(j)),
                // Otherwise SQLite takes each operand's integer as sqlite3_value_int64 gives it
                // (text by its leading digits), and the answer is a real.
                _ => match (to_int(&x).unwrap_or(0), to_int(&y).unwrap_or(0)) {
                    (_, 0) => Value::Null,
                    (i, j) => Value::Real(i.checked_rem(j).unwrap_or(0) as f64),
                },
            },
            _ => arith(op, numeric(&x), numeric(&y)),
        })
    }

    /// Runs a whole SELECT, pushing each result row to `emit` until it returns false.
    /// A recursive CTE's rows (see RecPlan), all of them.
    fn recursive(&self, rp: &RecPlan, outer: Option<&Env>, params: &[Value]) -> Result<Vec<Vec<Value>>> {
        let mut out = Vec::new();
        self.recursive_each(rp, outer, params, &mut |r| {
            out.push(r);
            Ok(true)
        })?;
        Ok(out)
    }

    /// A recursive CTE's rows handed to `f` one by one as they come off the queue, each before
    /// the recursive parts run for it, until `f` says stop (false, then returned): what SQLite
    /// gets by running the CTE as a co-routine of the query that reads it, so a query's LIMIT
    /// ends a CTE that has no end of its own.
    fn recursive_each(&self, rp: &RecPlan, outer: Option<&Env>, params: &[Value], f: &mut dyn FnMut(Vec<Value>) -> Result<bool>) -> Result<bool> {
        let env = Env { row: &[], aggs: &[], outer, params };
        let count = |e: &Option<CE>| -> Result<Option<i64>> {
            Ok(match e {
                Some(e) => to_int(&self.eval(e, &env)?),
                None => None,
            })
        };
        // A negative LIMIT is none, as in SQLite.
        let limit = count(&rp.limit)?.filter(|&n| n >= 0);
        let mut skip = count(&rp.offset)?.unwrap_or(0).max(0);
        let mut seen: BTreeSet<Key> = BTreeSet::new();
        let mut queue: std::collections::VecDeque<Vec<Value>> = std::collections::VecDeque::new();
        let union_all = rp.union_all;
        let colls = rp.colls.clone();
        let mut add = |r: Vec<Value>, queue: &mut std::collections::VecDeque<Vec<Value>>| {
            if union_all || seen.insert(Key { vals: r.clone(), colls: colls.clone() }) {
                queue.push_back(r);
            }
        };
        let mut first = Vec::new();
        self.run_select(&rp.init, outer, params, &mut |r| {
            first.push(r);
            Ok(true)
        })?;
        for r in first {
            add(r, &mut queue);
        }
        if limit == Some(0) {
            return Ok(true);
        }
        let mut given = 0i64;
        while let Some(row) = queue.pop_front() {
            // Rows made in memory read no page: the time limit is checked here too.
            self.db.pager().tick()?;
            if skip > 0 {
                skip -= 1;
            } else {
                given += 1;
                if !f(row.clone())? {
                    return Ok(false);
                }
                if limit.is_some_and(|l| given >= l) {
                    break;
                }
            }
            *rp.queue.borrow_mut() = Rc::new(vec![row]);
            for step in &rp.steps {
                let mut made = Vec::new();
                self.run_select(step, outer, params, &mut |r| {
                    made.push(r);
                    Ok(true)
                })?;
                for r in made {
                    add(r, &mut queue);
                }
            }
        }
        Ok(true)
    }

    fn run_select(&self, p: &SelPlan, outer: Option<&Env>, params: &[Value], emit: &mut Emit) -> Result<()> {
        let no_row: [Value; 0] = [];
        let env = Env { row: &no_row, aggs: &[], outer, params };
        let limit = match &p.limit {
            Some(e) => match apply_affinity(self.eval(e, &env)?, Affinity::Numeric) {
                Value::Integer(i) => Some(i),
                _ => return Err(sql_err("datatype mismatch")),
            },
            None => None,
        };
        let offset = match &p.offset {
            Some(e) => match apply_affinity(self.eval(e, &env)?, Affinity::Numeric) {
                Value::Integer(i) => i.max(0),
                _ => return Err(sql_err("datatype mismatch")),
            },
            None => 0,
        };
        let limit = limit.filter(|l| *l >= 0);
        if limit == Some(0) {
            return Ok(());
        }
        let mut skipped = 0i64;
        let mut sent = 0i64;
        let mut push = |row: Vec<Value>, emit: &mut Emit| -> Result<bool> {
            if skipped < offset {
                skipped += 1;
                return Ok(true);
            }
            sent += 1;
            let more = emit(row)?;
            Ok(more && limit.is_none_or(|l| sent < l))
        };
        if p.cores.len() == 1 && p.sort.is_empty() {
            let core = &p.cores[0].1;
            self.run_core(core, outer, params, None, &mut |row, _| push(row, emit))?;
            return Ok(());
        }
        if p.cores.len() == 1 {
            let core = &p.cores[0].1;
            // With a LIMIT, only the first offset + limit rows in order are ever needed.
            let keep = limit.map(|l| (l + offset) as usize);
            let small = keep.filter(|&k| k <= 10_000);
            let top: RefCell<Vec<(Vec<Value>, Vec<Value>)>> = RefCell::new(Vec::new());
            let by_keys = |a: &[Value], b: &[Value]| cmp_keys(a, b, &p.sort);
            let mut sorter = super::spill::Sorter::new(self.db.temp_memory(), &by_keys).sealed(self.db.pager().codec().is_some())?;
            // Top N: a row whose sort keys can't be among the first N is turned away before its
            // result columns are even worked out.
            let want = |keys: &[Value]| -> bool {
                let rows = top.borrow();
                small.is_none_or(|k| rows.len() < k || rows.last().is_some_and(|(w, _)| cmp_keys(keys, w, &p.sort) == Ordering::Less))
            };
            let pre: Option<&dyn Fn(&[Value]) -> bool> = if small.is_some() && !core.distinct { Some(&want) } else { None };
            let worst_k0: Rc<RefCell<Option<Value>>> = Rc::new(RefCell::new(None));
            if let Some(k) = small.filter(|&k| k > 0 && !core.distinct && !core.is_agg && core.levels.len() == 1 && core.right.is_empty()) {
                let _ = k;
                if let Some(CE::Col { depth: 0, idx }) = core.order.first() {
                    self.top_raw.set(Some((*idx, p.sort[0], p.sort.len() == 1)));
                    *self.top_worst.borrow_mut() = Some(worst_k0.clone());
                }
            }
            let r_core = self.run_core(core, outer, params, pre, &mut |row, keys| {
                match small {
                    // The rows kept in order; ties keep their arrival order.
                    Some(k) => {
                        let mut rows = top.borrow_mut();
                        if rows.len() == k {
                            match rows.last() {
                                Some((worst, _)) if cmp_keys(&keys, worst, &p.sort) == Ordering::Less => {
                                    rows.pop();
                                }
                                _ => return Ok(true),
                            }
                        }
                        let at = rows.partition_point(|(x, _)| cmp_keys(x, &keys, &p.sort) != Ordering::Greater);
                        rows.insert(at, (keys, row));
                        if rows.len() == k {
                            if let Some((w, _)) = rows.last() {
                                if let Some(v0) = w.first() {
                                    *worst_k0.borrow_mut() = Some(v0.clone());
                                }
                            }
                        }
                    }
                    None => sorter.push(keys, row)?,
                }
                Ok(true)
            });
            self.top_raw.set(None);
            *self.top_worst.borrow_mut() = None;
            r_core?;
            if small.is_none() {
                // A big sort: through the sorter, which spills to disk past temp_memory.
                return sorter.finish(&mut |r| push(r, emit));
            }
            let mut rows = top.into_inner();
            sort_rows(&mut rows, &p.sort);
            for (_, r) in rows {
                if !push(r, emit)? {
                    break;
                }
            }
            return Ok(());
        }
        // A compound: each part in full, then put together.
        let colls: Rc<Vec<Coll>> = p.ccolls.clone();
        let mut acc: Vec<Vec<Value>> = Vec::new();
        for (op, core) in &p.cores {
            let mut part = Vec::new();
            self.run_core(core, outer, params, None, &mut |row, _| {
                part.push(row);
                Ok(true)
            })?;
            let key = |r: Vec<Value>| Key { vals: r, colls: colls.clone() };
            acc = match op {
                None => part,
                Some(Compound::UnionAll) => {
                    acc.extend(part);
                    acc
                }
                // Equal rows as SQLite's merge (multiSelectByMerge) gives them: of each side the
                // first (BTreeSet::insert keeps the one it has); for UNION the right side's when
                // it has one (A==B moves past A), for INTERSECT and EXCEPT the left side's.
                Some(Compound::Union) => {
                    let mut set: BTreeSet<Key> = BTreeSet::new();
                    for r in acc {
                        set.insert(key(r));
                    }
                    let mut right: BTreeSet<Key> = BTreeSet::new();
                    for r in part {
                        right.insert(key(r));
                    }
                    for k in right {
                        set.replace(k);
                    }
                    set.into_iter().map(|k| k.vals).collect()
                }
                Some(Compound::Intersect) | Some(Compound::Except) => {
                    let mut right: BTreeSet<Key> = BTreeSet::new();
                    for r in part {
                        right.insert(key(r));
                    }
                    let mut left: BTreeSet<Key> = BTreeSet::new();
                    for r in acc {
                        left.insert(key(r));
                    }
                    let keep = matches!(op, Some(Compound::Intersect));
                    left.into_iter().filter(|k| right.contains(k) == keep).map(|k| k.vals).collect()
                }
            };
        }
        let mut rows: Vec<(Vec<Value>, Vec<Value>)> = acc.into_iter().map(|r| (p.sort_cols.iter().map(|&c| r[c].clone()).collect(), r)).collect();
        if !p.sort.is_empty() {
            sort_rows(&mut rows, &p.sort);
        }
        for (_, r) in rows {
            if !push(r, emit)? {
                break;
            }
        }
        Ok(())
    }

    /// Runs one SELECT core, pushing each result row with its sort keys.
    /// `want`, when given, sees each row's sort keys first and may turn the row away.
    fn run_core(&self, c: &CorePlan, outer: Option<&Env>, params: &[Value], want: Option<&dyn Fn(&[Value]) -> bool>, emit: &mut dyn FnMut(Vec<Value>, Vec<Value>) -> Result<bool>) -> Result<()> {
        if let Some(rows) = &c.values {
            let env = Env { row: &[], aggs: &[], outer, params };
            for r in rows {
                let vals = r.iter().map(|e| self.eval(e, &env)).collect::<Result<Vec<_>>>()?;
                if !emit(vals, Vec::new())? {
                    break;
                }
            }
            return Ok(());
        }
        let subs = self.core_subs(c, outer, params)?;
        let row = vec![Value::Null; c.width];
        let pre_ok = {
            let env = Env { row: &row, aggs: &[], outer, params };
            let mut ok = true;
            for p in &c.pre {
                if truth(&self.eval(p, &env)?) != Some(true) {
                    ok = false;
                    break;
                }
            }
            ok
        };
        self.run_core_rest(c, outer, params, want, emit, subs, row, pre_ok)
    }

    /// Subqueries in FROM, made once for a run of a core.
    #[allow(clippy::type_complexity)]
    fn core_subs(&self, c: &CorePlan, outer: Option<&Env>, params: &[Value]) -> Result<Vec<Option<Rc<Vec<Vec<Value>>>>>> {
        let mut subs: Vec<Option<Rc<Vec<Vec<Value>>>>> = Vec::new();
        for lv in &c.levels {
            subs.push(match &lv.src {
                Src::Sub(p) => {
                    crate::counters::add(&crate::counters::TMP_TABLES, 1);
                    let mut rows = Vec::new();
                    self.run_select(p, outer, params, &mut |r| {
                        rows.push(r);
                        Ok(true)
                    })?;
                    Some(Rc::new(rows))
                }
                // The outermost level, read once through: its rows as they are made
                // (`join_at`), so the query's LIMIT can end the recursion.
                Src::Rec(_) if subs.is_empty() && c.right.is_empty() => None,
                Src::Rec(rp) => Some(Rc::new(self.recursive(rp, outer, params)?)),
                Src::Queue(q) => Some(q.borrow().clone()),
                Src::Win(p, wins) => {
                    crate::counters::add(&crate::counters::TMP_TABLES, 1);
                    let mut rows = Vec::new();
                    self.run_select(p, outer, params, &mut |r| {
                        rows.push(r);
                        Ok(true)
                    })?;
                    super::window::compute(&mut rows, wins)?;
                    Some(Rc::new(rows))
                }
                Src::Table(_) | Src::Tvf(..) => None,
            });
        }
        Ok(subs)
    }

    /// A plain core (no aggregate, no DISTINCT, not VALUES) run with each result row worked out
    /// into one vector used again for the next, lent to `emit`: no allocation per row, as
    /// SQLite's registers are used again. False: not such a core (the caller goes the other way).
    fn run_core_ref(&self, c: &CorePlan, outer: Option<&Env>, params: &[Value], emit: &mut dyn FnMut(&[Value]) -> Result<bool>) -> Result<bool> {
        if c.values.is_some() || c.is_agg || c.distinct {
            return Ok(false);
        }
        let subs = self.core_subs(c, outer, params)?;
        let mut guard = c.scratch.try_borrow_mut().ok();
        let mut fallback = (Vec::new(), Vec::new());
        let (row, vbuf) = match guard.as_deref_mut() {
            Some(pair) => (&mut pair.0, &mut pair.1),
            None => (&mut fallback.0, &mut fallback.1),
        };
        if row.len() != c.width {
            row.resize(c.width, Value::Null);
        }
        if !c.pre.is_empty() {
            for v in row.iter_mut() {
                if !matches!(v, Value::Text(_) | Value::Blob(_)) {
                    *v = Value::Null;
                }
            }
            let env = Env { row: &*row, aggs: &[], outer, params };
            for p in &c.pre {
                if truth(&self.eval(p, &env)?) != Some(true) {
                    return Ok(true);
                }
            }
        }
        let contiguous: Option<(usize, usize)> = match c.result.first() {
            Some(CE::Col { depth: 0, idx: first }) => c
                .result
                .iter()
                .enumerate()
                .all(|(k, e)| matches!(e, CE::Col { depth: 0, idx } if *idx == first + k))
                .then_some((*first, *first + c.result.len())),
            _ => None,
        };
        let res = if let Some((lo, hi)) = contiguous {
            self.join_all(c, row, &subs, outer, params, &mut |r| emit(&r[lo..hi]))
        } else {
            if vbuf.len() != c.result.len() {
                vbuf.resize(c.result.len(), Value::Null);
            }
            self.join_all(c, row, &subs, outer, params, &mut |r| {
                let env = Env { row: r, aggs: &[], outer, params };
                for (j, e) in c.result.iter().enumerate() {
                    if let CE::Col { depth: 0, idx } = e {
                        match (&mut vbuf[j], &r[*idx]) {
                            (Value::Text(dst), Value::Text(src)) => {
                                dst.clear();
                                dst.push_str(src);
                            }
                            (Value::Blob(dst), Value::Blob(src)) => {
                                dst.clear();
                                dst.extend_from_slice(src);
                            }
                            (dst, src) => *dst = src.clone(),
                        }
                    } else {
                        vbuf[j] = self.eval(e, &env)?;
                    }
                }
                emit(vbuf)
            })
        };
        for v in row.iter_mut().chain(vbuf.iter_mut()) {
            if matches!(v, Value::Text(s) if s.capacity() > 4096) || matches!(v, Value::Blob(b) if b.capacity() > 4096) {
                *v = Value::Null;
            }
        }
        res?;
        Ok(true)
    }

    /// `run_select` lending each row (`run_core_ref`) when the SELECT is one plain core without
    /// ORDER BY; otherwise the rows as `run_select` makes them.
    fn run_select_ref(&self, p: &SelPlan, outer: Option<&Env>, params: &[Value], emit: &mut dyn FnMut(&[Value]) -> Result<bool>) -> Result<()> {
        if p.cores.len() == 1 && p.sort.is_empty() {
            let no_row: [Value; 0] = [];
            let env = Env { row: &no_row, aggs: &[], outer, params };
            let limit = match &p.limit {
                Some(e) => match apply_affinity(self.eval(e, &env)?, Affinity::Numeric) {
                    Value::Integer(i) => Some(i),
                    _ => return Err(sql_err("datatype mismatch")),
                },
                None => None,
            };
            let offset = match &p.offset {
                Some(e) => match apply_affinity(self.eval(e, &env)?, Affinity::Numeric) {
                    Value::Integer(i) => i.max(0),
                    _ => return Err(sql_err("datatype mismatch")),
                },
                None => 0,
            };
            let limit = limit.filter(|l| *l >= 0);
            if limit == Some(0) {
                return Ok(());
            }
            let (mut skipped, mut sent) = (0i64, 0i64);
            let done = self.run_core_ref(&p.cores[0].1, outer, params, &mut |row| {
                if skipped < offset {
                    skipped += 1;
                    return Ok(true);
                }
                sent += 1;
                let more = emit(row)?;
                Ok(more && limit.is_none_or(|l| sent < l))
            })?;
            if done {
                return Ok(());
            }
        }
        self.run_select(p, outer, params, &mut |row| emit(&row))
    }

    #[allow(clippy::too_many_arguments)]
    #[allow(clippy::type_complexity)]
    fn run_core_rest(&self, c: &CorePlan, outer: Option<&Env>, params: &[Value], want: Option<&dyn Fn(&[Value]) -> bool>, emit: &mut dyn FnMut(Vec<Value>, Vec<Value>) -> Result<bool>, subs: Vec<Option<Rc<Vec<Vec<Value>>>>>, mut row: Vec<Value>, pre_ok: bool) -> Result<()> {
        let mut seen: BTreeSet<Key> = BTreeSet::new();
        let mut out = |vals: Vec<Value>, keys: Vec<Value>, emit: &mut dyn FnMut(Vec<Value>, Vec<Value>) -> Result<bool>| -> Result<bool> {
            if c.distinct && !seen.insert(Key { vals: vals.clone(), colls: c.result_colls.clone() }) {
                return Ok(true);
            }
            emit(vals, keys)
        };
        if !c.is_agg {
            if !pre_ok {
                return Ok(());
            }
            // The sort keys are worked out into one reused vector; a row turned away (most rows,
            // under ORDER BY ... LIMIT) costs no new one.
            let mut kbuf: Vec<Value> = Vec::with_capacity(c.order.len());
            self.join_all(c, &mut row, &subs, outer, params, &mut |r| {
                let env = Env { row: r, aggs: &[], outer, params };
                kbuf.clear();
                for e in &c.order {
                    kbuf.push(self.eval(e, &env)?);
                }
                if want.is_some_and(|w| !w(&kbuf)) {
                    return Ok(true);
                }
                let keys = kbuf.clone();
                let vals = c.result.iter().map(|e| self.eval(e, &env)).collect::<Result<Vec<_>>>()?;
                out(vals, keys, emit)
            })?;
            return Ok(());
        }
        // Aggregates: groups by key, in key order.
        struct Group {
            states: Vec<AggState>,
            distinct: Vec<Option<BTreeSet<Key>>>,
            rep: Vec<Value>,
            /// The rows of each aggregate with its own ORDER BY: (keys, arguments).
            ordered: Vec<Vec<(Vec<Value>, Vec<Value>)>>,
        }
        let mut groups: BTreeMap<Key, Group> = BTreeMap::new();
        let mut probe = Key { vals: Vec::with_capacity(c.group.len()), colls: c.group_colls.clone() };
        let new_group = |rep: Vec<Value>| Group {
            states: c.aggs.iter().map(|a| AggState::new(&a.name)).collect(),
            distinct: c.aggs.iter().map(|a| (a.distinct && !a.ob_unique).then(BTreeSet::new)).collect(),
            rep,
            ordered: c.aggs.iter().map(|_| Vec::new()).collect(),
        };
        // count(*) of a whole table (whether planned as a table scan or an unbounded covering
        // index scan): count the cells from page headers, read no rows.
        let count_only = pre_ok
            && c.group.is_empty()
            && c.levels.len() == 1
            && c.levels[0].on.is_empty()
            && c.levels[0].filters.is_empty()
            && (matches!(c.levels[0].access, Access::Scan)
                || matches!(&c.levels[0].access, Access::Index { eq, lo: None, hi: None, .. } if eq.is_empty()))
            && c.aggs.len() == 1
            && c.aggs[0].name == "count"
            && c.aggs[0].args.is_empty()
            && c.aggs[0].filter.is_none()
            // A bare column (`SELECT b, count(*) FROM t`) needs a row: the first, as SQLite.
            && !c.needs_rep;
        // count(*) over an index seek, every condition enforced by the seek: count the entries.
        let count_seek = pre_ok
            && c.group.is_empty()
            && c.levels.len() == 1
            && c.levels[0].on.is_empty()
            && c.levels[0].filters.is_empty()
            && matches!(&c.levels[0].access, Access::Index { eq, lo, hi, .. } if !eq.is_empty() || lo.is_some() || hi.is_some())
            && c.aggs.len() == 1
            && c.aggs[0].name == "count"
            && c.aggs[0].args.is_empty()
            && c.aggs[0].filter.is_none()
            // A bare column (`SELECT b, count(*) FROM t`) needs a row: the first, as SQLite.
            && !c.needs_rep;
        if count_seek {
            self.counted.set(0);
            self.counting.set(true);
            let r = self.join_all(c, &mut row, &subs, outer, params, &mut |_| Ok(true));
            self.counting.set(false);
            r?;
            let mut g = new_group(vec![Value::Null; c.width]);
            g.states[0] = AggState::Count(self.counted.get() as i64);
            groups.insert(Key { vals: Vec::new(), colls: c.group_colls.clone() }, g);
        }
        if count_only {
            if let Src::Table(t) = &c.levels[0].src {
                // Every full index holds one entry per row, and an index is usually far smaller
                // than its table: count the planned index when one was chosen, or the one with the
                // fewest columns, as SQLite counts its smallest index.
                let (root, index) = match &c.levels[0].access {
                    Access::Index { root, .. } => (*root, true),
                    _ => {
                        let schema = self.db.schema_of_table(&t);
                        schema
                            .indexes
                            .iter()
                            .filter(|x| x.table.eq_ignore_ascii_case(&t.name) && !x.partial && x.root > 0)
                            .min_by_key(|x| x.columns.as_ref().map_or(usize::MAX, |c| c.len()))
                            .map_or((t.root, t.without_rowid), |x| (x.root, true))
                    }
                };
                let n = Scan::new(self.pager(&t)?, self.db.cached_header().usable_size() as usize, root, index).count_entries()?;
                let mut g = new_group(vec![Value::Null; c.width]);
                g.states[0] = AggState::Count(n as i64);
                groups.insert(Key { vals: Vec::new(), colls: c.group_colls.clone() }, g);
            }
        }
        // Fused raw-record single-table scan for ungrouped `count(*)`, `sum`, `avg`, `total`,
        // `min`, `max` when every WHERE condition is a `RawPred` (no `row: Vec<Value>` filling!).
        if pre_ok && groups.is_empty() && c.group.is_empty() && !c.needs_rep && c.levels.len() == 1 && c.right.is_empty() {
            if let Some(states) = self.try_raw_table_aggs(c, params)? {
                let mut g = new_group(vec![Value::Null; c.width]);
                g.states = states;
                groups.insert(Key { vals: Vec::new(), colls: c.group_colls.clone() }, g);
            }
        }
        let use_hash_groups = !c.group.is_empty() && !c.group_colls.iter().any(|&cl| cl == Coll::Thai);
        let mut hash_groups: GroupHashTable<Group> = GroupHashTable::new(c.group_colls.clone());
        let mut group_vm = if use_hash_groups && outer.is_none() && !c.group.iter().any(has_sub) {
            let mut g_read = vec![false; c.width];
            let mut g_all = false;
            for ge in &c.group {
                collect_cols(ge, &mut g_read, &mut g_all);
            }
            if !g_all {
                build_flat_progs(c.width, &[&c.group]).map(|(mut progs, mut slots, nparams)| {
                    for k in 0..nparams {
                        if let Some(v) = params.get(k) {
                            slots[c.width + k] = v.clone();
                        }
                    }
                    let cols_used: Vec<usize> = (0..c.width).filter(|&i| g_read[i]).collect();
                    (progs.pop().expect("group"), slots, cols_used)
                })
            } else {
                None
            }
        } else {
            None
        };
        // Which columns of `r` actually need to be kept in `g.rep` (for `result` / `order` / `having`),
        // updated in place via `copy_slot_val` so `String` capacities are reused with 0 heap allocs!
        let rep_cols: Vec<usize> = if c.needs_rep {
            let mut rc = vec![false; c.width];
            let mut any_all = false;
            for e in c.result.iter().chain(&c.order).chain(c.having.iter()) {
                collect_cols(e, &mut rc, &mut any_all);
            }
            if any_all {
                (0..c.width).collect()
            } else {
                (0..c.width).filter(|&i| rc[i]).collect()
            }
        } else {
            Vec::new()
        };
        // Pre-resolve direct column indices for single-argument non-distinct aggregates so the inner
        // loop skips `eval_cow` recursion when aggregating plain columns (`sum(price)`, `avg(price)`).
        let fast_agg_col: Vec<Option<usize>> = c
            .aggs
            .iter()
            .map(|a| {
                if !a.distinct && a.order.is_empty() && a.args.len() == 1 {
                    if let CE::Col { depth: 0, idx } = &a.args[0] {
                        return Some(*idx);
                    }
                }
                None
            })
            .collect();
        // GROUP BY of plain columns only: each row's key hashed and compared where it is in the
        // row, copied only for a new group (no slots, no program run per row).
        let plain_group_cols: Option<Vec<usize>> = if use_hash_groups {
            c.group.iter().map(|e| if let CE::Col { depth: 0, idx } = e { Some(*idx) } else { None }).collect()
        } else {
            None
        };
        // With no GROUP BY there is one group: kept here, not looked up in the map every row.
        let mut single: Option<Group> = None;
        if pre_ok && groups.is_empty() {
            self.join_all(c, &mut row, &subs, outer, params, &mut |r| {
                let env = Env { row: r, aggs: &[], outer, params };
                let g: &mut Group = if c.group.is_empty() {
                    single.get_or_insert_with(|| new_group(r.to_vec()))
                } else if let Some(cols) = &plain_group_cols {
                    let mut h = 0xcbf2_9ce4_8422_2325u64;
                    for (j, &ci) in cols.iter().enumerate() {
                        h = hash_sql_val(h, &r[ci], c.group_colls[j]);
                    }
                    hash_groups.get_or_insert_by(
                        h,
                        |existing| cols.iter().enumerate().all(|(j, &ci)| compare(&existing[j], &r[ci], c.group_colls[j]) == Ordering::Equal),
                        || cols.iter().map(|&ci| r[ci].clone()).collect(),
                        || new_group(if c.needs_rep { r.to_vec() } else { Vec::new() }),
                    )
                } else if use_hash_groups {
                    if let Some((ref prog, ref mut slots, ref cols_used)) = group_vm {
                        for &ci in cols_used {
                            copy_slot_val(&mut slots[ci], &r[ci]);
                        }
                        run_flat_prog(self.db, prog, slots, c.width, params)?;
                        let mut h = 0xcbf2_9ce4_8422_2325u64;
                        for (j, &out_slot) in prog.outs.iter().enumerate() {
                            h = hash_sql_val(h, &slots[out_slot as usize], c.group_colls[j]);
                        }
                        hash_groups.get_or_insert_by(
                            h,
                            |existing| {
                                prog.outs
                                    .iter()
                                    .enumerate()
                                    .all(|(j, &out_slot)| compare(&existing[j], &slots[out_slot as usize], c.group_colls[j]) == Ordering::Equal)
                            },
                            || prog.outs.iter().map(|&out_slot| slots[out_slot as usize].clone()).collect(),
                            || new_group(if c.needs_rep { r.to_vec() } else { Vec::new() }),
                        )
                    } else {
                        probe.vals.clear();
                        let mut h = 0xcbf2_9ce4_8422_2325u64;
                        for (j, e) in c.group.iter().enumerate() {
                            let v = self.eval(e, &env)?;
                            h = hash_sql_val(h, &v, c.group_colls[j]);
                            probe.vals.push(v);
                        }
                        hash_groups.get_or_insert_by(
                            h,
                            |existing| existing.iter().enumerate().all(|(j, x)| compare(x, &probe.vals[j], c.group_colls[j]) == Ordering::Equal),
                            || probe.vals.clone(),
                            || new_group(if c.needs_rep { r.to_vec() } else { Vec::new() }),
                        )
                    }
                } else {
                    probe.vals.clear();
                    for e in &c.group {
                        probe.vals.push(self.eval(e, &env)?);
                    }
                    groups.entry(probe.clone()).or_insert_with(|| new_group(r.to_vec()))
                };
                // Bare columns come from the group's first row (taken when the group was made), as
                // SQLite gives them; with a min() / max(), from the row that holds it.
                let mut rep_now = false;
                for (i, a) in c.aggs.iter().enumerate() {
                    if let Some(f) = &a.filter {
                        if truth(&self.eval(f, &env)?) != Some(true) {
                            continue;
                        }
                    }
                    if !a.distinct && a.order.is_empty() && a.args.len() <= 1 {
                        let changed = if let Some(ci) = fast_agg_col[i] {
                            g.states[i].step(&a.name, std::slice::from_ref(&r[ci]), a.coll)
                        } else {
                            match a.args.first() {
                                Some(e) => {
                                    let v = self.eval_cow(e, &env)?;
                                    g.states[i].step(&a.name, std::slice::from_ref(&*v), a.coll)
                                }
                                None => g.states[i].step(&a.name, &[], a.coll),
                            }
                        };
                        if c.minmax == Some(i) && changed {
                            rep_now = true;
                        }
                        continue;
                    }
                    let args = a.args.iter().map(|e| self.eval(e, &env)).collect::<Result<Vec<_>>>()?;
                    if let Some(set) = &mut g.distinct[i] {
                        if matches!(args.first(), Some(Value::Null)) || !set.insert(Key { vals: args.clone(), colls: Rc::new(vec![a.coll]) }) {
                            continue;
                        }
                    }
                    if !a.order.is_empty() {
                        let keys = a.order.iter().map(|e| self.eval(e, &env)).collect::<Result<Vec<_>>>()?;
                        g.ordered[i].push((keys, args));
                        continue;
                    }
                    let changed = g.states[i].step(&a.name, &args, a.coll);
                    if c.minmax == Some(i) && changed {
                        rep_now = true;
                    }
                }
                if rep_now && c.needs_rep {
                    if g.rep.len() < r.len() {
                        g.rep.resize(r.len(), Value::Null);
                    }
                    for &ci in &rep_cols {
                        copy_slot_val(&mut g.rep[ci], &r[ci]);
                    }
                }
                Ok(true)
            })?;
        }
        if let Some(g) = single {
            groups.insert(Key { vals: Vec::new(), colls: c.group_colls.clone() }, g);
        }
        if groups.is_empty() && hash_groups.entries.is_empty() && c.group.is_empty() {
            groups.insert(Key { vals: Vec::new(), colls: c.group_colls.clone() }, new_group(vec![Value::Null; c.width]));
        }
        let empty_row_fallback = vec![Value::Null; c.width];
        let final_groups: Vec<(Key, Group)> = if use_hash_groups && groups.is_empty() {
            hash_groups.into_sorted()
        } else {
            groups.into_iter().collect()
        };
        for (_, mut g) in final_groups {
            for (i, a) in c.aggs.iter().enumerate() {
                if a.order.is_empty() {
                    continue;
                }
                let mut rows = std::mem::take(&mut g.ordered[i]);
                rows.sort_by(|x, y| cmp_keys(&x.0, &y.0, &a.order_spec));
                for k in 0..rows.len() {
                    if a.ob_unique && rows.get(k + 1).is_some_and(|n| cmp_keys(&n.0, &rows[k].0, &a.order_spec) == Ordering::Equal) {
                        continue;
                    }
                    g.states[i].step(&a.name, &rows[k].1, a.coll);
                }
            }
            let finished = g.states.iter().map(AggState::finish).collect::<Result<Vec<_>>>()?;
            let rep_slice = if g.rep.is_empty() && c.width > 0 { &empty_row_fallback[..] } else { &g.rep[..] };
            let env = Env { row: rep_slice, aggs: &finished, outer, params };
            if let Some(h) = &c.having {
                if truth(&self.eval(h, &env)?) != Some(true) {
                    continue;
                }
            }
            let keys = c.order.iter().map(|e| self.eval(e, &env)).collect::<Result<Vec<_>>>()?;
            if want.is_some_and(|w| !w(&keys)) {
                continue;
            }
            let vals = c.result.iter().map(|e| self.eval(e, &env)).collect::<Result<Vec<_>>>()?;
            if !out(vals, keys, emit)? {
                break;
            }
        }
        Ok(())
    }

    /// Fused raw-record table scan for ungrouped single-table aggregates (`count(*)`, `sum(col)`,
    /// `avg(col)`, `total(col)`, `min(col)`, `max(col)`) when every `WHERE` condition is covered
    /// by `RawPred`, avoiding `row: Vec<Value>` filling and `Runner::eval` across millions of rows.
    fn try_raw_table_aggs(&self, c: &CorePlan, params: &[Value]) -> Result<Option<Vec<AggState>>> {
        let lv = &c.levels[0];
        if lv.left || !lv.on.is_empty() || lv.skip.is_some() || lv.seen.is_some() || !lv.gen.is_empty() || !matches!(lv.access, Access::Scan) {
            return Ok(None);
        }
        let Src::Table(t) = &lv.src else { return Ok(None) };
        if t.without_rowid {
            return Ok(None);
        }
        let enc = self.db.cached_header().text_encoding;
        let (pre, all_pre) = compile_raw_preds(t, lv.offset, &lv.filters, params, enc);
        if !all_pre {
            return Ok(None);
        }
        // Check each aggregate: either `count(*)` (0 args) or 1 stored column arg (`!distinct`).
        // `(Option<(storage_slot, is_real_col)>, Coll)`
        let mut agg_cols: Vec<(Option<(usize, bool)>, Coll)> = Vec::with_capacity(c.aggs.len());
        for a in &c.aggs {
            if a.distinct || !a.order.is_empty() || a.filter.is_some() || !matches!(a.name.as_str(), "count" | "sum" | "total" | "avg" | "min" | "max") {
                return Ok(None);
            }
            if a.args.is_empty() {
                if a.name != "count" {
                    return Ok(None);
                }
                agg_cols.push((None, a.coll));
                continue;
            }
            if a.args.len() != 1 {
                return Ok(None);
            }
            let CE::Col { depth: 0, idx } = &a.args[0] else { return Ok(None) };
            if *idx == 0 || *idx > t.columns.len() {
                return Ok(None);
            }
            let col = *idx - 1;
            if Some(col) == t.rowid_alias || !t.columns[col].default.as_ref().is_none_or(|d| matches!(d, Value::Null)) {
                return Ok(None);
            }
            let Some(sk) = t.storage.iter().position(|&sc| sc == col) else { return Ok(None) };
            agg_cols.push((Some((sk, t.columns[col].affinity == Affinity::Real)), a.coll));
        }
        let usable = self.db.cached_header().usable_size() as usize;
        let mut scan = Scan::new(self.pager(&t)?, usable, t.root, false);
        crate::counters::add(&crate::counters::FULL_SCANS, 1);
        crate::counters::add(&crate::counters::FIRST_SCANS, 1);
        let mut scanned = Scanned(0);
        let mut states: Vec<AggState> = c.aggs.iter().map(|a| AggState::new(&a.name)).collect();
        let last_pre = pre.iter().map(RawPred::slot).max();
        let max_agg_slot = agg_cols.iter().filter_map(|(s, _)| s.map(|(k, _)| k)).max();

        // Fast path 1: `SELECT count(*) FROM t WHERE <raw_preds>` — no aggregate column slots at all!
        if max_agg_slot.is_none() {
            let mut matched_rows = 0i64;
            scan.for_each_table_row(|_, payload| {
                scanned.0 += 1;
                if let Some(lp) = last_pre {
                    let mut pass = true;
                    let mut seen = 0usize;
                    record::each_raw(payload, |k, v| {
                        seen = k + 1;
                        for p in &pre {
                            if p.slot() == k && !p.check(&v, enc) {
                                pass = false;
                                return false;
                            }
                        }
                        k < lp
                    })?;
                    if !pass || seen <= lp {
                        return Ok(true);
                    }
                }
                matched_rows += 1;
                Ok(true)
            })?;
            for s in &mut states {
                if let AggState::Count(n) = s {
                    *n = matched_rows;
                }
            }
            return Ok(Some(states));
        }

        // Fast path 2: Fused single-pass filter + aggregate column extraction directly from `each_raw`.
        let max_slot = max_agg_slot.unwrap_or(0).max(last_pre.unwrap_or(0));
        if pre.is_empty() && agg_cols.len() <= 8 {
            scan.for_each_table_row(|_, payload| {
                scanned.0 += 1;
                for (i, &(slot_info, _)) in agg_cols.iter().enumerate() {
                    if slot_info.is_none() {
                        if let AggState::Count(n) = &mut states[i] {
                            *n += 1;
                        }
                    }
                }
                record::each_raw(payload, |k, v| {
                    for (i, &(slot_info, coll)) in agg_cols.iter().enumerate() {
                        if let Some((ak, is_real_col)) = slot_info {
                            if ak == k {
                                match v {
                                    record::Raw::Null => {}
                                    record::Raw::Real(r) => states[i].step_real(r, coll),
                                    record::Raw::Int(x) if is_real_col => states[i].step_real(x as f64, coll),
                                    record::Raw::Int(x) => states[i].step_int(x, coll),
                                    other => {
                                        let val = raw_value(&other, enc);
                                        states[i].step("", std::slice::from_ref(&val), coll);
                                    }
                                }
                            }
                        }
                    }
                    k < max_slot
                })?;
                Ok(true)
            })?;
            return Ok(Some(states));
        }

        let mut captured: Vec<record::Raw<'static>> = Vec::new();
        let _ = &mut captured;
        scan.for_each_table_row(|_, payload| {
            scanned.0 += 1;
            if let Some(lp) = last_pre {
                let mut pass = true;
                let mut seen = 0usize;
                record::each_raw(payload, |k, v| {
                    seen = k + 1;
                    for p in &pre {
                        if p.slot() == k && !p.check(&v, enc) {
                            pass = false;
                            return false;
                        }
                    }
                    k < lp
                })?;
                if !pass || seen <= lp {
                    return Ok(true);
                }
            }
            for (i, &(slot_info, _)) in agg_cols.iter().enumerate() {
                if slot_info.is_none() {
                    if let AggState::Count(n) = &mut states[i] {
                        *n += 1;
                    }
                }
            }
            let max_agg = max_agg_slot.unwrap_or(0);
            record::each_raw(payload, |k, v| {
                for (i, &(slot_info, coll)) in agg_cols.iter().enumerate() {
                    if let Some((ak, is_real_col)) = slot_info {
                        if ak == k {
                            match v {
                                record::Raw::Null => {}
                                record::Raw::Real(r) => states[i].step_real(r, coll),
                                record::Raw::Int(x) if is_real_col => states[i].step_real(x as f64, coll),
                                record::Raw::Int(x) => states[i].step_int(x, coll),
                                other => {
                                    let val = raw_value(&other, enc);
                                    states[i].step("", std::slice::from_ref(&val), coll);
                                }
                            }
                        }
                    }
                }
                k < max_agg
            })?;
            Ok(true)
        })?;
        Ok(Some(states))
    }

    /// The whole join: the nested loops, then for each RIGHT or FULL JOIN its unmatched rows.
    #[allow(clippy::too_many_arguments)]
    fn join_all(&self, c: &CorePlan, row: &mut Vec<Value>, subs: &[Option<Rc<Vec<Vec<Value>>>>], outer: Option<&Env>, params: &[Value], f: &mut dyn FnMut(&[Value]) -> Result<bool>) -> Result<bool> {
        for (k, _) in &c.right {
            if let Some(s) = &c.levels[*k].seen {
                s.borrow_mut().clear();
            }
        }
        if !self.join(c, 0, row, subs, outer, params, f)? {
            return Ok(false);
        }
        for (k, alt) in &c.right {
            for v in row[..alt.offset].iter_mut() {
                *v = Value::Null;
            }
            if !self.join_at(c, *k, alt, row, subs, outer, params, f)? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// The nested loops: level `i` and everything after it.
    #[allow(clippy::too_many_arguments)]
    fn join(&self, c: &CorePlan, i: usize, row: &mut Vec<Value>, subs: &[Option<Rc<Vec<Vec<Value>>>>], outer: Option<&Env>, params: &[Value], f: &mut dyn FnMut(&[Value]) -> Result<bool>) -> Result<bool> {
        if i == c.levels.len() {
            return f(row);
        }
        // A level of the nested loop: about 13 KB of stack in a debug build (at most 64 levels).
        crate::stack::check()?;
        self.join_at(c, i, &c.levels[i], row, subs, outer, params, f)
    }

    /// Level `i`, as `lv` (the plan's own, or a RIGHT JOIN's pass for its unmatched rows).
    #[allow(clippy::too_many_arguments)]
    fn join_at(&self, c: &CorePlan, i: usize, lv: &Level, row: &mut Vec<Value>, subs: &[Option<Rc<Vec<Vec<Value>>>>], outer: Option<&Env>, params: &[Value], f: &mut dyn FnMut(&[Value]) -> Result<bool>) -> Result<bool> {
        let mut matched = false;
        let filters_done = Cell::new(false);
        // The row's slots for this level are filled; check the conditions and go on.
        let mut each = |row: &mut Vec<Value>, matched: &mut bool| -> Result<bool> {
            let skip_filters = filters_done.replace(false);
            if let (Some(skip), Value::Integer(id)) = (&lv.skip, &row[lv.offset]) {
                if skip.borrow().contains(id) {
                    return Ok(true);
                }
            }
            let pass = {
                let env = Env { row, aggs: &[], outer, params };
                let mut ok = true;
                for o in &lv.on {
                    if truth(&self.eval(o, &env)?) != Some(true) {
                        ok = false;
                        break;
                    }
                }
                if ok {
                    *matched = true;
                    if let (Some(seen), Value::Integer(id)) = (&lv.seen, &env.row[lv.offset]) {
                        seen.borrow_mut().insert(*id);
                    }
                    if !skip_filters {
                        for w in &lv.filters {
                            if truth(&self.eval(w, &env)?) != Some(true) {
                                ok = false;
                                break;
                            }
                        }
                    }
                }
                ok
            };
            if pass {
                return self.join(c, i + 1, row, subs, outer, params, f);
            }
            Ok(true)
        };
        match &lv.src {
            Src::Rec(rp) if subs[i].is_none() => {
                // A recursive CTE streamed (core_subs): its place in the rows isn't needed (no
                // RIGHT JOIN in this core).
                return self.recursive_each(rp, outer, params, &mut |r| {
                    row[lv.offset] = Value::Null;
                    for (k, v) in r.into_iter().enumerate() {
                        row[lv.offset + 1 + k] = v;
                    }
                    each(row, &mut matched)
                });
            }
            Src::Sub(_) | Src::Rec(_) | Src::Queue(_) | Src::Tvf(..) | Src::Win(..) => {
                let rows = match &lv.src {
                    Src::Tvf(name, args) => {
                        let env = Env { row, aggs: &[], outer, params };
                        let a = args.iter().map(|e| self.eval(e, &env)).collect::<Result<Vec<_>>>()?;
                        // No argument: no rows, as in SQLite.
                        Rc::new(if let Some(pragma) = name.strip_prefix("pragma_") {
                            let arg = a.first().and_then(super::convert::to_text);
                            let r = self.db.pragma(pragma, arg.as_deref())?;
                            r.rows.into_iter().map(|mut row| {
                                row.push(arg.clone().map_or(Value::Null, Value::Text));
                                row.push(Value::Text("main".into()));
                                row
                            }).collect()
                        } else {
                            match a.first() {
                                Some(x) => super::json::each(x, a.get(1), name == "json_tree")?,
                                None => Vec::new(),
                            }
                        })
                    }
                    _ => subs[i].clone().expect("made at the start"),
                };
                for (n, r) in rows.iter().enumerate() {
                    // Its place in the rows, for a RIGHT JOIN to know which matched.
                    row[lv.offset] = if lv.seen.is_some() || lv.skip.is_some() { Value::Integer(n as i64) } else { Value::Null };
                    for (k, v) in r.iter().enumerate() {
                        row[lv.offset + 1 + k] = v.clone();
                    }
                    if !each(row, &mut matched)? {
                        return Ok(false);
                    }
                }
            }
            Src::Table(t) => {
                let usable = self.db.cached_header().usable_size() as usize;
                let enc = self.db.cached_header().text_encoding;
                // A stored row written straight into this level's slots: no vectors in between.
                // `only`: just these stored values (the WHERE's, before the rest of the row).
                let fill_some = |rowid: i64, payload: &[u8], row: &mut Vec<Value>, only: Option<&[bool]>| -> Result<()> {
                    let base = lv.offset + 1;
                    row[lv.offset] = if t.without_rowid { Value::Null } else { Value::Integer(rowid) };
                    let wanted = lv.wanted.as_deref();
                    let want = |k: usize| wanted.is_none_or(|w| w.get(k).copied().unwrap_or(true)) && only.is_none_or(|o| o.get(k).copied().unwrap_or(false));
                    if only.is_some() && lv.gen.is_empty() && !(0..t.storage.len()).any(&want) {
                        if let Some(a) = t.rowid_alias {
                            row[base + a] = Value::Integer(rowid);
                        }
                        return Ok(());
                    }
                    if let Some(a) = t.rowid_alias {
                        if only.is_none() || t.storage.iter().enumerate().any(|(k, &c)| c == a && want(k)) {
                            row[base + a] = Value::Null;
                        } else {
                            row[base + a] = Value::Integer(rowid);
                        }
                    }
                    let n = record::each_raw(payload, |k, v| {
                        if want(k) {
                            if let Some(&col) = t.storage.get(k) {
                                put_raw(&mut row[base + col], v, enc);
                            }
                        }
                        true
                    })?;
                    // Columns added after the row was written read as their DEFAULT.
                    for (pos, &col) in t.storage.iter().enumerate().skip(n) {
                        if want(pos) {
                            let cdef = &t.columns[col];
                            if cdef.default_unreadable {
                                return Err(Error::Unsupported(format!("column {} of {} has a DEFAULT this stage can't compute, and an older row needs it", cdef.name, t.name)));
                            }
                            row[base + col] = cdef.default.clone().unwrap_or(Value::Null);
                        }
                    }
                    if let Some(a) = t.rowid_alias {
                        if matches!(row[base + a], Value::Null) {
                            row[base + a] = Value::Integer(rowid);
                        }
                    }
                    for &col in &lv.real_cols {
                        if let Value::Integer(x) = row[base + col] {
                            row[base + col] = Value::Real(x as f64);
                        }
                    }
                    // VIRTUAL generated columns, from the row (again as often as there are of
                    // them, for one that reads another).
                    for _ in 0..lv.gen.len() {
                        for (slot, e, aff) in &lv.gen {
                            let v = self.eval(e, &Env { row, aggs: &[], outer, params })?;
                            row[*slot] = match aff {
                                Some(a) => super::convert::apply_affinity(v, *a),
                                None => v,
                            };
                        }
                    }
                    Ok(())
                };
                let fill = |rowid: i64, payload: &[u8], row: &mut Vec<Value>| fill_some(rowid, payload, row, None);
                let key_env_eval = |e: &CE, row: &Vec<Value>| -> Result<Value> {
                    let env = Env { row, aggs: &[], outer, params };
                    self.eval(e, &env)
                };
                match &lv.access {
                    Access::Scan if !t.without_rowid => {
                        let taken_top = if lv.offset == 0 && !lv.left && lv.on.is_empty() {
                            self.top_raw.take().zip(self.top_worst.borrow_mut().take())
                        } else {
                            None
                        };
                        let top_slot: Option<(usize, SortSpec, bool, Rc<RefCell<Option<Value>>>)> = taken_top.and_then(|((col_idx, spec, single_key), w_rc)| {
                            if col_idx == 0 || col_idx > t.columns.len() {
                                return None;
                            }
                            let col = col_idx - 1;
                            if Some(col) == t.rowid_alias || !t.columns[col].default.as_ref().is_none_or(|d| matches!(d, Value::Null)) {
                                return None;
                            }
                            let sk = t.storage.iter().position(|&sc| sc == col)?;
                            Some((sk, spec, single_key, w_rc))
                        });
                        // WHERE terms of the form `column op literal/param` and UTF-8 `LIKE` are
                        // checked on the stored record first, and a row they turn away isn't
                        // filled at all - what SQLite gets from reading columns lazily. Not on the
                        // right side of a LEFT JOIN, where WHERE mustn't decide what matched.
                        let (pre, all_pre) = if lv.left {
                            (Vec::new(), false)
                        } else {
                            compile_raw_preds(t, lv.offset, &lv.filters, params, enc)
                        };
                        let all_filters_in_pre = !lv.left && lv.on.is_empty() && !lv.filters.is_empty() && all_pre && lv.gen.is_empty() && lv.skip.is_none() && lv.seen.is_some() == false;
                        let last_pre = pre.iter().map(RawPred::slot).max();
                        // The rest of the WHERE, on the columns it reads alone, before the row is
                        // filled whole: a row it turns away has its other values (a name, say)
                        // never made. Skipped when `all_filters_in_pre` already decided WHERE on raw bytes!
                        let early: Option<(Vec<bool>, Vec<bool>)> = (|| {
                            if all_filters_in_pre || lv.left || !lv.on.is_empty() || lv.filters.is_empty() || !lv.gen.is_empty() || lv.skip.is_some() || lv.seen.is_some() || !lv.filters.iter().all(plain_expr) {
                                return None;
                            }
                            let mut read = vec![false; lv.offset + 1 + t.columns.len()];
                            let mut all = false;
                            for f in &lv.filters {
                                collect_cols(f, &mut read, &mut all);
                            }
                            let mask: Vec<bool> = t.storage.iter().map(|&col| t.rowid_alias != Some(col) && read[lv.offset + 1 + col]).collect();
                            let wanted = |k: usize| lv.wanted.as_ref().is_none_or(|w| w.get(k).copied().unwrap_or(true));
                            let rest: Vec<bool> = (0..t.storage.len()).map(|k| wanted(k) && !mask[k]).collect();
                            let more = rest.iter().any(|&b| b) || mask.iter().all(|&b| !b);
                            (!all && more).then_some((mask, rest))
                        })();
                        let mut scan = Scan::new(self.pager(&t)?, usable, t.root, false);
                        crate::counters::add(&crate::counters::FULL_SCANS, 1);
                        crate::counters::add(if lv.offset == 0 { &crate::counters::FIRST_SCANS } else { &crate::counters::FULL_JOINS }, 1);
                        let mut scanned = Scanned(0);
                        let keep_going = scan.for_each_table_row(|rowid, payload| {
                            scanned.0 += 1;
                            if last_pre.is_some() || top_slot.as_ref().is_some_and(|(_, _, _, w)| w.borrow().is_some()) {
                                let w_guard = top_slot.as_ref().map(|(_, _, _, w)| w.borrow());
                                let active_top = match (&top_slot, &w_guard) {
                                    (Some((sk, s0, single_k, _)), Some(g)) => g.as_ref().map(|w0| (*sk, s0, *single_k, w0)),
                                    _ => None,
                                };
                                let max_k = match (last_pre, active_top) {
                                    (Some(lp), Some((sk, ..))) => Some(lp.max(sk)),
                                    (Some(lp), None) => Some(lp),
                                    (None, Some((sk, ..))) => Some(sk),
                                    (None, None) => None,
                                };
                                if let Some(mk) = max_k {
                                    let mut pass = true;
                                    let mut seen = 0usize;
                                    record::each_raw(payload, |k, v| {
                                        seen = k + 1;
                                        for p in &pre {
                                            if p.slot() == k && !p.check(&v, enc) {
                                                pass = false;
                                                return false;
                                            }
                                        }
                                        if let Some((sk, s0, single_k, w0)) = active_top {
                                            if sk == k && !raw_sort0_can_pass(&v, w0, s0, single_k, enc) {
                                                pass = false;
                                                return false;
                                            }
                                        }
                                        k < mk
                                    })?;
                                    if pass {
                                        if let Some(lp) = last_pre {
                                            if seen <= lp {
                                                pass = false;
                                            }
                                        }
                                        if pass {
                                            if let Some((sk, s0, single_k, w0)) = active_top {
                                                if seen <= sk && !raw_sort0_can_pass(&record::Raw::Null, w0, s0, single_k, enc) {
                                                    pass = false;
                                                }
                                            }
                                        }
                                    }
                                    if !pass {
                                        return Ok(true);
                                    }
                                }
                            }
                            if let Some((mask, rest)) = &early {
                                fill_some(rowid, payload, row, Some(mask))?;
                                let env = Env { row, aggs: &[], outer, params };
                                let mut ok = true;
                                for w in &lv.filters {
                                    if truth(&self.eval(w, &env)?) != Some(true) {
                                        ok = false;
                                        break;
                                    }
                                }
                                if !ok {
                                    return Ok(true);
                                }
                                fill_some(rowid, payload, row, Some(rest))?;
                                filters_done.set(true);
                                return each(row, &mut matched);
                            }
                            fill(rowid, payload, row)?;
                            if all_filters_in_pre {
                                filters_done.set(true);
                            }
                            each(row, &mut matched)
                        })?;
                        if !keep_going {
                            return Ok(false);
                        }
                    }
                    Access::Scan => {
                        crate::counters::add(&crate::counters::FULL_SCANS, 1);
                        crate::counters::add(if lv.offset == 0 { &crate::counters::FIRST_SCANS } else { &crate::counters::FULL_JOINS }, 1);
                        let mut scanned = Scanned(0);
                        for e in Scan::new(self.pager(&t)?, usable, t.root, t.without_rowid) {
                            let e = e?;
                            scanned.0 += 1;
                            fill(e.rowid, &e.payload, row)?;
                            // A WITHOUT ROWID table on the right of a RIGHT JOIN: its rows known
                            // by their place in the scan, the same in both passes.
                            if t.without_rowid && (lv.seen.is_some() || lv.skip.is_some()) {
                                row[lv.offset] = Value::Integer(scanned.0 as i64);
                            }
                            if !each(row, &mut matched)? {
                                return Ok(false);
                            }
                        }
                    }
                    Access::RowidIn(list) => {
                        let mut ids: Vec<i64> = Vec::new();
                        for k in list {
                            ids.extend(rowid_key(key_env_eval(k, row)?));
                        }
                        ids.sort_unstable();
                        ids.dedup();
                        let pager = self.pager(&t)?;
                        if lv.gen.is_empty() {
                            for id in ids {
                                if Scan::decode_rowid(pager, usable, t.root, id, |payload| fill(id, payload, row))? {
                                    if !each(row, &mut matched)? {
                                        return Ok(false);
                                    }
                                }
                            }
                        } else {
                            let mut scan = Scan::new(pager, usable, t.root, false);
                            for id in ids {
                                if let Some(e) = scan.lookup(id)? {
                                    fill(e.rowid, &e.payload, row)?;
                                    if !each(row, &mut matched)? {
                                        return Ok(false);
                                    }
                                }
                            }
                        }
                    }
                    Access::Rowid { eq: Some(k), .. } => {
                        if let Some(id) = rowid_key(key_env_eval(k, row)?) {
                            let pager = self.pager(&t)?;
                            if lv.gen.is_empty() {
                                if Scan::decode_rowid(pager, usable, t.root, id, |payload| fill(id, payload, row))? {
                                    if !each(row, &mut matched)? {
                                        return Ok(false);
                                    }
                                }
                            } else if let Some(e) = Scan::new(pager, usable, t.root, false).lookup(id)? {
                                fill(e.rowid, &e.payload, row)?;
                                if !each(row, &mut matched)? {
                                    return Ok(false);
                                }
                            }
                        }
                    }
                    Access::Rowid { eq: None, lo, hi } => {
                        let bound = |k: &Option<CE>, row: &Vec<Value>| -> Result<Option<f64>> {
                            Ok(match k {
                                Some(k) => match apply_affinity(key_env_eval(k, row)?, Affinity::Numeric) {
                                    Value::Integer(i) => Some(i as f64),
                                    Value::Real(r) => Some(r),
                                    _ => None,
                                },
                                None => None,
                            })
                        };
                        let lo_v = bound(lo, row)?;
                        let hi_v = bound(hi, row)?;
                        let mut scan = Scan::new(self.pager(&t)?, usable, t.root, false);
                        if let Some(l) = lo_v {
                            scan.seek_rowid(if l <= -9.2e18 { i64::MIN } else { l.floor() as i64 })?;
                        }
                        for e in scan {
                            let e = e?;
                            if hi_v.is_some_and(|h| (e.rowid as f64) > h) {
                                break;
                            }
                            fill(e.rowid, &e.payload, row)?;
                            if !each(row, &mut matched)? {
                                return Ok(false);
                            }
                        }
                    }
                    Access::Index { root, colls, descs, eq, lo, hi, cols, covering, like } => {
                        // Taken before the bounds are worked out: a subquery in them runs scans
                        // of its own, which must not count.
                        let counting = self.counting.replace(false);
                        let mut key = Vec::new();
                        for (k, aff) in eq {
                            key.push(conv(key_env_eval(k, row)?, *aff));
                        }
                        let bound = |b: &Option<(CE, Option<Affinity>, bool)>, row: &Vec<Value>| -> Result<Option<(Value, bool)>> {
                            Ok(match b {
                                Some((k, aff, excl)) => Some((conv(key_env_eval(k, row)?, *aff), *excl)),
                                None => None,
                            })
                        };
                        let lo_v = bound(lo, row)?;
                        let hi_v = bound(hi, row)?;
                        let null = |v: &Option<(Value, bool)>| matches!(v, Some((Value::Null, _)));
                        if !key.iter().any(|v| matches!(v, Value::Null)) && !null(&lo_v) && !null(&hi_v) {
                            let n = key.len();
                            let ranged = lo_v.is_some() || hi_v.is_some();
                            // The first values of an index entry against `key`, in index order,
                            // compared in the record without building them.
                            let prefix = |payload: &[u8], key: &[Value]| -> Result<Ordering> {
                                let mut o = Ordering::Equal;
                                let mut seen = 0;
                                record::each_raw(payload, |j, v| {
                                    seen = j + 1;
                                    let mut c = compare_raw(&v, &key[j], colls[j], enc);
                                    if descs[j] {
                                        c = c.reverse();
                                    }
                                    o = c;
                                    c == Ordering::Equal && j + 1 < key.len()
                                })?;
                                if seen < key.len() && o == Ordering::Equal {
                                    return Ok(Ordering::Less);
                                }
                                Ok(o)
                            };
                            // A LIKE's range is read twice: as text, then as BLOBs (whose bytes
                            // the LIKE reads as text).
                            let blob = |b: &Option<(Value, bool)>| b.as_ref().map(|(v, x)| (if let Value::Text(s) = v { Value::Blob(s.as_bytes().to_vec()) } else { v.clone() }, *x));
                            let passes = if *like { vec![(lo_v.clone(), hi_v.clone()), (blob(&lo_v), blob(&hi_v))] } else { vec![(lo_v.clone(), hi_v.clone())] };
                            for (lo_v, hi_v) in passes {
                            let mut start = key.clone();
                            if let Some((l, _)) = &lo_v {
                                start.push(l.clone());
                            }
                            let mut scan = Scan::new(self.pager(&t)?, usable, *root, true);
                            if !start.is_empty() {
                                scan.seek_index(&|p| prefix(p, &start))?;
                            }
                            if counting {
                                let added = scan.count_index_range(|payload| {
                                    if n > 0 && prefix(payload, &key)? != Ordering::Equal {
                                        return Ok(crate::file::btree::RangeHit::Stop);
                                    }
                                    if !ranged {
                                        return Ok(crate::file::btree::RangeHit::Hit);
                                    }
                                    let mut skip = false;
                                    let mut past = false;
                                    record::each_raw(payload, |j, v| {
                                        if j == n {
                                            if matches!(v, record::Raw::Null) {
                                                skip = true;
                                                return false;
                                            }
                                            if let Some((l, true)) = &lo_v {
                                                if compare_raw(&v, l, colls[n], enc) != Ordering::Greater {
                                                    skip = true;
                                                    return false;
                                                }
                                            }
                                            if let Some((h, excl)) = &hi_v {
                                                let c = compare_raw(&v, h, colls[n], enc);
                                                if c == Ordering::Greater || (*excl && c == Ordering::Equal) {
                                                    past = true;
                                                    return false;
                                                }
                                            }
                                            return false;
                                        }
                                        true
                                    })?;
                                    Ok(if past {
                                        crate::file::btree::RangeHit::Stop
                                    } else if skip {
                                        crate::file::btree::RangeHit::Skip
                                    } else {
                                        crate::file::btree::RangeHit::Hit
                                    })
                                })?;
                                self.counted.set(self.counted.get() + added);
                                continue;
                            }
                            let want = |col: usize| lv.wanted.as_ref().is_none_or(|w| w.get(col).copied().unwrap_or(true));
                            let base = lv.offset + 1;
                            let mut table = Scan::new(self.pager(&t)?, usable, t.root, false);
                            let mut caller_stopped = false;
                            scan.for_each_index_payload(|payload| {
                                if n > 0 && prefix(payload, &key)? != Ordering::Equal {
                                    return Ok(false);
                                }
                                // The range column: skip what a strict or NULL bound leaves
                                // out, stop past the upper bound. The range is then exact.
                                let mut id = None;
                                let mut skip = false;
                                let mut past = false;
                                record::each_raw(payload, |j, v| {
                                    if j == n && ranged {
                                        if matches!(v, record::Raw::Null) {
                                            skip = true;
                                            return false;
                                        }
                                        if let Some((l, true)) = &lo_v {
                                            if compare_raw(&v, l, colls[n], enc) != Ordering::Greater {
                                                skip = true;
                                                return false;
                                            }
                                        }
                                        if let Some((h, excl)) = &hi_v {
                                            let c = compare_raw(&v, h, colls[n], enc);
                                            if c == Ordering::Greater || (*excl && c == Ordering::Equal) {
                                                past = true;
                                                return false;
                                            }
                                        }
                                    }
                                    if j < cols.len() {
                                        if *covering && want(cols[j]) {
                                            put_raw(&mut row[base + cols[j]], v, enc);
                                        }
                                    } else if let record::Raw::Int(r) = v {
                                        id = Some(r);
                                    }
                                    true
                                })?;
                                if past {
                                    return Ok(false);
                                }
                                if skip {
                                    return Ok(true);
                                }
                                let Some(id) = id else { return Ok(true) };
                                if *covering {
                                    // Every column read is in the entry: the table isn't visited.
                                    row[lv.offset] = Value::Integer(id);
                                    if let Some(a) = t.rowid_alias {
                                        row[base + a] = Value::Integer(id);
                                    }
                                    for &col in &lv.real_cols {
                                        if let Value::Integer(x) = row[base + col] {
                                            row[base + col] = Value::Real(x as f64);
                                        }
                                    }
                                    if !each(row, &mut matched)? {
                                        caller_stopped = true;
                                        return Ok(false);
                                    }
                                    return Ok(true);
                                }
                                if lv.gen.is_empty() {
                                    if Scan::decode_rowid(self.pager(&t)?, usable, t.root, id, |tp| fill(id, tp, row))? {
                                        if !each(row, &mut matched)? {
                                            caller_stopped = true;
                                            return Ok(false);
                                        }
                                    }
                                } else if let Some(te) = table.lookup(id)? {
                                    fill(te.rowid, &te.payload, row)?;
                                    if !each(row, &mut matched)? {
                                        caller_stopped = true;
                                        return Ok(false);
                                    }
                                }
                                Ok(true)
                            })?;
                            if caller_stopped {
                                return Ok(false);
                            }
                            }
                        }
                    }
                }
            }
        }
        if lv.left && !matched {
            for k in lv.offset..lv.offset + lv.width {
                row[k] = Value::Null;
            }
            let pass = {
                let env = Env { row, aggs: &[], outer, params };
                let mut ok = true;
                for w in &lv.filters {
                    if truth(&self.eval(w, &env)?) != Some(true) {
                        ok = false;
                        break;
                    }
                }
                ok
            };
            if pass {
                return self.join(c, i + 1, row, subs, outer, params, f);
            }
        }
        Ok(true)
    }
}

/// sqlite3AddColumn / sqlite3AffinityType's estimate of a column's size (about 4 bytes a unit):
/// 1 with no type or a numeric one, 5 for TEXT and BLOB, n/4+1 for CHAR(n) or BLOB(n).
fn sz_est(decl: &str) -> u64 {
    let d = decl.trim();
    if d.is_empty() {
        return 1;
    }
    if d.len() >= 3 {
        for (std, est) in [("INT", 1), ("INTEGER", 1), ("REAL", 1), ("TEXT", 5), ("BLOB", 5), ("ANY", 1)] {
            if d.eq_ignore_ascii_case(std) {
                return est;
            }
        }
    }
    // The affinity as sqlite3AffinityType rolls the name through four bytes.
    let (mut h, mut aff, mut zchar): (u32, u8, Option<usize>) = (0, b'C', None);
    let b = d.as_bytes();
    let mut i = 0;
    while i < b.len() {
        h = (h << 8).wrapping_add(u32::from(b[i].to_ascii_lowercase()));
        i += 1;
        if h == u32::from_be_bytes(*b"char") {
            aff = b'B';
            zchar = Some(i);
        } else if h == u32::from_be_bytes(*b"clob") || h == u32::from_be_bytes(*b"text") {
            aff = b'B';
        } else if h == u32::from_be_bytes(*b"blob") && (aff == b'C' || aff == b'E') {
            aff = b'A';
            if b.get(i) == Some(&b'(') {
                zchar = Some(i);
            }
        } else if (h == u32::from_be_bytes(*b"real") || h == u32::from_be_bytes(*b"floa") || h == u32::from_be_bytes(*b"doub")) && aff == b'C' {
            aff = b'E';
        } else if h & 0x00ff_ffff == u32::from_be_bytes([0, b'i', b'n', b't']) {
            aff = b'D';
            break;
        }
    }
    let mut v: u64 = 0;
    if aff < b'C' {
        match zchar {
            Some(z) => {
                if let Some(k) = b[z..].iter().position(u8::is_ascii_digit) {
                    v = b[z + k..].iter().take_while(|c| c.is_ascii_digit()).fold(0u64, |a, d| (a * 10 + u64::from(d - b'0')).min(i32::MAX as u64));
                }
            }
            None => v = 16,
        }
    }
    (v / 4 + 1).min(255)
}

/// The range a LIKE (or GLOB) pattern's fixed start gives (isLikeOrGlob, exprAnalyze): `lo`
/// <= any value it matches < `hi`, as text under NOCASE for LIKE (`lo` in upper case, `hi` in
/// lower case with its last character the next one) or BINARY for GLOB. None when the pattern
/// starts with a wildcard.
fn like_bounds(pat: &str, glob: bool, esc: Option<char>) -> Option<(String, String)> {
    let mut prefix = String::new();
    let mut it = pat.chars();
    while let Some(c) = it.next() {
        if if glob { matches!(c, '*' | '?' | '[') } else { matches!(c, '%' | '_') } {
            break;
        }
        if !glob && Some(c) == esc {
            // An escaped character is itself; a lone escape at the end ends the prefix.
            match it.next() {
                Some(n) => prefix.push(n),
                None => break,
            }
            continue;
        }
        prefix.push(c);
    }
    // A text read from a BLOB of bad UTF-8 holds U+FFFD where its bytes don't: no range then.
    if prefix.is_empty() || prefix.contains('\u{FFFD}') {
        return None;
    }
    let (lo, mut hi) = if glob { (prefix.clone(), prefix) } else { (prefix.to_ascii_uppercase(), prefix.to_ascii_lowercase()) };
    let last = hi.pop()?;
    let next = match last {
        '\u{D7FF}' => '\u{E000}',
        c => char::from_u32(c as u32 + 1)?,
    };
    hi.push(next);
    Some((lo, hi))
}

/// Marks the columns of this query that an expression reads; `all` if it can't tell.
/// An expression of columns, constants, parameters and operators only: the same every time it is
/// worked out on the same row, and with no effect but its value.
fn plain_expr(e: &CE) -> bool {
    match e {
        CE::Lit(_) | CE::Param(_) | CE::Col { .. } => true,
        CE::Unary(_, a) | CE::Cast(a, _) => plain_expr(a),
        CE::Bin(_, a, b, _) | CE::Is(a, b, ..) => plain_expr(a) && plain_expr(b),
        CE::Between(a, b, c, ..) => plain_expr(a) && plain_expr(b) && plain_expr(c),
        CE::InList(a, list, _) => plain_expr(a) && list.iter().all(|(x, _)| plain_expr(x)),
        CE::Like { e, pat, esc, .. } => plain_expr(e) && plain_expr(pat) && esc.as_deref().is_none_or(plain_expr),
        CE::Case { base, whens, otherwise } => base.as_deref().is_none_or(plain_expr) && whens.iter().all(|(a, b, _)| plain_expr(a) && plain_expr(b)) && otherwise.as_deref().is_none_or(plain_expr),
        CE::Agg(_) | CE::InSub(..) | CE::InRow(..) | CE::Func(..) | CE::Exists(..) | CE::Scalar(..) | CE::Raise(..) => false,
    }
}

fn collect_cols(e: &CE, read: &mut [bool], all: &mut bool) {
    match e {
        CE::Raise(_, m) => {
            if let Some(m) = m {
                collect_cols(m, read, all);
            }
        }
        CE::Col { depth: 0, idx } => {
            if let Some(r) = read.get_mut(*idx) {
                *r = true;
            }
        }
        CE::InSub(a, p, ..) => {
            if p.correlated {
                *all = true;
            }
            collect_cols(a, read, all);
        }
        CE::InRow(parts, p, ..) => {
            if p.correlated {
                *all = true;
            }
            for a in parts {
                collect_cols(a, read, all);
            }
        }
        CE::Exists(p, _) | CE::Scalar(p, _) => {
            if p.correlated {
                *all = true;
            }
        }
        CE::Unary(_, a) | CE::Cast(a, _) => collect_cols(a, read, all),
        CE::Bin(_, a, b, _) | CE::Is(a, b, ..) => {
            collect_cols(a, read, all);
            collect_cols(b, read, all);
        }
        CE::Between(a, b, c, ..) => {
            collect_cols(a, read, all);
            collect_cols(b, read, all);
            collect_cols(c, read, all);
        }
        CE::InList(a, list, _) => {
            collect_cols(a, read, all);
            for (x, _) in list {
                collect_cols(x, read, all);
            }
        }
        CE::Like { e, pat, esc, .. } => {
            collect_cols(e, read, all);
            collect_cols(pat, read, all);
            if let Some(x) = esc {
                collect_cols(x, read, all);
            }
        }
        CE::Case { base, whens, otherwise } => {
            if let Some(b) = base {
                collect_cols(b, read, all);
            }
            for (a, b, _) in whens {
                collect_cols(a, read, all);
                collect_cols(b, read, all);
            }
            if let Some(o) = otherwise {
                collect_cols(o, read, all);
            }
        }
        CE::Func(_, args) => {
            for a in args {
                collect_cols(a, read, all);
            }
        }
        CE::Lit(_) | CE::Param(_) | CE::Agg(_) | CE::Col { .. } => {}
    }
}

fn and3(x: Option<bool>, y: Option<bool>) -> Option<bool> {
    match (x, y) {
        (Some(false), _) | (_, Some(false)) => Some(false),
        (Some(true), Some(true)) => Some(true),
        _ => None,
    }
}

/// A value read in place from a record, against a value, in SQLite's order.
fn compare_raw(a: &record::Raw, b: &Value, coll: Coll, enc: crate::file::header::TextEncoding) -> Ordering {
    use record::Raw;
    match (a, b) {
        (Raw::Int(x), Value::Integer(y)) => x.cmp(y),
        (Raw::Int(x), Value::Real(y)) => super::convert::int_real(*x, *y),
        (Raw::Real(x), Value::Real(y)) => x.partial_cmp(y).unwrap_or(Ordering::Equal),
        (Raw::Real(x), Value::Integer(y)) => super::convert::int_real(*y, *x).reverse(),
        // UTF-8 text is compared as bytes, as SQLite does: the same order as comparing strings
        // for valid text, with no UTF-8 check on every comparison.
        (Raw::Text(t), Value::Text(y)) if enc == crate::file::header::TextEncoding::Utf8 => coll.compare_bytes(t, y.as_bytes()),
        (Raw::Text(t), Value::Text(y)) => coll.compare(&record::text(t, enc), y),
        (Raw::Blob(x), Value::Blob(y)) => (*x).cmp(y.as_slice()),
        _ => compare(&raw_value(a, enc), b, coll),
    }
}

/// `a op b` written as `b op' a`.
fn flip_op(op: BinOp) -> BinOp {
    match op {
        BinOp::Lt => BinOp::Gt,
        BinOp::Le => BinOp::Ge,
        BinOp::Gt => BinOp::Lt,
        BinOp::Ge => BinOp::Le,
        o => o,
    }
}

/// A value read in place, written into a row's slot. Text and blobs reuse the slot's buffer when
/// it already holds one, so a scan doesn't allocate a new String for every row.
#[inline(always)]
fn put_raw(slot: &mut Value, v: record::Raw, enc: crate::file::header::TextEncoding) {
    use record::Raw;
    match v {
        Raw::Null => *slot = Value::Null,
        Raw::Int(i) => *slot = Value::Integer(i),
        Raw::Real(r) => *slot = Value::Real(r),
        Raw::Text(b) => {
            if enc == crate::file::header::TextEncoding::Utf8 {
                if let Ok(s) = std::str::from_utf8(b) {
                    if let Value::Text(t) = slot {
                        t.clear();
                        t.push_str(s);
                    } else {
                        *slot = Value::Text(s.to_owned());
                    }
                    return;
                }
            }
            *slot = Value::Text(record::text(b, enc));
        }
        Raw::Blob(b) => {
            if let Value::Blob(x) = slot {
                x.clear();
                x.extend_from_slice(b);
            } else {
                *slot = Value::Blob(b.to_vec());
            }
        }
    }
}

/// A value read in place, built.
fn raw_value(v: &record::Raw, enc: crate::file::header::TextEncoding) -> Value {
    use record::Raw;
    match v {
        Raw::Null => Value::Null,
        Raw::Int(i) => Value::Integer(*i),
        Raw::Real(r) => Value::Real(*r),
        Raw::Text(t) => Value::Text(record::text(t, enc)),
        Raw::Blob(b) => Value::Blob(b.to_vec()),
    }
}

/// A value as text, borrowed when it is text already.
fn text_cow(v: &Value) -> Cow<'_, str> {
    match v {
        Value::Text(t) => Cow::Borrowed(t.as_str()),
        v => Cow::Owned(to_text(v).unwrap_or_default()),
    }
}

/// An affinity applied to a borrowed value, copying it only when it changes.
fn conv_cow(v: Cow<'_, Value>, a: Option<Affinity>) -> Cow<'_, Value> {
    let Some(a) = a else { return v };
    let changes = matches!(
        (a, &*v),
        (Affinity::Text, Value::Integer(_) | Value::Real(_)) | (Affinity::Integer | Affinity::Numeric, Value::Text(_) | Value::Real(_)) | (Affinity::Real, Value::Text(_) | Value::Integer(_))
    );
    if changes {
        Cow::Owned(apply_affinity(v.into_owned(), a))
    } else {
        v
    }
}

fn cmp_op(op: BinOp, x: &Value, y: &Value, coll: Coll) -> Option<bool> {
    if matches!(x, Value::Null) || matches!(y, Value::Null) {
        return None;
    }
    let o = compare(x, y, coll);
    Some(match op {
        BinOp::Eq => o == Ordering::Equal,
        BinOp::Ne => o != Ordering::Equal,
        BinOp::Lt => o == Ordering::Less,
        BinOp::Le => o != Ordering::Greater,
        BinOp::Gt => o == Ordering::Greater,
        _ => o != Ordering::Less,
    })
}

fn arith(op: BinOp, x: Value, y: Value) -> Value {
    let real = |r: f64| if r.is_nan() { Value::Null } else { Value::Real(r) };
    match (x, y) {
        (Value::Integer(a), Value::Integer(b)) => match op {
            BinOp::Add => a.checked_add(b).map_or_else(|| real(a as f64 + b as f64), Value::Integer),
            BinOp::Sub => a.checked_sub(b).map_or_else(|| real(a as f64 - b as f64), Value::Integer),
            BinOp::Mul => a.checked_mul(b).map_or_else(|| real(a as f64 * b as f64), Value::Integer),
            BinOp::Div => {
                if b == 0 {
                    Value::Null
                } else {
                    a.checked_div(b).map_or_else(|| real(a as f64 / b as f64), Value::Integer)
                }
            }
            _ => {
                if b == 0 {
                    Value::Null
                } else {
                    Value::Integer(a.checked_rem(b).unwrap_or(0))
                }
            }
        },
        (x, y) => {
            let a = match x {
                Value::Integer(i) => i as f64,
                Value::Real(r) => r,
                _ => 0.0,
            };
            let b = match y {
                Value::Integer(i) => i as f64,
                Value::Real(r) => r,
                _ => 0.0,
            };
            match op {
                BinOp::Add => real(a + b),
                BinOp::Sub => real(a - b),
                BinOp::Mul => real(a * b),
                BinOp::Div => {
                    if b == 0.0 {
                        Value::Null
                    } else {
                        real(a / b)
                    }
                }
                _ => {
                    let (ia, ib) = (super::convert::real_to_int(a), super::convert::real_to_int(b));
                    if ib == 0 {
                        Value::Null
                    } else {
                        Value::Real(ia.checked_rem(ib).unwrap_or(0) as f64)
                    }
                }
            }
        }
    }
}

/// Rows read by a full scan, added to the count when the scan ends (however it ends).
struct Scanned(u64);

impl Drop for Scanned {
    fn drop(&mut self) {
        crate::counters::add(&crate::counters::ROWS_SCANNED, self.0);
    }
}

fn sort_rows(rows: &mut [(Vec<Value>, Vec<Value>)], spec: &[SortSpec]) {
    crate::counters::add(&crate::counters::SORTS, 1);
    crate::counters::add(&crate::counters::SORT_ROWS, rows.len() as u64);
    rows.sort_by(|(a, _), (b, _)| cmp_keys(a, b, spec));
}

/// Two rows' sort keys in ORDER BY order.
fn cmp_keys(a: &[Value], b: &[Value], spec: &[SortSpec]) -> Ordering {
    {
        for (i, s) in spec.iter().enumerate() {
            let (x, y) = (&a[i], &b[i]);
            let o = match (matches!(x, Value::Null), matches!(y, Value::Null)) {
                (true, true) => Ordering::Equal,
                (true, false) => {
                    if s.nulls_first {
                        Ordering::Less
                    } else {
                        Ordering::Greater
                    }
                }
                (false, true) => {
                    if s.nulls_first {
                        Ordering::Greater
                    } else {
                        Ordering::Less
                    }
                }
                _ => {
                    let o = compare(x, y, s.coll);
                    if s.desc {
                        o.reverse()
                    } else {
                        o
                    }
                }
            };
            if o != Ordering::Equal {
                return o;
            }
        }
        Ordering::Equal
    }
}

enum LikeShape<'a> {
    Any,
    Exact(&'a [u8]),
    Prefix(&'a [u8]),
    Suffix(&'a [u8]),
    Contains(&'a [u8]),
}

impl<'a> LikeShape<'a> {
    fn from_pat(pat: &'a str) -> Option<LikeShape<'a>> {
        // A NUL ends the pattern for SQLite: left to func::like. A pattern past SQLite's limit
        // too, where it is refused when a row is matched (likeFunc).
        if pat.contains('_') || pat.contains(' ') || pat.len() > func::LIKE_PATTERN_MAX {
            return None;
        }
        let p = pat.as_bytes();
        let inner = pat.trim_matches('%').as_bytes();
        if inner.contains(&b'%') {
            return None;
        }
        let lead = p.first() == Some(&b'%');
        let trail = p.last() == Some(&b'%') && p.len() > usize::from(lead);
        Some(match (lead, trail) {
            (false, false) => LikeShape::Exact(p),
            (false, true) => LikeShape::Prefix(inner),
            (true, false) => LikeShape::Suffix(inner),
            (true, true) => {
                if inner.is_empty() {
                    LikeShape::Any
                } else {
                    LikeShape::Contains(inner)
                }
            }
        })
    }

    #[inline]
    fn matches(&self, s: &[u8]) -> bool {
        // The text ends at a NUL for SQLite's LIKE (a C string).
        let s = match memchr_nul(s) {
            Some(k) => &s[..k],
            None => s,
        };
        match *self {
            LikeShape::Any => true,
            LikeShape::Exact(p) => func::eq_ci_bytes(p, s),
            LikeShape::Prefix(p) => s.len() >= p.len() && func::eq_ci_bytes(&s[..p.len()], p),
            LikeShape::Suffix(p) => s.len() >= p.len() && func::eq_ci_bytes(&s[s.len() - p.len()..], p),
            LikeShape::Contains(p) => func::contains_ci(s, p),
        }
    }
}

enum RawPred<'a> {
    Cmp { k: usize, op: BinOp, val: &'a Value, coll: Coll },
    Like { k: usize, real_col: bool, shape: LikeShape<'a>, not: bool },
}

impl RawPred<'_> {
    #[inline]
    fn slot(&self) -> usize {
        match *self {
            RawPred::Cmp { k, .. } | RawPred::Like { k, .. } => k,
        }
    }

    #[inline]
    fn check(&self, v: &record::Raw, enc: crate::file::header::TextEncoding) -> bool {
        match self {
            RawPred::Cmp { op, val, coll, .. } => {
                if matches!(v, record::Raw::Null) {
                    return false;
                }
                let o = compare_raw(v, val, *coll, enc);
                match op {
                    BinOp::Eq => o == Ordering::Equal,
                    BinOp::Ne => o != Ordering::Equal,
                    BinOp::Lt => o == Ordering::Less,
                    BinOp::Le => o != Ordering::Greater,
                    BinOp::Gt => o == Ordering::Greater,
                    _ => o != Ordering::Less,
                }
            }
            RawPred::Like { real_col, shape, not, .. } => {
                let m = match v {
                    record::Raw::Null => return false,
                    record::Raw::Text(b) => shape.matches(b),
                    record::Raw::Int(i) if *real_col => {
                        let s = to_text(&Value::Real(*i as f64)).unwrap_or_default();
                        shape.matches(s.as_bytes())
                    }
                    other => {
                        let s = to_text(&raw_value(other, enc)).unwrap_or_default();
                        shape.matches(s.as_bytes())
                    }
                };
                m != *not
            }
        }
    }
}

fn compile_raw_preds<'a>(
    t: &Table,
    lv_offset: usize,
    filters: &'a [CE],
    params: &'a [Value],
    enc: crate::file::header::TextEncoding,
) -> (Vec<RawPred<'a>>, bool) {
    let resolve_val = |e: &'a CE| -> Option<&'a Value> {
        match e {
            CE::Lit(v) => Some(v),
            CE::Param(n) => params.get(*n),
            _ => None,
        }
    };
    let slot_of = |idx: usize| -> Option<(usize, usize)> {
        if idx <= lv_offset || idx > lv_offset + t.columns.len() {
            return None;
        }
        let col = idx - lv_offset - 1;
        if Some(col) == t.rowid_alias {
            return None;
        }
        if !t.columns[col].default.as_ref().is_none_or(|d| matches!(d, Value::Null)) {
            return None;
        }
        let k = t.storage.iter().position(|&c| c == col)?;
        Some((col, k))
    };
    let mut out = Vec::with_capacity(filters.len());
    let mut all_ok = true;
    for f in filters {
        let added = match f {
            CE::Bin(op, a, b, cmp) if matches!(op, BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge) && cmp.l.is_none() && cmp.r.is_none() => {
                let resolved = match (&**a, &**b) {
                    (CE::Col { depth: 0, idx }, rhs) => resolve_val(rhs).map(|v| (*idx, v, *op)),
                    (lhs, CE::Col { depth: 0, idx }) => resolve_val(lhs).map(|v| (*idx, v, flip_op(*op))),
                    _ => None,
                };
                match resolved {
                    Some((idx, val, eff_op)) if !matches!(val, Value::Null) => slot_of(idx).map(|(_, k)| RawPred::Cmp { k, op: eff_op, val, coll: cmp.coll }),
                    _ => None,
                }
            }
            CE::Like { e, pat, esc: None, not, glob: false } if enc == crate::file::header::TextEncoding::Utf8 => match (&**e, resolve_val(pat)) {
                (CE::Col { depth: 0, idx }, Some(Value::Text(p_str))) => match (slot_of(*idx), LikeShape::from_pat(p_str)) {
                    (Some((col, k)), Some(shape)) => Some(RawPred::Like { k, real_col: t.columns[col].affinity == Affinity::Real, shape, not: *not }),
                    _ => None,
                },
                _ => None,
            },
            _ => None,
        };
        match added {
            Some(p) => out.push(p),
            None => all_ok = false,
        }
    }
    (out, all_ok)
}

#[inline]
fn raw_sort0_can_pass(v: &record::Raw, w0: &Value, s0: &SortSpec, single_key: bool, enc: crate::file::header::TextEncoding) -> bool {
    let ord0 = match (matches!(v, record::Raw::Null), matches!(w0, Value::Null)) {
        (true, true) => Ordering::Equal,
        (true, false) => if s0.nulls_first { Ordering::Less } else { Ordering::Greater },
        (false, true) => if s0.nulls_first { Ordering::Greater } else { Ordering::Less },
        (false, false) => {
            let o = compare_raw(v, w0, s0.coll, enc);
            if s0.desc { o.reverse() } else { o }
        }
    };
    if single_key {
        ord0 == Ordering::Less
    } else {
        ord0 != Ordering::Greater
    }
}

#[inline]
fn mix64(mut h: u64, x: u64) -> u64 {
    h ^= x;
    h = h.wrapping_mul(0x517c_c1b7_2722_0a95);
    h ^ (h >> 32)
}

#[inline]
fn hash_sql_val(mut h: u64, v: &Value, coll: Coll) -> u64 {
    match v {
        Value::Null => mix64(h, 0x10),
        Value::Integer(i) => mix64(mix64(h, 0x20), *i as u64),
        Value::Real(r) => {
            if !r.is_nan() && *r >= -9_223_372_036_854_775_808.0 && *r < 9_223_372_036_854_775_808.0 && r.trunc() == *r {
                mix64(mix64(h, 0x20), (*r as i64) as u64)
            } else {
                mix64(mix64(h, 0x30), r.to_bits())
            }
        }
        Value::Text(s) => {
            let bytes = match coll {
                Coll::RTrim => s.trim_end_matches(' ').as_bytes(),
                _ => s.as_bytes(),
            };
            h = mix64(mix64(h, 0x40), bytes.len() as u64);
            match coll {
                Coll::NoCase => {
                    for &b in bytes {
                        h = h.wrapping_add(u64::from(b.to_ascii_lowercase())).wrapping_mul(0x517c_c1b7_2722_0a95);
                    }
                    h ^ (h >> 32)
                }
                _ => {
                    let mut chunks = bytes.chunks_exact(8);
                    for ch in &mut chunks {
                        h = mix64(h, u64::from_le_bytes(ch.try_into().unwrap()));
                    }
                    let rem = chunks.remainder();
                    if !rem.is_empty() {
                        let mut tail = [0u8; 8];
                        tail[..rem.len()].copy_from_slice(rem);
                        h = mix64(h, u64::from_le_bytes(tail));
                    }
                    h
                }
            }
        }
        Value::Blob(b) => {
            h = mix64(mix64(h, 0x50), b.len() as u64);
            let mut chunks = b.chunks_exact(8);
            for ch in &mut chunks {
                h = mix64(h, u64::from_le_bytes(ch.try_into().unwrap()));
            }
            let rem = chunks.remainder();
            if !rem.is_empty() {
                let mut tail = [0u8; 8];
                tail[..rem.len()].copy_from_slice(rem);
                h = mix64(h, u64::from_le_bytes(tail));
            }
            h
        }
    }
}

/// Open-addressed hash index over `(Key, Group)` entries (zero per-bucket `Vec` allocations!),
/// preserving exact SQLite `compare` equality (`5 == 5.0`, `-0.0 == 0.0`, `NOCASE`, `RTRIM`).
struct GroupHashTable<G> {
    entries: Vec<(Key, G)>,
    /// Power-of-two table of `(hash, entry_idx + 1)` (`0` = empty).
    slots: Vec<(u64, u32)>,
    colls: Rc<Vec<Coll>>,
}

impl<G> GroupHashTable<G> {
    fn new(colls: Rc<Vec<Coll>>) -> Self {
        Self { entries: Vec::new(), slots: vec![(0, 0); 64], colls }
    }

    fn grow(&mut self) {
        let cap = (self.slots.len() * 2).max(64);
        let mask = cap - 1;
        let mut next = vec![(0u64, 0u32); cap];
        for &(h, id) in &self.slots {
            if id != 0 {
                let mut pos = (h as usize) & mask;
                while next[pos].1 != 0 {
                    pos = (pos + 1) & mask;
                }
                next[pos] = (h, id);
            }
        }
        self.slots = next;
    }

    #[inline]
    fn get_or_insert_by<F>(&mut self, hash: u64, eq_key: impl Fn(&[Value]) -> bool, make_key: impl FnOnce() -> Vec<Value>, make_group: F) -> &mut G
    where
        F: FnOnce() -> G,
    {
        if (self.entries.len() + 1) * 10 >= self.slots.len() * 7 {
            self.grow();
        }
        let mask = self.slots.len() - 1;
        let mut pos = (hash as usize) & mask;
        loop {
            let (sh, id) = self.slots[pos];
            if id == 0 {
                let new_id = (self.entries.len() + 1) as u32;
                self.entries.push((Key { vals: make_key(), colls: self.colls.clone() }, make_group()));
                self.slots[pos] = (hash, new_id);
                return &mut self.entries[(new_id - 1) as usize].1;
            }
            if sh == hash && eq_key(&self.entries[(id - 1) as usize].0.vals) {
                return &mut self.entries[(id - 1) as usize].1;
            }
            pos = (pos + 1) & mask;
        }
    }

    fn into_sorted(mut self) -> Vec<(Key, G)> {
        self.entries.sort_by(|(ka, _), (kb, _)| ka.cmp(kb));
        self.entries
    }
}

// ---------------------------------------------------------------- the entry point

/// Every row of a SELECT, for the statements that change the database.
pub(crate) fn select_rows(db: &Database, s: &Select, params: &[Value]) -> Result<Vec<Vec<Value>>> {
    let mut c = Compiler::new(db);
    let plan = c.select(s, None)?;
    let r = Runner::new(db);
    let mut out = Vec::new();
    r.run_select(&plan, None, params, &mut |row| {
        out.push(row);
        Ok(true)
    })?;
    Ok(out)
}

/// Every row of a SELECT inside the WITH written before its statement (WITH ... INSERT ...
/// SELECT).
pub(crate) fn select_rows_in(db: &Database, with: &[Cte], s: &Select, params: &[Value]) -> Result<Vec<Vec<Value>>> {
    if with.is_empty() {
        return select_rows(db, s, params);
    }
    let plan = Compiler::with_outer(db, with).select(s, None)?;
    let mut out = Vec::new();
    Runner::new(db).run_select(&plan, None, params, &mut |row| {
        out.push(row);
        Ok(true)
    })?;
    Ok(out)
}

/// A SELECT's rows lent to `f` one by one, as they are made (no vector each when it can).
pub(crate) fn select_each_ref(db: &Database, s: &Select, params: &[Value], f: &mut dyn FnMut(&[Value]) -> Result<bool>) -> Result<()> {
    let mut c = Compiler::new(db);
    let plan = c.select(s, None)?;
    Runner::new(db).run_select_ref(&plan, None, params, f)
}

/// A SELECT compiled, to be kept and run again (a prepared statement).
pub(crate) fn compile_select(db: &Database, s: &Select) -> Result<Rc<SelPlan>> {
    Compiler::new(db).select(s, None)
}

/// How many columns a view of the database in slot `k` gives, compiled as a query reads it.
pub(crate) fn view_columns(db: &Database, k: u8, v: &crate::schema::View) -> Result<usize> {
    Ok(Compiler::new(db).view_source(k, v)?.1.len())
}

/// One step of the plan the engine chose for a SELECT - how it will read each table, what it
/// sorts - with its depth in the plan's tree. Phai-sql's own account: SQLite's EXPLAIN QUERY PLAN
/// numbers its rows by its bytecode, which this engine does not have, so that statement is not
/// offered; the words follow SQLite's where they say the same thing (SCAN, SEARCH ... USING
/// INDEX ..., USE TEMP B-TREE FOR ORDER BY).
#[derive(Clone, Debug, PartialEq)]
pub struct PlanStep {
    pub depth: usize,
    pub detail: String,
}

impl SelPlan {
    /// The plan's steps, from depth `depth`.
    fn describe(&self, db: &Database, depth: usize, out: &mut Vec<PlanStep>) {
        let mut push = |d: usize, s: String| out.push(PlanStep { depth: d, detail: s });
        let compound = self.cores.len() > 1;
        if compound {
            push(depth, "COMPOUND QUERY".into());
        }
        let mut steps: Vec<PlanStep> = Vec::new();
        for (i, (op, core)) in self.cores.iter().enumerate() {
            let at = if compound { depth + 1 } else { depth };
            if compound {
                let what = match (i, op) {
                    (0, _) => "LEFT-MOST SUBQUERY",
                    (_, Some(Compound::UnionAll)) => "UNION ALL",
                    (_, Some(Compound::Union)) => "UNION USING TEMP B-TREE",
                    (_, Some(Compound::Intersect)) => "INTERSECT USING TEMP B-TREE",
                    (_, Some(Compound::Except)) => "EXCEPT USING TEMP B-TREE",
                    (_, None) => "SUBQUERY",
                };
                steps.push(PlanStep { depth: at, detail: what.into() });
            }
            core.describe(db, if compound { at + 1 } else { at }, &mut steps);
        }
        out.extend(steps);
        if !self.sort.is_empty() {
            out.push(PlanStep { depth, detail: "USE TEMP B-TREE FOR ORDER BY".into() });
        }
    }
}

impl CorePlan {
    fn describe(&self, db: &Database, depth: usize, out: &mut Vec<PlanStep>) {
        if let Some(rows) = &self.values {
            out.push(PlanStep { depth, detail: if rows.len() == 1 { "SCAN CONSTANT ROW".into() } else { format!("SCAN {} CONSTANT ROWS", rows.len()) } });
        }
        let indexes = db.indexes();
        for lv in &self.levels {
            lv.describe(db, &indexes, depth, out);
        }
        if self.is_agg && !self.group.is_empty() {
            out.push(PlanStep { depth, detail: "USE TEMP B-TREE FOR GROUP BY".into() });
        }
        if self.distinct {
            out.push(PlanStep { depth, detail: "USE TEMP B-TREE FOR DISTINCT".into() });
        }
    }
}

impl Level {
    fn describe(&self, db: &Database, indexes: &[crate::schema::Index], depth: usize, out: &mut Vec<PlanStep>) {
        let join = if self.left { " LEFT-JOIN" } else { "" };
        match &self.src {
            Src::Table(t) => {
                let detail = match &self.access {
                    Access::Scan => format!("SCAN {}", t.name),
                    Access::Rowid { eq: Some(_), .. } | Access::RowidIn(_) => format!("SEARCH {} USING INTEGER PRIMARY KEY (rowid=?)", t.name),
                    Access::Rowid { eq: None, lo, hi } => {
                        let parts: Vec<&str> = [lo.as_ref().map(|_| "rowid>?"), hi.as_ref().map(|_| "rowid<?")].into_iter().flatten().collect();
                        format!("SEARCH {} USING INTEGER PRIMARY KEY ({})", t.name, parts.join(" AND "))
                    }
                    Access::Index { root, eq, lo, hi, cols, covering, .. } => {
                        let name = indexes.iter().find(|ix| ix.root == *root).map(|ix| ix.name.clone()).unwrap_or_else(|| "?".into());
                        let col = |k: usize| cols.get(k).and_then(|c| t.columns.get(*c)).map(|c| c.name.clone()).unwrap_or_else(|| "?".into());
                        let mut parts: Vec<String> = (0..eq.len()).map(|k| format!("{}=?", col(k))).collect();
                        if lo.is_some() {
                            parts.push(format!("{}>?", col(eq.len())));
                        }
                        if hi.is_some() {
                            parts.push(format!("{}<?", col(eq.len())));
                        }
                        let kind = if *covering { "COVERING INDEX" } else { "INDEX" };
                        if parts.is_empty() {
                            format!("SCAN {} USING {kind} {name}", t.name)
                        } else {
                            format!("SEARCH {} USING {kind} {name} ({})", t.name, parts.join(" AND "))
                        }
                    }
                };
                out.push(PlanStep { depth, detail: detail + join });
            }
            Src::Sub(p) | Src::Win(p, _) => {
                out.push(PlanStep { depth, detail: format!("SCAN (subquery){join}") });
                p.describe(db, depth + 1, out);
            }
            Src::Rec(r) => {
                out.push(PlanStep { depth, detail: format!("SCAN (recursive common table expression){join}") });
                r.init.describe(db, depth + 1, out);
                for s in &r.steps {
                    s.describe(db, depth + 1, out);
                }
            }
            Src::Queue(_) => out.push(PlanStep { depth, detail: "SCAN (the recursive row)".into() }),
            Src::Tvf(name, _) => out.push(PlanStep { depth, detail: format!("SCAN {name} VIRTUAL TABLE{join}") }),
        }
    }
}

/// The plan the engine chose for SELECT `s`.
pub(crate) fn plan_of(db: &Database, s: &Select) -> Result<Vec<PlanStep>> {
    let plan = compile_select(db, s)?;
    let mut out = Vec::new();
    plan.describe(db, 0, &mut out);
    Ok(out)
}

impl SelPlan {
    /// The result columns' names and affinities (CREATE TABLE ... AS takes its columns from
    /// them).
    pub(crate) fn result_columns(&self) -> (&[String], &[Option<Affinity>]) {
        (&self.names, &self.affs)
    }

    #[inline]
    pub(crate) fn names_cloned(&self) -> Vec<String> {
        self.names.clone()
    }
}

/// Runs a compiled SELECT; gives its columns' names.
pub(crate) fn run_plan(db: &Database, plan: &SelPlan, params: &[Value], emit: &mut dyn FnMut(&[Value]) -> bool) -> Result<Vec<String>> {
    Runner::new(db).run_select_ref(plan, None, params, &mut |row| Ok(emit(row)))?;
    Ok(plan.names.clone())
}

/// Runs a compiled SELECT with a runner kept between runs: a subquery that reads nothing of an
/// outer row keeps its result across them (one statement's OP_Once).
pub(crate) fn run_plan_in(r: &Runner, plan: &SelPlan, params: &[Value], emit: &mut dyn FnMut(&[Value]) -> Result<bool>) -> Result<()> {
    r.run_select_ref(plan, None, params, emit)
}

/// Runs a compiled SELECT, lending each row to `emit` without cloning column names.
pub(crate) fn run_plan_ref(db: &Database, plan: &SelPlan, params: &[Value], emit: &mut dyn FnMut(&[Value]) -> Result<bool>) -> Result<()> {
    Runner::new(db).run_select_ref(plan, None, params, emit)
}

fn has_sub(e: &CE) -> bool {
    match e {
        CE::InSub(..) | CE::InRow(..) | CE::Exists(..) | CE::Scalar(..) => true,
        CE::Unary(_, a) | CE::Cast(a, _) => has_sub(a),
        CE::Bin(_, a, b, _) | CE::Is(a, b, ..) => has_sub(a) || has_sub(b),
        CE::Between(a, b, c, ..) => has_sub(a) || has_sub(b) || has_sub(c),
        CE::InList(a, list, _) => has_sub(a) || list.iter().any(|(x, _)| has_sub(x)),
        CE::Like { e, pat, esc, .. } => has_sub(e) || has_sub(pat) || esc.as_deref().is_some_and(has_sub),
        CE::Case { base, whens, otherwise } => base.as_deref().is_some_and(has_sub) || whens.iter().any(|(a, b, _)| has_sub(a) || has_sub(b)) || otherwise.as_deref().is_some_and(has_sub),
        CE::Func(_, args) => args.iter().any(has_sub),
        CE::Lit(_) | CE::Raise(..) | CE::Param(_) | CE::Col { .. } | CE::Agg(_) => false,
    }
}

#[derive(Clone, Copy)]
enum FlatOp {
    IsNull { dst: u16, src: u16, not: bool },
    HasType { dst: u16, src: u16, tag: u8, eq: bool },
    Typeof { dst: u16, src: u16 },
    CharLen { dst: u16, src: u16 },
    AsciiCase { dst: u16, src: u16, upper: bool },
    Substr { dst: u16, src: u16, p1: u16, p2: u16 },
    Pos { dst: u16, src: u16 },
    Neg { dst: u16, src: u16 },
    Not { dst: u16, src: u16 },
    BitNot { dst: u16, src: u16 },
    Arith { dst: u16, op: BinOp, a: u16, b: u16 },
    Bit { dst: u16, op: BinOp, a: u16, b: u16 },
    Concat { dst: u16, a: u16, b: u16 },
    Cmp { dst: u16, op: BinOp, a: u16, b: u16, cmp: Cmp },
    Is { dst: u16, a: u16, b: u16, not: bool, cmp: Cmp },
    Between { dst: u16, x: u16, lo: u16, hi: u16, not: bool, c1: Cmp, c2: Cmp },
    JumpIfFalseExact { src: u16, dst: u16, target: u16 },
    JumpIfTrueExact { src: u16, dst: u16, target: u16 },
    And3 { dst: u16, a: u16, b: u16 },
    Or3 { dst: u16, a: u16, b: u16 },
    Fallback { dst: u16, ce_idx: u16 },
}

struct FlatProg {
    ops: Vec<FlatOp>,
    outs: Vec<u16>,
    ces: Vec<CE>,
}

struct FlatCheckVm {
    prog: FlatProg,
    slots: Vec<Value>,
    used_params: Vec<usize>,
}

fn copy_slot_val(dst: &mut Value, src: &Value) {
    match (dst, src) {
        (Value::Text(d), Value::Text(s)) => {
            d.clear();
            d.push_str(s);
        }
        (Value::Blob(d), Value::Blob(s)) => {
            d.clear();
            d.extend_from_slice(s);
        }
        (d, s) => *d = s.clone(),
    }
}

fn type_tag_of_str(s: &str) -> u8 {
    match s {
        "null" => 0,
        "integer" => 1,
        "real" => 2,
        "text" => 3,
        "blob" => 4,
        _ => 255,
    }
}

fn val_type_tag(v: &Value) -> u8 {
    match v {
        Value::Null => 0,
        Value::Integer(_) => 1,
        Value::Real(_) => 2,
        Value::Text(_) => 3,
        Value::Blob(_) => 4,
    }
}

fn scan_flat_meta(e: &CE, max_param: &mut Option<usize>, lits: &mut Vec<Value>) -> bool {
    match e {
        CE::Lit(v) => {
            lits.push(v.clone());
            true
        }
        CE::Param(n) => {
            *max_param = Some(max_param.map_or(*n, |m| m.max(*n)));
            true
        }
        CE::Col { depth: 0, .. } => true,
        CE::Col { .. } | CE::Agg(_) | CE::InSub(..) | CE::InRow(..) | CE::Exists(..) | CE::Scalar(..) | CE::Raise(..) => false,
        CE::Unary(_, a) => scan_flat_meta(a, max_param, lits),
        CE::Bin(_, a, b, _) | CE::Is(a, b, ..) => scan_flat_meta(a, max_param, lits) && scan_flat_meta(b, max_param, lits),
        CE::Between(a, b, c, ..) => scan_flat_meta(a, max_param, lits) && scan_flat_meta(b, max_param, lits) && scan_flat_meta(c, max_param, lits),
        CE::Func(name, args) => {
            let _ = name;
            args.iter().all(|a| scan_flat_meta(a, max_param, lits))
        }
        CE::Cast(a, _) => scan_flat_meta(a, max_param, lits),
        CE::InList(a, list, _) => scan_flat_meta(a, max_param, lits) && list.iter().all(|(x, _)| scan_flat_meta(x, max_param, lits)),
        CE::Like { e, pat, esc, .. } => scan_flat_meta(e, max_param, lits) && scan_flat_meta(pat, max_param, lits) && esc.as_deref().is_none_or(|x| scan_flat_meta(x, max_param, lits)),
        CE::Case { base, whens, otherwise } => base.as_deref().is_none_or(|b| scan_flat_meta(b, max_param, lits)) && whens.iter().all(|(a, b, _)| scan_flat_meta(a, max_param, lits) && scan_flat_meta(b, max_param, lits)) && otherwise.as_deref().is_none_or(|o| scan_flat_meta(o, max_param, lits)),
    }
}

struct FlatCompiler {
    param_base: u16,
    lit_cur: u16,
    next_temp: u16,
    ops: Vec<FlatOp>,
    ces: Vec<CE>,
}

impl FlatCompiler {
    fn alloc_temp(&mut self) -> u16 {
        let r = self.next_temp;
        self.next_temp += 1;
        r
    }

    fn fallback(&mut self, e: &CE) -> u16 {
        // Advance `lit_cur` past any literals inside `e` so subsequent sibling expressions stay aligned.
        fn count_lits(e: &CE) -> u16 {
            match e {
                CE::Lit(_) => 1,
                CE::Unary(_, a) | CE::Cast(a, _) => count_lits(a),
                CE::Bin(_, a, b, _) | CE::Is(a, b, ..) => count_lits(a) + count_lits(b),
                CE::Between(a, b, c, ..) => count_lits(a) + count_lits(b) + count_lits(c),
                CE::Func(_, args) => args.iter().map(count_lits).sum(),
                CE::InList(a, list, _) => count_lits(a) + list.iter().map(|(x, _)| count_lits(x)).sum::<u16>(),
                CE::Like { e, pat, esc, .. } => count_lits(e) + count_lits(pat) + esc.as_deref().map_or(0, count_lits),
                CE::Case { base, whens, otherwise } => base.as_deref().map_or(0, count_lits) + whens.iter().map(|(a, b, _)| count_lits(a) + count_lits(b)).sum::<u16>() + otherwise.as_deref().map_or(0, count_lits),
                _ => 0,
            }
        }
        self.lit_cur += count_lits(e);
        let ce_idx = self.ces.len() as u16;
        self.ces.push(e.clone());
        let dst = self.alloc_temp();
        self.ops.push(FlatOp::Fallback { dst, ce_idx });
        dst
    }

    fn emit(&mut self, e: &CE) -> u16 {
        match e {
            CE::Lit(_) => {
                let s = self.lit_cur;
                self.lit_cur += 1;
                s
            }
            CE::Param(n) => self.param_base + (*n as u16),
            CE::Col { depth: 0, idx } => *idx as u16,
            CE::Unary(op, a) => {
                let src = self.emit(a);
                let dst = self.alloc_temp();
                self.ops.push(match op {
                    UnOp::Pos => FlatOp::Pos { dst, src },
                    UnOp::Neg => FlatOp::Neg { dst, src },
                    UnOp::Not => FlatOp::Not { dst, src },
                    UnOp::BitNot => FlatOp::BitNot { dst, src },
                });
                dst
            }
            CE::Is(a, b, not, cmp) => {
                if matches!(&**b, CE::Lit(Value::Null)) {
                    let src = self.emit(a);
                    self.lit_cur += 1;
                    let dst = self.alloc_temp();
                    self.ops.push(FlatOp::IsNull { dst, src, not: *not });
                    return dst;
                }
                let ra = self.emit(a);
                let rb = self.emit(b);
                let dst = self.alloc_temp();
                self.ops.push(FlatOp::Is { dst, a: ra, b: rb, not: *not, cmp: *cmp });
                dst
            }
            CE::Between(x, lo, hi, not, c1, c2) => {
                let rx = self.emit(x);
                let rlo = self.emit(lo);
                let rhi = self.emit(hi);
                let dst = self.alloc_temp();
                self.ops.push(FlatOp::Between { dst, x: rx, lo: rlo, hi: rhi, not: *not, c1: *c1, c2: *c2 });
                dst
            }
            CE::Bin(BinOp::And, a, b, _) => {
                let ra = self.emit(a);
                let dst = self.alloc_temp();
                let jmp_idx = self.ops.len();
                self.ops.push(FlatOp::JumpIfFalseExact { src: ra, dst, target: 0 });
                let rb = self.emit(b);
                self.ops.push(FlatOp::And3 { dst, a: ra, b: rb });
                let end = self.ops.len() as u16;
                if let FlatOp::JumpIfFalseExact { target, .. } = &mut self.ops[jmp_idx] {
                    *target = end;
                }
                dst
            }
            CE::Bin(BinOp::Or, a, b, _) => {
                let ra = self.emit(a);
                let dst = self.alloc_temp();
                let jmp_idx = self.ops.len();
                self.ops.push(FlatOp::JumpIfTrueExact { src: ra, dst, target: 0 });
                let rb = self.emit(b);
                self.ops.push(FlatOp::Or3 { dst, a: ra, b: rb });
                let end = self.ops.len() as u16;
                if let FlatOp::JumpIfTrueExact { target, .. } = &mut self.ops[jmp_idx] {
                    *target = end;
                }
                dst
            }
            CE::Bin(op @ (BinOp::Eq | BinOp::Ne), a, b, cmp) if cmp.l.is_none() && cmp.r.is_none() && cmp.coll == Coll::Binary => {
                if let (CE::Func(fn_name, args), CE::Lit(Value::Text(s))) = (&**a, &**b) {
                    if fn_name == "typeof" && args.len() == 1 {
                        let src = self.emit(&args[0]);
                        self.lit_cur += 1;
                        let dst = self.alloc_temp();
                        self.ops.push(FlatOp::HasType { dst, src, tag: type_tag_of_str(s), eq: *op == BinOp::Eq });
                        return dst;
                    }
                }
                if let (CE::Lit(Value::Text(s)), CE::Func(fn_name, args)) = (&**a, &**b) {
                    if fn_name == "typeof" && args.len() == 1 {
                        self.lit_cur += 1;
                        let src = self.emit(&args[0]);
                        let dst = self.alloc_temp();
                        self.ops.push(FlatOp::HasType { dst, src, tag: type_tag_of_str(s), eq: *op == BinOp::Eq });
                        return dst;
                    }
                }
                let ra = self.emit(a);
                let rb = self.emit(b);
                let dst = self.alloc_temp();
                self.ops.push(FlatOp::Cmp { dst, op: *op, a: ra, b: rb, cmp: *cmp });
                dst
            }
            CE::Bin(op, a, b, cmp) => {
                let ra = self.emit(a);
                let rb = self.emit(b);
                let dst = self.alloc_temp();
                let inst = match op {
                    BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => FlatOp::Cmp { dst, op: *op, a: ra, b: rb, cmp: *cmp },
                    BinOp::Concat => FlatOp::Concat { dst, a: ra, b: rb },
                    BinOp::BitAnd | BinOp::BitOr | BinOp::Shl | BinOp::Shr => FlatOp::Bit { dst, op: *op, a: ra, b: rb },
                    BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Rem => FlatOp::Arith { dst, op: *op, a: ra, b: rb },
                    BinOp::And | BinOp::Or => unreachable!(),
                };
                self.ops.push(inst);
                dst
            }
            CE::Func(name, args) if args.len() == 1 => match name.as_str() {
                "typeof" => {
                    let src = self.emit(&args[0]);
                    let dst = self.alloc_temp();
                    self.ops.push(FlatOp::Typeof { dst, src });
                    dst
                }
                "length" | "char_length" | "character_length" => {
                    let src = self.emit(&args[0]);
                    let dst = self.alloc_temp();
                    self.ops.push(FlatOp::CharLen { dst, src });
                    dst
                }
                "lower" | "lcase" => {
                    let src = self.emit(&args[0]);
                    let dst = self.alloc_temp();
                    self.ops.push(FlatOp::AsciiCase { dst, src, upper: false });
                    dst
                }
                "upper" | "ucase" => {
                    let src = self.emit(&args[0]);
                    let dst = self.alloc_temp();
                    self.ops.push(FlatOp::AsciiCase { dst, src, upper: true });
                    dst
                }
                "likely" | "unlikely" => self.emit(&args[0]),
                _ => self.fallback(e),
            },
            CE::Func(name, args) if (args.len() == 2 || args.len() == 3) && matches!(name.as_str(), "substr" | "substring" | "mid") => {
                let src = self.emit(&args[0]);
                let p1 = self.emit(&args[1]);
                let p2 = if args.len() == 3 { self.emit(&args[2]) } else { u16::MAX };
                let dst = self.alloc_temp();
                self.ops.push(FlatOp::Substr { dst, src, p1, p2 });
                dst
            }
            _ => self.fallback(e),
        }
    }
}

fn build_flat_progs(row_width: usize, groups: &[&[CE]]) -> Option<(Vec<FlatProg>, Vec<Value>, usize)> {
    let mut max_param: Option<usize> = None;
    let mut lits: Vec<Value> = Vec::new();
    for g in groups {
        for e in *g {
            if !scan_flat_meta(e, &mut max_param, &mut lits) {
                return None;
            }
        }
    }
    let nparams = max_param.map_or(0, |m| m + 1);
    let param_base = row_width;
    let lit_base = param_base + nparams;
    let temp_base = lit_base + lits.len();
    if temp_base > 30000 {
        return None;
    }
    let mut comp = FlatCompiler { param_base: param_base as u16, lit_cur: lit_base as u16, next_temp: temp_base as u16, ops: Vec::new(), ces: Vec::new() };
    let mut progs = Vec::with_capacity(groups.len());
    for g in groups {
        comp.ops.clear();
        comp.ces.clear();
        let mut outs = Vec::with_capacity(g.len());
        for e in *g {
            outs.push(comp.emit(e));
        }
        progs.push(FlatProg { ops: std::mem::take(&mut comp.ops), outs, ces: std::mem::take(&mut comp.ces) });
    }
    if comp.next_temp > 60000 {
        return None;
    }
    let mut slots = vec![Value::Null; comp.next_temp as usize];
    for (i, v) in lits.into_iter().enumerate() {
        slots[lit_base + i] = v;
    }
    Some((progs, slots, nparams))
}

#[inline]
fn run_flat_prog(db: &Database, prog: &FlatProg, slots: &mut [Value], row_width: usize, params: &[Value]) -> Result<()> {
    let ops = &prog.ops;
    let mut pc = 0usize;
    while pc < ops.len() {
        match ops[pc] {
            FlatOp::IsNull { dst, src, not } => {
                let b = matches!(slots[src as usize], Value::Null) != not;
                slots[dst as usize] = Value::Integer(b as i64);
            }
            FlatOp::HasType { dst, src, tag, eq } => {
                let b = (val_type_tag(&slots[src as usize]) == tag) == eq;
                slots[dst as usize] = Value::Integer(b as i64);
            }
            FlatOp::Typeof { dst, src } => {
                let s = match slots[src as usize] {
                    Value::Null => "null",
                    Value::Integer(_) => "integer",
                    Value::Real(_) => "real",
                    Value::Text(_) => "text",
                    Value::Blob(_) => "blob",
                };
                if let Value::Text(t) = &mut slots[dst as usize] {
                    t.clear();
                    t.push_str(s);
                } else {
                    slots[dst as usize] = Value::Text(s.to_owned());
                }
            }
            FlatOp::CharLen { dst, src } => {
                let v = match &slots[src as usize] {
                    Value::Null => Value::Null,
                    Value::Text(s) => {
                        let bytes = s.as_bytes();
                        let len = match memchr_nul(bytes) {
                            None if s.is_ascii() => bytes.len(),
                            end => {
                                let slice = match end {
                                    Some(k) => &bytes[..k],
                                    None => bytes,
                                };
                                slice.iter().filter(|&&b| (b & 0xc0) != 0x80).count()
                            }
                        };
                        Value::Integer(len as i64)
                    }
                    Value::Blob(b) => Value::Integer(b.len() as i64),
                    other => func::call("length", std::slice::from_ref(other))?,
                };
                slots[dst as usize] = v;
            }
            FlatOp::AsciiCase { dst, src, upper } => {
                let d = dst as usize;
                let s_idx = src as usize;
                if matches!(slots[s_idx], Value::Null) {
                    slots[d] = Value::Null;
                } else if d > s_idx {
                    let (head, tail) = slots.split_at_mut(d);
                    match &head[s_idx] {
                        Value::Text(s) => {
                            if let Value::Text(out) = &mut tail[0] {
                                out.clear();
                                out.push_str(s);
                                if upper { out.make_ascii_uppercase(); } else { out.make_ascii_lowercase(); }
                            } else {
                                tail[0] = Value::Text(if upper { s.to_ascii_uppercase() } else { s.to_ascii_lowercase() });
                            }
                        }
                        other => {
                            tail[0] = func::call(if upper { "upper" } else { "lower" }, std::slice::from_ref(other))?;
                        }
                    }
                }
            }
            FlatOp::Substr { dst, src, p1, p2 } => {
                let d = dst as usize;
                let s_idx = src as usize;
                let i1 = p1 as usize;
                let i2 = if p2 == u16::MAX { None } else { Some(p2 as usize) };
                if matches!(slots[s_idx], Value::Null) || matches!(slots[i1], Value::Null) || i2.is_some_and(|k| matches!(slots[k], Value::Null)) {
                    slots[d] = Value::Null;
                } else if d > s_idx && d > i1 && i2.is_none_or(|k| d > k) {
                    let (head, tail) = slots.split_at_mut(d);
                    // func.rs's substr (SQLite 3.54.1's substrFunc), step for step.
                    let mut a1 = to_int(&head[i1]).unwrap_or(0);
                    let mut a2 = match i2 {
                        Some(k) => to_int(&head[k]).unwrap_or(0),
                        None => i64::MAX,
                    };
                    match &head[s_idx] {
                        Value::Text(s_str) => {
                            let bytes = s_str.as_bytes();
                            let s = match memchr_nul(bytes) {
                                Some(k) => &s_str[..k],
                                None => s_str.as_str(),
                            };
                            let ascii = s.is_ascii();
                            let len = if a1 < 0 {
                                if ascii { s.len() as i64 } else { s.chars().count() as i64 }
                            } else {
                                0
                            };
                            if a1 < 0 {
                                a1 += len;
                                if a1 < 0 {
                                    if a2 < 0 {
                                        a2 = 0;
                                    } else {
                                        a2 += a1;
                                    }
                                    a1 = 0;
                                }
                            } else if a1 > 0 {
                                a1 -= 1;
                            } else if a2 > 0 {
                                a2 -= 1;
                            }
                            if a2 < 0 {
                                a2 = if a2 < -a1 { a1 } else { -a2 };
                                a1 -= a2;
                            }
                            let start = a1.max(0) as usize;
                            let count = a2.max(0) as usize;
                            let sub: &str = if ascii {
                                let b0 = start.min(s.len());
                                let b1 = b0.saturating_add(count).min(s.len());
                                &s[b0..b1]
                            } else {
                                let mut idx = s.char_indices().map(|(i, _)| i).chain(std::iter::once(s.len()));
                                match idx.nth(start) {
                                    None => "",
                                    Some(b0) => {
                                        let b1 = if count == 0 { b0 } else { idx.nth(count - 1).unwrap_or(s.len()) };
                                        &s[b0..b1]
                                    }
                                }
                            };
                            if let Value::Text(out) = &mut tail[0] {
                                out.clear();
                                out.push_str(sub);
                            } else {
                                tail[0] = Value::Text(sub.to_owned());
                            }
                        }
                        other => {
                            tail[0] = match i2 {
                                Some(k) => func::call("substr", &[other.clone(), head[i1].clone(), head[k].clone()])?,
                                None => func::call("substr", &[other.clone(), head[i1].clone()])?,
                            };
                        }
                    }
                }
            }
            FlatOp::Pos { dst, src } => {
                let (d, s) = (dst as usize, src as usize);
                if d > s {
                    let (head, tail) = slots.split_at_mut(d);
                    copy_slot_val(&mut tail[0], &head[s]);
                }
            }
            FlatOp::Neg { dst, src } => {
                slots[dst as usize] = match &slots[src as usize] {
                    Value::Integer(i) => i.checked_neg().map_or(Value::Real(-(*i as f64)), Value::Integer),
                    Value::Real(r) => Value::Real(-*r),
                    Value::Null => Value::Null,
                    other => match numeric(other) {
                        Value::Integer(i) => i.checked_neg().map_or(Value::Real(-(i as f64)), Value::Integer),
                        Value::Real(r) => Value::Real(-r),
                        _ => Value::Null,
                    },
                };
            }
            FlatOp::Not { dst, src } => {
                slots[dst as usize] = match truth(&slots[src as usize]) {
                    None => Value::Null,
                    Some(b) => Value::Integer(!b as i64),
                };
            }
            FlatOp::BitNot { dst, src } => {
                slots[dst as usize] = to_int(&slots[src as usize]).map_or(Value::Null, |i| Value::Integer(!i));
            }
            FlatOp::Arith { dst, op, a, b } => {
                let v = match (&slots[a as usize], &slots[b as usize]) {
                    (Value::Null, _) | (_, Value::Null) => Value::Null,
                    (Value::Integer(x), Value::Integer(y)) if op == BinOp::Rem => {
                        if *y == 0 { Value::Null } else { Value::Integer(x.wrapping_rem(*y)) }
                    }
                    (Value::Integer(x), Value::Integer(y)) => arith(op, Value::Integer(*x), Value::Integer(*y)),
                    (Value::Real(x), Value::Real(y)) if op != BinOp::Rem => {
                        if op == BinOp::Div && *y == 0.0 {
                            Value::Null
                        } else {
                            let r = match op {
                                BinOp::Add => *x + *y,
                                BinOp::Sub => *x - *y,
                                BinOp::Mul => *x * *y,
                                _ => *x / *y,
                            };
                            if r.is_nan() { Value::Null } else { Value::Real(r) }
                        }
                    }
                    (Value::Integer(x), Value::Real(y)) if op != BinOp::Rem => {
                        let xf = *x as f64;
                        if op == BinOp::Div && *y == 0.0 {
                            Value::Null
                        } else {
                            let r = match op {
                                BinOp::Add => xf + *y,
                                BinOp::Sub => xf - *y,
                                BinOp::Mul => xf * *y,
                                _ => xf / *y,
                            };
                            if r.is_nan() { Value::Null } else { Value::Real(r) }
                        }
                    }
                    (Value::Real(x), Value::Integer(y)) if op != BinOp::Rem => {
                        let yf = *y as f64;
                        if op == BinOp::Div && yf == 0.0 {
                            Value::Null
                        } else {
                            let r = match op {
                                BinOp::Add => *x + yf,
                                BinOp::Sub => *x - yf,
                                BinOp::Mul => *x * yf,
                                _ => *x / yf,
                            };
                            if r.is_nan() { Value::Null } else { Value::Real(r) }
                        }
                    }
                    (x, y) => {
                        if op == BinOp::Rem {
                            match (numeric(x), numeric(y)) {
                                (Value::Integer(i), Value::Integer(j)) => arith(op, Value::Integer(i), Value::Integer(j)),
                                _ => match (to_int(x).unwrap_or(0), to_int(y).unwrap_or(0)) {
                                    (_, 0) => Value::Null,
                                    (i, j) => Value::Real(i.checked_rem(j).unwrap_or(0) as f64),
                                },
                            }
                        } else {
                            arith(op, numeric(x), numeric(y))
                        }
                    }
                };
                slots[dst as usize] = v;
            }
            FlatOp::Bit { dst, op, a, b } => {
                let v = if matches!(slots[a as usize], Value::Null) || matches!(slots[b as usize], Value::Null) {
                    Value::Null
                } else {
                    let (i, j) = (to_int(&slots[a as usize]).unwrap_or(0), to_int(&slots[b as usize]).unwrap_or(0));
                    Value::Integer(match op {
                        BinOp::BitAnd => i & j,
                        BinOp::BitOr => i | j,
                        _ => {
                            let (left, n) = if (op == BinOp::Shl) == (j >= 0) { (true, j.unsigned_abs()) } else { (false, j.unsigned_abs()) };
                            if n >= 64 {
                                if left || i >= 0 { 0 } else { -1 }
                            } else if left {
                                i << n
                            } else {
                                i >> n
                            }
                        }
                    })
                };
                slots[dst as usize] = v;
            }
            FlatOp::Concat { dst, a, b } => {
                let (d, ia, ib) = (dst as usize, a as usize, b as usize);
                if matches!(slots[ia], Value::Null) || matches!(slots[ib], Value::Null) {
                    slots[d] = Value::Null;
                } else if d > ia.max(ib) {
                    let (head, tail) = slots.split_at_mut(d);
                    let push_val = |out: &mut String, v: &Value| match v {
                        Value::Text(s) => out.push_str(s),
                        Value::Integer(i) => {
                            use std::fmt::Write;
                            let _ = write!(out, "{i}");
                        }
                        other => {
                            if let Some(t) = to_text(other) {
                                out.push_str(&t);
                            }
                        }
                    };
                    if let Value::Text(out) = &mut tail[0] {
                        out.clear();
                        push_val(out, &head[ia]);
                        push_val(out, &head[ib]);
                    } else {
                        let mut out = String::with_capacity(32);
                        push_val(&mut out, &head[ia]);
                        push_val(&mut out, &head[ib]);
                        tail[0] = Value::Text(out);
                    }
                }
            }
            FlatOp::Cmp { dst, op, a, b, cmp } => {
                let x = &slots[a as usize];
                let y = &slots[b as usize];
                let res = if matches!(x, Value::Null) || matches!(y, Value::Null) {
                    None
                } else if cmp.l.is_none() && cmp.r.is_none() {
                    let o = match (x, y) {
                        (Value::Integer(xi), Value::Integer(yi)) => xi.cmp(yi),
                        (Value::Real(xr), Value::Real(yr)) => xr.partial_cmp(yr).unwrap_or(Ordering::Equal),
                        (Value::Integer(xi), Value::Real(yr)) => super::convert::int_real(*xi, *yr),
                        (Value::Real(xr), Value::Integer(yi)) => super::convert::int_real(*yi, *xr).reverse(),
                        (Value::Text(xs), Value::Text(ys)) if cmp.coll == Coll::Binary => xs.as_bytes().cmp(ys.as_bytes()),
                        _ => compare(x, y, cmp.coll),
                    };
                    Some(match op {
                        BinOp::Eq => o == Ordering::Equal,
                        BinOp::Ne => o != Ordering::Equal,
                        BinOp::Lt => o == Ordering::Less,
                        BinOp::Le => o != Ordering::Greater,
                        BinOp::Gt => o == Ordering::Greater,
                        _ => o != Ordering::Less,
                    })
                } else {
                    cmp_op(op, &conv_cow(Cow::Borrowed(x), cmp.l), &conv_cow(Cow::Borrowed(y), cmp.r), cmp.coll)
                };
                slots[dst as usize] = res.map_or(Value::Null, |b| Value::Integer(b as i64));
            }
            FlatOp::Is { dst, a, b, not, cmp } => {
                let x = conv_cow(Cow::Borrowed(&slots[a as usize]), cmp.l);
                let y = conv_cow(Cow::Borrowed(&slots[b as usize]), cmp.r);
                let same = match (&*x, &*y) {
                    (Value::Null, Value::Null) => true,
                    (Value::Null, _) | (_, Value::Null) => false,
                    (a_v, b_v) => compare(a_v, b_v, cmp.coll) == Ordering::Equal,
                };
                slots[dst as usize] = Value::Integer((same != not) as i64);
            }
            FlatOp::Between { dst, x, lo, hi, not, c1, c2 } => {
                let vx = &slots[x as usize];
                let vlo = &slots[lo as usize];
                let vhi = &slots[hi as usize];
                let r = if c1.l.is_none() && c1.r.is_none() && c2.l.is_none() && c2.r.is_none() {
                    if let (Value::Integer(xi), Value::Integer(li), Value::Integer(hi_i)) = (vx, vlo, vhi) {
                        Some(*xi >= *li && *xi <= *hi_i)
                    } else {
                        and3(cmp_op(BinOp::Ge, vx, vlo, c1.coll), cmp_op(BinOp::Le, vx, vhi, c2.coll))
                    }
                } else {
                    let ge = cmp_op(BinOp::Ge, &conv_cow(Cow::Borrowed(vx), c1.l), &conv_cow(Cow::Borrowed(vlo), c1.r), c1.coll);
                    let le = cmp_op(BinOp::Le, &conv_cow(Cow::Borrowed(vx), c2.l), &conv_cow(Cow::Borrowed(vhi), c2.r), c2.coll);
                    and3(ge, le)
                };
                let r = if not { r.map(|b| !b) } else { r };
                slots[dst as usize] = r.map_or(Value::Null, |b| Value::Integer(b as i64));
            }
            FlatOp::JumpIfFalseExact { src, dst, target } => {
                if truth(&slots[src as usize]) == Some(false) {
                    slots[dst as usize] = Value::Integer(0);
                    pc = target as usize;
                    continue;
                }
            }
            FlatOp::JumpIfTrueExact { src, dst, target } => {
                if truth(&slots[src as usize]) == Some(true) {
                    slots[dst as usize] = Value::Integer(1);
                    pc = target as usize;
                    continue;
                }
            }
            FlatOp::And3 { dst, a, b } => {
                slots[dst as usize] = and3(truth(&slots[a as usize]), truth(&slots[b as usize])).map_or(Value::Null, |v| Value::Integer(v as i64));
            }
            FlatOp::Or3 { dst, a, b } => {
                let (ta, tb) = (truth(&slots[a as usize]), truth(&slots[b as usize]));
                let r = match (ta, tb) {
                    (_, Some(true)) => Some(true),
                    (Some(false), Some(false)) => Some(false),
                    _ => None,
                };
                slots[dst as usize] = r.map_or(Value::Null, |v| Value::Integer(v as i64));
            }
            FlatOp::Fallback { dst, ce_idx } => {
                let v = {
                    let env = Env { row: &slots[..row_width], aggs: &[], outer: None, params };
                    Runner::light(db).eval(&prog.ces[ce_idx as usize], &env)?
                };
                slots[dst as usize] = v;
            }
        }
        pc += 1;
    }
    Ok(())
}

#[inline]
fn memchr_nul(b: &[u8]) -> Option<usize> {
    b.iter().position(|&c| c == 0)
}

fn collect_params(e: &CE, used: &mut Vec<usize>) {
    match e {
        CE::Param(n) => {
            if !used.contains(n) {
                used.push(*n);
            }
        }
        CE::Unary(_, a) | CE::Cast(a, _) => collect_params(a, used),
        CE::Bin(_, a, b, _) | CE::Is(a, b, ..) => {
            collect_params(a, used);
            collect_params(b, used);
        }
        CE::Between(a, b, c, ..) => {
            collect_params(a, used);
            collect_params(b, used);
            collect_params(c, used);
        }
        CE::Func(_, args) => {
            for a in args {
                collect_params(a, used);
            }
        }
        CE::InList(a, list, _) => {
            collect_params(a, used);
            for (x, _) in list {
                collect_params(x, used);
            }
        }
        CE::Like { e, pat, esc, .. } => {
            collect_params(e, used);
            collect_params(pat, used);
            if let Some(x) = esc {
                collect_params(x, used);
            }
        }
        CE::Case { base, whens, otherwise } => {
            if let Some(b) = base {
                collect_params(b, used);
            }
            for (a, b, _) in whens {
                collect_params(a, used);
                collect_params(b, used);
            }
            if let Some(o) = otherwise {
                collect_params(o, used);
            }
        }
        _ => {}
    }
}

/// Evaluates a compiled CHECK plan against `params` without allocating result vectors or cloning
/// column names. Returns `Ok(Some(index))` for the first CHECK expression whose truth is `false`.
pub(crate) fn eval_checks(db: &Database, plan: &SelPlan, params: &[Value]) -> Result<Option<usize>> {
    if plan.cores.len() == 1 && plan.sort.is_empty() && plan.limit.is_none() && plan.offset.is_none() {
        let c = &plan.cores[0].1;
        if c.levels.is_empty() && c.values.is_none() && !c.is_agg && !c.distinct && c.pre.is_empty() {
            let sub = c.result.iter().any(has_sub);
            if !sub {
                if let Ok(mut guard) = plan.check_vm.try_borrow_mut() {
                    if guard.is_none() {
                        if let Some((mut progs, slots, _)) = build_flat_progs(0, &[&c.result]) {
                            let mut used_params = Vec::new();
                            for e in &c.result {
                                collect_params(e, &mut used_params);
                            }
                            used_params.sort_unstable();
                            *guard = Some(FlatCheckVm { prog: progs.pop().expect("one"), slots, used_params });
                        }
                    }
                    if let Some(vm) = guard.as_mut() {
                        for &p in &vm.used_params {
                            match params.get(p) {
                                Some(v) => copy_slot_val(&mut vm.slots[p], v),
                                None => vm.slots[p] = Value::Null,
                            }
                        }
                        run_flat_prog(db, &vm.prog, &mut vm.slots, 0, params)?;
                        for (k, &out) in vm.prog.outs.iter().enumerate() {
                            if truth(&vm.slots[out as usize]) == Some(false) {
                                return Ok(Some(k));
                            }
                        }
                        return Ok(None);
                    }
                }
            }
            let runner = if sub {
                Runner::new(db)
            } else {
                Runner::light(db)
            };
            let env = Env { row: &[], aggs: &[], outer: None, params };
            for (k, e) in c.result.iter().enumerate() {
                if truth(&runner.eval(e, &env)?) == Some(false) {
                    return Ok(Some(k));
                }
            }
            return Ok(None);
        }
    }
    let mut failed = None;
    Runner::new(db).run_select_ref(plan, None, params, &mut |row| {
        for (k, v) in row.iter().enumerate() {
            if truth(v) == Some(false) {
                failed = Some(k);
                break;
            }
        }
        Ok(false)
    })?;
    Ok(failed)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum DirectKind {
    Scan,
    ExactRowid,
}

#[derive(Clone, Copy)]
enum FastRowidPred {
    None,
    ModEq { div: i64, rem: i64, eq: bool },
}

/// Evaluates an UPDATE or DELETE's WHERE (and, for UPDATE, SET expressions) directly on a table's
/// B-tree rows in one pass (no intermediate `RowList`), reusing a single flat register file across
/// all rows and across repeated executions of the same statement.
pub(crate) struct DirectEval {
    plan: Rc<SelPlan>,
    slots: Vec<Value>,
    row_width: usize,
    nparams: usize,
    filter_prog: FlatProg,
    set_prog: FlatProg,
    rowid_pred: FastRowidPred,
    filter_cols: Vec<(usize, bool)>,
    any_filter_col: bool,
    has_filters: bool,
    rest_cols: Vec<(usize, bool)>,
    filter_mask: Vec<bool>,
    enc: crate::file::header::TextEncoding,
}

impl DirectEval {
    pub(crate) fn try_new(db: &Database, plan: Rc<SelPlan>, extra_read: &[bool], params: &[Value]) -> Option<(DirectKind, DirectEval)> {
        if plan.cores.len() != 1 || !plan.sort.is_empty() || plan.limit.is_some() || plan.offset.is_some() {
            return None;
        }
        let c = &plan.cores[0].1;
        if c.values.is_some() || c.is_agg || c.distinct || c.levels.len() != 1 || !c.right.is_empty() {
            return None;
        }
        let lv = &c.levels[0];
        if lv.left || !lv.on.is_empty() || !lv.gen.is_empty() {
            return None;
        }
        let Src::Table(t) = &lv.src else { return None };
        if t.without_rowid || t.storage.len() != t.columns.len() || t.storage.iter().enumerate().any(|(i, &col)| i != col) || t.columns.iter().any(|col| col.default_unreadable) {
            return None;
        }
        if c.pre.iter().any(has_sub) || c.result.iter().any(has_sub) || lv.filters.iter().any(has_sub) {
            return None;
        }
        let kind = match &lv.access {
            Access::Scan => DirectKind::Scan,
            Access::Rowid { eq: Some(eq), .. } if !has_sub(eq) => DirectKind::ExactRowid,
            _ => return None,
        };
        let ncols = t.columns.len();
        let mut f_read = vec![false; 1 + ncols];
        let mut f_all = false;
        for f in &lv.filters {
            collect_cols(f, &mut f_read, &mut f_all);
        }
        if f_all {
            return None;
        }
        let filter_mask: Vec<bool> = (0..ncols).map(|col| t.rowid_alias != Some(col) && f_read[1 + col]).collect();
        let filter_cols: Vec<(usize, bool)> = (0..ncols).filter(|&c| filter_mask[c]).map(|c| (c, t.columns[c].affinity == Affinity::Real)).collect();
        let any_filter_col = !filter_cols.is_empty();
        let has_filters = !lv.filters.is_empty();
        let mut s_read = vec![false; 1 + ncols];
        let mut s_all = false;
        for e in &c.result[1..] {
            collect_cols(e, &mut s_read, &mut s_all);
        }
        if s_all {
            return None;
        }
        let (mut progs, mut slots, nparams) = build_flat_progs(c.width, &[&lv.filters, &c.result[1..]])?;
        for k in 0..nparams {
            if let Some(v) = params.get(k) {
                slots[c.width + k] = v.clone();
            }
        }
        let set_prog = progs.pop().expect("set");
        let filter_prog = progs.pop().expect("filter");
        let rest_cols: Vec<(usize, bool)> = (0..ncols)
            .filter(|&col| t.rowid_alias != Some(col) && !filter_mask[col] && (s_read[1 + col] || extra_read.get(col).copied().unwrap_or(false)))
            .map(|c| (c, t.columns[c].affinity == Affinity::Real))
            .collect();
        let row_width = c.width;
        let rowid_pred = if lv.filters.len() == 1 && !any_filter_col {
            let is_rid = |e: &CE| matches!(e, CE::Col { depth: 0, idx } if *idx == 0 || t.rowid_alias.is_some_and(|a| *idx == 1 + a));
            match &lv.filters[0] {
                CE::Bin(op @ (BinOp::Eq | BinOp::Ne), lhs, rhs, cmp) if cmp.l.is_none() && cmp.r.is_none() => match (&**lhs, &**rhs) {
                    (CE::Bin(BinOp::Rem, rl, rr, _), CE::Lit(Value::Integer(rem))) if is_rid(rl) => match &**rr {
                        CE::Lit(Value::Integer(div)) if *div != 0 => FastRowidPred::ModEq { div: *div, rem: *rem, eq: *op == BinOp::Eq },
                        _ => FastRowidPred::None,
                    },
                    _ => FastRowidPred::None,
                },
                _ => FastRowidPred::None,
            }
        } else {
            FastRowidPred::None
        };
        let enc = db.cached_header().text_encoding;
        Some((kind, DirectEval { plan, slots, row_width, nparams, filter_prog, set_prog, rowid_pred, filter_cols, any_filter_col, has_filters, rest_cols, filter_mask, enc }))
    }

    #[inline]
    pub(crate) fn bind_params(&mut self, params: &[Value]) {
        for k in 0..self.nparams {
            match params.get(k) {
                Some(v) => copy_slot_val(&mut self.slots[self.row_width + k], v),
                None => self.slots[self.row_width + k] = Value::Null,
            }
        }
    }

    #[inline]
    pub(crate) fn cols(&self, ncols: usize) -> &[Value] {
        &self.slots[1..1 + ncols]
    }

    pub(crate) fn pre_ok(&self, db: &Database, params: &[Value]) -> Result<bool> {
        let c = &self.plan.cores[0].1;
        if c.pre.is_empty() {
            return Ok(true);
        }
        let runner = Runner::light(db);
        let env = Env { row: &self.slots[..self.row_width], aggs: &[], outer: None, params };
        for p in &c.pre {
            if truth(&runner.eval(p, &env)?) != Some(true) {
                return Ok(false);
            }
        }
        Ok(true)
    }

    #[inline]
    pub(crate) fn exact_rowid(&self, db: &Database, params: &[Value]) -> Result<Option<i64>> {
        let lv = &self.plan.cores[0].1.levels[0];
        let Access::Rowid { eq: Some(k), .. } = &lv.access else { return Ok(None) };
        match k {
            CE::Lit(Value::Integer(i)) => return Ok(Some(*i)),
            CE::Param(n) => {
                return Ok(match params.get(*n) {
                    Some(Value::Integer(i)) => Some(*i),
                    Some(other) => rowid_key(other.clone()),
                    None => None,
                });
            }
            _ => {}
        }
        let runner = Runner::light(db);
        let env = Env { row: &self.slots[..self.row_width], aggs: &[], outer: None, params };
        Ok(rowid_key(runner.eval(k, &env)?))
    }

    /// True when WHERE reads only the rowid (or rowid alias), so non-matching rows can be rejected
    /// before touching the cell's payload bytes.
    pub(crate) fn filter_rowid_only(&self) -> bool {
        self.has_filters && !self.any_filter_col
    }

    #[inline(always)]
    pub(crate) fn passes_rowid(&mut self, db: &Database, rowid: i64, rowid_alias: Option<usize>, params: &[Value]) -> Result<bool> {
        if let FastRowidPred::ModEq { div, rem, eq } = self.rowid_pred {
            return Ok((rowid.wrapping_rem(div) == rem) == eq);
        }
        self.slots[0] = Value::Integer(rowid);
        if let Some(a) = rowid_alias {
            self.slots[1 + a] = Value::Integer(rowid);
        }
        run_flat_prog(db, &self.filter_prog, &mut self.slots, self.row_width, params)?;
        for &out in &self.filter_prog.outs {
            if truth(&self.slots[out as usize]) != Some(true) {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Parses `payload` into `fields`, checks WHERE (if not already checked by `passes_rowid`),
    /// decodes needed columns into `self.slots[1..]`, and evaluates SET expressions in place in
    /// `self.slots` (zero heap allocations for text concatenations and scalar ops).
    #[inline]
    pub(crate) fn eval_row(&mut self, db: &Database, t: &Table, rowid: i64, payload: &[u8], rowid_checked: bool, fields: &mut Vec<(u64, usize, usize)>, params: &[Value]) -> Result<bool> {
        let ncols = t.columns.len();
        self.slots[0] = Value::Integer(rowid);
        if let Some(a) = t.rowid_alias {
            self.slots[1 + a] = Value::Integer(rowid);
        }
        let enc = self.enc;
        record::parse_fields(payload, fields)?;
        let short = fields.len() < ncols;
        if !rowid_checked && self.has_filters {
            for &(idx, is_real) in &self.filter_cols {
                if idx < fields.len() {
                    let (st, s, e) = fields[idx];
                    put_raw(&mut self.slots[1 + idx], record::raw_value(st, &payload[s..e]), enc);
                } else {
                    self.slots[1 + idx] = t.columns[idx].default.clone().unwrap_or(Value::Null);
                }
                if is_real {
                    if let Value::Integer(x) = self.slots[1 + idx] {
                        self.slots[1 + idx] = Value::Real(x as f64);
                    }
                }
            }
            run_flat_prog(db, &self.filter_prog, &mut self.slots, self.row_width, params)?;
            for &out in &self.filter_prog.outs {
                if truth(&self.slots[out as usize]) != Some(true) {
                    return Ok(false);
                }
            }
        }
        if !short {
            for &(idx, is_real) in &self.rest_cols {
                let (st, s, e) = fields[idx];
                put_raw(&mut self.slots[1 + idx], record::raw_value(st, &payload[s..e]), enc);
                if is_real {
                    if let Value::Integer(x) = self.slots[1 + idx] {
                        self.slots[1 + idx] = Value::Real(x as f64);
                    }
                }
            }
        } else {
            for idx in 0..ncols {
                if !self.filter_mask[idx] && t.rowid_alias != Some(idx) {
                    if idx < fields.len() {
                        let (st, s, e) = fields[idx];
                        put_raw(&mut self.slots[1 + idx], record::raw_value(st, &payload[s..e]), enc);
                    } else {
                        self.slots[1 + idx] = t.columns[idx].default.clone().unwrap_or(Value::Null);
                    }
                    if t.columns[idx].affinity == Affinity::Real {
                        if let Value::Integer(x) = self.slots[1 + idx] {
                            self.slots[1 + idx] = Value::Real(x as f64);
                        }
                    }
                }
            }
        }
        run_flat_prog(db, &self.set_prog, &mut self.slots, self.row_width, params)?;
        Ok(true)
    }

    /// Evaluates WHERE (when not already checked by `passes_rowid`) and decodes only indexed
    /// columns (`rest_cols`) for `DELETE`, skipping `parse_fields` completely when no payload
    /// column is needed.
    #[inline]
    pub(crate) fn eval_delete_row(&mut self, db: &Database, t: &Table, rowid: i64, payload: &[u8], rowid_checked: bool, fields: &mut Vec<(u64, usize, usize)>, params: &[Value]) -> Result<bool> {
        // The rowid (and its INTEGER PRIMARY KEY column) first, before any early return: the index
        // entries to delete are made from these slots, and an index may hold that column.
        self.slots[0] = Value::Integer(rowid);
        if let Some(a) = t.rowid_alias {
            self.slots[1 + a] = Value::Integer(rowid);
        }
        let need_filter = !rowid_checked && self.has_filters;
        if !need_filter && self.rest_cols.is_empty() {
            return Ok(true);
        }
        let ncols = t.columns.len();
        let enc = self.enc;
        let need_parse = (need_filter && self.any_filter_col) || !self.rest_cols.is_empty();
        let short = if need_parse {
            record::parse_fields(payload, fields)?;
            fields.len() < ncols
        } else {
            false
        };
        if need_filter {
            for &(idx, is_real) in &self.filter_cols {
                if idx < fields.len() {
                    let (st, s, e) = fields[idx];
                    put_raw(&mut self.slots[1 + idx], record::raw_value(st, &payload[s..e]), enc);
                } else {
                    self.slots[1 + idx] = t.columns[idx].default.clone().unwrap_or(Value::Null);
                }
                if is_real {
                    if let Value::Integer(x) = self.slots[1 + idx] {
                        self.slots[1 + idx] = Value::Real(x as f64);
                    }
                }
            }
            run_flat_prog(db, &self.filter_prog, &mut self.slots, self.row_width, params)?;
            for &out in &self.filter_prog.outs {
                if truth(&self.slots[out as usize]) != Some(true) {
                    return Ok(false);
                }
            }
        }
        if !self.rest_cols.is_empty() {
            if !short {
                for &(idx, is_real) in &self.rest_cols {
                    let (st, s, e) = fields[idx];
                    put_raw(&mut self.slots[1 + idx], record::raw_value(st, &payload[s..e]), enc);
                    if is_real {
                        if let Value::Integer(x) = self.slots[1 + idx] {
                            self.slots[1 + idx] = Value::Real(x as f64);
                        }
                    }
                }
            } else {
                for &(idx, is_real) in &self.rest_cols {
                    if idx < fields.len() {
                        let (st, s, e) = fields[idx];
                        put_raw(&mut self.slots[1 + idx], record::raw_value(st, &payload[s..e]), enc);
                    } else {
                        self.slots[1 + idx] = t.columns[idx].default.clone().unwrap_or(Value::Null);
                    }
                    if is_real {
                        if let Value::Integer(x) = self.slots[1 + idx] {
                            self.slots[1 + idx] = Value::Real(x as f64);
                        }
                    }
                }
            }
        }
        Ok(true)
    }

    /// Copies the evaluated SET values into `self.slots[1..1+ncols]` (with column affinities) while
    /// preserving `old_targets` and keeping every `String`/`Vec` capacity alive across rows.
    #[inline]
    pub(crate) fn apply_sets(&mut self, ncols: usize, targets: &[usize], t: &Table, old_targets: &mut [Value]) -> &mut [Value] {
        for (j, &ci) in targets.iter().enumerate() {
            copy_slot_val(&mut old_targets[j], &self.slots[1 + ci]);
        }
        // First handle any SET expression whose output slot aliases a column slot (`SET a = b, b = a`),
        // then copy temp/lit/param slots into `1 + ci` reusing `String` capacities!
        let base_after_cols = 1 + ncols;
        let has_col_src = self.set_prog.outs.iter().any(|&s| (s as usize) < base_after_cols);
        if has_col_src {
            // Copy from `old_targets` when `out == 1 + targets[k]`, else from `slots[out]`.
            for (j, &ci) in targets.iter().enumerate() {
                let out = self.set_prog.outs[j] as usize;
                let aff = t.columns[ci].affinity;
                if out < base_after_cols {
                    if let Some(prev_j) = targets[..j].iter().position(|&prev_ci| 1 + prev_ci == out) {
                        copy_slot_aff(&mut self.slots[1 + ci], &old_targets[prev_j], aff);
                    } else if out != 1 + ci {
                        let (lo, hi) = if 1 + ci < out {
                            let (h, tl) = self.slots.split_at_mut(out);
                            (&mut h[1 + ci], &tl[0])
                        } else {
                            let (h, tl) = self.slots.split_at_mut(1 + ci);
                            (&mut tl[0], &h[out])
                        };
                        copy_slot_aff(lo, hi, aff);
                    } else {
                        in_place_aff(&mut self.slots[1 + ci], aff);
                    }
                } else {
                    let (head, tail) = self.slots.split_at_mut(out);
                    copy_slot_aff(&mut head[1 + ci], &tail[0], aff);
                }
            }
        } else {
            for (j, &ci) in targets.iter().enumerate() {
                let out = self.set_prog.outs[j] as usize;
                let (head, tail) = self.slots.split_at_mut(out);
                copy_slot_aff(&mut head[1 + ci], &tail[0], t.columns[ci].affinity);
            }
        }
        &mut self.slots[1..1 + ncols]
    }
}

#[inline]
fn in_place_aff(dst: &mut Value, aff: Affinity) {
    let needs = matches!(
        (aff, &*dst),
        (Affinity::Text, Value::Integer(_) | Value::Real(_))
            | (Affinity::Integer | Affinity::Numeric, Value::Text(_) | Value::Real(_))
            | (Affinity::Real, Value::Text(_) | Value::Integer(_))
    );
    if needs {
        *dst = apply_affinity(std::mem::replace(dst, Value::Null), aff);
    }
}

#[inline]
fn copy_slot_aff(dst: &mut Value, src: &Value, aff: Affinity) {
    match (aff, src) {
        (Affinity::Text | Affinity::Blob, Value::Text(s)) => {
            if let Value::Text(d) = dst {
                d.clear();
                d.push_str(s);
            } else {
                *dst = Value::Text(s.clone());
            }
        }
        (Affinity::Blob, Value::Blob(b)) => {
            if let Value::Blob(d) = dst {
                d.clear();
                d.extend_from_slice(b);
            } else {
                *dst = Value::Blob(b.clone());
            }
        }
        (_, Value::Null) => *dst = Value::Null,
        (Affinity::Integer | Affinity::Numeric | Affinity::Blob, Value::Integer(i)) => *dst = Value::Integer(*i),
        (Affinity::Real, Value::Integer(i)) => *dst = Value::Real(*i as f64),
        (Affinity::Real | Affinity::Blob, Value::Real(r)) => *dst = Value::Real(*r),
        (Affinity::Integer | Affinity::Numeric, Value::Real(r)) => *dst = apply_affinity(Value::Real(*r), aff),
        (Affinity::Text, Value::Integer(i)) => {
            if let Value::Text(d) = dst {
                d.clear();
                use std::fmt::Write;
                let _ = write!(d, "{i}");
            } else {
                *dst = Value::Text(i.to_string());
            }
        }
        _ => *dst = apply_affinity(src.clone(), aff),
    }
}

pub(crate) fn run_stmt(db: &Database, stmt: Stmt, params: &[Value], emit: &mut dyn FnMut(&[Value]) -> bool) -> Result<Vec<String>> {
    match stmt {
        Stmt::Select(s) => {
            let mut c = Compiler::new(db);
            let plan = c.select(&s, None)?;
            let r = Runner::new(db);
            r.run_select_ref(&plan, None, params, &mut |row| Ok(emit(row)))?;
            Ok(plan.names.clone())
        }
        Stmt::ShowTables => {
            for t in db.cached_tables().iter().filter(|t| !t.name.to_ascii_lowercase().starts_with("sqlite_")) {
                if !emit(&[Value::Text(t.name.clone())]) {
                    break;
                }
            }
            Ok(vec!["Tables_in_main".into()])
        }
        Stmt::ShowColumns(name) => {
            let t = db.cached_table(&name).ok_or_else(|| sql_err(format!("no such table: {name}")))?;
            for (i, col) in t.columns.iter().enumerate() {
                let default = col.default.as_ref().map_or(Value::Null, |v| Value::Text(v.to_string()));
                let row = [
                    Value::Text(col.name.clone()),
                    Value::Text(col.decl_type.clone()),
                    Value::Text(if col.not_null || col.primary_key { "NO" } else { "YES" }.into()),
                    Value::Text(if col.primary_key { "PRI" } else { "" }.into()),
                    default,
                    Value::Text(if t.rowid_alias == Some(i) { "auto_increment" } else { "" }.into()),
                ];
                if !emit(&row) {
                    break;
                }
            }
            Ok(["Field", "Type", "Null", "Key", "Default", "Extra"].iter().map(|s| s.to_string()).collect())
        }
        Stmt::Pragma { schema, name, value } => {
            let r = db.pragma_in(schema.as_deref(), &name, value.as_deref())?;
            for row in &r.rows {
                if !emit(row) {
                    break;
                }
            }
            Ok(r.columns)
        }
        _ => Err(Error::Sql("not a query: use Database::execute for statements that change the database".into())),
    }
}
