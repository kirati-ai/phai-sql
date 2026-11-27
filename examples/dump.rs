//! Shows what phai-database reads from a SQLite or .phdb file, without SQLite:
//! `cargo run --release --example dump -- shop.db [rows per table]`

use phai_database::Database;

fn main() {
    let mut args = std::env::args().skip(1);
    let Some(path) = args.next() else {
        eprintln!("usage: dump <file.db | file.phdb> [rows per table, default 5]");
        std::process::exit(2);
    };
    let show: usize = args.next().and_then(|n| n.parse().ok()).unwrap_or(5);
    let started = std::time::Instant::now();
    let db = match Database::open(&path) {
        Ok(db) => db,
        Err(e) => {
            eprintln!("{path}: {e}");
            std::process::exit(1);
        }
    };
    let h = db.header();
    println!(
        "{path}: page size {}, encoding {:?}, {} mode{}, SQLite {}.{}.{}",
        h.page_size,
        h.text_encoding,
        if h.wal() { "WAL" } else { "journal" },
        if h.is_phai() { ", marked as Phai's" } else { "" },
        h.sqlite_version / 1_000_000,
        h.sqlite_version / 1000 % 1000,
        h.sqlite_version % 1000
    );
    for t in db.tables() {
        let cols: Vec<String> = t.columns.iter().map(|c| if c.decl_type.is_empty() { c.name.clone() } else { format!("{} {}", c.name, c.decl_type) }).collect();
        println!("\ntable {} ({})", t.name, cols.join(", "));
        if let Some(why) = &t.unsupported {
            println!("  not read: {why}");
            continue;
        }
        let mut count = 0usize;
        match db.rows(&t.name) {
            Ok(rows) => {
                for r in rows {
                    match r {
                        Ok(r) => {
                            if count < show {
                                let vals: Vec<String> = r.values.iter().map(|v| {
                                    let s = v.to_string();
                                    if s.chars().count() > 40 { format!("{}…", s.chars().take(40).collect::<String>()) } else { s }
                                }).collect();
                                println!("  {}", vals.join(" | "));
                            }
                            count += 1;
                        }
                        Err(e) => {
                            println!("  stopped: {e}");
                            break;
                        }
                    }
                }
                println!("  {count} rows");
            }
            Err(e) => println!("  not read: {e}"),
        }
    }
    for i in db.indexes() {
        let n = db.index_entries(&i.name).map(|e| e.count()).unwrap_or(0);
        println!("\nindex {} on {}: {n} entries", i.name, i.table);
    }
    for v in db.views() {
        println!("\nview {}", v.name);
    }
    println!("\nread in {:.1} ms", started.elapsed().as_secs_f64() * 1000.0);
}
