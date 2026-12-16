//! Statements that change the database (stage 3): CREATE and DROP of tables, indexes and views,
//! ALTER TABLE ADD COLUMN, INSERT, UPDATE, DELETE, and BEGIN / COMMIT / ROLLBACK.
//!
//! Each statement runs inside the pager's write transaction. Outside BEGIN ... COMMIT it commits
//! when it ends; a statement that fails leaves no trace (inside BEGIN, the transaction goes back to
//! where it was before that statement).

use std::cell::RefCell;
use std::cmp::Ordering;
use std::rc::Rc;

use super::ast::*;
use super::convert::{apply_affinity, compare, truth, Coll};
use super::lexer::{tokenize, K};
use super::parser::parse_all;
use crate::database::{assemble, Database, QueryResult};
use crate::error::{Error, Result};
use crate::file::btree::Scan;
use crate::file::header::TextEncoding;
use crate::file::record;
use crate::file::write::{alloc, AppendHint, IxHint, Tree};
use crate::schema::{self, Affinity, Table};
use crate::value::Value;

mod analyze;
pub(crate) use analyze::{log_est, TblHash};

/// PRAGMA optimize: its rows (only with the 0x01 mask: the ANALYZE statements it would run).
pub(crate) fn optimize_pragma(db: &Database, arg: Option<&str>) -> Result<QueryResult> {
    let rows = W::new(db).optimize(arg)?;
    Ok(QueryResult { columns: vec!["optimize".into()], rows: rows.into_iter().map(|s| vec![Value::Text(s)]).collect() })
}

/// How a constraint is resolved: the statement's OR clause, else the constraint's own ON
/// CONFLICT clause, else ABORT (insert.c, OE_Default).
fn mode(stmt: Conflict, own: Option<Conflict>) -> Conflict {
    if stmt != Conflict::Default {
        stmt
    } else {
        own.unwrap_or(Conflict::Abort)
    }
}

/// A constraint failed under `mode`: FAIL and ROLLBACK end the statement as their names say
/// (the error carries which, as RAISE's does).
fn constraint_failed(mode: Conflict, msg: String) -> Error {
    match mode {
        Conflict::Fail => Error::Sql(format!("{}{msg}", super::trigger::FAIL)),
        Conflict::Rollback => Error::Sql(format!("{}{msg}", super::trigger::ROLLBACK)),
        _ => Error::Sql(msg),
    }
}

/// What the uniqueness checks of a row decided.
enum Res {
    /// Write the row.
    Write,
    /// Leave it out (IGNORE, DO NOTHING).
    Skip,
    /// An ON CONFLICT DO UPDATE ran instead (whether it changed the row).
    Done(bool),
}

/// What an ON CONFLICT clause's target is: none (any constraint), the rowid, or one of the
/// table's indexes (by its place in `Info::ixs`); and whether an earlier clause has it already.
#[derive(Clone, Copy, PartialEq, Eq)]
enum UpT {
    Any,
    Rowid,
    Ix(usize, bool),
}

/// 1st, 2nd, 3rd, 4th ... (SQLite's %r).
fn ordinal(n: usize) -> String {
    let suffix = match (n % 10, n % 100) {
        (_, 11..=13) => "th",
        (1, _) => "st",
        (2, _) => "nd",
        (3, _) => "rd",
        _ => "th",
    };
    format!("{n}{suffix}")
}

fn sql_err(s: impl Into<String>) -> Error {
    Error::Sql(s.into())
}

/// The statements of `sql`, parsed once and kept by their text.
pub(super) fn parsed(db: &Database, sql: &str) -> Result<std::rc::Rc<Vec<Stmt>>> {
    let cached = db.parsed.borrow().get(sql).cloned();
    Ok(match cached {
        Some(s) => s,
        None => {
            let s = std::rc::Rc::new(parse_all(sql)?);
            let mut p = db.parsed.borrow_mut();
            if p.len() >= 256 {
                p.clear();
            }
            p.insert(sql.to_string(), s.clone());
            s
        }
    })
}

pub(crate) fn execute(db: &Database, sql: &str, params: &[Value]) -> Result<usize> {
    // Foreign keys on (the server turns them on) still take the fast plans, for a table no key
    // touches: the plans check that themselves (`KeptDml::fk_free`, `compile_dml`).
    let fast_ok = !db.restricted() && !db.audit_active() && db.in_trigger.get() == 0;
    // An INSERT of written-out values whose shape was seen before: its values taken from the
    // text, no parsing, the shape's kept plan run with them.
    let mut learn = None;
    if fast_ok && params.is_empty() {
        if let Some((masked, vals)) = mask_values(sql) {
            let known = db.literal_shapes.borrow().get(&masked).cloned();
            match known {
                Some(Some(key)) => {
                    if let Some(res) = try_run_cached_dml(db, &key, &vals) {
                        return res;
                    }
                }
                Some(None) => {}
                None => learn = Some((masked, vals)),
            }
        }
    }
    if fast_ok {
        if let Some(res) = try_run_cached_dml(db, sql, params) {
            return res;
        }
    }
    let stmts = parsed(db, sql)?;
    if stmts.len() == 1 && !db.restricted() && !db.audit_active() && !db.fk_on.get() && db.in_trigger.get() == 0 {
        let lit = literal_insert(&stmts[0], params);
        if let Some((masked, scanned)) = learn.take() {
            // The text's masked shape is learned once, from what the parser made of it: only when
            // the values taken from the text are exactly the statement's values does the mask
            // stand for the statement.
            let shape = lit.as_ref().filter(|(_, _, vals)| same_values(vals, &scanned)).map(|(key, _, _)| key.clone());
            let mut m = db.literal_shapes.borrow_mut();
            if m.len() >= 1024 {
                m.clear();
            }
            m.insert(masked, shape);
        }
        match lit {
            // An INSERT of written-out values: its plan kept by the statement's shape.
            Some((key, shaped, vals)) => {
                if let Some(res) = try_run_cached_dml(db, &key, &vals) {
                    return res;
                }
                if let Some(res) = try_compile_and_run_dml(db, &key, &shaped, &vals) {
                    return res;
                }
            }
            None => {
                if let Some(res) = try_compile_and_run_dml(db, sql, &stmts[0], params) {
                    return res;
                }
            }
        }
    }
    let mut changed = 0;
    for (i, st) in stmts.iter().enumerate() {
        // Each statement of a batch has its own 'now' (the first's was cleared by the caller).
        if i > 0 && db.api_depth.get() == 1 && db.in_trigger.get() == 0 {
            super::datetime::new_statement();
        }
        changed = run_one(db, st, params, sql)?;
    }
    Ok(changed)
}

/// The table a change statement writes to, if it names one.
fn target(st: &Stmt) -> Option<&str> {
    match st {
        Stmt::Insert { table, .. } | Stmt::Update { table, .. } | Stmt::Delete { table, .. } | Stmt::AddColumn { table, .. } | Stmt::RenameTable { table, .. } | Stmt::RenameColumn { table, .. } | Stmt::DropColumn { table, .. } => Some(table),
        Stmt::Drop { kind: DropKind::Table, name, .. } => Some(name),
        _ => None,
    }
}

/// Safe mode and the audit log's own rules, before a statement runs (docs/blueprint.md, "AI
/// agents and private data").
fn guard(db: &Database, st: &Stmt) -> Result<()> {
    // An AI's or a guest's connection reads, and nothing else (its transactions and savepoints
    // are harmless: they hold no change).
    if db.restricted() && !matches!(st, Stmt::Select(_) | Stmt::ShowTables | Stmt::ShowColumns(_) | Stmt::Pragma { .. } | Stmt::Begin | Stmt::Commit | Stmt::Rollback | Stmt::Savepoint(_) | Stmt::Release(_) | Stmt::RollbackTo(_)) {
        return Err(sql_err("this connection only reads: the statement is refused"));
    }
    if db.audit_active() && target(st).is_some_and(|t| t.eq_ignore_ascii_case(AUDIT_TABLE)) {
        return Err(sql_err(format!("{AUDIT_TABLE} is written only by phai-sql itself, one line per change")));
    }
    if !db.safe_mode() {
        return Ok(());
    }
    match st {
        Stmt::Update { filter: None, from: None, table, .. } => Err(sql_err(format!("safe mode: an UPDATE of {table} without WHERE is refused (it would change every row)"))),
        Stmt::Delete { filter: None, table, .. } => Err(sql_err(format!("safe mode: a DELETE from {table} without WHERE is refused (it would delete every row)"))),
        Stmt::Drop { .. } | Stmt::AddColumn { .. } | Stmt::RenameTable { .. } | Stmt::RenameColumn { .. } | Stmt::DropColumn { .. } | Stmt::Vacuum(_) => {
            if db.take_confirmation() {
                Ok(())
            } else {
                let what = match st {
                    Stmt::Drop { .. } => "DROP",
                    Stmt::Vacuum(_) => "VACUUM",
                    _ => "ALTER TABLE",
                };
                Err(sql_err(format!("safe mode: {what} needs the person's confirmation first (PRAGMA phai_confirm = '<the token their program shows>')")))
            }
        }
        _ => Ok(()),
    }
}

pub(crate) const AUDIT_TABLE: &str = "_phai_audit";

/// An ATTACH or DETACH argument worked out, as SQLite's sqlite3_value_text gives it to attachFunc:
/// NULL is '', a number its text.
fn attach_arg(db: &Database, e: &Expr, params: &[Value]) -> Result<String> {
    let sel = Select { with: Vec::new(), first: Core::Select { distinct: false, cols: vec![ResultCol::Expr(e.clone(), None, String::new())], from: None, filter: None, group: Vec::new(), having: None }, rest: Vec::new(), order: Vec::new(), limit: None, offset: None };
    let plan = super::exec::compile_select(db, &sel)?;
    let mut v = Value::Null;
    super::exec::run_plan(db, &plan, params, &mut |row| {
        v = row[0].clone();
        false
    })?;
    Ok(match v {
        Value::Null => String::new(),
        Value::Text(s) => s,
        Value::Blob(b) => String::from_utf8_lossy(&b).into_owned(),
        v => super::convert::to_text(&v).unwrap_or_default(),
    })
}

/// The database a change statement writes to, as `Table::db` numbers them: a TEMP CREATE (or a
/// trigger on a TEMP table) the temporary one, otherwise the database of the table it names (or
/// of the index, view or trigger a DROP names), else main.
pub(super) fn target_slot(db: &Database, st: &Stmt) -> u8 {
    if let Some(k) = qualifier_slot(db, st) {
        return k;
    }
    let of_table = |name: &str| match split_qualified(name) {
        Some((sc, _)) => db.slot_named(sc).unwrap_or(0),
        None => db.table_rc(name).map_or(0, |t| t.db),
    };
    // The first database, in the order names are looked up, whose schema has an index, view or
    // trigger of this name.
    let of_other = |name: &str| {
        let has = |s: &crate::database::Schema| s.indexes.iter().any(|i| i.name.eq_ignore_ascii_case(name)) || s.views.iter().any(|v| v.name.eq_ignore_ascii_case(name)) || s.triggers.iter().any(|(n, _, _)| n.eq_ignore_ascii_case(name));
        if db.temp().is_some_and(|t| has(&t.schema())) {
            return 1;
        }
        if has(&db.schema()) {
            return 0;
        }
        db.attached_dbs().iter().position(|a| has(&a.schema())).map_or(0, |i| i as u8 + 2)
    };
    match st {
        // A view written to (its INSTEAD OF triggers): the database it is in.
        Stmt::Insert { table, .. } | Stmt::Update { table, .. } | Stmt::Delete { table, .. } if db.table_rc(table).is_none() => of_other(table),
        Stmt::Insert { table, .. } | Stmt::Update { table, .. } | Stmt::Delete { table, .. } | Stmt::CreateIndex { table, .. } | Stmt::AddColumn { table, .. } | Stmt::RenameTable { table, .. } | Stmt::RenameColumn { table, .. } | Stmt::DropColumn { table, .. } => of_table(table),
        Stmt::CreateTable { temp: true, .. } | Stmt::CreateTableAs { temp: true, .. } | Stmt::CreateView { temp: true, .. } | Stmt::CreateTrigger { temp: true, .. } => 1,
        // A trigger on a TEMP table is TEMP too.
        Stmt::CreateTrigger { def, .. } if of_table(&def.table) == 1 => 1,
        Stmt::Drop { kind: DropKind::Table, name, .. } => of_table(name),
        Stmt::Drop { name, .. } => of_other(name),
        // A table of that name first, then an index (sqlite3Reindex).
        Stmt::Reindex(Some(n)) if db.table_rc(n).is_some() => of_table(n),
        Stmt::Reindex(Some(n)) => of_other(n),
        _ => 0,
    }
}

/// The name a change statement is qualified by (`aux.t`), as the parser joins it: the object it
/// creates, drops or changes.
fn qualified_name(st: &Stmt) -> Option<&str> {
    let n = match st {
        Stmt::Insert { table, .. } | Stmt::Update { table, .. } | Stmt::Delete { table, .. } | Stmt::AddColumn { table, .. } | Stmt::RenameTable { table, .. } | Stmt::RenameColumn { table, .. } | Stmt::DropColumn { table, .. } => table,
        Stmt::CreateTable { name, .. } | Stmt::CreateTableAs { name, .. } | Stmt::CreateView { name, .. } | Stmt::CreateIndex { name, .. } | Stmt::Drop { name, .. } => name,
        Stmt::CreateTrigger { def, .. } => &def.name,
        Stmt::Reindex(Some(name)) => name,
        _ => return None,
    };
    split_qualified(n).map(|_| n.as_str())
}

/// The attached database a statement's qualifier names (`aux.t`: aux's slot).
fn qualifier_slot(db: &Database, st: &Stmt) -> Option<u8> {
    let (schema, _) = split_qualified(qualified_name(st)?)?;
    db.slot_named(schema)
}

/// `main.t` and `temp.t` in a change, as the parser keeps them: the bare name when it finds the
/// same table (a TEMP one first, as SQLite looks), so the statement runs as before and may take
/// the kept plans; kept qualified only when it means another (`main.t` with a TEMP `t` beside
/// it, `temp.t` with none), for the writer to look in that database alone.
pub(super) fn resolve_qualified<'s>(db: &Database, st: &'s Stmt) -> std::borrow::Cow<'s, Stmt> {
    use std::borrow::Cow;
    let Some((schema, n)) = qualified_name(st).and_then(split_qualified) else { return Cow::Borrowed(st) };
    let k = match db.slot_named(schema) {
        Some(k @ 0..=1) => k,
        _ => return Cow::Borrowed(st),
    };
    let in_temp = db.temp().is_some_and(|t| {
        let s = t.schema();
        match st {
            Stmt::Drop { kind: DropKind::Index, .. } => s.indexes.iter().any(|i| i.name.eq_ignore_ascii_case(n)),
            Stmt::Drop { kind: DropKind::View, .. } => s.views.iter().any(|v| v.name.eq_ignore_ascii_case(n)),
            Stmt::Drop { kind: DropKind::Trigger, .. } => s.triggers.iter().any(|t| t.0.eq_ignore_ascii_case(n)),
            _ => s.tables.iter().any(|t| t.name.eq_ignore_ascii_case(n)),
        }
    });
    // main.x with no TEMP x, temp.x with one: the bare name finds it.
    if (k == 0) != in_temp {
        Cow::Owned(unqualified(st))
    } else {
        Cow::Borrowed(st)
    }
}

/// `st` with its qualifier taken off (`aux.t` → `t`, and the table of `CREATE INDEX aux.i ON t`
/// is aux's): the writer, set to the attached database, looks names up there.
fn unqualified(st: &Stmt) -> Stmt {
    let bare = |n: &mut String| {
        if let Some((_, b)) = split_qualified(n) {
            *n = b.to_string();
        }
    };
    let mut st = st.clone();
    match &mut st {
        Stmt::Insert { table, .. } | Stmt::Update { table, .. } | Stmt::Delete { table, .. } | Stmt::AddColumn { table, .. } | Stmt::RenameTable { table, .. } | Stmt::RenameColumn { table, .. } | Stmt::DropColumn { table, .. } => bare(table),
        Stmt::CreateIndex { name, table, .. } => {
            bare(name);
            bare(table);
        }
        Stmt::CreateTable { name, .. } | Stmt::CreateTableAs { name, .. } | Stmt::CreateView { name, .. } | Stmt::Drop { name, .. } => bare(name),
        Stmt::CreateTrigger { def, .. } => bare(&mut def.name),
        Stmt::Reindex(Some(name)) => bare(name),
        _ => {}
    }
    st
}

/// A statement whose object is named with a database other than main or temp (`x.t`): an
/// attached database's is refused clearly (the next phase of docs/attach.md); one that names no
/// database gets SQLite's error. Ok(false): nothing to do (DROP ... IF EXISTS of nothing).
fn qualified_target(db: &Database, st: &Stmt) -> Result<bool> {
    enum What {
        Create,
        Table,
        Drop(DropKind, bool),
    }
    let (name, what) = match st {
        Stmt::Insert { table, .. } | Stmt::Update { table, .. } | Stmt::Delete { table, .. } | Stmt::AddColumn { table, .. } | Stmt::RenameTable { table, .. } | Stmt::RenameColumn { table, .. } | Stmt::DropColumn { table, .. } => (table, What::Table),
        Stmt::CreateTable { name, .. } | Stmt::CreateTableAs { name, .. } | Stmt::CreateView { name, .. } | Stmt::CreateIndex { name, .. } => (name, What::Create),
        Stmt::CreateTrigger { def, .. } => (&def.name, What::Create),
        Stmt::Reindex(Some(name)) => (name, What::Create),
        Stmt::Drop { kind, name, if_exists } => (name, What::Drop(*kind, *if_exists)),
        _ => return Ok(true),
    };
    let Some((schema, n)) = split_qualified(name) else { return Ok(true) };
    if let Some(k) = db.slot_named(schema) {
        // SQLite's words for an object the database doesn't have (TEMP's, when none is made:
        // empty).
        let s = match k {
            1 => db.temp().map(|t| t.schema()).unwrap_or_default(),
            _ => db.schema_of(k).ok_or_else(|| sql_err(format!("unknown database {schema}")))?,
        };
        let has = |kind: DropKind| match kind {
            DropKind::Table => s.tables.iter().any(|t| t.name.eq_ignore_ascii_case(n)),
            DropKind::Index => s.indexes.iter().any(|i| i.name.eq_ignore_ascii_case(n)),
            DropKind::View => s.views.iter().any(|v| v.name.eq_ignore_ascii_case(n)),
            DropKind::Trigger => s.triggers.iter().any(|t| t.0.eq_ignore_ascii_case(n)),
        };
        return match what {
            What::Create => Ok(true),
            What::Table if has(DropKind::Table) || has(DropKind::View) => Ok(true),
            What::Table => Err(sql_err(format!("no such table: {schema}.{n}"))),
            What::Drop(kind, _) if has(kind) => Ok(true),
            What::Drop(_, true) => Ok(false),
            What::Drop(kind, false) => Err(sql_err(format!("no such {}: {schema}.{n}", drop_word(kind)))),
        };
    }
    Err(sql_err(match what {
        What::Create => format!("unknown database {schema}"),
        What::Table => format!("no such table: {schema}.{n}"),
        What::Drop(_, true) => return Ok(false),
        What::Drop(kind, false) => format!("no such {}: {schema}.{n}", drop_word(kind)),
    }))
}

/// A change to an attached database: the next phase of docs/attach.md.
fn drop_word(kind: DropKind) -> &'static str {
    match kind {
        DropKind::Table => "table",
        DropKind::Index => "index",
        DropKind::View => "view",
        DropKind::Trigger => "trigger",
    }
}

fn attached_write(what: &str) -> Error {
    Error::Unsupported(format!("changing {what} in an attached database (a later stage: docs/attach.md)"))
}

/// A change a statement would make in an attached database, refused before anything is done.
///
/// Phase 2 changes an attached file's tables and indexes. Its views and triggers (made, or a
/// table with triggers changed), foreign keys while they are enforced, and a TEMP trigger on
/// one of its tables are later stages: refused here, before anything is written.
fn no_attached_change(db: &Database, st: &Stmt) -> Result<()> {
    if !db.has_attached() {
        return Ok(());
    }
    if let Stmt::CreateTrigger { def, temp, .. } = st {
        // A TEMP trigger on an attached file's table: SQLite keeps which database its table is
        // in, which the TEMP schema's row here doesn't say yet.
        let on_attached = split_qualified(&def.table).is_some_and(|(s, _)| db.slot_named(s).is_some_and(|k| k >= 2));
        if *temp && on_attached {
            return Err(attached_write(&format!("a TEMP trigger on {}", shown_qualified(&def.table))));
        }
        return Ok(());
    }

    let k = target_slot(db, st);
    if k < 2 || !matches!(st, Stmt::Insert { .. } | Stmt::Update { .. } | Stmt::Delete { .. } | Stmt::CreateTable { .. } | Stmt::CreateTableAs { .. } | Stmt::Drop { .. } | Stmt::AddColumn { .. } | Stmt::RenameTable { .. } | Stmt::RenameColumn { .. } | Stmt::DropColumn { .. }) {
        return Ok(());
    }
    let Some(s) = db.schema_of(k) else { return Ok(()) };
    let bare = qualified_name(st).and_then(split_qualified).map(|(_, n)| n.to_string()).or_else(|| target(st).map(str::to_string)).unwrap_or_default();
    if db.fk_on.get() {
        let t = s.tables.iter().find(|t| t.name.eq_ignore_ascii_case(&bare));
        let child = t.is_some_and(|t| !t.foreign_keys.is_empty());
        let parent = s.tables.iter().any(|c| c.foreign_keys.iter().any(|fk| fk.parent.eq_ignore_ascii_case(&bare)));
        let made = matches!(st, Stmt::CreateTable { sql, .. } if has_word(sql, "REFERENCES"));
        if child || parent || made {
            return Err(attached_write(&format!("table {bare}, with foreign keys enforced,")));
        }
    }
    Ok(())
}

/// The audit log's line for a change, in the same transaction as the change: a rolled-back
/// change leaves none.
fn audit(db: &Database, w: &W, sql: &str, rows: usize) -> Result<()> {
    let Some(user) = db.audit_user() else { return Ok(()) };
    if db.cached_table(AUDIT_TABLE).is_none() {
        let create = parsed(db, &format!("CREATE TABLE IF NOT EXISTS {AUDIT_TABLE}(id INTEGER PRIMARY KEY, at TEXT NOT NULL, user TEXT, statement TEXT NOT NULL, rows INTEGER NOT NULL)"))?;
        w.change(&create[0], &[])?;
    }
    let ins = parsed(db, &format!("INSERT INTO {AUDIT_TABLE}(at, user, statement, rows) VALUES (strftime('%Y-%m-%d %H:%M:%f', 'now'), ?1, ?2, ?3)"))?;
    w.change(&ins[0], &[Value::Text(user), Value::Text(sql.to_string()), Value::Integer(rows as i64)])?;
    Ok(())
}

/// `COLLATE THAI` stored in a table or an index: refused. SQLite has no THAI collation, so it
/// could neither check such a file (integrity_check) nor write to it; THAI is for queries.
fn no_thai_in_schema(st: &Stmt) -> Result<()> {
    let text = match st {
        Stmt::CreateTable { sql, .. } | Stmt::CreateIndex { sql, .. } => sql.as_str(),
        Stmt::AddColumn { column, .. } => column.as_str(),
        _ => return Ok(()),
    };
    let toks = tokenize(text).unwrap_or_default();
    let thai = toks.windows(2).any(|w| w[0].k == K::Word && w[0].text.eq_ignore_ascii_case("COLLATE") && matches!(w[1].k, K::Word | K::Quoted) && w[1].text.eq_ignore_ascii_case("THAI"));
    if thai {
        return Err(Error::Unsupported("COLLATE THAI in a table or index: SQLite has no THAI collation, so it couldn't check or write the file; use it in queries (ORDER BY name COLLATE THAI)".into()));
    }
    Ok(())
}

fn run_one(db: &Database, st: &Stmt, params: &[Value], sql: &str) -> Result<usize> {
    let st = &*resolve_qualified(db, st);
    if !qualified_target(db, st)? {
        return Ok(0);
    }
    guard(db, st)?;
    no_attached_change(db, st)?;
    no_thai_in_schema(st)?;
    match st {
        Stmt::Select(_) | Stmt::ShowTables | Stmt::ShowColumns(_) => {
            let _read = db.begin_read()?;
            super::exec::run_stmt(db, st.clone(), params, &mut |_| true)?;
            Ok(0)
        }
        Stmt::Begin => {
            if db.in_explicit() {
                return Err(sql_err("cannot start a transaction within a transaction"));
            }
            db.check_writable()?;
            db.set_explicit(true);
            Ok(0)
        }
        Stmt::Commit => {
            if !db.in_explicit() {
                return Err(sql_err("cannot commit - no transaction is active"));
            }
            commit_explicit(db)?;
            Ok(0)
        }
        Stmt::Vacuum(into) => {
            db.check_writable()?;
            db.vacuum(into.as_deref())?;
            Ok(0)
        }
        Stmt::Savepoint(name) => {
            db.check_writable()?;
            // Outside a transaction, a SAVEPOINT starts one (as BEGIN DEFERRED would).
            if !db.in_explicit() {
                db.set_explicit(true);
                db.savepoint_began.set(true);
            }
            let attached = db.attached_dbs().into_iter().map(|a| {
                let s = a.pager().snapshot();
                (a, s)
            });
            db.savepoints.borrow_mut().push((name.clone(), db.pager().snapshot(), db.temp().map(|t| t.pager().snapshot()), db.fk_deferred.get(), attached.collect()));
            Ok(0)
        }
        Stmt::Release(name) => {
            let at = find_savepoint(db, name)?;
            if at == 0 && db.savepoint_began.get() {
                // The outermost savepoint of a transaction it began: releasing it commits.
                commit_explicit(db)?;
            } else {
                db.savepoints.borrow_mut().truncate(at);
            }
            Ok(0)
        }
        Stmt::RollbackTo(name) => {
            let at = find_savepoint(db, name)?;
            // Back to the savepoint, which stays (with any older ones): the transaction goes on.
            let mut sps = db.savepoints.borrow_mut();
            sps.truncate(at + 1);
            let (_, snap, tsnap, fk, att) = &sps[at];
            db.pager().restore(snap)?;
            if let (Some(t), Some(ts)) = (db.temp(), tsnap) {
                t.pager().restore(ts)?;
                t.reload_schema()?;
            }
            // Each attached file back as it was then (one attached since has nothing to undo).
            for (a, s) in att {
                a.pager().restore(s)?;
                a.reload_schema()?;
            }
            db.fk_deferred.set(*fk);
            drop(sps);
            db.reload_schema()?;
            Ok(0)
        }
        Stmt::Rollback => {
            if !db.in_explicit() {
                return Err(sql_err("cannot rollback - no transaction is active"));
            }
            db.set_explicit(false);
            db.rollback()?;
            Ok(0)
        }
        Stmt::Pragma { schema, name, value } => {
            db.pragma_in(schema.as_deref(), name, value.as_deref())?;
            Ok(0)
        }
        Stmt::Attach { file, name, key } => {
            if key.is_some() {
                return Err(Error::Unsupported("ATTACH ... KEY (an encrypted file: a later stage, docs/attach.md)".into()));
            }
            let file = attach_arg(db, file, params)?;
            let name = attach_arg(db, name, params)?;
            db.attach(&file, &name)?;
            Ok(0)
        }
        Stmt::Detach(name) => {
            let name = attach_arg(db, name, params)?;
            db.detach(&name)?;
            Ok(0)
        }
        Stmt::Other(w) => Err(Error::Unsupported(format!("{w} (a later stage)"))),
        change => {
            db.check_writable()?;
            if let Err(e) = db.begin_write_in(target_slot(db, change)) {
                db.unlock_if_idle();
                return Err(e);
            }
            let w = W::new(db);
            // A one-row INSERT checks every constraint before it writes anything, so if it fails it
            // has changed nothing and needs no record for undoing it - unless AUTOINCREMENT moved
            // the sequence first. Anything else keeps one, and so does every statement while
            // foreign keys are on (they are checked when the statement ends).
            // Outside BEGIN ... COMMIT the statement is the transaction, and a failure rolls all of
            // it back: no record is needed (and a big statement doesn't copy pages for one).
            let undoable = db.fk_on.get() || db.audit_active() || !w.single_row_insert(change, params);
            if undoable && db.in_explicit() {
                db.begin_statement();
            }
            db.fk_statement.set(0);
            let deferred_before = db.fk_deferred.get();
            let r = w.change(change, params).and_then(|n| super::fkey::statement_end(db).map(|()| n)).and_then(|n| audit(db, &w, sql, n).map(|()| n));
            // RAISE(ROLLBACK | FAIL, msg) from a trigger: as OR ROLLBACK / OR FAIL would end it.
            let (r, raised) = match r {
                Err(Error::Sql(m)) if m.starts_with(super::trigger::ROLLBACK) => (Err(Error::Sql(m[super::trigger::ROLLBACK.len()..].to_string())), Some(Conflict::Rollback)),
                Err(Error::Sql(m)) if m.starts_with(super::trigger::FAIL) => (Err(Error::Sql(m[super::trigger::FAIL.len()..].to_string())), Some(Conflict::Fail)),
                r => (r, None),
            };
            // OR FAIL / OR ROLLBACK, for a UNIQUE, NOT NULL or CHECK constraint (lang_conflict.html):
            // FAIL keeps what the statement did before the row that failed (committed, outside a
            // transaction); ROLLBACK undoes the whole transaction.
            if let Err(Error::Sql(m)) = &r {
                let constraint = raised.is_some() || ["UNIQUE constraint failed", "NOT NULL constraint failed", "CHECK constraint failed"].iter().any(|c| m.starts_with(c));
                match raised.or(conflict_of(change)) {
                    Some(Conflict::Fail) if constraint => {
                        // The rows done before the one that failed stay, and count.
                        if matches!(change, Stmt::Insert { .. } | Stmt::Update { .. } | Stmt::Delete { .. }) {
                            count_changes(db, Some(w.progress.get()));
                        }
                        db.end_statement();
                        if !db.in_explicit() {
                            if let Err(e) = db.commit() {
                                let _ = db.rollback();
                                return Err(e);
                            }
                        }
                        return r;
                    }
                    Some(Conflict::Rollback) if constraint => {
                        if matches!(change, Stmt::Insert { .. } | Stmt::Update { .. } | Stmt::Delete { .. }) {
                            count_changes(db, None);
                        }
                        db.set_explicit(false);
                        db.rollback()?;
                        return r;
                    }
                    _ => {}
                }
            }
            if r.is_err() {
                // The statement's own deferred violations go with it.
                db.fk_deferred.set(deferred_before);
            }
            if matches!(change, Stmt::Insert { .. } | Stmt::Update { .. } | Stmt::Delete { .. }) {
                count_changes(db, r.as_ref().ok().copied());
            }
            match r {
                Ok(n) => {
                    db.end_statement();
                    *db.returned.borrow_mut() = w.ret.borrow_mut().take().map(|r| QueryResult { columns: r.columns, rows: r.rows });
                    if !db.in_explicit() {
                        if let Err(e) = db.commit() {
                            let _ = db.rollback();
                            return Err(e);
                        }
                    }
                    Ok(n)
                }
                Err(e) => {
                    if db.in_explicit() && undoable {
                        db.undo_statement()?;
                        db.reload_schema()?;
                    } else if db.in_explicit() && matches!(e, Error::Sql(_)) {
                        // A constraint failed before anything was written.
                    } else if db.in_explicit() {
                        // Something else failed mid-write: the whole transaction goes.
                        db.set_explicit(false);
                        db.rollback()?;
                    } else {
                        db.rollback()?;
                    }
                    Err(e)
                }
            }
        }
    }
}

/// The conflict mode an INSERT or UPDATE was given (OR ...).
fn conflict_of(st: &Stmt) -> Option<Conflict> {
    match st {
        Stmt::Insert { conflict, .. } | Stmt::Update { conflict, .. } => Some(*conflict),
        _ => None,
    }
}

/// A row's generated columns (only the VIRTUAL ones: `only_virtual`) worked out from its other
/// values, each pass letting one read another, with their columns' affinity, as SQLite gives
/// them.
pub(crate) fn generated_values(db: &Database, t: &Table, vals: &mut [Value], only_virtual: bool) -> Result<()> {
    let gens: Vec<(usize, &str)> = t
        .columns
        .iter()
        .enumerate()
        .filter(|(_, c)| c.generated.is_some() && (!only_virtual || c.generated == Some(schema::Generated::Virtual)))
        .filter_map(|(i, c)| c.generated_expr.as_deref().map(|e| (i, e)))
        .collect();
    if gens.is_empty() {
        return Ok(());
    }
    let cols: Vec<String> = t.columns.iter().map(|c| quote(&c.name)).collect();
    let inner: Vec<String> = cols.iter().enumerate().map(|(i, c)| format!("?{} AS {c}", i + 1)).collect();
    let list: Vec<String> = gens.iter().map(|(_, e)| format!("({e})")).collect();
    let sql = format!("SELECT {} FROM (SELECT {}) AS {}", list.join(", "), inner.join(", "), quote(&t.name));
    let stmts = parsed(db, &sql)?;
    let Some(Stmt::Select(sel)) = stmts.first() else { return Err(sql_err("a generated column")) };
    for _ in 0..gens.len() {
        let row = super::exec::select_rows(db, sel, vals)?.pop().unwrap_or_default();
        for (k, &(i, _)) in gens.iter().enumerate() {
            vals[i] = apply_affinity(row.get(k).cloned().unwrap_or(Value::Null), t.columns[i].affinity);
        }
    }
    Ok(())
}

/// COMMIT of the transaction BEGIN (or a SAVEPOINT) started. A deferred foreign key still
/// violated, or another program holding the file (BUSY), writes nothing and leaves the
/// transaction open; any other failure rolls it back.
fn commit_explicit(db: &Database) -> Result<()> {
    super::fkey::commit_check(db)?;
    db.set_explicit(false);
    if let Err(e) = db.commit() {
        if matches!(e, Error::Busy(_)) {
            db.set_explicit(true);
            return Err(e);
        }
        let _ = db.rollback();
        return Err(e);
    }
    db.end_savepoints();
    Ok(())
}

/// The newest savepoint of that name (names compared as SQLite does, ignoring case).
fn find_savepoint(db: &Database, name: &str) -> Result<usize> {
    db.savepoints.borrow().iter().rposition(|(n, ..)| n.eq_ignore_ascii_case(name)).ok_or_else(|| sql_err(format!("no such savepoint: {name}")))
}

/// A CHECK expression with the table's columns as parameters (`?1` for the first column), so it
/// runs as a SELECT of expressions without a FROM. A name is a column's when it is one, isn't
/// called as a function, and isn't a keyword left bare (as SQLite decides a double-quoted word is
/// a name). None when the text doesn't fit that (a parameter already, a name of another table):
/// then the CHECK runs over a subquery of the row's values instead.
fn check_with_params(ck: &str, t: &Table) -> Option<String> {
    check_params_cols(ck, t).map(|(s, _)| s)
}

/// `check_with_params`, and the columns the CHECK reads.
fn check_params_cols(ck: &str, t: &Table) -> Option<(String, Vec<usize>)> {
    let mut used = Vec::new();
    let toks = tokenize(ck).ok()?;
    let col = |tk: &super::lexer::Token| -> Option<usize> {
        match tk.k {
            K::Word if !super::lexer::is_keyword(&tk.text) => t.columns.iter().position(|c| c.name.eq_ignore_ascii_case(&tk.text)),
            K::Quoted => t.columns.iter().position(|c| c.name.eq_ignore_ascii_case(&tk.text)),
            _ => None,
        }
    };
    let is = |i: usize, op: &str| toks.get(i).is_some_and(|x| x.k == K::Op && x.text == op);
    let mut out = String::new();
    let mut last = 0;
    let mut i = 0;
    while i < toks.len() {
        let tk = &toks[i];
        if tk.k == K::Param {
            return None;
        }
        if matches!(tk.k, K::Word | K::Quoted) && is(i + 1, ".") {
            // table.column: this table's only.
            if !tk.text.eq_ignore_ascii_case(&t.name) {
                return None;
            }
            let c = toks.get(i + 2).and_then(col)?;
            used.push(c);
            out.push_str(&ck[last..tk.start]);
            out.push_str(&format!("?{}", c + 1));
            last = toks[i + 2].end;
            i += 3;
            continue;
        }
        if let Some(c) = col(tk).filter(|_| !is(i + 1, "(")) {
            used.push(c);
            out.push_str(&ck[last..tk.start]);
            out.push_str(&format!("?{}", c + 1));
            last = tk.end;
        } else if tk.k == K::Quoted && ck[tk.start..].starts_with('"') && !is(i + 1, "(") {
            // "word" that is no column: a string, as SQLite takes it (a CHECK sees only its
            // table's columns).
            out.push_str(&ck[last..tk.start]);
            out.push_str(&format!("'{}'", tk.text.replace('\'', "''")));
            last = tk.end;
        }
        i += 1;
    }
    out.push_str(&ck[last..]);
    Some((out, used))
}

