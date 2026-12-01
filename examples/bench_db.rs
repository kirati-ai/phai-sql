//! How fast phai-sql reads compared with SQLite on the same file:
//! `cargo run --release --example bench_db -- [rows, default 1000000] [--exclusive] [--mem]`
//! (`--exclusive`: both keep their locks between statements.)
//! The table: id INTEGER PRIMARY KEY, a Thai name (indexed), a price, a date.

use phai_sql::{Database, Value};
use rusqlite::{params, Connection};
use std::time::Instant;

fn time<T>(f: impl FnOnce() -> T) -> (T, f64) {
    let t = Instant::now();
    let r = f();
    (r, t.elapsed().as_secs_f64() * 1000.0)
}

/// The process's peak working set, in MB.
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

fn main() {
    let rows: i64 = std::env::args().skip(1).find_map(|n| n.parse().ok()).unwrap_or(1_000_000);
    if std::env::args().any(|a| a == "--mem") {
        // phai-sql alone, so the peak is its own: the heaviest reads, streamed.
        let path = std::env::temp_dir().join(format!("phai-bench-{rows}.db"));
        let db = Database::open(&path).expect("run without --mem first to make the file");
        println!("{rows} rows, phai-sql only; peak working set after each:");
        for (what, sql) in [
            ("open", "SELECT 1"),
            ("count(*)", "SELECT count(*) FROM items"),
            ("sum and avg over all", "SELECT sum(price), avg(price) FROM items"),
            ("group by month", "SELECT substr(day, 1, 7), count(*), sum(price) FROM items GROUP BY 1"),
            ("sort without an index, top 10", "SELECT id, price FROM items ORDER BY price DESC, id LIMIT 10"),
            ("sort ALL rows without an index (streamed)", "SELECT id, name, price FROM items ORDER BY price, id"),
        ] {
            let t = Instant::now();
            let mut n = 0u64;
            db.query_each(sql, &[], &mut |_| {
                n += 1;
                true
            })
            .unwrap();
            println!("{what:<44} {n:>10} rows {:>9.0} ms   peak {:>7.1} MB", t.elapsed().as_secs_f64() * 1000.0, peak_mb());
        }
        return;
    }
    let path = std::env::temp_dir().join(format!("phai-bench-{rows}.db"));
    if !path.exists() {
        println!("making {rows} rows in {} ...", path.display());
        let c = Connection::open(&path).unwrap();
        c.execute_batch("PRAGMA journal_mode = OFF; PRAGMA synchronous = OFF; CREATE TABLE items(id INTEGER PRIMARY KEY, name TEXT, price REAL, day TEXT);").unwrap();
        c.execute_batch("BEGIN").unwrap();
        {
            let mut st = c.prepare("INSERT INTO items VALUES (?1, ?2, ?3, ?4)").unwrap();
            let words = ["ข้าว", "น้ำ", "ปลา", "ผัก", "ไก่", "หมู", "ไข่", "นม"];
            for i in 1..=rows {
                let name = format!("{}{}", words[(i % 8) as usize], (i * 7919) % 100_000);
                st.execute(params![i, name, ((i * 37) % 10_000) as f64 / 4.0, format!("2026-{:02}-{:02}", i % 12 + 1, i % 28 + 1)]).unwrap();
            }
        }
        c.execute_batch("COMMIT; CREATE INDEX items_name ON items(name);").unwrap();
    }
    let c = Connection::open(&path).unwrap();
    // The same page cache on both sides: phai-sql's 2,000 pages of 4 KB (8,000 KiB); SQLite's own
    // default is 2,000 KiB.
    c.execute_batch("PRAGMA cache_size = -8000").unwrap();
    println!("both with an 8,000 KiB page cache");
    let db = Database::open(&path).unwrap();
    // --exclusive: both keep their locks between statements (locking_mode = EXCLUSIVE), as a
    // program that has the file to itself may.
    if std::env::args().any(|a| a == "--exclusive") {
        c.execute_batch("PRAGMA locking_mode = EXCLUSIVE").unwrap();
        db.set_exclusive_locking(true);
        println!("both in exclusive locking mode");
    }
    let mid = rows / 2;
    let probes: Vec<(&str, String)> = vec![
        ("look up by id", format!("SELECT * FROM items WHERE id = {mid}")),
        ("look up by indexed name", "SELECT id FROM items WHERE name = 'ปลา42'".into()),
        ("names in a range (index range)", "SELECT count(*) FROM items WHERE name >= 'ปลา1' AND name < 'ปลา2'".into()),
        ("first screen of 50", "SELECT * FROM items LIMIT 50".into()),
        ("jump to the middle (id range)", format!("SELECT * FROM items WHERE id > {mid} LIMIT 50")),
        ("count(*)", "SELECT count(*) FROM items".into()),
        ("sum and avg over all", "SELECT sum(price), avg(price) FROM items".into()),
        ("filter without an index", "SELECT count(*) FROM items WHERE price > 2000 AND day LIKE '2026-03%'".into()),
        ("group by month", "SELECT substr(day, 1, 7), count(*), sum(price) FROM items GROUP BY 1".into()),
        ("sort without an index, top 10", "SELECT id, price FROM items ORDER BY price DESC, id LIMIT 10".into()),
    ];
    println!("{rows} rows. Times in ms (SQLite first, then phai-sql), each the best of 3:\n");
    println!("{:<34} {:>10} {:>14} {:>7}", "query", "SQLite", "phai-sql", "ratio");
    for (what, sql) in probes {
        let mut best_s = f64::MAX;
        let mut best_p = f64::MAX;
        let mut theirs = Vec::new();
        let mut ours = Vec::new();
        for _ in 0..3 {
            let (r, ms) = time(|| {
                let mut st = c.prepare(&sql).unwrap();
                let n = st.column_count();
                st.query_map([], |r| Ok((0..n).map(|i| format!("{:?}", r.get_ref(i).unwrap())).collect::<Vec<_>>())).unwrap().count()
            });
            theirs.push(r);
            best_s = best_s.min(ms);
            let (r, ms) = time(|| db.query(&sql, &[]).unwrap().rows.len());
            ours.push(r);
            best_p = best_p.min(ms);
        }
        assert_eq!(theirs[0], ours[0], "{what}: different row counts");
        println!("{what:<34} {best_s:>10.2} {best_p:>14.2} {:>6.1}x", best_p / best_s.max(0.001));
    }
    let _ = Value::Null;
}
