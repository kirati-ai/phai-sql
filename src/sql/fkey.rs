//! Foreign keys, as sqlite.org/foreignkeys.html describes them, enforced while
//! `PRAGMA foreign_keys` is on (off by default, as in SQLite).
//!
//! Violations are counted, not looked for at the end. A child row whose parent is missing adds
//! one, and a parent row removed with children adds one for each child. A change that mends a
//! violation takes one off: a child removed whose parent was missing, or a parent added that
//! children were waiting for. Immediate keys count in `Database::fk_statement`, checked when the
//! statement ends. DEFERRABLE INITIALLY DEFERRED ones count in `fk_deferred`, checked at COMMIT
//! (a COMMIT that fails leaves the transaction open). Either way the error is "FOREIGN KEY
//! constraint failed", and the statement is undone.
//!
//! The checks run before the row is written, each against the table as it is then. ON DELETE /
//! ON UPDATE actions (CASCADE, SET NULL, SET DEFAULT) run after it, as statements of their own, so
//! their rows are counted the same way, and a cascade into a cascade works through recursion.
//! RESTRICT fails at once, even for a deferred key.
//!
//! Keys are compared with the parent column's affinity applied to the child's value, and with
//! the parent column's collation. Lookups are SQL (`SELECT ... WHERE col = ?`), so an index on
//! the child's columns is used when there is one; without one, each parent row changed scans the
//! child table, as in SQLite.
//!
//! Not done: `PRAGMA defer_foreign_keys`. Violations already in the file when foreign_keys was
//! turned on aren't counted: a statement that mends one doesn't take it off (a count of zero
//! isn't looked up).

use std::rc::Rc;

use super::ast::{Conflict, Stmt};
use super::convert::{apply_affinity, compare, Coll};
use super::dml::{parsed, W};
use crate::database::{Database, QueryResult};
use crate::error::{Error, Result};
use crate::schema::{FkAction, Table};
use crate::value::Value;

fn sql_err(s: impl Into<String>) -> Error {
    Error::Sql(s.into())
}

fn failed() -> Error {
    sql_err("FOREIGN KEY constraint failed")
}

