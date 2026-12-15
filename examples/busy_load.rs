//! When does phai-sql get busy? Many connections writing one file at once, each on its own thread.
//! `cargo run --release --example busy_load -- [seconds per step, default 3] [--wal] [--timeout MS]`
//!
//! Part 1, writers: for N = 1, 2, 4, 8, 16 threads, a fresh file; each thread opens its own
//! connection and, for the given seconds, runs small transactions (BEGIN; 5 INSERTs; COMMIT).
//! Printed per N: transactions and rows committed per second (all threads together), how many
//! transactions failed with Error::Busy (busy timeout: DEFAULT_BUSY_TIMEOUT_MS unless --timeout),
//! the median, p99 and longest time one transaction took (its waits for the lock included), and
//! the longest a Busy took to come back.
//!
//! Part 2, readers beside one writer (WAL only, as the WAL is what lets them not wait): 1 writer
//! as above and R = 1, 4, 8 readers each in its own connection running `SELECT count(*)` and a
//! point lookup. Printed: reads per second, Busy among them, the longest read.
//!
//! At the end each file must say ok to `PRAGMA integrity_check` (SQLite's, through rusqlite) and
//! hold exactly the rows that were committed.
//!
//! Every run adds its rows to a history file, never overwriting the rows before it, so each run can
//! be compared with the earlier ones: `docs/load-history.csv` in this repository, or the path in
//! `--history PATH` / `PHAI_LOAD_HISTORY` (`--no-history`: none). Columns: date (UTC), commit,
//! machine, test, mode, n, per_s (transactions or reads), rows_per_s, p50_ms, p99_ms, max_ms,
//! busy, other_errors, busy_max_ms, timeout_ms, seconds, build (release or debug).
//! In readers_beside_1_writer rows, per_s is reads/s, rows_per_s the writer's, and other_errors
//! counts the writer's Busy and every other error of either side.

use phai_sql::{Database, Error, Value};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join("phai-sql-busy-load");
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join(format!("{}-{name}.phdb", std::process::id()));
    for ext in ["", "-wal", "-shm", "-journal"] {
        let _ = std::fs::remove_file(format!("{}{ext}", p.display()));
    }
    p
}

fn remove(p: &PathBuf) {
    for ext in ["", "-wal", "-shm", "-journal"] {
        let _ = std::fs::remove_file(format!("{}{ext}", p.display()));
    }
}

#[derive(Default)]
struct Tally {
    ok: u64,
    busy: u64,
    other: u64,
    first_other: Option<String>,
    times_us: Vec<u64>,
    busy_max_us: u64,
    per_thread: Vec<u64>,
}

impl Tally {
    fn add(&mut self, o: Tally) {
        self.ok += o.ok;
        self.busy += o.busy;
        self.other += o.other;
        if self.first_other.is_none() {
            self.first_other = o.first_other;
        }
        self.times_us.extend(o.times_us);
        self.busy_max_us = self.busy_max_us.max(o.busy_max_us);
        self.per_thread.push(o.ok);
    }
}

fn pct(sorted: &[u64], p: f64) -> u64 {
    if sorted.is_empty() {
        return 0;
    }
    sorted[((sorted.len() - 1) as f64 * p).round() as usize]
}

fn ms(us: u64) -> String {
    format!("{:.1}", us as f64 / 1000.0)
}

/// One writer thread: BEGIN; 5 INSERTs; COMMIT, until `stop`.
fn writer(path: PathBuf, id: u64, timeout: u64, stop: Arc<AtomicBool>) -> Tally {
    let db = Database::open_writable(&path).unwrap();
    db.set_busy_timeout(timeout);
    let mut t = Tally::default();
    let mut n = 0i64;
    while !stop.load(Ordering::Relaxed) {
        let t0 = Instant::now();
        let r = (|| -> phai_sql::Result<()> {
            db.execute("BEGIN", &[])?;
            for _ in 0..5 {
                n += 1;
                db.execute("INSERT INTO t(w, n, pad) VALUES (?, ?, ?)", &[Value::Integer(id as i64), Value::Integer(n), Value::Text("x".repeat(40))])?;
            }
            db.execute("COMMIT", &[]).map(|_| ())
        })();
        let us = t0.elapsed().as_micros() as u64;
        match r {
            Ok(()) => {
                t.ok += 1;
                t.times_us.push(us);
            }
            Err(e) => {
                let _ = db.execute("ROLLBACK", &[]);
                match e {
                    Error::Busy(_) => {
                        t.busy += 1;
                        t.busy_max_us = t.busy_max_us.max(us);
                    }
                    e => {
                        t.other += 1;
                        if t.first_other.is_none() {
                            t.first_other = Some(e.to_string());
                        }
                    }
                }
            }
        }
    }
    t
}

