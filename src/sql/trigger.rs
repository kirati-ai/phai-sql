//! Triggers (sqlite.org/lang_createtrigger.html): BEFORE, AFTER and INSTEAD OF, on INSERT,
//! DELETE and UPDATE [OF columns], FOR EACH ROW, with WHEN, and RAISE.
//!
//! A trigger is kept as sqlite_schema keeps it, its text. When a row is changed, each trigger
//! that applies runs its statements with each NEW.x and OLD.x put in as a parameter holding the
//! row's value (`Piece::Ref`), so its statements are parsed and planned once, like any other.
//!
//! As SQLite does with recursive_triggers off (its default): a trigger doesn't fire again while
//! it is running. Its statements' changes aren't counted in the statement's. RAISE(IGNORE)
//! drops the row being changed (and any trigger after); RAISE(ABORT | FAIL | ROLLBACK, msg) fails
//! the statement as the conflict mode of that name would.

use std::rc::Rc;

use super::ast::*;
use super::convert::truth;
use super::dml::{parsed, W};
use crate::error::{Error, Result};
use crate::value::Value;

/// The error RAISE(IGNORE) gives while it unwinds to the row being changed.
pub(crate) const IGNORE: &str = "\u{1}raise ignore";
/// RAISE(ROLLBACK, msg) and RAISE(FAIL, msg): the message after this.
pub(crate) const ROLLBACK: &str = "\u{1}raise rollback\u{1}";
pub(crate) const FAIL: &str = "\u{1}raise fail\u{1}";

fn sql_err(s: impl Into<String>) -> Error {
    Error::Sql(s.into())
}

/// Which change a trigger is asked about.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Ev {
    Insert,
    Delete,
    Update,
}

/// One row as a trigger sees it: its values (in the table's or view's column order) and rowid.
pub(crate) type RowVals<'a> = Option<(&'a [Value], Value)>;

fn is_rowid(n: &str) -> bool {
    n.eq_ignore_ascii_case("rowid") || n.eq_ignore_ascii_case("oid") || n.eq_ignore_ascii_case("_rowid_")
}

/// The text of a trigger part, each NEW.x / OLD.x made a parameter: NEW's values are ?1..?n,
/// its rowid ?n+1, OLD's ?n+2..?2n+1 and its rowid ?2n+2.
fn text_of(pieces: &[Piece], cols: &[String]) -> Result<String> {
    let n = cols.len();
    let mut s = String::new();
    for p in pieces {
        match p {
            Piece::Text(t) => s.push_str(t),
            Piece::Ref { new, col } => {
                let at = match cols.iter().position(|c| c.eq_ignore_ascii_case(col)) {
                    Some(i) => i,
                    None if is_rowid(col) => n,
                    None => return Err(sql_err(format!("no such column: {}.{col}", if *new { "NEW" } else { "OLD" }))),
                };
                let k = if *new { at } else { n + 1 + at };
                s.push_str(&format!(" ?{} ", k + 1));
            }
        }
    }
    Ok(s)
}