/// In an INSERT's column map: the rowid itself, named rowid/oid/_rowid_ in a table that has no
/// INTEGER PRIMARY KEY.
const ROWID_COL: usize = usize::MAX;

/// A value in an INSERT's column list that goes nowhere (a rowid given twice: the earlier ones).
const IGNORED_COL: usize = usize::MAX - 1;

/// rowid, oid, _rowid_ and the INTEGER PRIMARY KEY column named more than once in an INSERT's
/// column list: the last one gives the rowid, as SQLite takes it (its ipkColumn is set each
/// time). An ordinary column named twice keeps its first value (the lookup finds it first).
fn last_rowid_wins(map: &mut [usize], alias: Option<usize>) {
    let is_rowid = |m: usize| m == ROWID_COL || Some(m) == alias;
    if let Some(last) = map.iter().rposition(|&m| is_rowid(m)) {
        for (k, m) in map.iter_mut().enumerate() {
            if k != last && is_rowid(*m) {
                *m = IGNORED_COL;
            }
        }
    }
}

/// An index of a table, as writing needs it.
pub(super) struct Ix {
    name: String,
    root: u32,
    cols: Vec<usize>,
    /// An index on expressions, or a partial one (with WHERE): the entry's values are worked out
    /// from the row (see `Computed`), and a partial index holds only the rows its WHERE takes.
    computed: Option<Rc<Computed>>,
    /// On a WITHOUT ROWID table: the primary key's columns the entry ends with, in place of the
    /// rowid (those not already in the index, as SQLite keeps them).
    tail: Vec<usize>,
    /// Which of the entry's values are in REAL columns (stored as integers when whole).
    reals: Vec<bool>,
    colls: Vec<Coll>,
    descs: Vec<bool>,
    unique: bool,
    /// A UNIQUE constraint's ON CONFLICT clause (None: OE_Default; CREATE UNIQUE INDEX: ABORT).
    conf: Option<Conflict>,
    /// When SQLite made it (its own indexes by number, then CREATE INDEX in the schema's order):
    /// it checks them newest first (sqlite3CreateIndex links each at the head of the list).
    rank: usize,
}

/// How an index on expressions or a partial index gets an entry from a row: a SELECT of its
/// terms (then, partial, its WHERE) over the row, its values as parameters named as the table's
/// columns (and rowid / oid / _rowid_ where no column takes the name).
struct Computed {
    sql: String,
    partial: bool,
    rowids: usize,
    /// The terms as written (for the UNIQUE error's wording).
    terms: Vec<String>,
}

/// An index term: its text, its COLLATE, and whether it is DESC.
type Term = (String, Option<String>, bool);

/// An index's terms and WHERE from its CREATE INDEX.
fn index_parts(sql: &str) -> Result<(Vec<Term>, Option<String>)> {
    let toks = tokenize(sql)?;
    let word = |i: usize, w: &str| toks.get(i).is_some_and(|t| t.k == K::Word && t.text.eq_ignore_ascii_case(w));
    let op = |i: usize, o: &str| toks.get(i).is_some_and(|t| t.k == K::Op && t.text == o);
    let on = (0..toks.len()).find(|&i| word(i, "ON")).ok_or_else(|| sql_err("an index without ON"))?;
    let mut open = on + 2;
    if op(on + 2, ".") {
        open = on + 4;
    }
    if !op(open, "(") {
        return Err(sql_err("an index without its columns"));
    }
    let mut depth = 0;
    let mut close = toks.len();
    let mut items = Vec::new();
    let mut start = open + 1;
    for i in open..toks.len() {
        if op(i, "(") {
            depth += 1;
        } else if op(i, ")") {
            depth -= 1;
            if depth == 0 {
                close = i;
                items.push((start, i));
                break;
            }
        } else if depth == 1 && op(i, ",") {
            items.push((start, i));
            start = i + 1;
        }
    }
    let mut out = Vec::new();
    for (a, mut b) in items {
        let mut desc = false;
        // A term is an expression first: a lone ASC or DESC is a column of that name (fallback).
        if b > a + 1 && (word(b - 1, "DESC") || word(b - 1, "ASC")) {
            desc = word(b - 1, "DESC");
            b -= 1;
        }
        let mut coll = None;
        if b >= a + 2 && word(b - 2, "COLLATE") {
            coll = Some(toks[b - 1].text.clone());
            b -= 2;
        }
        if b <= a {
            return Err(sql_err("an index term is empty"));
        }
        out.push((sql[toks[a].start..toks[b - 1].end].to_string(), coll, desc));
    }
    let filter = if word(close + 1, "WHERE") {
        let end = toks.iter().rposition(|t| !(t.k == K::Op && t.text == ";") && t.k != K::End).map_or(sql.len(), |i| toks[i].end);
        Some(sql[toks[close + 2].start..end].to_string())
    } else {
        None
    };
    Ok((out, filter))
}

/// Two index entries in index order: each column with its collation (DESC reversed), then the
/// rowid.
fn cmp_entries(a: &[u8], b: &[u8], colls: &[Coll], descs: &[bool], enc: TextEncoding) -> Result<Ordering> {
    if matches!(enc, TextEncoding::Utf8) && matches!(colls.first(), Some(Coll::Binary)) && matches!(descs.first(), Some(false)) {
        if let ([hsa, ta, ..], [hsb, tb, ..]) = (a, b) {
            let (hsa, ta, hsb, tb) = (usize::from(*hsa), usize::from(*ta), usize::from(*hsb), usize::from(*tb));
            if hsa < 0x80 && hsb < 0x80 && hsa >= 2 && hsb >= 2 && (13..0x80).contains(&ta) && ta % 2 == 1 && (13..0x80).contains(&tb) && tb % 2 == 1 {
                let (la, lb) = ((ta - 13) / 2, (tb - 13) / 2);
                if let (Some(xa), Some(xb)) = (a.get(hsa..hsa + la), b.get(hsb..hsb + lb)) {
                    let o = xa.cmp(xb);
                    if o != Ordering::Equal {
                        return Ok(o);
                    }
                }
            }
        }
    }
    // The two records side by side, compared where they are.
    let mut ia = record::RawIter::new(a)?;
    let mut ib = record::RawIter::new(b)?;
    let mut i = 0;
    loop {
        match (ia.next(), ib.next()) {
            (None, None) => return Ok(Ordering::Equal),
            (None, Some(_)) => return Ok(Ordering::Less),
            (Some(_), None) => return Ok(Ordering::Greater),
            (Some(x), Some(y)) => {
                let mut o = raw_cmp(&x?, &y?, colls.get(i).copied().unwrap_or(Coll::Binary), enc);
                if descs.get(i).copied().unwrap_or(false) {
                    o = o.reverse();
                }
                if o != Ordering::Equal {
                    return Ok(o);
                }
            }
        }
        i += 1;
    }
}