fn reader(path: PathBuf, timeout: u64, stop: Arc<AtomicBool>) -> Tally {
    let db = Database::open_writable(&path).unwrap();
    db.set_busy_timeout(timeout);
    let mut t = Tally::default();
    let mut k = 1i64;
    while !stop.load(Ordering::Relaxed) {
        let t0 = Instant::now();
        let r = db.query("SELECT count(*) FROM t", &[]).and_then(|_| db.query("SELECT n FROM t WHERE id = ?", &[Value::Integer(k)]));
        k = k % 1000 + 1;
        let us = t0.elapsed().as_micros() as u64;
        match r {
            Ok(_) => {
                t.ok += 1;
                t.times_us.push(us);
            }
            Err(Error::Busy(_)) => {
                t.busy += 1;
                t.busy_max_us = t.busy_max_us.max(us);
            }
            Err(e) => {
                t.other += 1;
                if t.first_other.is_none() {
                    t.first_other = Some(e.to_string());
                }
            }
        }
    }
    t
}

fn fresh(name: &str, wal: bool) -> PathBuf {
    let p = temp(name);
    let db = Database::create(&p).unwrap();
    if wal {
        db.execute("PRAGMA journal_mode = WAL", &[]).unwrap();
    }
    db.execute("CREATE TABLE t(id INTEGER PRIMARY KEY, w INTEGER, n INTEGER, pad TEXT)", &[]).unwrap();
    db.execute("CREATE INDEX t_w ON t(w, n)", &[]).unwrap();
    p
}

fn check(p: &PathBuf, rows: u64) {
    let c = rusqlite::Connection::open(p).unwrap();
    let ok: String = c.query_row("PRAGMA integrity_check", [], |r| r.get(0)).unwrap();
    let count: i64 = c.query_row("SELECT count(*) FROM t", [], |r| r.get(0)).unwrap();
    assert_eq!(ok, "ok", "{}", p.display());
    assert_eq!(count as u64, rows, "rows in the file = rows committed");
}

/// Today's date (UTC) from the clock, as YYYY-MM-DD and HH:MM (no crate needed).
fn now_utc() -> String {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64;
    let (days, rem) = (secs.div_euclid(86400), secs.rem_euclid(86400));
    // Howard Hinnant's civil_from_days.
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
    format!("{y:04}-{m:02}-{d:02} {:02}:{:02}", rem / 3600, rem % 3600 / 60)
}

fn commit() -> String {
    std::process::Command::new("git")
        .args(["-C", env!("CARGO_MANIFEST_DIR"), "rev-parse", "--short", "HEAD"])
        .output()
        .ok()
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "?".into())
}

fn machine() -> String {
    let host = std::env::var("COMPUTERNAME").or_else(|_| std::env::var("HOSTNAME")).unwrap_or_else(|_| "?".into());
    let cpus = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(0);
    format!("{} {host} {cpus} threads", std::env::consts::OS)
}

struct History {
    path: Option<PathBuf>,
    head: String,
}

