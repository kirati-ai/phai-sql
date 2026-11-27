//! One query, run many times on both engines in exclusive locking (pages cached): the mean, for
//! comparing CPU cost without I/O. `time_query "<sql>" [runs] [--normal] [--fresh]`
use phai_database::Database;
use rusqlite::Connection;
use std::time::Instant;

fn main() {
    let sql = std::env::args().nth(1).expect("a query");
    let runs: usize = std::env::args().skip(2).find_map(|n| n.parse().ok()).unwrap_or(500);
    let path = std::env::temp_dir().join("phai-bench-1000000.db");
    let db = Database::open(&path).unwrap();
    // --normal: both take and drop their locks every statement, as by default.
    let normal = std::env::args().any(|a| a == "--normal");
    db.set_exclusive_locking(!normal);
    let c = Connection::open(&path).unwrap();
    c.execute_batch(if normal { "PRAGMA cache_size = -8000" } else { "PRAGMA locking_mode = EXCLUSIVE; PRAGMA cache_size = -8000" }).unwrap();
    let mut st = c.prepare(&sql).unwrap();
    for round in 0..3 {
        let t = Instant::now();
        for _ in 0..runs {
            if std::env::args().any(|a| a == "--fresh") {
                let mut st = c.prepare(&sql).unwrap();
                let _ = st.query_map([], |r| r.get_ref(0).map(|_| ())).unwrap().count();
            } else {
                let _ = st.query_map([], |r| r.get_ref(0).map(|_| ())).unwrap().count();
            }
        }
        let s = t.elapsed().as_secs_f64() * 1e6 / runs as f64;
        // --fresh: a new SQL text every run (a comment with the run's number), so neither side
        // can use a kept plan.
        let fresh = std::env::args().any(|a| a == "--fresh");
        let texts: Vec<String> = (0..runs).map(|i| if fresh { format!("{sql} -- {round} {i}") } else { sql.clone() }).collect();
        let t = Instant::now();
        for q in &texts {
            db.query(q, &[]).unwrap();
        }
        let p = t.elapsed().as_secs_f64() * 1e6 / runs as f64;
        println!("round {round}: SQLite {s:.1} us, phai-database {p:.1} us, {:.2}x", p / s);
    }
}
