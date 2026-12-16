//! Statements nested deeply (review step 3, 2026-11-30: 50,000 parentheses overflowed the stack and
//! took a whole server down). SQLite's parser takes any number of parentheses and refuses an
//! expression tree taller than 1000. Here: on a thread with a large stack (as the server gives its
//! sessions) the same answers as SQLite up to that limit and its error past it; on a small stack a
//! clear refusal, never an overflow.

mod common;
use common::Pair;

fn parens(n: usize) -> String {
    format!("SELECT {}1{}", "(".repeat(n), ")".repeat(n))
}
fn plus(n: usize) -> String {
    format!("SELECT 1{}", "+1".repeat(n))
}
fn tilde(n: usize) -> String {
    format!("SELECT {}1", "~".repeat(n))
}
fn abs(n: usize) -> String {
    format!("SELECT {}1{}", "abs(".repeat(n), ")".repeat(n))
}

#[test]
fn as_deep_as_sqlite_on_a_large_stack() {
    std::thread::Builder::new()
        .stack_size(phai_sql::server::SESSION_STACK)
        .spawn(|| {
            let p = Pair::new("deep-large");
            for q in [parens(470), plus(999), plus(1001), tilde(999), tilde(1000), abs(470), abs(1000)] {
                let a = p.c.query_row(&q, [], |r| r.get::<_, rusqlite::types::Value>(0)).map_err(|e| e.to_string());
                let b = p.db.query(&q, &[]).map(|r| r.rows[0][0].clone()).map_err(|e| e.to_string());
                match (&a, &b) {
                    (Ok(x), Ok(y)) => assert_eq!(format!("{x:?}").to_lowercase().replace("integer", "integer"), format!("{y:?}").to_lowercase(), "{}", &q[..40.min(q.len())]),
                    (Err(x), Err(y)) => assert!(y.contains(x.as_str()), "{}...: SQLite {x}, phai-sql {y}", &q[..30]),
                    _ => panic!("{}... ({} bytes): SQLite {a:?}, phai-sql {b:?}", &q[..30], q.len()),
                }
            }
            // Deeper than SQLite 3.54.1's parser goes ("Recursion limit"): refused here too; and
            // between 480 levels and SQLite's limit refused here, clearly (never a wrong answer).
            let case = |n: usize| format!("SELECT {}1{}", "CASE WHEN 1 THEN ".repeat(n), " END".repeat(n));
            for q in [parens(5000), case(500)] {
                assert!(p.c.query_row(&q, [], |_| Ok(())).is_err());
                assert!(p.db.query(&q, &[]).is_err());
            }
            let e = p.db.query(&parens(1000), &[]).unwrap_err().to_string();
            assert!(e.contains("480 levels"), "{e}");
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn refused_not_overflowed_on_a_small_stack() {
    std::thread::Builder::new()
        .stack_size(1 << 20)
        .spawn(|| {
            let db = phai_sql::Database::in_memory().unwrap();
            for q in [parens(50_000), plus(5000), tilde(5000), abs(5000), format!("SELECT {}1{}", "(SELECT ".repeat(2000), ")".repeat(2000))] {
                let e = db.query(&q, &[]).err().map(|e| e.to_string()).unwrap_or_default();
                assert!(e.contains("too deeply") || e.contains("levels deep") || e.contains("too large") || e.contains("nests too deeply"), "{}...: {e}", &q[..30]);
            }
            // Something a program writes still runs.
            assert_eq!(db.query(&parens(20), &[]).unwrap().rows[0][0], phai_sql::Value::Integer(1));
            assert_eq!(db.query(&plus(200), &[]).unwrap().rows[0][0], phai_sql::Value::Integer(201));
        })
        .unwrap()
        .join()
        .unwrap();
}

/// Every depth on a small stack - 1 MiB, a Windows program's main thread - gives an answer or a
/// clear refusal, never an overflow (which would end the whole program): the walks over a tree
/// that don't check the stack themselves rely on the height limit the stack allows, so the
/// depths around that limit are tried too, for every shape of tree. Debug builds matter most:
/// their frames are several times a release build's.
#[test]
fn every_depth_answers_or_refuses_on_a_small_stack() {
    std::thread::Builder::new()
        .stack_size(1 << 20)
        .spawn(|| {
            let db = phai_sql::Database::in_memory().unwrap();
            db.execute("CREATE TABLE t (x, y)", &[]).unwrap();
            db.execute("INSERT INTO t VALUES (1, 2)", &[]).unwrap();
            let shapes: [(&str, fn(usize) -> String); 12] = [
                ("parentheses", parens),
                ("a + 1 + ...", plus),
                ("~ ~ ...", tilde),
                ("abs(abs(...))", abs),
                ("NOT NOT ...", |n| format!("SELECT {}1", "NOT ".repeat(n))),
                ("- - ...", |n| format!("SELECT {}1", "- ".repeat(n))),
                ("'a' || 'a' || ...", |n| format!("SELECT 'a'{}", " || 'a'".repeat(n))),
                ("CASE in CASE", |n| format!("SELECT {}1{}", "CASE WHEN 1 THEN ".repeat(n), " END".repeat(n))),
                ("x = 0 OR x = 1 OR ...", |n| format!("SELECT * FROM t WHERE x = 0{}", " OR x = 1".repeat(n))),
                ("GROUP BY x + 1 + ...", |n| format!("SELECT count(*) FROM t GROUP BY x{} ORDER BY 1", " + 1".repeat(n))),
                ("subqueries", |n| format!("SELECT {}1{}", "(SELECT ".repeat(n), ")".repeat(n))),
                ("x IN (x IN (...))", |n| format!("SELECT {}1{} FROM t", "x IN (".repeat(n), ")".repeat(n))),
            ];
            for (name, make) in shapes {
                let mut answered = 0;
                for n in [1, 2, 5, 10, 20, 30, 50, 75, 100, 150, 200, 250, 300, 350, 400, 500, 700, 1000] {
                    match db.query(&make(n), &[]) {
                        Ok(_) => answered = n,
                        Err(e) => {
                            let e = e.to_string();
                            assert!(e.contains("too deeply") || e.contains("levels deep") || e.contains("too large") || e.contains("Recursion limit"), "{name}, {n} levels: {e}");
                        }
                    }
                }
                eprintln!("{name}: up to {answered} levels answered");
                // What programs write still runs (a few levels of every shape).
                assert!(answered >= 5, "{name}: only {answered} levels answered");
            }
        })
        .unwrap()
        .join()
        .unwrap();
}
