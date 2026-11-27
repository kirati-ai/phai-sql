//! Kept plans (prepared statements without being asked): a SELECT run again must answer as if
//! it were planned afresh - after the rows change, with other parameters, after the schema
//! changes, here or in another program. Each answer is checked against SQLite's.

use phai_database::{Database, Value};
use rusqlite::Connection;

fn temp(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join("phai-database-tests");
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join(format!("{}-plans-{name}.db", std::process::id()));
    for ext in ["", "-wal", "-shm", "-journal"] {
        let _ = std::fs::remove_file(format!("{}{ext}", p.display()));
    }
    p
}

fn sqlite_rows(c: &Connection, sql: &str, params: &[Value]) -> Vec<Vec<String>> {
    let mut st = c.prepare(sql).unwrap();
    let n = st.column_count();
    let ps: Vec<rusqlite::types::Value> = params
        .iter()
        .map(|v| match v {
            Value::Integer(i) => rusqlite::types::Value::Integer(*i),
            Value::Text(s) => rusqlite::types::Value::Text(s.clone()),
            Value::Null => rusqlite::types::Value::Null,
            Value::Real(r) => rusqlite::types::Value::Real(*r),
            Value::Blob(b) => rusqlite::types::Value::Blob(b.clone()),
        })
        .collect();
    st.query_map(rusqlite::params_from_iter(ps), |r| {
        Ok((0..n)
            .map(|i| match r.get_ref(i).unwrap() {
                rusqlite::types::ValueRef::Null => "NULL".to_string(),
                rusqlite::types::ValueRef::Integer(i) => i.to_string(),
                rusqlite::types::ValueRef::Real(f) => format!("{f:?}"),
                rusqlite::types::ValueRef::Text(t) => String::from_utf8_lossy(t).into_owned(),
                rusqlite::types::ValueRef::Blob(b) => format!("{b:?}"),
            })
            .collect())
    })
    .unwrap()
    .map(|r| r.unwrap())
    .collect()
}

fn phai_rows(db: &Database, sql: &str, params: &[Value]) -> Vec<Vec<String>> {
    db.query(sql, params)
        .unwrap()
        .rows
        .into_iter()
        .map(|r| {
            r.into_iter()
                .map(|v| match v {
                    Value::Null => "NULL".to_string(),
                    Value::Integer(i) => i.to_string(),
                    Value::Real(f) => format!("{f:?}"),
                    Value::Text(s) => s,
                    Value::Blob(b) => format!("{b:?}"),
                })
                .collect()
        })
        .collect()
}

const QUERIES: &[&str] = &[
    "SELECT count(*) FROM t WHERE x IN (SELECT x FROM u WHERE k = ?)",
    "SELECT id FROM t WHERE EXISTS (SELECT 1 FROM u WHERE k = ?) ORDER BY id LIMIT 3",
    "SELECT (SELECT max(x) FROM u WHERE k = ?), count(*) FROM t",
    "SELECT k, count(*) FROM u WHERE x > (SELECT avg(x) FROM t) AND k <> ? GROUP BY k ORDER BY k",
    "SELECT * FROM t WHERE id = (SELECT min(id) FROM t WHERE x >= ?)",
];

#[test]
fn kept_plans_answer_like_fresh_ones() {
    let p = temp("kept");
    let db = Database::create(&p).unwrap();
    db.execute("CREATE TABLE t(id INTEGER PRIMARY KEY, x INTEGER); CREATE TABLE u(k TEXT, x INTEGER); CREATE INDEX u_k ON u(k);", &[]).unwrap();
    let c = Connection::open(&p).unwrap();
    let check = |round: &str| {
        for q in QUERIES {
            for param in [Value::Text("a".into()), Value::Text("b".into()), Value::Integer(3), Value::Text("ไม่มี".into())] {
                let params = [param];
                assert_eq!(phai_rows(&db, q, &params), sqlite_rows(&c, q, &params), "{round}: {q} with {:?}", params[0]);
            }
        }
    };
    check("empty");
    for i in 0..20 {
        db.execute("INSERT INTO t(x) VALUES (?)", &[Value::Integer(i % 7)]).unwrap();
        db.execute("INSERT INTO u VALUES (?, ?)", &[Value::Text(if i % 2 == 0 { "a" } else { "b" }.into()), Value::Integer(i)]).unwrap();
    }
    check("rows added here");
    // Another program changes the rows.
    c.execute_batch("DELETE FROM u WHERE k = 'a' AND x > 10; INSERT INTO t(x) VALUES (100), (3);").unwrap();
    check("rows changed by SQLite");
    // Another program changes the schema: the same text means another table now.
    c.execute_batch("DROP TABLE u; CREATE TABLE u(x INTEGER, k TEXT, extra); INSERT INTO u VALUES (3, 'a', 1), (5, 'b', 2);").unwrap();
    check("u made again by SQLite");
    // This program changes the schema, inside a transaction that rolls back, then for real.
    db.execute("BEGIN; DROP TABLE u; CREATE TABLE u(k TEXT, x INTEGER); INSERT INTO u VALUES ('a', 999);", &[]).unwrap();
    assert_eq!(phai_rows(&db, QUERIES[2], &[Value::Text("a".into())])[0][0], "999");
    db.execute("ROLLBACK", &[]).unwrap();
    check("after a rolled-back schema change");
    db.execute("ALTER TABLE t ADD COLUMN y DEFAULT 'd'", &[]).unwrap();
    check("t with a new column");
}
