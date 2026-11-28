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

use super::ast::Stmt;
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

    fn parent_exists(&self, fk: &Fk, key: &[Value]) -> Result<bool> {
        let cond = fk.parent_cols.iter().enumerate().map(|(k, &p)| format!("{} = ?{}", quote(&fk.parent.columns[p].name), k + 1)).collect::<Vec<_>>().join(" AND ");
        Ok(!select(self.db, &format!("SELECT 1 FROM {} WHERE {cond} LIMIT 1", quote(&fk.parent.name)), key)?.is_empty())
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
    /// row is its own parent.
    fn child_added(&self, fk: &Fk, new: &[Value]) -> Result<()> {
        let Some(key) = fk.child_key(new) else { return Ok(()) };
        if fk.same_table() && fk.parent_cols.iter().zip(&key).enumerate().all(|(k, (&p, v))| equal(fk, k, &new[p], v)) {
            return Ok(());
        }
        if !self.parent_exists(fk, &key)? {
            self.bump(fk, 1);
        }
        Ok(())
    }

    /// A row about to leave a child table: if its parent was missing, that violation is mended.
    fn child_removed(&self, fk: &Fk, old: &[Value]) -> Result<()> {
        let Some(key) = fk.child_key(old) else { return Ok(()) };
        if self.outstanding(fk) > 0 && !self.parent_exists(fk, &key)? {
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
    fn parent_removed(&self, fk: Fk, old: &[Value], rowid: i64, new: Option<&[Value]>, pending: &mut Vec<Pending>) -> Result<()> {
        let Some(key) = fk.parent_key(old) else { return Ok(()) };
        let n = self.count_children(&fk, &key, fk.same_table().then_some(rowid))?;
        if n == 0 {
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
    pub(super) fn fk_insert(&self, t: &Table, new: &[Value]) -> Result<()> {
        let (mine, theirs) = self.fks_of(t)?;
        for fk in &mine {
            self.child_added(fk, new)?;
        }
        for fk in &theirs {
            self.parent_added(fk, new)?;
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

    /// Before row `rowid` of `t` changes from `old` to `new`: only the keys that change count.
    pub(super) fn fk_update(&self, t: &Table, old: &[Value], new: &[Value], rowid: i64) -> Result<Vec<Pending>> {
        let (mine, theirs) = self.fks_of(t)?;
        let changed = |cols: &[usize]| cols.iter().any(|&c| !same_value(&old[c], &new[c]));
        for fk in &mine {
            if changed(&fk.child_cols) {
                self.child_removed(fk, old)?;
                self.child_added(fk, new)?;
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
        let d = self.depth.get();
        if d >= 1000 {
            return Err(sql_err("too many levels of trigger recursion"));
        }
        self.depth.set(d + 1);
        let r = parsed(self.db, sql).and_then(|stmts| stmts.iter().try_for_each(|s| self.change(s, params).map(|_| ())));
        self.depth.set(d);
        r
    }

    /// DROP TABLE of a parent table, with foreign keys on: its rows are deleted first, so its
    /// children's actions run and their violations count (as SQLite does; a mismatch is ignored).
    pub(super) fn fk_before_drop(&self, table: &str) -> Result<()> {
        if !self.db.fk_on.get() || children_of(self.db, table).is_empty() {
            return Ok(());
        }
        match self.nested(&format!("DELETE FROM {}", quote(table)), &[]) {
            Err(Error::Sql(m)) if m.starts_with("foreign key mismatch") => Ok(()),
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
        for i in (0..n).rev() {
            let fk = resolve(db, &t, i)?;
            let cols = fk.child_cols.iter().map(|&c| quote(&t.columns[c].name)).collect::<Vec<_>>().join(", ");
            for r in select(db, &format!("SELECT rowid, {cols} FROM {}", quote(&t.name)), &[])? {
                let Value::Integer(rowid) = r[0] else { continue };
                let mut vals = vec![Value::Null; t.columns.len()];
                for (k, &c) in fk.child_cols.iter().enumerate() {
                    vals[c] = r[1 + k].clone();
                }
                if let Some(key) = fk.child_key(&vals) {
                    if !w.parent_exists(&fk, &key)? {
                        rows.push(vec![Value::Text(t.name.clone()), Value::Integer(rowid), Value::Text(fk.parent.name.clone()), Value::Integer((n - 1 - i) as i64)]);
                    }
                }
            }
        }
    }
    Ok(QueryResult { columns, rows })
}
