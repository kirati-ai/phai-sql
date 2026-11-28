//! Written during the speed research (docs/speed-research.md). Needs dbghelp.dll from the Windows SDK
//! beside the exe and a build with CARGO_PROFILE_RELEASE_DEBUG=line-tables-only.
//! A poor man's sampling profiler (no admin needed): a second thread suspends the main thread
//! every ~100 us, reads its RIP, and the samples are symbolized with dbghelp at the end.
//! `sprof "<sql>" [iterations] [cache pages] [--sqlite]`
use std::collections::HashMap;
use std::ffi::{c_void, CStr};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[link(name = "kernel32")]
extern "system" {
    fn GetCurrentThreadId() -> u32;
    fn GetCurrentProcess() -> isize;
    fn OpenThread(access: u32, inherit: i32, id: u32) -> isize;
    fn SuspendThread(h: isize) -> u32;
    fn ResumeThread(h: isize) -> u32;
    fn GetThreadContext(h: isize, ctx: *mut c_void) -> i32;
    fn GetLastError() -> u32;
    fn GetModuleHandleExA(flags: u32, addr: *const u8, m: *mut isize) -> i32;
    fn GetModuleFileNameA(m: isize, buf: *mut u8, n: u32) -> u32;
    fn GetModuleHandleA(n: *const u8) -> isize;
}
#[link(name = "dbghelp")]
extern "system" {
    fn SymInitialize(p: isize, path: *const u8, invade: i32) -> i32;
    fn SymSetOptions(o: u32) -> u32;
    fn SymGetModuleInfo64(p: isize, base: u64, info: *mut c_void) -> i32;
    fn SymLoadModuleEx(p: isize, file: isize, image: *const u8, module: *const u8, base: u64, size: u32, data: *const c_void, flags: u32) -> u64;
    fn SymFromAddr(p: isize, addr: u64, disp: *mut u64, info: *mut c_void) -> i32;
    fn SymGetLineFromAddr64(p: isize, addr: u64, disp: *mut u32, line: *mut c_void) -> i32;
}

#[repr(C, align(16))]
struct Ctx([u8; 1232]);

/// Samples are kept only while this is set: with --update, only during the statement itself
/// (not the BEGIN and the ROLLBACK around it, which free and copy whole pages).
static SAMPLING: AtomicBool = AtomicBool::new(true);