/// A cell's record against an entry parsed once (SQLite's UnpackedRecord), in index order.
#[inline]
fn cmp_unpacked(a: &[u8], probe: &[record::Raw], colls: &[Coll], descs: &[bool], enc: TextEncoding) -> Result<Ordering> {
    // The usual first field, text compared byte by byte (UTF-8, BINARY, ascending), read straight
    // from the cell when its header size and first serial type are one byte each: most
    // comparisons on the way down an index end here.
    if let (Some(record::Raw::Text(p)), TextEncoding::Utf8, Some(Coll::Binary), Some(false)) = (probe.first(), enc, colls.first(), descs.first()) {
        if let [hs, t, ..] = *a {
            let (hs, t) = (usize::from(hs), usize::from(t));
            if hs < 0x80 && (13..0x80).contains(&t) && t % 2 == 1 && hs >= 2 {
                let len = (t - 13) / 2;
                if let Some(x) = a.get(hs..hs + len) {
                    let o = x.cmp(p);
                    if o != Ordering::Equal {
                        return Ok(o);
                    }
                    // Direct tie-breaker for standard `(text_col, rowid)` 2-field index entries!
                    if hs == 3 && probe.len() == 2 && !descs.get(1).copied().unwrap_or(false) {
                        if let Some(record::Raw::Int(r2)) = probe.get(1) {
                            let t2 = a[2];
                            let r_len = match t2 {
                                8 | 9 => Some(0usize),
                                1 => Some(1),
                                2 => Some(2),
                                3 => Some(3),
                                4 => Some(4),
                                5 => Some(6),
                                6 => Some(8),
                                _ => None,
                            };
                            if let Some(rl) = r_len {
                                if let Some(rb) = a.get(3 + len..3 + len + rl) {
                                    if let record::Raw::Int(r1) = record::raw_value(u64::from(t2), rb) {
                                        return Ok(r1.cmp(r2));
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    } else if let (Some(record::Raw::Int(p)), Some(false)) = (probe.first(), descs.first()) {
        if let [hs, t, ..] = *a {
            let hs = usize::from(hs);
            if hs < 0x80 && hs >= 2 {
                let ilen = match t {
                    8 | 9 => Some(0usize),
                    1 => Some(1),
                    2 => Some(2),
                    3 => Some(3),
                    4 => Some(4),
                    5 => Some(6),
                    6 => Some(8),
                    _ => None,
                };
                if let Some(il) = ilen {
                    if let Some(ib) = a.get(hs..hs + il) {
                        if let record::Raw::Int(x) = record::raw_value(u64::from(t), ib) {
                            let o = x.cmp(p);
                            if o != Ordering::Equal {
                                return Ok(o);
                            }
                        }
                    }
                }
            }
        }
    }
    let mut ia = record::RawIter::new(a)?;
    for (i, y) in probe.iter().enumerate() {
        let Some(x) = ia.next() else { return Ok(Ordering::Less) };
        let mut o = raw_cmp(&x?, y, colls.get(i).copied().unwrap_or(Coll::Binary), enc);
        if descs.get(i).copied().unwrap_or(false) {
            o = o.reverse();
        }
        if o != Ordering::Equal {
            return Ok(o);
        }
    }
    Ok(if ia.next().is_some() { Ordering::Greater } else { Ordering::Equal })
}

/// A value of a plain VALUES row: a literal, a parameter, or a negated number.
fn plain_value(e: &Expr, params: &[Value]) -> Option<Value> {
    Some(match e {
        Expr::Lit(v) => v.clone(),
        Expr::Param(n) => params.get(*n).cloned().unwrap_or(Value::Null),
        Expr::Unary(UnOp::Neg, inner) => match &**inner {
            Expr::Lit(Value::Integer(i)) => Value::Integer(i.checked_neg()?),
            Expr::Lit(Value::Real(r)) => Value::Real(-r),
            _ => return None,
        },
        _ => return None,
    })
}

/// The one row of an INSERT ... VALUES of plain values, if that is what it is.
fn single_plain_row(s: &Select) -> Option<&Vec<Expr>> {
    if !s.with.is_empty() || !s.rest.is_empty() || !s.order.is_empty() || s.limit.is_some() {
        return None;
    }
    let Core::Values(rows) = &s.first else { return None };
    let [row] = rows.as_slice() else { return None };
    row.iter().all(|e| plain_value(e, &[]).is_some()).then_some(row)
}

/// Two values seen in place in records, in SQLite's order.
fn raw_cmp(a: &record::Raw, b: &record::Raw, coll: Coll, enc: TextEncoding) -> Ordering {
    use record::Raw;
    let rank = |v: &Raw| match v {
        Raw::Null => 0,
        Raw::Int(_) | Raw::Real(_) => 1,
        Raw::Text(_) => 2,
        Raw::Blob(_) => 3,
    };
    match (a, b) {
        (Raw::Int(x), Raw::Int(y)) => x.cmp(y),
        (Raw::Int(x), Raw::Real(y)) => super::convert::int_real(*x, *y),
        (Raw::Real(x), Raw::Int(y)) => super::convert::int_real(*y, *x).reverse(),
        (Raw::Real(x), Raw::Real(y)) => x.partial_cmp(y).unwrap_or(Ordering::Equal),
        (Raw::Text(x), Raw::Text(y)) => match enc {
            TextEncoding::Utf8 => coll.compare_bytes(x, y),
            _ => coll.compare(&record::text(x, enc), &record::text(y, enc)),
        },
        (Raw::Blob(x), Raw::Blob(y)) => x.cmp(y),
        _ => rank(a).cmp(&rank(b)),
    }
}

/// What writing to a table needs, worked out once per schema.
struct Info {
    t: Table,
    ixs: Vec<Ix>,
    autoinc: bool,
    /// Each CHECK's expression, and what its error names: the constraint's name, else the
    /// expression (as SQLite's message does).
    checks: Vec<(String, String)>,
    /// A WITHOUT ROWID table's key: how many of `ixs` are checked before it.
    pk_at: usize,
    /// Its ON CONFLICT clause.
    pk_conf: Option<Conflict>,
    /// Some constraint has an ON CONFLICT clause other than ABORT (the quick ways don't do
    /// them).
    clauses: bool,
}

/// VALUES rows of literals and parameters, filled in without planning a SELECT.
fn plain_values(s: &Select, params: &[Value]) -> Option<Vec<Vec<Value>>> {
    if !s.with.is_empty() || !s.rest.is_empty() || !s.order.is_empty() || s.limit.is_some() {
        return None;
    }
    let Core::Values(rows) = &s.first else { return None };
    rows.iter().map(|r| r.iter().map(|e| plain_value(e, params)).collect()).collect()
}

/// The text after a column's DEFAULT in a CREATE TABLE, when it is an expression.
fn default_sql(table_sql: &str, column: &str) -> Option<String> {
    let toks = tokenize(table_sql).ok()?;
    let open = toks.iter().position(|t| t.k == K::Op && t.text == "(")?;
    let mut depth = 0;
    let mut item_start = open + 1;
    let mut i = open + 1;
    while i < toks.len() {
        let t = &toks[i];
        let at_end = t.k == K::Op && ((t.text == "," && depth == 0) || (t.text == ")" && depth == 0));
        if t.k == K::Op && t.text == "(" {
            depth += 1;
        } else if t.k == K::Op && t.text == ")" && depth > 0 {
            depth -= 1;
        }
        if at_end || t.k == K::End {
            let item = &toks[item_start..i];
            if item.first().is_some_and(|f| matches!(f.k, K::Word | K::Quoted | K::Str) && f.text.eq_ignore_ascii_case(column)) {
                let d = item.iter().position(|t| t.k == K::Word && t.text.eq_ignore_ascii_case("DEFAULT"))?;
                let first = item.get(d + 1)?;
                let end = if first.k == K::Op && first.text == "(" {
                    let mut dep = 0;
                    let mut e = first.end;
                    for t in &item[d + 1..] {
                        if t.k == K::Op && t.text == "(" {
                            dep += 1;
                        } else if t.k == K::Op && t.text == ")" {
                            dep -= 1;
                            if dep == 0 {
                                e = t.end;
                                break;
                            }
                        }
                    }
                    e
                } else if first.k == K::Op && (first.text == "-" || first.text == "+") {
                    item.get(d + 2)?.end
                } else {
                    first.end
                };
                return Some(table_sql[first.start..end].to_string());
            }
            if at_end && t.text == ")" {
                return None;
            }
            item_start = i + 1;
        }
        i += 1;
    }
    None
}

/// The CHECK constraints' expressions in a CREATE TABLE.
/// Each CHECK's expression, and its constraint's name when it has one.
pub(crate) fn checks_named(table_sql: &str) -> Vec<(String, Option<String>)> {
    checks_of(table_sql)
        .into_iter()
        .map(|(e, l)| {
            let named = l != e;
            (e, named.then_some(l))
        })
        .collect()
}

pub(super) fn checks_pub(table_sql: &str) -> Vec<String> {
    checks_of(table_sql).into_iter().map(|(e, _)| e).collect()
}

fn checks_of(table_sql: &str) -> Vec<(String, String)> {
    let Ok(toks) = tokenize(table_sql) else { return Vec::new() };
    let mut out = Vec::new();
    for (i, t) in toks.iter().enumerate() {
        if t.k == K::Word && t.text.eq_ignore_ascii_case("CHECK") && toks.get(i + 1).is_some_and(|n| n.k == K::Op && n.text == "(") {
            let mut depth = 0;
            for u in &toks[i + 1..] {
                if u.k == K::Op && u.text == "(" {
                    depth += 1;
                } else if u.k == K::Op && u.text == ")" {
                    depth -= 1;
                    if depth == 0 {
                        let expr = table_sql[toks[i + 1].end..u.start].trim().to_string();
                        // CONSTRAINT name CHECK (...), on a column or the table.
                        let named = i >= 2 && toks[i - 2].k == K::Word && toks[i - 2].text.eq_ignore_ascii_case("CONSTRAINT") && matches!(toks[i - 1].k, K::Word | K::Quoted);
                        let label = if named { toks[i - 1].text.clone() } else { expr.clone() };
                        out.push((expr, label));
                        break;
                    }
                }
            }
        }
    }
    out
}

/// tableMayNotBeDropped's exceptions among the sqlite_ tables.
fn may_drop(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    n.starts_with("sqlite_stat") || n.starts_with("sqlite_parameters")
}

fn has_word(sql: &str, word: &str) -> bool {
    tokenize(sql).is_ok_and(|t| t.iter().any(|t| t.k == K::Word && t.text.eq_ignore_ascii_case(word)))
}

/// The same column names, in any order, ignoring case.
#[allow(dead_code)]
fn same_names(a: &[String], b: &[String]) -> bool {
    a.len() == b.len() && b.iter().all(|n| a.iter().any(|x| x.eq_ignore_ascii_case(n)))
}

/// A name as SQLite's identPut writes it: bare when it is letters, digits (not first) and `_`
/// and no keyword, else in double quotes.
fn ident_put(z: &str) -> String {
    let plain = !z.is_empty() && !z.as_bytes()[0].is_ascii_digit() && z.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b >= 0x80) && !super::lexer::is_keyword(z);
    if plain { z.to_string() } else { quote(z) }
}

pub(super) fn quote_pub(name: &str) -> String {
    quote(name)
}

fn quote(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

pub(super) struct W<'d> {
    pub(super) db: &'d Database,
    /// The usable size of a page, and whether small integers have their own record types (schema
    /// format 4), of the database being changed (an attached file's may differ from main's).
    pub(super) usable: std::cell::Cell<usize>,
    pub(super) enc: TextEncoding,
    small_ints: std::cell::Cell<bool>,
    /// How deep foreign key actions have gone (statements run inside this one).
    pub(super) depth: std::cell::Cell<u32>,
    /// The database being changed, as `Table::db` numbers them: 0 main, 1 temp (a TEMP table:
    /// pages and schema rows are the temporary database's), 2 and on an attached one's.
    pub(super) slot: std::cell::Cell<u8>,
    /// The attached databases as the statement began (slots 2, 3, ...): the writer's trees borrow
    /// their pagers from here (docs/attach.md).
    pin: Vec<Rc<Database>>,
    /// The statement named its database (`main.t` beside a TEMP `t`): names are looked up there
    /// alone.
    named: std::cell::Cell<bool>,
    /// The statement's RETURNING, and the rows it has given so far.
    pub(super) ret: RefCell<Option<Returning>>,
    /// The INSERT's ON CONFLICT clauses: its table, the clauses, the table's alias.
    upsert: RefCell<Option<Rc<UpsertOf>>>,
    /// The triggers running now, innermost last (none fires again while it runs).
    pub(super) firing: RefCell<Vec<String>>,
    /// The INSERT may write more than one row (SQLite's isMultiWrite).
    multi_write: std::cell::Cell<bool>,
    /// The OR clause of the INSERT or UPDATE whose triggers fire: unless Default, it is every
    /// trigger statement's (trigger.c codeTriggerProgram).
    pub(super) orconf: std::cell::Cell<Conflict>,
    /// Each table's CHECK constraints compiled once for the statement, as one SELECT over a
    /// row's values (by table name).
    check_plans: RefCell<std::collections::HashMap<String, Rc<super::exec::SelPlan>>>,
    /// The leaf the last row an UPDATE wrote is on (see `write::Hint`).
    row_hint: std::cell::Cell<crate::file::write::Hint>,
    /// Reused scratch buffer for encoding index entries without allocating per row.
    ix_buf: RefCell<Vec<u8>>,
    /// The WITH written before the INSERT, UPDATE or DELETE running now (empty for a trigger's
    /// statement or a foreign key's action, which never see it): the queries made from the
    /// statement's own expressions are compiled inside it.
    pub(super) with: RefCell<Vec<Cte>>,
    /// Rows the statement itself has changed so far (not its triggers' or actions'): what
    /// changes() is after an OR FAIL that stops it part way (vdbeHalt keeps nChange).
    pub(super) progress: std::cell::Cell<usize>,
}

/// What `update_fast` works out once for a statement.
struct FastPlan {
    /// Columns whose old values are read: those set, those of the indexes and CHECKs that change.
    read: Vec<bool>,
    /// The indexes holding a column set.
    changed: Vec<usize>,
    /// The CHECKs reading a column set (as parameters), and their names.
    checks: Vec<(String, String)>,
}

/// An INSERT's ON CONFLICT clauses: its table, the clauses, the table's alias, and each
/// clause's target.
type UpsertOf = (String, Vec<Upsert>, Option<String>, Vec<UpT>);

/// RETURNING: a SELECT of its expressions over one row (the row's values as parameters, named as
/// the table's columns), run on each row the statement changes.
pub(super) struct Returning {
    table: String,
    stmt: Stmt,
    /// How many rowid parameters follow the columns' (rowid, oid, _rowid_ that no column is named).
    rowids: usize,
    pub(super) columns: Vec<String>,
    pub(super) rows: Vec<Vec<Value>>,
}

/// `e` with each part `f` gives a replacement for replaced (subqueries left as they are).
pub(super) fn map_expr(e: &Expr, f: &dyn Fn(&Expr) -> Option<Expr>) -> Expr {
    if let Some(x) = f(e) {
        return x;
    }
    let m = |x: &Expr| Box::new(map_expr(x, f));
    match e {
        Expr::Unary(op, a) => Expr::Unary(*op, m(a)),
        Expr::Bin(op, a, b) => Expr::Bin(*op, m(a), m(b)),
        Expr::Is { l, r, not } => Expr::Is { l: m(l), r: m(r), not: *not },
        Expr::Between { e, lo, hi, not } => Expr::Between { e: m(e), lo: m(lo), hi: m(hi), not: *not },
        Expr::InList { e, list, not } => Expr::InList { e: m(e), list: list.iter().map(|x| map_expr(x, f)).collect(), not: *not },
        Expr::InSelect { e, sel, not } => Expr::InSelect { e: m(e), sel: sel.clone(), not: *not },
        Expr::Like { e, pat, esc, not, glob } => Expr::Like { e: m(e), pat: m(pat), esc: esc.as_deref().map(m), not: *not, glob: *glob },
        Expr::Case { base, whens, otherwise } => Expr::Case { base: base.as_deref().map(m), whens: whens.iter().map(|(a, b)| (map_expr(a, f), map_expr(b, f))).collect(), otherwise: otherwise.as_deref().map(m) },
        Expr::Cast(a, t) => Expr::Cast(m(a), t.clone()),
        Expr::Func { name, args, star, distinct, order, filter } => Expr::Func {
            filter: filter.as_deref().map(|x| Box::new(map_expr(x, f))),
            name: name.clone(),
            args: args.iter().map(|x| map_expr(x, f)).collect(),
            star: *star,
            distinct: *distinct,
            order: order.iter().map(|t| OrderTerm { e: map_expr(&t.e, f), desc: t.desc, nulls_first: t.nulls_first }).collect(),
        },
        Expr::Collate(a, c) => Expr::Collate(m(a), c.clone()),
        other => other.clone(),
    }
}

impl<'d> W<'d> {
    /// One more row changed: counted when it is the statement's own (depth 0).
    fn progressed(&self) {
        if self.depth.get() == 0 {
            self.progress.set(self.progress.get() + 1);
        }
    }

    pub(super) fn new(db: &'d Database) -> W<'d> {
        let h = db.cached_header();
        W { db, usable: std::cell::Cell::new(h.usable_size() as usize), enc: h.text_encoding, small_ints: std::cell::Cell::new(h.schema_format >= 4), depth: std::cell::Cell::new(0), slot: std::cell::Cell::new(0), pin: db.attached_dbs(), named: std::cell::Cell::new(false), ret: RefCell::new(None), upsert: RefCell::new(None), firing: RefCell::new(Vec::new()), orconf: std::cell::Cell::new(Conflict::Default), multi_write: std::cell::Cell::new(true), check_plans: RefCell::new(std::collections::HashMap::new()), row_hint: std::cell::Cell::new(crate::file::write::Hint::default()), ix_buf: RefCell::new(Vec::new()), with: RefCell::new(Vec::new()), progress: std::cell::Cell::new(0) }
    }

    /// Readies RETURNING for the statement about to run on `table` (not for statements run
    /// inside it, such as foreign key actions).
    fn start_returning(&self, table: &str, text: Option<&str>) -> Result<()> {
        let Some(text) = text else { return Ok(()) };
        if self.depth.get() > 0 {
            return Ok(());
        }
        let info = self.info(table)?;
        let t = &info.t;
        let cols: Vec<String> = t.columns.iter().map(|c| c.name.clone()).collect();
        self.start_returning_on(&t.name, &cols, !t.without_rowid, text)
    }

    /// RETURNING over the rows of `name` (a table, or a view through its INSTEAD OF triggers):
    /// its expressions as a SELECT over one row's values, `*` the columns (not the rowid), and
    /// what SQLite refuses there refused before any row is changed.
    pub(super) fn start_returning_on(&self, name: &str, cols: &[String], rowid: bool, text: &str) -> Result<()> {
        let mut inner: Vec<String> = cols.iter().enumerate().map(|(i, c)| format!("?{} AS {}", i + 1, quote(c))).collect();
        let free: Vec<&str> = if rowid { ["rowid", "oid", "_rowid_"].into_iter().filter(|n| !cols.iter().any(|c| c.eq_ignore_ascii_case(n))).collect() } else { Vec::new() };
        for (k, n) in free.iter().enumerate() {
            inner.push(format!("?{} AS {n}", cols.len() + 1 + k));
        }
        let sql = format!("SELECT {text} FROM (SELECT {}) AS {}", inner.join(", "), quote(name));
        let stmts = parsed(self.db, &sql)?;
        let Some(Stmt::Select(sel)) = stmts.first() else { return Err(sql_err("RETURNING")) };
        let mut sel = sel.clone();
        // The statement's WITH is seen by its RETURNING too.
        sel.with = self.with.borrow().clone();
        if let Core::Select { cols: items, .. } = &mut sel.first {
            let mut out = Vec::with_capacity(items.len());
            for item in items.drain(..) {
                match item {
                    ResultCol::Star => out.extend(cols.iter().map(|c| ResultCol::Expr(Expr::Col { table: None, name: c.clone(), dq: false }, None, c.clone()))),
                    ResultCol::TableStar(_) => return Err(sql_err("RETURNING may not use \"TABLE.*\" wildcards")),
                    ResultCol::Expr(e, alias, text) => {
                        super::tablecheck::walk(&e, &mut |x| match x {
                            Expr::Window { func, .. } => {
                                let n = if let Expr::Func { name, .. } = &**func { name.as_str() } else { "" };
                                Err(sql_err(format!("misuse of window function {n}()")))
                            }
                            Expr::Func { name, args, star, .. } if super::func::is_aggregate(name, args.len(), *star) => Err(sql_err(format!("misuse of aggregate function {name}()"))),
                            _ => Ok(()),
                        })?;
                        out.push(ResultCol::Expr(e, alias, text));
                    }
                }
            }
            *items = out;
        }
        // Planned once now: a name that isn't there fails the statement before it changes a row.
        super::exec::compile_select(self.db, &sel)?;
        *self.ret.borrow_mut() = Some(Returning { table: name.to_string(), stmt: Stmt::Select(sel), rowids: free.len(), columns: Vec::new(), rows: Vec::new() });
        Ok(())
    }

    /// A row the statement changed (its values after, or before for a DELETE), for RETURNING.
    fn returned(&self, t: &Table, vals: &[Value], rowid: i64) -> Result<()> {
        self.returned_of(&t.name, vals, rowid)
    }

    pub(super) fn returned_of(&self, name: &str, vals: &[Value], rowid: i64) -> Result<()> {
        if self.depth.get() > 0 {
            return Ok(());
        }
        let mut guard = self.ret.borrow_mut();
        let Some(r) = guard.as_mut().filter(|r| r.table.eq_ignore_ascii_case(name)) else { return Ok(()) };
        let mut params = vals.to_vec();
        params.extend(std::iter::repeat_n(Value::Integer(rowid), r.rowids));
        let mut rows = Vec::new();
        r.columns = super::exec::run_stmt(self.db, r.stmt.clone(), &params, &mut |row| {
            rows.push(row.to_vec());
            true
        })?;
        r.rows.extend(rows);
        Ok(())
    }

    /// What each ON CONFLICT clause's target is (sqlite3UpsertAnalyzeTarget): the rowid, or the
    /// first UNIQUE or PRIMARY KEY index (in the order they are checked) with the same columns in
    /// any order, each COLLATE written the index's.
    fn upsert_targets(&self, table: &str, alias: Option<&str>, clauses: &[Upsert]) -> Result<Vec<UpT>> {
        let info = self.info(table)?;
        let t = &info.t;
        let mut out: Vec<UpT> = Vec::new();
        for (n, c) in clauses.iter().enumerate() {
            if c.target.is_empty() {
                out.push(UpT::Any);
                continue;
            }
            if t.without_rowid {
                return Err(Error::Unsupported(format!("ON CONFLICT ... DO on WITHOUT ROWID table {} (a later stage)", t.name)));
            }
            let rowid = c.target.len() == 1
                && c.colls[0].is_none()
                && match t.rowid_alias {
                    Some(a) if t.columns[a].name.eq_ignore_ascii_case(&c.target[0]) => true,
                    _ => super::exec::is_rowid_name_pub(&c.target[0]) && !t.columns.iter().any(|x| x.name.eq_ignore_ascii_case(&c.target[0])),
                };
            if rowid {
                out.push(UpT::Rowid);
                continue;
            }
            let matches = |ix: &Ix| {
                ix.unique
                    && ix.computed.is_none()
                    && ix.cols.len() == c.target.len()
                    && ix.cols.iter().enumerate().all(|(ii, &col)| {
                        c.target.iter().zip(&c.colls).any(|(name, coll)| t.columns[col].name.eq_ignore_ascii_case(name) && coll.as_deref().is_none_or(|x| Coll::from_name(x) == Some(ix.colls[ii])))
                    })
            };
            match info.ixs.iter().position(matches) {
                Some(k) => {
                    let dup = out.iter().any(|u| matches!(u, UpT::Ix(j, _) if *j == k));
                    out.push(UpT::Ix(k, dup));
                }
                None => {
                    let which = if n == 0 && clauses.len() == 1 { String::new() } else { format!("{} ", ordinal(n + 1)) };
                    return Err(sql_err(format!("{which}ON CONFLICT clause does not match any PRIMARY KEY or UNIQUE constraint")));
                }
            }
        }
        // INSERT INTO t AS x: the table is x in DO UPDATE, its own name no longer.
        if let Some(a) = alias.filter(|a| !a.eq_ignore_ascii_case(&t.name)) {
            for (sets, filter) in clauses.iter().filter_map(|c| c.update.as_ref()) {
                for e in sets.iter().map(|(_, e)| e).chain(filter.iter()) {
                    super::tablecheck::walk(e, &mut |x| match x {
                        Expr::Col { table: Some(q), name, .. } if q.eq_ignore_ascii_case(&t.name) && !q.eq_ignore_ascii_case(a) => Err(sql_err(format!("no such column: {q}.{name}"))),
                        _ => Ok(()),
                    })?;
                }
            }
        }
        Ok(out)
    }

    /// ON CONFLICT DO UPDATE of the row in the way (`victim`), with `excluded.x` the value the
    /// row would have had; true if it changed the row.
    fn do_upsert(&self, info: &Info, clause: &Upsert, alias: Option<&str>, vals: &[Value], rowid: i64, victim: i64, params: &[Value]) -> Result<bool> {
        let t = &info.t;
        let Some((set_list, filter)) = &clause.update else { return Ok(false) };
        // excluded.x: the value the row would have had; the table's own name (or alias): the row
        // in the way, as an UPDATE of it sees it.
        let fix = |e: &Expr| -> Option<Expr> {
            let Expr::Col { table: Some(q), name, .. } = e else { return None };
            if q.eq_ignore_ascii_case("excluded") {
                let v = t.columns.iter().position(|c| c.name.eq_ignore_ascii_case(name)).map(|i| vals[i].clone()).or_else(|| super::exec::is_rowid_name_pub(name).then_some(Value::Integer(rowid)))?;
                return Some(Expr::Lit(v));
            }
            if q.eq_ignore_ascii_case(&t.name) || alias.is_some_and(|a| q.eq_ignore_ascii_case(a)) {
                return Some(Expr::Col { table: None, name: name.clone(), dq: false });
            }
            None
        };
        let sets: Vec<(String, Expr)> = set_list.iter().map(|(c, e)| (c.clone(), map_expr(e, &fix))).collect();
        let rid = t.rowid_alias.map_or("rowid".to_string(), |a| t.columns[a].name.clone());
        let mut cond = Expr::Bin(BinOp::Eq, Box::new(Expr::Col { table: None, name: rid, dq: false }), Box::new(Expr::Lit(Value::Integer(victim))));
        if let Some(f) = filter {
            cond = Expr::Bin(BinOp::And, Box::new(cond), Box::new(map_expr(f, &fix)));
        }
        // sqlite3UpsertDoUpdate runs its UPDATE as OR ABORT.
        let saved = self.orconf.replace(Conflict::Abort);
        let r = self.update(Conflict::Abort, &t.name, sets, None, Some(cond), params);
        self.orconf.set(saved);
        Ok(r? > 0)
    }

    pub(super) fn tree(&self, root: u32, index: bool) -> Tree<'_> {
        Tree::new(self.pager(), self.usable.get(), root, index)
    }

    pub(super) fn encode(&self, values: &[Value]) -> Vec<u8> {
        record::encode(values, self.enc, self.small_ints.get())
    }

    /// Whether this is an INSERT of one row of plain values into a table without AUTOINCREMENT.
    fn single_row_insert(&self, st: &Stmt, params: &[Value]) -> bool {
        let Stmt::Insert { table, source: InsertSource::Select(s), .. } = st else { return false };
        // Literals and parameters only: what plain_values takes, without making the values here
        // only to throw them away.
        let _ = params;
        if let Stmt::Insert { upsert, returning, .. } = st {
            if !upsert.is_empty() || returning.is_some() {
                return false;
            }
        }
        let one_row = s.with.is_empty()
            && s.rest.is_empty()
            && s.order.is_empty()
            && s.limit.is_none()
            && matches!(&s.first, Core::Values(rows) if rows.len() == 1 && rows[0].iter().all(|e| matches!(e, Expr::Lit(_) | Expr::Param(_))));
        one_row && self.info(table).is_ok_and(|i| !i.autoinc)
    }

    /// The database the table being changed is in: main, the temporary one, or an attached one.
    pub(super) fn target(&self) -> &Database {
        match self.slot.get() {
            0 => self.db,
            1 => self.db.temp_db(),
            k => &self.pin[k as usize - 2],
        }
    }

    /// The database a table is in (its `Table::db`).
    pub(super) fn db_of(&self, t: &Table) -> &Database {
        match t.db {
            0 => self.db,
            k if k == self.db.slot() => self.db,
            1 => self.db.temp_db(),
            k => self.pin.get(k as usize - 2).map_or(self.db, |a| &**a),
        }
    }

    /// A table as the writer sees names: in an attached database being changed, that database's
    /// own (SQLite resolves its objects' names there); else TEMP first, then main.
    pub(super) fn table_rc(&self, name: &str) -> Option<Rc<Table>> {
        match self.slot.get() {
            k if k >= 2 || self.named.get() => self.db.table_in(k, name),
            _ => self.db.table_rc(name),
        }
    }

    pub(super) fn cached_table(&self, name: &str) -> Option<Table> {
        self.table_rc(name).map(|t| (*t).clone())
    }

    pub(super) fn cached_index(&self, name: &str) -> Option<crate::schema::Index> {
        match self.slot.get() {
            k if k >= 2 || self.named.get() => self.own_schema().indexes.iter().find(|i| i.name.eq_ignore_ascii_case(name)).map(|i| (**i).clone()),
            _ => self.db.cached_index(name),
        }
    }

    /// The schema name for the writer's own queries of the table being changed: an attached
    /// one's, so a table of main or TEMP with its name isn't read instead.
    pub(super) fn src_schema(&self) -> Option<String> {
        (self.slot.get() >= 2 || self.named.get()).then(|| self.db.slot_name(self.slot.get())).flatten()
    }

    /// SQLite's DbFixer for a view or trigger not TEMP: a source named with another database is
    /// "<kind> <name> cannot reference objects in database X".
    pub(super) fn own_names_only(&self, kind: &str, name: &str, sel: &Select) -> Result<()> {
        let mut bad = None;
        each_source(sel, &mut |s| {
            if let Source::Table { schema: Some(sc), .. } = s {
                if bad.is_none() && self.db.slot_named(sc) != Some(self.slot.get()) {
                    bad = Some(sc.clone());
                }
            }
        });
        match bad {
            Some(sc) => Err(sql_err(format!("{kind} {name} cannot reference objects in database {sc}"))),
            None => Ok(()),
        }
    }

    /// The pages of the database the table being changed is in.
    pub(super) fn pager(&self) -> &crate::file::pager::Pager {
        self.target().pager()
    }

    /// Changes the database being changed to slot `k` (its page size and record format with it);
    /// gives the one before. An attached slot must be one this statement began with.
    fn set_slot(&self, k: u8) -> Result<u8> {
        if k >= 2 && self.pin.get(k as usize - 2).is_none() {
            return Err(sql_err("the database was detached while the statement ran"));
        }
        let was = self.slot.replace(k);
        let h = self.target().cached_header().clone();
        self.usable.set(h.usable_size() as usize);
        self.small_ints.set(h.schema_format >= 4);
        Ok(was)
    }

    /// Roots a DROP freed, in an auto-vacuum file: the last root moved into each one's place
    /// (highest first) and sqlite_schema told, so the roots stay together and the header's
    /// largest root is the largest there is, as SQLite's integrity_check requires.
    fn roots_freed(&self, mut roots: Vec<u32>) -> Result<()> {
        let Some(u) = self.pager().auto_vacuum() else { return Ok(()) };
        roots.sort_unstable_by(|a, b| b.cmp(a));
        for r in roots {
            if let Some((from, to)) = crate::file::autovac::drop_root(self.pager(), u, r)? {
                let st = self.tree(1, false);
                for (rowid, mut v) in self.schema_rows()? {
                    if matches!(v.get(3), Some(Value::Integer(x)) if *x == i64::from(from)) {
                        v[3] = Value::Integer(i64::from(to));
                        st.insert_row(rowid, &self.encode(&v))?;
                    }
                }
            }
        }
        Ok(())
    }

    /// A page for a new table's or index's root: in an auto-vacuum file, just after the last
    /// root (see file/autovac.rs).
    fn alloc_root(&self) -> Result<u32> {
        match self.pager().auto_vacuum() {
            Some(u) => crate::file::autovac::alloc_root(self.pager(), u),
            None => alloc(self.pager()),
        }
    }

    /// The schema of the database the table being changed is in.
    pub(super) fn own_schema(&self) -> Rc<crate::database::Schema> {
        self.target().schema()
    }

    /// `st` on the right database: the temporary one for a TEMP table (or a TEMP CREATE).
    pub(super) fn change(&self, st: &Stmt, params: &[Value]) -> Result<usize> {
        // A statement of a trigger of main or of an attached file: that database's names alone.
        let fixed = self.db.fixed_names.get().filter(|_| qualifier_slot(self.db, st).is_none() && !matches!(st, Stmt::CreateTable { temp: true, .. } | Stmt::CreateView { temp: true, .. }));
        let k = fixed.unwrap_or_else(|| target_slot(self.db, st));
        let bare;
        let named = qualifier_slot(self.db, st).is_some() || fixed.is_some();
        let st = if named {
            bare = unqualified(st);
            &bare
        } else {
            st
        };
        let was_named = self.named.replace(named);
        // Its file's write lock (and, a second file in the transaction, the clear refusal).
        self.db.begin_write_in(k)?;
        let was = self.set_slot(k)?;
        let r = self.change_here(st, params);
        self.set_slot(was)?;
        self.named.set(was_named);
        r
    }

    fn change_here(&self, st: &Stmt, params: &[Value]) -> Result<usize> {
        let oc = match st {
            Stmt::Insert { conflict, .. } | Stmt::Update { conflict, .. } => Some(*conflict),
            Stmt::Delete { .. } => Some(Conflict::Default),
            _ => None,
        };
        let Some(oc) = oc else { return self.change_here_inner(st, params) };
        let saved = self.orconf.replace(oc);
        let r = self.change_here_inner(st, params);
        self.orconf.set(saved);
        // A trigger statement's or an action's rows count in total_changes (OP_ResetCount).
        if let (Ok(n), true) = (&r, self.depth.get() > 0) {
            self.db.total_changes.set(self.db.total_changes.get() + *n as i64);
        }
        r
    }

    fn change_here_inner(&self, st: &Stmt, params: &[Value]) -> Result<usize> {
        let (Stmt::Insert { with, table, .. } | Stmt::Update { with, table, .. } | Stmt::Delete { with, table, .. }) = st else { return self.change_stmt(st, params) };
        // The table changed is always the schema's, but the queries made here read it by name
        // inside the WITH: a WITH name that is the table's would stand for it there.
        let reads_target = !matches!(st, Stmt::Insert { upsert, .. } if upsert.iter().all(|u| u.update.is_none()));
        if reads_target && with.iter().any(|c| c.name.eq_ignore_ascii_case(table)) {
            return Err(Error::Unsupported(format!("a WITH name that is also the name of the table changed ({table})")));
        }
        let saved = self.with.replace(with.clone());
        let r = self.change_stmt(st, params);
        self.with.replace(saved);
        r
    }

    fn change_stmt(&self, st: &Stmt, params: &[Value]) -> Result<usize> {
        // sqlite_stat1 changed by a statement: SQLite keeps what it read last (PRAGMA optimize).
        if let Stmt::Insert { table, .. } | Stmt::Update { table, .. } | Stmt::Delete { table, .. } = st {
            if table.eq_ignore_ascii_case("sqlite_stat1") {
                self.db.stat1_stale.set(true);
            }
        }
        if let Stmt::Insert { table, .. } | Stmt::Update { table, .. } | Stmt::Delete { table, .. } = st {
            let is_view = |s: &crate::database::Schema| s.views.iter().any(|v| v.name.eq_ignore_ascii_case(table));
            let view = if self.slot.get() >= 2 || self.named.get() { is_view(&self.own_schema()) } else { is_view(&self.db.schema()) || self.db.temp().is_some_and(|t| is_view(&t.schema())) };
            if self.cached_table(table).is_none() && view {
                return self.view_change(table, st, params);
            }
        }
        match st {
            Stmt::CreateTrigger { def, if_not_exists, sql, .. } => self.create_trigger(def, *if_not_exists, sql),
            Stmt::Insert { conflict, table, alias, columns, source, upsert, returning, .. } => {
                self.start_returning(table, returning.as_deref())?;
                let up = if upsert.is_empty() { None } else { Some(Rc::new((table.clone(), upsert.clone(), alias.clone(), self.upsert_targets(table, alias.as_deref(), upsert)?))) };
                let saved = self.upsert.replace(up);
                let r = self.insert(*conflict, table, columns, source, params);
                self.upsert.replace(saved);
                r
            }
            Stmt::Update { conflict, table, sets, from, filter, returning, .. } => {
                self.start_returning(table, returning.as_deref())?;
                self.update(*conflict, table, sets.clone(), from.as_ref(), filter.clone(), params)
            }
            Stmt::Delete { table, filter, returning, .. } => {
                self.start_returning(table, returning.as_deref())?;
                self.delete(table, filter.clone(), params)
            }
            Stmt::CreateTable { name, if_not_exists, sql, .. } => self.create_table(name, *if_not_exists, sql).map(|n| {
                self.tbl_created(name);
                n
            }),
            Stmt::CreateTableAs { name, if_not_exists, select, .. } => self.create_table_as(name, *if_not_exists, select, params).map(|n| {
                self.tbl_created(name);
                n
            }),
            Stmt::CreateIndex { name, table, unique, if_not_exists, sql } => self.create_index(name, table, *unique, *if_not_exists, sql),
            Stmt::CreateView { name, if_not_exists, sql, .. } => {
                if name.to_ascii_lowercase().starts_with("sqlite_") {
                    return Err(sql_err(format!("object name reserved for internal use: {name}")));
                }
                self.name_free(name, *if_not_exists)?;
                if self.exists(name) {
                    return Ok(0);
                }
                if self.slot.get() != 1 {
                    let (_, sel) = super::parser::parse_view(sql)?;
                    self.own_names_only("view", name, &sel)?;
                }
                self.insert_schema_row("view", name, name, 0, Some(sql))?;
                self.schema_changed()?;
                self.tbl_created(name);
                Ok(0)
            }
            Stmt::Drop { kind, name, if_exists } => {
                // The hash as SQLite has it before the drop takes the name out of it.
                let named = matches!(kind, DropKind::Table | DropKind::View);
                if named {
                    self.tbl_hash()?;
                }
                let r = self.drop(*kind, name, *if_exists)?;
                if named {
                    self.tbl_dropped(name);
                }
                Ok(r)
            }
            Stmt::Analyze { schema, name } => self.analyze(schema.as_deref(), name.as_deref()),
            Stmt::Reindex(name) => {
                let every = name.as_deref().is_none_or(|n| ["binary", "nocase", "rtrim"].contains(&n.to_ascii_lowercase().as_str()));
                if every && self.slot.get() == 0 {
                    // Every database's indexes (reindexDatabases): the TEMP ones too. An attached
                    // file's would be a second file changed in the transaction (phase 3).
                    if self.db.attached_dbs().iter().any(|a| !a.schema().indexes.is_empty()) {
                        return Err(attached_write("the indexes of every database (name the index or table, or REINDEX each attached one's after phase 3)"));
                    }
                    self.reindex(name.as_deref())?;
                    if self.db.temp().is_some() {
                        let was = self.set_slot(1)?;
                        let r = self.reindex(name.as_deref());
                        self.set_slot(was)?;
                        r?;
                    }
                    return Ok(0);
                }
                self.reindex(name.as_deref())
            }
            // ALTER TABLE: SQLite reads the whole schema again (renameReloadSchema).
            Stmt::AddColumn { table, column } => self.add_column(table, column).inspect(|_| *self.target().tbl_hash.borrow_mut() = None),
            Stmt::RenameTable { table, to } => self.rename_table(table, to).inspect(|_| *self.target().tbl_hash.borrow_mut() = None),
            Stmt::RenameColumn { table, from, to, to_quoted } => self.rename_column(table, from, to, *to_quoted).inspect(|_| *self.target().tbl_hash.borrow_mut() = None),
            Stmt::DropColumn { table, column } => self.drop_column(table, column).inspect(|_| *self.target().tbl_hash.borrow_mut() = None),
            _ => unreachable!("handled by run_one"),
        }
    }

    // ------------------------------------------------------------ the schema

    /// A table of the database being changed only (sqlite_sequence is each database's own).
    fn own_table(&self, name: &str) -> Option<Table> {
        self.own_schema().tables.iter().find(|t| t.name.eq_ignore_ascii_case(name)).map(|t| (**t).clone())
    }

    /// sqlite3StartTable's checks of a new table's or view's name: a table or view of that name
    /// (IF NOT EXISTS: none, and nothing is made), an index of that name.
    fn name_free(&self, name: &str, if_not_exists: bool) -> Result<()> {
        let s = self.own_schema();
        if !if_not_exists {
            if s.tables.iter().any(|t| t.name.eq_ignore_ascii_case(name)) {
                return Err(sql_err(format!("table {name} already exists")));
            }
            if s.views.iter().any(|v| v.name.eq_ignore_ascii_case(name)) {
                return Err(sql_err(format!("view {name} already exists")));
            }
        } else if s.tables.iter().any(|t| t.name.eq_ignore_ascii_case(name)) || s.views.iter().any(|v| v.name.eq_ignore_ascii_case(name)) {
            return Ok(());
        }
        if s.indexes.iter().any(|i| i.name.eq_ignore_ascii_case(name)) {
            return Err(sql_err(format!("there is already an index named {name}")));
        }
        Ok(())
    }

    fn exists(&self, name: &str) -> bool {
        let s = self.own_schema();
        s.tables.iter().any(|t| t.name.eq_ignore_ascii_case(name)) || s.indexes.iter().any(|i| i.name.eq_ignore_ascii_case(name)) || s.views.iter().any(|v| v.name.eq_ignore_ascii_case(name))
    }

    pub(super) fn schema_changed(&self) -> Result<()> {
        if self.slot.get() != 0 {
            let t = self.target();
            t.bump_schema_cookie()?;
            // An attached file's rollback reads its schema again, as main's does.
            t.schema_txn.set(self.slot.get() >= 2);
            t.reload_schema()?;
            // Plans and what writing knows here may name the TEMP or attached table.
            self.db.memo.borrow_mut().clear();
            self.db.clear_plans();
            return Ok(());
        }
        self.db.bump_schema_cookie()?;
        // SQLite's DBFLAG_SchemaChange: a rollback now reads the schema again.
        self.db.schema_txn.set(true);
        self.db.reload_schema()
    }

    pub(super) fn insert_schema_row(&self, kind: &str, name: &str, table: &str, root: u32, sql: Option<&str>) -> Result<()> {
        let t = self.tree(1, false);
        let rowid = t.max_rowid()?.unwrap_or(0) + 1;
        let rec = self.encode(&[Value::Text(kind.into()), Value::Text(name.into()), Value::Text(table.into()), Value::Integer(i64::from(root)), sql.map_or(Value::Null, |s| Value::Text(s.into()))]);
        t.insert_row(rowid, &rec)
    }

    /// The rowid and values of each sqlite_schema row.
    pub(super) fn schema_rows(&self) -> Result<Vec<(i64, Vec<Value>)>> {
        let mut out = Vec::new();
        for e in Scan::new(self.pager(), self.usable.get(), 1, false) {
            let e = e?;
            out.push((e.rowid, record::decode(&e.payload, self.enc)?));
        }
        Ok(out)
    }

    fn delete_schema_rows(&self, keep: impl Fn(&[Value]) -> bool) -> Result<()> {
        let t = self.tree(1, false);
        for (rowid, v) in self.schema_rows()? {
            if !keep(&v) {
                t.delete_row(rowid)?;
            }
        }
        Ok(())
    }

    /// CREATE TABLE name AS SELECT: the table made as SQLite makes it (its CREATE TABLE text
    /// written the way SQLite's createTableStmt writes it, each column typed by the result's
    /// affinity), then the rows put in.
    fn create_table_as(&self, name: &str, if_not_exists: bool, select: &Select, params: &[Value]) -> Result<usize> {
        if self.exists(name) {
            return if if_not_exists { Ok(0) } else { Err(sql_err(format!("table {name} already exists"))) };
        }
        let plan = super::exec::compile_select(self.db, select)?;
        let (names, affs) = plan.result_columns();
        // Repeated names made unique as SQLite makes them: "x", "x:1", "x:2" ...
        let mut cols: Vec<String> = Vec::new();
        for n in names {
            let base = if n.is_empty() { "column".to_string() } else { n.clone() };
            let mut c = base.clone();
            let mut k = 0;
            while cols.iter().any(|x| x.eq_ignore_ascii_case(&c)) {
                k += 1;
                c = format!("{base}:{k}");
            }
            cols.push(c);
        }
        let ident_len = |z: &str| z.chars().count() + z.matches('"').count() + 2;
        let n = cols.iter().map(|c| ident_len(c) + 5).sum::<usize>() + ident_len(name);
        let (sep, sep2, end) = if n < 50 { ("", ",", ")") } else { ("
  ", ",
  ", "
)") };
        let mut sql = format!("CREATE TABLE {}(", ident_put(name));
        for (i, (c, a)) in cols.iter().zip(affs).enumerate() {
            sql.push_str(if i == 0 { sep } else { sep2 });
            sql.push_str(&ident_put(c));
            sql.push_str(match a {
                Some(Affinity::Text) => " TEXT",
                Some(Affinity::Numeric) => " NUM",
                Some(Affinity::Integer) => " INT",
                Some(Affinity::Real) => " REAL",
                _ => "",
            });
        }
        sql.push_str(end);
        self.create_table(name, false, &sql)?;
        self.insert(Conflict::Abort, name, &[], &InsertSource::Select(select.clone()), params)?;
        Ok(0)
    }

    fn create_table(&self, name: &str, if_not_exists: bool, sql: &str) -> Result<usize> {
        if name.to_ascii_lowercase().starts_with("sqlite_") {
            return Err(sql_err(format!("object name reserved for internal use: {name}")));
        }
        self.name_free(name, if_not_exists)?;
        if self.exists(name) {
            return Ok(0);
        }
        let def = super::parser::table_def(sql)?;
        super::tablecheck::create_table(self.db, &def)?;
        let parsed = schema::table(name.to_string(), 0, sql.to_string());
        if parsed.conflicting_clauses {
            return Err(sql_err("conflicting ON CONFLICT clauses specified"));
        }
        if let Some(why) = &parsed.unsupported {
            if parsed.columns.is_empty() {
                return Err(sql_err(format!("CREATE TABLE {name}: {why}")));
            }
        }
        let root = self.alloc_root()?;
        self.tree(root, parsed.without_rowid).init_root(root)?;
        self.insert_schema_row("table", name, name, root, Some(sql))?;
        for a in parsed.autoindexes.iter().filter(|a| !(a.pk && parsed.without_rowid)) {
            let iroot = self.alloc_root()?;
            self.tree(iroot, true).init_root(iroot)?;
            self.insert_schema_row("index", &format!("sqlite_autoindex_{name}_{}", a.n), name, iroot, None)?;
        }
        if has_word(sql, "AUTOINCREMENT") && self.own_table("sqlite_sequence").is_none() {
            let sroot = self.alloc_root()?;
            self.tree(sroot, false).init_root(sroot)?;
            self.insert_schema_row("table", "sqlite_sequence", "sqlite_sequence", sroot, Some("CREATE TABLE sqlite_sequence(name,seq)"))?;
        }
        self.schema_changed()?;
        Ok(0)
    }

    fn create_index(&self, name: &str, table: &str, unique: bool, if_not_exists: bool, sql: &str) -> Result<usize> {
        if name.to_ascii_lowercase().starts_with("sqlite_") {
            return Err(sql_err(format!("object name reserved for internal use: {name}")));
        }
        // sqlite3CreateIndex: a table or view of the name first, whatever IF NOT EXISTS says.
        let s = self.own_schema();
        if s.tables.iter().any(|t| t.name.eq_ignore_ascii_case(name)) || s.views.iter().any(|v| v.name.eq_ignore_ascii_case(name)) {
            return Err(sql_err(format!("there is already a table named {name}")));
        }
        if self.exists(name) {
            return if if_not_exists { Ok(0) } else { Err(sql_err(format!("index {name} already exists"))) };
        }
        let t = self.cached_table(table).ok_or_else(|| sql_err(format!("no such table: main.{table}")))?;
        // What resolve.c refuses in an index's terms and its WHERE.
        let (terms, filter) = index_parts(sql)?;
        let parsed = |text: &str| -> Result<Option<Expr>> {
            let Stmt::Select(s) = super::parser::parse(&format!("SELECT {text}"))? else { return Ok(None) };
            let Core::Select { cols, .. } = &s.first else { return Ok(None) };
            Ok(match cols.first() {
                Some(ResultCol::Expr(e, ..)) => Some(e.clone()),
                _ => None,
            })
        };
        for (text, _, _) in &terms {
            if let Some(e) = parsed(text)? {
                super::tablecheck::prohibited(&e, super::tablecheck::Ctx::IndexExpr)?;
            }
        }
        if let Some(e) = filter.as_deref().map(parsed).transpose()?.flatten() {
            super::tablecheck::prohibited(&e, super::tablecheck::Ctx::PartialWhere)?;
        }
        if t.without_rowid {
            return self.wr_create_index(&t, name, unique, sql);
        }
        let (cols, partial) = schema::parse_index(sql);
        let mut ix = match (cols, partial) {
            (Some(_), false) => Ix { name: name.to_string(), root: 0, cols: Vec::new(), computed: None, tail: Vec::new(), reals: Vec::new(), colls: Vec::new(), descs: Vec::new(), unique, conf: None, rank: 0 },
            _ => {
                let ix = self.computed_index(&t, name, 0, sql, unique)?;
                // Its terms must make sense for the table (an unknown column fails here).
                self.ix_key(&ix, &vec![Value::Null; t.columns.len()], 0)?;
                ix
            }
        };
        for c in schema::parse_index(sql).0.filter(|_| ix.computed.is_none()).unwrap_or_default() {
            let ci = t.columns.iter().position(|x| x.name.eq_ignore_ascii_case(&c.name)).ok_or_else(|| sql_err(format!("no such column: {}", c.name)))?;
            ix.cols.push(ci);
            ix.reals.push(t.columns[ci].affinity == Affinity::Real);
            ix.colls.push(super::convert::Coll::from_name(c.collation.as_deref().or(t.columns[ci].collation.as_deref()).unwrap_or("BINARY")).ok_or_else(|| sql_err("no such collation sequence"))?);
            ix.descs.push(c.desc);
        }
        ix.root = self.alloc_root()?;
        self.tree(ix.root, true).init_root(ix.root)?;
        self.insert_schema_row("index", name, &t.name, ix.root, Some(sql))?;
        // Fill it from the table's rows in sorted index order so B-tree insertions stay sequential
        // on the rightmost index leaf (`IxHint`).
        if ix.computed.is_none() && t.columns.iter().all(|c| c.generated.is_none()) {
            let mut wanted = vec![false; t.storage.len()];
            for &ci in &ix.cols {
                if let Some(pos) = t.storage.iter().position(|&sc| sc == ci) {
                    wanted[pos] = true;
                }
            }
            let real_cols: Vec<usize> = ix.cols.iter().copied().filter(|&ci| t.columns[ci].affinity == Affinity::Real).collect();
            let mut vals: Vec<Value> = vec![Value::Null; t.columns.len()];
            let mut scratch_ix: Vec<u8> = Vec::with_capacity(128);
            let mut ix_bytes: Vec<u8> = Vec::new();
            let mut spans: Vec<(u32, u32, u32, bool)> = Vec::new();
            let mut scan = Scan::new(self.pager(), self.usable.get(), t.root, false);
            while let Some((rowid, payload)) = scan.next_row()? {
                for &ci in &ix.cols {
                    vals[ci] = Value::Null;
                }
                let n = record::each_raw(payload, |k, v| {
                    if wanted.get(k).copied().unwrap_or(false) {
                        let col = t.storage[k];
                        match v {
                            record::Raw::Null => vals[col] = Value::Null,
                            record::Raw::Int(i) => vals[col] = Value::Integer(i),
                            record::Raw::Real(r) => vals[col] = Value::Real(r),
                            record::Raw::Text(b) => vals[col] = Value::Text(record::text(b, self.enc)),
                            record::Raw::Blob(b) => vals[col] = Value::Blob(b.to_vec()),
                        }
                    }
                    true
                })?;
                for (pos, &col) in t.storage.iter().enumerate().skip(n) {
                    if wanted[pos] {
                        let cdef = &t.columns[col];
                        if cdef.default_unreadable {
                            return Err(Error::Unsupported(format!("column {} of {} has a DEFAULT this stage can't compute", cdef.name, t.name)));
                        }
                        vals[col] = cdef.default.clone().unwrap_or(Value::Null);
                    }
                }
                if let Some(a) = t.rowid_alias {
                    vals[a] = Value::Integer(rowid);
                }
                for &ci in &real_cols {
                    if let Value::Integer(i) = vals[ci] {
                        vals[ci] = Value::Real(i as f64);
                    }
                }
                let has_null = unique && ix.cols.iter().any(|&ci| matches!(vals[ci], Value::Null));
                let r_val = Value::Integer(rowid);
                let k = ix.cols.len();
                let ea = record::encode_cell_buf(k + 1, |m| if m < k { &vals[ix.cols[m]] } else { &r_val }, self.enc, self.small_ints.get(), None, &|m| ix.reals.get(m).copied().unwrap_or(false), &mut scratch_ix);
                let cs = ix_bytes.len() as u32;
                ix_bytes.extend_from_slice(&scratch_ix);
                spans.push((cs, cs + ea as u32, ix_bytes.len() as u32, has_null));
            }
            drop(scan);
            spans.sort_unstable_by(|&(_, es1, ce1, _), &(_, es2, ce2, _)| {
                cmp_entries(&ix_bytes[es1 as usize..ce1 as usize], &ix_bytes[es2 as usize..ce2 as usize], &ix.colls, &ix.descs, self.enc).unwrap_or(Ordering::Equal)
            });
            if unique {
                let k = ix.cols.len();
                for w in spans.windows(2) {
                    if !w[0].3 && !w[1].3 && cmp_prefix(&ix_bytes[w[0].1 as usize..w[0].2 as usize], &ix_bytes[w[1].1 as usize..w[1].2 as usize], k, &ix.colls, &ix.descs, self.enc)? == Ordering::Equal {
                        return Err(sql_err(format!("UNIQUE constraint failed: {}", self.ix_cols(&t, &ix))));
                    }
                }
            }
            let hint = std::cell::Cell::new(IxHint::default());
            for &(cs, es, ce, _) in &spans {
                self.insert_ix_cell_hinted(&ix, &ix_bytes[cs as usize..ce as usize], (es - cs) as usize, &hint)?;
            }
        } else {
            let rows: Vec<(i64, Vec<Value>)> = {
                let mut v = Vec::new();
                for e in Scan::new(self.pager(), self.usable.get(), t.root, false) {
                    let e = e?;
                    v.push((e.rowid, assemble(&t, e.rowid, record::decode(&e.payload, self.enc)?)?.values));
                }
                v
            };
            for (rowid, vals) in rows {
                if unique {
                    let Some(key) = self.ix_key(&ix, &vals, rowid)? else {
                        continue;
                    };
                    if !self.conflicts(&ix, &key, None)?.is_empty() {
                        return Err(sql_err(format!("UNIQUE constraint failed: {}", self.ix_cols(&t, &ix))));
                    }
                }
                self.add_entry(&ix, &vals, rowid)?;
            }
        }
        self.schema_changed()?;
        Ok(0)
    }

    /// REINDEX (lang_reindex.html): each index named, made again from its table's rows. With
    /// the collations all built in, a sound file comes out as it was; a damaged index is mended.
    fn reindex(&self, name: Option<&str>) -> Result<usize> {
        let s = self.own_schema();
        let coll = name.is_some_and(|n| ["binary", "nocase", "rtrim"].contains(&n.to_ascii_lowercase().as_str()));
        let wanted: Vec<(String, String)> = match name {
            None => s.indexes.iter().map(|i| (i.table.clone(), i.name.clone())).collect(),
            Some(_) if coll => s.indexes.iter().map(|i| (i.table.clone(), i.name.clone())).collect(),
            Some(n) => {
                if let Some(i) = s.indexes.iter().find(|i| i.name.eq_ignore_ascii_case(n)) {
                    vec![(i.table.clone(), i.name.clone())]
                } else if s.tables.iter().any(|t| t.name.eq_ignore_ascii_case(n)) {
                    s.indexes.iter().filter(|i| i.table.eq_ignore_ascii_case(n)).map(|i| (i.table.clone(), i.name.clone())).collect()
                } else {
                    return Err(sql_err("unable to identify the object to be reindexed"));
                }
            }
        };
        for (table, ix_name) in wanted {
            let Some(t) = self.own_table(&table) else { continue };
            // WITHOUT ROWID tables: their entries are kept right by every write, and no
            // collation can change; left as they are.
            if t.without_rowid || t.unsupported.is_some() {
                continue;
            }
            let ixs = self.indexes(&t)?;
            let Some(ix) = ixs.iter().find(|i| i.name.eq_ignore_ascii_case(&ix_name)) else { continue };
            self.tree(ix.root, true).clear()?;
            let mut rows = Vec::new();
            for e in Scan::new(self.pager(), self.usable.get(), t.root, false) {
                let e = e?;
                rows.push((e.rowid, assemble(&t, e.rowid, record::decode(&e.payload, self.enc)?)?.values));
            }
            for (rowid, mut vals) in rows {
                self.fill_generated(&t, &mut vals)?;
                self.add_entry(ix, &vals, rowid)?;
            }
        }
        Ok(0)
    }

    fn drop(&self, kind: DropKind, name: &str, if_exists: bool) -> Result<usize> {
        let missing = |what: &str| if if_exists { Ok(0) } else { Err(sql_err(format!("no such {what}: {name}"))) };
        match kind {
            DropKind::Table => {
                self.drop_refused(name, false)?;
                let Some(t) = self.cached_table(name) else { return missing("table") };
                if t.name.to_ascii_lowercase().starts_with("sqlite_") && !may_drop(&t.name) {
                    return Err(sql_err(format!("table {} may not be dropped", t.name)));
                }
                self.fk_before_drop(&t.name)?;
                // The table's own database's indexes (a TEMP table's are in the temporary one).
                let s = self.own_schema();
                let mut freed = Vec::new();
                for ix in s.indexes.iter().filter(|i| i.table.eq_ignore_ascii_case(&t.name) && i.root > 0) {
                    self.tree(ix.root, true).free_all()?;
                    freed.push(ix.root);
                }
                if t.root > 0 {
                    self.tree(t.root, t.without_rowid).free_all()?;
                    freed.push(t.root);
                }
                let tn = t.name.clone();
                self.delete_schema_rows(|v| !matches!(v.get(2), Some(Value::Text(x)) if x.eq_ignore_ascii_case(&tn)))?;
                self.roots_freed(freed)?;
                if let Some(seq) = self.own_table("sqlite_sequence") {
                    let st = self.tree(seq.root, false);
                    let mut gone = Vec::new();
                    for e in Scan::new(self.pager(), self.usable.get(), seq.root, false) {
                        let e = e?;
                        if matches!(record::decode(&e.payload, self.enc)?.first(), Some(Value::Text(x)) if x.eq_ignore_ascii_case(&tn)) {
                            gone.push(e.rowid);
                        }
                    }
                    for r in gone {
                        st.delete_row(r)?;
                    }
                }
            }
            DropKind::Index => {
                let Some(ix) = self.cached_index(name) else { return missing("index") };
                if ix.sql.is_none() {
                    return Err(sql_err("index associated with UNIQUE or PRIMARY KEY constraint cannot be dropped"));
                }
                self.tree(ix.root, true).free_all()?;
                let n = ix.name.clone();
                self.delete_schema_rows(|v| !(matches!(v.first(), Some(Value::Text(k)) if k == "index") && matches!(v.get(1), Some(Value::Text(x)) if x.eq_ignore_ascii_case(&n))))?;
                self.roots_freed(vec![ix.root])?;
            }
            DropKind::View | DropKind::Trigger => {
                if kind == DropKind::View {
                    self.drop_refused(name, true)?;
                }
                let k = if kind == DropKind::View { "view" } else { "trigger" };
                let found = self.schema_rows()?.iter().any(|(_, v)| matches!(v.first(), Some(Value::Text(x)) if x == k) && matches!(v.get(1), Some(Value::Text(x)) if x.eq_ignore_ascii_case(name)));
                if !found {
                    return missing(k);
                }
                self.delete_schema_rows(|v| !(matches!(v.first(), Some(Value::Text(x)) if x == k) && matches!(v.get(1), Some(Value::Text(x)) if x.eq_ignore_ascii_case(name))))?;
                if kind == DropKind::View {
                    // Its INSTEAD OF triggers go with it.
                    self.delete_schema_rows(|v| !(matches!(v.first(), Some(Value::Text(x)) if x == "trigger") && matches!(v.get(2), Some(Value::Text(x)) if x.eq_ignore_ascii_case(name))))?;
                }
            }
        }
        self.schema_changed()?;
        Ok(0)
    }

    /// sqlite3DropTable's refusals: the schema table (or another sqlite_ table but the stat
    /// ones), DROP VIEW of a table, DROP TABLE of a view - also under IF EXISTS.
    fn drop_refused(&self, name: &str, view: bool) -> Result<()> {
        let n = name.to_ascii_lowercase();
        if matches!(n.as_str(), "sqlite_master" | "sqlite_schema") {
            return Err(sql_err("table sqlite_master may not be dropped"));
        }
        if matches!(n.as_str(), "sqlite_temp_master" | "sqlite_temp_schema") {
            return Err(sql_err("table sqlite_temp_master may not be dropped"));
        }
        let table = self.cached_table(name);
        if let Some(t) = &table {
            if t.name.to_ascii_lowercase().starts_with("sqlite_") && !may_drop(&t.name) {
                return Err(sql_err(format!("table {} may not be dropped", t.name)));
            }
            if view {
                return Err(sql_err(format!("use DROP TABLE to delete table {}", t.name)));
            }
            return Ok(());
        }
        if !view {
            if let Some(v) = self.db.cached_views().iter().find(|v| v.name.eq_ignore_ascii_case(name)) {
                return Err(sql_err(format!("use DROP VIEW to delete view {}", v.name)));
            }
        }
        Ok(())
    }

    fn add_column(&self, table: &str, column: &str) -> Result<usize> {
        self.alter_refused(table, "add column")?;
        let t = self.cached_table(table).ok_or_else(|| sql_err(format!("no such table: {table}")))?;
        // SQLITE_MAX_COLUMN, as SQLite's ALTER finds it adding the column to its copy of the table.
        if t.columns.len() >= super::parser::MAX_COLUMN {
            return Err(sql_err(format!("too many columns on sqlite_altertab_{}", t.name)));
        }
        let toks = tokenize(&t.sql)?;
        let open = toks.iter().position(|x| x.k == K::Op && x.text == "(").ok_or_else(|| sql_err("the table's CREATE TABLE has no column list"))?;
        // Where SQLite puts the new column (sqlite3EndTable's addColOffset): at the comma before
        // the table's constraints, or at the closing parenthesis when it has none - the text
        // around it kept as it was, so the file's schema reads as SQLite would have written it.
        let mut depth = 0;
        let mut at = None;
        for (i, x) in toks.iter().enumerate().skip(open) {
            if x.k == K::Op && x.text == "(" {
                depth += 1;
            } else if x.k == K::Op && x.text == ")" {
                depth -= 1;
                if depth == 0 {
                    at = Some(x.start);
                    break;
                }
            } else if depth == 1 && x.k == K::Op && x.text == "," {
                let next = toks.get(i + 1).filter(|n| n.k == K::Word).map(|n| n.text.to_ascii_uppercase());
                if matches!(next.as_deref(), Some("CONSTRAINT" | "PRIMARY" | "UNIQUE" | "CHECK" | "FOREIGN")) {
                    at = Some(x.start);
                    break;
                }
            }
        }
        let at = at.ok_or_else(|| sql_err("the table's column list is not closed"))?;
        let new_sql = format!("{}, {}{}", &t.sql[..at], column, &t.sql[at..]);
        let nt = schema::table(t.name.clone(), t.root, new_sql.clone());
        let Some(c) = nt.columns.last().filter(|_| nt.columns.len() == t.columns.len() + 1) else {
            return Err(sql_err(format!("near \"{column}\": syntax error")));
        };
        // The new column read as CREATE TABLE's checks read it: what SQLite finds while it
        // parses the column (sqlite3AddDefaultValue, sqlite3AddCollateType, sqlite3AddGenerated)
        // comes first; what it finds when it reads the new schema back (a CHECK's or a
        // generated column's expression) comes after sqlite3AlterFinishAddColumn's own checks,
        // as "error in table t after add column: ...".
        let mut late: Option<String> = None;
        {
            if let Ok(def) = super::parser::table_def(&new_sql) {
                if let Err(e) = super::tablecheck::create_table(self.db, &def) {
                    let m = e.to_string().trim_start_matches("SQL error: ").to_string();
                    let early = ["default value of column", "no such collation sequence", "error in generated column", "cannot use DEFAULT", "duplicate column name", "AUTOINCREMENT", "generated columns cannot"];
                    if early.iter().any(|p| m.starts_with(p)) || !matches!(e, Error::Sql(_)) {
                        return Err(e);
                    }
                    late = Some(format!("error in table {} after add column: {m}", t.name));
                }
            }
        }
        if c.primary_key {
            return Err(sql_err("Cannot add a PRIMARY KEY column"));
        }
        if nt.uniques.len() > t.uniques.len() {
            return Err(sql_err("Cannot add a UNIQUE column"));
        }
        if t.columns.iter().any(|x| x.name.eq_ignore_ascii_case(&c.name)) {
            return Err(sql_err(format!("duplicate column name: {}", c.name)));
        }
        // sqlite3AlterFinishAddColumn's rules, each one only refusing when the table has a row
        // (sqlite3ErrorIfNotEmpty), in its order. A DEFAULT of a literal NULL is none.
        let has_rows = crate::file::btree::Scan::new(self.db_of(&t).pager(), self.usable.get(), t.root, t.without_rowid).next().is_some();
        if has_rows {
            if c.generated.is_none() {
                let dflt = c.default_unreadable || c.default.as_ref().is_some_and(|v| !matches!(v, Value::Null));
                if self.db.fk_on.get() && nt.foreign_keys.len() > t.foreign_keys.len() && dflt {
                    return Err(sql_err("Cannot add a REFERENCES column with non-NULL default value"));
                }
                if c.not_null && !dflt {
                    return Err(sql_err("Cannot add a NOT NULL column with default value NULL"));
                }
                if c.default_unreadable {
                    return Err(sql_err("Cannot add a column with non-constant default"));
                }
            } else if c.generated == Some(schema::Generated::Stored) {
                return Err(sql_err("cannot add a STORED column"));
            }
        }
        if let Some(m) = late {
            return Err(sql_err(m));
        }
        let st = self.tree(1, false);
        for (rowid, mut v) in self.schema_rows()? {
            if matches!(v.first(), Some(Value::Text(k)) if k == "table") && matches!(v.get(1), Some(Value::Text(x)) if x.eq_ignore_ascii_case(&t.name)) {
                v[4] = Value::Text(new_sql.clone());
                st.insert_row(rowid, &self.encode(&v))?;
            }
        }
        self.schema_changed()?;
        // sqlite3AlterFinishAddColumn: with a CHECK on the table, a generated NOT NULL column or
        // a STRICT table, the rows are checked against the new definition by quick_check, the
        // first thing it finds refused in its words (the statement then undone).
        if !checks_of(&new_sql).is_empty() || (c.not_null && c.generated.is_some()) || nt.strict {
            let r = super::integrity::check(self.db, Some(&format!("'{}'", t.name.replace('\'', "''"))), true)?;
            for row in &r.rows {
                let Some(Value::Text(m)) = row.first() else { continue };
                let msg = if m.starts_with("CHECK") {
                    "CHECK constraint failed"
                } else if m.starts_with("non-") && m.contains(" value in") {
                    "type mismatch on DEFAULT"
                } else if m.starts_with("NULL") {
                    "NOT NULL constraint failed"
                } else {
                    continue;
                };
                return Err(sql_err(msg));
            }
        }
        Ok(0)
    }

    // ------------------------------------------------------------ rows

    fn info(&self, name: &str) -> Result<std::rc::Rc<Info>> {
        // Lower-cased only when it has capitals: no new string for every statement otherwise.
        let lower: std::borrow::Cow<str> = if name.bytes().any(|b| b.is_ascii_uppercase()) { name.to_ascii_lowercase().into() } else { name.into() };
        // A TEMP table hides a table of the file with its name: kept apart.
        // A TEMP table hides a table of the file with its name, and an attached file's table is
        // another than main's of its name: each kept apart by its slot.
        let key: std::borrow::Cow<str> = match self.table_rc(name).map_or(0, |t| t.db) {
            0 => lower,
            1 => format!("temp.{lower}").into(),
            k => format!("{k}.{lower}").into(),
        };
        if let Some(i) = self.db.memo.borrow().get(key.as_ref()).cloned() {
            if let Ok(i) = i.downcast::<Info>() {
                return Ok(i);
            }
        }
        let t = self.writable_table(name)?;
        let ixs = self.indexes(&t)?;
        // The order SQLite checks the uniqueness constraints in: its list of the table's
        // indexes, the newest first, those whose ON CONFLICT is REPLACE moved to the end
        // (sqlite3CreateIndex). A WITHOUT ROWID table's key is one of them.
        let pk = if t.without_rowid { t.autoindexes.iter().find(|a| a.pk) } else { None };
        let replace = |c: Option<Conflict>| c == Some(Conflict::Replace);
        let mut order: Vec<(usize, bool, Option<Ix>)> = ixs.into_iter().map(|ix| (ix.rank, replace(ix.conf), Some(ix))).collect();
        if let Some(a) = pk {
            order.push((a.n, replace(a.on_conflict), None));
        }
        order.sort_by(|a, b| b.0.cmp(&a.0));
        order.sort_by_key(|e| e.1);
        let pk_at = order.iter().position(|e| e.2.is_none()).unwrap_or(0);
        let ixs: Vec<Ix> = order.into_iter().filter_map(|e| e.2).collect();
        let other = |c: &Option<Conflict>| c.is_some_and(|c| c != Conflict::Abort);
        let clauses = other(&t.key_conflict) || t.columns.iter().any(|c| other(&c.not_null_conflict)) || t.autoindexes.iter().any(|a| other(&a.on_conflict));
        let info = std::rc::Rc::new(Info { autoinc: has_word(&t.sql, "AUTOINCREMENT"), checks: checks_of(&t.sql), pk_at, pk_conf: pk.and_then(|a| a.on_conflict), clauses, ixs, t });
        self.db.memo.borrow_mut().insert(key.into_owned(), info.clone());
        Ok(info)
    }

    fn writable_table(&self, name: &str) -> Result<Table> {
        if let Some((schema, n)) = split_qualified(name) {
            return Err(sql_err(format!("no such table: {schema}.{n}")));
        }
        let t = self.cached_table(name).ok_or_else(|| sql_err(format!("no such table: {name}")))?;
        if let Some(why) = &t.unsupported {
            return Err(Error::Unsupported(format!("table {}: {why}", t.name)));
        }
        Ok(t)
    }

    pub(super) fn indexes_pub(&self, t: &Table) -> Result<Vec<Ix>> {
        self.indexes(t)
    }

    pub(super) fn ix_key_pub(&self, ix: &Ix, vals: &[Value], rowid: i64) -> Result<Option<Vec<Value>>> {
        self.ix_key(ix, vals, rowid)
    }

    pub(super) fn ix_root(&self, ix: &Ix) -> u32 {
        ix.root
    }

    pub(super) fn ix_name<'i>(&self, ix: &'i Ix) -> &'i str {
        &ix.name
    }

    fn indexes(&self, t: &Table) -> Result<Vec<Ix>> {
        let mut out = self.indexes_plain(t)?;
        if t.without_rowid {
            let wr = self.wr(t)?;
            for ix in &mut out {
                self.wr_tail(t, &wr, ix)?;
            }
        }
        Ok(out)
    }

    fn indexes_plain(&self, t: &Table) -> Result<Vec<Ix>> {
        let mut out = Vec::new();
        for (pos, ix) in self.db.schema_of_table(t).indexes.iter().filter(|i| i.table.eq_ignore_ascii_case(&t.name) && i.root > 0).enumerate() {
            if let (Some(sql), true) = (&ix.sql, ix.partial || ix.columns.is_none()) {
                let unique = sql.trim_start().to_ascii_uppercase().starts_with("CREATE UNIQUE");
                let mut c = self.computed_index(t, &ix.name, ix.root, sql, unique)?;
                c.rank = 1_000_000 + pos;
                out.push(c);
                continue;
            }
            let auto = if ix.sql.is_none() { t.autoindex(&ix.name) } else { None };
            let (names, descs, colls_named): (Vec<String>, Vec<bool>, Vec<Option<String>>) = match &ix.columns {
                Some(cs) => (cs.iter().map(|c| c.name.clone()).collect(), cs.iter().map(|c| c.desc).collect(), cs.iter().map(|c| c.collation.clone()).collect()),
                None if ix.sql.is_none() => {
                    let a = t.autoindex(&ix.name).ok_or_else(|| Error::Unsupported(format!("index {}: its columns aren't known", ix.name)))?;
                    (a.columns.iter().map(|c| c.name.clone()).collect(), a.columns.iter().map(|c| c.desc).collect(), a.columns.iter().map(|c| c.collation.clone()).collect())
                }
                None => return Err(Error::Unsupported(format!("table {} has an index on an expression ({}), which this stage doesn't keep", t.name, ix.name))),
            };
            let mut cols = Vec::new();
            let mut colls = Vec::new();
            for (name, cn) in names.iter().zip(&colls_named) {
                let ci = t.columns.iter().position(|c| c.name.eq_ignore_ascii_case(name)).ok_or_else(|| Error::Unsupported(format!("index {}", ix.name)))?;
                cols.push(ci);
                colls.push(Coll::from_name(cn.as_deref().or(t.columns[ci].collation.as_deref()).unwrap_or("BINARY")).unwrap_or(Coll::Binary));
            }
            let unique = ix.sql.as_deref().is_none_or(|s| s.to_ascii_uppercase().starts_with("CREATE UNIQUE"));
            let reals = cols.iter().map(|&c| t.columns[c].affinity == Affinity::Real).collect();
            let (conf, rank) = match auto {
                Some(a) => (a.on_conflict, a.n),
                None => (unique.then_some(Conflict::Abort), 1_000_000 + pos),
            };
            out.push(Ix { name: ix.name.clone(), root: ix.root, cols, computed: None, tail: Vec::new(), reals, colls, descs, unique, conf, rank });
        }
        Ok(out)
    }

    /// An index on expressions, or a partial one, from its CREATE INDEX.
    fn computed_index(&self, t: &Table, name: &str, root: u32, sql: &str, unique: bool) -> Result<Ix> {
        let (terms, filter) = index_parts(sql)?;
        let col_of = |text: &str| -> Option<usize> {
            let toks = tokenize(text).ok()?;
            let [one] = toks.iter().filter(|x| x.k != K::End).collect::<Vec<_>>()[..] else { return None };
            if !matches!(one.k, K::Word | K::Quoted) {
                return None;
            }
            t.columns.iter().position(|c| c.name.eq_ignore_ascii_case(&one.text))
        };
        let mut reals = Vec::new();
        let mut colls = Vec::new();
        let mut descs = Vec::new();
        let mut exprs = Vec::new();
        for (text, coll, desc) in &terms {
            let col = col_of(text);
            reals.push(col.is_some_and(|c| t.columns[c].affinity == Affinity::Real));
            let named = coll.as_deref().or(col.and_then(|c| t.columns[c].collation.as_deref())).unwrap_or("BINARY");
            colls.push(Coll::from_name(named).ok_or_else(|| sql_err(format!("no such collation sequence: {named}")))?);
            descs.push(*desc);
            exprs.push(text.clone());
        }
        if let Some(f) = &filter {
            exprs.push(format!("({f})"));
        }
        let cols: Vec<String> = t.columns.iter().map(|c| quote(&c.name)).collect();
        let mut inner: Vec<String> = cols.iter().enumerate().map(|(i, c)| format!("?{} AS {c}", i + 1)).collect();
        let free: Vec<&str> = ["rowid", "oid", "_rowid_"].into_iter().filter(|n| !t.columns.iter().any(|c| c.name.eq_ignore_ascii_case(n))).collect();
        for (k, n) in free.iter().enumerate() {
            inner.push(format!("?{} AS {n}", cols.len() + 1 + k));
        }
        let select = format!("SELECT {} FROM (SELECT {}) AS {}", exprs.join(", "), inner.join(", "), quote(&t.name));
        let computed = Computed { sql: select, partial: filter.is_some(), rowids: free.len(), terms: terms.iter().map(|(t, _, _)| t.clone()).collect() };
        Ok(Ix { name: name.to_string(), root, cols: Vec::new(), computed: Some(Rc::new(computed)), tail: Vec::new(), reals, colls, descs, unique, conf: unique.then_some(Conflict::Abort), rank: 0 })
    }

    /// An index's key for a row: its columns' values, or (an index on expressions, a partial
    /// index) worked out from the row. None: a partial index leaves the row out.
    fn ix_key(&self, ix: &Ix, vals: &[Value], rowid: i64) -> Result<Option<Vec<Value>>> {
        let Some(c) = &ix.computed else { return Ok(Some(ix.cols.iter().map(|&k| vals[k].clone()).collect())) };
        let mut params = vals.to_vec();
        params.extend(std::iter::repeat_n(Value::Integer(rowid), c.rowids));
        let stmts = parsed(self.db, &c.sql)?;
        let Some(Stmt::Select(sel)) = stmts.first() else { return Err(sql_err("an index's terms")) };
        let mut rows = super::exec::select_rows(self.db, sel, &params)?;
        let mut key = rows.pop().ok_or_else(|| sql_err("an index's terms gave no row"))?;
        if c.partial {
            let take = key.pop().unwrap_or(Value::Null);
            if truth(&take) != Some(true) {
                return Ok(None);
            }
        }
        Ok(Some(key))
    }

    fn ix_cols(&self, t: &Table, ix: &Ix) -> String {
        // SQLite names the columns, or for an index on expressions the index itself.
        if let Some(c) = &ix.computed {
            let plain = |text: &String| t.columns.iter().find(|c| c.name.eq_ignore_ascii_case(text.trim_matches('"'))).map(|c| c.name.clone());
            return match c.terms.iter().map(plain).collect::<Option<Vec<_>>>() {
                Some(names) => names.iter().map(|n| format!("{}.{n}", t.name)).collect::<Vec<_>>().join(", "),
                None => format!("index '{}'", ix.name),
            };
        }
        ix.cols.iter().map(|&c| format!("{}.{}", t.name, t.columns[c].name)).collect::<Vec<_>>().join(", ")
    }

    fn entry(&self, key: &[Value], ix: &Ix, rowid: i64) -> Vec<u8> {
        let r = Value::Integer(rowid);
        let k = key.len();
        record::encode_fields(k + 1, |i| if i < k { &key[i] } else { &r }, self.enc, self.small_ints.get(), &|i| ix.reals.get(i).copied().unwrap_or(false))
    }

    fn insert_ix_cell_hinted(&self, ix: &Ix, cell: &[u8], at: usize, hint: &std::cell::Cell<IxHint>) -> Result<()> {
        let e = &cell[at..];
        let enc = self.enc;
        let ep = e.as_ptr();
        if ix.cols.len() + 1 <= 8 && ix.computed.is_none() {
            let mut pbuf = [record::Raw::Null; 8];
            let mut pn = 0;
            for item in record::RawIter::new(e)? {
                pbuf[pn] = item?;
                pn += 1;
            }
            let probe = &pbuf[..pn];
            let cmp = |a: &[u8], b: &[u8]| if b.as_ptr() == ep { cmp_unpacked(a, probe, &ix.colls, &ix.descs, enc) } else { cmp_entries(a, b, &ix.colls, &ix.descs, enc) };
            return self.tree(ix.root, true).insert_entry_hinted(Some(cell), e, &cmp, hint);
        }
        let probe: Vec<record::Raw> = record::RawIter::new(e)?.collect::<Result<_>>()?;
        let cmp = |a: &[u8], b: &[u8]| if b.as_ptr() == ep { cmp_unpacked(a, &probe, &ix.colls, &ix.descs, enc) } else { cmp_entries(a, b, &ix.colls, &ix.descs, enc) };
        self.tree(ix.root, true).insert_entry_hinted(Some(cell), e, &cmp, hint)
    }

    fn delete_ix_entry_hinted(&self, ix: &Ix, e: &[u8], hint: &std::cell::Cell<IxHint>) -> Result<()> {
        let enc = self.enc;
        let ep = e.as_ptr();
        if ix.cols.len() + 1 <= 8 && ix.computed.is_none() {
            let mut pbuf = [record::Raw::Null; 8];
            let mut pn = 0;
            for item in record::RawIter::new(e)? {
                pbuf[pn] = item?;
                pn += 1;
            }
            let probe = &pbuf[..pn];
            let cmp = |a: &[u8], b: &[u8]| if b.as_ptr() == ep { cmp_unpacked(a, probe, &ix.colls, &ix.descs, enc) } else { cmp_entries(a, b, &ix.colls, &ix.descs, enc) };
            self.tree(ix.root, true).delete_entry_hinted(e, &cmp, hint)?;
            return Ok(());
        }
        let probe: Vec<record::Raw> = record::RawIter::new(e)?.collect::<Result<_>>()?;
        let cmp = |a: &[u8], b: &[u8]| if b.as_ptr() == ep { cmp_unpacked(a, &probe, &ix.colls, &ix.descs, enc) } else { cmp_entries(a, b, &ix.colls, &ix.descs, enc) };
        self.tree(ix.root, true).delete_entry_hinted(e, &cmp, hint)?;
        Ok(())
    }

    fn insert_ix_cell(&self, ix: &Ix, cell: &[u8], at: usize) -> Result<()> {
        let e = &cell[at..];
        let enc = self.enc;
        if ix.cols.len() + 1 <= 8 && ix.computed.is_none() {
            let mut pbuf = [record::Raw::Null; 8];
            let mut pn = 0;
            for item in record::RawIter::new(e)? {
                pbuf[pn] = item?;
                pn += 1;
            }
            let probe = &pbuf[..pn];
            return self.tree(ix.root, true).insert_entry_by(Some(cell), e, |a: &[u8]| cmp_unpacked(a, probe, &ix.colls, &ix.descs, enc));
        }
        let probe: Vec<record::Raw> = record::RawIter::new(e)?.collect::<Result<_>>()?;
        self.tree(ix.root, true).insert_entry_by(Some(cell), e, |a: &[u8]| cmp_unpacked(a, &probe, &ix.colls, &ix.descs, enc))
    }

    fn delete_ix_entry(&self, ix: &Ix, e: &[u8]) -> Result<()> {
        let enc = self.enc;
        let ep = e.as_ptr();
        if ix.cols.len() + 1 <= 8 && ix.computed.is_none() {
            let mut pbuf = [record::Raw::Null; 8];
            let mut pn = 0;
            for item in record::RawIter::new(e)? {
                pbuf[pn] = item?;
                pn += 1;
            }
            let probe = &pbuf[..pn];
            let cmp = |a: &[u8], b: &[u8]| if b.as_ptr() == ep { cmp_unpacked(a, probe, &ix.colls, &ix.descs, enc) } else { cmp_entries(a, b, &ix.colls, &ix.descs, enc) };
            self.tree(ix.root, true).delete_entry(e, &cmp)?;
            return Ok(());
        }
        let probe: Vec<record::Raw> = record::RawIter::new(e)?.collect::<Result<_>>()?;
        let cmp = |a: &[u8], b: &[u8]| if b.as_ptr() == ep { cmp_unpacked(a, &probe, &ix.colls, &ix.descs, enc) } else { cmp_entries(a, b, &ix.colls, &ix.descs, enc) };
        self.tree(ix.root, true).delete_entry(e, &cmp)?;
        Ok(())
    }

    fn add_entry(&self, ix: &Ix, vals: &[Value], rowid: i64) -> Result<()> {
        if ix.computed.is_none() {
            let r = Value::Integer(rowid);
            let k = ix.cols.len();
            let mut cell = self.ix_buf.borrow_mut();
            let at = record::encode_cell_buf(k + 1, |i| if i < k { &vals[ix.cols[i]] } else { &r }, self.enc, self.small_ints.get(), None, &|i| ix.reals.get(i).copied().unwrap_or(false), &mut cell);
            if self.enc == TextEncoding::Utf8 && k < 8 {
                let mut pbuf = [record::Raw::Null; 8];
                for i in 0..k {
                    pbuf[i] = val_to_raw_utf8(&vals[ix.cols[i]], ix.reals.get(i).copied().unwrap_or(false));
                }
                pbuf[k] = record::Raw::Int(rowid);
                let probe = &pbuf[..k + 1];
                let enc = self.enc;
                return self.tree(ix.root, true).insert_entry_by(Some(&cell), &cell[at..], |a: &[u8]| cmp_unpacked(a, probe, &ix.colls, &ix.descs, enc));
            }
            return self.insert_ix_cell(ix, &cell, at);
        }
        let Some(key) = self.ix_key(ix, vals, rowid)? else { return Ok(()) };
        let r = Value::Integer(rowid);
        let k = key.len();
        let (cell, at) = record::encode_cell(k + 1, |i| if i < k { &key[i] } else { &r }, self.enc, self.small_ints.get(), None, &|i| ix.reals.get(i).copied().unwrap_or(false));
        self.insert_ix_cell(ix, &cell, at)
    }

    fn remove_entry(&self, ix: &Ix, vals: &[Value], rowid: i64) -> Result<()> {
        if ix.computed.is_none() {
            let r = Value::Integer(rowid);
            let k = ix.cols.len();
            let mut cell = self.ix_buf.borrow_mut();
            let at = record::encode_cell_buf(k + 1, |i| if i < k { &vals[ix.cols[i]] } else { &r }, self.enc, self.small_ints.get(), None, &|i| ix.reals.get(i).copied().unwrap_or(false), &mut cell);
            return self.delete_ix_entry(ix, &cell[at..]);
        }
        let Some(key) = self.ix_key(ix, vals, rowid)? else { return Ok(()) };
        let e = self.entry(&key, ix, rowid);
        self.delete_ix_entry(ix, &e)
    }

    /// Rows of a unique index whose key equals `key` (a NULL in it never conflicts).
    fn conflicts(&self, ix: &Ix, key: &[Value], except: Option<i64>) -> Result<Vec<i64>> {
        if key.iter().any(|v| matches!(v, Value::Null)) {
            return Ok(Vec::new());
        }
        let enc = self.enc;
        let prefix = |p: &[u8]| -> Result<Ordering> {
            let v = record::decode(p, enc)?;
            for (i, k) in key.iter().enumerate() {
                let Some(x) = v.get(i) else { return Ok(Ordering::Less) };
                let mut o = compare(x, k, ix.colls[i]);
                if ix.descs[i] {
                    o = o.reverse();
                }
                if o != Ordering::Equal {
                    return Ok(o);
                }
            }
            Ok(Ordering::Equal)
        };
        let mut scan = Scan::new(self.pager(), self.usable.get(), ix.root, true);
        scan.seek_index(&prefix)?;
        let mut out = Vec::new();
        for e in scan {
            let e = e?;
            if prefix(&e.payload)? != Ordering::Equal {
                break;
            }
            if let Some(Value::Integer(r)) = record::decode(&e.payload, enc)?.last() {
                if Some(*r) != except {
                    out.push(*r);
                }
            }
        }
        Ok(out)
    }

    pub(super) fn read_row(&self, t: &Table, rowid: i64) -> Result<Option<Vec<Value>>> {
        match Scan::new(self.pager(), self.usable.get(), t.root, false).lookup(rowid)? {
            Some(e) => {
                let mut v = assemble(t, rowid, record::decode(&e.payload, self.enc)?)?.values;
                self.fill_generated(t, &mut v)?;
                Ok(Some(v))
            }
            None => Ok(None),
        }
    }

    fn delete_full(&self, t: &Table, ixs: &[Ix], rowid: i64) -> Result<bool> {
        let Some(vals) = self.read_row(t, rowid)? else { return Ok(false) };
        self.delete_with(t, ixs, rowid, &vals)
    }

    /// Deletes a row whose values are known (its index entries go with it), with its foreign
    /// keys' checks before and actions after.
    fn delete_with(&self, t: &Table, ixs: &[Ix], rowid: i64, vals: &[Value]) -> Result<bool> {
        let pending = self.fk_delete(t, vals, rowid)?;
        for ix in ixs {
            self.remove_entry(ix, vals, rowid)?;
        }
        let done = self.tree(t.root, false).delete_row(rowid)?;
        self.fk_actions(pending)?;
        Ok(done)
    }

    /// The row's generated columns worked out from its other values (see `generated_values`).
    fn fill_generated(&self, t: &Table, vals: &mut [Value]) -> Result<()> {
        generated_values(self.db, t, vals, false)
    }

    /// A table's stored record (values in storage order, the rowid column stored as NULL), made
    /// inside its leaf cell's bytes; gives the cell and where the record starts in it.
    pub(super) fn record_cell(&self, t: &Table, vals: &[Value], rowid: i64) -> (Vec<u8>, usize) {
        const NULL: Value = Value::Null;
        record::encode_cell(
            t.storage.len(),
            |i| {
                let c = t.storage[i];
                if Some(c) == t.rowid_alias { &NULL } else { &vals[c] }
            },
            self.enc,
            self.small_ints.get(),
            Some(rowid),
            &|i| t.columns[t.storage[i]].affinity == Affinity::Real,
        )
    }

    /// Checks a row against NOT NULL, STRICT types and CHECK constraints. Ok(false): skip the row
    /// (OR IGNORE).
    fn check_row(&self, t: &Table, checks: &[(String, String)], vals: &mut [Value], conflict: Conflict) -> Result<bool> {
        // NOT NULL as sqlite3GenerateConstraintChecks tests it: each column by its resolution
        // (REPLACE puts the DEFAULT in, ABORT when there is none); a second pass, when a
        // REPLACE or a generated column needs one, for the generated columns and the REPLACEd.
        let nn_failed = |m: Conflict, c: &schema::Column| constraint_failed(m, format!("NOT NULL constraint failed: {}.{}", t.name, c.name));
        let (mut replaced, mut generated) = (false, false);
        for (i, c) in t.columns.iter().enumerate() {
            if !c.not_null || Some(i) == t.rowid_alias {
                continue;
            }
            if c.generated.is_some() {
                generated = true;
                continue;
            }
            let mut m = mode(conflict, c.not_null_conflict);
            if m == Conflict::Replace && c.default.is_none() && !c.default_unreadable {
                m = Conflict::Abort;
            }
            if matches!(vals[i], Value::Null) {
                match m {
                    Conflict::Replace => {
                        vals[i] = self.default_of(t, i)?;
                        replaced = true;
                    }
                    Conflict::Ignore => return Ok(false),
                    _ => return Err(nn_failed(m, c)),
                }
            }
        }
        if replaced || generated {
            if replaced && t.columns.iter().any(|c| c.generated.is_some()) {
                self.fill_generated(t, vals)?;
            }
            for (i, c) in t.columns.iter().enumerate() {
                if !c.not_null || Some(i) == t.rowid_alias {
                    continue;
                }
                let mut m = mode(conflict, c.not_null_conflict);
                if m == Conflict::Replace {
                    m = Conflict::Abort;
                } else if c.generated.is_none() {
                    continue;
                }
                if matches!(vals[i], Value::Null) {
                    return if m == Conflict::Ignore { Ok(false) } else { Err(nn_failed(m, c)) };
                }
            }
        }
        for (i, c) in t.columns.iter().enumerate() {
            if Some(i) == t.rowid_alias {
                continue;
            }
            if t.strict && !matches!(vals[i], Value::Null) {
                let want = c.decl_type.to_ascii_uppercase();
                let ok = match want.as_str() {
                    "INT" | "INTEGER" => matches!(vals[i], Value::Integer(_)),
                    "REAL" => matches!(vals[i], Value::Real(_)),
                    "TEXT" => matches!(vals[i], Value::Text(_)),
                    "BLOB" => matches!(vals[i], Value::Blob(_)),
                    _ => true,
                };
                if !ok {
                    let have = match vals[i] {
                        Value::Integer(_) => "INT",
                        Value::Real(_) => "REAL",
                        Value::Text(_) => "TEXT",
                        Value::Blob(_) => "BLOB",
                        Value::Null => "NULL",
                    };
                    return Err(sql_err(format!("cannot store {have} value in {want} column {}.{}", t.name, c.name)));
                }
            }
        }
        if !checks.is_empty() {
            // Every CHECK of the table in one SELECT over the row's values, compiled once for the
            // statement and run for each row.
            let key = t.name.to_ascii_lowercase();
            let known = self.check_plans.borrow().get(&key).cloned();
            let plan = match known {
                Some(p) => p,
                None => {
                    let direct: Option<Vec<String>> = checks.iter().map(|(ck, _)| check_with_params(ck, t)).collect();
                    let q = match direct {
                        Some(list) => format!("SELECT {}", list.iter().map(|e| format!("({e})")).collect::<Vec<_>>().join(", ")),
                        None => {
                            let cols: Vec<String> = t.columns.iter().enumerate().map(|(i, c)| format!("?{} AS {}", i + 1, quote(&c.name))).collect();
                            let list: Vec<String> = checks.iter().map(|(ck, _)| format!("({ck})")).collect();
                            format!("SELECT {} FROM (SELECT {})", list.join(", "), cols.join(", "))
                        }
                    };
                    let stmts = parsed(self.db, &q)?;
                    let Some(Stmt::Select(sel)) = stmts.first() else { return Err(sql_err("a CHECK constraint")) };
                    let p = super::exec::compile_select(self.db, sel)?;
                    self.check_plans.borrow_mut().insert(key, p.clone());
                    p
                }
            };
            if let Some(k) = super::exec::eval_checks(self.db, &plan, vals)? {
                // A CHECK has no ON CONFLICT of its own; REPLACE is ABORT for it.
                let m = match mode(conflict, None) {
                    Conflict::Replace => Conflict::Abort,
                    m => m,
                };
                if m == Conflict::Ignore {
                    return Ok(false);
                }
                return Err(constraint_failed(m, format!("CHECK constraint failed: {}", checks[k].1)));
            }
        }
        Ok(true)
    }

    /// The rowid's and each UNIQUE index's conflicts for a row about to be written (`own`: the
    /// row's rowid before an UPDATE), as sqlite3GenerateConstraintChecks deals with them: each
    /// by its resolution (the statement's OR, else its ON CONFLICT, else ABORT), the INSERT's
    /// ON CONFLICT clauses (`upsert`) first, a REPLACE deleting the row in the way at once.
    #[allow(clippy::too_many_arguments)]
    fn resolve_conflicts(&self, info: &Info, vals: &[Value], rowid: i64, own: Option<i64>, conflict: Conflict, fresh: bool, upsert: bool, params: &[Value]) -> Result<Res> {
        let (t, ixs) = (&info.t, &info.ixs);
        let up = if upsert { self.upsert.borrow().clone().filter(|u| u.0.eq_ignore_ascii_case(&t.name)) } else { None };
        let mut over = conflict;
        let mut up = up;
        // A single ON CONFLICT DO NOTHING without a target is OR IGNORE for these constraints.
        if up.as_ref().is_some_and(|u| u.1.len() == 1 && u.1[0].target.is_empty() && u.1[0].update.is_none()) {
            over = Conflict::Ignore;
            up = None;
        }
        // The clause that applies to the rowid (None) or an index (sqlite3UpsertOfIndex).
        let clause_for = |target: Option<usize>| -> Option<usize> {
            let u = up.as_ref()?;
            u.3.iter().position(|x| match (x, target) {
                (UpT::Any, _) | (UpT::Rowid, None) => true,
                (UpT::Ix(k, _), Some(j)) => *k == j,
                _ => false,
            })
        };
        // What to do on a conflict: Ok(mode) or Err(clause) for DO UPDATE.
        let act = |target: Option<usize>, own: Option<Conflict>| -> std::result::Result<Conflict, usize> {
            match clause_for(target) {
                Some(c) if up.as_ref().is_some_and(|u| u.1[c].update.is_some()) => Err(c),
                Some(_) => Ok(Conflict::Ignore),
                None => Ok(mode(over, own)),
            }
        };
        // The order: the rowid, then the indexes; with targets, the clauses' indexes first in
        // their order, the rowid after the clause just before the rowid's (or last).
        let mut seq: Vec<Option<usize>> = Vec::with_capacity(ixs.len() + 1);
        match up.as_ref().filter(|u| !u.1[0].target.is_empty()) {
            Some(u) => {
                let mut used = vec![false; ixs.len()];
                let mut list = Vec::new();
                for x in &u.3 {
                    match x {
                        UpT::Any => break,
                        UpT::Rowid => {}
                        UpT::Ix(k, _) => {
                            if !used[*k] {
                                used[*k] = true;
                                list.push(*k);
                            }
                        }
                    }
                }
                list.extend((0..ixs.len()).filter(|&k| !used[k]));
                // sqlite3UpsertNextIsIPK: the clauses after this one, dups passed over.
                let next_is_ipk = |c: usize| {
                    for x in &u.3[c + 1..] {
                        match x {
                            UpT::Any | UpT::Rowid => return true,
                            UpT::Ix(_, false) => return false,
                            UpT::Ix(_, true) => {}
                        }
                    }
                    true
                };
                if clause_for(None) == Some(0) {
                    seq.push(None);
                    seq.extend(list.into_iter().map(Some));
                } else {
                    let mut placed = false;
                    for k in list {
                        seq.push(Some(k));
                        if !placed && clause_for(Some(k)).is_some_and(next_is_ipk) {
                            seq.push(None);
                            placed = true;
                        }
                    }
                    if !placed {
                        seq.push(None);
                    }
                }
            }
            None => {
                seq.push(None);
                seq.extend((0..ixs.len()).map(Some));
            }
        }
        // The rowid's REPLACE, when the others resolve otherwise, goes last.
        if act(None, t.key_conflict) == Ok(Conflict::Replace) && over != Conflict::Replace && !ixs.is_empty() {
            seq.retain(|x| x.is_some());
            seq.push(None);
        }
        for step in seq {
            let (target, victims, own_conf, msg) = match step {
                None => {
                    // A rowid just made as the largest plus one can't be taken.
                    if fresh || Some(rowid) == own || self.read_row(t, rowid)?.is_none() {
                        continue;
                    }
                    let what = t.rowid_alias.map_or("rowid".to_string(), |a| t.columns[a].name.clone());
                    (None, vec![rowid], t.key_conflict, format!("UNIQUE constraint failed: {}.{what}", t.name))
                }
                Some(k) => {
                    let ix = &ixs[k];
                    if !ix.unique {
                        continue;
                    }
                    let Some(key) = self.ix_key(ix, vals, rowid)? else { continue };
                    let hits = self.conflicts(ix, &key, own)?;
                    if hits.is_empty() {
                        continue;
                    }
                    (Some(k), hits, ix.conf, format!("UNIQUE constraint failed: {}", self.ix_cols(t, ix)))
                }
            };
            match act(target, own_conf) {
                Err(c) => {
                    let u = up.as_ref().expect("a clause");
                    return Ok(Res::Done(self.do_upsert(info, &u.1[c], u.2.as_deref(), vals, rowid, victims[0], params)?));
                }
                Ok(Conflict::Ignore) => return Ok(Res::Skip),
                Ok(Conflict::Replace) => {
                    for v in victims {
                        self.delete_full(t, ixs, v)?;
                    }
                }
                Ok(m) => return Err(constraint_failed(m, msg)),
            }
        }
        Ok(Res::Write)
    }

    /// OP_NewRowid: the largest rowid plus one (1 in an empty table); with AUTOINCREMENT at
    /// least sqlite_sequence's value plus one.
    fn next_rowid(&self, t: &Table, autoinc: bool) -> Result<i64> {
        let max = self.tree(t.root, false).max_rowid()?;
        if autoinc {
            let seq = self.sequence(&t.name)?.map_or(0, |(_, s)| s);
            if seq == i64::MAX || max == Some(i64::MAX) {
                return Err(sql_err("database or disk is full"));
            }
            return Ok(max.map_or(1, |m| m + 1).max(seq + 1));
        }
        match max {
            // SQLite tries random rowids then.
            Some(i64::MAX) => Err(Error::Unsupported(format!("a new rowid in table {} when the largest one is taken (SQLite picks an unused one at random)", t.name))),
            m => Ok(m.map_or(1, |m| m + 1)),
        }
    }

    /// A statement that inserts into an AUTOINCREMENT table leaves it a row in sqlite_sequence,
    /// 0 when it inserts nothing (autoIncrementEnd writes the counter it started).
    fn ensure_sequence(&self, table: &str) -> Result<()> {
        if self.sequence(table)?.is_none() {
            self.set_sequence(table, 0)?;
        }
        Ok(())
    }

    /// sqlite_sequence's row for a table: its rowid there and the sequence.
    fn sequence(&self, table: &str) -> Result<Option<(i64, i64)>> {
        let Some(seq) = self.own_table("sqlite_sequence") else { return Ok(None) };
        for e in Scan::new(self.pager(), self.usable.get(), seq.root, false) {
            let e = e?;
            let v = record::decode(&e.payload, self.enc)?;
            if matches!(v.first(), Some(Value::Text(x)) if x.eq_ignore_ascii_case(table)) {
                let s = match v.get(1) {
                    Some(Value::Integer(i)) => *i,
                    _ => 0,
                };
                return Ok(Some((e.rowid, s)));
            }
        }
        Ok(None)
    }

    fn set_sequence(&self, table: &str, value: i64) -> Result<()> {
        let Some(seq) = self.own_table("sqlite_sequence") else { return Ok(()) };
        let st = self.tree(seq.root, false);
        match self.sequence(table)? {
            Some((_, s)) if s >= value => Ok(()),
            Some((rowid, _)) => st.insert_row(rowid, &self.encode(&[Value::Text(table.into()), Value::Integer(value)])),
            // The counter starts at 0 (OP_MemMax of it and each rowid given).
            None => {
                let r = st.max_rowid()?.unwrap_or(0) + 1;
                st.insert_row(r, &self.encode(&[Value::Text(table.into()), Value::Integer(value.max(0))]))
            }
        }
    }

    fn default_of(&self, t: &Table, i: usize) -> Result<Value> {
        let c = &t.columns[i];
        if !c.default_unreadable {
            return Ok(c.default.clone().unwrap_or(Value::Null));
        }
        let expr = default_sql(&t.sql, &c.name).ok_or_else(|| Error::Unsupported(format!("the DEFAULT of {}.{}", t.name, c.name)))?;
        // Inside the INSERT's write: the query's end must not let go of it (tests/nested_defaults.rs).
        let r = {
            let _inside = self.db.inside();
            self.db.query(&format!("SELECT {expr}"), &[])?
        };
        Ok(apply_affinity(r.rows.first().and_then(|r| r.first()).cloned().unwrap_or(Value::Null), c.affinity))
    }

    fn insert(&self, conflict: Conflict, table: &str, columns: &[String], source: &InsertSource, params: &[Value]) -> Result<usize> {
        let info = self.info(table)?;
        let t = &info.t;
        if info.autoinc {
            self.ensure_sequence(&t.name)?;
        }
        if let Some(c) = columns.iter().find_map(|n| t.columns.iter().find(|c| c.generated.is_some() && c.name.eq_ignore_ascii_case(n))) {
            return Err(sql_err(format!("cannot INSERT into generated column \"{}\"", c.name)));
        }
        // No column list: values for the columns that aren't generated.
        let map: Vec<usize> = if columns.is_empty() {
            (0..t.columns.len()).filter(|&i| t.columns[i].generated.is_none()).collect()
        } else {
            columns
                .iter()
                .map(|n| {
                    // rowid / oid / _rowid_ that no column is named: the rowid itself, given
                    // (ROWID_COL), as SQLite allows.
                    t.columns
                        .iter()
                        .position(|c| c.name.eq_ignore_ascii_case(n))
                        .or_else(|| if super::exec::is_rowid_name_pub(n) { Some(t.rowid_alias.unwrap_or(ROWID_COL)) } else { None })
                        .ok_or_else(|| sql_err(format!("table {} has no column named {n}", t.name)))
                })
                .collect::<Result<_>>()?
        };
        let mut map = map;
        last_rowid_wins(&mut map, t.rowid_alias);
        let count_err = |got: usize| {
            sql_err(if columns.is_empty() {
                format!("table {} has {} columns but {} values were supplied", t.name, t.columns.iter().filter(|c| c.generated.is_none()).count(), got)
            } else {
                format!("{got} values for {} columns", map.len())
            })
        };
        // One row of plain values (the usual INSERT, run again and again with parameters): its
        // values go straight into the row, with no list of rows made first.
        if let InsertSource::Select(s) = source {
            if let Some(row) = single_plain_row(s) {
                // sqlite3BeginWriteOperation(pSelect || pTrigger), a REPLACE's MultiWrite.
                let multi = self.has_triggers(&t.name) || conflict == Conflict::Replace || (conflict == Conflict::Default && info.clauses);
                let saved = self.multi_write.replace(multi);
                let r = self.insert_one(&info, conflict, &map, row, params, &count_err);
                self.multi_write.set(saved);
                return r;
            }
        }
        let saved = self.multi_write.replace(true);
        let r = self.insert_rows(&info, conflict, &map, source, params, &count_err);
        self.multi_write.set(saved);
        r
    }

    #[allow(clippy::too_many_arguments)]
    fn insert_one(&self, info: &Rc<Info>, conflict: Conflict, map: &[usize], row: &[Expr], params: &[Value], count_err: &dyn Fn(usize) -> Error) -> Result<usize> {
        let t = &info.t;
        if row.len() != map.len() {
            return Err(count_err(row.len()));
        }
        let mut vals: Vec<Value> = Vec::with_capacity(t.columns.len());
        for i in 0..t.columns.len() {
            vals.push(match map.iter().position(|&m| m == i) {
                Some(k) => plain_value(&row[k], params).unwrap_or(Value::Null),
                None => self.default_of(t, i)?,
            });
        }
        let explicit = map.iter().position(|&m| m == ROWID_COL).and_then(|k| plain_value(&row[k], params));
        Ok(self.insert_values(info, conflict, vals, explicit, params)? as usize)
    }

    #[allow(clippy::too_many_arguments)]
    fn insert_rows(&self, info: &Rc<Info>, conflict: Conflict, map: &[usize], source: &InsertSource, params: &[Value], count_err: &dyn Fn(usize) -> Error) -> Result<usize> {
        let t = &info.t;
        let rows: Vec<Vec<Value>> = match source {
            InsertSource::Defaults => vec![Vec::new()],
            // Several rows of VALUES are a SELECT to SQLite, so a result set past SQLITE_MAX_COLUMN
            // (one row is not: its count is checked against the table's columns).
            InsertSource::Select(s) if matches!(&s.first, super::ast::Core::Values(rows) if rows.len() > 1 && rows[0].len() > super::parser::MAX_COLUMN) => {
                return Err(sql_err("too many columns in result set"));
            }
            InsertSource::Select(s) => match plain_values(s, params) {
                Some(rows) => rows,
                None => super::exec::select_rows_in(self.db, &self.with.borrow(), s, params)?,
            },
        };
        let mut n = 0;
        for mut r in rows {
            if !r.is_empty() && r.len() != map.len() {
                return Err(count_err(r.len()));
            }
            let mut vals: Vec<Value> = Vec::with_capacity(t.columns.len());
            for i in 0..t.columns.len() {
                vals.push(match map.iter().position(|&m| m == i) {
                    Some(k) if !r.is_empty() => std::mem::replace(&mut r[k], Value::Null),
                    _ => self.default_of(t, i)?,
                });
            }
            let explicit = map.iter().position(|&m| m == ROWID_COL).filter(|_| !r.is_empty()).map(|k| std::mem::replace(&mut r[k], Value::Null));
            if self.insert_values(info, conflict, vals, explicit, params)? {
                n += 1;
            }
        }
        Ok(n)
    }

    /// One row's values in table order, put in: the rowid, affinities, constraints, the row and
    /// its index entries. False: OR IGNORE (or a CHECK under it) skipped it.
    fn insert_values(&self, info: &Info, conflict: Conflict, mut vals: Vec<Value>, explicit_rowid: Option<Value>, params: &[Value]) -> Result<bool> {
        let t = &info.t;
        if t.without_rowid {
            if explicit_rowid.is_some() {
                return Err(sql_err(format!("table {} has no column named rowid", t.name)));
            }
            let _ = params;
            return self.wr_insert(info, conflict, vals);
        }
        let ixs = &info.ixs;
        let autoinc = info.autoinc;
        let trig = self.has_triggers(&t.name);
        let names: Vec<String> = if trig { t.columns.iter().map(|c| c.name.clone()).collect() } else { Vec::new() };
        if trig {
            // BEFORE INSERT sees the values with their affinities, and a rowid of -1 when none
            // is given yet (as in SQLite).
            let given = t.rowid_alias.map(|a| vals[a].clone()).or(explicit_rowid.clone());
            let rid = match given.map(|v| apply_affinity(v, Affinity::Integer)) {
                Some(Value::Integer(i)) => Value::Integer(i),
                Some(Value::Null) | None => Value::Integer(-1),
                Some(v) => v,
            };
            let mut nv: Vec<Value> = t.columns.iter().enumerate().map(|(i, c)| if Some(i) == t.rowid_alias { rid.clone() } else { apply_affinity(vals[i].clone(), c.affinity) }).collect();
            self.fill_generated(t, &mut nv)?;
            if !self.fire(&t.name, &names, Timing::Before, super::trigger::Ev::Insert, None, Some((&nv, rid)), &[])? {
                return Ok(false);
            }
        }
        {
            // The rowid: the INTEGER PRIMARY KEY's value, or the next one.
            let given = t.rowid_alias.map(|a| vals[a].clone()).or(explicit_rowid);
            let fresh = matches!(given, Some(Value::Null) | None);
            let rowid = match given {
                Some(Value::Null) | None => self.next_rowid(t, autoinc)?,
                Some(v) => match apply_affinity(v, Affinity::Integer) {
                    Value::Integer(i) => i,
                    _ => return Err(sql_err("datatype mismatch")),
                },
            };
            for (i, c) in t.columns.iter().enumerate() {
                if Some(i) == t.rowid_alias {
                    vals[i] = Value::Integer(rowid);
                } else {
                    vals[i] = apply_affinity(std::mem::replace(&mut vals[i], Value::Null), c.affinity);
                }
            }
            self.fill_generated(t, &mut vals)?;
            // With AUTOINCREMENT a rowid once handed out is used up, even by a row that OR IGNORE
            // then skips (as in SQLite).
            if autoinc {
                self.set_sequence(&t.name, rowid)?;
            }
            if !self.check_row(t, &info.checks, &mut vals, conflict)? {
                return Ok(false);
            }
            match self.resolve_conflicts(info, &vals, rowid, None, conflict, fresh, true, params)? {
                Res::Write => {}
                Res::Skip => return Ok(false),
                Res::Done(changed) => {
                    if changed {
                        self.progressed();
                    }
                    return Ok(changed);
                }
            }
            self.fk_insert(t, &vals, self.multi_write.get())?;
            let (cell, at) = self.record_cell(t, &vals, rowid);
            self.tree(t.root, false).insert_row_encoded(rowid, cell, at)?;
            for ix in ixs {
                self.add_entry(ix, &vals, rowid)?;
            }
            if self.db.in_trigger.get() == 0 {
                self.db.last_rowid.set(rowid);
            }
            // Counted once written, before its AFTER triggers (a RAISE(FAIL) there keeps it).
            self.progressed();
            self.returned(t, &vals, rowid)?;
            if trig {
                self.fire(&t.name, &names, Timing::After, super::trigger::Ev::Insert, None, Some((&vals, Value::Integer(rowid))), &[])?;
            }
        }
        Ok(true)
    }

    /// Whether an UPDATE takes the way SQLite runs the usual one (`update_fast`), and what it
    /// needs: a rowid table, no FROM, no triggers, no OR REPLACE, no RETURNING, no generated
    /// columns, no foreign keys of the table or to it, the rowid not set, no index on
    /// expressions, every CHECK readable with parameters. Anything else goes the other way.
    fn fast_plan(&self, info: &Info, targets: &[usize], from: Option<&From>, trig: bool, conflict: Conflict) -> Result<Option<FastPlan>> {
        let t = &info.t;
        if t.without_rowid || from.is_some() || trig || conflict == Conflict::Replace || (conflict == Conflict::Default && info.clauses) || self.ret.borrow().is_some() {
            return Ok(None);
        }
        if t.columns.iter().any(|c| c.generated.is_some()) || t.rowid_alias.is_some_and(|a| targets.contains(&a)) || info.ixs.iter().any(|ix| ix.computed.is_some() || !ix.tail.is_empty()) {
            return Ok(None);
        }
        if self.db.fk_on.get() && (!t.foreign_keys.is_empty() || !super::fkey::children_of(self.db, &t.name).is_empty()) {
            return Ok(None);
        }
        if t.storage.len() != t.columns.len() || t.storage.iter().enumerate().any(|(i, &c)| i != c) {
            return Ok(None);
        }
        let mut read: Vec<bool> = (0..t.columns.len()).map(|c| targets.contains(&c)).collect();
        let mut changed = Vec::new();
        for (k, ix) in info.ixs.iter().enumerate() {
            if ix.cols.iter().any(|c| targets.contains(c)) {
                changed.push(k);
                for &c in &ix.cols {
                    read[c] = true;
                }
            }
        }
        // As SQLite does: a CHECK reading no column set is left alone.
        let mut checks = Vec::new();
        for (ck, label) in &info.checks {
            let Some((with, used)) = check_params_cols(ck, t) else { return Ok(None) };
            if used.iter().any(|c| targets.contains(c)) {
                for &c in &used {
                    read[c] = true;
                }
                checks.push((with, label.clone()));
            }
        }
        Ok(Some(FastPlan { read, changed, checks }))
    }

    /// UPDATE as SQLite runs the usual one: one-pass directly on the table's leaves when the scan
    /// is in rowid order without subqueries (or a single-row lookup by rowid), else two-pass via
    /// `RowList`. Unchanged columns stay as bytes (`record::splice_parsed`); NOT NULL, STRICT,
    /// CHECK and index maintenance run only for columns actually set.
    #[allow(clippy::too_many_arguments)]
    fn update_fast(&self, info: &Info, plan: &FastPlan, conflict: Conflict, targets: &[usize], exprs: Vec<Expr>, filter: Option<Expr>, params: &[Value]) -> Result<usize> {
        let t = &info.t;
        let check_plan = if plan.checks.is_empty() {
            None
        } else {
            let q = format!("SELECT {}", plan.checks.iter().map(|(e, _)| format!("({e})")).collect::<Vec<_>>().join(", "));
            let stmts = parsed(self.db, &q)?;
            let Some(Stmt::Select(sel)) = stmts.first() else { return Err(sql_err("a CHECK constraint")) };
            Some(super::exec::compile_select(self.db, sel)?)
        };
        let sel = self.pick_select(t, exprs, None, filter, false);
        let sel_plan = super::exec::compile_select(self.db, &sel)?;
        self.update_fast_compiled(info, plan, conflict, targets, &sel_plan, check_plan.as_deref(), None, params)
    }

    #[allow(clippy::too_many_arguments)]
    fn update_fast_compiled(
        &self,
        info: &Info,
        plan: &FastPlan,
        conflict: Conflict,
        targets: &[usize],
        sel_plan: &Rc<super::exec::SelPlan>,
        check_plan: Option<&super::exec::SelPlan>,
        cached_direct: Option<&RefCell<Option<(super::exec::DirectKind, super::exec::DirectEval)>>>,
        params: &[Value],
    ) -> Result<usize> {
        #[derive(Clone, Copy)]
        enum StrictKind {
            Any,
            Int,
            Real,
            Text,
            Blob,
        }
        fn copy_val(dst: &mut Value, src: &Value) {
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

        let t = &info.t;
        let ncols = t.columns.len();
        let tree = self.tree(t.root, false);
        let real_cols: Vec<bool> = t.columns.iter().map(|c| c.affinity == Affinity::Real).collect();
        let mut in_order = targets.to_vec();
        in_order.sort_unstable();
        in_order.dedup();
        let strict_checks: Vec<(usize, bool, StrictKind)> = in_order
            .iter()
            .map(|&ci| {
                let c = &t.columns[ci];
                let sk = if !t.strict {
                    StrictKind::Any
                } else if c.decl_type.eq_ignore_ascii_case("INT") || c.decl_type.eq_ignore_ascii_case("INTEGER") {
                    StrictKind::Int
                } else if c.decl_type.eq_ignore_ascii_case("REAL") {
                    StrictKind::Real
                } else if c.decl_type.eq_ignore_ascii_case("TEXT") {
                    StrictKind::Text
                } else if c.decl_type.eq_ignore_ascii_case("BLOB") {
                    StrictKind::Blob
                } else {
                    StrictKind::Any
                };
                (ci, c.not_null, sk)
            })
            .collect();
        let check_constraints = |vals: &[Value]| -> Result<bool> {
            for &(ci, not_null, sk) in &strict_checks {
                if not_null && matches!(vals[ci], Value::Null) {
                    return match conflict {
                        Conflict::Ignore => Ok(false),
                        _ => Err(sql_err(format!("NOT NULL constraint failed: {}.{}", t.name, t.columns[ci].name))),
                    };
                }
                if !matches!(sk, StrictKind::Any) && !matches!(vals[ci], Value::Null) {
                    let ok = match sk {
                        StrictKind::Int => matches!(vals[ci], Value::Integer(_)),
                        StrictKind::Real => matches!(vals[ci], Value::Real(_)),
                        StrictKind::Text => matches!(vals[ci], Value::Text(_)),
                        StrictKind::Blob => matches!(vals[ci], Value::Blob(_)),
                        StrictKind::Any => true,
                    };
                    if !ok {
                        let have = match vals[ci] {
                            Value::Integer(_) => "INT",
                            Value::Real(_) => "REAL",
                            Value::Text(_) => "TEXT",
                            Value::Blob(_) => "BLOB",
                            Value::Null => "NULL",
                        };
                        let want = t.columns[ci].decl_type.to_ascii_uppercase();
                        return Err(sql_err(format!("cannot store {have} value in {want} column {}.{}", t.name, t.columns[ci].name)));
                    }
                }
            }
            if let Some(cp) = check_plan {
                if let Some(j) = super::exec::eval_checks(self.db, cp, vals)? {
                    if conflict == Conflict::Ignore {
                        return Ok(false);
                    }
                    return Err(sql_err(format!("CHECK constraint failed: {}", plan.checks[j].1)));
                }
            }
            Ok(true)
        };
        let check_uniques = |vals: &[Value], rowid: i64| -> Result<bool> {
            for &x in &plan.changed {
                let ix = &info.ixs[x];
                if !ix.unique {
                    continue;
                }
                let Some(key) = self.ix_key(ix, vals, rowid)? else { continue };
                if !self.conflicts(ix, &key, Some(rowid))?.is_empty() {
                    if conflict == Conflict::Ignore {
                        return Ok(false);
                    }
                    return Err(sql_err(format!("UNIQUE constraint failed: {}", self.ix_cols(t, ix))));
                }
            }
            Ok(true)
        };
        let fix = |i: usize, raw: record::Raw| -> Option<Value> {
            let v = match raw {
                record::Raw::Text(b) => Value::Text(record::text(b, self.enc)),
                record::Raw::Int(x) => Value::Integer(x),
                record::Raw::Real(x) => Value::Real(x),
                _ => return None,
            };
            Some(apply_affinity(v, t.columns[i].affinity))
        };
        let kinds: Vec<record::Splice> = t
            .columns
            .iter()
            .enumerate()
            .map(|(i, c)| {
                if targets.contains(&i) {
                    record::Splice::Set
                } else if Some(i) == t.rowid_alias {
                    record::Splice::Copy
                } else {
                    match c.affinity {
                        Affinity::Text => record::Splice::Check { text_col: true, real_col: false },
                        Affinity::Integer | Affinity::Numeric => record::Splice::Check { text_col: false, real_col: false },
                        Affinity::Real => record::Splice::Check { text_col: false, real_col: true },
                        Affinity::Blob => record::Splice::Copy,
                    }
                }
            })
            .collect();

        let mut buf: Vec<u8> = Vec::new();
        let mut fields: Vec<(u64, usize, usize)> = Vec::new();
        let mut cellbuf: Vec<u8> = Vec::new();

        // One-pass direct update on the table B-tree when safe (not OR FAIL, no subqueries, and
        // scanning the table by rowid or looking up a single rowid).
        if conflict != Conflict::Fail {
            let mut taken_direct = cached_direct.and_then(|c| c.borrow_mut().take());
            if let Some((_, ref mut d)) = taken_direct {
                d.bind_params(params);
            } else {
                taken_direct = super::exec::DirectEval::try_new(self.db, sel_plan.clone(), &plan.read, params);
            }
            if let Some((dkind, mut direct)) = taken_direct {
                let res = (|| -> Result<usize> {
                    if !direct.pre_ok(self.db, params)? {
                        return Ok(0);
                    }
                    match dkind {
                        super::exec::DirectKind::ExactRowid => {
                            let Some(rowid) = direct.exact_rowid(self.db, params)? else { return Ok(0) };
                            let (path, leaf_pg, idx, hit) = tree.locate_rowid(rowid)?;
                            if !hit {
                                return Ok(0);
                            }
                            let rowid_only = direct.filter_rowid_only();
                            if rowid_only && !direct.passes_rowid(self.db, rowid, t.rowid_alias, params)? {
                                return Ok(0);
                            }
                            let page = tree.pager.page(leaf_pg)?;
                            let (hdr, _, hsize) = Tree::table_leaf_head(&page, leaf_pg)?;
                            let (cell_off, cell_len, _, pay_start, pay_len, ovfl) = tree.table_leaf_cell(&page, hdr, hsize, idx)?;
                            let payload: &[u8] = if ovfl == 0 {
                                &page[pay_start..pay_start + pay_len]
                            } else {
                                buf.clear();
                                buf.extend_from_slice(&tree.payload(&page[cell_off..cell_off + cell_len], true)?);
                                &buf
                            };
                            if !direct.eval_row(self.db, t, rowid, payload, rowid_only, &mut fields, params)? {
                                return Ok(0);
                            }
                            let mut old_targets: Vec<Value> = vec![Value::Null; targets.len()];
                            let short = fields.len() < ncols;
                            let cols = direct.apply_sets(ncols, targets, t, &mut old_targets);
                            if !check_constraints(cols)? || !check_uniques(cols, rowid)? {
                                return Ok(0);
                            }
                            let same = (0..targets.len()).all(|j| cols[targets[j]] == old_targets[j]);
                            let (made_unchanged, at) = if short {
                                for (k, c) in t.columns.iter().enumerate() {
                                    if !targets.contains(&k) && Some(k) != t.rowid_alias {
                                        cols[k] = apply_affinity(std::mem::replace(&mut cols[k], Value::Null), c.affinity);
                                    }
                                }
                                let (c, a) = self.record_cell(t, cols, rowid);
                                cellbuf = c;
                                (false, a)
                            } else {
                                match record::splice_parsed(payload, &kinds, cols, &fix, self.enc, self.small_ints.get(), rowid, &real_cols, &mut fields, &mut cellbuf) {
                                    record::Spliced::Short => return Err(Error::Corrupt(format!("table {}: row {rowid} changed its fields", t.name))),
                                    record::Spliced::Unchanged => (true, 0),
                                    record::Spliced::Made(a) => (false, a),
                                }
                            };
                            drop(page);
                            if !made_unchanged || (!plan.changed.is_empty() && !same) {
                                let mut saved_new: Vec<Value> = Vec::new();
                                if !plan.changed.is_empty() && !same {
                                    saved_new.resize(targets.len(), Value::Null);
                                    for (j, &ci) in targets.iter().enumerate() {
                                        copy_val(&mut saved_new[j], &cols[ci]);
                                    }
                                    for (j, &ci) in targets.iter().enumerate().rev() {
                                        copy_val(&mut cols[ci], &old_targets[j]);
                                    }
                                    for &x in &plan.changed {
                                        self.remove_entry(&info.ixs[x], cols, rowid)?;
                                    }
                                    for (j, &ci) in targets.iter().enumerate() {
                                        copy_val(&mut cols[ci], &saved_new[j]);
                                    }
                                }
                                if !made_unchanged {
                                    let over;
                                    let final_cell: &[u8] = if cellbuf.len() - at <= self.usable.get() - 35 {
                                        &cellbuf
                                    } else {
                                        over = tree.make_cell(Some(rowid), &cellbuf[at..])?;
                                        &over
                                    };
                                    if !tree.replace_cell_in_place(leaf_pg, idx, final_cell)? {
                                        tree.split_replace_row(&path, leaf_pg, idx, final_cell.to_vec())?;
                                    }
                                }
                                if !plan.changed.is_empty() && !same {
                                    for &x in &plan.changed {
                                        self.add_entry(&info.ixs[x], cols, rowid)?;
                                    }
                                }
                            }
                            if self.depth.get() == 0 {
                                let (seen, ch) = self.db.update_rows.get();
                                self.db.update_rows.set((seen + 1, ch + u64::from(!same)));
                            }
                            Ok(1)
                        }
                        super::exec::DirectKind::Scan => {
                            let mut old_targets: Vec<Value> = vec![Value::Null; targets.len()];
                            let mut saved_new: Vec<Value> = vec![Value::Null; targets.len()];
                        crate::counters::add(&crate::counters::FULL_SCANS, 1);
                        crate::counters::add(&crate::counters::FIRST_SCANS, 1);
                        let rowid_only = direct.filter_rowid_only();
                        let can_batch_leaf = !plan.changed.iter().any(|&x| info.ixs[x].unique);
                        let (mut path, mut leaf_pg) = tree.first_leaf()?;
                        let mut start_i = 0usize;
                        let mut n = 0usize;
                        let mut scanned = 0u64;
                        let mut patches: Vec<(usize, usize, usize, usize)> = Vec::new();
                        let mut patch_bytes: Vec<u8> = Vec::new();
                        let mut leaf_arena: Vec<u8> = Vec::new();
                        let mut leaf_spans: Vec<(u32, u16)> = Vec::new();
                        let mut bal_spans: Vec<(u8, u32, u16)> = Vec::new();
                        let mut bal_sizes: Vec<usize> = Vec::new();
                        let mut ix_bytes: Vec<u8> = Vec::new();
                        // Packed 12-byte entry `(ix_idx, is_add, hdr_len, cs, ce)` (was 24 bytes).
                        let mut ix_ops: Vec<(u16, bool, u8, u32, u32)> = Vec::new();
                        let mut scratch_ix: Vec<u8> = Vec::new();
                        let flush_ix_ops = |ops: &mut Vec<(u16, bool, u8, u32, u32)>, bytes: &mut Vec<u8>| -> Result<()> {
                            if ops.is_empty() {
                                return Ok(());
                            }
                            ops.sort_unstable_by(|&(x1, a1, ea1, cs1, ce1), &(x2, a2, ea2, cs2, ce2)| {
                                x1.cmp(&x2).then_with(|| a1.cmp(&a2)).then_with(|| {
                                    let ix = &info.ixs[usize::from(x1)];
                                    let es1 = cs1 as usize + usize::from(ea1);
                                    let es2 = cs2 as usize + usize::from(ea2);
                                    cmp_entries(&bytes[es1..ce1 as usize], &bytes[es2..ce2 as usize], &ix.colls, &ix.descs, self.enc).unwrap_or(Ordering::Equal)
                                })
                            });
                            let hint = std::cell::Cell::new(IxHint::default());
                            let mut prev_phase: Option<(u16, bool)> = None;
                            for &(x, is_add, ea, cs, ce) in ops.iter() {
                                if prev_phase != Some((x, is_add)) {
                                    hint.set(IxHint::default());
                                    prev_phase = Some((x, is_add));
                                }
                                let ix = &info.ixs[usize::from(x)];
                                let es = cs as usize + usize::from(ea);
                                if is_add {
                                    self.insert_ix_cell_hinted(ix, &bytes[cs as usize..ce as usize], usize::from(ea), &hint)?;
                                } else {
                                    self.delete_ix_entry_hinted(ix, &bytes[es..ce as usize], &hint)?;
                                }
                            }
                            ops.clear();
                            bytes.clear();
                            Ok(())
                        };
                        let flush_patches = |pg: u32, patches: &mut Vec<(usize, usize, usize, usize)>, bytes: &mut Vec<u8>| -> Result<()> {
                            if !patches.is_empty() {
                                tree.pager.modify(pg, |b| {
                                    for &(_, off, s, e) in patches.iter() {
                                        b[off..off + (e - s)].copy_from_slice(&bytes[s..e]);
                                    }
                                })?;
                                patches.clear();
                                bytes.clear();
                            }
                            Ok(())
                        };
                        'leaves: loop {
                            let mut page_opt = Some(tree.pager.page(leaf_pg)?);
                            let (hdr, cn, hsize) = Tree::table_leaf_head(page_opt.as_ref().expect("open"), leaf_pg)?;
                            let mut i = start_i;
                            let mut rebuilding = false;
                            let mut leaf_used = 0usize;
                            let mut last_rowid = 0i64;
                            while i < cn {
                                scanned += 1;
                                let page: &[u8] = page_opt.as_ref().expect("open");
                                let (cell_off, cell_len, rowid, pay_start, pay_len, ovfl) = tree.table_leaf_cell(page, hdr, hsize, i)?;
                                last_rowid = rowid;
                                if rowid_only && !direct.passes_rowid(self.db, rowid, t.rowid_alias, params)? {
                                    if rebuilding {
                                        let s = leaf_arena.len() as u32;
                                        leaf_arena.extend_from_slice(&page[cell_off..cell_off + cell_len]);
                                        leaf_spans.push((s, cell_len as u16));
                                        leaf_used += cell_len.max(4) + 2;
                                    }
                                    i += 1;
                                    continue;
                                }
                                let payload: &[u8] = if ovfl == 0 {
                                    &page[pay_start..pay_start + pay_len]
                                } else {
                                    buf.clear();
                                    buf.extend_from_slice(&tree.payload(&page[cell_off..cell_off + cell_len], true)?);
                                    &buf
                                };
                                if !direct.eval_row(self.db, t, rowid, payload, rowid_only, &mut fields, params)? {
                                    if rebuilding {
                                        let s = leaf_arena.len() as u32;
                                        leaf_arena.extend_from_slice(&page[cell_off..cell_off + cell_len]);
                                        leaf_spans.push((s, cell_len as u16));
                                        leaf_used += cell_len.max(4) + 2;
                                    }
                                    i += 1;
                                    continue;
                                }
                                let short = fields.len() < ncols;
                                let cols = direct.apply_sets(ncols, targets, t, &mut old_targets);
                                if !check_constraints(cols)? || !check_uniques(cols, rowid)? {
                                    if rebuilding {
                                        let s = leaf_arena.len() as u32;
                                        leaf_arena.extend_from_slice(&page[cell_off..cell_off + cell_len]);
                                        leaf_spans.push((s, cell_len as u16));
                                        leaf_used += cell_len.max(4) + 2;
                                    }
                                    i += 1;
                                    continue;
                                }
                                let mut same = true;
                                for j in 0..targets.len() {
                                    let eq = match (&cols[targets[j]], &old_targets[j]) {
                                        (Value::Integer(a), Value::Integer(b)) => a == b,
                                        (Value::Real(a), Value::Real(b)) => a == b,
                                        (a, b) => a == b,
                                    };
                                    if !eq {
                                        same = false;
                                        break;
                                    }
                                }
                                let (unchanged, at) = if short {
                                    for (k, c) in t.columns.iter().enumerate() {
                                        if !targets.contains(&k) && Some(k) != t.rowid_alias {
                                            cols[k] = apply_affinity(std::mem::replace(&mut cols[k], Value::Null), c.affinity);
                                        }
                                    }
                                    let (c, a) = self.record_cell(t, cols, rowid);
                                    cellbuf = c;
                                    (false, a)
                                } else {
                                    match record::splice_parsed(payload, &kinds, cols, &fix, self.enc, self.small_ints.get(), rowid, &real_cols, &mut fields, &mut cellbuf) {
                                        record::Spliced::Short => {
                                            crate::counters::add(&crate::counters::ROWS_SCANNED, scanned);
                                            return Err(Error::Corrupt(format!("table {}: row {rowid} changed its fields", t.name)));
                                        }
                                        record::Spliced::Unchanged => (true, 0),
                                        record::Spliced::Made(a) => (false, a),
                                    }
                                };
                                if unchanged && (plan.changed.is_empty() || same) {
                                    if rebuilding {
                                        let s = leaf_arena.len() as u32;
                                        leaf_arena.extend_from_slice(&page[cell_off..cell_off + cell_len]);
                                        leaf_spans.push((s, cell_len as u16));
                                        leaf_used += cell_len.max(4) + 2;
                                    }
                                    n += 1;
                                    self.progressed();
                                    if self.depth.get() == 0 {
                                        let (seen, ch) = self.db.update_rows.get();
                                        self.db.update_rows.set((seen + 1, ch + u64::from(!same)));
                                    }
                                    i += 1;
                                    continue;
                                }
                                let local_ok = ovfl == 0 && cellbuf.len() - at <= self.usable.get() - 35;
                                if can_batch_leaf && local_ok {
                                    if !plan.changed.is_empty() && !same {
                                        let r_val = Value::Integer(rowid);
                                        for (j, &ci) in targets.iter().enumerate() {
                                            copy_val(&mut saved_new[j], &cols[ci]);
                                        }
                                        for (j, &ci) in targets.iter().enumerate().rev() {
                                            copy_val(&mut cols[ci], &old_targets[j]);
                                        }
                                        for &x in &plan.changed {
                                            let ix = &info.ixs[x];
                                            let k = ix.cols.len();
                                            let ea = record::encode_cell_buf(k + 1, |m| if m < k { &cols[ix.cols[m]] } else { &r_val }, self.enc, self.small_ints.get(), None, &|m| ix.reals.get(m).copied().unwrap_or(false), &mut scratch_ix);
                                            let cs = ix_bytes.len() as u32;
                                            ix_bytes.extend_from_slice(&scratch_ix);
                                            ix_ops.push((x as u16, false, ea as u8, cs, ix_bytes.len() as u32));
                                        }
                                        for (j, &ci) in targets.iter().enumerate() {
                                            copy_val(&mut cols[ci], &saved_new[j]);
                                        }
                                        for &x in &plan.changed {
                                            let ix = &info.ixs[x];
                                            let k = ix.cols.len();
                                            let ea = record::encode_cell_buf(k + 1, |m| if m < k { &cols[ix.cols[m]] } else { &r_val }, self.enc, self.small_ints.get(), None, &|m| ix.reals.get(m).copied().unwrap_or(false), &mut scratch_ix);
                                            let cs = ix_bytes.len() as u32;
                                            ix_bytes.extend_from_slice(&scratch_ix);
                                            ix_ops.push((x as u16, true, ea as u8, cs, ix_bytes.len() as u32));
                                        }
                                    }
                                    let chosen: &[u8] = if unchanged { &page[cell_off..cell_off + cell_len] } else { &cellbuf };
                                    if rebuilding {
                                        let s = leaf_arena.len() as u32;
                                        leaf_arena.extend_from_slice(chosen);
                                        leaf_spans.push((s, chosen.len() as u16));
                                        leaf_used += chosen.len().max(4) + 2;
                                    } else if unchanged {
                                        // Nothing changed in the table cell itself.
                                    } else if chosen.len() == cell_len {
                                        let ps = patch_bytes.len();
                                        patch_bytes.extend_from_slice(chosen);
                                        patches.push((i, cell_off, ps, patch_bytes.len()));
                                    } else {
                                        // Switch this leaf to whole-leaf arena rebuild!
                                        leaf_arena.clear();
                                        leaf_spans.clear();
                                        leaf_used = 0;
                                        let mut pc = 0usize;
                                        for k in 0..i {
                                            if pc < patches.len() && patches[pc].0 == k {
                                                let (_, _, ps, pe) = patches[pc];
                                                pc += 1;
                                                let l = pe - ps;
                                                let s = leaf_arena.len() as u32;
                                                leaf_arena.extend_from_slice(&patch_bytes[ps..pe]);
                                                leaf_spans.push((s, l as u16));
                                                leaf_used += l.max(4) + 2;
                                            } else {
                                                let (co, cl, ..) = tree.table_leaf_cell(page, hdr, hsize, k)?;
                                                let s = leaf_arena.len() as u32;
                                                leaf_arena.extend_from_slice(&page[co..co + cl]);
                                                leaf_spans.push((s, cl as u16));
                                                leaf_used += cl.max(4) + 2;
                                            }
                                        }
                                        patches.clear();
                                        patch_bytes.clear();
                                        let s = leaf_arena.len() as u32;
                                        leaf_arena.extend_from_slice(chosen);
                                        leaf_spans.push((s, chosen.len() as u16));
                                        leaf_used += chosen.len().max(4) + 2;
                                        rebuilding = true;
                                    }
                                    n += 1;
                                    self.progressed();
                                    if self.depth.get() == 0 {
                                        let (seen, ch) = self.db.update_rows.get();
                                        self.db.update_rows.set((seen + 1, ch + u64::from(!same)));
                                    }
                                    i += 1;
                                    continue;
                                }
                                // Rare fallback: overflowing >4KB cell or UNIQUE index on table.
                                if rebuilding {
                                    for k in i..cn {
                                        let (co, cl, ..) = tree.table_leaf_cell(page, hdr, hsize, k)?;
                                        let s = leaf_arena.len() as u32;
                                        leaf_arena.extend_from_slice(&page[co..co + cl]);
                                        leaf_spans.push((s, cl as u16));
                                        leaf_used += cl.max(4) + 2;
                                    }
                                    page_opt = None;
                                    if leaf_used <= tree.leaf_room(leaf_pg) {
                                        tree.write_table_leaf_spans(leaf_pg, &leaf_arena, &leaf_spans)?;
                                    } else {
                                        let _ = tree.balance_table_leaf_spans(&mut path, leaf_pg, &leaf_arena, &leaf_spans, &mut bal_spans, &mut bal_sizes)?;
                                    }
                                    leaf_arena.clear();
                                    leaf_spans.clear();
                                    flush_ix_ops(&mut ix_ops, &mut ix_bytes)?;
                                    let (np, nl, ni, _) = tree.locate_rowid(rowid)?;
                                    path = np;
                                    leaf_pg = nl;
                                    i = ni;
                                } else {
                                    page_opt = None;
                                    flush_patches(leaf_pg, &mut patches, &mut patch_bytes)?;
                                    flush_ix_ops(&mut ix_ops, &mut ix_bytes)?;
                                }
                                if !plan.changed.is_empty() && !same {
                                    for (j, &ci) in targets.iter().enumerate() {
                                        copy_val(&mut saved_new[j], &cols[ci]);
                                    }
                                    for (j, &ci) in targets.iter().enumerate().rev() {
                                        copy_val(&mut cols[ci], &old_targets[j]);
                                    }
                                    for &x in &plan.changed {
                                        self.remove_entry(&info.ixs[x], cols, rowid)?;
                                    }
                                    for (j, &ci) in targets.iter().enumerate() {
                                        copy_val(&mut cols[ci], &saved_new[j]);
                                    }
                                }
                                let mut reshaped = rebuilding;
                                rebuilding = false;
                                if !unchanged {
                                    let over;
                                    let final_cell: &[u8] = if cellbuf.len() - at <= self.usable.get() - 35 {
                                        &cellbuf
                                    } else {
                                        over = tree.make_cell(Some(rowid), &cellbuf[at..])?;
                                        &over
                                    };
                                    if !tree.replace_cell_in_place(leaf_pg, i, final_cell)? {
                                        tree.split_replace_row(&path, leaf_pg, i, final_cell.to_vec())?;
                                        reshaped = true;
                                    }
                                }
                                if !plan.changed.is_empty() && !same {
                                    for &x in &plan.changed {
                                        self.add_entry(&info.ixs[x], cols, rowid)?;
                                    }
                                }
                                n += 1;
                                self.progressed();
                                if self.depth.get() == 0 {
                                    let (seen, ch) = self.db.update_rows.get();
                                    self.db.update_rows.set((seen + 1, ch + u64::from(!same)));
                                }
                                if reshaped {
                                    if rowid == i64::MAX {
                                        crate::counters::add(&crate::counters::ROWS_SCANNED, scanned);
                                        return Ok(n);
                                    }
                                    let (np, nl, ni, _) = tree.locate_rowid(rowid + 1)?;
                                    path = np;
                                    leaf_pg = nl;
                                    start_i = ni;
                                    continue 'leaves;
                                }
                                i += 1;
                                if i >= cn {
                                    break;
                                }
                                page_opt = Some(tree.pager.page(leaf_pg)?);
                            }
                            drop(page_opt);
                            if rebuilding {
                                let overflowed = leaf_used > tree.leaf_room(leaf_pg);
                                let mut next_cur = None;
                                if !overflowed {
                                    tree.write_table_leaf_spans(leaf_pg, &leaf_arena, &leaf_spans)?;
                                } else {
                                    next_cur = tree.balance_table_leaf_spans(&mut path, leaf_pg, &leaf_arena, &leaf_spans, &mut bal_spans, &mut bal_sizes)?;
                                }
                                leaf_arena.clear();
                                leaf_spans.clear();
                                if ix_bytes.len() >= 1_572_864 {
                                    flush_ix_ops(&mut ix_ops, &mut ix_bytes)?;
                                }
                                if overflowed {
                                    if let Some((nl, ni)) = next_cur {
                                        if nl == 0 {
                                            break;
                                        }
                                        leaf_pg = nl;
                                        start_i = ni;
                                        continue 'leaves;
                                    }
                                    if last_rowid == i64::MAX {
                                        break;
                                    }
                                    let (np, nl, ni, _) = tree.locate_rowid(last_rowid + 1)?;
                                    path = np;
                                    leaf_pg = nl;
                                    start_i = ni;
                                    continue 'leaves;
                                }
                            } else {
                                flush_patches(leaf_pg, &mut patches, &mut patch_bytes)?;
                                if ix_bytes.len() >= 1_572_864 {
                                    flush_ix_ops(&mut ix_ops, &mut ix_bytes)?;
                                }
                            }
                            match tree.next_leaf(&mut path)? {
                                Some(next_pg) => {
                                    leaf_pg = next_pg;
                                    start_i = 0;
                                }
                                None => break,
                            }
                        }
                        flush_ix_ops(&mut ix_ops, &mut ix_bytes)?;
                        crate::counters::add(&crate::counters::ROWS_SCANNED, scanned);
                        Ok(n)
                    }
                }
                })();
                if let Some(c) = cached_direct {
                    *c.borrow_mut() = Some((dkind, direct));
                }
                return res;
            }
        }

        // Two-pass fallback (index seeks, rowid ranges/lists, subqueries, or OR FAIL).
        let mut picked = {
            let mut rows = super::spill::RowList::new(self.db.temp_memory(), self.pager().codec().is_none());
            super::exec::run_plan_ref(self.db, sel_plan, params, &mut |r| rows.push_slice(r).map(|()| true))?;
            rows.into_rows()?
        };
        let mut old: Vec<Value> = Vec::with_capacity(ncols);
        let mut vals: Vec<Value> = Vec::with_capacity(ncols);
        let mut n = 0;
        let mut r: Vec<Value> = Vec::with_capacity(1 + targets.len());
        'rows: while picked.next_into(&mut r)? {
            let Some(Value::Integer(rowid)) = r.first().cloned() else { continue };
            if !tree.row_payload(rowid, &self.row_hint, &mut buf)? {
                continue;
            }
            old.clear();
            old.resize(ncols, Value::Null);
            let fields_held = record::decode_each(&buf, self.enc, |i, v| {
                if i < ncols {
                    old[i] = v;
                }
                true
            }, Some(&plan.read))?;
            let short = fields_held < ncols;
            if short {
                old = assemble(t, rowid, record::decode(&buf, self.enc)?)?.values;
            }
            if let Some(a) = t.rowid_alias {
                old[a] = Value::Integer(rowid);
            }
            vals.clone_from(&old);
            for (j, &ci) in targets.iter().enumerate() {
                vals[ci] = apply_affinity(std::mem::replace(&mut r[j + 1], Value::Null), t.columns[ci].affinity);
            }
            if !check_constraints(&vals)? || !check_uniques(&vals, rowid)? {
                continue 'rows;
            }
            for &x in &plan.changed {
                self.remove_entry(&info.ixs[x], &old, rowid)?;
            }
            if short {
                for (i, c) in t.columns.iter().enumerate() {
                    if !targets.contains(&i) && Some(i) != t.rowid_alias {
                        vals[i] = apply_affinity(std::mem::replace(&mut vals[i], Value::Null), c.affinity);
                    }
                }
                let (cell, at) = self.record_cell(t, &vals, rowid);
                tree.update_row_encoded(rowid, &cell, at, &self.row_hint)?;
                for &x in &plan.changed {
                    self.add_entry(&info.ixs[x], &vals, rowid)?;
                }
                n += 1;
                self.progressed();
                if self.depth.get() == 0 {
                    let (seen, ch) = self.db.update_rows.get();
                    let same = targets.iter().all(|&c| vals[c] == old[c]);
                    self.db.update_rows.set((seen + 1, ch + u64::from(!same)));
                }
                continue;
            }
            record::parse_fields(&buf, &mut fields)?;
            match record::splice_parsed(&buf, &kinds, &vals, &fix, self.enc, self.small_ints.get(), rowid, &real_cols, &mut fields, &mut cellbuf) {
                record::Spliced::Short => return Err(Error::Corrupt(format!("table {}: row {rowid} changed its fields while being updated", t.name))),
                record::Spliced::Unchanged => {}
                record::Spliced::Made(at) => tree.update_row_encoded(rowid, &cellbuf, at, &self.row_hint)?,
            }
            for &x in &plan.changed {
                self.add_entry(&info.ixs[x], &vals, rowid)?;
            }
            n += 1;
            self.progressed();
            if self.depth.get() == 0 {
                let (seen, ch) = self.db.update_rows.get();
                let same = targets.iter().all(|&c| vals[c] == old[c]);
                self.db.update_rows.set((seen + 1, ch + u64::from(!same)));
            }
        }
        Ok(n)
    }

    fn pick_select(&self, t: &Table, extra: Vec<Expr>, from: Option<&From>, filter: Option<Expr>, whole: bool) -> Select {
        let rid = ["rowid", "oid", "_rowid_"].into_iter().find(|n| !t.columns.iter().any(|c| c.name.eq_ignore_ascii_case(n)) || t.rowid_alias.is_some_and(|a| t.columns[a].name.eq_ignore_ascii_case(n))).unwrap_or("rowid");
        let mut cols = vec![ResultCol::Expr(Expr::Col { table: Some(t.name.clone()), name: rid.into(), dq: false }, None, rid.into())];
        cols.extend(extra.into_iter().map(|e| ResultCol::Expr(e, None, String::new())));
        if whole {
            cols.extend(t.columns.iter().map(|c| ResultCol::Expr(Expr::Col { table: Some(t.name.clone()), name: c.name.clone(), dq: false }, None, String::new())));
        }
        let mut joins = Vec::new();
        if let Some(f) = from {
            joins.push(Join { kind: JoinKind::Inner, natural: false, src: f.first.clone(), on: None, using: Vec::new() });
            joins.extend(f.joins.iter().cloned());
        }
        Select {
            with: self.with.borrow().clone(),
            first: Core::Select { distinct: false, cols, from: Some(From { first: Source::Table { name: t.name.clone(), alias: None, indexed: None, schema: self.src_schema() }, joins }), filter, group: Vec::new(), having: None },
            rest: Vec::new(),
            order: Vec::new(),
            limit: None,
            offset: None,
        }
    }

    /// The rowids (and, for UPDATE, the new values) of the rows a WHERE picks, all read before
    /// any is changed.
    /// With `whole`, each row also carries all the table's columns after the extras, as the row
    /// read would give them, so the row needn't be looked up again.
    fn pick(&self, t: &Table, extra: Vec<Expr>, from: Option<&From>, filter: Option<Expr>, params: &[Value], whole: bool) -> Result<super::spill::RowIter> {
        let sel = self.pick_select(t, extra, from, filter, whole);
        // Kept out of memory past temp_memory (in memory for an encrypted file).
        let mut rows = super::spill::RowList::new(self.db.temp_memory(), self.pager().codec().is_none());
        self.db.dml_pick.set(self.db.dml_pick.get() + 1);
        let r = super::exec::select_each_ref(self.db, &sel, params, &mut |r| rows.push_slice(r).map(|()| true));
        self.db.dml_pick.set(self.db.dml_pick.get() - 1);
        r?;
        rows.into_rows()
    }

    fn delete(&self, table: &str, filter: Option<Expr>, params: &[Value]) -> Result<usize> {
        let info = self.info(table)?;
        if info.t.without_rowid {
            return self.wr_delete(&info, filter, params);
        }
        let (t, ixs) = (&info.t, &info.ixs);
        // DELETE without WHERE (nor RETURNING, nor foreign keys to keep): the table and its
        // indexes emptied page by page, not row by row, as SQLite's truncate optimization does.
        let fks = self.db.fk_on.get() && (!t.foreign_keys.is_empty() || !super::fkey::children_of(self.db, &t.name).is_empty());
        let trig = self.has_triggers(&t.name) && (self.fires(&t.name, Timing::Before, super::trigger::Ev::Delete)? || self.fires(&t.name, Timing::After, super::trigger::Ev::Delete)?);
        if filter.is_none() && self.ret.borrow().is_none() && !fks && !trig {
            let n = Scan::new(self.pager(), self.usable.get(), t.root, false).count();
            self.tree(t.root, false).clear()?;
            for ix in ixs {
                self.tree(ix.root, true).clear()?;
            }
            return Ok(n);
        }
        if let Some(del_read) = self.fast_delete_read(&info, trig, fks) {
            let sel = self.pick_select(t, Vec::new(), None, filter, false);
            let sel_plan = super::exec::compile_select(self.db, &sel)?;
            return self.delete_fast_compiled(&info, &del_read, &sel_plan, None, params);
        }
        let mut n = 0;
        // Deleting a row deletes no other: the values read by the WHERE scan still hold.
        let whole = !trig && t.columns.iter().all(|c| c.generated.is_none());
        let names: Vec<String> = if trig { t.columns.iter().map(|c| c.name.clone()).collect() } else { Vec::new() };
        for r in self.pick(t, Vec::new(), None, filter, params, whole)? {
            let r = r?;
            if let Some(Value::Integer(rowid)) = r.first() {
                if trig {
                    // The row as it is now (an earlier row's triggers may have changed or
                    // deleted it), then BEFORE, the delete, AFTER.
                    let Some(old) = self.read_row(t, *rowid)? else { continue };
                    if !self.fire(&t.name, &names, Timing::Before, super::trigger::Ev::Delete, Some((&old, Value::Integer(*rowid))), None, &[])? {
                        continue;
                    }
                    let Some(old) = self.read_row(t, *rowid)? else { continue };
                    if self.delete_full(t, ixs, *rowid)? {
                        n += 1;
                        self.progressed();
                        // RETURNING is the first of the AFTER triggers (sqlite3TriggerList).
                        if self.ret.borrow().is_some() && self.depth.get() == 0 {
                            self.returned(t, &old, *rowid)?;
                        }
                        self.fire(&t.name, &names, Timing::After, super::trigger::Ev::Delete, Some((&old, Value::Integer(*rowid))), None, &[])?;
                    }
                    continue;
                }
                // RETURNING gives the row as it was, worked out once it is gone (as an AFTER
                // trigger).
                let ret = if self.ret.borrow().is_some() && self.depth.get() == 0 {
                    if whole {
                        Some(r[1..].to_vec())
                    } else {
                        self.read_row(t, *rowid)?
                    }
                } else {
                    None
                };
                let done = if whole { self.delete_with(t, ixs, *rowid, &r[1..])? } else { self.delete_full(t, ixs, *rowid)? };
                if done {
                    n += 1;
                    self.progressed();
                    if let Some(old) = ret {
                        self.returned(t, &old, *rowid)?;
                    }
                }
            }
        }
        Ok(n)
    }

    fn fast_delete_read(&self, info: &Info, trig: bool, fks: bool) -> Option<Vec<bool>> {
        let t = &info.t;
        if t.without_rowid || trig || fks || self.ret.borrow().is_some() {
            return None;
        }
        if t.columns.iter().any(|c| c.generated.is_some() || c.default_unreadable) || info.ixs.iter().any(|ix| ix.computed.is_some() || !ix.tail.is_empty()) {
            return None;
        }
        if t.storage.len() != t.columns.len() || t.storage.iter().enumerate().any(|(i, &c)| i != c) {
            return None;
        }
        let mut read = vec![false; t.columns.len()];
        for ix in &info.ixs {
            for &c in &ix.cols {
                read[c] = true;
            }
        }
        Some(read)
    }

    /// One-pass leaf `DELETE` when scanning in rowid order or hitting a single rowid: compacts
    /// surviving cells directly on each leaf (or rebalances emptied non-root leaves), frees any
    /// overflow chains, and flushes sorted index deletes in bounded 1.5 MB batches via `IxHint`
    /// (zero `RowList` allocation!). Falls back to compact rowid-only `RowList` on index seeks.
    fn delete_fast_compiled(
        &self,
        info: &Info,
        del_read: &[bool],
        sel_plan: &Rc<super::exec::SelPlan>,
        cached_direct: Option<&RefCell<Option<(super::exec::DirectKind, super::exec::DirectEval)>>>,
        params: &[Value],
    ) -> Result<usize> {
        let t = &info.t;
        let ncols = t.columns.len();
        let tree = self.tree(t.root, false);

        let mut taken_direct = cached_direct.and_then(|c| c.borrow_mut().take());
        if let Some((_, ref mut d)) = taken_direct {
            d.bind_params(params);
        } else {
            taken_direct = super::exec::DirectEval::try_new(self.db, sel_plan.clone(), del_read, params);
        }
        if let Some((dkind, mut direct)) = taken_direct {
            let res = (|| -> Result<usize> {
                if !direct.pre_ok(self.db, params)? {
                    return Ok(0);
                }
                let mut buf: Vec<u8> = Vec::new();
                let mut fields: Vec<(u64, usize, usize)> = Vec::new();
                match dkind {
                    super::exec::DirectKind::ExactRowid => {
                        let Some(rowid) = direct.exact_rowid(self.db, params)? else { return Ok(0) };
                        let (path, leaf_pg, idx, hit) = tree.locate_rowid(rowid)?;
                        if !hit {
                            return Ok(0);
                        }
                        let rowid_only = direct.filter_rowid_only();
                        if rowid_only && !direct.passes_rowid(self.db, rowid, t.rowid_alias, params)? {
                            return Ok(0);
                        }
                        if !rowid_only || !info.ixs.is_empty() {
                            let page = tree.pager.page(leaf_pg)?;
                            let (hdr, _, hsize) = Tree::table_leaf_head(&page, leaf_pg)?;
                            let (cell_off, cell_len, _, pay_start, pay_len, ovfl) = tree.table_leaf_cell(&page, hdr, hsize, idx)?;
                            let payload: &[u8] = if ovfl == 0 {
                                &page[pay_start..pay_start + pay_len]
                            } else {
                                buf.clear();
                                buf.extend_from_slice(&tree.payload(&page[cell_off..cell_off + cell_len], true)?);
                                &buf
                            };
                            if !direct.eval_delete_row(self.db, t, rowid, payload, rowid_only, &mut fields, params)? {
                                return Ok(0);
                            }
                        }
                        let cols = direct.cols(ncols);
                        for ix in &info.ixs {
                            self.remove_entry(ix, cols, rowid)?;
                        }
                        tree.remove_table_leaf_cell(path, leaf_pg, idx)?;
                        Ok(1)
                    }
                    super::exec::DirectKind::Scan => {
                        crate::counters::add(&crate::counters::FULL_SCANS, 1);
                        crate::counters::add(&crate::counters::FIRST_SCANS, 1);
                        let rowid_only = direct.filter_rowid_only();
                        let need_payload = !rowid_only || !info.ixs.is_empty();
                        let (mut path, mut leaf_pg) = tree.first_leaf()?;
                        let mut start_i = 0usize;
                        let mut n = 0usize;
                        let mut scanned = 0u64;
                        let mut leaf_arena: Vec<u8> = Vec::new();
                        let mut leaf_spans: Vec<(u32, u16)> = Vec::new();
                        let mut leaf_ovfls: Vec<u32> = Vec::new();
                        let mut ix_bytes: Vec<u8> = Vec::new();
                        let mut ix_ops: Vec<(u32, u32, u32)> = Vec::new();
                        let mut scratch_ix: Vec<u8> = Vec::new();
                        let flush_ix_dels = |ops: &mut Vec<(u32, u32, u32)>, bytes: &mut Vec<u8>| -> Result<()> {
                            if ops.is_empty() {
                                return Ok(());
                            }
                            ops.sort_unstable_by(|&(x1, es1, ce1), &(x2, es2, ce2)| {
                                x1.cmp(&x2).then_with(|| {
                                    let ix = &info.ixs[x1 as usize];
                                    cmp_entries(&bytes[es1 as usize..ce1 as usize], &bytes[es2 as usize..ce2 as usize], &ix.colls, &ix.descs, self.enc).unwrap_or(Ordering::Equal)
                                })
                            });
                            let hint = std::cell::Cell::new(IxHint::default());
                            let mut prev_x: Option<u32> = None;
                            for &(x, es, ce) in ops.iter() {
                                if prev_x != Some(x) {
                                    hint.set(IxHint::default());
                                    prev_x = Some(x);
                                }
                                self.delete_ix_entry_hinted(&info.ixs[x as usize], &bytes[es as usize..ce as usize], &hint)?;
                            }
                            ops.clear();
                            bytes.clear();
                            Ok(())
                        };
                        'leaves: loop {
                            let page_opt = Some(tree.pager.page(leaf_pg)?);
                            let (hdr, cn, hsize) = Tree::table_leaf_head(page_opt.as_ref().expect("open"), leaf_pg)?;
                            let mut i = start_i;
                            let mut deleting = false;
                            let mut last_rowid = 0i64;
                            while i < cn {
                                scanned += 1;
                                let page: &[u8] = page_opt.as_ref().expect("open");
                                let (cell_off, cell_len, rowid, pay_start, pay_len, ovfl) = tree.table_leaf_cell(page, hdr, hsize, i)?;
                                last_rowid = rowid;
                                if rowid_only && !direct.passes_rowid(self.db, rowid, t.rowid_alias, params)? {
                                    if deleting {
                                        let s = leaf_arena.len() as u32;
                                        leaf_arena.extend_from_slice(&page[cell_off..cell_off + cell_len]);
                                        leaf_spans.push((s, cell_len as u16));
                                    }
                                    i += 1;
                                    continue;
                                }
                                if need_payload {
                                    let payload: &[u8] = if ovfl == 0 {
                                        &page[pay_start..pay_start + pay_len]
                                    } else {
                                        buf.clear();
                                        buf.extend_from_slice(&tree.payload(&page[cell_off..cell_off + cell_len], true)?);
                                        &buf
                                    };
                                    if !direct.eval_delete_row(self.db, t, rowid, payload, rowid_only, &mut fields, params)? {
                                        if deleting {
                                            let s = leaf_arena.len() as u32;
                                            leaf_arena.extend_from_slice(&page[cell_off..cell_off + cell_len]);
                                            leaf_spans.push((s, cell_len as u16));
                                        }
                                        i += 1;
                                        continue;
                                    }
                                }
                                if !deleting {
                                    leaf_arena.clear();
                                    leaf_spans.clear();
                                    for k in 0..i {
                                        let (co, cl, ..) = tree.table_leaf_cell(page, hdr, hsize, k)?;
                                        let s = leaf_arena.len() as u32;
                                        leaf_arena.extend_from_slice(&page[co..co + cl]);
                                        leaf_spans.push((s, cl as u16));
                                    }
                                    deleting = true;
                                }
                                if ovfl != 0 {
                                    leaf_ovfls.push(ovfl);
                                }
                                if !info.ixs.is_empty() {
                                    let cols = direct.cols(ncols);
                                    let r_val = Value::Integer(rowid);
                                    for (x, ix) in info.ixs.iter().enumerate() {
                                        let k = ix.cols.len();
                                        let ea = record::encode_cell_buf(k + 1, |m| if m < k { &cols[ix.cols[m]] } else { &r_val }, self.enc, self.small_ints.get(), None, &|m| ix.reals.get(m).copied().unwrap_or(false), &mut scratch_ix);
                                        let es = ix_bytes.len() as u32;
                                        ix_bytes.extend_from_slice(&scratch_ix[ea..]);
                                        ix_ops.push((x as u32, es, ix_bytes.len() as u32));
                                    }
                                }
                                n += 1;
                                self.progressed();
                                i += 1;
                            }
                            drop(page_opt);
                            if deleting {
                                for ov in leaf_ovfls.drain(..) {
                                    tree.free_overflow_chain(ov)?;
                                }
                                let emptied_non_root = leaf_spans.is_empty() && !path.is_empty();
                                if !emptied_non_root {
                                    tree.write_table_leaf_spans(leaf_pg, &leaf_arena, &leaf_spans)?;
                                } else {
                                    tree.empty_table_leaf(&path, leaf_pg)?;
                                }
                                leaf_arena.clear();
                                leaf_spans.clear();
                                if ix_bytes.len() >= 1_572_864 {
                                    flush_ix_dels(&mut ix_ops, &mut ix_bytes)?;
                                }
                                if emptied_non_root {
                                    if last_rowid == i64::MAX {
                                        break;
                                    }
                                    let (np, nl, ni, _) = tree.locate_rowid(last_rowid + 1)?;
                                    path = np;
                                    leaf_pg = nl;
                                    start_i = ni;
                                    continue 'leaves;
                                }
                            }
                            match tree.next_leaf(&mut path)? {
                                Some(next_pg) => {
                                    leaf_pg = next_pg;
                                    start_i = 0;
                                }
                                None => break,
                            }
                        }
                        flush_ix_dels(&mut ix_ops, &mut ix_bytes)?;
                        crate::counters::add(&crate::counters::ROWS_SCANNED, scanned);
                        Ok(n)
                    }
                }
            })();
            if let Some(c) = cached_direct {
                *c.borrow_mut() = Some((dkind, direct));
            }
            return res;
        }

        // Two-pass fallback (index seeks, rowid ranges/lists, or subqueries): stores only 8-byte
        // rowids in `RowList`, then deletes in ascending rowid order.
        let mut picked = {
            let mut rows = super::spill::RowList::new(self.db.temp_memory(), self.pager().codec().is_none());
            super::exec::run_plan_ref(self.db, sel_plan, params, &mut |r| rows.push_slice(r).map(|()| true))?;
            rows.into_rows()?
        };
        let mut n = 0usize;
        let mut r: Vec<Value> = Vec::with_capacity(1);
        while picked.next_into(&mut r)? {
            if let Some(Value::Integer(rowid)) = r.first() {
                if self.delete_full(t, &info.ixs, *rowid)? {
                    n += 1;
                    self.progressed();
                }
            }
        }
        Ok(n)
    }

    fn update(&self, conflict: Conflict, table: &str, sets: Vec<(String, Expr)>, from: Option<&From>, filter: Option<Expr>, params: &[Value]) -> Result<usize> {
        let info = self.info(table)?;
        if info.t.without_rowid {
            if from.is_some() {
                return Err(Error::Unsupported("UPDATE ... FROM of a WITHOUT ROWID table (a later stage)".into()));
            }
            return self.wr_update(&info, conflict, sets, filter, params);
        }
        let (t, ixs) = (&info.t, &info.ixs);
        let mut targets = Vec::new();
        let mut exprs = Vec::new();
        // UPDATE OF triggers match the SET's names as written (checkColumnOverlap).
        let set_names: Vec<String> = sets.iter().map(|(n, _)| n.clone()).collect();
        let set_names: Vec<&str> = set_names.iter().map(String::as_str).collect();
        for (name, e) in sets {
            let ci = t.columns.iter().position(|c| c.name.eq_ignore_ascii_case(&name)).or_else(|| if super::exec::is_rowid_name_pub(&name) { t.rowid_alias } else { None });
            let ci = match ci {
                Some(ci) => ci,
                // SQLite lets SET rowid = ... give the row a new rowid; here only a table with an
                // INTEGER PRIMARY KEY can (its column is the rowid).
                None if super::exec::is_rowid_name_pub(&name) => {
                    return Err(Error::Unsupported(format!("UPDATE ... SET {name} on a table without an INTEGER PRIMARY KEY (a later stage)")));
                }
                None => return Err(sql_err(format!("no such column: {name}"))),
            };
            if t.columns[ci].generated.is_some() {
                return Err(sql_err(format!("cannot UPDATE generated column \"{}\"", t.columns[ci].name)));
            }
            targets.push(ci);
            exprs.push(e);
        }
        let trig = self.has_triggers(&t.name);
        // A SET with a subquery may read rows this UPDATE changes before it gets to the row
        // (SQLite works each row's SET out when it updates it): not one pass.
        let reads = exprs.iter().any(reads_subquery);
        if !reads {
            if let Some(plan) = self.fast_plan(&info, &targets, from, trig, conflict)? {
                return self.update_fast(&info, &plan, conflict, &targets, exprs, filter, params);
            }
        }
        let mut n = 0;
        // The row's values come with the WHERE scan, unless OR REPLACE may delete rows picked
        // later (then each is looked up again, and one gone is skipped).
        let names: Vec<String> = if trig { t.columns.iter().map(|c| c.name.clone()).collect() } else { Vec::new() };
        let fks = self.db.fk_on.get() && (!t.foreign_keys.is_empty() || !super::fkey::children_of(self.db, &t.name).is_empty());
        // A foreign key's ON UPDATE action may change rows this UPDATE has still to do (a table
        // that refers to itself, or through other tables' triggers): each is read again.
        let actions = fks && super::fkey::children_of(self.db, &t.name).iter().any(|(c, i)| !matches!(c.foreign_keys[*i].on_update, schema::FkAction::NoAction | schema::FkAction::Restrict));
        let whole = !reads && !trig && !actions && conflict != Conflict::Replace && !(conflict == Conflict::Default && info.clauses) && t.columns.iter().all(|c| c.generated.is_none());
        let k = exprs.len();
        // Not one pass: each row's SET worked out again from the row as it is when its turn
        // comes (a trigger, an action, a REPLACE or this UPDATE may have changed it since the
        // WHERE picked it), as SQLite's second pass does. One plan, the rowid a parameter.
        let again = if !whole && from.is_none() {
            let rid = ["rowid", "oid", "_rowid_"].into_iter().find(|n| !t.columns.iter().any(|c| c.name.eq_ignore_ascii_case(n)) || t.rowid_alias.is_some_and(|a| t.columns[a].name.eq_ignore_ascii_case(n))).unwrap_or("rowid");
            let at = Expr::Bin(BinOp::Eq, Box::new(Expr::Col { table: Some(t.name.clone()), name: rid.into(), dq: false }), Box::new(Expr::Param(params.len())));
            let sel = self.pick_select(t, exprs.clone(), None, Some(at), false);
            Some(super::exec::compile_select(self.db, &sel)?)
        } else {
            None
        };
        let runner = super::exec::Runner::new(self.db);
        // With `whole`, the old values the loop needs after the new row is made: the columns
        // set, those of an index that holds one of them, and every one when foreign keys may
        // look (the others move into the new row unchanged rather than being copied).
        let mut needed: Vec<bool> = (0..t.columns.len()).map(|c| fks || targets.contains(&c)).collect();
        // A new rowid moves every index entry, each found by its old values.
        let moves = t.rowid_alias.is_some_and(|a| targets.contains(&a));
        for ix in ixs {
            if moves || ix.computed.is_some() || ix.cols.iter().any(|c| targets.contains(c)) {
                if ix.computed.is_some() {
                    needed.iter_mut().for_each(|n| *n = true);
                }
                for &c in &ix.cols {
                    if let Some(n) = needed.get_mut(c) {
                        *n = true;
                    }
                }
            }
        }
        // UPDATE ... FROM: one row of the join for each row to change, the last (SQLite keeps
        // them in a table keyed by rowid), in rowid order.
        let rows: Box<dyn Iterator<Item = Result<Vec<Value>>>> = if from.is_some() {
            let mut by_rowid = std::collections::BTreeMap::new();
            for r in self.pick(t, exprs, from, filter, params, whole)? {
                let r = r?;
                if let Some(Value::Integer(id)) = r.first() {
                    by_rowid.insert(*id, r);
                }
            }
            Box::new(by_rowid.into_values().map(Ok))
        } else {
            Box::new(self.pick(t, exprs, from, filter, params, whole)?)
        };
        for r in rows {
            let mut r = r?;
            let Some(Value::Integer(old_id)) = r.first().cloned() else { continue };
            let mut old = if whole {
                r.split_off(1 + k)
            } else {
                match self.read_row(t, old_id)? {
                    Some(o) => o,
                    None => continue,
                }
            };
            if let Some(plan) = &again {
                let mut p = params.to_vec();
                p.push(Value::Integer(old_id));
                let mut now = None;
                // One run for the whole statement: a subquery that reads no column of the row
                // is worked out once, at its first use (SQLite's OP_Once).
                super::exec::run_plan_in(&runner, plan, &p, &mut |row| {
                    now = Some(row.to_vec());
                    Ok(false)
                })?;
                let Some(now) = now else { continue };
                for k in 0..k {
                    r[k + 1] = now[k + 1].clone();
                }
            }
            // The new row: the SET values moved in, the other columns copied from the old one
            // (moved, when nothing reads the old value again).
            let mut vals: Vec<Value> = old
                .iter_mut()
                .enumerate()
                .map(|(ci, v)| {
                    if targets.contains(&ci) {
                        Value::Null
                    } else if whole && !needed[ci] {
                        std::mem::replace(v, Value::Null)
                    } else {
                        v.clone()
                    }
                })
                .collect();
            for (k, &ci) in targets.iter().enumerate() {
                vals[ci] = std::mem::replace(&mut r[k + 1], Value::Null);
            }
            let new_id = match t.rowid_alias {
                // OP_MustBeInt: NULL too is a datatype mismatch.
                Some(a) if targets.contains(&a) => match apply_affinity(vals[a].clone(), Affinity::Integer) {
                    Value::Integer(i) => i,
                    _ => return Err(sql_err("datatype mismatch")),
                },
                _ => old_id,
            };
            for (i, c) in t.columns.iter().enumerate() {
                vals[i] = if Some(i) == t.rowid_alias { Value::Integer(new_id) } else { apply_affinity(std::mem::replace(&mut vals[i], Value::Null), c.affinity) };
            }
            self.fill_generated(t, &mut vals)?;
            if trig {
                if !self.fire_names(&t.name, &names, Timing::Before, super::trigger::Ev::Update, Some((&old, Value::Integer(old_id))), Some((&vals, Value::Integer(new_id))), &set_names)? {
                    continue;
                }
                // The triggers may have changed the row: its other columns are read again.
                let Some(now) = self.read_row(t, old_id)? else { continue };
                for (ci, c) in t.columns.iter().enumerate() {
                    if !targets.contains(&ci) && c.generated.is_none() && Some(ci) != t.rowid_alias {
                        vals[ci] = now[ci].clone();
                    }
                }
                self.fill_generated(t, &mut vals)?;
                old = now;
            }
            if !self.check_row(t, &info.checks, &mut vals, conflict)? {
                continue;
            }
            if !matches!(self.resolve_conflicts(&info, &vals, new_id, Some(old_id), conflict, false, false, params)?, Res::Write) {
                continue;
            }
            // (No foreign key of the table nor to it: nothing to check, and no schema to search.)
            // Each key column the SET names is looked up, changed or not (sqlite3FkCheck).
            let pending = if fks { self.fk_update_set(t, &old, &vals, old_id, &targets)? } else { Vec::new() };
            // An index whose entry stays the same is left alone, as SQLite leaves the indexes
            // of columns an UPDATE doesn't change: same rowid, a plain index (not on
            // expressions, not partial), none of its columns set, their values the same.
            let same_entry = |ix: &Ix| new_id == old_id && ix.computed.is_none() && ix.cols.iter().all(|&c| !targets.contains(&c) && ((whole && !needed[c]) || old[c] == vals[c]));
            for ix in ixs.iter().filter(|ix| !same_entry(ix)) {
                self.remove_entry(ix, &old, old_id)?;
            }
            let tree = self.tree(t.root, false);
            if new_id != old_id {
                tree.delete_row(old_id)?;
            }
            let (cell, at) = self.record_cell(t, &vals, new_id);
            if new_id == old_id {
                tree.update_row_encoded(new_id, &cell, at, &self.row_hint)?;
            } else {
                tree.insert_row_encoded(new_id, cell, at)?;
            }
            for ix in ixs.iter().filter(|ix| !same_entry(ix)) {
                self.add_entry(ix, &vals, new_id)?;
            }
            self.fk_actions(pending)?;
            self.returned(t, &vals, new_id)?;
            n += 1;
            self.progressed();
            if self.depth.get() == 0 {
                // MySQL counts an UPDATE's rows by those whose values changed (the server asks).
                let (seen, changed) = self.db.update_rows.get();
                // With `whole` only the columns set can differ (the others are the old row's own
                // values); otherwise a generated column, or a trigger, may change another.
                let same = new_id == old_id && if whole { targets.iter().all(|&c| vals[c] == old[c]) } else { vals == old };
                self.db.update_rows.set((seen + 1, changed + u64::from(!same)));
            }
            if trig {
                self.fire_names(&t.name, &names, Timing::After, super::trigger::Ev::Update, Some((&old, Value::Integer(old_id))), Some((&vals, Value::Integer(new_id))), &set_names)?;
            }
        }
        Ok(n)
    }
}

// ------------------------------------------------------------ WITHOUT ROWID tables
//
// sqlite.org/withoutrowid.html: the table is a B-tree of the index kind, each row a record of its
// values with the PRIMARY KEY's columns first, ordered and found by them (their collations, DESC
// as declared). Its other indexes' entries end with the primary key's columns they don't
// already hold, in place of a rowid. The primary key's columns are NOT NULL.
// Not done here: foreign keys on such tables, upsert, UPDATE ... FROM, indexes on expressions.

/// The first `n` values of two records against each other (each with its collation, DESC
/// reversed): a WITHOUT ROWID table's rows by their primary key.
fn cmp_prefix(a: &[u8], b: &[u8], n: usize, colls: &[Coll], descs: &[bool], enc: TextEncoding) -> Result<Ordering> {
    let mut ia = record::RawIter::new(a)?;
    let mut ib = record::RawIter::new(b)?;
    for i in 0..n {
        match (ia.next(), ib.next()) {
            (Some(x), Some(y)) => {
                let mut o = raw_cmp(&x?, &y?, colls[i], enc);
                if descs[i] {
                    o = o.reverse();
                }
                if o != Ordering::Equal {
                    return Ok(o);
                }
            }
            (None, None) => return Ok(Ordering::Equal),
            (None, Some(_)) => return Ok(Ordering::Less),
            (Some(_), None) => return Ok(Ordering::Greater),
        }
    }
    Ok(Ordering::Equal)
}

/// A WITHOUT ROWID table's primary key: its columns, their collations and DESC, and for each
/// stored value whether it is a REAL (kept as an integer when whole).
struct Wr {
    pk: Vec<usize>,
    colls: Vec<Coll>,
    descs: Vec<bool>,
    reals: Vec<bool>,
}

impl W<'_> {
    fn wr(&self, t: &Table) -> Result<Wr> {
        let pk: Vec<usize> = t.primary_key.iter().map(|n| t.columns.iter().position(|c| c.name.eq_ignore_ascii_case(n))).collect::<Option<_>>().ok_or_else(|| sql_err(format!("table {}: its PRIMARY KEY names no column", t.name)))?;
        let colls = (0..pk.len()).map(|i| Coll::from_name(t.pk_collations.get(i).cloned().flatten().or_else(|| t.columns[pk[i]].collation.clone()).as_deref().unwrap_or("BINARY")).unwrap_or(Coll::Binary)).collect();
        let descs = (0..pk.len()).map(|i| t.pk_desc.get(i).copied().unwrap_or(false)).collect();
        let reals = t.storage.iter().map(|&c| t.columns[c].affinity == Affinity::Real).collect();
        Ok(Wr { pk, colls, descs, reals })
    }

    /// The end an index entry of a WITHOUT ROWID table has: its primary key columns.
    fn wr_tail(&self, t: &Table, wr: &Wr, ix: &mut Ix) -> Result<()> {
        if ix.computed.is_some() {
            return Err(Error::Unsupported(format!("an index on expressions or a partial index ({}) on WITHOUT ROWID table {} (a later stage)", ix.name, t.name)));
        }
        for (k, &c) in wr.pk.iter().enumerate() {
            if !ix.cols.contains(&c) {
                ix.tail.push(c);
                ix.colls.push(wr.colls[k]);
                ix.descs.push(wr.descs[k]);
                ix.reals.push(t.columns[c].affinity == Affinity::Real);
            }
        }
        Ok(())
    }

    fn wr_record(&self, t: &Table, wr: &Wr, vals: &[Value]) -> Vec<u8> {
        record::encode_fields(t.storage.len(), |i| &vals[t.storage[i]], self.enc, self.small_ints.get(), &|i| wr.reals.get(i).copied().unwrap_or(false))
    }

    fn wr_key(&self, wr: &Wr, vals: &[Value]) -> Vec<Value> {
        wr.pk.iter().map(|&c| vals[c].clone()).collect()
    }

    /// Two primary keys equal, as the table compares them.
    fn wr_same(&self, wr: &Wr, a: &[Value], b: &[Value]) -> bool {
        a.iter().zip(b).zip(&wr.colls).all(|((x, y), c)| compare(x, y, *c) == Ordering::Equal)
    }

    /// The row with primary key `key`, if there is one.
    fn wr_find(&self, t: &Table, wr: &Wr, key: &[Value]) -> Result<Option<Vec<Value>>> {
        let enc = self.enc;
        let prefix = |p: &[u8]| -> Result<Ordering> {
            let v = record::decode(p, enc)?;
            for (i, k) in key.iter().enumerate() {
                let Some(x) = v.get(i) else { return Ok(Ordering::Less) };
                let mut o = compare(x, k, wr.colls[i]);
                if wr.descs[i] {
                    o = o.reverse();
                }
                if o != Ordering::Equal {
                    return Ok(o);
                }
            }
            Ok(Ordering::Equal)
        };
        let mut scan = Scan::new(self.pager(), self.usable.get(), t.root, true);
        scan.seek_index(&prefix)?;
        if let Some(e) = scan.next() {
            let e = e?;
            if prefix(&e.payload)? == Ordering::Equal {
                return Ok(Some(assemble(t, 0, record::decode(&e.payload, enc)?)?.values));
            }
        }
        Ok(None)
    }

    fn wr_ix_entry(&self, ix: &Ix, vals: &[Value]) -> Vec<u8> {
        let fields: Vec<&Value> = ix.cols.iter().chain(&ix.tail).map(|&c| &vals[c]).collect();
        record::encode_fields(fields.len(), |i| fields[i], self.enc, self.small_ints.get(), &|i| ix.reals.get(i).copied().unwrap_or(false))
    }

    fn wr_ix_add(&self, ix: &Ix, vals: &[Value]) -> Result<()> {
        let e = self.wr_ix_entry(ix, vals);
        let enc = self.enc;
        self.tree(ix.root, true).insert_entry(&e, &|a: &[u8], b: &[u8]| cmp_entries(a, b, &ix.colls, &ix.descs, enc))
    }

    fn wr_ix_remove(&self, ix: &Ix, vals: &[Value]) -> Result<()> {
        let e = self.wr_ix_entry(ix, vals);
        let enc = self.enc;
        self.tree(ix.root, true).delete_entry(&e, &|a: &[u8], b: &[u8]| cmp_entries(a, b, &ix.colls, &ix.descs, enc))?;
        Ok(())
    }

    /// The primary keys of the rows a UNIQUE index already has `vals`'s key for, but for `own`.
    fn wr_unique(&self, ix: &Ix, wr: &Wr, vals: &[Value], own: Option<&[Value]>) -> Result<Vec<Vec<Value>>> {
        let key: Vec<Value> = ix.cols.iter().map(|&c| vals[c].clone()).collect();
        if key.iter().any(|v| matches!(v, Value::Null)) {
            return Ok(Vec::new());
        }
        let enc = self.enc;
        let prefix = |p: &[u8]| -> Result<Ordering> {
            let v = record::decode(p, enc)?;
            for (i, k) in key.iter().enumerate() {
                let Some(x) = v.get(i) else { return Ok(Ordering::Less) };
                let mut o = compare(x, k, ix.colls[i]);
                if ix.descs[i] {
                    o = o.reverse();
                }
                if o != Ordering::Equal {
                    return Ok(o);
                }
            }
            Ok(Ordering::Equal)
        };
        let mut scan = Scan::new(self.pager(), self.usable.get(), ix.root, true);
        scan.seek_index(&prefix)?;
        let mut out = Vec::new();
        for e in scan {
            let e = e?;
            if prefix(&e.payload)? != Ordering::Equal {
                break;
            }
            let v = record::decode(&e.payload, enc)?;
            // The primary key, from the index's columns and its tail.
            let mut row = vec![Value::Null; vals.len()];
            for (i, &c) in ix.cols.iter().chain(&ix.tail).enumerate() {
                if let Some(x) = v.get(i) {
                    row[c] = x.clone();
                }
            }
            let pk = self.wr_key(wr, &row);
            if !own.is_some_and(|o| self.wr_same(wr, o, &pk)) {
                out.push(pk);
            }
        }
        Ok(out)
    }

    fn wr_pk_names(&self, t: &Table, wr: &Wr) -> String {
        wr.pk.iter().map(|&c| format!("{}.{}", t.name, t.columns[c].name)).collect::<Vec<_>>().join(", ")
    }

    /// The row's PRIMARY KEY and UNIQUE conflicts dealt with (`own`: the row's own key, for an
    /// UPDATE). False: OR IGNORE skips the row.
    fn wr_conflicts(&self, info: &Info, wr: &Wr, vals: &[Value], own: Option<&[Value]>, conflict: Conflict) -> Result<bool> {
        let t = &info.t;
        let key = self.wr_key(wr, vals);
        // The key among the indexes, in the order SQLite checks them (see `info`).
        let steps = (0..info.ixs.len()).map(Some).take(info.pk_at).chain(std::iter::once(None)).chain((info.pk_at..info.ixs.len()).map(Some));
        for step in steps {
            let (hits, own_conf, msg) = match step {
                None => {
                    if own.is_some_and(|o| self.wr_same(wr, o, &key)) || self.wr_find(t, wr, &key)?.is_none() {
                        continue;
                    }
                    (vec![key.clone()], info.pk_conf, format!("UNIQUE constraint failed: {}", self.wr_pk_names(t, wr)))
                }
                Some(k) => {
                    let ix = &info.ixs[k];
                    if !ix.unique {
                        continue;
                    }
                    let hits = self.wr_unique(ix, wr, vals, own)?;
                    if hits.is_empty() {
                        continue;
                    }
                    (hits, ix.conf, format!("UNIQUE constraint failed: {}", self.ix_cols(t, ix)))
                }
            };
            match mode(conflict, own_conf) {
                Conflict::Ignore => return Ok(false),
                Conflict::Replace => {
                    for v in hits {
                        if let Some(row) = self.wr_find(t, wr, &v)? {
                            self.wr_remove_row(info, wr, &row)?;
                        }
                    }
                }
                m => return Err(constraint_failed(m, msg)),
            }
        }
        Ok(true)
    }

    fn wr_write_row(&self, info: &Info, wr: &Wr, vals: &[Value]) -> Result<()> {
        let rec = self.wr_record(&info.t, wr, vals);
        let (n, enc) = (wr.pk.len(), self.enc);
        self.tree(info.t.root, true).insert_entry(&rec, &|a: &[u8], b: &[u8]| cmp_prefix(a, b, n, &wr.colls, &wr.descs, enc))?;
        for ix in &info.ixs {
            self.wr_ix_add(ix, vals)?;
        }
        Ok(())
    }

    fn wr_remove_row(&self, info: &Info, wr: &Wr, vals: &[Value]) -> Result<()> {
        for ix in &info.ixs {
            self.wr_ix_remove(ix, vals)?;
        }
        let rec = self.wr_record(&info.t, wr, vals);
        let (n, enc) = (wr.pk.len(), self.enc);
        self.tree(info.t.root, true).delete_entry(&rec, &|a: &[u8], b: &[u8]| cmp_prefix(a, b, n, &wr.colls, &wr.descs, enc))?;
        Ok(())
    }

    fn wr_refuse_fks(&self, t: &Table) -> Result<()> {
        if self.has_triggers(&t.name) {
            return Err(Error::Unsupported(format!("triggers on a WITHOUT ROWID table ({}) (a later stage)", t.name)));
        }
        if self.db.fk_on.get() && (!t.foreign_keys.is_empty() || !super::fkey::children_of(self.db, &t.name).is_empty()) {
            return Err(Error::Unsupported(format!("foreign keys on WITHOUT ROWID table {} (a later stage)", t.name)));
        }
        if self.upsert.borrow().as_ref().is_some_and(|u| u.0.eq_ignore_ascii_case(&t.name)) {
            return Err(Error::Unsupported(format!("ON CONFLICT ... DO on WITHOUT ROWID table {} (a later stage)", t.name)));
        }
        Ok(())
    }

    /// The PRIMARY KEY's columns may not be NULL in a WITHOUT ROWID table.
    fn wr_not_null(&self, t: &Table, wr: &Wr, vals: &[Value]) -> Result<()> {
        if let Some(&c) = wr.pk.iter().find(|&&c| matches!(vals[c], Value::Null)) {
            return Err(sql_err(format!("NOT NULL constraint failed: {}.{}", t.name, t.columns[c].name)));
        }
        Ok(())
    }

    fn wr_insert(&self, info: &Info, conflict: Conflict, mut vals: Vec<Value>) -> Result<bool> {
        let t = &info.t;
        self.wr_refuse_fks(t)?;
        let wr = self.wr(t)?;
        for (i, c) in t.columns.iter().enumerate() {
            vals[i] = apply_affinity(std::mem::replace(&mut vals[i], Value::Null), c.affinity);
        }
        self.fill_generated(t, &mut vals)?;
        if !self.check_row(t, &info.checks, &mut vals, conflict)? {
            return Ok(false);
        }
        self.wr_not_null(t, &wr, &vals)?;
        if !self.wr_conflicts(info, &wr, &vals, None, conflict)? {
            return Ok(false);
        }
        self.wr_write_row(info, &wr, &vals)?;
        self.returned(t, &vals, 0)?;
        Ok(true)
    }

    /// The rows a WHERE picks (all read before any changes): for each, the SET values, then
    /// the row.
    fn wr_pick(&self, t: &Table, extra: Vec<Expr>, filter: Option<Expr>, params: &[Value]) -> Result<Vec<Vec<Value>>> {
        let mut cols: Vec<ResultCol> = extra.into_iter().map(|e| ResultCol::Expr(e, None, String::new())).collect();
        cols.extend(t.columns.iter().map(|c| ResultCol::Expr(Expr::Col { table: Some(t.name.clone()), name: c.name.clone(), dq: false }, None, String::new())));
        let sel = Select {
            with: self.with.borrow().clone(),
            first: Core::Select { distinct: false, cols, from: Some(From { first: Source::Table { name: t.name.clone(), alias: None, indexed: None, schema: self.src_schema() }, joins: Vec::new() }), filter, group: Vec::new(), having: None },
            rest: Vec::new(),
            order: Vec::new(),
            limit: None,
            offset: None,
        };
        super::exec::select_rows(self.db, &sel, params)
    }

    fn wr_update(&self, info: &Info, conflict: Conflict, sets: Vec<(String, Expr)>, filter: Option<Expr>, params: &[Value]) -> Result<usize> {
        let t = &info.t;
        self.wr_refuse_fks(t)?;
        let wr = self.wr(t)?;
        let mut targets = Vec::new();
        let mut exprs = Vec::new();
        for (name, e) in sets {
            let ci = t.columns.iter().position(|c| c.name.eq_ignore_ascii_case(&name)).ok_or_else(|| sql_err(format!("no such column: {name}")))?;
            targets.push(ci);
            exprs.push(e);
        }
        let k = exprs.len();
        let mut n = 0;
        // A SET with a subquery: each row's SET worked out again when its turn comes, from the
        // row as it is then (see `update`), by its key.
        let reads = exprs.iter().any(reads_subquery);
        let pk: Vec<usize> = t.primary_key.iter().filter_map(|p| t.columns.iter().position(|c| c.name.eq_ignore_ascii_case(p))).collect();
        let again = if reads {
            let mut at: Option<Expr> = None;
            for (j, &c) in pk.iter().enumerate() {
                let eq = Expr::Bin(BinOp::Eq, Box::new(Expr::Col { table: Some(t.name.clone()), name: t.columns[c].name.clone(), dq: false }), Box::new(Expr::Param(params.len() + j)));
                at = Some(match at {
                    Some(a) => Expr::Bin(BinOp::And, Box::new(a), Box::new(eq)),
                    None => eq,
                });
            }
            let mut cols: Vec<ResultCol> = exprs.iter().cloned().map(|e| ResultCol::Expr(e, None, String::new())).collect();
            cols.extend(t.columns.iter().map(|c| ResultCol::Expr(Expr::Col { table: Some(t.name.clone()), name: c.name.clone(), dq: false }, None, String::new())));
            let sel = Select { with: self.with.borrow().clone(), first: Core::Select { distinct: false, cols, from: Some(From { first: Source::Table { name: t.name.clone(), alias: None, indexed: None, schema: self.src_schema() }, joins: Vec::new() }), filter: at, group: Vec::new(), having: None }, rest: Vec::new(), order: Vec::new(), limit: None, offset: None };
            Some(super::exec::compile_select(self.db, &sel)?)
        } else {
            None
        };
        let runner = super::exec::Runner::new(self.db);
        for mut r in self.wr_pick(t, exprs, filter, params)? {
            let mut old = r.split_off(k);
            if let Some(plan) = &again {
                let mut p = params.to_vec();
                p.extend(pk.iter().map(|&c| old[c].clone()));
                let mut now = None;
                super::exec::run_plan_in(&runner, plan, &p, &mut |row| {
                    now = Some(row.to_vec());
                    Ok(false)
                })?;
                let Some(mut now) = now else { continue };
                old = now.split_off(k);
                r = now;
            }
            let own = self.wr_key(&wr, &old);
            // Rows changed earlier in this statement may have moved this one (OR REPLACE): only
            // a row still there is changed.
            if self.wr_find(t, &wr, &own)?.is_none() {
                continue;
            }
            let mut vals = old.clone();
            for (j, &ci) in targets.iter().enumerate() {
                vals[ci] = std::mem::replace(&mut r[j], Value::Null);
            }
            for (i, c) in t.columns.iter().enumerate() {
                vals[i] = apply_affinity(std::mem::replace(&mut vals[i], Value::Null), c.affinity);
            }
            self.fill_generated(t, &mut vals)?;
            if !self.check_row(t, &info.checks, &mut vals, conflict)? {
                continue;
            }
            self.wr_not_null(t, &wr, &vals)?;
            if !self.wr_conflicts(info, &wr, &vals, Some(&own), conflict)? {
                continue;
            }
            self.wr_remove_row(info, &wr, &old)?;
            self.wr_write_row(info, &wr, &vals)?;
            self.returned(t, &vals, 0)?;
            n += 1;
            self.progressed();
        }
        Ok(n)
    }

    fn wr_delete(&self, info: &Info, filter: Option<Expr>, params: &[Value]) -> Result<usize> {
        let t = &info.t;
        self.wr_refuse_fks(t)?;
        let wr = self.wr(t)?;
        if filter.is_none() && self.ret.borrow().is_none() {
            let n = Scan::new(self.pager(), self.usable.get(), t.root, true).count();
            self.tree(t.root, true).clear()?;
            for ix in &info.ixs {
                self.tree(ix.root, true).clear()?;
            }
            return Ok(n);
        }
        let mut n = 0;
        for old in self.wr_pick(t, Vec::new(), filter, params)? {
            self.wr_remove_row(info, &wr, &old)?;
            self.returned(t, &old, 0)?;
            n += 1;
            self.progressed();
        }
        Ok(n)
    }

    /// CREATE INDEX on a WITHOUT ROWID table: its entries end with the primary key.
    fn wr_create_index(&self, t: &Table, name: &str, unique: bool, sql: &str) -> Result<usize> {
        let (cols, partial) = schema::parse_index(sql);
        let Some(cols) = cols.filter(|_| !partial) else {
            return Err(Error::Unsupported(format!("an index on expressions or a partial index on WITHOUT ROWID table {} (a later stage)", t.name)));
        };
        let wr = self.wr(t)?;
        let mut ix = Ix { name: name.to_string(), root: 0, cols: Vec::new(), computed: None, tail: Vec::new(), reals: Vec::new(), colls: Vec::new(), descs: Vec::new(), unique, conf: None, rank: 0 };
        for c in &cols {
            let ci = t.columns.iter().position(|x| x.name.eq_ignore_ascii_case(&c.name)).ok_or_else(|| sql_err(format!("no such column: {}", c.name)))?;
            ix.cols.push(ci);
            ix.reals.push(t.columns[ci].affinity == Affinity::Real);
            ix.colls.push(Coll::from_name(c.collation.as_deref().or(t.columns[ci].collation.as_deref()).unwrap_or("BINARY")).ok_or_else(|| sql_err("no such collation sequence"))?);
            ix.descs.push(c.desc);
        }
        self.wr_tail(t, &wr, &mut ix)?;
        ix.root = self.alloc_root()?;
        self.tree(ix.root, true).init_root(ix.root)?;
        self.insert_schema_row("index", name, &t.name, ix.root, Some(sql))?;
        let rows: Vec<Vec<Value>> = Scan::new(self.pager(), self.usable.get(), t.root, true).map(|e| e.and_then(|e| Ok(assemble(t, 0, record::decode(&e.payload, self.enc)?)?.values))).collect::<Result<_>>()?;
        for vals in rows {
            if unique && !self.wr_unique(&ix, &wr, &vals, Some(&self.wr_key(&wr, &vals)))?.is_empty() {
                return Err(sql_err(format!("UNIQUE constraint failed: {}", self.ix_cols(t, &ix))));
            }
            self.wr_ix_add(&ix, &vals)?;
        }
        self.schema_changed()?;
        Ok(0)
    }
}

// ------------------------------------------------------------ Compiled Fast DML Plans

#[inline]
fn val_to_raw_utf8(v: &Value, is_real_col: bool) -> record::Raw<'_> {
    match v {
        Value::Null => record::Raw::Null,
        Value::Integer(i) => record::Raw::Int(*i),
        Value::Real(r) => {
            if is_real_col {
                if let Some(i) = record::real_as_int(*r) {
                    return record::Raw::Int(i);
                }
            }
            record::Raw::Real(*r)
        }
        Value::Text(s) => record::Raw::Text(s.as_bytes()),
        Value::Blob(b) => record::Raw::Blob(b.as_slice()),
    }
}

#[inline]
fn affinity_if_changed(v: &Value, a: Affinity) -> Option<Value> {
    match a {
        Affinity::Blob => None,
        Affinity::Text => match v {
            Value::Integer(_) | Value::Real(_) => Some(apply_affinity(v.clone(), a)),
            _ => None,
        },
        Affinity::Integer | Affinity::Numeric => match v {
            Value::Text(_) | Value::Real(_) => Some(apply_affinity(v.clone(), a)),
            _ => None,
        },
        Affinity::Real => match v {
            Value::Text(_) => Some(apply_affinity(v.clone(), a)),
            Value::Integer(i) => Some(Value::Real(*i as f64)),
            _ => None,
        },
    }
}

#[derive(Clone)]
enum FastColSrc {
    /// Constant literal or column default, already converted to column affinity (or raw for rowid).
    Lit(Value),
    /// Parameter index `?N`.
    Param(usize),
    // Negated parameter is handled via general path; negated literal is folded into `Lit`.
}

#[derive(Clone, Copy)]
enum FastStrict {
    Any,
    Int,
    Real,
    Text,
    Blob,
}

#[derive(Clone, Copy)]
enum FastColCheck {
    /// `length(?col) <= max` (SQLite character length up to first NUL).
    MaxCharLen { col: usize, max: i64 },
    /// `length(CAST(?col AS BLOB)) <= max` (byte length).
    MaxByteLen { col: usize, max: i64 },
    /// `?col IS NULL OR (typeof(?col) = 'integer' [AND range])`.
    IntRange { col: usize, lo: i64, hi: i64 },
}

impl FastColCheck {
    #[inline]
    fn check(&self, v: &Value) -> bool {
        match *self {
            FastColCheck::MaxCharLen { max, .. } => match v {
                Value::Null => true,
                Value::Text(s) => {
                    if max >= 0 && (s.len() as i64) <= max {
                        true
                    } else {
                        let pre = match s.as_bytes().iter().position(|&b| b == 0) {
                            Some(p) => &s[..p],
                            None => s.as_str(),
                        };
                        (pre.chars().count() as i64) <= max
                    }
                }
                Value::Blob(b) => (b.len() as i64) <= max,
                other => {
                    let s = super::convert::to_text(other).unwrap_or_default();
                    (s.chars().count() as i64) <= max
                }
            },
            FastColCheck::MaxByteLen { max, .. } => match v {
                Value::Null => true,
                Value::Text(s) => (s.len() as i64) <= max,
                Value::Blob(b) => (b.len() as i64) <= max,
                other => {
                    let s = super::convert::to_text(other).unwrap_or_default();
                    (s.len() as i64) <= max
                }
            },
            FastColCheck::IntRange { lo, hi, .. } => match v {
                Value::Null => true,
                Value::Integer(x) => *x >= lo && *x <= hi,
                _ => false,
            },
        }
    }

    #[inline]
    fn col(&self) -> usize {
        match *self {
            FastColCheck::MaxCharLen { col, .. }
            | FastColCheck::MaxByteLen { col, .. }
            | FastColCheck::IntRange { col, .. } => col,
        }
    }
}

fn compile_fast_col_check(e: &Expr) -> Option<FastColCheck> {
    fn lit_i64(e: &Expr) -> Option<i64> {
        match e {
            Expr::Lit(Value::Integer(n)) => Some(*n),
            Expr::Unary(UnOp::Neg, inner) => match &**inner {
                Expr::Lit(Value::Integer(n)) => n.checked_neg(),
                _ => None,
            },
            _ => None,
        }
    }
    fn is_typeof_int(e: &Expr, want_col: usize) -> bool {
        let Expr::Bin(BinOp::Eq, l, r) = e else { return false };
        let Expr::Func { name, args, star: false, distinct: false, order, filter: None } = &**l else { return false };
        if !name.eq_ignore_ascii_case("typeof") || !order.is_empty() || args.len() != 1 {
            return false;
        }
        matches!(&args[0], Expr::Param(c) if *c == want_col) && matches!(&**r, Expr::Lit(Value::Text(s)) if s == "integer")
    }
    match e {
        Expr::Bin(BinOp::Le, lhs, rhs) => {
            let max = lit_i64(rhs)?;
            let Expr::Func { name, args, star: false, distinct: false, order, filter: None } = &**lhs else { return None };
            if !name.eq_ignore_ascii_case("length") || !order.is_empty() || args.len() != 1 {
                return None;
            }
            match &args[0] {
                Expr::Param(col) => Some(FastColCheck::MaxCharLen { col: *col, max }),
                Expr::Cast(inner, ty) if ty.eq_ignore_ascii_case("BLOB") => match &**inner {
                    Expr::Param(col) => Some(FastColCheck::MaxByteLen { col: *col, max }),
                    _ => None,
                },
                _ => None,
            }
        }
        Expr::Bin(BinOp::Or, is_null, rhs) => {
            let Expr::Is { l, r, not: false } = &**is_null else { return None };
            let Expr::Param(col) = &**l else { return None };
            if !matches!(&**r, Expr::Lit(Value::Null)) {
                return None;
            }
            let col = *col;
            if is_typeof_int(rhs, col) {
                return Some(FastColCheck::IntRange { col, lo: i64::MIN, hi: i64::MAX });
            }
            let Expr::Bin(BinOp::And, tf, rng) = &**rhs else { return None };
            if !is_typeof_int(tf, col) {
                return None;
            }
            match &**rng {
                Expr::Lit(Value::Integer(1)) => Some(FastColCheck::IntRange { col, lo: i64::MIN, hi: i64::MAX }),
                Expr::Bin(BinOp::Ge, p2, zero) if matches!(&**p2, Expr::Param(c2) if *c2 == col) && lit_i64(zero) == Some(0) => {
                    Some(FastColCheck::IntRange { col, lo: 0, hi: i64::MAX })
                }
                Expr::Between { e: pe, lo, hi, not: false } if matches!(&**pe, Expr::Param(c2) if *c2 == col) => {
                    Some(FastColCheck::IntRange { col, lo: lit_i64(lo)?, hi: lit_i64(hi)? })
                }
                _ => None,
            }
        }
        _ => None,
    }
}

struct FastInsertScratch {
    owned: Vec<Value>,
    cell_buf: Vec<u8>,
    ix_buf: Vec<u8>,
}

struct FastInsertPlan {
    info: Rc<Info>,
    conflict: Conflict,
    usable: usize,
    enc: TextEncoding,
    small_ints: bool,
    col_srcs: Vec<FastColSrc>,
    affs: Vec<Affinity>,
    not_nulls: Vec<bool>,
    strict_kinds: Vec<FastStrict>,
    real_storage: Vec<bool>,
    explicit_rowid: Option<FastColSrc>,
    has_unique_ix: bool,
    fast_checks: Vec<(FastColCheck, usize)>,
    check_plan: Option<Rc<super::exec::SelPlan>>,
    append_hint: std::cell::Cell<AppendHint>,
    ix_hints: Vec<std::cell::Cell<IxHint>>,
    scratch: RefCell<FastInsertScratch>,
}

struct FastUpdatePlan {
    info: Rc<Info>,
    plan: FastPlan,
    conflict: Conflict,
    no_where: bool,
    targets: Vec<usize>,
    sel_plan: Rc<super::exec::SelPlan>,
    check_plan: Option<Rc<super::exec::SelPlan>>,
    cached_direct: RefCell<Option<(super::exec::DirectKind, super::exec::DirectEval)>>,
}

struct FastDeletePlan {
    info: Rc<Info>,
    del_read: Vec<bool>,
    /// `None` means `DELETE FROM table` with no `WHERE` (truncate all pages).
    sel_plan: Option<Rc<super::exec::SelPlan>>,
    cached_direct: RefCell<Option<(super::exec::DirectKind, super::exec::DirectEval)>>,
}

enum FastDml {
    Insert(FastInsertPlan),
    Update(FastUpdatePlan),
    Delete(FastDeletePlan),
}

/// A kept plan, and whether its table is free of foreign keys (none of its own, none pointing at
/// it): only then may it run while foreign keys are on, there being nothing to check. Worked out
/// when the plan is made; the plan goes with the schema it was made under (its cookie).
struct KeptDml {
    dml: FastDml,
    fk_free: bool,
}

/// No foreign key of `table`'s own, and none in another table pointing at it.
fn fk_free(db: &Database, table: &str) -> bool {
    db.cached_table(table).is_some_and(|t| t.foreign_keys.is_empty()) && super::fkey::children_of(db, table).is_empty()
}

#[inline]
fn try_run_cached_dml(db: &Database, sql: &str, params: &[Value]) -> Option<Result<usize>> {
    let cookie = db.schema_cookie();
    let hit: Option<Rc<dyn std::any::Any>> = {
        let last = db.last_dml.borrow();
        match last.as_ref() {
            Some((s, c, plan)) if *c == cookie && s == sql => Some(plan.clone()),
            _ => None,
        }
    };
    let any_plan = match hit {
        Some(p) => p,
        None => {
            let found = db.dml_plans.borrow().get(sql).filter(|(c, _)| *c == cookie).map(|(_, p)| p.clone())?;
            *db.last_dml.borrow_mut() = Some((sql.to_string(), cookie, found.clone()));
            found
        }
    };
    let kept = any_plan.downcast_ref::<KeptDml>()?;
    // The plan was chosen by the schema this connection last saw. Taking the write lock notices
    // another program's commit (and reads its schema), so lock first and look again: a plan made
    // for a schema that has gone points at root pages that may now be another table's.
    if let Err(e) = db.check_writable() {
        return Some(Err(e));
    }
    if let Err(e) = db.begin_write() {
        db.unlock_if_idle();
        return Some(Err(e));
    }
    if db.schema_cookie() != cookie || (db.fk_on.get() && !kept.fk_free) {
        if db.schema_cookie() != cookie {
            *db.last_dml.borrow_mut() = None;
        }
        db.unlock_if_idle();
        return None;
    }
    Some(run_fast_dml(db, &kept.dml, params))
}

/// The same values, of the same types (1 and 1.0 differ, as do 'a' and x'61').
fn same_values(a: &[Value], b: &[Value]) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|(x, y)| match (x, y) {
            (Value::Null, Value::Null) => true,
            (Value::Integer(p), Value::Integer(q)) => p == q,
            (Value::Real(p), Value::Real(q)) => p.to_bits() == q.to_bits(),
            (Value::Text(p), Value::Text(q)) => p == q,
            (Value::Blob(p), Value::Blob(q)) => p == q,
            _ => false,
        })
}

