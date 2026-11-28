//! The blueprint's stage 4 "done when": SQLite and phai-sql on the same files for a long
//! time, in both directions, with random work - in rollback mode and in WAL mode at once.
//! `cargo run --release --example soak -- [minutes, default 60]`
//!
//! Per file: a SQLite writer and a phai-sql writer, each running random transactions
//! (inserts of pairs, moves between rows, deletes that put the sum back, rollbacks now and then,
//! big rows that need overflow pages), and a reader of each kind checking after every read that
//! the sum is 0 and the index on x counts the same rows as the table. In WAL mode both writers
//! checkpoint too, in every mode. Any wrong answer stops the run; at the end SQLite's
//! integrity_check must say ok.
//!
//! `SOAK_ENCRYPTED=1`: the same on SQLCipher-encrypted files (stage 4.5). SQLite can't open
//! them, so two phai-sql writers and two phai-sql readers share each file, and SQLCipher itself
//! writes and reads too when its DLL and tests/sqlcipher's probe are there (one probe process
//! per transaction). At the end the file must pass SQLCipher's cipher_integrity_check, and a
//! decrypted copy SQLite's integrity_check.

use phai_sql::{CheckpointMode, Database, Error, Key, Value};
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
/// automatic either), SOAK_CACHE=n (phai-sql's writers spill).
fn every() -> u64 {
    std::env::var("SOAK_CKPT_EVERY").ok().and_then(|v| v.parse().ok()).unwrap_or(200)
}

/// The encrypted run's key, raw (no PBKDF2 on every open), and the same as SQLCipher's pragma.
const KEY: [u8; 32] = [0x5a; 32];

fn key_pragma() -> String {
    format!("\"x'{}'\"", "5A".repeat(32))
}

fn encrypted() -> bool {
    std::env::var("SOAK_ENCRYPTED").is_ok_and(|v| v == "1")
}

const SQLCIPHER_DLL: &str = r"C:\Program Files (x86)\DB Browser for SQLite\sqlcipher.dll";

/// tests/sqlcipher's x86 probe, if it and the DLL are there (built by `cargo test --test sqlcipher`).
fn sqlcipher_probe() -> Option<PathBuf> {
    let exe = Path::new(env!("CARGO_MANIFEST_DIR")).join("target").join("sqlcipher").join("probe.exe");
    (Path::new(SQLCIPHER_DLL).exists() && exe.exists()).then_some(exe)
}

/// SQLCipher's answer: the rows printed, or Err with its message.
fn sqlcipher(exe: &Path, db: &Path, sql: &[&str]) -> Result<Vec<String>, String> {
    let out = std::process::Command::new(exe).arg(SQLCIPHER_DLL).arg(db).arg(key_pragma()).args(sql).output().map_err(|e| e.to_string())?;
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    match lines.pop().as_deref() {
        Some("OK") => Ok(lines),
        Some(e) => Err(e.to_string()),
        None => Err("no output".into()),
    }
}

fn open_writable(path: &Path) -> Database {
    if encrypted() { Database::open_writable_encrypted(path, &Key::Raw(KEY)) } else { Database::open_writable(path) }.unwrap()
}

fn open_read(path: &Path) -> phai_sql::Result<Database> {
    if encrypted() { Database::open_encrypted(path, &Key::Raw(KEY)) } else { Database::open(path) }
}

fn flag(name: &str) -> bool {
    std::env::var(name).map_or(true, |v| v != "0")
}

