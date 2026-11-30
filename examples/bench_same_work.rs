//! The work of docs/bench-mysql/bench.php (100,000 rows: insert, single-row commits, lookups,
//! aggregates, GROUP BY, a full read, UPDATE every row, DELETE half), run in this process on
//! SQLite (rusqlite, bundled 3.54.1) or on phai-sql, each with its defaults (rollback journal),
//! so the three databases can be set side by side: SQLite and phai-sql here, phai-dbserver and
//! MySQL through PHP mysqli (docs/bench-mysql/run.sh).
//!
//! `cargo run --release --example bench_same_work -- sqlite|ours [rows] [--wal]`: one side per
//! process, so each peak memory is its own. Best of 3 rounds, a new file each round. `--wal` puts
//! the file in WAL mode first, as phai-dbserver does with every new database.

use phai_sql::{Database, Value};
use rusqlite::Connection;
use std::time::Instant;

#[cfg(windows)]
fn peak_mb() -> f64 {
    use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
    use windows::Win32::System::Threading::GetCurrentProcess;
    let mut c = PROCESS_MEMORY_COUNTERS { cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32, ..Default::default() };
    unsafe {
        let _ = GetProcessMemoryInfo(GetCurrentProcess(), &mut c, c.cb);
    }
    c.PeakWorkingSetSize as f64 / 1_048_576.0
}

#[cfg(not(windows))]
fn peak_mb() -> f64 {
    0.0
}

const TASKS: [&str; 9] = [
    "insert in one transaction",
    "500 single-row commits",
    "20,000 lookups by id",
    "5,000 lookups by index",
    "count, sum, avg x5",
    "GROUP BY x5",
    "read every row",
    "UPDATE every row",
    "DELETE half",
];

const SCHEMA: &str = "CREATE TABLE items(id INTEGER PRIMARY KEY, name VARCHAR(40), price DOUBLE, day VARCHAR(10)); CREATE INDEX items_name ON items(name);";
const AGG: &str = "SELECT count(*), sum(price), avg(price) FROM items";
const GROUP: &str = "SELECT substr(day, 1, 7), count(*), sum(price) FROM items GROUP BY substr(day, 1, 7)";

fn name(i: i64, rows: i64) -> String {
    format!("item-{}", (i * 7919) % rows)
}
fn price(i: i64) -> f64 {
    (i % 1000) as f64 / 10.0
}
fn day(i: i64) -> String {
    format!("2026-{:02}-{:02}", 1 + i % 12, 1 + i % 28)
}

fn timed(t: &mut Vec<f64>, f: impl FnOnce()) {
    let s = Instant::now();
    f();
    t.push(s.elapsed().as_secs_f64());
}