/// An INSERT's text with each written-out value replaced by `?`, and the values: strings, numbers
/// (with a minus sign right after `(` or `,`), blobs and NULL, read as the lexer and parser read
/// them. None for anything else (not an INSERT, a comment, a parameter, a hex number, a `;`
/// before the end): such a statement goes the usual way. Whether the masked text is an INSERT of
/// one row of values at all is learned from the parser, the first time (`literal_shapes`).
fn mask_values(sql: &str) -> Option<(String, Vec<Value>)> {
    let b = sql.as_bytes();
    let lead = b.iter().take_while(|c| c.is_ascii_whitespace()).count();
    if !b.get(lead..lead + 6).is_some_and(|w| w.eq_ignore_ascii_case(b"INSERT")) {
        return None;
    }
    let ident = |c: u8| c.is_ascii_alphanumeric() || c == b'_' || c == b'$' || c >= 0x80;
    let number_at = |k: usize| b.get(k).is_some_and(|d| d.is_ascii_digit()) || (b.get(k) == Some(&b'.') && b.get(k + 1).is_some_and(|d| d.is_ascii_digit()));
    let mut out = String::with_capacity(sql.len());
    let mut vals = Vec::new();
    // The last byte written that wasn't a space: a minus after `(` or `,` is a value's sign.
    let mut last = 0u8;
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        match c {
            b'-' if b.get(i + 1) == Some(&b'-') => return None,
            b'/' if b.get(i + 1) == Some(&b'*') => return None,
            b'?' | b':' | b'@' => return None,
            b';' => {
                if b[i + 1..].iter().all(|c| c.is_ascii_whitespace() || *c == b';') {
                    break;
                }
                return None;
            }
            b'\'' => {
                let (text, end) = quoted_text(sql, i, b'\'')?;
                vals.push(Value::Text(text));
                out.push('?');
                last = b'?';
                i = end;
                continue;
            }
            b'x' | b'X' if b.get(i + 1) == Some(&b'\'') && (i == 0 || !ident(b[i - 1])) => {
                let (hex, end) = quoted_text(sql, i + 1, b'\'')?;
                if hex.len() % 2 != 0 || !hex.bytes().all(|h| h.is_ascii_hexdigit()) {
                    return None;
                }
                vals.push(Value::Blob((0..hex.len()).step_by(2).map(|k| u8::from_str_radix(&hex[k..k + 2], 16).expect("hex")).collect()));
                out.push('?');
                last = b'?';
                i = end;
                continue;
            }
            b'"' | b'`' | b'[' => {
                // A quoted name: copied as it is.
                let close = if c == b'[' { b']' } else { c };
                let mut j = i + 1;
                loop {
                    match b.get(j) {
                        None => return None,
                        Some(&ch) if ch == close => {
                            if close != b']' && b.get(j + 1) == Some(&close) {
                                j += 2;
                            } else {
                                j += 1;
                                break;
                            }
                        }
                        Some(_) => j += 1,
                    }
                }
                out.push_str(&sql[i..j]);
                last = close;
                i = j;
                continue;
            }
            _ => {}
        }
        // A minus sign before a number, as the first thing of a value: folded into it, as the
        // kept plan folds `-5` (compile_src_expr).
        let mut neg = false;
        let mut s = i;
        if c == b'-' && matches!(last, b'(' | b',') {
            let mut k = i + 1;
            while b.get(k).is_some_and(|c| c.is_ascii_whitespace()) {
                k += 1;
            }
            if number_at(k) {
                neg = true;
                s = k;
            }
        }
        if (neg || (number_at(i) && (i == 0 || !ident(b[i - 1])))) && !(b[s] == b'0' && matches!(b.get(s + 1), Some(b'x' | b'X'))) {
            // A number as the lexer reads one: digits and points, then an exponent.
            let mut e = s;
            while e < b.len() && (b[e].is_ascii_digit() || b[e] == b'.') {
                e += 1;
            }
            if matches!(b.get(e), Some(b'e' | b'E')) {
                let mut j = e + 1;
                if matches!(b.get(j), Some(b'+' | b'-')) {
                    j += 1;
                }
                if b.get(j).is_some_and(|d| d.is_ascii_digit()) {
                    e = j;
                    while e < b.len() && b[e].is_ascii_digit() {
                        e += 1;
                    }
                }
            }
            if e < b.len() && ident(b[e]) {
                return None;
            }
            let v = super::parser::number(&sql[s..e]).ok()?;
            vals.push(if neg && &sql[s..e] == "9223372036854775808" {
                // As the parser's unary(): -9223372036854775808 is an integer.
                Value::Integer(i64::MIN)
            } else if neg {
                match v {
                    Value::Integer(n) => Value::Integer(n.checked_neg()?),
                    Value::Real(r) => Value::Real(-r),
                    _ => return None,
                }
            } else {
                v
            });
            out.push('?');
            last = b'?';
            i = e;
            continue;
        }
        if ident(c) {
            let mut e = i;
            while e < b.len() && ident(b[e]) {
                e += 1;
            }
            let w = &sql[i..e];
            if w.eq_ignore_ascii_case("NULL") {
                vals.push(Value::Null);
                out.push('?');
                last = b'?';
            } else {
                out.push_str(w);
                last = b'a';
            }
            i = e;
            continue;
        }
        out.push(c as char);
        if !c.is_ascii_whitespace() {
            last = c;
        }
        i += 1;
    }
    Some((out, vals))
}

