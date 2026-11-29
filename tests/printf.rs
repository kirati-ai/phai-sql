//! printf() / format() against SQLite: every conversion and flag SQLite's printf.c knows, over
//! integers (the i64 ends too), reals (-0.0, 1e308, subnormals, infinities, halves that round),
//! text (quotes, controls, Thai, 4-byte characters), blobs and NULL; a fixed table of formats
//! and then random ones, built from flags, widths, precisions and `*` in any order.

use phai_sql::{Database, Value};
use rusqlite::types::Value as SqlValue;
use rusqlite::Connection;

fn to_sql(v: &Value) -> SqlValue {
    match v {
        Value::Null => SqlValue::Null,
        Value::Integer(i) => SqlValue::Integer(*i),
        Value::Real(r) => SqlValue::Real(*r),
        Value::Text(t) => SqlValue::Text(t.clone()),
        Value::Blob(b) => SqlValue::Blob(b.clone()),
    }
}

fn values() -> Vec<Value> {
    let mut v: Vec<Value> = [0, 1, -1, 2, 3, 4, 7, 11, 12, 13, 21, 22, 23, 42, -42, 101, 111, 112, 255, 1000, 65535, 999_999, 1_234_567, -1_234_567, 4_294_967_296, i64::MAX, i64::MIN, i64::MIN + 1]
        .into_iter()
        .map(Value::Integer)
        .collect();
    let reals = [
        0.0, -0.0, 0.1, -0.1, 0.5, 1.5, 2.5, -2.5, 0.05, 0.005, 0.0049999, 9.995, 99999.5, 49.47, 1.0 / 3.0, -2.0 / 3.0,
        3.141592653589793, 2.718281828459045, 123456.789, 0.000123456, 1e-5, 1e-4, 1e15, 1e16, 1e17, 1e20, 1e21, 1e100,
        1e-100, 1e308, -1e308, f64::MAX, f64::MIN_POSITIVE, 5e-324, 1e-310, -4.9e-320, 9007199254740993.0, 0.30000000000000004,
        100.0, 1e6, 999999.9999, f64::INFINITY, f64::NEG_INFINITY,
    ];
    v.extend(reals.into_iter().map(Value::Real));
    for t in ["", "abc", "it's", "a\"b", "h\u{e9}llo", "\u{e44}\u{e17}\u{e22}", "12abc", " 42 ", "3.5e2", "x\ny\tz", "a\\b", "\u{1}\u{1f}", "\u{1f600}x", "-0", "0x1F", "''", "1e999"] {
        v.push(Value::Text(t.into()));
    }
    for b in [&b""[..], b"abc", b"\0", b"A\0BC", "\u{e9}".as_bytes()] {
        v.push(Value::Blob(b.to_vec()));
    }
    v.push(Value::Null);
    v
}

/// Whether `v`, read as a `*` width (sqlite3_value_int64, then C's int), is a small one.
fn small_width(v: &Value) -> bool {
    match v {
        Value::Integer(i) => (*i as i32).unsigned_abs() <= 1000,
        Value::Real(r) => !r.is_nan() && ((*r as i64) as i32).unsigned_abs() <= 1000,
        _ => true,
    }
}

struct Both {
    c: Connection,
    db: Database,
    wrong: Vec<String>,
    count: usize,
}

