//! A second look at the speed work in tests/speed_fast_clone.rs: the edges of the CHECKs that
//! INSERT now tests in Rust (FastColCheck), the hints kept between transactions now that a
//! commit no longer counts as a change of shape, and the cached wal-index block.
mod common;

use common::Pair;
use phai_sql::{Database, Value};
use rusqlite::Connection;

/// One INSERT with parameters on both engines: both succeed, or both fail with the same message.
fn ins(p: &Pair, sql: &str, vals: &[Value]) {
    let theirs: Vec<rusqlite::types::Value> = vals
        .iter()
        .map(|v| match v {
            Value::Null => rusqlite::types::Value::Null,
            Value::Integer(i) => rusqlite::types::Value::Integer(*i),
            Value::Real(r) => rusqlite::types::Value::Real(*r),
            Value::Text(s) => rusqlite::types::Value::Text(s.clone()),
            Value::Blob(b) => rusqlite::types::Value::Blob(b.clone()),
        })
        .collect();
    let a = p.c.execute(sql, rusqlite::params_from_iter(theirs)).map(|_| ()).map_err(|e| match e {
        rusqlite::Error::SqliteFailure(_, Some(m)) => m,
        e => e.to_string(),
    });
    let b = p.db.execute(sql, vals).map(|_| ()).map_err(|e| e.to_string().trim_start_matches("SQL error: ").to_string());
    match (&a, &b) {
        (Ok(()), Ok(())) => {}
        (Err(x), Err(y)) => assert!(y.contains(x.as_str()), "{sql} {vals:?}\n  SQLite: {x}\n  phai-sql: {y}"),
        _ => panic!("{sql} {vals:?}\n  SQLite: {a:?}\n  phai-sql: {b:?}"),
    }
}

#[test]
fn fast_checks_on_odd_values() {
    let p = Pair::new("review-fast-clone-odd");
    p.run(
        "CREATE TABLE t (
            id INTEGER PRIMARY KEY,
            s TEXT CHECK (length(s) <= 3),
            n NUMERIC CHECK (length(n) <= 4),
            r REAL CHECK (length(r) <= 4),
            b ANY CHECK (length(CAST(b AS BLOB)) <= 3),
            i INT CHECK (i IS NULL OR typeof(i) = 'integer'),
            j INT CHECK (j IS NULL OR (typeof(j) = 'integer' AND j BETWEEN 5 AND 1)),
            k TEXT CHECK (k IS NULL OR (typeof(k) = 'integer' AND k >= 0)),
            z TEXT CHECK (length(z) <= -1)
        )",
    );
    let sql = "INSERT INTO t(s, n, r, b, i, j, k) VALUES (?, ?, ?, ?, ?, ?, ?)";
    let base = || vec![Value::Null, Value::Null, Value::Null, Value::Null, Value::Null, Value::Null, Value::Null];
    let mut cases: Vec<(usize, Value)> = vec![
        (0, Value::Text("abc".into())),
        (0, Value::Text("abcd".into())),
        (0, Value::Text("กขค".into())),
        (0, Value::Text("กขคง".into())),
        (0, Value::Text("a\0bcdef".into())),
        (0, Value::Integer(123)),
        (0, Value::Integer(-12)),
        (0, Value::Integer(1234)),
        (0, Value::Real(1.5)),
        (0, Value::Real(12.5)),
        (0, Value::Blob(vec![0, 0, 0])),
        (0, Value::Blob(vec![1, 2, 3, 4])),
        (1, Value::Integer(9999)),
        (1, Value::Integer(10000)),
        (1, Value::Real(1.5)),
        (1, Value::Real(12.25)),
        (1, Value::Real(100.0)),
        (1, Value::Real(1e20)),
        (1, Value::Text("12.0".into())),
        (1, Value::Text(" 12".into())),
        (2, Value::Integer(5)),
        (2, Value::Integer(12345)),
        (2, Value::Real(0.1)),
        (2, Value::Real(1e100)),
        (2, Value::Text("3".into())),
        (3, Value::Text("กข".into())),
        (3, Value::Text("ab".into())),
        (3, Value::Integer(1234)),
        (3, Value::Real(1.5)),
        (4, Value::Integer(7)),
        (4, Value::Text("12".into())),
        (4, Value::Text("12x".into())),
        (4, Value::Real(12.0)),
        (4, Value::Real(12.5)),
        (4, Value::Blob(vec![1])),
        (5, Value::Integer(3)),
        (6, Value::Integer(7)),
        (6, Value::Text("7".into())),
        (6, Value::Text("-7".into())),
    ];
    for (k, v) in cases.drain(..) {
        let mut vals = base();
        vals[k] = v;
        ins(&p, sql, &vals);
    }
    // The CHECK on z: NULL passes (NULL <= -1 is NULL), '' fails.
    ins(&p, "INSERT INTO t(z) VALUES (?)", &[Value::Null]);
    ins(&p, "INSERT INTO t(z) VALUES (?)", &[Value::Text(String::new())]);
    p.same("SELECT * FROM t ORDER BY id");
    p.finish();
}