fn quote(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

/// A foreign key with its columns found in the child table and in the parent.
pub(super) struct Fk {
    pub child: Rc<Table>,
    pub child_cols: Vec<usize>,
    pub parent: Rc<Table>,
    pub parent_cols: Vec<usize>,
    pub on_delete: FkAction,
    pub on_update: FkAction,
    pub deferred: bool,
}

fn mismatch(child: &str, parent: &str) -> Error {
    sql_err(format!("foreign key mismatch - \"{child}\" referencing \"{parent}\""))
}

/// Foreign key `i` of `child`, its parent found and its parent key checked to be the PRIMARY KEY
/// or to have a UNIQUE index, as SQLite requires ("foreign key mismatch" otherwise).
pub(super) fn resolve(db: &Database, child: &Rc<Table>, i: usize) -> Result<Fk> {
    let fk = &child.foreign_keys[i];
    let parent = db.table_rc(&fk.parent).ok_or_else(|| sql_err(format!("no such table: main.{}", fk.parent)))?;
    let names: Vec<String> = if fk.parent_columns.is_empty() { parent.primary_key.clone() } else { fk.parent_columns.clone() };
    if names.len() != fk.columns.len() || names.is_empty() {
        return Err(mismatch(&child.name, &parent.name));
    }
    let find = |t: &Table, n: &str| t.columns.iter().position(|c| c.name.eq_ignore_ascii_case(n));
    let child_cols = fk.columns.iter().map(|n| find(child, n)).collect::<Option<Vec<_>>>().ok_or_else(|| mismatch(&child.name, &parent.name))?;
    let parent_cols = names.iter().map(|n| find(&parent, n)).collect::<Option<Vec<_>>>().ok_or_else(|| mismatch(&child.name, &parent.name))?;
    // The parent key: the same set of columns as the PRIMARY KEY, a UNIQUE constraint, or a
    // UNIQUE index on plain columns that isn't partial.
    let same = |set: &[String]| set.len() == names.len() && names.iter().all(|n| set.iter().any(|s| s.eq_ignore_ascii_case(n)));
    let schema = db.schema();
    let unique_index = schema.indexes.iter().filter(|ix| ix.table.eq_ignore_ascii_case(&parent.name) && !ix.partial).any(|ix| {
        ix.sql.as_deref().is_some_and(|s| s.trim_start().to_ascii_uppercase().starts_with("CREATE UNIQUE")) && ix.columns.as_ref().is_some_and(|cs| same(&cs.iter().map(|c| c.name.clone()).collect::<Vec<_>>()))
    });
    if !(same(&parent.primary_key) || parent.uniques.iter().any(|u| same(u)) || unique_index) {
        return Err(mismatch(&child.name, &parent.name));
    }
    Ok(Fk { child: child.clone(), child_cols, parent: parent.clone(), parent_cols, on_delete: fk.on_delete, on_update: fk.on_update, deferred: fk.deferred })
}

/// The foreign keys whose parent is `table` (in any table, itself included).
pub(super) fn children_of(db: &Database, table: &str) -> Vec<(Rc<Table>, usize)> {
    let schema = db.schema();
    let mut out = Vec::new();
    for t in &schema.tables {
        for (i, fk) in t.foreign_keys.iter().enumerate() {
            if fk.parent.eq_ignore_ascii_case(table) {
                out.push((t.clone(), i));
            }
        }
    }
    out
}

fn coll_name(fk: &Fk, k: usize) -> String {
    fk.parent.columns[fk.parent_cols[k]].collation.clone().unwrap_or_else(|| "BINARY".into())
}

impl Fk {
    /// A child row's key as the parent sees it (the parent's affinity applied); None if any part
    /// is NULL (such a row refers to nothing, and isn't checked).
    fn child_key(&self, vals: &[Value]) -> Option<Vec<Value>> {
        self.child_cols
            .iter()
            .zip(&self.parent_cols)
            .map(|(&c, &p)| match &vals[c] {
                Value::Null => None,
                v => Some(apply_affinity(v.clone(), self.parent.columns[p].affinity)),
            })
            .collect()
    }

    /// A parent row's key; None if any part is NULL (no child can refer to it).
    fn parent_key(&self, vals: &[Value]) -> Option<Vec<Value>> {
        self.parent_cols.iter().map(|&p| (!matches!(vals[p], Value::Null)).then(|| vals[p].clone())).collect()
    }

    fn same_table(&self) -> bool {
        self.child.name.eq_ignore_ascii_case(&self.parent.name)
    }

    /// `"c1" = ?1 COLLATE x AND ...`: the child rows with the key given as parameters from `from`.
    fn child_where(&self, from: usize) -> String {
        self.child_cols.iter().enumerate().map(|(k, &c)| format!("{} = ?{} COLLATE {}", quote(&self.child.columns[c].name), from + k, coll_name(self, k))).collect::<Vec<_>>().join(" AND ")
    }
}

/// A key part against another, as the parent column compares them.
fn equal(fk: &Fk, k: usize, a: &Value, b: &Value) -> bool {
    let coll = fk.parent.columns[fk.parent_cols[k]].collation.as_deref().and_then(Coll::from_name).unwrap_or(Coll::Binary);
    compare(a, b, coll) == std::cmp::Ordering::Equal
}

/// What a parent row's removal leaves to do once it is gone: the action and the key.
pub(super) struct Pending {
    fk: Fk,
    action: FkAction,
    old: Vec<Value>,
    new: Option<Vec<Value>>,
}

fn select(db: &Database, sql: &str, params: &[Value]) -> Result<Vec<Vec<Value>>> {
    let stmts = parsed(db, sql)?;
    match stmts.first() {
        Some(Stmt::Select(s)) => super::exec::select_rows(db, s, params),
        _ => Err(sql_err("not a query")),
    }
}

impl W<'_> {
    fn bump(&self, fk: &Fk, by: i64) {
        let c = if fk.deferred { &self.db.fk_deferred } else { &self.db.fk_statement };
        c.set(c.get() + by);
    }

    fn outstanding(&self, fk: &Fk) -> i64 {
        if fk.deferred { self.db.fk_deferred.get() } else { self.db.fk_statement.get() }
    }

    /// Whether a parent row has `key`, but for the row `except` (a row of a table that refers to
    /// itself, being changed: SQLite looks once the old row is gone, before the new one is in).
    fn parent_exists(&self, fk: &Fk, key: &[Value], except: Option<i64>) -> Result<bool> {
        let mut cond = fk.parent_cols.iter().enumerate().map(|(k, &p)| format!("{} = ?{}", quote(&fk.parent.columns[p].name), k + 1)).collect::<Vec<_>>().join(" AND ");
        let mut params = key.to_vec();
        if let Some(r) = except {
            params.push(Value::Integer(r));
            cond += &format!(" AND rowid <> ?{}", params.len());
        }
        Ok(!select(self.db, &format!("SELECT 1 FROM {} WHERE {cond} LIMIT 1", quote(&fk.parent.name)), &params)?.is_empty())
    }

    /// The child rows referring to `key`, but for the row `except` (the parent row itself, when a
    /// table refers to itself).
    fn count_children(&self, fk: &Fk, key: &[Value], except: Option<i64>) -> Result<i64> {
        let mut params = key.to_vec();
        let mut sql = format!("SELECT count(*) FROM {} WHERE {}", quote(&fk.child.name), fk.child_where(1));
        if let Some(r) = except {
            params.push(Value::Integer(r));
            sql += &format!(" AND rowid <> ?{}", params.len());
        }
        match select(self.db, &sql, &params)?.first().and_then(|r| r.first()) {
            Some(Value::Integer(n)) => Ok(*n),
            _ => Ok(0),
        }
    }

    /// The foreign keys of `t` as a child, and those that refer to `t`, found (only while foreign
    /// keys are on; none otherwise).
    pub(super) fn fks_of(&self, t: &Table) -> Result<(Vec<Fk>, Vec<Fk>)> {
        if !self.db.fk_on.get() {
            return Ok((Vec::new(), Vec::new()));
        }
        let me = self.db.table_rc(&t.name).ok_or_else(|| sql_err(format!("no such table: {}", t.name)))?;
        let mine = (0..me.foreign_keys.len()).map(|i| resolve(self.db, &me, i)).collect::<Result<Vec<_>>>()?;
        let theirs = children_of(self.db, &t.name).iter().map(|(c, i)| resolve(self.db, c, *i)).collect::<Result<Vec<_>>>()?;
        Ok((mine, theirs))
    }

    /// A row about to be added to a child table: a key with no parent is a violation, unless the
    /// row is its own parent. `except`: the old row of an UPDATE of a table that refers to itself
    /// (not a parent any more).
    fn child_added(&self, fk: &Fk, new: &[Value], except: Option<i64>) -> Result<()> {
        let Some(key) = fk.child_key(new) else { return Ok(()) };
        if fk.same_table() && fk.parent_cols.iter().zip(&key).enumerate().all(|(k, (&p, v))| equal(fk, k, &new[p], v)) {
            return Ok(());
        }
        if !self.parent_exists(fk, &key, except)? {
            self.bump(fk, 1);
        }
        Ok(())
    }

    /// A row about to leave a child table: if its parent was missing, that violation is mended.
    fn child_removed(&self, fk: &Fk, old: &[Value]) -> Result<()> {
        let Some(key) = fk.child_key(old) else { return Ok(()) };
        if self.outstanding(fk) > 0 && !self.parent_exists(fk, &key, None)? {
            self.bump(fk, -1);
        }
        Ok(())
    }

    /// A row about to be added to a parent table (or its key changed to this): children waiting
    /// for it are mended.
    fn parent_added(&self, fk: &Fk, new: &[Value]) -> Result<()> {
        let Some(key) = fk.parent_key(new) else { return Ok(()) };
        if self.outstanding(fk) > 0 {
            let n = self.count_children(fk, &key, None)?;
            self.bump(fk, -n);
        }
        Ok(())
    }

    /// A row about to leave a parent table (or its key change, `new`): each child left without
    /// it is a violation, until the action (if any) deals with it after the row is written.
    ///
    /// A row that is its own parent and whose key changes is a child left without it too (it
    /// counts as one through `child_added`, the new row against the table without the old one),
    /// and the action reaches it as SQLite's action trigger does, once the row is written.
    fn parent_removed(&self, fk: Fk, old: &[Value], rowid: i64, new: Option<&[Value]>, pending: &mut Vec<Pending>) -> Result<()> {
        let Some(key) = fk.parent_key(old) else { return Ok(()) };
        let n = self.count_children(&fk, &key, fk.same_table().then_some(rowid))?;
        let itself = new.is_some() && fk.same_table() && fk.child_key(old).is_some_and(|ck| ck.iter().zip(&key).enumerate().all(|(k, (a, b))| equal(&fk, k, a, b)));
        if n == 0 && !itself {
            return Ok(());
        }
        let action = if new.is_some() { fk.on_update } else { fk.on_delete };
        if action == FkAction::Restrict {
            return Err(failed());
        }
        self.bump(&fk, n);
        if action != FkAction::NoAction {
            let new = new.map(|n| fk.parent_cols.iter().map(|&p| n[p].clone()).collect());
            pending.push(Pending { fk, action, old: key, new });
        }
        Ok(())
    }

    /// Before a row is inserted into `t`.
    /// `multi`: the statement may write more than one row (several rows, a SELECT, triggers,
    /// REPLACE: SQLite's isMultiWrite).
    pub(super) fn fk_insert(&self, t: &Table, new: &[Value], multi: bool) -> Result<()> {
        if !self.db.fk_on.get() {
            return Ok(());
        }
        let me = self.db.table_rc(&t.name).ok_or_else(|| sql_err(format!("no such table: {}", t.name)))?;
        for i in 0..me.foreign_keys.len() {
            self.child_added(&resolve(self.db, &me, i)?, new, None)?;
        }
        for (c, i) in children_of(self.db, &t.name) {
            // Inserting a single row into a parent can't cause or fix an immediate violation:
            // its key isn't even looked at (sqlite3FkCheck), so a mismatch doesn't fail it.
            if !c.foreign_keys[i].deferred && self.depth.get() == 0 && !multi {
                continue;
            }
            self.parent_added(&resolve(self.db, &c, i)?, new)?;
        }
        Ok(())
    }

    /// Before row `rowid` of `t` is deleted. Gives the actions to run once it is gone.
    pub(super) fn fk_delete(&self, t: &Table, old: &[Value], rowid: i64) -> Result<Vec<Pending>> {
        let (mine, theirs) = self.fks_of(t)?;
        for fk in &mine {
            self.child_removed(fk, old)?;
        }
        let mut pending = Vec::new();
        for fk in theirs {
            self.parent_removed(fk, old, rowid, None, &mut pending)?;
        }
        Ok(pending)
    }

    /// Before row `rowid` of `t` changes from `old` to `new`; `set`: the columns the UPDATE's SET
    /// names. As SQLite's sqlite3FkRequired and sqlite3FkCheck: nothing is looked at unless a
    /// column of a key (as child or as parent) is set; then a key of `t` as a child is looked up
    /// again when one of its columns is set (to the same value too), and always when `t` refers
    /// to itself; a key others refer to counts when its value changes (SQLite counts its children
    /// out and back in when the value stays, and its action's WHEN skips them).
    pub(super) fn fk_update_set(&self, t: &Table, old: &[Value], new: &[Value], rowid: i64, set: &[usize]) -> Result<Vec<Pending>> {
        let (mine, theirs) = self.fks_of(t)?;
        let touched = |cols: &[usize]| cols.iter().any(|c| set.contains(c));
        if !mine.iter().any(|fk| touched(&fk.child_cols)) && !theirs.iter().any(|fk| touched(&fk.parent_cols)) {
            return Ok(Vec::new());
        }
        let changed = |cols: &[usize]| cols.iter().any(|&c| !same_value(&old[c], &new[c]));
        for fk in &mine {
            if fk.same_table() || touched(&fk.child_cols) {
                self.child_removed(fk, old)?;
                self.child_added(fk, new, fk.same_table().then_some(rowid))?;
            }
        }
        let mut pending = Vec::new();
        for fk in theirs {
            if changed(&fk.parent_cols) {
                self.parent_added(&fk, new)?;
                self.parent_removed(fk, old, rowid, Some(new), &mut pending)?;
            }
        }
        Ok(pending)
    }

    /// The actions left by parent rows removed or changed: their children deleted, set to NULL
    /// or to their DEFAULT, or given the new key.
    pub(super) fn fk_actions(&self, pending: Vec<Pending>) -> Result<()> {
        for p in pending {
            let fk = &p.fk;
            let n = fk.child_cols.len();
            let child = quote(&fk.child.name);
            let mut params = p.old.clone();
            let set = |vals: &dyn Fn(usize) -> String| fk.child_cols.iter().enumerate().map(|(k, &c)| format!("{} = {}", quote(&fk.child.columns[c].name), vals(k))).collect::<Vec<_>>().join(", ");
            let sql = match (p.action, &p.new) {
                (FkAction::Cascade, None) => format!("DELETE FROM {child} WHERE {}", fk.child_where(1)),
                (FkAction::Cascade, Some(new)) => {
                    params.extend(new.iter().cloned());
                    format!("UPDATE {child} SET {} WHERE {}", set(&|k| format!("?{}", n + 1 + k)), fk.child_where(1))
                }
                (FkAction::SetNull, _) => format!("UPDATE {child} SET {} WHERE {}", set(&|_| "NULL".into()), fk.child_where(1)),
                (FkAction::SetDefault, _) => {
                    for &c in &fk.child_cols {
                        let col = &fk.child.columns[c];
                        if col.default_unreadable {
                            return Err(Error::Unsupported(format!("ON ... SET DEFAULT: column {} of {} has a DEFAULT this stage can't compute", col.name, fk.child.name)));
                        }
                        params.push(col.default.clone().unwrap_or(Value::Null));
                    }
                    format!("UPDATE {child} SET {} WHERE {}", set(&|k| format!("?{}", n + 1 + k)), fk.child_where(1))
                }
                _ => continue,
            };
            self.nested(&sql, &params)?;
        }
        Ok(())
    }

    /// A statement run inside this one (an action), with SQLite's limit on how deep they go.
    fn nested(&self, sql: &str, params: &[Value]) -> Result<()> {
        // SQLITE_MAX_TRIGGER_DEPTH (1000 frames), in SQLite 3.54.1's words. SQLite's frames count
        // the action of the last row too, which has no rows below it and runs nothing here: so
        // one level fewer here. Each level holds a statement on the stack (about 16 KB in a debug
        // build): what this thread's stack can't hold is refused, clearly, before the limit.
        let d = self.depth.get();
        if d >= 999 {
            return Err(sql_err("triggers nested too deep"));
        }
        crate::stack::check()?;
        self.depth.set(d + 1);
        // An action's statement runs as OR ABORT (sqlite3CodeRowTriggerDirect's OE_Abort).
        let r = parsed(self.db, sql).and_then(|stmts| {
            stmts.iter().try_for_each(|s| {
                let mut s = s.clone();
                if let Stmt::Update { conflict, .. } | Stmt::Insert { conflict, .. } = &mut s {
                    *conflict = Conflict::Abort;
                }
                self.change(&s, params).map(|_| ())
            })
        });
        self.depth.set(d);
        r
    }

    /// DROP TABLE with foreign keys on, as SQLite's sqlite3FkDropTable: the rows of a parent
    /// table are deleted first, so its children's actions run and their violations count; so are
    /// those of a child with a deferred key while deferred violations are outstanding, so the
    /// ones its rows made are taken off (a mismatch or a missing table is ignored). The table's
    /// own triggers don't fire for that DELETE.
    pub(super) fn fk_before_drop(&self, table: &str) -> Result<()> {
        if !self.db.fk_on.get() {
            return Ok(());
        }
        if children_of(self.db, table).is_empty() {
            let deferred_child = self.db.table_rc(table).is_some_and(|t| t.foreign_keys.iter().any(|fk| fk.deferred));
            if !deferred_child || self.db.fk_deferred.get() == 0 {
                return Ok(());
            }
        }
        let mut names: Vec<String> = Vec::new();
        let mut add = |s: &crate::database::Schema| names.extend(s.triggers.iter().filter(|(_, t, _)| t.eq_ignore_ascii_case(table)).map(|(n, _, _)| n.clone()));
        add(&self.db.schema());
        if let Some(t) = self.db.temp() {
            add(&t.schema());
        }
        let k = names.len();
        self.firing.borrow_mut().extend(names);
        let r = self.nested(&format!("DELETE FROM {}", quote(table)), &[]);
        {
            let mut f = self.firing.borrow_mut();
            let at = f.len() - k;
            f.truncate(at);
        }
        match r {
            Err(Error::Sql(m)) if m.starts_with("foreign key mismatch") || m.starts_with("no such table") => Ok(()),
            r => r,
        }
    }
}

