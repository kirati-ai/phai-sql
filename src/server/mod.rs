//! Stage 5: phai-sql-server, a server speaking MySQL's client/server protocol over a folder of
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
//! second. TLS when it has a certificate (SChannel with a PFX on Windows, rustls with PEM files
//! anywhere); `require_tls` refuses a connection without it, except a unix socket. What a
//! stranger may send and how much: docs/cert/server.md.

mod alter;
mod auth;
mod users;
#[cfg(windows)]
pub mod tls;
pub mod pem_tls;
mod groupby;
mod import;
mod infoschema;
mod inuse;
mod keys;
mod showcreate;
mod mysql;
mod origin;
mod proto;
pub mod running;
mod session;

use std::net::{SocketAddr, TcpListener};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

pub use auth::{grant, set_password, set_user, UserRole};
pub use import::{convert_mysql, import_mysql, ImportError, ImportReport};
pub use running::{announce, running, Running};

/// What SHOW GLOBAL STATUS reports, counted by the server since it started.
pub(crate) mod stats {
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::OnceLock;
    use std::time::Instant;

    pub(crate) static CONNECTIONS: AtomicU64 = AtomicU64::new(0);
    pub(crate) static OPEN: AtomicU64 = AtomicU64::new(0);
    pub(crate) static MAX_OPEN: AtomicU64 = AtomicU64::new(0);
    pub(crate) static ABORTED_CONNECTS: AtomicU64 = AtomicU64::new(0);
    pub(crate) static QUESTIONS: AtomicU64 = AtomicU64::new(0);
    pub(crate) static BYTES_RECEIVED: AtomicU64 = AtomicU64::new(0);
    pub(crate) static BYTES_SENT: AtomicU64 = AtomicU64::new(0);
    /// SELECT statements run (Com_select).
    pub(crate) static COM_SELECT: AtomicU64 = AtomicU64::new(0);
    /// Statements that took longer than long_query_time (Slow_queries).
    pub(crate) static SLOW_QUERIES: AtomicU64 = AtomicU64::new(0);
    /// Connection threads that took longer than slow_launch_time to start (Slow_launch_threads).
    pub(crate) static SLOW_LAUNCHES: AtomicU64 = AtomicU64::new(0);
    /// slow_launch_time, in seconds.
    pub(crate) const SLOW_LAUNCH_SECS: u64 = 2;
    /// Database files opened by sessions (Opened_tables), and open now (Open_files).
    pub(crate) static OPENED: AtomicU64 = AtomicU64::new(0);
    pub(crate) static OPEN_FILES: AtomicU64 = AtomicU64::new(0);

    /// A database file a session holds open: counted while it lives.
    pub(crate) struct OpenFile;

    impl OpenFile {
        pub(crate) fn new() -> OpenFile {
            add(&OPENED, 1);
            add(&OPEN_FILES, 1);
            OpenFile
        }
    }

    impl Drop for OpenFile {
        fn drop(&mut self) {
            OPEN_FILES.fetch_sub(1, Ordering::Relaxed);
        }
    }
    pub(crate) static STARTED: OnceLock<Instant> = OnceLock::new();

    pub(crate) fn add(c: &AtomicU64, n: u64) {
        c.fetch_add(n, Ordering::Relaxed);
    }

    pub(crate) fn get(c: &AtomicU64) -> u64 {
        c.load(Ordering::Relaxed)
    }

    pub(crate) fn uptime() -> u64 {
        STARTED.get().map_or(0, |s| s.elapsed().as_secs())
    }
}

/// The version string clients see: it names the engine, and the guide never calls it MySQL.
/// 8.0.27: the MySQL 8.0 whose clients (mysql, mysqldump) the tests run with. A client picks its
/// syntax by this number (phpMyAdmin's CREATE USER ... IDENTIFIED WITH ... BY needs 8.0.11 or
/// later; below it, it falls back to PASSWORD(), which 8.0 has no more).
pub const VERSION: &str = concat!("8.0.27-PhaiSQL-", env!("CARGO_PKG_VERSION"));

/// The server's name as people see it (the program is `phai-sql-server`).
pub const PRODUCT: &str = "PhaiSQL Server";