fn round_sqlite(path: &std::path::Path, rows: i64, wal: bool) -> Vec<f64> {
    let c = Connection::open(path).unwrap();
    if wal {
        c.query_row("PRAGMA journal_mode = WAL", [], |_| Ok(())).unwrap();
    }
    c.execute_batch(SCHEMA).unwrap();
    let mut t = Vec::new();
    timed(&mut t, || {
        c.execute_batch("BEGIN").unwrap();
        let mut st = c.prepare("INSERT INTO items VALUES (?1, ?2, ?3, ?4)").unwrap();
        for i in 1..=rows {
            st.execute(rusqlite::params![i, name(i, rows), price(i), day(i)]).unwrap();
        }
        drop(st);
        c.execute_batch("COMMIT").unwrap();
    });
    timed(&mut t, || {
        let mut st = c.prepare("INSERT INTO items VALUES (?1, ?2, ?3, ?4)").unwrap();
        for i in 1..=500 {
            st.execute(rusqlite::params![rows + i, format!("new-{i}"), 1.5, "2026-11-30"]).unwrap();
        }
    });
    timed(&mut t, || {
        let mut st = c.prepare("SELECT name, price FROM items WHERE id = ?1").unwrap();
        for i in 0..20_000i64 {
            let id = 1 + (i * 37) % rows;
            let _: Vec<(String, f64)> = st.query_map([id], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().map(|r| r.unwrap()).collect();
        }
    });
    timed(&mut t, || {
        let mut st = c.prepare("SELECT id, price FROM items WHERE name = ?1").unwrap();
        for i in 0..5_000i64 {
            let n = format!("item-{}", (i * 101) % rows);
            let _: Vec<(i64, f64)> = st.query_map([n], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().map(|r| r.unwrap()).collect();
        }
    });
    let all = |sql: &str| {
        let mut st = c.prepare(sql).unwrap();
        let n = st.column_count();
        let _: Vec<Vec<rusqlite::types::Value>> = st.query_map([], |r| (0..n).map(|k| r.get(k)).collect()).unwrap().map(|r| r.unwrap()).collect();
    };
    timed(&mut t, || (0..5).for_each(|_| all(AGG)));
    timed(&mut t, || (0..5).for_each(|_| all(GROUP)));
    timed(&mut t, || all("SELECT * FROM items"));
    timed(&mut t, || {
        c.execute("UPDATE items SET price = price * 1.1", []).unwrap();
    });
    timed(&mut t, || {
        c.execute("DELETE FROM items WHERE id % 2 = 0", []).unwrap();
    });
    t
}

fn round_ours(path: &std::path::Path, rows: i64, wal: bool) -> Vec<f64> {
    let db = Database::create(path).unwrap();
    if wal {
        db.execute("PRAGMA journal_mode = WAL", &[]).unwrap();
    }
    db.execute(SCHEMA, &[]).unwrap();
    let mut t = Vec::new();
    let ins = "INSERT INTO items VALUES (?, ?, ?, ?)";
    timed(&mut t, || {
        db.execute("BEGIN", &[]).unwrap();
        for i in 1..=rows {
            db.execute(ins, &[Value::Integer(i), Value::Text(name(i, rows)), Value::Real(price(i)), Value::Text(day(i))]).unwrap();
        }
        db.execute("COMMIT", &[]).unwrap();
    });
    timed(&mut t, || {
        for i in 1..=500 {
            db.execute(ins, &[Value::Integer(rows + i), Value::Text(format!("new-{i}")), Value::Real(1.5), Value::Text("2026-11-30".into())]).unwrap();
        }
    });
    timed(&mut t, || {
        for i in 0..20_000i64 {
            let id = 1 + (i * 37) % rows;
            db.query("SELECT name, price FROM items WHERE id = ?", &[Value::Integer(id)]).unwrap();
        }
    });
    timed(&mut t, || {
        for i in 0..5_000i64 {
            db.query("SELECT id, price FROM items WHERE name = ?", &[Value::Text(format!("item-{}", (i * 101) % rows))]).unwrap();
        }
    });
    timed(&mut t, || (0..5).for_each(|_| drop(db.query(AGG, &[]).unwrap())));
    timed(&mut t, || (0..5).for_each(|_| drop(db.query(GROUP, &[]).unwrap())));
    timed(&mut t, || drop(db.query("SELECT * FROM items", &[]).unwrap()));
    timed(&mut t, || {
        db.execute("UPDATE items SET price = price * 1.1", &[]).unwrap();
    });
    timed(&mut t, || {
        db.execute("DELETE FROM items WHERE id % 2 = 0", &[]).unwrap();
    });
    t
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let side = args.get(1).map(String::as_str).unwrap_or("");
    if side != "sqlite" && side != "ours" {
        eprintln!("usage: bench_same_work sqlite|ours [rows]");
        std::process::exit(2);
    }
    let rows: i64 = args.get(2).and_then(|n| n.parse().ok()).unwrap_or(100_000);
    let wal = args.iter().any(|a| a == "--wal");
    let mut best = vec![f64::MAX; TASKS.len()];
    for round in 0..3 {
        let path = std::env::temp_dir().join(format!("phai-same-work-{side}-{round}.db"));
        for ext in ["", "-journal", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{ext}", path.display()));
        }
        let t = if side == "sqlite" { round_sqlite(&path, rows, wal) } else { round_ours(&path, rows, wal) };
        if side == "ours" {
            // Every file written here must pass SQLite's own check.
            let c = Connection::open(&path).unwrap();
            let ok: String = c.query_row("PRAGMA integrity_check", [], |r| r.get(0)).unwrap();
            assert_eq!(ok, "ok");
        }
        for (b, x) in best.iter_mut().zip(t) {
            *b = b.min(x);
        }
        let _ = std::fs::remove_file(&path);
    }
    let who = if side == "sqlite" { format!("SQLite {}", rusqlite::version()) } else { "phai-sql".to_string() };
    println!("== {who}, in this process, {} mode, {rows} rows, best of 3", if wal { "WAL" } else { "rollback journal" });
    for (k, b) in TASKS.iter().zip(best) {
        println!("{k:<28} {b:>8.3} s");
    }
    println!("peak memory: {:.1} MB", peak_mb());
}
