//! The parsed statement.

use crate::value::Value;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BinOp {
    Or,
    And,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    Concat,
    BitAnd,
    BitOr,
    Shl,
    Shr,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnOp {
    Neg,
    Pos,
    Not,
    BitNot,
}

#[derive(Clone, Debug)]
pub enum Expr {
    Lit(Value),
    /// A parameter, numbered from 0.
    Param(usize),
    /// `dq`: written as a bare "name", which is a string when it names no column (SQLite's
    /// double-quoted string fallback).
    Col { table: Option<String>, name: String, dq: bool },
    Unary(UnOp, Box<Expr>),
    Bin(BinOp, Box<Expr>, Box<Expr>),
    /// `a IS b`, `a IS NOT b` (`IS [NOT] DISTINCT FROM` turned into these).
    Is { l: Box<Expr>, r: Box<Expr>, not: bool },
    Between { e: Box<Expr>, lo: Box<Expr>, hi: Box<Expr>, not: bool },
    InList { e: Box<Expr>, list: Vec<Expr>, not: bool },
    InSelect { e: Box<Expr>, sel: Box<Select>, not: bool },
    /// LIKE (glob false) or GLOB.
    Like { e: Box<Expr>, pat: Box<Expr>, esc: Option<Box<Expr>>, not: bool, glob: bool },
    Case { base: Option<Box<Expr>>, whens: Vec<(Expr, Expr)>, otherwise: Option<Box<Expr>> },
    Cast(Box<Expr>, String),
    /// `order`: an aggregate's own ORDER BY (`string_agg(x, ',' ORDER BY y)`), the order its
    /// rows are given to it in; empty for any other call.
    /// `filter`: an aggregate's FILTER (WHERE ...), the rows it is given; None for any other call.
    Func { name: String, args: Vec<Expr>, star: bool, distinct: bool, order: Vec<OrderTerm>, filter: Option<Box<Expr>> },
    Exists(Box<Select>),
    Subquery(Box<Select>),
    Collate(Box<Expr>, String),
    /// `(a, b, ...)`: a row value. The parser turns comparisons of them into comparisons of
    /// their parts; one left anywhere else is "row value misused".
    Row(Vec<Expr>),
    /// A window call: `func(...) [FILTER (WHERE ...)] OVER (...)`; `func` is an `Expr::Func`.
    Window { func: Box<Expr>, filter: Option<Box<Expr>>, over: WindowOver },
    /// RAISE(IGNORE) (no message) or RAISE(ROLLBACK | ABORT | FAIL, message), in a trigger.
    /// The message is an expression (None for IGNORE).
    Raise(RaiseKind, Option<Box<Expr>>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RaiseKind {
    Ignore,
    Rollback,
    Abort,
    Fail,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Timing {
    Before,
    After,
    InsteadOf,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TriggerEvent {
    Insert,
    Delete,
    /// UPDATE [OF columns]: empty for any column.
    Update(Vec<String>),
}

/// Part of a trigger's text: as written, or a NEW.x / OLD.x reference (the row's value, put in
/// as a parameter when the trigger runs).
#[derive(Clone, Debug)]
pub enum Piece {
    Text(String),
    Ref { new: bool, col: String },
}

/// A trigger as its CREATE TRIGGER defines it (lang_createtrigger.html).
#[derive(Clone, Debug)]
pub struct TriggerDef {
    pub name: String,
    pub table: String,
    pub timing: Timing,
    pub event: TriggerEvent,
    pub when: Option<Vec<Piece>>,
    /// Its statements: INSERT, UPDATE, DELETE or SELECT.
    pub body: Vec<Vec<Piece>>,
}

#[derive(Clone, Debug)]
pub enum WindowOver {
    Named(String),
    Spec(Box<WindowSpec>),
}

#[derive(Clone, Debug)]
pub struct WindowSpec {
    /// `OVER (w ORDER BY ...)`: built on the named window w.
    pub base: Option<String>,
    pub partition: Vec<Expr>,
    pub order: Vec<OrderTerm>,
    pub frame: Option<Frame>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameUnit {
    Rows,
    Range,
    Groups,
}

#[derive(Clone, Debug)]
pub enum FrameBound {
    UnboundedPreceding,
    Preceding(Expr),
    CurrentRow,
    Following(Expr),
    UnboundedFollowing,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Exclude {
    NoOthers,
    CurrentRow,
    Group,
    Ties,
}

#[derive(Clone, Debug)]
pub struct Frame {
    pub unit: FrameUnit,
    pub start: FrameBound,
    pub end: FrameBound,
    pub exclude: Exclude,
}

/// One window of a window stage: its function, and the input's columns (by name) it reads.
#[derive(Clone, Debug)]
pub struct WinDef {
    pub func: String,
    pub distinct: bool,
    pub args: Vec<String>,
    pub partition: Vec<String>,
    pub order: Vec<(String, bool, Option<bool>)>,
    pub filter: Option<String>,
    pub frame: Option<Frame>,
}

#[derive(Clone, Debug)]
pub enum ResultCol {
    Star,
    TableStar(String),
    /// An expression, its alias, and its text as written (the column's name without an alias).
    Expr(Expr, Option<String>, String),
}

/// The table of a column named `schema.table.column`: the two names joined by a NUL, which no
/// name can hold (SQLite's names are C strings), so `"x.y".c` (a table named x.y) stays apart
/// from `x.y.c` (table y of database x). `split_qualified` takes it apart; `shown_qualified`
/// gives it as written, for messages.
pub fn schema_qualified(schema: &str, table: &str) -> String {
    format!("{schema}\0{table}")
}

/// The database and the table of a `schema.table` qualifier (None: a table's name alone).
pub fn split_qualified(q: &str) -> Option<(&str, &str)> {
    q.split_once('\0')
}

/// A qualifier as SQL wrote it: `schema.table` or the table's name.
pub fn shown_qualified(q: &str) -> String {
    q.replace('\0', ".")
}

#[derive(Clone, Debug)]
pub enum Source {
    /// `indexed`: INDEXED BY this index; an empty name for NOT INDEXED.
    /// `schema`: the database named before it (`aux` in `aux.t`; None: none named).
    Table { name: String, alias: Option<String>, indexed: Option<String>, schema: Option<String> },
    Sub { sel: Box<Select>, alias: Option<String> },
    /// A table-valued function: json_each(...), json_tree(...).
    Func { name: String, args: Vec<Expr>, alias: Option<String> },
    /// A window stage over a SELECT's rows (made by window::rewrite, never parsed).
    /// `helpers`: the stage's names for the input's first columns (the rest are the input's).
    Window { input: Box<Select>, defs: Vec<WinDef>, helpers: Vec<String> },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JoinKind {
    Inner,
    Left,
    Right,
    Full,
}

#[derive(Clone, Debug)]
pub struct Join {
    pub kind: JoinKind,
    pub natural: bool,
    pub src: Source,
    pub on: Option<Expr>,
    pub using: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct From {
    pub first: Source,
    pub joins: Vec<Join>,
}

#[derive(Clone, Debug)]
pub enum Core {
    Select { distinct: bool, cols: Vec<ResultCol>, from: Option<From>, filter: Option<Expr>, group: Vec<Expr>, having: Option<Expr> },
    Values(Vec<Vec<Expr>>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Compound {
    UnionAll,
    Union,
    Intersect,
    Except,
}

#[derive(Clone, Debug)]
pub struct OrderTerm {
    pub e: Expr,
    pub desc: bool,
    /// Some(true) for NULLS FIRST, Some(false) for NULLS LAST.
    pub nulls_first: Option<bool>,
}

#[derive(Clone, Debug)]
pub struct Cte {
    pub name: String,
    pub columns: Vec<String>,
    pub sel: Select,
    /// Written under WITH RECURSIVE (SQLite takes the keyword as optional: a CTE that reads
    /// itself is recursive either way).
    #[allow(dead_code)]
    pub recursive: bool,
}

#[derive(Clone, Debug)]
pub struct Select {
    pub with: Vec<Cte>,
    pub first: Core,
    pub rest: Vec<(Compound, Core)>,
    pub order: Vec<OrderTerm>,
    pub limit: Option<Expr>,
    pub offset: Option<Expr>,
}

/// What INSERT or UPDATE does when a constraint fails (`INSERT OR ...`). `Default`: no OR
/// clause (SQLite's OE_Default): each constraint's own ON CONFLICT clause, else ABORT.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Conflict {
    Default,
    Abort,
    Fail,
    Ignore,
    Replace,
    Rollback,
}

/// `ON CONFLICT [(columns)] DO NOTHING | DO UPDATE SET ... [WHERE ...]` (lang_upsert.html).
#[derive(Clone, Debug)]
pub struct Upsert {
    /// The UNIQUE or PRIMARY KEY columns it is for; empty: any.
    pub target: Vec<String>,
    /// Each target column's COLLATE, if written (it must be the index's).
    pub colls: Vec<Option<String>>,
    /// None: DO NOTHING.
    pub update: Option<(Vec<(String, Expr)>, Option<Expr>)>,
}

#[derive(Clone, Debug)]
pub enum InsertSource {
    Select(Select),
    Defaults,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DropKind {
    Table,
    Index,
    View,
    Trigger,
}

#[derive(Clone, Debug)]
pub enum Stmt {
    Select(Select),
    /// MySQL's SHOW TABLES.
    ShowTables,
    /// MySQL's SHOW COLUMNS FROM t, DESCRIBE t.
    ShowColumns(String),
    /// `returning`: the text after RETURNING (its expressions), worked out on each row changed.
    /// `with`: the WITH written before the statement (WITH ... INSERT): its names are seen by
    /// the statement's own expressions and queries, never by its triggers or the table changed.
    Insert { with: Vec<Cte>, conflict: Conflict, table: String, alias: Option<String>, columns: Vec<String>, source: InsertSource, upsert: Vec<Upsert>, returning: Option<String> },
    /// `from`: UPDATE ... FROM, the other tables joined to the one updated.
    Update { with: Vec<Cte>, conflict: Conflict, table: String, sets: Vec<(String, Expr)>, from: Option<From>, filter: Option<Expr>, returning: Option<String> },
    Delete { with: Vec<Cte>, table: String, filter: Option<Expr>, returning: Option<String> },
    /// `sql` is the statement as sqlite_schema keeps it: "CREATE TABLE name(...)".
    /// `temp`: CREATE TEMP TABLE (in the connection's temporary database).
    CreateTable { name: String, if_not_exists: bool, sql: String, temp: bool },
    CreateTableAs { name: String, if_not_exists: bool, select: Box<Select>, temp: bool },
    CreateIndex { name: String, table: String, unique: bool, if_not_exists: bool, sql: String },
    CreateView { name: String, if_not_exists: bool, sql: String, temp: bool },
    CreateTrigger { def: TriggerDef, if_not_exists: bool, sql: String, temp: bool },
    Drop { kind: DropKind, name: String, if_exists: bool },
    AddColumn { table: String, column: String },
    /// ANALYZE [schema.]name, ANALYZE schema, ANALYZE.
    Analyze { schema: Option<String>, name: Option<String> },
    RenameTable { table: String, to: String },
    /// `to_quoted`: the new name was written in quotes (it then goes in quotes everywhere).
    RenameColumn { table: String, from: String, to: String, to_quoted: bool },
    DropColumn { table: String, column: String },
    Begin,
    Commit,
    Rollback,
    /// SAVEPOINT name, RELEASE [SAVEPOINT] name, ROLLBACK [TRANSACTION] TO [SAVEPOINT] name.
    /// VACUUM [INTO 'file'].
    Vacuum(Option<String>),
    Savepoint(String),
    Release(String),
    RollbackTo(String),
    /// PRAGMA name, PRAGMA name = value, PRAGMA name(value). The name is in lower case.
    /// `PRAGMA schema.name`: `schema` None when no database is named.
    Pragma { schema: Option<String>, name: String, value: Option<String> },
    /// REINDEX [name]: an index, a table's indexes, or (a collation's name, or none) all.
    Reindex(Option<String>),
    /// ATTACH [DATABASE] file AS name [KEY key]: each an expression, a bare name read as its
    /// text (attach.c's resolveAttachExpr).
    Attach { file: Expr, name: Expr, key: Option<Expr> },
    /// DETACH [DATABASE] name.
    Detach(Expr),
    /// A statement this stage doesn't do, kept for a clear error.
    Other(String),
}

/// A CREATE TABLE as parse.y reads it, for the checks SQLite makes of a new table (the schema
/// module reads the stored text for itself).
#[derive(Clone, Debug)]
pub struct TableDef {
    pub name: String,
    pub columns: Vec<ColumnDef>,
    pub constraints: Vec<TableCons>,
    pub without_rowid: bool,
    pub strict: bool,
}

#[derive(Clone, Debug)]
pub struct ColumnDef {
    pub name: String,
    /// The declared type as written (None: none).
    pub type_name: Option<String>,
    pub cons: Vec<ColCons>,
}

#[derive(Clone, Debug)]
pub enum ColCons {
    /// `literal`: one of the forms that is a value by itself (a term, a signed number, a name).
    Default { expr: Expr, literal: bool },
    PrimaryKey { desc: bool, autoinc: bool },
    Unique,
    /// The expression and its text.
    Check(Expr, String),
    /// The parent as written, and its columns.
    References { parent: String, parent_cols: Vec<String> },
    Collate(String),
    /// The expression, its text, and VIRTUAL / STORED (or another word) as written.
    Generated { expr: Expr, text: String, kind: Option<String> },
}

/// A term of a table's PRIMARY KEY or UNIQUE: the expression, with its COLLATE.
#[derive(Clone, Debug)]
pub struct IndexedTerm {
    pub expr: Expr,
}

#[derive(Clone, Debug)]
pub enum TableCons {
    PrimaryKey { terms: Vec<IndexedTerm>, autoinc: bool },
    Unique { terms: Vec<IndexedTerm> },
    Check(Expr, String),
    ForeignKey { cols: Vec<String>, parent_cols: Vec<String> },
}

/// Every FROM source of a query, its subqueries' and CTEs' too, given to `f` (for the check that a
/// view or trigger of a file names objects of its own database only: SQLite's DbFixer).
pub fn each_source(sel: &Select, f: &mut dyn FnMut(&Source)) {
    for c in &sel.with {
        each_source(&c.sel, f);
    }
    core_sources(&sel.first, f);
    for (_, c) in &sel.rest {
        core_sources(c, f);
    }
    for o in &sel.order {
        expr_sources(&o.e, f);
    }
    for e in sel.limit.iter().chain(sel.offset.iter()) {
        expr_sources(e, f);
    }
}

fn core_sources(c: &Core, f: &mut dyn FnMut(&Source)) {
    match c {
        Core::Select { cols, from, filter, group, having, .. } => {
            for col in cols {
                if let ResultCol::Expr(e, ..) = col {
                    expr_sources(e, f);
                }
            }
            if let Some(from) = from {
                for s in std::iter::once(&from.first).chain(from.joins.iter().map(|j| &j.src)) {
                    source_sources(s, f);
                }
                for j in &from.joins {
                    if let Some(on) = &j.on {
                        expr_sources(on, f);
                    }
                }
            }
            for e in filter.iter().chain(group.iter()).chain(having.iter()) {
                expr_sources(e, f);
            }
        }
        Core::Values(rows) => {
            for e in rows.iter().flatten() {
                expr_sources(e, f);
            }
        }
    }
}

pub fn source_sources(s: &Source, f: &mut dyn FnMut(&Source)) {
    f(s);
    match s {
        Source::Sub { sel, .. } => each_source(sel, f),
        Source::Window { input, .. } => each_source(input, f),
        Source::Func { args, .. } => {
            for a in args {
                expr_sources(a, f);
            }
        }
        Source::Table { .. } => {}
    }
}

/// The queries inside an expression (IN (SELECT ...), EXISTS, scalar subqueries).
pub fn expr_sources(e: &Expr, f: &mut dyn FnMut(&Source)) {
    let mut go = |x: &Expr| expr_sources(x, f);
    match e {
        Expr::Lit(_) | Expr::Param(_) | Expr::Col { .. } => {}
        Expr::Unary(_, a) | Expr::Cast(a, _) | Expr::Collate(a, _) => go(a),
        Expr::Bin(_, a, b) | Expr::Is { l: a, r: b, .. } => {
            go(a);
            go(b);
        }
        Expr::Between { e, lo, hi, .. } => {
            go(e);
            go(lo);
            go(hi);
        }
        Expr::InList { e, list, .. } => {
            go(e);
            list.iter().for_each(go);
        }
        Expr::InSelect { e, sel, .. } => {
            go(e);
            each_source(sel, f);
        }
        Expr::Like { e, pat, esc, .. } => {
            go(e);
            go(pat);
            if let Some(x) = esc {
                go(x);
            }
        }
        Expr::Case { base, whens, otherwise } => {
            if let Some(b) = base {
                go(b);
            }
            for (a, b) in whens {
                go(a);
                go(b);
            }
            if let Some(o) = otherwise {
                go(o);
            }
        }
        Expr::Func { args, order, filter, .. } => {
            args.iter().for_each(&mut go);
            for o in order {
                go(&o.e);
            }
            if let Some(x) = filter {
                go(x);
            }
        }
        Expr::Exists(s) | Expr::Subquery(s) => each_source(s, f),
        Expr::Row(list) => list.iter().for_each(go),
        Expr::Window { func, filter, over } => {
            go(func);
            if let Some(x) = filter {
                go(x);
            }
            if let WindowOver::Spec(s) = over {
                s.partition.iter().for_each(&mut go);
                for o in &s.order {
                    go(&o.e);
                }
            }
        }
        Expr::Raise(_, m) => {
            if let Some(m) = m {
                go(m);
            }
        }
    }
}