/// The server's own version: phai-sql's (Cargo.toml).
pub const PRODUCT_VERSION: &str = env!("CARGO_PKG_VERSION");

/// How a server runs.
#[derive(Clone, Debug)]
pub struct Config {
    /// The folder of `.phdb` files served.
    pub dir: PathBuf,
    /// Where it listens (127.0.0.1 by default).
    pub addr: SocketAddr,
    /// A unix socket it listens on as well (`--socket`; MySQL's `socket`), for clients on this
    /// computer: PHP's `localhost`. Unix only.
    pub socket: Option<PathBuf>,
    pub max_connections: usize,
    /// Time to finish logging in.
    pub login_timeout: Duration,
    /// A connection idle this long is closed (MySQL's wait_timeout, 8 hours).
    pub idle_timeout: Duration,
    /// Each statement and each error written to stderr (`--log`), to see what a client asks.
    pub log: bool,
    /// The certificate offered for TLS (Windows' SChannel); without one, no TLS is offered.
    #[cfg(windows)]
    pub tls: Option<Arc<tls::Identity>>,
    /// The certificate offered for TLS from PEM files (rustls with RustCrypto, every system;
    /// `--tls-cert` / `--tls-key`). Taken before `tls` when both are given.
    pub pem_tls: Option<Arc<pem_tls::Identity>>,
    /// A login not inside TLS is refused (MySQL's require_secure_transport).
    pub require_tls: bool,
    /// The server's time zone, seconds east of UTC (`--time-zone +07:00`; phai-sql-server takes
    /// the computer's when not told, [`system_time_zone`]; UTC in `Config::new`). A database
    /// made through the server is given it as its own zone ([`database_time_zone`]), kept in the
    /// file; a connection works in its database's own zone, else in this one: NOW(),
    /// CURRENT_TIMESTAMP and DEFAULT CURRENT_TIMESTAMP give its local time, and a TIMESTAMP is
    /// kept as written in it. `SET time_zone` may name that zone only (docs/dialect.md, 19).
    pub time_zone: i32,
}

/// A time zone written as MySQL's offsets are, `+07:00` or `-3:30` (MySQL's range, -13:59 to
/// +14:00), as seconds east of UTC; `UTC` too.
pub fn parse_time_zone(s: &str) -> Option<i32> {
    let s = s.trim().trim_matches('\'');
    if s.eq_ignore_ascii_case("UTC") {
        return Some(0);
    }
    let (sign, rest) = match s.as_bytes().first()? {
        b'+' => (1, &s[1..]),
        b'-' => (-1, &s[1..]),
        _ => return None,
    };
    let (h, m) = rest.split_once(':')?;
    if h.is_empty() || h.len() > 2 || m.len() != 2 || !h.bytes().chain(m.bytes()).all(|b| b.is_ascii_digit()) {
        return None;
    }
    let (h, m): (i32, i32) = (h.parse().ok()?, m.parse().ok()?);
    let secs = sign * (h * 3600 + m * 60);
    (m < 60 && (-(13 * 3600 + 59 * 60)..=14 * 3600).contains(&secs)).then_some(secs)
}

/// The computer's time zone now, as seconds east of UTC to the minute, within MySQL's range
/// (UTC when the system can't say). A new database is given it when the server isn't told
/// another (`--time-zone`). A zone with summer time gives the offset of the day it is asked.
pub fn system_time_zone() -> i32 {
    let s = crate::sql::datetime::local_offset_now().unwrap_or(0);
    let m = (s as f64 / 60.0).round() as i64 * 60;
    m.clamp(-(13 * 3600 + 59 * 60), 14 * 3600) as i32
}

/// Phai's own table in a database the server serves: its settings, one row each (today only
/// `time_zone`, the zone the database was made in, as `+07:00`). Hidden from MySQL's clients
/// (SHOW TABLES, information_schema, mysqldump, DROP DATABASE's count; a statement naming it is
/// answered as for a table that isn't there); in the file, any SQLite program reads it.
pub const SETTINGS_TABLE: &str = "_phai_settings";

/// Whether a table is SQLite's or Phai's own, not the user's: never shown to MySQL's clients.
pub fn is_internal_table(name: &str) -> bool {
    name.to_ascii_lowercase().starts_with("sqlite_") || name.eq_ignore_ascii_case(SETTINGS_TABLE)
}