impl Both {
    fn check(&mut self, args: &[Value]) {
        self.count += 1;
        let marks: Vec<String> = (1..=args.len()).map(|i| format!("?{i}")).collect();
        let sql = format!("SELECT printf({})", marks.join(", "));
        let theirs: Result<Option<String>, String> = (|| {
            let mut st = self.c.prepare_cached(&sql).map_err(|e| e.to_string())?;
            let ps: Vec<SqlValue> = args.iter().map(to_sql).collect();
            st.query_row(rusqlite::params_from_iter(ps), |r| {
                Ok(match r.get_ref(0)? {
                    rusqlite::types::ValueRef::Null => None,
                    rusqlite::types::ValueRef::Text(t) => Some(String::from_utf8_lossy(t).into_owned()),
                    other => Some(format!("{other:?}")),
                })
            })
            .map_err(|e| match e {
                rusqlite::Error::SqliteFailure(_, Some(m)) => m,
                e => e.to_string(),
            })
        })();
        let ours: Result<Option<String>, String> = match self.db.query(&sql, args) {
            Ok(r) => Ok(match &r.rows[0][0] {
                Value::Null => None,
                Value::Text(t) => Some(t.clone()),
                v => Some(format!("{v:?}")),
            }),
            Err(e) => Err(e.to_string()),
        };
        let same = match (&theirs, &ours) {
            (Ok(a), Ok(b)) => a == b,
            (Err(a), Err(b)) => b.contains(a.as_str()),
            _ => false,
        };
        if !same {
            let show = |r: &Result<Option<String>, String>| -> String {
                let s = format!("{r:?}");
                if s.len() > 300 {
                    format!("{}... ({} bytes)", &s[..s.char_indices().nth(300).map_or(s.len(), |(i, _)| i)], s.len())
                } else {
                    s
                }
            };
            self.wrong.push(format!("printf{args:?}\n    SQLite:   {}\n    phai-sql: {}", show(&theirs), show(&ours)));
        }
    }
}

const FIXED: &[&str] = &[
    "%d", "%5d", "%-5d|", "%05d", "%+d", "% d", "%+05d", "%,d", "%,015d", "%.3d", "%10.4d", "%lld", "%ld", "%i", "%u", "%,u", "%x", "%#x",
    "%#010x", "%X", "%#X", "%o", "%#o", "%p", "%#p", "%r", "%5r|", "%-6r|", "%.4r", "%c", "%5c|", "%-5c|", "%.3c", "%-4.2c|", "%6.3c|",
    "%f", "%.0f", "%.1f", "%.2f", "%#.0f", "%!f", "%!.0f", "%+.3f", "% .3f", "%010.2f", "%-10.2f|", "%,f", "%,.2f", "%,.0f", "%.20f", "%.40f",
    "%!.40f", "%#.3f", "%#f", "%e", "%.0e", "%#.0e", "%E", "%.3e", "%!e", "%!.20e", "%.16e", "%!.16e", "%+e", "%012e", "%g", "%.3g",
    "%.0g", "%.1g", "%#g", "%#.3g", "%!g", "%!.15g", "%!.16g", "%!.17g", "%!.18g", "%!.20g", "%.15g", "%.17g", "%.20g", "%G", "%10.4g|",
    "%-10.4g|", "%010g", "%,g", "%,.10g", "%+g", "%s", "%.2s", "%!.2s", "%.0s", "%5s|", "%!5s|", "%-5s|", "%!-8s|", "%q", "%Q", "%w",
    "%#q", "%#Q", "%#w", "%.3q", "%!.3q", "%.2Q", "%8q|", "%!8Q|", "%j", "%J", "%.2j", "%!.2J", "%8J|", "%!8J|", "%-8J|", "%#j", "%z",
    "%.1z", "%n|%d", "%%", "%5%", "%-5%|", "%y", "abc%", "%-", "%5", "%.", "%T", "%S", "a%Tb", "%ll", "%l5d", "%5-d", "%.-3d",
    "[%s|%d|%f]", "%!c", "%!5c|", "%,x",
];