/// A quoted string starting at `at` (its opening quote): its text, with doubled quotes made one,
/// and where it ends.
fn quoted_text(sql: &str, at: usize, q: u8) -> Option<(String, usize)> {
    let b = sql.as_bytes();
    let mut v = Vec::new();
    let mut i = at + 1;
    loop {
        match b.get(i) {
            None => return None,
            Some(&ch) if ch == q => {
                if b.get(i + 1) == Some(&q) {
                    v.push(q);
                    i += 2;
                } else {
                    return Some((String::from_utf8(v).ok()?, i + 1));
                }
            }
            Some(&ch) => {
                v.push(ch);
                i += 1;
            }
        }
    }
}

/// An INSERT of one row of written-out values and no parameters (what PHP without prepare and a
/// dump being imported send, each with its own SQL text): the key of its shape (table, columns,
/// OR mode, how many values), the same statement with `?1, ?2, ...` in place of the values, and the
/// values as those parameters. Its plan is then kept once for the shape, not made again for every
/// row's text. The values are only those the kept plan takes as written (compile_src_expr).
fn literal_insert(st: &Stmt, params: &[Value]) -> Option<(String, Stmt, Vec<Value>)> {
    let Stmt::Insert { with, conflict, table, columns, source: InsertSource::Select(s), upsert, returning, .. } = st else { return None };
    if !with.is_empty() || !params.is_empty() || !upsert.is_empty() || returning.is_some() || !s.with.is_empty() || !s.rest.is_empty() || !s.order.is_empty() || s.limit.is_some() || s.offset.is_some() {
        return None;
    }
    let Core::Values(rows) = &s.first else { return None };
    let [row] = rows.as_slice() else { return None };
    let mut vals = Vec::with_capacity(row.len());
    for e in row {
        vals.push(match compile_src_expr(e)? {
            FastColSrc::Lit(v) => v,
            FastColSrc::Param(_) => return None,
        });
    }
    // NUL can't be in SQL text, so a shape's key never meets a statement's.
    let key = format!("\0insert\0{table}\0{}\0{conflict:?}\0{}", columns.join("\0"), row.len());
    let mut shaped_sel = s.clone();
    shaped_sel.first = Core::Values(vec![(0..row.len()).map(Expr::Param).collect()]);
    let mut shaped = st.clone();
    if let Stmt::Insert { source, .. } = &mut shaped {
        *source = InsertSource::Select(shaped_sel);
    }
    Some((key, shaped, vals))
}

