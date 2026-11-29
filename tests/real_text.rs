//! A REAL written as text, against SQLite: random doubles of every size (from their bits, and
//! from sums and quotients of short decimals), each CAST to TEXT by both.

mod common;

use phai_sql::{Database, Value};
use rusqlite::Connection;

#[test]
fn reals_as_text_match_sqlite() {
    let c = Connection::open_in_memory().unwrap();
    let db = Database::in_memory().unwrap();
    let mut st = c.prepare("SELECT CAST(?1 AS TEXT)").unwrap();
    let mut seed: u64 = 0x9e37_79b9_7f4a_7c15;
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    let mut wrong = Vec::new();
    for i in 0..200_000 {
        let x = match i % 4 {
            0 => f64::from_bits(next()),
            1 => (next() % 1_000_000) as f64 / ((next() % 999) + 1) as f64,
            2 => (next() % 10_000) as f64 / 100.0 + (next() % 10_000) as f64 / 1000.0,
            _ => ((next() % 2000) as f64 - 1000.0) * 10f64.powi((next() % 40) as i32 - 20) / 7.0,
        };
        if !x.is_finite() {
            continue;
        }
        let theirs: String = st.query_row([x], |r| r.get(0)).unwrap();
        let ours = match &db.query("SELECT CAST(?1 AS TEXT)", &[Value::Real(x)]).unwrap().rows[0][0] {
            Value::Text(t) => t.clone(),
            v => format!("{v:?}"),
        };
        if theirs != ours {
            wrong.push(format!("{x:e} ({:#x}): SQLite {theirs}, ours {ours}", x.to_bits()));
        }
    }
    assert!(wrong.is_empty(), "{} of 200000 differ, the first: {:#?}", wrong.len(), &wrong[..wrong.len().min(10)]);
}

/// -0.0 as text is "0.0" in SQLite (sqlite3FpDecode gives a zero no sign), wherever a real
/// becomes text: CAST, quote, ||, a TEXT column, JSON.
#[test]
fn negative_zero_as_text() {
    let p = common::Pair::new("negzero");
    p.run("CREATE TABLE t(c TEXT, r REAL, n NUMERIC, b)");
    p.run("INSERT INTO t VALUES (-0.0, -0.0, -0.0, -0.0), (0.0 * -1, 0.0 * -1, 0.0 * -1, 0.0 * -1)");
    p.same("SELECT c, typeof(c), r, n, b, CAST(b AS TEXT), quote(b), b || 'x', json_array(b) FROM t");
    p.same("SELECT CAST(-0.0 AS TEXT), quote(-0.0), -0.0 || '', json_array(-0.0), printf('%s', -0.0)");
    p.finish();
}

/// A STRICT table's ANY column keeps values as they come (no NUMERIC conversions), and a value
/// of the wrong type is named as SQLite names it: INT, REAL, TEXT, BLOB.
#[test]
fn strict_any_and_type_errors() {
    let p = common::Pair::new("strict-any");
    p.run("CREATE TABLE s(id INTEGER PRIMARY KEY, x ANY, i INT, b BLOB, r REAL, t TEXT) STRICT");
    p.run("INSERT INTO s(x) VALUES ('9223372036854775808'), (3.0), ('12'), (' 12 '), (-0.0), (x'00'), (NULL), (7)");
    p.same("SELECT id, x, typeof(x) FROM s ORDER BY id");
    p.run("UPDATE s SET x = '1e3' WHERE id = 1");
    p.run("UPDATE s SET x = x || '' WHERE id = 7");
    p.same("SELECT id, x, typeof(x) FROM s ORDER BY id");
    for bad in [
        "INSERT INTO s(b) VALUES (1)",
        "INSERT INTO s(b) VALUES (1.5)",
        "INSERT INTO s(i) VALUES ('abc')",
        "INSERT INTO s(i) VALUES (x'01')",
        "INSERT INTO s(t) VALUES (x'01')",
        "INSERT INTO s(r) VALUES ('abc')",
        "UPDATE s SET b = 5 WHERE id = 2",
        "UPDATE s SET i = 2.5 WHERE id = 2",
    ] {
        p.run(bad);
    }
    p.run("CREATE TABLE plain(x ANY)");
    p.run("INSERT INTO plain VALUES ('12'), ('3.0'), ('abc')");
    p.same("SELECT x, typeof(x) FROM plain");
    p.finish();
}
