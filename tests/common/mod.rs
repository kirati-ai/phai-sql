//! What the side-by-side tests share: the same statements run by phai-sql on one file and by
//! SQLite on another, compared statement by statement and at the end.
#![allow(dead_code)]

use phai_sql::{Database, Value};
use rusqlite::types::ValueRef;
use rusqlite::Connection;
use std::path::{Path, PathBuf};

pub fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join("phai-sql-tests");
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join(format!("{}-{name}.db", std::process::id()));
    for ext in ["", "-wal", "-shm", "-journal"] {
        let _ = std::fs::remove_file(format!("{}{ext}", p.display()));
    }
    p
}

pub fn key(v: ValueRef) -> String {
    match v {
        ValueRef::Null => "NULL".into(),
        ValueRef::Integer(i) => i.to_string(),
        ValueRef::Real(r) => format!("{r:?}"),
        ValueRef::Text(t) => format!("'{}'", String::from_utf8_lossy(t)),
        ValueRef::Blob(b) => format!("x{}", b.len()),
    }
}

pub fn ours_key(v: &Value) -> String {
    match v {
        Value::Null => "NULL".into(),
        Value::Integer(i) => i.to_string(),
        Value::Real(r) => format!("{r:?}"),
        Value::Text(t) => format!("'{t}'"),
        Value::Blob(b) => format!("x{}", b.len()),
    }
}

/// Every table's rows by rowid, read by SQLite.
pub fn contents(path: &Path) -> Vec<String> {
    let c = Connection::open(path).unwrap();
    let tables: Vec<String> = c.prepare("SELECT name FROM sqlite_schema WHERE type = 'table' ORDER BY name").unwrap().query_map([], |r| r.get(0)).unwrap().map(|r| r.unwrap()).collect();
    let mut out = Vec::new();
    for t in tables {
        // A WITHOUT ROWID table has no rowid: in the order of all its columns.
        let sql: String = c.query_row("SELECT sql FROM sqlite_schema WHERE name = ?1", [&t], |r| r.get(0)).unwrap_or_default();
        let q = if sql.to_ascii_uppercase().contains("WITHOUT ROWID") {
            let n: usize = c.prepare(&format!("SELECT * FROM \"{t}\"")).unwrap().column_count();
            format!("SELECT * FROM \"{t}\" ORDER BY {}", (1..=n).map(|i| i.to_string()).collect::<Vec<_>>().join(", "))
        } else {
            format!("SELECT rowid, * FROM \"{t}\" ORDER BY rowid")
        };
        let mut st = c.prepare(&q).unwrap();
        let n = st.column_count();
        out.push(format!("table {t}"));
        for row in st.query_map([], |r| Ok((0..n).map(|i| key(r.get_ref(i).unwrap())).collect::<Vec<_>>().join("|"))).unwrap() {
            out.push(row.unwrap());
        }
    }
    out
}

pub fn integrity(path: &Path) {
    let c = Connection::open(path).unwrap();
    let ok: String = c.query_row("PRAGMA integrity_check", [], |r| r.get(0)).unwrap();
    assert_eq!(ok, "ok", "integrity_check of {}", path.display());
}

/// A query's rows from SQLite and from phai-sql, as text.
pub fn rows_sqlite(c: &Connection, sql: &str) -> Vec<String> {
    let mut st = c.prepare(sql).unwrap();
    let n = st.column_count();
    st.query_map([], |r| Ok((0..n).map(|i| key(r.get_ref(i).unwrap())).collect::<Vec<_>>().join("|"))).unwrap().map(|r| r.unwrap()).collect()
}

pub fn rows_ours(db: &Database, sql: &str) -> Vec<String> {
    db.query(sql, &[]).unwrap().rows.iter().map(|r| r.iter().map(ours_key).collect::<Vec<_>>().join("|")).collect()
}

/// The two files, side by side.
pub struct Pair {
    pub name: String,
    pub ours: PathBuf,
    pub theirs: PathBuf,
    pub c: Connection,
    pub db: Database,
}

impl Pair {
    /// Two empty files (SQLite's, copied), foreign keys left as each engine sets them.
    pub fn new(name: &str) -> Pair {
        let (ours, theirs) = (temp(&format!("{name}-ours")), temp(&format!("{name}-theirs")));
        let c = Connection::open(&theirs).unwrap();
        c.execute_batch("PRAGMA journal_mode = DELETE; CREATE TABLE _seed(x); DROP TABLE _seed;").unwrap();
        drop(c);
        std::fs::copy(&theirs, &ours).unwrap();
        let c = Connection::open(&theirs).unwrap();
        let db = Database::open_writable(&ours).unwrap();
        Pair { name: name.into(), ours, theirs, c, db }
    }

    /// Runs on both; both must succeed, or fail with the same message.
    pub fn run(&self, sql: &str) {
        let a = self.c.execute_batch(sql).map_err(|e| match e {
            rusqlite::Error::SqliteFailure(_, Some(m)) => m,
            e => e.to_string(),
        });
        // rusqlite adds where in the statement SQLite stopped: " in <sql> at offset N".
        let a = a.map_err(|m| m.find(&format!(" in {sql}")).map_or(m.clone(), |i| m[..i].to_string()));
        let b = self.db.execute(sql, &[]).map(|_| ()).map_err(|e| e.to_string().trim_start_matches("SQL error: ").to_string());
        match (&a, &b) {
            (Ok(()), Ok(())) => {}
            (Err(x), Err(y)) => assert!(y.contains(x.as_str()), "{}: {sql}\n  SQLite: {x}\n  phai-sql: {y}", self.name),
            _ => panic!("{}: {sql}\n  SQLite: {a:?}\n  phai-sql: {b:?}", self.name),
        }
    }

    /// A query must give the same rows on both.
    pub fn same(&self, sql: &str) {
        assert_eq!(rows_sqlite(&self.c, sql), rows_ours(&self.db, sql), "{}: {sql}", self.name);
    }

    /// A query read by SQLite from both files (for what phai-sql can't query itself, such as
    /// sqlite_schema).
    pub fn same_by_sqlite(&self, sql: &str) {
        let ours = Connection::open(&self.ours).unwrap();
        assert_eq!(rows_sqlite(&self.c, sql), rows_sqlite(&ours, sql), "{}: {sql}", self.name);
    }

    /// Both files hold the same rows; ours passes integrity_check.
    pub fn finish(self) {
        let Pair { name, ours, theirs, c, db } = self;
        drop(db);
        drop(c);
        integrity(&ours);
        assert_eq!(contents(&theirs), contents(&ours), "{name}: the files differ");
    }
}

