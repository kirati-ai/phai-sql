//! How fast phai-sql writes compared with SQLite:
//! `cargo run --release --example bench_write -- [rows, default 100000] [--wal]`
//! (`--wal`: both files in WAL mode.)
//! `--only sqlite` / `--only ours`: one side alone, in this process, with its peak memory (so
//! each side's peak is its own). SQLite's page cache is set to phai-sql's (2,000 pages of 4 KB,
//! 8,000 KiB; SQLite's own default is 2,000 KiB); `--sqlite-cache-mb N` sets it to N MB instead.
//! `--temp-mb N`: phai-sql's temp_memory (rows an UPDATE / DELETE / sort holds before spilling to a
//! temporary file) set to N MB instead of its default 64 MB.
//! `PHAI_BIG_ALLOC_KB=N` (with `--only ours`): every allocation of N KB or more is printed with
//! its backtrace, to find where memory goes (build with `CARGO_PROFILE_RELEASE_DEBUG=1` for names).
//! One transaction inserting the rows into a table with an index, then an UPDATE and a DELETE of a
//! tenth of them each, each in its own transaction.

use phai_sql::{Database, Value};
use rusqlite::Connection;
use std::time::Instant;

/// Counts the bytes Rust code holds (phai-sql's, not the bundled SQLite's C allocations), so a
/// peak can be told apart from what the process keeps but no longer uses.
struct Counting;
static LIVE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
static PEAK: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
unsafe impl std::alloc::GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: std::alloc::Layout) -> *mut u8 {
        let p = std::alloc::System.alloc(l);
        if !p.is_null() {
            let now = LIVE.fetch_add(l.size(), std::sync::atomic::Ordering::Relaxed) + l.size();
            PEAK.fetch_max(now, std::sync::atomic::Ordering::Relaxed);
            let big = BIG.load(std::sync::atomic::Ordering::Relaxed);
            if big > 0 && l.size() >= big {
                IN_TRACE.with(|t| {
                    if !t.get() {
                        t.set(true);
                        eprintln!("TRACE big alloc {} KB, live {} KB\n{}", l.size() >> 10, now >> 10, std::backtrace::Backtrace::force_capture());
                        t.set(false);
                    }
                });
            }
        }
        p
    }
    unsafe fn dealloc(&self, p: *mut u8, l: std::alloc::Layout) {
        LIVE.fetch_sub(l.size(), std::sync::atomic::Ordering::Relaxed);
        std::alloc::System.dealloc(p, l)
    }
}
#[global_allocator]
static ALLOC: Counting = Counting;
static BIG: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
thread_local! { static IN_TRACE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) }; }

