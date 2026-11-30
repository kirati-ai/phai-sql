//! phai-sql as phai-data's file engine: every file a connection names (`Kind::Sqlite`) is opened
//! by phai-sql itself - encrypted as SQLCipher 4 does when the connection has a password - and
//! not by the SQLite library phai-data has built in. Set once, at start ([`install`]).
//!
//! A file with key slots (`<file>-keys` beside it, phai-sql's KeySlots) opens with any one
//! person's password, or - the password left empty - with the Windows user signed in when one of
//! the slots is theirs. Unlocking a slot is slow on purpose (Argon2id, about half a second), so
//! the file key it gives is kept for this run, by file and password, in memory only.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Mutex;

use phai_data::sqlite::{FileEngine, FileSession};
use phai_data::wire::Result1;
use phai_sql::{Database, Key, KeySlots, Value};

pub struct PhaiSql;

/// Files go to phai-sql from now on.
pub fn install() {
    phai_data::sqlite::set_file_engine(PhaiSql);
}

/// The file keys key slots gave this run, by file and the password that unlocked it.
static UNLOCKED: Mutex<Option<HashMap<(String, String), Key>>> = Mutex::new(None);

/// Whether `path` has key slots beside it.
pub fn has_slots(path: &str) -> bool {
    KeySlots::path_for(Path::new(path)).is_file()
}

/// The key that opens `path` with `password`: a key slot's file key when the file has slots
/// (unlocked once, then kept), else the password itself; `None` for a file without either.
pub fn key_for(path: &str, password: &str) -> Result<Option<Key>, String> {
    if !has_slots(path) {
        return Ok((!password.is_empty()).then(|| Key::Password(password.into())));
    }
    let id = (path.to_string(), password.to_string());
    if let Some(k) = UNLOCKED.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new).get(&id) {
        return Ok(Some(k.clone()));
    }
    let slots = KeySlots::load(Path::new(path)).map_err(|e| e.to_string())?;
    let key = if password.is_empty() { slots.unlock_windows_user() } else { slots.unlock_password(password) }.map_err(|e| e.to_string())?;
    UNLOCKED.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new).insert(id, key.clone());
    Ok(Some(key))
}

/// What was kept for `path` forgotten: after its slots change or it is re-keyed.
pub fn forget(path: &str) {
    UNLOCKED.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new).retain(|(p, _), _| p != path);
}

fn open(path: &str, password: &str) -> Result<Database, String> {
    let exists = Path::new(path).exists();
    let db = match (key_for(path, password)?, exists) {
        (None, true) => Database::open_writable(path),
        (None, false) => Database::create(path),
        (Some(k), true) => Database::open_writable_encrypted(path, &k),
        (Some(k), false) => Database::create_encrypted(path, &k),
    };
    db.map_err(|e| e.to_string())
}

fn text(v: &Value) -> Option<String> {
    match v {
        Value::Null => None,
        Value::Integer(i) => Some(i.to_string()),
        Value::Real(f) => Some(phai_sql::real_to_text(*f)),
        Value::Text(s) => Some(s.clone()),
        Value::Blob(b) => Some(format!("0x{}", b.iter().map(|x| format!("{x:02X}")).collect::<String>())),
    }
}

/// Whether a statement gives rows: a query, a pragma, a change with RETURNING.
fn gives_rows(sql: &str) -> bool {
    let first = sql.trim_start().split(|c: char| !c.is_ascii_alphabetic()).next().unwrap_or("").to_ascii_uppercase();
    matches!(first.as_str(), "SELECT" | "WITH" | "VALUES" | "PRAGMA" | "EXPLAIN") || sql.to_ascii_uppercase().contains("RETURNING")
}

struct Session(Database);

impl Session {
    fn run(&mut self, sql: &str, params: &[Value], max: usize) -> Result<(Result1, bool), String> {
        if !gives_rows(sql) {
            let affected = self.0.execute(sql, params).map_err(|e| e.to_string())? as u64;
            return Ok((Result1 { affected, ..Default::default() }, false));
        }
        let mut rows = Vec::new();
        let mut cut = false;
        let columns = self
            .0
            .query_each(sql, params, &mut |row| {
                if rows.len() >= max {
                    cut = true;
                    return false;
                }
                rows.push(row.iter().map(text).collect());
                true
            })
            .map_err(|e| e.to_string())?;
        Ok((Result1 { columns, rows, affected: 0 }, cut))
    }
}

impl FileSession for Session {
    fn query(&mut self, sql: &str, max: usize) -> Result<Vec<(Result1, bool)>, String> {
        let statements: Vec<String> = phai_sql::split_statements(sql).map_err(|e| e.to_string())?.into_iter().map(str::to_string).collect();
        statements.iter().map(|s| self.run(s, &[], max)).collect()
    }

    /// A query's plan: phai-sql has none to give yet (EXPLAIN QUERY PLAN is on the engine's list;
    /// engine-query-plan.patch beside this crate holds a way). Said so, not guessed - SQLite's
    /// plan would be another engine's.
    /// The plan phai-sql chose for a SELECT (`Database::query_plan`): how it reads each table,
    /// what it sorts, in SQLite's EXPLAIN QUERY PLAN words; anything else is refused by it.
    fn plan(&mut self, sql: &str) -> Result<Vec<(usize, String)>, String> {
        Ok(self.0.query_plan(sql).map_err(|e| e.to_string())?.into_iter().map(|s| (s.depth, s.detail)).collect())
    }

    /// Statement by statement: what ran before one that failed is kept, with its error.
    fn query_each(&mut self, sql: &str, max: usize) -> (Vec<(Result1, bool)>, Option<String>) {
        let statements: Vec<String> = match phai_sql::split_statements(sql) {
            Ok(v) => v.into_iter().map(str::to_string).collect(),
            Err(e) => return (Vec::new(), Some(e.to_string())),
        };
        let mut out = Vec::new();
        for s in &statements {
            match self.run(s, &[], max) {
                Ok(r) => out.push(r),
                Err(e) => return (out, Some(e)),
            }
        }
        (out, None)
    }

    fn execute(&mut self, sql: &str, params: &[Option<&str>], max: usize) -> Result<(Result1, bool), String> {
        let values: Vec<Value> = params.iter().map(|p| p.map(|s| Value::Text(s.to_string())).unwrap_or(Value::Null)).collect();
        self.run(sql, &values, max)
    }
}

impl FileEngine for PhaiSql {
    fn version(&self, path: &str, password: &str) -> Result<String, String> {
        let db = open(path, password)?;
        let n = db.tables().iter().filter(|t| !t.name.starts_with("sqlite_")).count();
        Ok(format!("phai-sql, {n} table(s)"))
    }

    fn open(&self, path: &str, password: &str) -> Result<Box<dyn FileSession>, String> {
        Ok(Box::new(Session(open(path, password)?)))
    }
}
