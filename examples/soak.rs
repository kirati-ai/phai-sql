//! The blueprint's stage 4 "done when": SQLite and phai-database on the same files for a long
//! time, in both directions, with random work - in rollback mode and in WAL mode at once.
//! `cargo run --release --example soak -- [minutes, default 60]`
//!
//! Per file: a SQLite writer and a phai-database writer, each running random transactions
//! (inserts of pairs, moves between rows, deletes that put the sum back, rollbacks now and then,
//! big rows that need overflow pages), and a reader of each kind checking after every read that
//! the sum is 0 and the index on x counts the same rows as the table. In WAL mode both writers
//! checkpoint too, in every mode. Any wrong answer stops the run; at the end SQLite's
//! integrity_check must say ok.

use phai_database::{CheckpointMode, Database, Error, Value};
use rusqlite::Connection;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n.max(1)
    }
}

#[derive(Default)]
struct Stats {
    commits: AtomicU64,
    rollbacks: AtomicU64,
    busy: AtomicU64,
    reads: AtomicU64,
    checkpoints: AtomicU64,
}

/// One random transaction, as SQL text, and whether it ends in ROLLBACK.
fn transaction(rng: &mut Rng, max_id: u64, who: &str) -> (String, bool) {
    let mut sql = String::from("BEGIN;");
    for _ in 0..1 + rng.below(4) {
        let p = rng.below(max_id + 1);
        match rng.below(100) {
            0..=34 => {
                let r = 1 + rng.below(1_000_000) as i64;
                let len = if rng.below(50) == 0 { 1500 + rng.below(1500) } else { rng.below(30) } as usize;
                let text = format!("{who}{}", "ก".repeat(len));
                sql += &format!("INSERT INTO t(x, who) VALUES ({r}, '{text}'), ({}, '{text}');", -r);
            }
            35..=69 => {
                let d = 1 + rng.below(1000);
                let q = rng.below(max_id + 1);
                let row = |at: u64| format!("coalesce((SELECT min(id) FROM t WHERE id >= {at}), (SELECT min(id) FROM t))");
                sql += &format!("UPDATE t SET x = x + {d} WHERE id = {};UPDATE t SET x = x - {d} WHERE id = {};", row(p), row(q));
            }
            _ => {
                sql += &format!("DELETE FROM t WHERE id IN (SELECT id FROM t WHERE id >= {p} ORDER BY id LIMIT 3);INSERT INTO t(x, who) SELECT -total(x), 'fix' FROM t;");
            }
        }
    }
    let rollback = rng.below(20) == 0;
    sql += if rollback { "ROLLBACK;" } else { "COMMIT;" };
    (sql, rollback)
}

const CHECK: &str = "SELECT count(*), total(x), (SELECT count(*) FROM t WHERE x BETWEEN -1000000000000 AND 1000000000000) FROM t";

/// Switches for narrowing a failure down: SOAK_MODES=wal|rollback, SOAK_PHAI_WRITER=0,
/// SOAK_SQLITE_WRITER=0, SOAK_CKPT=0 (no checkpoints but the automatic ones), SOAK_AUTO=0 (none
/// automatic either).
fn every() -> u64 {
    std::env::var("SOAK_CKPT_EVERY").ok().and_then(|v| v.parse().ok()).unwrap_or(200)
}

fn flag(name: &str) -> bool {
    std::env::var(name).map_or(true, |v| v != "0")
}

fn phai_writer(path: PathBuf, wal: bool, stop: Arc<AtomicBool>, st: Arc<Stats>, seed: u64) {
    let db = Database::open_writable(&path).unwrap();
    db.set_busy_timeout(10_000);
    let mut rng = Rng(seed);
    db.set_wal_autocheckpoint(if flag("SOAK_AUTO") { 50 + rng.below(500) as u32 } else { 0 });
    let mut max_id = 0u64;
    let mut n = 0u64;
    while !stop.load(Ordering::Relaxed) {
        if n % 100 == 0 {
            if let Ok(r) = db.query("SELECT coalesce(max(id), 0) FROM t", &[]) {
                if let Value::Integer(m) = r.rows[0][0] {
                    max_id = m as u64;
                }
            }
        }
        n += 1;
        let (sql, rollback) = transaction(&mut rng, max_id, "phai");
        loop {
            match db.execute(&sql, &[]) {
                Ok(_) => break,
                Err(Error::Busy(_)) => {
                    let _ = db.execute("ROLLBACK", &[]);
                    st.busy.fetch_add(1, Ordering::Relaxed);
                }
                Err(e) => panic!("phai-database writer ({}): {e}\n{sql}", if wal { "WAL" } else { "rollback" }),
            }
        }
        if rollback { &st.rollbacks } else { &st.commits }.fetch_add(1, Ordering::Relaxed);
        if wal && flag("SOAK_CKPT") && rng.below(every()) == 0 {
            let mode = [CheckpointMode::Passive, CheckpointMode::Full, CheckpointMode::Restart, CheckpointMode::Truncate][rng.below(4) as usize];
            db.set_busy_timeout(50);
            db.checkpoint_with(mode).unwrap_or_else(|e| panic!("phai-database checkpoint {mode:?}: {e}"));
            db.set_busy_timeout(10_000);
            st.checkpoints.fetch_add(1, Ordering::Relaxed);
        }
    }
}