impl History {
    fn row(&self, cols: &[String]) {
        let Some(p) = &self.path else { return };
        use std::io::Write;
        let new = !p.exists();
        let mut f = std::fs::OpenOptions::new().create(true).append(true).open(p).unwrap();
        if new {
            writeln!(f, "date_utc,commit,machine,test,mode,n,per_s,rows_per_s,p50_ms,p99_ms,max_ms,busy,other_errors,busy_max_ms,timeout_ms,seconds,build").unwrap();
        }
        writeln!(f, "{},{},{}", self.head, cols.join(","), if cfg!(debug_assertions) { "debug" } else { "release" }).unwrap();
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let wal = args.iter().any(|a| a == "--wal");
    let timeout = args.iter().position(|a| a == "--timeout").map(|i| args[i + 1].parse().unwrap()).unwrap_or(phai_sql::DEFAULT_BUSY_TIMEOUT_MS);
    let secs: f64 = args.iter().find(|a| a.parse::<f64>().is_ok() && !args.iter().position(|b| b == "--timeout").is_some_and(|i| args.get(i + 1) == Some(a))).map(|a| a.parse().unwrap()).unwrap_or(3.0);
    let mode = if wal { "WAL" } else { "rollback journal" };
    let path = if args.iter().any(|a| a == "--no-history") {
        None
    } else if let Some(i) = args.iter().position(|a| a == "--history") {
        Some(PathBuf::from(&args[i + 1]))
    } else if let Ok(p) = std::env::var("PHAI_LOAD_HISTORY") {
        Some(PathBuf::from(p))
    } else {
        Some(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("docs").join("load-history.csv"))
    };
    let hist = History { path, head: format!("{},{},{}", now_utc(), commit(), machine()) };
    let modec = if wal { "wal" } else { "rollback" };
    println!("phai-sql busy_load: {mode}, busy timeout {timeout} ms, {secs} s per step, transaction = BEGIN + 5 INSERT + COMMIT");
    println!("writers | tx/s | rows/s | busy | other err | tx ms p50 | p99 | max | busy came back after (max ms)");
    for n in [1u64, 2, 4, 8, 16] {
        let p = fresh(&format!("w{n}"), wal);
        let stop = Arc::new(AtomicBool::new(false));
        let hs: Vec<_> = (0..n)
            .map(|i| {
                let (p, s) = (p.clone(), stop.clone());
                std::thread::spawn(move || writer(p, i, timeout, s))
            })
            .collect();
        let t0 = Instant::now();
        std::thread::sleep(Duration::from_secs_f64(secs));
        stop.store(true, Ordering::Relaxed);
        let mut all = Tally::default();
        for h in hs {
            all.add(h.join().unwrap());
        }
        let el = t0.elapsed().as_secs_f64();
        all.times_us.sort_unstable();
        println!(
            "{n:>7} | {:>6.0} | {:>7.0} | {:>4} | {:>9} | {:>9} | {:>5} | {:>6} | {}",
            all.ok as f64 / el,
            all.ok as f64 * 5.0 / el,
            all.busy,
            all.other,
            ms(pct(&all.times_us, 0.5)),
            ms(pct(&all.times_us, 0.99)),
            ms(*all.times_us.last().unwrap_or(&0)),
            ms(all.busy_max_us)
        );
        hist.row(&[
            "writers".into(),
            modec.into(),
            n.to_string(),
            format!("{:.0}", all.ok as f64 / el),
            format!("{:.0}", all.ok as f64 * 5.0 / el),
            ms(pct(&all.times_us, 0.5)),
            ms(pct(&all.times_us, 0.99)),
            ms(*all.times_us.last().unwrap_or(&0)),
            all.busy.to_string(),
            all.other.to_string(),
            ms(all.busy_max_us),
            timeout.to_string(),
            secs.to_string(),
        ]);
        println!("        transactions per thread: {:?}", all.per_thread);
        if let Some(e) = all.first_other {
            println!("        first other error: {e}");
        }
        check(&p, all.ok * 5);
        remove(&p);
    }
    if !wal {
        println!("(readers beside a writer: run with --wal)");
        return;
    }
    println!("readers + 1 writer | reads/s | read busy | read ms p50 | p99 | max | writer tx/s | writer busy | writer tx ms max");
    for r in [1u64, 4, 8] {
        let p = fresh(&format!("r{r}"), wal);
        {
            let db = Database::open_writable(&p).unwrap();
            db.execute("BEGIN", &[]).unwrap();
            for i in 0..1000 {
                db.execute("INSERT INTO t(w, n, pad) VALUES (99, ?, 'seed')", &[Value::Integer(i)]).unwrap();
            }
            db.execute("COMMIT", &[]).unwrap();
        }
        let stop = Arc::new(AtomicBool::new(false));
        let w = {
            let (p, s) = (p.clone(), stop.clone());
            std::thread::spawn(move || writer(p, 0, timeout, s))
        };
        let rs: Vec<_> = (0..r)
            .map(|_| {
                let (p, s) = (p.clone(), stop.clone());
                std::thread::spawn(move || reader(p, timeout, s))
            })
            .collect();
        let t0 = Instant::now();
        std::thread::sleep(Duration::from_secs_f64(secs));
        stop.store(true, Ordering::Relaxed);
        let mut reads = Tally::default();
        for h in rs {
            reads.add(h.join().unwrap());
        }
        let mut wt = w.join().unwrap();
        let el = t0.elapsed().as_secs_f64();
        reads.times_us.sort_unstable();
        wt.times_us.sort_unstable();
        println!(
            "{r:>18} | {:>7.0} | {:>9} | {:>11} | {:>5} | {:>5} | {:>11.0} | {:>11} | {}",
            reads.ok as f64 / el,
            reads.busy,
            ms(pct(&reads.times_us, 0.5)),
            ms(pct(&reads.times_us, 0.99)),
            ms(*reads.times_us.last().unwrap_or(&0)),
            wt.ok as f64 / el,
            wt.busy,
            ms(*wt.times_us.last().unwrap_or(&0))
        );
        hist.row(&[
            "readers_beside_1_writer".into(),
            modec.into(),
            r.to_string(),
            format!("{:.0}", reads.ok as f64 / el),
            format!("{:.0}", wt.ok as f64 * 5.0 / el),
            ms(pct(&reads.times_us, 0.5)),
            ms(pct(&reads.times_us, 0.99)),
            ms(*reads.times_us.last().unwrap_or(&0)),
            reads.busy.to_string(),
            (reads.other + wt.other + wt.busy).to_string(),
            ms(reads.busy_max_us),
            timeout.to_string(),
            secs.to_string(),
        ]);
        for e in [reads.first_other, wt.first_other].into_iter().flatten() {
            println!("        other error: {e}");
        }
        check(&p, 1000 + wt.ok * 5);
        remove(&p);
    }
}
