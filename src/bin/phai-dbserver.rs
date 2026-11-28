//! phai-dbserver: a folder of .phdb files served to MySQL's clients.
//!
//! ```text
//! phai-dbserver <folder> [--listen 127.0.0.1:3306] [--max-connections 64] [--log]
//! phai-dbserver <folder> --grant <user> <database> <table>   (an ai / guest user may read it)
//! phai-dbserver <folder> --set-password <user> [--role owner|ai|guest]
//!     (the password from PHAI_PASSWORD, or the first line of stdin)
//! ```
//!
//! It listens on 127.0.0.1 unless told otherwise. There is no TLS yet: keep it on this computer,
//! or reach it over a VPN, never from the internet.

use std::io::BufRead;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let Some(dir) = args.get(1).filter(|a| !a.starts_with("--")) else {
        eprintln!("usage: phai-dbserver <folder> [--listen 127.0.0.1:3306] [--max-connections 64]\n       phai-dbserver <folder> --set-password <user>");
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
        if !cfg.addr.ip().is_loopback() {
            eprintln!("warning: listening on {} lets other computers in, and there is no TLS yet: use a VPN", cfg.addr);
        }
    }
    cfg.log = args.iter().any(|a| a == "--log");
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
    println!("phai-dbserver {} serving {} on {}", phai_sql::server::VERSION, dir, server.local_addr().map(|a| a.to_string()).unwrap_or_default());
    if let Err(e) = server.run() {
        eprintln!("{e}");
        std::process::exit(1);
    }
}