fn main() {
    // (Pin with `start /affinity` from cmd if needed.)
    let args: Vec<String> = std::env::args().collect();
    let sql = if args[1] == "-" { "UPDATE items SET price = price * 2, name = name || 'x' WHERE id % 10 = 0".to_string() } else { args[1].clone() };
    let iters: usize = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(20);
    let pages: usize = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(2000);
    let sqlite = args.iter().any(|a| a == "--sqlite");
    let fresh = args.iter().any(|a| a == "--fresh");
    let k = std::cell::Cell::new(0u64);
    let path = std::env::temp_dir().join("phai-bench-1000000.db");
    let db = phai_sql::Database::from_storage(Box::new(phai_sql::FileStorage::open_read_only(&path).unwrap()), pages).unwrap();
    db.set_exclusive_locking(true);
    let c = rusqlite::Connection::open(&path).unwrap();
    c.execute_batch("PRAGMA locking_mode = EXCLUSIVE").unwrap();
    // --insert: the SQL is an INSERT with two parameters (name, price), run n times in one
    // transaction on a fresh copy of the bench table.
    let insert = args.iter().any(|a| a == "--insert");
    let wdb = if insert {
        let p = std::env::temp_dir().join("phai-sprof-insert.db");
        let _ = std::fs::remove_file(&p);
        let w = phai_sql::Database::create(&p).unwrap();
        w.execute("CREATE TABLE items(id INTEGER PRIMARY KEY, name TEXT, price REAL); CREATE INDEX items_name ON items(name);", &[]).unwrap();
        Some(w)
    } else {
        None
    };
    let words = ["ข้าว", "น้ำ", "ปลา", "ผัก", "ไก่", "หมู", "ไข่", "นม"];
    // --update: the SQL is run inside BEGIN ... ROLLBACK, n times, on bench_write's table of
    // 100,000 rows in WAL mode (--sqlite: the same in SQLite).
    let update = args.iter().any(|a| a == "--update");
    if update {
        SAMPLING.store(false, Ordering::Relaxed);
    }
    let (udb, uc) = if update {
        let p = std::env::temp_dir().join("phai-sprof-update.db");
        let q = std::env::temp_dir().join("phai-sprof-update-sqlite.db");
        for f in [&p, &q] {
            for ext in ["", "-wal", "-shm"] {
                let _ = std::fs::remove_file(format!("{}{ext}", f.display()));
            }
        }
        let schema = "CREATE TABLE items(id INTEGER PRIMARY KEY, name TEXT, price REAL); CREATE INDEX items_name ON items(name);";
        let w = phai_sql::Database::create(&p).unwrap();
        w.execute("PRAGMA journal_mode = WAL", &[]).unwrap();
        w.execute(schema, &[]).unwrap();
        w.execute("BEGIN", &[]).unwrap();
        let c2 = rusqlite::Connection::open(&q).unwrap();
        c2.execute_batch(&format!("PRAGMA journal_mode = WAL; {schema} BEGIN")).unwrap();
        for i in 0..100_000i64 {
            let name = format!("{}{}", words[(i % 8) as usize], (i * 7919) % 100_000);
            w.execute("INSERT INTO items(name, price) VALUES (?, ?)", &[phai_sql::Value::Text(name.clone()), phai_sql::Value::Real(i as f64 / 4.0)]).unwrap();
            c2.execute("INSERT INTO items(name, price) VALUES (?1, ?2)", rusqlite::params![name, i as f64 / 4.0]).unwrap();
        }
        w.execute("COMMIT", &[]).unwrap();
        c2.execute_batch("COMMIT").unwrap();
        (Some(w), Some(c2))
    } else {
        (None, None)
    };
    let run = |n: usize| {
        if let (Some(w), Some(c2)) = (&udb, &uc) {
            for _ in 0..n {
                if sqlite {
                    c2.execute_batch("BEGIN").unwrap();
                    SAMPLING.store(true, Ordering::Relaxed);
                    c2.execute_batch(&sql).unwrap();
                    SAMPLING.store(false, Ordering::Relaxed);
                    c2.execute_batch("ROLLBACK").unwrap();
                } else {
                    w.execute("BEGIN", &[]).unwrap();
                    SAMPLING.store(true, Ordering::Relaxed);
                    w.execute(&sql, &[]).unwrap();
                    SAMPLING.store(false, Ordering::Relaxed);
                    w.execute("ROLLBACK", &[]).unwrap();
                }
            }
            return;
        }
        if let Some(w) = &wdb {
            w.execute("BEGIN", &[]).unwrap();
            for i in 0..n as i64 {
                let k = k.get() as i64 * 1_000_000 + i;
                let name = format!("{}{}", words[(k % 8) as usize], (k * 7919) % 100_000);
                w.execute(&sql, &[phai_sql::Value::Text(name), phai_sql::Value::Real(k as f64 / 4.0)]).unwrap();
            }
            w.execute("COMMIT", &[]).unwrap();
            k.set(k.get() + 1);
            return;
        }
        for _ in 0..n {
            if sqlite {
                let mut st = c.prepare(&sql).unwrap();
                let _ = st.query_map([], |r| Ok(format!("{:?}", r.get_ref(0).unwrap()))).unwrap().count();
            } else if fresh {
                // A new text every run: parsed and planned each time.
                k.set(k.get() + 1);
                db.query(&format!("{sql} -- {}", k.get()), &[]).unwrap();
            } else {
                db.query(&sql, &[]).unwrap();
            }
        }
    };
    run(2);
    let h = unsafe { OpenThread(0x1F03FF, 0, GetCurrentThreadId()) } as usize;
    let stop = Arc::new(AtomicBool::new(false));
    let s2 = stop.clone();
    let sampler = std::thread::spawn(move || {
        // Room for every sample made first: growing the vector while the main thread is
        // suspended could wait forever on the heap lock that thread holds.
        let mut rips: Vec<u64> = Vec::with_capacity(4_000_000);
        let mut ctx = Box::new(Ctx([0; 1232]));
        while !s2.load(Ordering::Relaxed) {
            let t = Instant::now();
            while t.elapsed() < Duration::from_micros(100) {
                std::hint::spin_loop();
            }
            unsafe {
                if SuspendThread(h as isize) == u32::MAX {
                    continue;
                }
                // ContextFlags at 0x30: CONTEXT_CONTROL
                ctx.0[0x30..0x34].copy_from_slice(&0x0010_0001u32.to_le_bytes());
                if SAMPLING.load(Ordering::Relaxed) && GetThreadContext(h as isize, ctx.0.as_mut_ptr() as *mut c_void) != 0 {
                    if rips.len() < rips.capacity() {
                        rips.push(u64::from_le_bytes(ctx.0[0xF8..0x100].try_into().unwrap()));
                    }
                }
                ResumeThread(h as isize);
            }
        }
        rips
    });
    let t = Instant::now();
    run(iters);
    let el = t.elapsed();
    stop.store(true, Ordering::Relaxed);
    let rips = sampler.join().unwrap();
    println!("{} runs in {:.1} ms ({:.2} ms each), {} samples", iters, el.as_secs_f64() * 1e3, el.as_secs_f64() * 1e3 / iters as f64, rips.len());
    unsafe {
        SymSetOptions(0x2 | 0x10 | 0x40); // UNDNAME | LOAD_LINES | LOAD_ANYTHING
        let dir = format!("{}\0", std::env::current_exe().unwrap().parent().unwrap().display());
        let ok = SymInitialize(GetCurrentProcess(), dir.as_ptr(), 1);
        let exe = format!("{}\0", std::env::current_exe().unwrap().display());
        let b = SymLoadModuleEx(GetCurrentProcess(), 0, exe.as_ptr(), std::ptr::null(), GetModuleHandleA(std::ptr::null()) as u64, 0, std::ptr::null(), 0);
        println!("SymInitialize {ok}, load {b:x} {}", GetLastError());
        for size in [0x690u32, 0x688, 0x6a0, 0x590, 0x248] {
            let mut m = vec![0u64; 512];
            let p = m.as_mut_ptr() as *mut u8;
            *(p as *mut u32) = size;
            let r = SymGetModuleInfo64(GetCurrentProcess(), b, p as *mut c_void);
            if r != 0 {
                let symtype = *(p.add(32) as *const u32);
                let pdb = CStr::from_ptr(p.add(580) as *const i8).to_string_lossy().into_owned();
                println!("module info size {size:x}: symtype {symtype}, pdb {pdb}");
                break;
            } else {
                println!("module info size {size:x}: err {}", GetLastError());
            }
        }
    }
    let mut by_fn: HashMap<String, usize> = HashMap::new();
    let mut by_line: HashMap<String, usize> = HashMap::new();
    let mut cache: HashMap<u64, (String, String)> = HashMap::new();
    for &rip in &rips {
        let (f, l) = cache
            .entry(rip)
            .or_insert_with(|| unsafe {
                let mut buf = [0u64; (88 + 512) / 8 + 1];
                let info = buf.as_mut_ptr() as *mut u8;
                *(info as *mut u32) = 88;
                *(info.add(80) as *mut u32) = 500;
                let mut d = 0u64;
                let name = if SymFromAddr(GetCurrentProcess(), rip, &mut d, info as *mut c_void) != 0 {
                    CStr::from_ptr(info.add(84) as *const i8).to_string_lossy().into_owned()
                } else {
                    let mut m: isize = 0;
                    let mut nb = [0u8; 260];
                    if GetModuleHandleExA(4 | 2, rip as *const u8, &mut m) != 0 {
                        let n = GetModuleFileNameA(m, nb.as_mut_ptr(), 260) as usize;
                        let s = String::from_utf8_lossy(&nb[..n]).into_owned();
                        format!("[{}]", s.rsplit('\\').next().unwrap_or(""))
                    } else {
                        format!("?{rip:x}")
                    }
                };
                let mut line = [0u64; 5];
                let lp = line.as_mut_ptr() as *mut u8;
                *(lp as *mut u32) = 40;
                let mut d2 = 0u32;
                let l = if SymGetLineFromAddr64(GetCurrentProcess(), rip, &mut d2, lp as *mut c_void) != 0 {
                    let file = CStr::from_ptr(*(lp.add(24) as *const *const i8)).to_string_lossy().into_owned();
                    let short = file.rsplit(['\\', '/']).take(2).collect::<Vec<_>>().into_iter().rev().collect::<Vec<_>>().join("/");
                    format!("{short}:{}", *(lp.add(16) as *const u32))
                } else {
                    name.clone()
                };
                (name, l)
            })
            .clone();
        *by_fn.entry(f).or_default() += 1;
        *by_line.entry(l).or_default() += 1;
    }
    let total = rips.len().max(1) as f64;
    let mut v: Vec<_> = by_fn.into_iter().collect();
    v.sort_by(|a, b| b.1.cmp(&a.1));
    println!("--- by function");
    for (f, n) in v.iter().take(25) {
        println!("{:5.1}%  {}", *n as f64 * 100.0 / total, f);
    }
    let mut v: Vec<_> = by_line.into_iter().collect();
    v.sort_by(|a, b| b.1.cmp(&a.1));
    println!("--- by source line");
    for (f, n) in v.iter().take(45) {
        println!("{:5.1}%  {}", *n as f64 * 100.0 / total, f);
    }
}
