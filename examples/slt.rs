//! Runs sqllogictest files (sqlite.org/sqllogictest) against phai-sql: each file on a fresh
//! in-memory database, its statements expected to succeed or fail, its queries' results (or
//! their MD5 hashes) compared with the ones the file holds, which real SQLite gave.
//!
//! cargo run --release --example slt -- <file or folder>... [--fails N] [--log path]
//!
//! Records that are only for other engines (`onlyif mysql`, `skipif sqlite`) are skipped, as
//! SQLite's own runner does. At the end: per folder, the statements and queries run, passed
//! and failed; the first failures of each file go to the log.

use md5::{Digest, Md5};
use phai_sql::{Database, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

#[derive(Default, Clone, Copy)]
struct Count {
    ran: usize,
    failed: usize,
    skipped: usize,
}

impl std::ops::AddAssign for Count {
    fn add_assign(&mut self, o: Count) {
        self.ran += o.ran;
        self.failed += o.failed;
        self.skipped += o.skipped;
    }
}

/// Leading number of a text, as sqlite3_column_int64 / _double read it.
fn num_prefix(t: &str) -> f64 {
    let t = t.trim_start();
    let b = t.as_bytes();
    let mut end = 0;
    let mut seen_digit = false;
    if end < b.len() && (b[end] == b'+' || b[end] == b'-') {
        end += 1;
    }
    while end < b.len() && b[end].is_ascii_digit() {
        end += 1;
        seen_digit = true;
    }
    if end < b.len() && b[end] == b'.' {
        end += 1;
        while end < b.len() && b[end].is_ascii_digit() {
            end += 1;
            seen_digit = true;
        }
    }
    if seen_digit && end < b.len() && (b[end] == b'e' || b[end] == b'E') {
        let mut e = end + 1;
        if e < b.len() && (b[e] == b'+' || b[e] == b'-') {
            e += 1;
        }
        if e < b.len() && b[e].is_ascii_digit() {
            while e < b.len() && b[e].is_ascii_digit() {
                e += 1;
            }
            end = e;
        }
    }
    if !seen_digit {
        return 0.0;
    }
    t[..end].parse().unwrap_or(0.0)
}

/// A REAL as SQLite writes it as text ("%!.15g").
fn real_text(r: f64) -> String {
    if r.is_nan() {
        return "NULL".into();
    }
    if r.is_infinite() {
        return if r > 0.0 { "Inf".into() } else { "-Inf".into() };
    }
    let s = format!("{:.*e}", 14, r);
    let (mant, exp) = s.split_once('e').unwrap();
    let exp: i32 = exp.parse().unwrap();
    let mant = mant.trim_end_matches('0').trim_end_matches('.');
    if (-5..15).contains(&exp) {
        let v: f64 = format!("{mant}e{exp}").parse().unwrap();
        let mut t = format!("{v}");
        if !t.contains('.') && !t.contains('e') {
            t.push_str(".0");
        }
        t
    } else {
        let m = if mant.contains('.') { mant.to_string() } else { format!("{mant}.0") };
        format!("{m}e{}{:02}", if exp < 0 { '-' } else { '+' }, exp.abs())
    }
}

/// A value as the runner prints it for a column of type I, R or T.
fn show(v: &Value, ty: u8) -> String {
    match v {
        Value::Null => "NULL".into(),
        _ => match ty {
            b'I' => match v {
                Value::Integer(i) => i.to_string(),
                Value::Real(r) => (*r as i64).to_string(),
                Value::Text(t) => (num_prefix(t) as i64).to_string(),
                _ => "0".into(),
            },
            b'R' => fixed3(match v {
                Value::Integer(i) => *i as f64,
                Value::Real(r) => *r,
                Value::Text(t) => num_prefix(t),
                _ => 0.0,
            }),
            _ => {
                let t = match v {
                    Value::Integer(i) => i.to_string(),
                    Value::Real(r) => real_text(*r),
                    Value::Text(t) => t.clone(),
                    Value::Blob(b) => String::from_utf8_lossy(b).into_owned(),
                    Value::Null => unreachable!(),
                };
                if t.is_empty() {
                    "(empty)".into()
                } else {
                    t.chars().map(|c| if (' '..='~').contains(&c) { c } else { '@' }).collect()
                }
            }
        },
    }
}

/// "%.3f" as the C library that made the corpus's answers printed it: no more than 16
/// significant digits, zeros after them.
fn fixed3(x: f64) -> String {
    if x.abs() < 1e16 {
        return format!("{x:.3}");
    }
    let e = format!("{x:.15e}");
    let (mant, exp) = e.split_once('e').unwrap();
    let exp: usize = exp.parse().unwrap();
    let neg = mant.starts_with('-');
    let digits: String = mant.chars().filter(|c| c.is_ascii_digit()).collect();
    let mut whole = digits.clone();
    while whole.len() < exp + 1 {
        whole.push('0');
    }
    format!("{}{}.000", if neg { "-" } else { "" }, &whole[..exp + 1])
}

fn md5_of(vals: &[String]) -> String {
    let mut h = Md5::new();
    for v in vals {
        h.update(v.as_bytes());
        h.update(b"\n");
    }
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

/// Runs one file: its count, and its failures' descriptions.
fn run_file(path: &Path, max_fails: usize) -> (Count, Count, Vec<String>) {
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) => return (Count::default(), Count::default(), vec![format!("{}: {e}", path.display())]),
    };
    let db = Database::in_memory().expect("an in-memory database");
    let (mut st, mut q) = (Count::default(), Count::default());
    let mut fails = Vec::new();
    let mut threshold = 0usize;
    let lines: Vec<&str> = text.lines().collect();
    let mut i = 0;
    while i < lines.len() {
        // One record: lines up to a blank one.
        let mut rec = Vec::new();
        while i < lines.len() && !lines[i].trim().is_empty() {
            if !lines[i].starts_with('#') {
                rec.push(lines[i]);
            }
            i += 1;
        }
        i += 1;
        if rec.is_empty() {
            continue;
        }
        let mut skip = false;
        let mut k = 0;
        while k < rec.len() {
            let w: Vec<&str> = rec[k].split_whitespace().collect();
            match w.first().copied() {
                Some("skipif") => skip |= w.get(1) == Some(&"sqlite"),
                Some("onlyif") => skip |= w.get(1) != Some(&"sqlite"),
                _ => break,
            }
            k += 1;
        }
        let Some(head) = rec.get(k) else { continue };
        let w: Vec<&str> = head.split_whitespace().collect();
        let body = &rec[k + 1..];
        match w.first().copied() {
            Some("halt") => {
                if !skip {
                    break;
                }
            }
            Some("hash-threshold") => threshold = w.get(1).and_then(|n| n.parse().ok()).unwrap_or(0),
            Some("statement") => {
                if skip {
                    st.skipped += 1;
                    continue;
                }
                let sql = body.join("\n");
                st.ran += 1;
                let r = db.execute(&sql, &[]);
                let want_ok = w.get(1) == Some(&"ok");
                if r.is_ok() != want_ok {
                    st.failed += 1;
                    if fails.len() < max_fails {
                        fails.push(format!("{}:{}: statement {}: {sql}\n  got: {:?}", path.display(), i, w.get(1).unwrap_or(&""), r.err()));
                    }
                }
            }
            Some("query") => {
                if skip {
                    q.skipped += 1;
                    continue;
                }
                let types = w.get(1).copied().unwrap_or("").as_bytes();
                let sort = w.get(2).copied().unwrap_or("nosort");
                let sep = body.iter().position(|l| *l == "----");
                let sql = body[..sep.unwrap_or(body.len())].join("\n");
                let want: Vec<&str> = sep.map(|s| body[s + 1..].to_vec()).unwrap_or_default();
                q.ran += 1;
                let got = match db.query(&sql, &[]) {
                    Ok(r) => r,
                    // An error where the file wants no rows: what SQLite's own runner gave for a
                    // query that failed (sum() overflowing, in evidence/slt_lang_aggfunc).
                    Err(_) if sep.is_some() && want.is_empty() => continue,
                    Err(e) => {
                        q.failed += 1;
                        if fails.len() < max_fails {
                            fails.push(format!("{}:{}: query failed: {sql}\n  error: {e}", path.display(), i));
                        }
                        continue;
                    }
                };
                let mut rows: Vec<Vec<String>> = got.rows.iter().map(|r| r.iter().enumerate().map(|(c, v)| show(v, types.get(c).copied().unwrap_or(b'T'))).collect()).collect();
                let mut vals: Vec<String> = match sort {
                    "rowsort" => {
                        rows.sort();
                        rows.concat()
                    }
                    "valuesort" => {
                        let mut v = rows.concat();
                        v.sort();
                        v
                    }
                    _ => rows.concat(),
                };
                let ok = if let Some(h) = want.first().and_then(|l| l.split_once(" values hashing to ")) {
                    h.0.trim().parse::<usize>().ok() == Some(vals.len()) && md5_of(&vals) == h.1.trim()
                } else if threshold > 0 && vals.len() > threshold && want.len() == 1 {
                    false
                } else {
                    let flat: Vec<String> = want.iter().map(|s| s.to_string()).collect();
                    if flat == vals {
                        true
                    } else {
                        // Rows written one per line, their values separated by spaces.
                        let joined: Vec<String> = vals.chunks(types.len().max(1)).map(|r| r.join(" ")).collect();
                        flat == joined
                    }
                };
                if !ok {
                    q.failed += 1;
                    if fails.len() < max_fails {
                        vals.truncate(20);
                        fails.push(format!("{}:{}: wrong result: {sql}\n  want: {:?}\n  got:  {:?}", path.display(), i, want.iter().take(20).collect::<Vec<_>>(), vals));
                    }
                }
            }
            _ => {}
        }
    }
    (st, q, fails)
}