/// A database's own time zone (seconds east of UTC), given when it was made; None when it has
/// none (made before 2026-12-06, or not through the server): the server's zone is its zone. It
/// goes with the file: another server serves it in the same zone.
pub fn database_time_zone(db: &crate::Database) -> Option<i32> {
    db.table(SETTINGS_TABLE)?;
    let r = db.query(&format!("SELECT value FROM {SETTINGS_TABLE} WHERE name = 'time_zone'"), &[]).ok()?;
    match r.rows.first()?.first()? {
        crate::Value::Text(z) => parse_time_zone(z),
        _ => None,
    }
}

/// Gives a database its own time zone (`zone` seconds east of UTC, to the minute, in MySQL's
/// range), kept in its SETTINGS_TABLE.
pub fn set_database_time_zone(db: &crate::Database, zone: i32) -> crate::Result<()> {
    if zone % 60 != 0 || !(-(13 * 3600 + 59 * 60)..=14 * 3600).contains(&zone) {
        return Err(crate::Error::Sql(format!("time zone {zone} s: whole minutes from -13:59 to +14:00")));
    }
    db.execute(&format!("CREATE TABLE IF NOT EXISTS {SETTINGS_TABLE} (name TEXT PRIMARY KEY NOT NULL, value TEXT NOT NULL)"), &[])?;
    db.execute(&format!("INSERT OR REPLACE INTO {SETTINGS_TABLE} (name, value) VALUES ('time_zone', ?1)"), &[crate::Value::Text(time_zone_text(zone))])?;
    Ok(())
}

/// A time zone as MySQL shows an offset: `+07:00`.
pub fn time_zone_text(secs: i32) -> String {
    let a = secs.unsigned_abs();
    format!("{}{:02}:{:02}", if secs < 0 { '-' } else { '+' }, a / 3600, a / 60 % 60)
}

impl Config {
    pub fn new(dir: impl Into<PathBuf>) -> Config {
        Config {
            dir: dir.into(),
            addr: SocketAddr::from(([127, 0, 0, 1], 3306)),
            socket: None,
            max_connections: 64,
            login_timeout: Duration::from_secs(10),
            idle_timeout: Duration::from_secs(8 * 3600),
            log: false,
            #[cfg(windows)]
            tls: None,
            pem_tls: None,
            require_tls: false,
            time_zone: 0,
        }
    }
}

/// A server listening, not yet accepting.
pub struct Server {
    listener: TcpListener,
    #[cfg(unix)]
    unix: Option<std::os::unix::net::UnixListener>,
    doors: Doors,
}

/// What every listener shares: how the server runs, and the connections counted.
#[derive(Clone)]
struct Doors {
    cfg: Arc<Config>,
    open: Arc<AtomicUsize>,
    next_id: Arc<AtomicU32>,
}

/// Listens on a unix socket at `path`, as MySQL does on its own: a socket left there by a server
/// that stopped is removed first (never another kind of file, never one a server still answers
/// on), and any user of this computer may connect (the password decides who gets in).
#[cfg(unix)]
fn bind_socket(path: &std::path::Path) -> std::io::Result<std::os::unix::net::UnixListener> {
    use std::os::unix::fs::{FileTypeExt, PermissionsExt};
    if let Ok(m) = std::fs::symlink_metadata(path) {
        if !m.file_type().is_socket() {
            return Err(std::io::Error::new(std::io::ErrorKind::AlreadyExists, format!("{} is there and is not a socket", path.display())));
        }
        if std::os::unix::net::UnixStream::connect(path).is_ok() {
            return Err(std::io::Error::new(std::io::ErrorKind::AddrInUse, format!("a server is already listening on {}", path.display())));
        }
        std::fs::remove_file(path)?;
    }
    let l = std::os::unix::net::UnixListener::bind(path)?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o777))?;
    Ok(l)
}

