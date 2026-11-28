//! A REAL written as text, against SQLite: random doubles of every size (from their bits, and
//! from sums and quotients of short decimals), each CAST to TEXT by both.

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