impl W<'_> {
    /// The schemas whose triggers may be on `table` of the database being changed, in the order
    /// SQLite runs them (sqlite3TriggerList: the TEMP ones, then the table's own database's), with
    /// their slots. A TEMP trigger names its table without its database: on a main table only
    /// when no TEMP table of that name is there (then it is that one's).
    fn trigger_schemas(&self, table: &str) -> Vec<(u8, Rc<crate::database::Schema>)> {
        let mut out = Vec::new();
        let k = self.slot.get();
        let temp = self.db.temp().map(|t| t.schema());
        match k {
            1 => out.extend(temp.map(|s| (1, s))),
            0 => {
                if let Some(s) = temp {
                    if !s.tables.iter().any(|t| t.name.eq_ignore_ascii_case(table)) {
                        out.push((1, s));
                    }
                }
                out.push((0, self.db.schema()));
            }
            _ => out.push((k, self.own_schema())),
        }
        out
    }

    /// Every trigger on `table`, in the order SQLite runs them: the temporary database's, then
    /// the file's, each newest first; each with the slot of the database it is in.
    fn triggers_on(&self, table: &str) -> Result<Vec<(Rc<TriggerDef>, u8)>> {
        let mut out = Vec::new();
        for (k, s) in self.trigger_schemas(table) {
            for (name, tbl, sql) in s.triggers.iter().rev() {
                if !tbl.eq_ignore_ascii_case(table) {
                    continue;
                }
                // An attached file's by its text: another file may come under the same name.
                let key = match k {
                    0 | 1 => format!("\u{1}trigger {k} {}", name.to_ascii_lowercase()),
                    _ => format!("\u{1}trigger text {sql}"),
                };
                let cached = self.db.memo.borrow().get(&key).cloned().and_then(|d| d.downcast::<TriggerDef>().ok());
                let def = match cached {
                    Some(d) => d,
                    None => {
                        let d = Rc::new(super::parser::trigger_def(sql)?);
                        self.db.memo.borrow_mut().insert(key, d.clone());
                        d
                    }
                };
                out.push((def, k));
            }
        }
        Ok(out)
    }

    /// Whether any trigger is on `table` (checked once a statement, so tables without any pay
    /// nothing per row).
    pub(super) fn has_triggers(&self, table: &str) -> bool {
        self.trigger_schemas(table).iter().any(|(_, s)| s.triggers.iter().any(|(_, t, _)| t.eq_ignore_ascii_case(table)))
    }

    /// Whether some trigger on `table` would fire for this event and timing.
    pub(super) fn fires(&self, table: &str, timing: Timing, ev: Ev) -> Result<bool> {
        Ok(self.triggers_on(table)?.iter().any(|(d, _)| d.timing == timing && matches!((&d.event, ev), (TriggerEvent::Insert, Ev::Insert) | (TriggerEvent::Delete, Ev::Delete) | (TriggerEvent::Update(_), Ev::Update))))
    }

    /// Runs the triggers on `table` for this event and timing on one row. `cols`: the column
    /// names; `changed`: for UPDATE, the columns its SET names. False: RAISE(IGNORE) - the row is
    /// to be left as it is, and no later trigger runs on it.
    pub(super) fn fire(&self, table: &str, cols: &[String], timing: Timing, ev: Ev, old: RowVals, new: RowVals, changed: &[usize]) -> Result<bool> {
        let names: Vec<&str> = changed.iter().filter_map(|&i| cols.get(i).map(String::as_str)).collect();
        self.fire_names(table, cols, timing, ev, old, new, &names)
    }

    /// As `fire`, with the UPDATE's SET given by the names it is written with: SQLite matches
    /// `UPDATE OF` columns against those names (checkColumnOverlap), so `SET rowid = 9` fires no
    /// `UPDATE OF a` trigger even when a is the rowid's alias.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn fire_names(&self, table: &str, cols: &[String], timing: Timing, ev: Ev, old: RowVals, new: RowVals, changed: &[&str]) -> Result<bool> {
        let defs = self.triggers_on(table)?;
        let n = cols.len();
        let mut params: Option<Vec<Value>> = None;
        for (d, k) in defs {
            if d.timing != timing {
                continue;
            }
            let applies = match (&d.event, ev) {
                (TriggerEvent::Insert, Ev::Insert) | (TriggerEvent::Delete, Ev::Delete) => true,
                (TriggerEvent::Update(of), Ev::Update) => of.is_empty() || of.iter().any(|c| changed.iter().any(|x| x.eq_ignore_ascii_case(c))),
                _ => false,
            };
            // Not again while it is running (recursive_triggers off).
            if !applies || self.firing.borrow().iter().any(|f| f.eq_ignore_ascii_case(&d.name)) {
                continue;
            }
            let params = params.get_or_insert_with(|| {
                let mut p = Vec::with_capacity(2 * n + 2);
                for row in [&new, &old] {
                    match row {
                        Some((v, rowid)) => {
                            p.extend(v.iter().cloned());
                            p.push(rowid.clone());
                        }
                        None => p.extend(std::iter::repeat_n(Value::Null, n + 1)),
                    }
                }
                p
            });
            match self.run_trigger(&d, k, cols, params) {
                Ok(()) => {}
                Err(Error::Sql(m)) if m == IGNORE => return Ok(false),
                Err(e) => return Err(e),
            }
        }
        Ok(true)
    }

    /// `k`: the slot of the trigger's database; one of main or of an attached file finds the
    /// names of its statements there alone (SQLite's DbFixer), a TEMP one as anywhere.
    fn run_trigger(&self, d: &TriggerDef, k: u8, cols: &[String], params: &[Value]) -> Result<()> {
        // SQLITE_MAX_TRIGGER_DEPTH, in SQLite 3.54.1's words; and this thread's stack, as `fkey`'s
        // actions check it.
        let depth = self.depth.get();
        if depth >= 1000 {
            return Err(sql_err("triggers nested too deep"));
        }
        crate::stack::check()?;
        self.depth.set(depth + 1);
        self.firing.borrow_mut().push(d.name.clone());
        self.db.in_trigger.set(self.db.in_trigger.get() + 1);
        // changes() inside the body: each of its statements sets it when done; the value
        // from before the trigger comes back after it (sqlite3VdbeSetChanges in the
        // sub-program, its frame keeping the caller's nChange).
        let saved_changes = self.db.changes.get();
        let saved_fixed = self.db.fixed_names.replace((k != 1).then_some(k));
        let r = (|| {
            if let Some(w) = &d.when {
                let sql = format!("SELECT ({})", text_of(w, cols)?);
                let st = parsed(self.db, &sql)?;
                let Some(Stmt::Select(sel)) = st.first() else { return Ok(()) };
                let rows = super::exec::select_rows(self.db, sel, params)?;
                if rows.first().and_then(|r| r.first()).map(truth) != Some(Some(true)) {
                    return Ok(());
                }
            }
            // The OR clause of the statement the trigger fires for, unless it has none, is every
            // INSERT's and UPDATE's here (codeTriggerProgram).
            let oc = self.orconf.get();
            for body in &d.body {
                let sql = text_of(body, cols)?;
                let stmts = parsed(self.db, &sql)?;
                for st in stmts.iter() {
                    match st {
                        Stmt::Select(sel) => {
                            super::exec::select_rows(self.db, sel, params)?;
                        }
                        Stmt::Insert { .. } | Stmt::Update { .. } if oc != Conflict::Default => {
                            let mut st = st.clone();
                            if let Stmt::Insert { conflict, .. } | Stmt::Update { conflict, .. } = &mut st {
                                *conflict = oc;
                            }
                            let n = self.change(&st, params)?;
                            self.db.changes.set(n as i64);
                        }
                        Stmt::Insert { .. } | Stmt::Update { .. } | Stmt::Delete { .. } => {
                            let n = self.change(st, params)?;
                            self.db.changes.set(n as i64);
                        }
                        _ => {
                            self.change(st, params)?;
                        }
                    }
                }
            }
            Ok(())
        })();
        self.db.fixed_names.set(saved_fixed);
        self.db.changes.set(saved_changes);
        self.db.in_trigger.set(self.db.in_trigger.get() - 1);
        self.firing.borrow_mut().pop();
        self.depth.set(depth);
        r
    }

    /// CREATE TRIGGER: checked as SQLite checks it, then kept in sqlite_schema.
    pub(super) fn create_trigger(&self, def: &TriggerDef, if_not_exists: bool, sql: &str) -> Result<usize> {
        let s = self.own_schema();
        let k = self.slot.get();
        // `ON aux.t`: the database named must be the trigger's own (sqlite3FixSrcList), a TEMP
        // trigger's any.
        let on: &str = match split_qualified(&def.table) {
            Some((sc, n)) => {
                if k != 1 && self.db.slot_named(sc) != Some(k) {
                    return Err(sql_err(format!("trigger {} cannot reference objects in database {sc}", def.name)));
                }
                n
            }
            None => &def.table,
        };
        let system = on.to_ascii_lowercase().starts_with("sqlite_");
        // A trigger not TEMP is on a table or view of its own database only.
        let (table, view) = if k == 1 {
            (self.cached_table(on), self.db.cached_views().iter().any(|v| v.name.eq_ignore_ascii_case(on)))
        } else {
            (self.db.table_in(k, on).map(|t| (*t).clone()), s.views.iter().any(|v| v.name.eq_ignore_ascii_case(on)))
        };
        // sqlite3BeginTrigger's order: the table, the trigger's name (sqlite3CheckObjectName),
        // a trigger of that name, a system table.
        let name = match (&table, view) {
            (Some(t), _) => t.name.clone(),
            (None, true) => on.to_string(),
            (None, false) if system => on.to_string(),
            (None, false) => return Err(sql_err(format!("no such table: {}.{on}", self.db.slot_name(k).unwrap_or_default()))),
        };
        if def.name.to_ascii_lowercase().starts_with("sqlite_") {
            return Err(sql_err(format!("object name reserved for internal use: {}", def.name)));
        }
        if s.triggers.iter().any(|(n, _, _)| n.eq_ignore_ascii_case(&def.name)) {
            return if if_not_exists { Ok(0) } else { Err(sql_err(format!("trigger {} already exists", def.name))) };
        }
        if system {
            return Err(sql_err("cannot create trigger on system table"));
        }
        if table.is_some() && def.timing == Timing::InsteadOf {
            return Err(sql_err(format!("cannot create INSTEAD OF trigger on table: {on}")));
        }
        if table.is_none() && def.timing != Timing::InsteadOf {
            let w = if def.timing == Timing::Before { "BEFORE" } else { "AFTER" };
            return Err(sql_err(format!("cannot create {w} trigger on view: {on}")));
        }
        if k != 1 {
            self.trigger_own_names_only(def, table.as_ref().map(|t| t.columns.iter().map(|c| c.name.clone()).collect()).unwrap_or_default())?;
        }
        if let Some(t) = &table {
            if t.without_rowid {
                return Err(Error::Unsupported(format!("triggers on a WITHOUT ROWID table ({}) (a later stage)", t.name)));
            }
        }
        self.insert_schema_row("trigger", &def.name, &name, 0, Some(sql))?;
        self.schema_changed()?;
        Ok(0)
    }

    /// SQLite's DbFixer for a trigger not TEMP: its WHEN and its statements name no other
    /// database's objects ("trigger tr cannot reference objects in database X").
    fn trigger_own_names_only(&self, def: &TriggerDef, _cols: Vec<String>) -> Result<()> {
        // NEW.x and OLD.x stand as NULL here: only the names of tables matter.
        let text = |pieces: &[Piece]| {
            let mut s = String::new();
            for p in pieces {
                match p {
                    Piece::Text(t) => s.push_str(t),
                    Piece::Ref { .. } => s.push_str(" NULL "),
                }
            }
            s
        };
        let mut bad: Option<String> = None;
        let me = self.slot.get();
        let mut check = |s: &Source| {
            if let Source::Table { schema: Some(sc), .. } = s {
                if bad.is_none() && self.db.slot_named(sc) != Some(me) {
                    bad = Some(sc.clone());
                }
            }
        };
        let mut stmts: Vec<String> = def.body.iter().map(|b| text(b)).collect();
        if let Some(w) = &def.when {
            stmts.push(format!("SELECT ({})", text(w)));
        }
        for sql in stmts {
            let Ok(parsed) = super::parser::parse_all(&sql) else { continue };
            for st in &parsed {
                match st {
                    Stmt::Select(sel) | Stmt::Insert { source: InsertSource::Select(sel), .. } => each_source(sel, &mut check),
                    Stmt::Update { sets, from, filter, .. } => {
                        for (_, e) in sets {
                            expr_sources(e, &mut check);
                        }
                        if let Some(f) = from {
                            for s in std::iter::once(&f.first).chain(f.joins.iter().map(|j| &j.src)) {
                                source_sources(s, &mut check);
                            }
                        }
                        if let Some(e) = filter {
                            expr_sources(e, &mut check);
                        }
                    }
                    Stmt::Delete { filter: Some(e), .. } => expr_sources(e, &mut check),
                    _ => {}
                }
            }
        }
        match bad {
            Some(sc) => Err(sql_err(format!("trigger {} cannot reference objects in database {sc}", def.name))),
            None => Ok(()),
        }
    }

    /// The columns of a view, by name.
    fn view_columns(&self, view: &str) -> Result<Vec<String>> {
        // A view of an attached file (or main's, named beside a TEMP one): by its database.
        let name = match self.src_schema() {
            Some(sc) => format!("{}.{}", super::dml::quote_pub(&sc), super::dml::quote_pub(view)),
            None => super::dml::quote_pub(view),
        };
        let st = parsed(self.db, &format!("SELECT * FROM {name} LIMIT 0"))?;
        let st = st.first().cloned().ok_or_else(|| sql_err("view"))?;
        super::exec::run_stmt(self.db, st, &[], &mut |_| true)
    }

    /// INSERT, UPDATE or DELETE on a view: its INSTEAD OF triggers run on each row it would
    /// change, or it fails as SQLite fails it.
    pub(super) fn view_change(&self, view: &str, st: &Stmt, params: &[Value]) -> Result<usize> {
        let ev = match st {
            Stmt::Insert { .. } => Ev::Insert,
            Stmt::Update { .. } => Ev::Update,
            _ => Ev::Delete,
        };
        if !self.fires(view, Timing::InsteadOf, ev)? {
            return Err(sql_err(format!("cannot modify {view} because it is a view")));
        }
        let cols = self.view_columns(view)?;
        let n = cols.len();
        // RETURNING gives each row the INSTEAD OF triggers ran for: its new values (old for a
        // DELETE).
        if let Stmt::Insert { returning: Some(text), .. } | Stmt::Update { returning: Some(text), .. } | Stmt::Delete { returning: Some(text), .. } = st {
            if self.depth.get() == 0 {
                self.start_returning_on(view, &cols, false, text)?;
            }
        }
        let with = self.with.borrow().clone();
        let from = |filter: Option<Expr>, extra: Vec<Expr>| Select {
            with: with.clone(),
            first: Core::Select {
                distinct: false,
                cols: std::iter::once(ResultCol::Star).chain(extra.into_iter().map(|e| ResultCol::Expr(e, None, String::new()))).collect(),
                from: Some(From { first: Source::Table { name: view.to_string(), alias: None, indexed: None, schema: self.src_schema() }, joins: Vec::new() }),
                filter,
                group: Vec::new(),
                having: None,
            },
            rest: Vec::new(),
            order: Vec::new(),
            limit: None,
            offset: None,
        };
        match st {
            Stmt::Insert { columns, source, .. } => {
                let map: Vec<usize> = if columns.is_empty() {
                    (0..n).collect()
                } else {
                    columns.iter().map(|c| cols.iter().position(|x| x.eq_ignore_ascii_case(c)).ok_or_else(|| sql_err(format!("table {view} has no column named {c}")))).collect::<Result<_>>()?
                };
                let rows = match source {
                    InsertSource::Defaults => vec![Vec::new()],
                    InsertSource::Select(s) => super::exec::select_rows_in(self.db, &with, s, params)?,
                };
                for r in rows {
                    if !r.is_empty() && r.len() != map.len() {
                        return Err(sql_err(if columns.is_empty() { format!("table {view} has {n} columns but {} values were supplied", r.len()) } else { format!("{} values for {} columns", r.len(), map.len()) }));
                    }
                    let mut vals = vec![Value::Null; n];
                    for (k, &i) in map.iter().enumerate() {
                        if let Some(v) = r.get(k) {
                            vals[i] = v.clone();
                        }
                    }
                    if self.fire(view, &cols, Timing::InsteadOf, Ev::Insert, None, Some((&vals, Value::Null)), &[])? {
                        self.returned_of(view, &vals, 0)?;
                    }
                }
            }
            Stmt::Update { sets, filter, from: None, .. } => {
                let mut targets = Vec::new();
                for (c, _) in sets {
                    targets.push(cols.iter().position(|x| x.eq_ignore_ascii_case(c)).ok_or_else(|| sql_err(format!("no such column: {c}")))?);
                }
                let rows = super::exec::select_rows(self.db, &from(filter.clone(), sets.iter().map(|(_, e)| e.clone()).collect()), params)?;
                for r in rows {
                    let old = &r[..n];
                    let mut new = old.to_vec();
                    for (k, &i) in targets.iter().enumerate() {
                        new[i] = r[n + k].clone();
                    }
                    if self.fire(view, &cols, Timing::InsteadOf, Ev::Update, Some((old, Value::Null)), Some((&new, Value::Null)), &targets)? {
                        self.returned_of(view, &new, 0)?;
                    }
                }
            }
            Stmt::Update { .. } => return Err(Error::Unsupported("UPDATE ... FROM of a view (a later stage)".into())),
            Stmt::Delete { filter, .. } => {
                for r in super::exec::select_rows(self.db, &from(filter.clone(), Vec::new()), params)? {
                    if self.fire(view, &cols, Timing::InsteadOf, Ev::Delete, Some((&r[..n], Value::Null)), None, &[])? {
                        self.returned_of(view, &r[..n], 0)?;
                    }
                }
            }
            _ => unreachable!("INSERT, UPDATE or DELETE"),
        }
        // The rows INSTEAD OF triggers ran for are not counted: changes() is 0 after them, as
        // SQLite counts (only what the triggers themselves change goes into total_changes).
        Ok(0)
    }
}
