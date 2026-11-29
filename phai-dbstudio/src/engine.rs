//! phai-sql as phai-data's file engine: every file a connection names (`Kind::Sqlite`) is opened
//! by phai-sql itself - encrypted as SQLCipher 4 does when the connection has a password - and
//! not by the SQLite library phai-data has built in. Set once, at start ([`install`]).

use phai_data::sqlite::{FileEngine, FileSession};
use phai_data::wire::Result1;
use phai_sql::{Database, Key, Value};

pub struct PhaiSql;

/// Files go to phai-sql from now on.
pub fn install() {
    phai_data::sqlite::set_file_engine(PhaiSql);
}

fn open(path: &str, password: &str) -> Result<Database, String> {
    let exists = std::path::Path::new(path).exists();
    let db = match (password.is_empty(), exists) {
        (true, true) => Database::open_writable(path),
        (true, false) => Database::create(path),
        (false, true) => Database::open_writable_encrypted(path, &Key::Password(password.into())),
        (false, false) => Database::create_encrypted(path, &Key::Password(password.into())),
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