#[test]
fn fast_checks_and_conflict_clauses() {
    let p = Pair::new("review-fast-clone-conflict");
    p.run("CREATE TABLE u (id INTEGER PRIMARY KEY, s TEXT CHECK (length(s) <= 2), CONSTRAINT named CHECK (length(CAST(s AS BLOB)) <= 4))");
    for verb in ["INSERT", "INSERT OR IGNORE", "INSERT OR REPLACE", "INSERT OR FAIL", "INSERT OR ABORT"] {
        ins(&p, &format!("{verb} INTO u(s) VALUES (?)"), &[Value::Text("ab".into())]);
        ins(&p, &format!("{verb} INTO u(s) VALUES (?)"), &[Value::Text("abc".into())]);
        ins(&p, &format!("{verb} INTO u(s) VALUES (?)"), &[Value::Text("กข".into())]);
        p.run(&format!("{verb} INTO u(s) VALUES ('x'), ('yy'), ('zzz'), ('w')"));
        p.same("SELECT * FROM u ORDER BY id");
    }
    p.run("BEGIN");
    p.run("INSERT INTO u(s) VALUES ('ok')");
    p.run("INSERT OR ROLLBACK INTO u(s) VALUES ('long')");
    p.same("SELECT * FROM u ORDER BY id");
    p.finish();
}

/// Two handles on one file in rollback mode, and SQLite, take turns adding rows to a table with
/// indexes: the append and index hints one handle keeps across its commits must notice the
/// other's writes (pager::reset).
#[test]
fn hints_across_handles_in_rollback_mode() {
    let path = common::temp("review-fast-clone-handles");
    let ext = Connection::open(&path).unwrap();
    ext.execute_batch(
        "PRAGMA journal_mode = DELETE;
         CREATE TABLE t (id INTEGER PRIMARY KEY, a INT, s TEXT CHECK (length(s) <= 40));
         CREATE INDEX t_a ON t(a);
         CREATE INDEX t_s ON t(s);",
    )
    .unwrap();
    let d1 = Database::open_writable(&path).unwrap();
    let d2 = Database::open_writable(&path).unwrap();
    let sql = "INSERT INTO t(a, s) VALUES (?, ?)";
    let mut n = 0i64;
    for round in 0..300 {
        for (who, db) in [("one", &d1), ("two", &d2)] {
            for _ in 0..(1 + round % 5) {
                n += 1;
                db.execute(sql, &[Value::Integer((n * 7919) % 1000), Value::Text(format!("{who}-{n:06}-ข้อความ"))]).unwrap();
            }
        }
        if round % 7 == 0 {
            n += 1;
            ext.execute(sql, rusqlite::params![(n * 31) % 1000, format!("sqlite-{n:06}")]).unwrap();
        }
        if round % 50 == 49 {
            d1.execute("DELETE FROM t WHERE a % 3 = 0", &[]).unwrap();
            d2.execute("UPDATE t SET a = a + 1000 WHERE a % 5 = 0", &[]).unwrap();
        }
    }
    drop(d1);
    drop(d2);
    let rows: i64 = ext.query_row("SELECT count(*) FROM t", [], |r| r.get(0)).unwrap();
    let by_a: i64 = ext.query_row("SELECT count(*) FROM t INDEXED BY t_a WHERE a >= 0", [], |r| r.get(0)).unwrap();
    let by_s: i64 = ext.query_row("SELECT count(*) FROM t INDEXED BY t_s WHERE s >= ''", [], |r| r.get(0)).unwrap();
    assert_eq!((rows, by_a), (by_s, rows));
    drop(ext);
    common::integrity(&path);
}

/// The same in WAL mode, with a third writer that checkpoints and restarts the WAL between
/// another handle's commits, so the cached wal-index block must be dropped each time.
#[test]
fn hints_and_cached_wal_index_across_handles_in_wal_mode() {
    let path = common::temp("review-fast-clone-handles-wal");
    let ext = Connection::open(&path).unwrap();
    ext.execute_batch(
        "PRAGMA journal_mode = WAL;
         CREATE TABLE t (id INTEGER PRIMARY KEY, a INT, s TEXT);
         CREATE INDEX t_a ON t(a);",
    )
    .unwrap();
    let d1 = Database::open_writable(&path).unwrap();
    let d2 = Database::open_writable(&path).unwrap();
    let sql = "INSERT INTO t(a, s) VALUES (?, ?)";
    let mut n = 0i64;
    for round in 0..400 {
        for db in [&d1, &d2] {
            n += 1;
            db.execute(sql, &[Value::Integer((n * 7919) % 1000), Value::Text(format!("{n:08}").repeat(1 + (n % 9) as usize))]).unwrap();
        }
        if round % 37 == 0 {
            let _: i64 = ext.query_row("PRAGMA wal_checkpoint(RESTART)", [], |r| r.get(0)).unwrap();
        }
        if round % 61 == 0 {
            d1.execute("PRAGMA wal_checkpoint(TRUNCATE)", &[]).ok();
        }
        if round % 13 == 0 {
            let a = d2.query("SELECT count(*) FROM t", &[]).unwrap().rows[0][0].clone();
            let b = d1.query("SELECT count(*) FROM t", &[]).unwrap().rows[0][0].clone();
            assert_eq!((a, b), (Value::Integer(n), Value::Integer(n)), "round {round}");
        }
    }
    drop(d1);
    drop(d2);
    let rows: i64 = ext.query_row("SELECT count(*) FROM t", [], |r| r.get(0)).unwrap();
    let by_a: i64 = ext.query_row("SELECT count(*) FROM t INDEXED BY t_a WHERE a >= 0", [], |r| r.get(0)).unwrap();
    assert_eq!((rows, by_a), (n, n));
    drop(ext);
    common::integrity(&path);
}
