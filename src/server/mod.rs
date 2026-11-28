//! Stage 5: phai-dbserver, a server speaking MySQL's client/server protocol over a folder of
//! `.phdb` files. Each file is one database (`USE shop` opens `shop.phdb`); users are in
//! `_users.phdb` (see auth.rs). MySQL's clients (the `mysql` command, PHP's mysqli and PDO,
//! HeidiSQL, DBeaver) log in, list, query and change rows.
//!
//! What it does:
//! - the handshake v10 and `caching_sha2_password` (its fast path, see auth.rs)
//! - COM_QUERY (text result sets), COM_STMT_PREPARE / EXECUTE / CLOSE / RESET / SEND_LONG_DATA
//!   (binary result sets), COM_INIT_DB, COM_PING, COM_QUIT, COM_RESET_CONNECTION
//! - MySQL's SQL rewritten as docs/dialect.md says (mysql.rs), and the session's own statements
//!   (SET, USE, SHOW, SELECT @@variable) answered here (session.rs)
//!
//! Safe by default (docs/blueprint.md, stage 5): it listens on 127.0.0.1 unless told otherwise;
//! packets are capped (64 KB before the password is checked, 64 MB after); connections are
//! limited, each with a deadline for logging in and an idle timeout; a wrong password costs a
//! second. Not yet: TLS (so the password's proof travels in the clear; use it on this computer
//! or over a VPN only).

mod auth;
mod groupby;
mod infoschema;
mod showcreate;
mod mysql;
mod proto;
mod session;

use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

pub use auth::{grant, set_password, set_user, UserRole};

/// The version string clients see: it names the engine, and the guide never calls it MySQL.
pub const VERSION: &str = "8.0.0-phai-sql-0.1";

/// How a server runs.
#[derive(Clone, Debug)]
pub struct Config {
    /// The folder of `.phdb` files served.
    pub dir: PathBuf,
    /// Where it listens (127.0.0.1 by default).
    pub addr: SocketAddr,
    pub max_connections: usize,
    /// Time to finish logging in.
    pub login_timeout: Duration,
    /// A connection idle this long is closed (MySQL's wait_timeout, 8 hours).
    pub idle_timeout: Duration,
}

impl Config {
    pub fn new(dir: impl Into<PathBuf>) -> Config {
        Config {
            dir: dir.into(),
            addr: SocketAddr::from(([127, 0, 0, 1], 3306)),
            max_connections: 64,
            login_timeout: Duration::from_secs(10),
            idle_timeout: Duration::from_secs(8 * 3600),
        }
    }
}

/// A server listening, not yet accepting.
pub struct Server {
    listener: TcpListener,
    cfg: Arc<Config>,
    open: Arc<AtomicUsize>,
    next_id: Arc<AtomicU32>,
}

impl Server {
    pub fn bind(cfg: Config) -> std::io::Result<Server> {
        if !cfg.dir.is_dir() {
            return Err(std::io::Error::new(std::io::ErrorKind::NotFound, format!("{} is not a folder", cfg.dir.display())));
        }
        let listener = TcpListener::bind(cfg.addr)?;
        Ok(Server { listener, cfg: Arc::new(cfg), open: Arc::new(AtomicUsize::new(0)), next_id: Arc::new(AtomicU32::new(1)) })
    }

    pub fn local_addr(&self) -> std::io::Result<SocketAddr> {
        self.listener.local_addr()
    }

    /// Accepts connections until the listener fails, each on a thread of its own.
    pub fn run(self) -> std::io::Result<()> {
        for stream in self.listener.incoming() {
            let stream = match stream {
                Ok(s) => s,
                Err(_) => continue,
            };
            let id = self.next_id.fetch_add(1, Ordering::Relaxed);
            if self.open.fetch_add(1, Ordering::SeqCst) >= self.cfg.max_connections {
                self.open.fetch_sub(1, Ordering::SeqCst);
                refuse(stream, id);
                continue;
            }
            let (cfg, open) = (self.cfg.clone(), self.open.clone());
            std::thread::spawn(move || {
                let _ = session::serve(stream, &cfg, id);
                open.fetch_sub(1, Ordering::SeqCst);
            });
        }
        Ok(())
    }
}

/// Too many connections: MySQL's error 1040, before the handshake.
fn refuse(stream: TcpStream, _id: u32) {
    let mut c = proto::Conn::new(stream);
    let _ = c.write(&proto::err_packet(1040, "08004", "Too many connections"));
    let _ = c.flush();
}

/// For the fuzzer (fuzz/fuzz_targets/mysql.rs): untrusted bytes through what a client's packets
/// reach first, the SQL rewrite and the binary parameters. Errors are fine; a panic is a bug.
#[doc(hidden)]
pub fn fuzz_input(data: &[u8]) {
    let Some((&which, rest)) = data.split_first() else { return };
    if which & 1 == 0 {
        let sql = String::from_utf8_lossy(rest);
        if let Ok(toks) = mysql::tokens(&sql) {
            for st in mysql::split(toks) {
                let _ = mysql::params(&st);
                let cx = mysql::Ctx { db: Some("db"), user: "u", conn_id: 1, last_id: 0, version: VERSION, write: false };
                let _ = mysql::translate(st, &cx);
            }
        }
    } else {
        let mut r = proto::Reader::new(rest);
        while r.left() >= 2 {
            let (Ok(ty), Ok(flag)) = (r.u8(), r.u8()) else { return };
            if proto::binary_param(&mut r, ty, flag & 0x80 != 0).is_err() {
                return;
            }
        }
    }
}
