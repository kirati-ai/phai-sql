//! phai-sql-server (PhaiSQL Server): a folder of .phdb files served to MySQL's clients.
//!
//! ```text
//! phai-sql-server --version
//! phai-sql-server <folder> [--listen 127.0.0.1:3306] [--socket <path>] [--max-connections 64] [--log] [--time-zone +07:00]
//!     (--socket: a unix socket as well, for clients on this computer, as PHP's "localhost"; not on Windows)
//!     [--tls-cert <cert.pem> --tls-key <key.pem>] [--tls-pfx <file.pfx>] [--require-tls]
//!     (--tls-cert/--tls-key: TLS from PEM files on every system, rustls with RustCrypto;
//!      --tls-pfx: Windows' SChannel, the PFX's password from PHAI_TLS_PASSWORD)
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
    if let Some(z) = flag("--time-zone") {
        cfg.time_zone = phai_sql::server::parse_time_zone(&z).unwrap_or_else(|| {
            eprintln!("--time-zone {z}: an offset such as +07:00 (or UTC)");
            std::process::exit(2);
        });
    }
    if let Some(n) = flag("--max-connections").and_then(|n| n.parse().ok()) {
        cfg.max_connections = n;
    }
    let server = match phai_sql::server::Server::bind(cfg) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    };
    let also = socket.map(|p| format!(" and {}", p.display())).unwrap_or_default();
    println!("{} {} serving {} on {}{also}", phai_sql::server::PRODUCT, phai_sql::server::PRODUCT_VERSION, dir, server.local_addr().map(|a| a.to_string()).unwrap_or_default());
    if let Err(e) = server.run() {
        eprintln!("{e}");
        std::process::exit(1);
    }
}