/// The same stored value (an UPDATE that sets a key to what it was changes nothing).
fn same_value(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Null, Value::Null) => true,
        (Value::Integer(x), Value::Integer(y)) => x == y,
        (Value::Real(x), Value::Real(y)) => x.to_bits() == y.to_bits(),
        (Value::Text(x), Value::Text(y)) => x == y,
        (Value::Blob(x), Value::Blob(y)) => x == y,
        _ => false,
    }
}

/// When a statement ends: an immediate violation left (or, outside a transaction, a deferred
/// one) fails it.
pub(super) fn statement_end(db: &Database) -> Result<()> {
    if db.fk_on.get() && (db.fk_statement.get() > 0 || (!db.in_explicit() && db.fk_deferred.get() > 0)) {
        return Err(failed());
    }
    Ok(())
}

/// At COMMIT: a deferred violation left fails it, and the transaction stays open.
pub(super) fn commit_check(db: &Database) -> Result<()> {
    if db.fk_on.get() && db.fk_deferred.get() > 0 {
        return Err(failed());
    }
    Ok(())
}

/// PRAGMA foreign_key_list(table): SQLite's columns, its keys numbered from the last written.
pub(crate) fn list(db: &Database, table: &str) -> Result<QueryResult> {
    let columns = ["id", "seq", "table", "from", "to", "on_update", "on_delete", "match"].iter().map(|s| s.to_string()).collect();
    let mut rows = Vec::new();
    if let Some(t) = db.table_rc(table) {
        let n = t.foreign_keys.len();
        for (i, fk) in t.foreign_keys.iter().enumerate().rev() {
            for (seq, from) in fk.columns.iter().enumerate() {
                let to = fk.parent_columns.get(seq).map_or(Value::Null, |c| Value::Text(c.clone()));
                rows.push(vec![
                    Value::Integer((n - 1 - i) as i64),
                    Value::Integer(seq as i64),
                    Value::Text(fk.parent.clone()),
                    Value::Text(from.clone()),
                    to,
                    Value::Text(fk.on_update.name().into()),
                    Value::Text(fk.on_delete.name().into()),
                    Value::Text("NONE".into()),
                ]);
            }
        }
    }
    Ok(QueryResult { columns, rows })
}

