//! phai-sql-server (PhaiSQL Server): a folder of .phdb files served to MySQL's clients.
//!
//! ```text
//! phai-sql-server --version
//! phai-sql-server <folder> [--listen 127.0.0.1:3306] [--socket <path>] [--max-connections 64] [--log] [--time-zone +07:00]
//!     (--socket: a unix socket as well, for clients on this computer, as PHP's "localhost"; not on Windows)
//!     [--tls-cert <cert.pem> --tls-key <key.pem>] [--tls-pfx <file.pfx>] [--require-tls]
//!     (--tls-cert/--tls-key: TLS from PEM files on every system, rustls with RustCrypto;
//!      --tls-pfx: Windows' SChannel, the PFX's password from PHAI_TLS_PASSWORD)
//! phai-sql-server <folder> --import <database> <dump.sql> [--time-zone +07:00]   (a MySQL / MariaDB script)
//! phai-sql-server <folder> --grant <user> <database> <table>   (an ai / guest user may read it)
//! phai-sql-server <folder> --set-password <user> [--role owner|ai|guest]
//!     (the password from PHAI_PASSWORD, or the first line of stdin)
//! ```
//!
//! It listens on 127.0.0.1 unless told otherwise. Without --tls-pfx there is no TLS: keep it on
//! this computer, or reach it over a VPN.

use std::io::BufRead;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--version" || a == "-V") {
        println!("{} {} (phai-sql-server; MySQL protocol, reported as {})", phai_sql::server::PRODUCT, phai_sql::server::PRODUCT_VERSION, phai_sql::server::VERSION);
        return;
    }
    let Some(dir) = args.get(1).filter(|a| !a.starts_with("--")) else {
        eprintln!("usage: phai-sql-server <folder> [--listen 127.0.0.1:3306] [--socket <path>] [--max-connections 64]\n       phai-sql-server <folder> --set-password <user>");
        std::process::exit(2);
    };
    let flag = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned();
    if let Some(i) = args.iter().position(|a| a == "--grant") {
        let (Some(user), Some(db), Some(table)) = (args.get(i + 1), args.get(i + 2), args.get(i + 3)) else {
            eprintln!("--grant <user> <database> <table>");
            std::process::exit(2);
        };
        if let Err(e) = phai_sql::server::grant(std::path::Path::new(dir), user, db, table) {
            eprintln!("{e}");
            std::process::exit(1);
        }
        println!("{user} may read {db}.{table}");
        return;
    }
    if let Some(i) = args.iter().position(|a| a == "--import") {
        import(dir, args.get(i + 1), args.get(i + 2), flag("--time-zone"));
        return;
    }
    if let Some(user) = flag("--set-password") {
        let password = std::env::var("PHAI_PASSWORD").ok().unwrap_or_else(|| {
            eprint!("password for {user}: ");
            let mut line = String::new();
            let _ = std::io::stdin().lock().read_line(&mut line);
            line.trim_end_matches(['\r', '\n']).to_string()
        });
        let role = match flag("--role") {
            Some(r) => match phai_sql::server::UserRole::parse(&r) {
                Some(r) => Some(r),
                None => {
                    eprintln!("--role {r}: owner, ai or guest");
                    std::process::exit(2);
                }
            },
            None => None,
        };
        match phai_sql::server::set_user(std::path::Path::new(dir), &user, &password, role) {
            Ok(()) => println!("{user}: password set"),
            Err(e) => {
                eprintln!("{e}");
                std::process::exit(1);
            }
        }
        return;
    }
    let mut cfg = phai_sql::server::Config::new(dir);
    if let Some(a) = flag("--listen") {
        cfg.addr = a.parse().unwrap_or_else(|e| {
            eprintln!("--listen {a}: {e}");
            std::process::exit(2);
        });
    }
    if let Some(p) = flag("--socket") {
        if cfg!(not(unix)) {
            eprintln!("--socket {p}: a unix socket is for Linux and other unixes; here use --listen");
            std::process::exit(2);
        }
        cfg.socket = Some(std::path::PathBuf::from(p));
    }
    let socket = cfg.socket.clone();
    match (flag("--tls-cert"), flag("--tls-key")) {
        (Some(cert), Some(key)) => match phai_sql::server::pem_tls::Identity::from_pem_files(std::path::Path::new(&cert), std::path::Path::new(&key)) {
            Ok(id) => cfg.pem_tls = Some(std::sync::Arc::new(id)),
            Err(e) => {
                eprintln!("--tls-cert {cert} --tls-key {key}: {e}");
                std::process::exit(2);
            }
        },
        (None, None) => {}
        _ => {
            eprintln!("--tls-cert and --tls-key go together");
            std::process::exit(2);
        }
    }
    if let Some(pfx) = flag("--tls-pfx") {
        #[cfg(windows)]
        {
            let pw = std::env::var("PHAI_TLS_PASSWORD").unwrap_or_default();
            match phai_sql::server::tls::Identity::from_pfx_file(std::path::Path::new(&pfx), &pw) {
                Ok(id) => cfg.tls = Some(std::sync::Arc::new(id)),
                Err(e) => {
                    eprintln!("--tls-pfx {pfx}: {e}");
                    std::process::exit(2);
                }
            }
        }
        #[cfg(not(windows))]
        {
            eprintln!("--tls-pfx {pfx}: a PFX is for Windows (SChannel); here use --tls-cert and --tls-key (PEM)");
            std::process::exit(2);
        }
    }
    cfg.require_tls = args.iter().any(|a| a == "--require-tls");
    #[cfg(windows)]
    let has_tls = cfg.pem_tls.is_some() || cfg.tls.is_some();
    #[cfg(not(windows))]
    let has_tls = cfg.pem_tls.is_some();
    if cfg.require_tls && !has_tls {
        eprintln!("--require-tls needs --tls-cert and --tls-key (or --tls-pfx on Windows)");
        std::process::exit(2);
    }
    if !cfg.addr.ip().is_loopback() && !cfg.require_tls {
        eprintln!("warning: listening on {} lets other computers in; without --require-tls their passwords and data may cross the network unencrypted", cfg.addr);
    }
    cfg.log = args.iter().any(|a| a == "--log");
    // The zone new databases are given (each keeps its own in its file) and older files are
    // served in: the computer's unless told another.
    cfg.time_zone = match flag("--time-zone") {
        Some(z) => phai_sql::server::parse_time_zone(&z).unwrap_or_else(|| {
            eprintln!("--time-zone {z}: an offset such as +07:00 (or UTC)");
            std::process::exit(2);
        }),
        None => phai_sql::server::system_time_zone(),
    };
    if let Some(n) = flag("--max-connections").and_then(|n| n.parse().ok()) {
        cfg.max_connections = n;
    }
    let zone = cfg.time_zone;
    let server = match phai_sql::server::Server::bind(cfg) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    };
    // Where it listens, written down for the programs on this computer that connect to it
    // (phai_sql::server::running); taken away again when the server ends.
    let _announced = server.local_addr().ok().map(|a| phai_sql::server::announce(a, std::path::Path::new(dir)));
    let also = socket.map(|p| format!(" and {}", p.display())).unwrap_or_default();
    println!("{} {} serving {} on {}{also}; new databases kept in {}", phai_sql::server::PRODUCT, phai_sql::server::PRODUCT_VERSION, dir, server.local_addr().map(|a| a.to_string()).unwrap_or_default(), phai_sql::server::time_zone_text(zone));
    if let Err(e) = server.run() {
        eprintln!("{e}");
        std::process::exit(1);
    }
}