fn phai_writer(path: PathBuf, wal: bool, stop: Arc<AtomicBool>, st: Arc<Stats>, seed: u64, who: &str) {
    let db = open_writable(&path);
    db.set_busy_timeout(10_000);
    let mut rng = Rng(seed);
    db.set_wal_autocheckpoint(if flag("SOAK_AUTO") { 50 + rng.below(500) as u32 } else { 0 });
    // SOAK_CACHE=n: phai-sql's cache_size, small enough that its transactions spill (pages
    // written out before the commit) while the others work on the file.
    if let Ok(n) = std::env::var("SOAK_CACHE") {
        db.execute(&format!("PRAGMA cache_size = {n}"), &[]).unwrap();
    }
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
        let (sql, rollback) = transaction(&mut rng, max_id, who);
        loop {
            match db.execute(&sql, &[]) {
                Ok(_) => break,
                Err(Error::Busy(_)) => {
                    let _ = db.execute("ROLLBACK", &[]);
                    st.busy.fetch_add(1, Ordering::Relaxed);
                }
                Err(e) => panic!("phai-sql writer ({}): {e}\n{sql}", if wal { "WAL" } else { "rollback" }),
            }
        }
        if rollback { &st.rollbacks } else { &st.commits }.fetch_add(1, Ordering::Relaxed);
        if wal && flag("SOAK_CKPT") && rng.below(every()) == 0 {
            let mode = [CheckpointMode::Passive, CheckpointMode::Full, CheckpointMode::Restart, CheckpointMode::Truncate][rng.below(4) as usize];
            db.set_busy_timeout(50);
            db.checkpoint_with(mode).unwrap_or_else(|e| panic!("phai-sql checkpoint {mode:?}: {e}"));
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
    let db = open_read(path).unwrap();
    db.set_busy_timeout(10_000);
    while !stop.load(Ordering::Relaxed) {
        let r = db.query(CHECK, &[]).unwrap_or_else(|e| panic!("phai-sql reader ({}): {e}", if wal { "WAL" } else { "rollback" }));
        let row = &r.rows[0];
        let (Value::Integer(n), Value::Real(sum), Value::Integer(by_index)) = (&row[0], &row[1], &row[2]) else { panic!("{row:?}") };
        if !(*sum == 0.0 && n == by_index) {
            // Is the file wrong, or only this reader's view of it? Ask fresh connections now.
            let fresh_sqlite: Option<(i64, f64)> = if encrypted() { None } else { Connection::open(path).ok().and_then(|c| c.query_row("SELECT count(*), total(x) FROM t", [], |r| Ok((r.get(0)?, r.get(1)?))).ok()) };
            let fresh_phai = open_read(path).ok().and_then(|d| d.query("SELECT count(*), total(x) FROM t", &[]).ok()).map(|r| r.rows);
            let again = db.query(CHECK, &[]).map(|r| r.rows);
            panic!(
                "phai-sql read a bad state ({}): {row:?}; the same reader again: {again:?}; a fresh SQLite: {fresh_sqlite:?}; a fresh phai-sql: {fresh_phai:?}",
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

/// SQLCipher as a third writer (and a reader every tenth time), one probe process each: each
/// waits up to 10 s for the locks, and a busy one is simply tried again.
fn sqlcipher_writer(exe: PathBuf, path: PathBuf, wal: bool, stop: Arc<AtomicBool>, st: Arc<Stats>, seed: u64) {
    let mut rng = Rng(seed);
    let mode = if wal { "WAL" } else { "rollback" };
    let busy = |e: &str| e.contains("locked") || e.contains("busy");
    let mut max_id = 0u64;
    let mut n = 0u64;
    while !stop.load(Ordering::Relaxed) {
        n += 1;
        if n % 10 == 1 {
            match sqlcipher(&exe, &path, &["PRAGMA busy_timeout = 10000;", CHECK, "SELECT coalesce(max(id), 0) FROM t"]) {
                // The last two lines: CHECK's row and max(id) (PRAGMA busy_timeout prints one first).
                Ok(lines) if lines.len() >= 2 => {
                    let f: Vec<&str> = lines[lines.len() - 2].split('|').collect();
                    let (rows, sum, by_index) = (f[0].parse::<i64>().unwrap(), f[1].parse::<f64>().unwrap(), f[2].parse::<i64>().unwrap());
                    assert!(sum == 0.0 && rows == by_index, "SQLCipher read a bad state ({mode}): {rows} rows, sum {sum}, {by_index} by the index");
                    max_id = lines[lines.len() - 1].parse().unwrap_or(0);
                    st.reads.fetch_add(1, Ordering::Relaxed);
                }
                Ok(lines) => panic!("SQLCipher reader ({mode}): {lines:?}"),
                Err(e) if busy(&e) => {
                    st.busy.fetch_add(1, Ordering::Relaxed);
                }
                Err(e) => panic!("SQLCipher reader ({mode}): {e}"),
            }
        }
        let (sql, rollback) = transaction(&mut rng, max_id, "sqlcipher");
        loop {
            if stop.load(Ordering::Relaxed) {
                return;
            }
            match sqlcipher(&exe, &path, &["PRAGMA busy_timeout = 10000;", &sql]) {
                Ok(_) => break,
                // The process ended, so its transaction went with it: try again.
                Err(e) if busy(&e) => {
                    st.busy.fetch_add(1, Ordering::Relaxed);
                }
                Err(e) => panic!("SQLCipher writer ({mode}): {e}\n{sql}"),
            }
        }
        if rollback { &st.rollbacks } else { &st.commits }.fetch_add(1, Ordering::Relaxed);
    }
}

/// The encrypted file at the end: its WAL copied in, SQLCipher's cipher_integrity_check (when
/// SQLCipher is there), then SQLite's integrity_check on a decrypted copy.
fn integrity_encrypted(p: &Path) -> (String, i64, f64) {
    {
        let db = open_writable(p);
        db.checkpoint_with(CheckpointMode::Truncate).unwrap();
    }
    if let Some(exe) = sqlcipher_probe() {
        let lines = sqlcipher(&exe, p, &["PRAGMA cipher_integrity_check"]).unwrap_or_else(|e| panic!("SQLCipher: {e}"));
        assert!(lines.is_empty(), "SQLCipher's cipher_integrity_check: {lines:?}");
        println!("{}: SQLCipher's cipher_integrity_check ok", p.display());
    }
    let plain = p.with_extension("plain.db");
    let _ = std::fs::remove_file(&plain);
    phai_sql::testing::decrypt_copy(p, &Key::Raw(KEY), &plain).unwrap();
    integrity(&plain)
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
    let enc = encrypted();
    let probe = if enc { sqlcipher_probe() } else { None };
    if enc {
        println!("encrypted files; SQLCipher {}", if probe.is_some() { "writes and reads too" } else { "not found: phai-sql only" });
    }
    for (k, wal) in [false, true].into_iter().enumerate() {
        if (modes == "wal" && !wal) || (modes == "rollback" && wal) {
            continue;
        }
        let p = dir.join(match (enc, wal) {
            (false, false) => "rollback.db",
            (false, true) => "wal.db",
            (true, false) => "enc-rollback.db",
            (true, true) => "enc-wal.db",
        });
        for ext in ["", "-wal", "-shm", "-journal"] {
            let _ = std::fs::remove_file(format!("{}{ext}", p.display()));
        }
        let schema = "CREATE TABLE t(id INTEGER PRIMARY KEY, x INTEGER, who TEXT); CREATE INDEX t_x ON t(x);";
        let journal = if wal { "WAL" } else { "DELETE" };
        if enc {
            // SQLCipher's pages: 4 KB, 80 bytes of each kept for the IV and the HMAC.
            let db = Database::create_encrypted(&p, &Key::Raw(KEY)).unwrap();
            db.execute(&format!("PRAGMA journal_mode = {journal}"), &[]).unwrap();
            db.execute(schema, &[]).unwrap();
        } else {
            let c = Connection::open(&p).unwrap();
            c.execute_batch(&format!("PRAGMA page_size = 1024; PRAGMA journal_mode = {journal}; {schema}")).unwrap();
        }
        let w = [Arc::new(Stats::default()), Arc::new(Stats::default()), Arc::new(Stats::default())];
        let r = [Arc::new(Stats::default()), Arc::new(Stats::default())];
        let seed = 0x9e37_79b9_7f4a_7c15u64.wrapping_mul(k as u64 + 1) | 1;
        if flag("SOAK_PHAI_WRITER") {
            let s = stop.clone();
            let (pp, ws) = (p.clone(), w[0].clone());
            threads.push(std::thread::spawn(move || phai_writer(pp, wal, s, ws, seed, "phai")));
        }
        // The second writer and the second reader: SQLite's, or (encrypted) phai-sql's again, on
        // connections of their own; and SQLCipher's as well when it is there.
        if flag("SOAK_SQLITE_WRITER") {
            let s = stop.clone();
            let (pp, ws) = (p.clone(), w[1].clone());
            let seed2 = seed.rotate_left(17) | 1;
            threads.push(std::thread::spawn(move || if enc { phai_writer(pp, wal, s, ws, seed2, "phai2") } else { sqlite_writer(pp, wal, s, ws, seed2) }));
        }
        if let Some(exe) = &probe {
            let s = stop.clone();
            let (pp, ws, exe) = (p.clone(), w[2].clone(), exe.clone());
            threads.push(std::thread::spawn(move || sqlcipher_writer(exe, pp, wal, s, ws, seed.rotate_left(29) | 1)));
        }
        let s = stop.clone();
        let (pp, rs) = (p.clone(), r[0].clone());
        threads.push(std::thread::spawn(move || phai_reader(pp, wal, s, rs)));
        let s = stop.clone();
        let (pp, rs) = (p.clone(), r[1].clone());
        threads.push(std::thread::spawn(move || if enc { phai_reader(pp, wal, s, rs) } else { sqlite_reader(pp, wal, s, rs) }));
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
                let (second, reader2) = if enc { ("second phai writer", "phai") } else { ("SQLite writer", "SQLite") };
                let third = if probe.is_some() { format!(" | SQLCipher {} commits {} busy {} reads", g(&w[2].commits), g(&w[2].busy), g(&w[2].reads)) } else { String::new() };
                println!(
                    "{:>4} min {:<8} phai writer {} commits {} rollbacks {} busy {} checkpoints | {second} {} commits {} busy{third} | reads phai {} {reader2} {}",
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
        let (ok, n, sum) = if enc { integrity_encrypted(p) } else { integrity(p) };
        println!("{}: integrity_check {ok}, {n} rows, sum {sum}", if *wal { "WAL" } else { "rollback" });
        assert!(ok == "ok" && sum == 0.0);
    }
    println!("SOAK OK: {:.1} minutes", start.elapsed().as_secs_f64() / 60.0);
}