impl Server {
    pub fn bind(cfg: Config) -> std::io::Result<Server> {
        if !cfg.dir.is_dir() {
            return Err(std::io::Error::new(std::io::ErrorKind::NotFound, format!("{} is not a folder", cfg.dir.display())));
        }
        #[cfg(not(unix))]
        if cfg.socket.is_some() {
            return Err(std::io::Error::new(std::io::ErrorKind::Unsupported, "a unix socket (--socket) is for Linux and other unixes; here use --listen"));
        }
        let listener = TcpListener::bind(cfg.addr)?;
        #[cfg(unix)]
        let unix = match &cfg.socket {
            Some(p) => Some(bind_socket(p)?),
            None => None,
        };
        Ok(Server {
            listener,
            #[cfg(unix)]
            unix,
            doors: Doors { cfg: Arc::new(cfg), open: Arc::new(AtomicUsize::new(0)), next_id: Arc::new(AtomicU32::new(1)) },
        })
    }

    pub fn local_addr(&self) -> std::io::Result<SocketAddr> {
        self.listener.local_addr()
    }

    /// Accepts connections until the listener fails, each on a thread of its own.
    pub fn run(self) -> std::io::Result<()> {
        let _ = stats::STARTED.set(std::time::Instant::now());
        auth::warm_up();
        #[cfg(unix)]
        if let Some(unix) = self.unix {
            let doors = self.doors.clone();
            std::thread::spawn(move || {
                for stream in unix.incoming().flatten() {
                    doors.admit(session::Stream::Unix(stream));
                }
            });
        }
        for stream in self.listener.incoming().flatten() {
            self.doors.admit(session::Stream::Plain(stream));
        }
        Ok(())
    }
}

/// Each session's stack: deep enough for the nesting SQLite takes (an expression tree of 1000
/// levels, parentheses well beyond), where a statement deeper than the stack would be refused
/// (stack::check). Reserved, not used: only what a session reaches is ever committed.
pub const SESSION_STACK: usize = 64 << 20;

impl Doors {
    /// One connection accepted: served on a thread of its own, or refused when there are too many.
    fn admit(&self, stream: session::Stream) {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        if self.open.fetch_add(1, Ordering::SeqCst) >= self.cfg.max_connections {
            self.open.fetch_sub(1, Ordering::SeqCst);
            refuse(stream, id);
            return;
        }
        let (cfg, open) = (self.cfg.clone(), self.open.clone());
        stats::add(&stats::CONNECTIONS, 1);
        let now = stats::get(&stats::OPEN) + 1;
        stats::OPEN.store(now, Ordering::Relaxed);
        stats::MAX_OPEN.fetch_max(now, Ordering::Relaxed);
        let asked = std::time::Instant::now();
        // The slot is given back when the thread ends, however it ends (a panic too): a guard,
        // not a line after serve().
        struct Slot(std::sync::Arc<std::sync::atomic::AtomicUsize>);
        impl Drop for Slot {
            fn drop(&mut self) {
                self.0.fetch_sub(1, Ordering::SeqCst);
                stats::OPEN.fetch_sub(1, Ordering::Relaxed);
            }
        }
        let slot = Slot(open);
        let spawned = std::thread::Builder::new().stack_size(SESSION_STACK).spawn(move || {
            let _slot = slot;
            if asked.elapsed().as_secs() >= stats::SLOW_LAUNCH_SECS {
                stats::add(&stats::SLOW_LAUNCHES, 1);
            }
            let _ = session::serve(stream, &cfg, id);
        });
        // A thread that couldn't be made: its closure (and the slot in it) is dropped with the error.
        drop(spawned);
    }
}

/// Too many connections: MySQL's error 1040, before the handshake.
fn refuse(stream: session::Stream, _id: u32) {
    let mut c = proto::Conn::new(stream);
    let _ = c.write(&proto::err_packet(1040, "08004", "Too many connections"));
    let _ = c.flush();
}

/// For the fuzzer (fuzz/fuzz_targets/mysql.rs, tests/server_cert.rs): untrusted bytes through
/// what a client's packets reach first: the handshake response (first byte 2 mod 4), the SQL
/// rewrite (0 mod 4) and the binary parameters (odd). Errors are fine; a panic is a bug.
#[doc(hidden)]
pub fn fuzz_input(data: &[u8]) {
    let Some((&which, rest)) = data.split_first() else { return };
    if which & 3 == 2 {
        // A stranger's handshake response, before any password is checked.
        let _ = session::parse_response(rest);
    } else if which & 1 == 0 {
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