fn try_compile_and_run_dml(db: &Database, sql: &str, st: &Stmt, params: &[Value]) -> Option<Result<usize>> {
    // With a database attached a name may mean a table of another file: the usual way, no plan
    // kept (an ATTACH or a DETACH forgets the kept ones).
    if db.has_attached() || !matches!(st, Stmt::Insert { .. } | Stmt::Update { .. } | Stmt::Delete { .. }) {
        return None;
    }
    // `main.t` or `temp.t`: as the bare name when that finds the same table, else the usual way.
    let st = &*resolve_qualified(db, st);
    if qualified_name(st).is_some() {
        return None;
    }
    // As run_one does: the write lock (and with it the schema as the file holds it now) before
    // the plan is made from the schema.
    if let Err(e) = db.check_writable() {
        return Some(Err(e));
    }
    if let Err(e) = db.begin_write() {
        db.unlock_if_idle();
        return Some(Err(e));
    }
    // With foreign keys on, a table a key touches goes the usual way (its keys are checked there).
    let table = match st {
        Stmt::Insert { table, .. } | Stmt::Update { table, .. } | Stmt::Delete { table, .. } => table.as_str(),
        _ => "",
    };
    let free = fk_free(db, table);
    if db.fk_on.get() && !free {
        db.unlock_if_idle();
        return None;
    }
    let fast = match compile_dml(db, st) {
        Ok(Some(f)) => f,
        Ok(None) => {
            db.unlock_if_idle();
            return None;
        }
        Err(e) => {
            db.unlock_if_idle();
            return Some(Err(e));
        }
    };
    let cookie = db.schema_cookie();
    let rc: Rc<dyn std::any::Any> = Rc::new(KeptDml { dml: fast, fk_free: free });
    {
        let mut map = db.dml_plans.borrow_mut();
        if map.len() >= 256 {
            map.clear();
        }
        map.insert(sql.to_string(), (cookie, rc.clone()));
    }
    *db.last_dml.borrow_mut() = Some((sql.to_string(), cookie, rc.clone()));
    let kept = rc.downcast_ref::<KeptDml>().expect("just created");
    Some(run_fast_dml(db, &kept.dml, params))
}