fn is_busy(e: &rusqlite::Error) -> bool {
    matches!(e, rusqlite::Error::SqliteFailure(f, _) if f.code == rusqlite::ErrorCode::DatabaseBusy)
}

fn sqlite_writer(path: PathBuf, wal: bool, stop: Arc<AtomicBool>, st: Arc<Stats>, seed: u64) {
    let c = Connection::open(&path).unwrap();
    c.busy_timeout(Duration::from_secs(10)).unwrap();
    let mut rng = Rng(seed);
    c.execute_batch(&format!("PRAGMA wal_autocheckpoint = {}", if flag("SOAK_AUTO") { 50 + rng.below(500) } else { 0 })).unwrap();
    let mut max_id = 0u64;
    let mut n = 0u64;
    while !stop.load(Ordering::Relaxed) {
        if n % 100 == 0 {
            if let Ok(m) = c.query_row("SELECT coalesce(max(id), 0) FROM t", [], |r| r.get::<_, i64>(0)) {
                max_id = m as u64;
            }
        }
        n += 1;
        let (sql, rollback) = transaction(&mut rng, max_id, "sqlite");
        loop {
            match c.execute_batch(&sql) {
                Ok(()) => break,
                Err(e) if is_busy(&e) => {
                    let _ = c.execute_batch("ROLLBACK");
                    st.busy.fetch_add(1, Ordering::Relaxed);
                }
                Err(e) => panic!("SQLite writer ({}): {e}\n{sql}", if wal { "WAL" } else { "rollback" }),
            }
        }
        if rollback { &st.rollbacks } else { &st.commits }.fetch_add(1, Ordering::Relaxed);
        if wal && flag("SOAK_CKPT") && rng.below(every()) == 0 {
            let mode = ["PASSIVE", "FULL", "RESTART", "TRUNCATE"][rng.below(4) as usize];
            c.busy_timeout(Duration::from_millis(50)).unwrap();
            let _ = c.query_row(&format!("PRAGMA wal_checkpoint({mode})"), [], |r| r.get::<_, i64>(0));
            c.busy_timeout(Duration::from_secs(10)).unwrap();
            st.checkpoints.fetch_add(1, Ordering::Relaxed);
        }
    }
}

fn phai_reader(path: PathBuf, wal: bool, stop: Arc<AtomicBool>, st: Arc<Stats>) {
    let path = &path;
    let db = Database::open(path).unwrap();
    db.set_busy_timeout(10_000);
    while !stop.load(Ordering::Relaxed) {
        let r = db.query(CHECK, &[]).unwrap_or_else(|e| panic!("phai-database reader ({}): {e}", if wal { "WAL" } else { "rollback" }));
        let row = &r.rows[0];
        let (Value::Integer(n), Value::Real(sum), Value::Integer(by_index)) = (&row[0], &row[1], &row[2]) else { panic!("{row:?}") };
        if !(*sum == 0.0 && n == by_index) {
            // Is the file wrong, or only this reader's view of it? Ask fresh connections now.
            let fresh_sqlite: Option<(i64, f64)> = Connection::open(&path).ok().and_then(|c| c.query_row("SELECT count(*), total(x) FROM t", [], |r| Ok((r.get(0)?, r.get(1)?))).ok());
            let fresh_phai = Database::open(&path).ok().and_then(|d| d.query("SELECT count(*), total(x) FROM t", &[]).ok()).map(|r| r.rows);
            let again = db.query(CHECK, &[]).map(|r| r.rows);
            panic!(
                "phai-database read a bad state ({}): {row:?}; the same reader again: {again:?}; a fresh SQLite: {fresh_sqlite:?}; a fresh phai-database: {fresh_phai:?}",
                if wal { "WAL" } else { "rollback" }
            );
        }
        st.reads.fetch_add(1, Ordering::Relaxed);
    }
}

