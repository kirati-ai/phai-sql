//! Reads every table of a SQLite file with phai-database and with real SQLite, and says whether
//! they agree, printing no values (safe for other people's files):
//! `cargo run --release --example verify -- a.db b.db ...`

use phai_database::{Database, Value};
use rusqlite::types::ValueRef;
use rusqlite::{Connection, OpenFlags};

fn key(v: &Value) -> String {
    match v {
        Value::Null => "N".into(),
        Value::Integer(i) => format!("I{i}"),
        Value::Real(r) => format!("R{:x}", r.to_bits()),
        Value::Text(s) => format!("T{s}"),
        Value::Blob(b) => format!("B{b:?}"),
    }
}

fn key_ref(v: ValueRef) -> String {
    match v {
        ValueRef::Null => "N".into(),
        ValueRef::Integer(i) => format!("I{i}"),
        ValueRef::Real(r) => format!("R{:x}", r.to_bits()),
        ValueRef::Text(t) => format!("T{}", String::from_utf8_lossy(t)),
        ValueRef::Blob(b) => format!("B{b:?}"),
    }
}

fn main() {
    let mut all_ok = true;
    for path in std::env::args().skip(1) {
        let db = match Database::open(&path) {
            Ok(db) => db,
            Err(e) => {
                println!("{path}: refused: {e}");
                continue;
            }
        };
        let c = Connection::open_with_flags(&path, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX).unwrap();
        let (mut tables, mut rows, mut skipped) = (0, 0usize, 0);
        let mut problem = None;
        for t in db.tables() {
            if t.unsupported.is_some() {
                skipped += 1;
                continue;
            }
            let q = if t.without_rowid { format!("SELECT * FROM \"{}\"", t.name.replace('"', "\"\"")) } else { format!("SELECT rowid, * FROM \"{}\" ORDER BY rowid", t.name.replace('"', "\"\"")) };
            let mut st = c.prepare(&q).unwrap();
            let n = st.column_count();
            let mut theirs: Vec<Vec<String>> = st.query_map([], |r| Ok((0..n).map(|i| key_ref(r.get_ref(i).unwrap())).collect())).unwrap().map(|r| r.unwrap()).collect();
            let mut ours: Vec<Vec<String>> = Vec::new();
            for r in db.rows(&t.name).unwrap() {
                match r {
                    Ok(r) => ours.push(r.rowid.map(|id| format!("I{id}")).into_iter().chain(r.values.iter().map(key)).collect()),
                    Err(e) => {
                        problem.get_or_insert(format!("table {}: {e}", t.name));
                        break;
                    }
                }
            }
            if t.without_rowid {
                theirs.sort();
                ours.sort();
            }
            if theirs != ours {
                let at = theirs.iter().zip(&ours).position(|(a, b)| a != b).unwrap_or(theirs.len().min(ours.len()));
                problem.get_or_insert(format!("table {}: differs at row {at} ({} rows in SQLite, {} here)", t.name, theirs.len(), ours.len()));
            }
            tables += 1;
            rows += ours.len();
        }
        match problem {
            None => println!("{path}: same as SQLite - {tables} tables, {rows} rows{}", if skipped > 0 { format!(", {skipped} not read (virtual or unsupported)") } else { String::new() }),
            Some(p) => {
                all_ok = false;
                println!("{path}: DIFFERENT - {p}");
            }
        }
    }
    if !all_ok {
        std::process::exit(1);
    }
}