#[test]
fn printf_matches_sqlite() {
    let mut b = Both { c: Connection::open_in_memory().unwrap(), db: Database::in_memory().unwrap(), wrong: Vec::new(), count: 0 };
    let vals = values();
    // printf with nothing, a NULL format, a number or a blob as the format.
    b.check(&[]);
    b.check(&[Value::Null, Value::Integer(1)]);
    b.check(&[Value::Integer(42)]);
    b.check(&[Value::Real(-0.0)]);
    b.check(&[Value::Blob(b"%d-\0%d".to_vec()), Value::Integer(1), Value::Integer(2)]);
    b.check(&[Value::Text("%d %d %s %f|%c|".into())]);
    b.check(&[Value::Text("%1000000000d".into()), Value::Integer(1)]);
    b.check(&[Value::Text("%*d".into()), Value::Integer(i64::from(i32::MAX)), Value::Integer(1)]);
    b.check(&[Value::Text("%.*c".into()), Value::Integer(2_000_000_000), Value::Text("x".into())]);
    b.check(&[Value::Text("%.2000000000d".into()), Value::Integer(1)]);
    for f in FIXED {
        for v in &vals {
            b.check(&[Value::Text((*f).into()), v.clone()]);
        }
    }
    // Widths and precisions from the arguments, negative ones too.
    for f in ["%*d|", "%-*d|", "%.*f", "%*.*f|", "%*.*e|", "%-*.*g|", "%.*s", "%!.*s", "%*s|", "%*c|", "%.*c", "%*.*J|", "%0*d", "%*%|"] {
        for w in [-12, -5, -1, 0, 1, 3, 7, 25] {
            for v in vals.iter().step_by(3) {
                let stars = f.matches('*').count();
                let mut a = vec![Value::Text(f.into())];
                for k in 0..stars {
                    a.push(Value::Integer(if k == 0 { w } else { (w * 3).rem_euclid(17) }));
                }
                a.push(v.clone());
                b.check(&a);
            }
        }
    }
    // Random formats: flags in any order, widths, precisions, `*`, `l`, any conversion, words
    // around them, and as many arguments as they take (or fewer).
    let mut seed: u64 = 0x2545_f491_4f6c_dd1d;
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    let convs = b"diuxXoprcfeEgGsqQwjJzn%fgeds";
    for _ in 0..60_000 {
        let fields = 1 + (next() % 3) as usize;
        let mut f = String::new();
        let mut args = Vec::new();
        for _ in 0..fields {
            if next() % 3 == 0 {
                f.push_str(["x", "--", " ", "é", "ab"][(next() % 5) as usize]);
            }
            f.push('%');
            for _ in 0..(next() % 4) {
                f.push(b"-+ #!0,"[(next() % 7) as usize] as char);
            }
            match next() % 6 {
                0 | 1 => f.push_str(&(1 + next() % 30).to_string()),
                2 => {
                    f.push('*');
                    args.push(Value::Integer((next() % 61) as i64 - 30));
                }
                _ => {}
            }
            match next() % 6 {
                0 | 1 => f.push_str(&format!(".{}", next() % 25)),
                2 => f.push_str(&format!(".{}", next() % 70)),
                3 => {
                    f.push_str(".*");
                    args.push(Value::Integer((next() % 61) as i64 - 20));
                }
                _ => {}
            }
            match next() % 8 {
                0 => f.push('l'),
                1 => f.push_str("ll"),
                _ => {}
            }
            f.push(convs[(next() % convs.len() as u64) as usize] as char);
            if next() % 5 != 0 {
                // A value may end up read as a `*` width (the fields take more arguments, or
                // fewer, than given): only those that make small widths, so that no field runs
                // to megabytes. NaN is bound as NULL by SQLite: not a real to test with.
                let v = loop {
                    let v = match next() % 4 {
                        0 => Value::Real(f64::from_bits(next())),
                        1 => Value::Real(((next() % 2_000_001) as f64 - 1e6) * 10f64.powi((next() % 60) as i32 - 30) / 7.0),
                        _ => vals[(next() % vals.len() as u64) as usize].clone(),
                    };
                    if small_width(&v) {
                        break v;
                    }
                };
                args.push(v);
            }
        }
        if next() % 4 == 0 {
            f.push_str("|end");
        }
        let mut a = vec![Value::Text(f)];
        a.extend(args);
        b.check(&a);
    }
    assert!(b.wrong.is_empty(), "{} of {} differ, the first:\n{}", b.wrong.len(), b.count, b.wrong[..b.wrong.len().min(15)].join("\n"));
}