/// `--import <database> <dump.sql>`: a MySQL or MariaDB script (mysqldump's, phpMyAdmin's) into
/// the folder's database of that name, made if it isn't there (in WAL mode, as CREATE DATABASE
/// makes one), all of it or nothing (phai_sql::server::import_mysql).
fn import(dir: &str, name: Option<&String>, file: Option<&String>, zone: Option<String>) {
    let (Some(name), Some(file)) = (name, file) else {
        eprintln!("--import <database> <dump.sql> [--time-zone +07:00]");
        std::process::exit(2);
    };
    let zone = match zone {
        Some(z) => Some(phai_sql::server::parse_time_zone(&z).unwrap_or_else(|| {
            eprintln!("--time-zone {z}: an offset such as +07:00 (or UTC)");
            std::process::exit(2);
        })),
        None => None,
    };
    if name.is_empty() || name.starts_with(['_', '.']) || !name.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '-' || ('\u{0e00}'..='\u{0e7f}').contains(&c)) {
        eprintln!("{name}: a database name is letters, digits, _ and -");
        std::process::exit(2);
    }
    let script = match std::fs::read(file).map(String::from_utf8) {
        Ok(Ok(s)) => s,
        Ok(Err(_)) => {
            eprintln!("{file}: not UTF-8 text (export it as utf8mb4)");
            std::process::exit(1);
        }
        Err(e) => {
            eprintln!("{file}: {e}");
            std::process::exit(1);
        }
    };
    let path = std::path::Path::new(dir).join(format!("{name}.phdb"));
    let made = !path.exists();
    let db = if made {
        phai_sql::Database::create(&path).and_then(|d| d.execute("PRAGMA journal_mode = WAL", &[]).map(|_| d))
    } else {
        phai_sql::Database::open_writable(&path)
    };
    let db = db.unwrap_or_else(|e| {
        eprintln!("{}: {e}", path.display());
        std::process::exit(1);
    });
    // The zone the file is served in: a new database is given the one named, else the
    // computer's; one there already keeps its own (a zone named that differs is refused).
    let own = phai_sql::server::database_time_zone(&db);
    let zone = match (made, own, zone) {
        (false, Some(o), Some(z)) if o != z => {
            eprintln!("{name} is kept in {}; --time-zone {} would put rows in another zone", phai_sql::server::time_zone_text(o), phai_sql::server::time_zone_text(z));
            std::process::exit(2);
        }
        (false, Some(o), _) => o,
        (_, _, z) => z.unwrap_or_else(phai_sql::server::system_time_zone),
    };
    if made {
        if let Err(e) = phai_sql::server::set_database_time_zone(&db, zone) {
            eprintln!("{}: {e}", path.display());
            std::process::exit(1);
        }
    }
    let started = std::time::Instant::now();
    match phai_sql::server::import_mysql(&db, &script, zone) {
        Ok(r) => {
            println!("{name}: {} statements, {} tables made, in {:.1} s", r.statements, r.tables.len(), started.elapsed().as_secs_f64());
            for s in &r.skipped {
                println!("  left out: {s}");
            }
            if r.foreign_key_problems > 0 {
                println!("  {} rows point at nothing through a foreign key (PRAGMA foreign_key_check)", r.foreign_key_problems);
            }
        }
        Err(e) => {
            eprintln!("{file}: {e}; nothing was imported");
            drop(db);
            if made {
                for ext in ["", "-wal", "-shm", "-journal"] {
                    let _ = std::fs::remove_file(format!("{}{ext}", path.display()));
                }
            }
            std::process::exit(1);
        }
    }
}