/// PRAGMA foreign_key_check[(table)]: each row whose key has no parent (table, rowid, parent,
/// the key's id as foreign_key_list numbers it).
pub(crate) fn check(db: &Database, table: Option<&str>) -> Result<QueryResult> {
    let columns = ["table", "rowid", "parent", "fkid"].iter().map(|s| s.to_string()).collect();
    let tables: Vec<Rc<Table>> = match table {
        Some(name) => vec![db.table_rc(name).ok_or_else(|| sql_err(format!("no such table: {name}")))?],
        None => db.schema().tables.iter().filter(|t| !t.foreign_keys.is_empty()).cloned().collect(),
    };
    let w = W::new(db);
    let mut rows = Vec::new();
    for t in tables {
        let n = t.foreign_keys.len();
        // The keys as foreign_key_list numbers them, each with its parent's name as the key names
        // it; a parent table that doesn't exist (yet) is None: every row with a key refers to
        // nothing. A mismatch fails it, as in SQLite.
        let mut fks: Vec<(String, Vec<usize>, Option<Fk>)> = Vec::new();
        for i in (0..n).rev() {
            let def = &t.foreign_keys[i];
            if db.table_rc(&def.parent).is_none() {
                let cols = def.columns.iter().filter_map(|c| t.columns.iter().position(|x| x.name.eq_ignore_ascii_case(c))).collect();
                fks.push((def.parent.clone(), cols, None));
            } else {
                let fk = resolve(db, &t, i)?;
                fks.push((def.parent.clone(), fk.child_cols.clone(), Some(fk)));
            }
        }
        // Row by row (by rowid, or a WITHOUT ROWID table's key, whose rowid is NULL), each key in
        // turn, as SQLite's loop goes.
        let all = t.columns.iter().map(|c| quote(&c.name)).collect::<Vec<_>>().join(", ");
        let rowid = ["rowid", "_rowid_", "oid"].into_iter().find(|r| !t.columns.iter().any(|c| c.name.eq_ignore_ascii_case(r)));
        let sql = match (t.without_rowid, rowid) {
            (true, _) | (false, None) => {
                let order = t.primary_key.iter().map(|c| quote(c)).collect::<Vec<_>>().join(", ");
                format!("SELECT NULL, {all} FROM {}{}", quote(&t.name), if order.is_empty() || !t.without_rowid { String::new() } else { format!(" ORDER BY {order}") })
            }
            (false, Some(r)) => format!("SELECT {r}, {all} FROM {} ORDER BY {r}", quote(&t.name)),
        };
        for r in select(db, &sql, &[])? {
            let vals = &r[1..];
            for (id, (parent, cols, fk)) in fks.iter().enumerate() {
                let bad = match fk {
                    Some(fk) => match fk.child_key(vals) {
                        Some(key) => !w.parent_exists(fk, &key, None)?,
                        None => false,
                    },
                    None => !cols.is_empty() && cols.iter().all(|&c| !matches!(vals[c], Value::Null)),
                };
                if bad {
                    rows.push(vec![Value::Text(t.name.clone()), r[0].clone(), Value::Text(parent.clone()), Value::Integer(id as i64)]);
                }
            }
        }
    }
    Ok(QueryResult { columns, rows })
}