fn sqlite_reader(path: PathBuf, wal: bool, stop: Arc<AtomicBool>, st: Arc<Stats>) {
    let c = Connection::open(&path).unwrap();
    c.busy_timeout(Duration::from_secs(10)).unwrap();
    let mut k = 0u64;
    while !stop.load(Ordering::Relaxed) {
        let (n, sum, by_index): (i64, f64, i64) = c.query_row(CHECK, [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).unwrap();
        assert!(sum == 0.0 && n == by_index, "SQLite read a bad state ({}): {n} rows, sum {sum}, {by_index} by the index", if wal { "WAL" } else { "rollback" });
        k += 1;
        if k % 50 == 0 {
            let ok: String = c.query_row("PRAGMA quick_check", [], |r| r.get(0)).unwrap();
            assert_eq!(ok, "ok", "SQLite's quick_check ({})", if wal { "WAL" } else { "rollback" });
        }
        st.reads.fetch_add(1, Ordering::Relaxed);
    }
}

fn integrity(p: &Path) -> (String, i64, f64) {
    let c = Connection::open(p).unwrap();
    let ok: String = c.query_row("PRAGMA integrity_check", [], |r| r.get(0)).unwrap();
    let (n, sum): (i64, f64) = c.query_row("SELECT count(*), total(x) FROM t", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
    (ok, n, sum)
}

fn main() {
    let minutes: f64 = std::env::args().nth(1).and_then(|m| m.parse().ok()).unwrap_or(60.0);
    let dir = std::env::var("SOAK_DIR").map(PathBuf::from).unwrap_or_else(|_| std::env::temp_dir().join("phai-soak"));
    std::fs::create_dir_all(&dir).unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let mut threads = Vec::new();
    let mut runs = Vec::new();
    let modes = std::env::var("SOAK_MODES").unwrap_or_default();
    for (k, wal) in [false, true].into_iter().enumerate() {
        if (modes == "wal" && !wal) || (modes == "rollback" && wal) {
            continue;
        }
        let p = dir.join(if wal { "wal.db" } else { "rollback.db" });
        for ext in ["", "-wal", "-shm", "-journal"] {
            let _ = std::fs::remove_file(format!("{}{ext}", p.display()));
        }
        let c = Connection::open(&p).unwrap();
        c.execute_batch(&format!(
            "PRAGMA page_size = 1024; PRAGMA journal_mode = {}; CREATE TABLE t(id INTEGER PRIMARY KEY, x INTEGER, who TEXT); CREATE INDEX t_x ON t(x);",
            if wal { "WAL" } else { "DELETE" }
        ))
        .unwrap();
        drop(c);
        let w = [Arc::new(Stats::default()), Arc::new(Stats::default())];
        let r = [Arc::new(Stats::default()), Arc::new(Stats::default())];
        let seed = 0x9e37_79b9_7f4a_7c15u64.wrapping_mul(k as u64 + 1) | 1;
        if flag("SOAK_PHAI_WRITER") {
            let s = stop.clone();
            let (pp, ws) = (p.clone(), w[0].clone());
            threads.push(std::thread::spawn(move || phai_writer(pp, wal, s, ws, seed)));
        }
        if flag("SOAK_SQLITE_WRITER") {
            let s = stop.clone();
            let (pp, ws) = (p.clone(), w[1].clone());
            threads.push(std::thread::spawn(move || sqlite_writer(pp, wal, s, ws, seed.rotate_left(17) | 1)));
        }
        let s = stop.clone();
        let (pp, rs) = (p.clone(), r[0].clone());
        threads.push(std::thread::spawn(move || phai_reader(pp, wal, s, rs)));
        let s = stop.clone();
        let (pp, rs) = (p.clone(), r[1].clone());
        threads.push(std::thread::spawn(move || sqlite_reader(pp, wal, s, rs)));
        runs.push((p, wal, w, r));
    }
    let start = Instant::now();
    let end = Duration::from_secs_f64(minutes * 60.0);
    while start.elapsed() < end {
        std::thread::sleep(Duration::from_secs(1).min(end.saturating_sub(start.elapsed())).max(Duration::from_millis(1)));
        if threads.iter().any(|t| t.is_finished()) {
            break;
        }
        let secs = start.elapsed().as_secs();
        if secs > 0 && secs % 60 == 0 || start.elapsed() >= end {
            for (_, wal, w, r) in &runs {
                let g = |a: &AtomicU64| a.load(Ordering::Relaxed);
                println!(
                    "{:>4} min {:<8} phai writer {} commits {} rollbacks {} busy {} checkpoints | SQLite writer {} commits {} busy | reads phai {} SQLite {}",
                    secs / 60,
                    if *wal { "WAL" } else { "rollback" },
                    g(&w[0].commits), g(&w[0].rollbacks), g(&w[0].busy), g(&w[0].checkpoints),
                    g(&w[1].commits), g(&w[1].busy),
                    g(&r[0].reads), g(&r[1].reads)
                );
            }
            std::thread::sleep(Duration::from_millis(1000));
        }
    }
    stop.store(true, Ordering::Relaxed);
    let mut failed = false;
    for t in threads {
        if t.join().is_err() {
            failed = true;
        }
    }
    if failed {
        println!("SOAK FAILED after {:.1} minutes", start.elapsed().as_secs_f64() / 60.0);
        std::process::exit(1);
    }
    for (p, wal, _, _) in &runs {
        let (ok, n, sum) = integrity(p);
        println!("{}: integrity_check {ok}, {n} rows, sum {sum}", if *wal { "WAL" } else { "rollback" });
        assert!(ok == "ok" && sum == 0.0);
    }
    println!("SOAK OK: {:.1} minutes", start.elapsed().as_secs_f64() / 60.0);
}