/// The most bytes held at once since the last call, in MB, and the count restarted from now.
fn heap_peak_mb() -> f64 {
    let live = LIVE.load(std::sync::atomic::Ordering::Relaxed);
    PEAK.swap(live, std::sync::atomic::Ordering::Relaxed) as f64 / 1_048_576.0
}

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
    let args: Vec<String> = std::env::args().collect();
    let only = args.iter().position(|a| a == "--only").and_then(|i| args.get(i + 1)).cloned();
    let cache_mb: Option<i64> = args.iter().position(|a| a == "--sqlite-cache-mb").and_then(|i| args.get(i + 1)).and_then(|n| n.parse().ok());
    let temp_mb: Option<usize> = args.iter().position(|a| a == "--temp-mb").and_then(|i| args.get(i + 1)).and_then(|n| n.parse().ok());
    let rows: i64 = args.iter().skip(1).take_while(|a| !a.starts_with("--")).find_map(|n| n.parse().ok()).unwrap_or(100_000);
    let wal = std::env::args().any(|a| a == "--wal");
    let mode = if wal { "WAL" } else { "DELETE" };
    let dir = std::env::temp_dir();
    let (a, b) = (dir.join("phai-bw-sqlite.db"), dir.join("phai-bw-ours.db"));
    for p in [&a, &b] {
        let _ = std::fs::remove_file(p);
    }
    let words = ["ข้าว", "น้ำ", "ปลา", "ผัก", "ไก่", "หมู", "ไข่", "นม"];
    let name = |i: i64| format!("{}{}", words[(i % 8) as usize], (i * 7919) % 100_000);
    let schema = "CREATE TABLE items(id INTEGER PRIMARY KEY, name TEXT, price REAL); CREATE INDEX items_name ON items(name);";

    let (mut s_insert, mut s_update, mut s_delete, mut p_insert, mut p_update, mut p_delete) = (0.0, 0.0, 0.0, 0.0, 0.0, 0.0);
    if only.as_deref() != Some("ours") {
    let c = Connection::open(&a).unwrap();
    c.execute_batch(&format!("PRAGMA cache_size = -{}", cache_mb.map_or(8000, |mb| mb * 1024))).unwrap();
    c.execute_batch(&format!("PRAGMA journal_mode = {mode}; {schema}")).unwrap();
    let t = Instant::now();
    c.execute_batch("BEGIN").unwrap();
    {
        let mut st = c.prepare("INSERT INTO items(name, price) VALUES (?1, ?2)").unwrap();
        for i in 0..rows {
            st.execute(rusqlite::params![name(i), i as f64 / 4.0]).unwrap();
        }
    }
    c.execute_batch("COMMIT").unwrap();
    s_insert = t.elapsed().as_secs_f64() * 1000.0;
    let t = Instant::now();
    c.execute_batch("UPDATE items SET price = price * 2, name = name || 'x' WHERE id % 10 = 0").unwrap();
    s_update = t.elapsed().as_secs_f64() * 1000.0;
    let t = Instant::now();
    c.execute_batch("DELETE FROM items WHERE id % 10 = 1").unwrap();
    s_delete = t.elapsed().as_secs_f64() * 1000.0;
    drop(c);
    }
    if only.as_deref() != Some("sqlite") {
    let db = Database::create(&b).unwrap();
    if let Some(mb) = temp_mb {
        db.set_temp_memory(mb << 20);
    }
    db.execute(&format!("PRAGMA journal_mode = {mode}"), &[]).unwrap();
    db.execute(schema, &[]).unwrap();
    if let Some(kb) = std::env::var("PHAI_BIG_ALLOC_KB").ok().and_then(|v| v.parse::<usize>().ok()) {
        BIG.store(kb << 10, std::sync::atomic::Ordering::Relaxed);
    }
    let t = Instant::now();
    db.execute("BEGIN", &[]).unwrap();
    for i in 0..rows {
        db.execute("INSERT INTO items(name, price) VALUES (?, ?)", &[Value::Text(name(i)), Value::Real(i as f64 / 4.0)]).unwrap();
    }
    db.execute("COMMIT", &[]).unwrap();
    p_insert = t.elapsed().as_secs_f64() * 1000.0;
    if only.is_some() {
        println!("peak memory after the insert: {:.0} MB (Rust heap at most {:.1} MB during it, {:.1} MB held after)", peak_mb(), heap_peak_mb(), LIVE.load(std::sync::atomic::Ordering::Relaxed) as f64 / 1_048_576.0);
    }
    let t = Instant::now();
    db.execute("UPDATE items SET price = price * 2, name = name || 'x' WHERE id % 10 = 0", &[]).unwrap();
    p_update = t.elapsed().as_secs_f64() * 1000.0;
    if only.is_some() {
        println!("peak memory after the update: {:.0} MB (Rust heap at most {:.1} MB during it, {:.1} MB held after)", peak_mb(), heap_peak_mb(), LIVE.load(std::sync::atomic::Ordering::Relaxed) as f64 / 1_048_576.0);
    }
    let t = Instant::now();
    db.execute("DELETE FROM items WHERE id % 10 = 1", &[]).unwrap();
    p_delete = t.elapsed().as_secs_f64() * 1000.0;
    if only.is_some() {
        println!("peak memory after the delete: {:.0} MB (Rust heap at most {:.1} MB during it, {:.1} MB held after)", peak_mb(), heap_peak_mb(), LIVE.load(std::sync::atomic::Ordering::Relaxed) as f64 / 1_048_576.0);
    }
    drop(db);
    }
    if let Some(side) = &only {
        let (i, u, d) = if side == "sqlite" { (s_insert, s_update, s_delete) } else { (p_insert, p_update, p_delete) };
        let cache = if side == "sqlite" { cache_mb.map_or("8,000 KiB cache, as ours".to_string(), |m| format!("{m} MB cache")) } else { format!("8,000 KiB cache, temp_memory {} MB", temp_mb.unwrap_or(phai_sql::DEFAULT_TEMP_MEMORY >> 20)) };
        println!("{rows} rows, {mode} mode, {side} alone ({cache}), SQLite {}: insert {i:.0} ms, update a tenth {u:.0} ms, delete a tenth {d:.0} ms, peak memory {:.0} MB", rusqlite::version(), peak_mb());
        return;
    }
    println!("{rows} rows, {mode} mode, ms (SQLite, phai-sql):");
    for (what, s, p) in [("insert all, one transaction", s_insert, p_insert), ("update a tenth", s_update, p_update), ("delete a tenth", s_delete, p_delete)] {
        println!("{what:<30} {s:>10.0} {p:>12.0} {:>7.1}x", p / s.max(0.001));
    }
    let c = Connection::open(&b).unwrap();
    let ok: String = c.query_row("PRAGMA integrity_check", [], |r| r.get(0)).unwrap();
    let n: i64 = c.query_row("SELECT count(*) FROM items", [], |r| r.get(0)).unwrap();
    println!("phai-sql's file: integrity_check {ok}, {n} rows");
    let size = |p: &std::path::Path| std::fs::metadata(p).map(|m| m.len()).unwrap_or(0) as f64 / 1_048_576.0;
    println!("file sizes: SQLite {:.1} MB, phai-sql {:.1} MB", size(&a), size(&b));
}