/// The fast plan of an INSERT, UPDATE or DELETE, if it can have one.
fn compile_dml(db: &Database, st: &Stmt) -> Result<Option<FastDml>> {
    // A statement with a WITH before it goes the usual way (its queries are made inside it).
    if let Stmt::Insert { with, .. } | Stmt::Update { with, .. } | Stmt::Delete { with, .. } = st {
        if !with.is_empty() {
            return Ok(None);
        }
    }
    Ok(Some(match st {
        Stmt::Insert { conflict, table, columns, source, upsert, returning, .. } => {
            match compile_fast_insert(db, *conflict, table, columns, source, upsert, returning) {
                Ok(Some(plan)) => FastDml::Insert(plan),
                Ok(None) => return Ok(None),
                Err(e) => return Err(e),
            }
        }
        Stmt::Update { conflict, table, sets, from, filter, returning, .. } => {
            if db.safe_mode() && filter.is_none() && from.is_none() {
                return Ok(None);
            }
            match compile_fast_update(db, *conflict, table, sets, from.as_ref(), filter.as_ref(), returning) {
                Ok(Some(plan)) => FastDml::Update(plan),
                Ok(None) => return Ok(None),
                Err(e) => return Err(e),
            }
        }
        Stmt::Delete { table, filter, returning, .. } => {
            if db.safe_mode() && filter.is_none() {
                return Ok(None);
            }
            match compile_fast_delete(db, table, filter.as_ref(), returning) {
                Ok(Some(plan)) => FastDml::Delete(plan),
                Ok(None) => return Ok(None),
                Err(e) => return Err(e),
            }
        }
        _ => return Ok(None),
    }))
}