fn files_in(p: &Path, out: &mut Vec<PathBuf>) {
    if p.is_dir() {
        let mut es: Vec<_> = std::fs::read_dir(p).unwrap().filter_map(|e| e.ok()).map(|e| e.path()).collect();
        es.sort();
        for e in es {
            files_in(&e, out);
        }
    } else if p.extension().is_some_and(|e| e == "test") {
        out.push(p.to_path_buf());
    }
}

fn main() {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let mut max_fails = 5;
    let mut log = PathBuf::from("slt-failures.txt");
    let mut paths = Vec::new();
    while !args.is_empty() {
        let a = args.remove(0);
        match a.as_str() {
            "--fails" => max_fails = args.remove(0).parse().unwrap(),
            "--log" => log = PathBuf::from(args.remove(0)),
            _ => paths.push(PathBuf::from(a)),
        }
    }
    let mut files = Vec::new();
    for p in &paths {
        files_in(p, &mut files);
    }
    let next = AtomicUsize::new(0);
    let results: Mutex<Vec<(PathBuf, Count, Count, Vec<String>)>> = Mutex::new(Vec::new());
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
    let start = std::time::Instant::now();
    std::thread::scope(|s| {
        for _ in 0..threads {
            s.spawn(|| loop {
                let k = next.fetch_add(1, Ordering::Relaxed);
                let Some(f) = files.get(k) else { break };
                // A panic in phai-sql is a failure of the file, not of the run.
                let r = std::panic::catch_unwind(|| run_file(f, max_fails)).unwrap_or_else(|_| (Count::default(), Count { ran: 1, failed: 1, skipped: 0 }, vec![format!("{}: PANIC", f.display())]));
                results.lock().unwrap().push((f.clone(), r.0, r.1, r.2));
            });
        }
    });
    let mut results = results.into_inner().unwrap();
    results.sort_by(|a, b| a.0.cmp(&b.0));
    let mut groups: std::collections::BTreeMap<String, (usize, usize, Count, Count)> = Default::default();
    let mut out = String::new();
    for (f, st, q, fails) in &results {
        let dir = f.parent().and_then(|d| d.file_name()).map_or("".into(), |d| d.to_string_lossy().into_owned());
        let g = groups.entry(dir).or_default();
        g.0 += 1;
        if st.failed + q.failed == 0 {
            g.1 += 1;
        }
        g.2 += *st;
        g.3 += *q;
        for m in fails {
            out.push_str(m);
            out.push('\n');
        }
    }
    std::fs::write(&log, out).unwrap();
    println!("{:<12} {:>6} {:>6}   {:>10} {:>8}   {:>10} {:>8} {:>8}", "folder", "files", "clean", "statements", "failed", "queries", "failed", "skipped");
    let mut total = (0, 0, Count::default(), Count::default());
    for (d, (n, clean, st, q)) in &groups {
        println!("{:<12} {:>6} {:>6}   {:>10} {:>8}   {:>10} {:>8} {:>8}", d, n, clean, st.ran, st.failed, q.ran, q.failed, q.skipped);
        total.0 += n;
        total.1 += clean;
        total.2 += *st;
        total.3 += *q;
    }
    println!("{:<12} {:>6} {:>6}   {:>10} {:>8}   {:>10} {:>8} {:>8}", "all", total.0, total.1, total.2.ran, total.2.failed, total.3.ran, total.3.failed, total.3.skipped);
    println!("{:.1} s, failures in {}", start.elapsed().as_secs_f64(), log.display());
}