fn run_fast_dml(db: &Database, dml: &FastDml, params: &[Value]) -> Result<usize> {
    let r = match dml {
        FastDml::Insert(plan) => plan.execute(db, params),
        FastDml::Update(plan) => plan.execute(db, params),
        FastDml::Delete(plan) => plan.execute(db, params),
    };
    count_changes(db, r.as_ref().ok().copied());
    r
}

/// An INSERT, UPDATE or DELETE ended (None: it failed): sqlite3VdbeSetChanges.
fn count_changes(db: &Database, n: Option<usize>) {
    let n = n.unwrap_or(0) as i64;
    db.changes.set(n);
    db.total_changes.set(db.total_changes.get() + n);
}

/// A SET (or any) expression holding a subquery: it may read rows the statement changes, so
/// it is worked out row by row as each row's turn comes, not in one pass.
fn reads_subquery(e: &Expr) -> bool {
    let mut sub = false;
    let _ = super::tablecheck::walk(e, &mut |x| {
        sub |= matches!(x, Expr::Subquery(_) | Expr::Exists(_) | Expr::InSelect { .. });
        Ok(())
    });
    sub
}

fn compile_fast_update(
    db: &Database,
    conflict: Conflict,
    table: &str,
    sets: &[(String, Expr)],
    from: Option<&From>,
    filter: Option<&Expr>,
    returning: &Option<String>,
) -> Result<Option<FastUpdatePlan>> {
    // OR FAIL / OR ROLLBACK end the statement part way, and a SET with a subquery is worked
    // out row by row: the usual way does both.
    if from.is_some() || returning.is_some() || matches!(conflict, Conflict::Replace | Conflict::Fail | Conflict::Rollback) || sets.iter().any(|(_, e)| reads_subquery(e)) {
        return Ok(None);
    }
    if db.temp().is_some_and(|td| td.schema().tables.iter().any(|x| x.name.eq_ignore_ascii_case(table))) {
        return Ok(None);
    }
    let w = W::new(db);
    if w.db.cached_table(table).is_none() {
        return Ok(None);
    }
    let info = w.info(table)?;
    let t = &info.t;
    if t.temp || t.without_rowid || w.has_triggers(&t.name) {
        return Ok(None);
    }
    let mut targets = Vec::with_capacity(sets.len());
    let mut exprs = Vec::with_capacity(sets.len());
    for (name, e) in sets {
        let Some(ci) = t
            .columns
            .iter()
            .position(|c| c.name.eq_ignore_ascii_case(name))
            .or_else(|| if super::exec::is_rowid_name_pub(name) { t.rowid_alias } else { None })
        else {
            return Ok(None);
        };
        if t.columns[ci].generated.is_some() {
            return Ok(None);
        }
        targets.push(ci);
        exprs.push(e.clone());
    }
    let Some(plan) = w.fast_plan(&info, &targets, None, false, conflict)? else {
        return Ok(None);
    };
    let check_plan = if plan.checks.is_empty() {
        None
    } else {
        let q = format!("SELECT {}", plan.checks.iter().map(|(e, _)| format!("({e})")).collect::<Vec<_>>().join(", "));
        let stmts = parsed(db, &q)?;
        let Some(Stmt::Select(sel)) = stmts.first() else { return Ok(None) };
        Some(super::exec::compile_select(db, sel)?)
    };
    let sel = w.pick_select(t, exprs, None, filter.cloned(), false);
    db.dml_pick.set(db.dml_pick.get() + 1);
    let sel_plan = super::exec::compile_select(db, &sel);
    db.dml_pick.set(db.dml_pick.get() - 1);
    let sel_plan = sel_plan?;
    Ok(Some(FastUpdatePlan {
        info,
        plan,
        conflict,
        no_where: filter.is_none(),
        targets,
        sel_plan,
        check_plan,
        cached_direct: RefCell::new(None),
    }))
}

fn compile_fast_delete(
    db: &Database,
    table: &str,
    filter: Option<&Expr>,
    returning: &Option<String>,
) -> Result<Option<FastDeletePlan>> {
    if returning.is_some() {
        return Ok(None);
    }
    if db.temp().is_some_and(|td| td.schema().tables.iter().any(|x| x.name.eq_ignore_ascii_case(table))) {
        return Ok(None);
    }
    let w = W::new(db);
    if w.db.cached_table(table).is_none() {
        return Ok(None);
    }
    let info = w.info(table)?;
    let t = &info.t;
    if t.temp || t.without_rowid || w.has_triggers(&t.name) {
        return Ok(None);
    }
    let Some(del_read) = w.fast_delete_read(&info, false, false) else {
        return Ok(None);
    };
    let sel_plan = match filter {
        None => None,
        Some(f) => {
            let sel = w.pick_select(t, Vec::new(), None, Some(f.clone()), false);
            db.dml_pick.set(db.dml_pick.get() + 1);
            let plan = super::exec::compile_select(db, &sel);
            db.dml_pick.set(db.dml_pick.get() - 1);
            Some(plan?)
        }
    };
    Ok(Some(FastDeletePlan {
        info,
        del_read,
        sel_plan,
        cached_direct: RefCell::new(None),
    }))
}

fn finish_fast_dml_tx(db: &Database, conflict: Option<Conflict>, r: Result<usize>) -> Result<usize> {
    if let Err(Error::Sql(m)) = &r {
        let constraint = ["UNIQUE constraint failed", "NOT NULL constraint failed", "CHECK constraint failed"].iter().any(|c| m.starts_with(c));
        match conflict {
            Some(Conflict::Fail) if constraint => {
                db.end_statement();
                if !db.in_explicit() {
                    if let Err(e) = db.commit() {
                        let _ = db.rollback();
                        return Err(e);
                    }
                }
                return r;
            }
            Some(Conflict::Rollback) if constraint => {
                db.set_explicit(false);
                db.rollback()?;
                return r;
            }
            _ => {}
        }
    }
    match r {
        Ok(n) => {
            db.end_statement();
            *db.returned.borrow_mut() = None;
            if !db.in_explicit() {
                if let Err(e) = db.commit() {
                    let _ = db.rollback();
                    return Err(e);
                }
            }
            Ok(n)
        }
        Err(e) => {
            if db.in_explicit() {
                db.undo_statement()?;
                db.reload_schema()?;
            } else {
                db.rollback()?;
            }
            Err(e)
        }
    }
}

impl FastUpdatePlan {
    fn execute(&self, db: &Database, params: &[Value]) -> Result<usize> {
        if self.no_where && db.safe_mode() {
            return Err(sql_err(format!("safe mode: an UPDATE of {} without WHERE is refused (it would change every row)", self.info.t.name)));
        }
        db.check_writable()?;
        if let Err(e) = db.begin_write() {
            db.unlock_if_idle();
            return Err(e);
        }
        if db.in_explicit() {
            db.begin_statement();
        }
        db.fk_statement.set(0);
        let w = W::new(db);
        let r = w.update_fast_compiled(
            &self.info,
            &self.plan,
            self.conflict,
            &self.targets,
            &self.sel_plan,
            self.check_plan.as_deref(),
            Some(&self.cached_direct),
            params,
        );
        finish_fast_dml_tx(db, Some(self.conflict), r)
    }
}

impl FastDeletePlan {
    fn execute(&self, db: &Database, params: &[Value]) -> Result<usize> {
        if self.sel_plan.is_none() && db.safe_mode() {
            return Err(sql_err(format!("safe mode: a DELETE from {} without WHERE is refused (it would delete every row)", self.info.t.name)));
        }
        db.check_writable()?;
        if let Err(e) = db.begin_write() {
            db.unlock_if_idle();
            return Err(e);
        }
        if db.in_explicit() {
            db.begin_statement();
        }
        db.fk_statement.set(0);
        let w = W::new(db);
        let r = match &self.sel_plan {
            None => (|| -> Result<usize> {
                let t = &self.info.t;
                let n = Scan::new(w.pager(), w.usable.get(), t.root, false).count();
                w.tree(t.root, false).clear()?;
                for ix in &self.info.ixs {
                    w.tree(ix.root, true).clear()?;
                }
                Ok(n)
            })(),
            Some(sp) => w.delete_fast_compiled(&self.info, &self.del_read, sp, Some(&self.cached_direct), params),
        };
        finish_fast_dml_tx(db, None, r)
    }
}

fn compile_src_expr(e: &Expr) -> Option<FastColSrc> {
    match e {
        Expr::Lit(v) => Some(FastColSrc::Lit(v.clone())),
        Expr::Param(n) => Some(FastColSrc::Param(*n)),
        Expr::Unary(UnOp::Neg, inner) => match &**inner {
            Expr::Lit(Value::Integer(i)) => Some(FastColSrc::Lit(Value::Integer(i.checked_neg()?))),
            Expr::Lit(Value::Real(r)) => Some(FastColSrc::Lit(Value::Real(-r))),
            _ => None,
        },
        _ => None,
    }
}

fn compile_fast_insert(
    db: &Database,
    conflict: Conflict,
    table: &str,
    columns: &[String],
    source: &InsertSource,
    upsert: &[Upsert],
    returning: &Option<String>,
) -> Result<Option<FastInsertPlan>> {
    if !matches!(conflict, Conflict::Default | Conflict::Abort | Conflict::Ignore) || !upsert.is_empty() || returning.is_some() {
        return Ok(None);
    }
    let InsertSource::Select(s) = source else { return Ok(None) };
    if !s.with.is_empty() || !s.rest.is_empty() || !s.order.is_empty() || s.limit.is_some() {
        return Ok(None);
    }
    let Core::Values(rows) = &s.first else { return Ok(None) };
    let [row] = rows.as_slice() else { return Ok(None) };
    let mut row_srcs = Vec::with_capacity(row.len());
    for e in row {
        let Some(cs) = compile_src_expr(e) else { return Ok(None) };
        row_srcs.push(cs);
    }
    if db.temp().is_some_and(|td| td.schema().tables.iter().any(|x| x.name.eq_ignore_ascii_case(table))) {
        return Ok(None);
    }
    let w = W::new(db);
    if w.db.cached_table(table).is_none() {
        return Ok(None);
    }
    let info = w.info(table)?;
    let t = &info.t;
    if t.temp || t.without_rowid || info.autoinc || info.clauses || w.has_triggers(&t.name) {
        return Ok(None);
    }
    if t.columns.iter().any(|c| c.generated.is_some() || c.default_unreadable) {
        return Ok(None);
    }
    if info.ixs.iter().any(|ix| ix.computed.is_some() || !ix.tail.is_empty()) {
        return Ok(None);
    }
    let map: Vec<usize> = if columns.is_empty() {
        (0..t.columns.len()).collect()
    } else {
        let mut m = Vec::with_capacity(columns.len());
        for n in columns {
            let Some(pos) = t
                .columns
                .iter()
                .position(|c| c.name.eq_ignore_ascii_case(n))
                .or_else(|| if super::exec::is_rowid_name_pub(n) { Some(t.rowid_alias.unwrap_or(ROWID_COL)) } else { None })
            else {
                return Ok(None);
            };
            m.push(pos);
        }
        last_rowid_wins(&mut m, t.rowid_alias);
        m
    };
    if row_srcs.len() != map.len() {
        return Ok(None);
    }
    let mut col_srcs = Vec::with_capacity(t.columns.len());
    let mut affs = Vec::with_capacity(t.columns.len());
    let mut not_nulls = Vec::with_capacity(t.columns.len());
    let mut strict_kinds = Vec::with_capacity(t.columns.len());
    for (i, c) in t.columns.iter().enumerate() {
        let src = match map.iter().position(|&m| m == i) {
            Some(k) => match &row_srcs[k] {
                FastColSrc::Lit(v) if Some(i) != t.rowid_alias => FastColSrc::Lit(apply_affinity(v.clone(), c.affinity)),
                other => other.clone(),
            },
            None => {
                let d = c.default.clone().unwrap_or(Value::Null);
                FastColSrc::Lit(if Some(i) != t.rowid_alias { apply_affinity(d, c.affinity) } else { d })
            }
        };
        col_srcs.push(src);
        affs.push(c.affinity);
        not_nulls.push(c.not_null);
        let sk = if !t.strict {
            FastStrict::Any
        } else if c.decl_type.eq_ignore_ascii_case("INT") || c.decl_type.eq_ignore_ascii_case("INTEGER") {
            FastStrict::Int
        } else if c.decl_type.eq_ignore_ascii_case("REAL") {
            FastStrict::Real
        } else if c.decl_type.eq_ignore_ascii_case("TEXT") {
            FastStrict::Text
        } else if c.decl_type.eq_ignore_ascii_case("BLOB") {
            FastStrict::Blob
        } else {
            FastStrict::Any
        };
        strict_kinds.push(sk);
    }
    let explicit_rowid = map.iter().position(|&m| m == ROWID_COL).map(|k| row_srcs[k].clone());
    let real_storage = t.storage.iter().map(|&ci| t.columns[ci].affinity == Affinity::Real).collect();
    let has_unique_ix = info.ixs.iter().any(|ix| ix.unique);
    let (fast_checks, check_plan) = if info.checks.is_empty() {
        (Vec::new(), None)
    } else {
        let direct: Option<Vec<String>> = info.checks.iter().map(|(ck, _)| check_with_params(ck, t)).collect();
        let mut fc_all: Option<Vec<(FastColCheck, usize)>> = None;
        if let Some(ref list) = direct {
            let mut parsed_fc = Vec::with_capacity(list.len());
            let mut ok = true;
            for (idx, expr_sql) in list.iter().enumerate() {
                let one_q = format!("SELECT ({expr_sql})");
                if let Ok(stmts) = parsed(db, &one_q) {
                    if let Some(Stmt::Select(sel)) = stmts.first() {
                        if let Core::Select { cols, .. } = &sel.first {
                            if let Some(ResultCol::Expr(e, ..)) = cols.first() {
                                if let Some(fc) = compile_fast_col_check(e) {
                                    if fc.col() < t.columns.len() {
                                        parsed_fc.push((fc, idx));
                                        continue;
                                    }
                                }
                            }
                        }
                    }
                }
                ok = false;
                break;
            }
            if ok {
                fc_all = Some(parsed_fc);
            }
        }
        if let Some(fc) = fc_all {
            (fc, None)
        } else {
            let q = match direct {
                Some(list) => format!("SELECT {}", list.iter().map(|e| format!("({e})")).collect::<Vec<_>>().join(", ")),
                None => {
                    let cols: Vec<String> = t.columns.iter().enumerate().map(|(i, c)| format!("?{} AS {}", i + 1, quote(&c.name))).collect();
                    let list: Vec<String> = info.checks.iter().map(|(ck, _)| format!("({ck})")).collect();
                    format!("SELECT {} FROM (SELECT {})", list.join(", "), cols.join(", "))
                }
            };
            let stmts = parsed(db, &q)?;
            let Some(Stmt::Select(sel)) = stmts.first() else { return Ok(None) };
            (Vec::new(), Some(super::exec::compile_select(db, sel)?))
        }
    };
    let ncols = t.columns.len();
    let ix_hints = (0..info.ixs.len()).map(|_| std::cell::Cell::new(IxHint::default())).collect();
    Ok(Some(FastInsertPlan {
        info,
        conflict,
        usable: w.usable.get(),
        enc: w.enc,
        small_ints: w.small_ints.get(),
        col_srcs,
        affs,
        not_nulls,
        strict_kinds,
        real_storage,
        explicit_rowid,
        has_unique_ix,
        fast_checks,
        check_plan,
        append_hint: std::cell::Cell::new(AppendHint::default()),
        ix_hints,
        scratch: RefCell::new(FastInsertScratch {
            owned: vec![Value::Null; ncols],
            cell_buf: Vec::with_capacity(256),
            ix_buf: Vec::with_capacity(128),
        }),
    }))
}

impl FastInsertPlan {
    #[inline]
    fn eval_src<'a>(src: &'a FastColSrc, params: &'a [Value]) -> &'a Value {
        const NULL: Value = Value::Null;
        match src {
            FastColSrc::Lit(v) => v,
            FastColSrc::Param(n) => params.get(*n).unwrap_or(&NULL),
        }
    }

    fn execute(&self, db: &Database, params: &[Value]) -> Result<usize> {
        db.check_writable()?;
        if let Err(e) = db.begin_write() {
            db.unlock_if_idle();
            return Err(e);
        }
        db.fk_statement.set(0);
        match self.insert_one(db, params) {
            Ok(n) => {
                *db.returned.borrow_mut() = None;
                if !db.in_explicit() {
                    if let Err(e) = db.commit() {
                        let _ = db.rollback();
                        return Err(e);
                    }
                }
                Ok(n)
            }
            Err(e) => {
                if db.in_explicit() && matches!(e, Error::Sql(_)) {
                    // Constraint failed before any page was modified.
                } else if db.in_explicit() {
                    db.set_explicit(false);
                    db.rollback()?;
                } else {
                    db.rollback()?;
                }
                Err(e)
            }
        }
    }

    #[inline]
    fn insert_one(&self, db: &Database, params: &[Value]) -> Result<usize> {
        const NULL: Value = Value::Null;
        let t = &self.info.t;
        let ncols = t.columns.len();
        let pager = db.pager();
        let tree = Tree::new(pager, self.usable, t.root, false);

        // 1. Determine rowid (from rowid_alias or explicit `rowid`, else `max_rowid + 1` via `AppendHint`).
        let given_ref = match t.rowid_alias {
            Some(a) => Some(Self::eval_src(&self.col_srcs[a], params)),
            None => self.explicit_rowid.as_ref().map(|s| Self::eval_src(s, params)),
        };
        let (fresh, rowid) = match given_ref {
            None | Some(Value::Null) => {
                let max = tree.max_rowid_hinted(&self.append_hint)?.unwrap_or(0);
                if max == i64::MAX {
                    return Err(Error::Unsupported(format!("a new rowid in table {} when the largest one is taken (SQLite picks an unused one at random)", t.name)));
                }
                (true, max + 1)
            }
            Some(Value::Integer(i)) => (false, *i),
            Some(other) => match apply_affinity(other.clone(), Affinity::Integer) {
                Value::Integer(i) => (false, i),
                _ => return Err(sql_err("datatype mismatch")),
            },
        };

        let mut sc = self.scratch.borrow_mut();
        let FastInsertScratch { owned, cell_buf, ix_buf } = &mut *sc;

        // Fast stack-borrowed path when `ncols <= 16` and `CHECK` constraints aren't needed!
        if ncols <= 16 && self.check_plan.is_none() {
            let mut has_conv = [false; 16];
            for i in 0..ncols {
                if Some(i) == t.rowid_alias {
                    owned[i] = Value::Integer(rowid);
                    has_conv[i] = true;
                    continue;
                }
                if let FastColSrc::Param(p) = self.col_srcs[i] {
                    let pv = params.get(p).unwrap_or(&NULL);
                    if let Some(cv) = affinity_if_changed(pv, self.affs[i]) {
                        owned[i] = cv;
                        has_conv[i] = true;
                    }
                }
            }
            let mut refs: [&Value; 16] = [&NULL; 16];
            for i in 0..ncols {
                refs[i] = if has_conv[i] { &owned[i] } else { Self::eval_src(&self.col_srcs[i], params) };
                if Some(i) == t.rowid_alias {
                    continue;
                }
                if self.not_nulls[i] && matches!(refs[i], Value::Null) {
                    return match self.conflict {
                        Conflict::Ignore => Ok(0),
                        _ => Err(sql_err(format!("NOT NULL constraint failed: {}.{}", t.name, t.columns[i].name))),
                    };
                }
                if !matches!(self.strict_kinds[i], FastStrict::Any) && !matches!(refs[i], Value::Null) {
                    let ok = match self.strict_kinds[i] {
                        FastStrict::Int => matches!(refs[i], Value::Integer(_)),
                        FastStrict::Real => matches!(refs[i], Value::Real(_)),
                        FastStrict::Text => matches!(refs[i], Value::Text(_)),
                        FastStrict::Blob => matches!(refs[i], Value::Blob(_)),
                        FastStrict::Any => true,
                    };
                    if !ok {
                        let have = match refs[i] {
                            Value::Integer(_) => "INT",
                            Value::Real(_) => "REAL",
                            Value::Text(_) => "TEXT",
                            Value::Blob(_) => "BLOB",
                            Value::Null => "NULL",
                        };
                        let want = t.columns[i].decl_type.to_ascii_uppercase();
                        return Err(sql_err(format!("cannot store {have} value in {want} column {}.{}", t.name, t.columns[i].name)));
                    }
                }
            }
            if !self.fast_checks.is_empty() {
                for &(ref fc, ck_idx) in &self.fast_checks {
                    if !fc.check(refs[fc.col()]) {
                        return match self.conflict {
                            Conflict::Ignore => Ok(0),
                            _ => Err(sql_err(format!("CHECK constraint failed: {}", self.info.checks[ck_idx].1))),
                        };
                    }
                }
            }
            if !fresh && tree.locate_rowid(rowid)?.3 {
                return match self.conflict {
                    Conflict::Ignore => Ok(0),
                    _ => {
                        let what = t.rowid_alias.map_or("rowid", |a| t.columns[a].name.as_str());
                        Err(sql_err(format!("UNIQUE constraint failed: {}.{what}", t.name)))
                    }
                };
            }
            if self.has_unique_ix {
                for ix in self.info.ixs.iter().filter(|ix| ix.unique) {
                    if self.unique_ix_conflicts(pager, ix, |c| refs[c])? {
                        return match self.conflict {
                            Conflict::Ignore => Ok(0),
                            _ => {
                                let names = ix.cols.iter().map(|&c| format!("{}.{}", t.name, t.columns[c].name)).collect::<Vec<_>>().join(", ");
                                Err(sql_err(format!("UNIQUE constraint failed: {names}")))
                            }
                        };
                    }
                }
            }
            let at = record::encode_cell_buf(
                t.storage.len(),
                |k| {
                    let c = t.storage[k];
                    if Some(c) == t.rowid_alias { &NULL } else { refs[c] }
                },
                self.enc,
                self.small_ints,
                Some(rowid),
                &|k| self.real_storage[k],
                cell_buf,
            );
            tree.append_row_hinted(rowid, cell_buf, at, &self.append_hint)?;
            self.write_indexes(pager, ix_buf, rowid, |c| refs[c])?;
            db.last_rowid.set(rowid);
            return Ok(1);
        }

        // General `FastInsertPlan` path (`CHECK` constraints or wide `> 16`-column table): reuse
        // `owned: Vec<Value>` buffers in place without allocating per row.
        for i in 0..ncols {
            if Some(i) == t.rowid_alias {
                owned[i] = Value::Integer(rowid);
                continue;
            }
            let src_v = Self::eval_src(&self.col_srcs[i], params);
            if let FastColSrc::Param(_) = self.col_srcs[i] {
                if let Some(cv) = affinity_if_changed(src_v, self.affs[i]) {
                    owned[i] = cv;
                    continue;
                }
            }
            match (&mut owned[i], src_v) {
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
        for i in 0..ncols {
            if Some(i) == t.rowid_alias {
                continue;
            }
            if self.not_nulls[i] && matches!(owned[i], Value::Null) {
                return match self.conflict {
                    Conflict::Ignore => Ok(0),
                    _ => Err(sql_err(format!("NOT NULL constraint failed: {}.{}", t.name, t.columns[i].name))),
                };
            }
            if !matches!(self.strict_kinds[i], FastStrict::Any) && !matches!(owned[i], Value::Null) {
                let ok = match self.strict_kinds[i] {
                    FastStrict::Int => matches!(owned[i], Value::Integer(_)),
                    FastStrict::Real => matches!(owned[i], Value::Real(_)),
                    FastStrict::Text => matches!(owned[i], Value::Text(_)),
                    FastStrict::Blob => matches!(owned[i], Value::Blob(_)),
                    FastStrict::Any => true,
                };
                if !ok {
                    let have = match owned[i] {
                        Value::Integer(_) => "INT",
                        Value::Real(_) => "REAL",
                        Value::Text(_) => "TEXT",
                        Value::Blob(_) => "BLOB",
                        Value::Null => "NULL",
                    };
                    let want = t.columns[i].decl_type.to_ascii_uppercase();
                    return Err(sql_err(format!("cannot store {have} value in {want} column {}.{}", t.name, t.columns[i].name)));
                }
            }
        }
        if !self.fast_checks.is_empty() {
            for &(ref fc, ck_idx) in &self.fast_checks {
                if !fc.check(&owned[fc.col()]) {
                    return match self.conflict {
                        Conflict::Ignore => Ok(0),
                        _ => Err(sql_err(format!("CHECK constraint failed: {}", self.info.checks[ck_idx].1))),
                    };
                }
            }
        }
        if let Some(cp) = &self.check_plan {
            if let Some(k) = super::exec::eval_checks(db, cp, owned)? {
                return match self.conflict {
                    Conflict::Ignore => Ok(0),
                    _ => Err(sql_err(format!("CHECK constraint failed: {}", self.info.checks[k].1))),
                };
            }
        }
        if !fresh && tree.locate_rowid(rowid)?.3 {
            return match self.conflict {
                Conflict::Ignore => Ok(0),
                _ => {
                    let what = t.rowid_alias.map_or("rowid", |a| t.columns[a].name.as_str());
                    Err(sql_err(format!("UNIQUE constraint failed: {}.{what}", t.name)))
                }
            };
        }
        if self.has_unique_ix {
            for ix in self.info.ixs.iter().filter(|ix| ix.unique) {
                if self.unique_ix_conflicts(pager, ix, |c| &owned[c])? {
                    return match self.conflict {
                        Conflict::Ignore => Ok(0),
                        _ => {
                            let names = ix.cols.iter().map(|&c| format!("{}.{}", t.name, t.columns[c].name)).collect::<Vec<_>>().join(", ");
                            Err(sql_err(format!("UNIQUE constraint failed: {names}")))
                        }
                    };
                }
            }
        }
        let at = record::encode_cell_buf(
            t.storage.len(),
            |k| {
                let c = t.storage[k];
                if Some(c) == t.rowid_alias { &NULL } else { &owned[c] }
            },
            self.enc,
            self.small_ints,
            Some(rowid),
            &|k| self.real_storage[k],
            cell_buf,
        );
        tree.append_row_hinted(rowid, cell_buf, at, &self.append_hint)?;
        self.write_indexes(pager, ix_buf, rowid, |c| &owned[c])?;
        db.last_rowid.set(rowid);
        Ok(1)
    }

    fn unique_ix_conflicts<'a>(&self, pager: &crate::file::pager::Pager, ix: &Ix, col_val: impl Fn(usize) -> &'a Value) -> Result<bool> {
        let k = ix.cols.len();
        for &c in &ix.cols {
            if matches!(col_val(c), Value::Null) {
                return Ok(false);
            }
        }
        let enc = self.enc;
        let prefix = |payload: &[u8]| -> Result<Ordering> {
            let mut o = Ordering::Equal;
            let mut seen = 0usize;
            record::each_raw(payload, |j, v| {
                seen = j + 1;
                let kv = col_val(ix.cols[j]);
                let mut c = match (&v, kv) {
                    (record::Raw::Int(x), Value::Integer(y)) => x.cmp(y),
                    (record::Raw::Int(x), Value::Real(y)) => super::convert::int_real(*x, *y),
                    (record::Raw::Real(x), Value::Real(y)) => x.partial_cmp(y).unwrap_or(Ordering::Equal),
                    (record::Raw::Real(x), Value::Integer(y)) => super::convert::int_real(*y, *x).reverse(),
                    (record::Raw::Text(t), Value::Text(y)) if enc == TextEncoding::Utf8 => ix.colls[j].compare_bytes(t, y.as_bytes()),
                    (record::Raw::Text(t), Value::Text(y)) => ix.colls[j].compare(&record::text(t, enc), y),
                    (record::Raw::Blob(x), Value::Blob(y)) => (*x).cmp(y.as_slice()),
                    _ => compare(&record::decode_some(payload, enc, None).ok().and_then(|mut d| (j < d.len()).then(|| std::mem::replace(&mut d[j], Value::Null))).unwrap_or(Value::Null), kv, ix.colls[j]),
                };
                if ix.descs[j] {
                    c = c.reverse();
                }
                o = c;
                c == Ordering::Equal && j + 1 < k
            })?;
            if seen < k && o == Ordering::Equal {
                return Ok(Ordering::Less);
            }
            Ok(o)
        };
        let mut scan = Scan::new(pager, self.usable, ix.root, true);
        scan.seek_index(&prefix)?;
        if let Some((_, p)) = scan.next_payload()? {
            if prefix(p)? == Ordering::Equal {
                return Ok(true);
            }
        }
        Ok(false)
    }

    #[inline]
    fn write_indexes<'a>(&self, pager: &crate::file::pager::Pager, ix_buf: &mut Vec<u8>, rowid: i64, col_val: impl Fn(usize) -> &'a Value) -> Result<()> {
        if self.info.ixs.is_empty() {
            return Ok(());
        }
        let r_val = Value::Integer(rowid);
        let enc = self.enc;
        for (ix_i, ix) in self.info.ixs.iter().enumerate() {
            let k = ix.cols.len();
            let at = record::encode_cell_buf(k + 1, |m| if m < k { col_val(ix.cols[m]) } else { &r_val }, enc, self.small_ints, None, &|m| ix.reals.get(m).copied().unwrap_or(false), ix_buf);
            let ix_tree = Tree::new(pager, self.usable, ix.root, true);
            if enc == TextEncoding::Utf8 && k < 8 {
                let mut pbuf = [record::Raw::Null; 8];
                for m in 0..k {
                    pbuf[m] = val_to_raw_utf8(col_val(ix.cols[m]), ix.reals.get(m).copied().unwrap_or(false));
                }
                pbuf[k] = record::Raw::Int(rowid);
                let probe = &pbuf[..k + 1];
                ix_tree.insert_entry_hinted(Some(ix_buf), &ix_buf[at..], &|a: &[u8], _: &[u8]| cmp_unpacked(a, probe, &ix.colls, &ix.descs, enc), &self.ix_hints[ix_i])?;
            } else {
                let e = &ix_buf[at..];
                let probe: Vec<record::Raw> = record::RawIter::new(e)?.collect::<Result<_>>()?;
                ix_tree.insert_entry_hinted(Some(ix_buf), e, &|a: &[u8], _: &[u8]| cmp_unpacked(a, &probe, &ix.colls, &ix.descs, enc), &self.ix_hints[ix_i])?;
            }
        }
        Ok(())
    }
}
