//! One client connection: logging in, then its commands until it quits.

use std::collections::HashMap;
use std::io;
use std::net::TcpStream;
use std::path::PathBuf;

use super::proto::*;
use super::{auth, groupby, infoschema, inuse, keys, mysql, origin, showcreate, Config, VERSION};
use crate::database::Database;
use crate::error::Error;
use crate::schema::Affinity;
use crate::value::Value;

const COM_QUIT: u8 = 0x01;
const COM_INIT_DB: u8 = 0x02;
const COM_QUERY: u8 = 0x03;
const COM_FIELD_LIST: u8 = 0x04;
const COM_STATISTICS: u8 = 0x09;
const COM_PING: u8 = 0x0e;
const COM_STMT_PREPARE: u8 = 0x16;
const COM_STMT_EXECUTE: u8 = 0x17;
const COM_STMT_SEND_LONG_DATA: u8 = 0x18;
const COM_STMT_CLOSE: u8 = 0x19;
const COM_STMT_RESET: u8 = 0x1a;
const COM_SET_OPTION: u8 = 0x1b;
const COM_RESET_CONNECTION: u8 = 0x1f;

type C = Conn<Stream>;

/// The connection: plain TCP, inside TLS after the client's SSLRequest, or a unix socket.
pub(crate) enum Stream {
    Plain(TcpStream),
    /// A unix socket (`--socket`): only programs on this computer reach it, so it counts as a
    /// secure transport, as MySQL counts its own.
    #[cfg(unix)]
    Unix(std::os::unix::net::UnixStream),
    #[cfg(windows)]
    Tls(Box<super::tls::TlsStream<TcpStream>>),
    /// Inside TLS from PEM files (rustls).
    Pem(Box<super::pem_tls::TlsStream>),
    /// Only while the one becomes the other.
    Gone,
}

impl Stream {
    fn set_read_timeout(&self, d: std::time::Duration) -> io::Result<()> {
        match self {
            Stream::Plain(s) => s.set_read_timeout(Some(d)),
            #[cfg(unix)]
            Stream::Unix(s) => s.set_read_timeout(Some(d)),
            #[cfg(windows)]
            Stream::Tls(t) => t.get_ref().set_read_timeout(Some(d)),
            Stream::Pem(t) => t.get_ref().set_read_timeout(Some(d)),
            Stream::Gone => Err(io::Error::from(io::ErrorKind::NotConnected)),
        }
    }

    /// Before the first packet: no waiting to fill a TCP segment, and the time allowed to log in
    /// and to take what is written.
    fn prepare(&self, login: std::time::Duration) -> io::Result<()> {
        let write = Some(std::time::Duration::from_secs(60));
        match self {
            Stream::Plain(s) => {
                s.set_nodelay(true)?;
                s.set_write_timeout(write)?;
            }
            #[cfg(unix)]
            Stream::Unix(s) => s.set_write_timeout(write)?,
            _ => {}
        }
        self.set_read_timeout(login)
    }

    fn is_socket(&self) -> bool {
        #[cfg(unix)]
        return matches!(self, Stream::Unix(_));
        #[cfg(not(unix))]
        false
    }
}

impl io::Read for Stream {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        match self {
            Stream::Plain(s) => s.read(b),
            #[cfg(unix)]
            Stream::Unix(s) => s.read(b),
            #[cfg(windows)]
            Stream::Tls(t) => t.read(b),
            Stream::Pem(t) => t.read(b),
            Stream::Gone => Err(io::Error::from(io::ErrorKind::NotConnected)),
        }
    }
}

impl io::Write for Stream {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        match self {
            Stream::Plain(s) => s.write(b),
            #[cfg(unix)]
            Stream::Unix(s) => s.write(b),
            #[cfg(windows)]
            Stream::Tls(t) => t.write(b),
            Stream::Pem(t) => t.write(b),
            Stream::Gone => Err(io::Error::from(io::ErrorKind::NotConnected)),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        match self {
            Stream::Plain(s) => s.flush(),
            #[cfg(unix)]
            Stream::Unix(s) => s.flush(),
            #[cfg(windows)]
            Stream::Tls(t) => t.flush(),
            Stream::Pem(t) => t.flush(),
            Stream::Gone => Ok(()),
        }
    }
}

/// Whether a certificate is there to offer.
fn tls_offered(cfg: &Config) -> bool {
    #[cfg(windows)]
    return cfg.pem_tls.is_some() || cfg.tls.is_some();
    #[cfg(not(windows))]
    return cfg.pem_tls.is_some();
}

/// What a statement failed with, as MySQL reports it.
struct MyErr {
    code: u16,
    state: &'static str,
    msg: String,
}

impl MyErr {
    fn new(code: u16, state: &'static str, msg: impl Into<String>) -> MyErr {
        MyErr { code, state, msg: msg.into() }
    }
}

type R<T> = std::result::Result<T, MyErr>;

/// A phai-sql error as MySQL's error number, SQLSTATE and message (docs/dialect.md, 16).
fn mysql_error(e: &Error, db: Option<&str>) -> MyErr {
    let after = |m: &str, p: &str| m.strip_prefix(p).map(|s| s.trim().to_string());
    match e {
        Error::Sql(m) => {
            if let Some(t) = after(m, "no such table:") {
                return MyErr::new(1146, "42S02", format!("Table '{}.{t}' doesn't exist", db.unwrap_or("")));
            }
            if let Some(c) = after(m, "no such column:") {
                return MyErr::new(1054, "42S22", format!("Unknown column '{c}' in 'field list'"));
            }
            if let Some(k) = after(m, "UNIQUE constraint failed:") {
                return MyErr::new(1062, "23000", format!("Duplicate entry for key '{k}'"));
            }
            if let Some(c) = after(m, "NOT NULL constraint failed:") {
                let col = c.rsplit('.').next().unwrap_or(&c).to_string();
                return MyErr::new(1048, "23000", format!("Column '{col}' cannot be null"));
            }
            // A value refused by a DECIMAL column (mysqlfn.rs phai_store_decimal).
            if m.starts_with("Out of range value for column ") {
                return MyErr::new(1264, "22003", m.clone());
            }
            if m.starts_with("Incorrect decimal value: ") {
                return MyErr::new(1366, "HY000", m.clone());
            }
            if m == "Division by 0" {
                return MyErr::new(1365, "22012", "Division by 0");
            }
            if m.starts_with("FOREIGN KEY constraint failed") {
                return MyErr::new(1452, "23000", "Cannot add or update a child row: a foreign key constraint fails");
            }
            // The CHECKs the CREATE TABLE rewrite adds for MySQL's types (server/mysql.rs).
            if let Some(c) = after(m, "CHECK constraint failed:") {
                let c = c.trim_matches('"');
                if let Some(col) = c.strip_prefix("phai_len_") {
                    return MyErr::new(1406, "22001", format!("Data too long for column '{col}' at row 1"));
                }
                if let Some(col) = c.strip_prefix("phai_int_") {
                    return MyErr::new(1264, "22003", format!("Out of range value for column '{col}' at row 1 (or not an integer)"));
                }
                if let Some(col) = c.strip_prefix("phai_date_") {
                    return MyErr::new(1292, "22007", format!("Incorrect datetime value for column '{col}' at row 1"));
                }
                if let Some(col) = c.strip_prefix("phai_enum_") {
                    return MyErr::new(1265, "01000", format!("Data truncated for column '{col}' at row 1"));
                }
            }
            if let Some(c) = after(m, "CHECK constraint failed:") {
                return MyErr::new(3819, "HY000", format!("Check constraint '{c}' is violated."));
            }
            if m.starts_with("table ") && m.ends_with("already exists") {
                let name = m.trim_start_matches("table ").trim_end_matches("already exists").trim();
                return MyErr::new(1050, "42S01", format!("Table '{name}' already exists"));
            }
            if m.contains("syntax error") || m.starts_with("incomplete input") || m.starts_with("unterminated") {
                return MyErr::new(1064, "42000", format!("You have an error in your SQL syntax: {m}"));
            }
            MyErr::new(1105, "HY000", m.clone())
        }
        Error::NoSuchTable(t) => MyErr::new(1146, "42S02", format!("Table '{}.{t}' doesn't exist", db.unwrap_or(""))),
        Error::Busy(_) => MyErr::new(1205, "HY000", "Lock wait timeout exceeded; try restarting transaction"),
        Error::Unsupported(m) => MyErr::new(1235, "42000", format!("phai-sql doesn't support this yet: {m}")),
        other => MyErr::new(1105, "HY000", other.to_string()),
    }
}

enum PrepKind {
    /// Single non-RETURNING INSERT / REPLACE / UPDATE / DELETE (not touching sqlite_sequence).
    FastDml { is_update: bool },
    /// Single non-virtual SELECT / WITH, parsed once at PREPARE time.
    FastSelect {
        tableless: bool,
        sel: Box<crate::sql::ast::Select>,
        gb_ok: Option<(u64, u32)>,
        defs_cache: Option<(u64, u32, Vec<ColDef>)>,
    },
    /// CREATE / DROP DATABASE (or SCHEMA): its tokens, run at each execute as the text protocol
    /// runs them (`Session::database`), since a database is a file the server makes or removes.
    Database(Vec<mysql::Tok>),
    Other,
}

struct Prepared {
    sqls: Vec<String>,
    params: usize,
    /// The parameter types the client last bound (type, unsigned).
    types: Vec<(u8, bool)>,
    values: Vec<Value>,
    long: HashMap<usize, Vec<u8>>,
    /// Its long data went past max_allowed_packet: the next execute fails, as MySQL's does.
    too_long: bool,
    /// On information_schema or `mysql`: run on their tables, made at each execute.
    info: bool,
    kind: PrepKind,
    /// Its columns' types as MySQL gives them (mysql/types.rs).
    result: Option<Vec<Option<mysql::Ty>>>,
}

struct Session<'a> {
    cfg: &'a Config,
    id: u32,
    user: String,
    role: auth::UserRole,
    caps: u32,
    db_name: Option<String>,
    db: Option<Database>,
    /// This connection's hold on `db`'s file, so DROP DATABASE leaves it alone (inuse.rs).
    held: Option<inuse::InUse>,
    db_gen: u64,
    autocommit: bool,
    last_id: u64,
    vars: HashMap<String, Value>,
    stmts: HashMap<u32, Prepared>,
    next_stmt: u32,
    /// A database in memory for a SELECT run before any USE (SELECT 1, SELECT NOW()).
    scratch: Option<Database>,
    /// User variables (`SET @x = ...`), as mysqldump saves and restores settings with them.
    uvars: HashMap<String, Value>,
    /// Inside TLS: its version and cipher suite (Ssl_version, Ssl_cipher).
    tls: Option<(String, String)>,
    /// The client is on this computer (127.0.0.1, ::1 or the unix socket): a password for an
    /// encrypted database is taken from it outside TLS.
    local: bool,
    /// Counts the database file `db` holds open (Open_files).
    open: Option<super::stats::OpenFile>,
    /// How deep `one` is (it calls itself for `db`.`table` with no database selected).
    depth: u32,
    /// Where the columns of a SELECT on `db` come from (`with_origins`), kept by its text with
    /// the schema cookie they were worked out under, as the engine keeps its plans: a statement
    /// run again and again (a prepared one) doesn't read the schema for them each time.
    origins: std::cell::RefCell<HashMap<String, (u32, Option<Vec<Option<origin::Origin>>>)>>,
    /// The time zone this connection works in (seconds east of UTC): its database's own
    /// (super::database_time_zone), else the server's.
    zone: i32,
    /// The types MySQL gives the columns of the SELECT being run (mysql/types.rs), set just before
    /// it runs and taken by `rows`.
    types: std::cell::RefCell<Option<Vec<Option<mysql::Ty>>>>,
}

/// How many files the operating system lets this process open: Windows' limit on a process's
/// handles; elsewhere RLIMIT_NOFILE.
fn open_files_limit() -> i64 {
    #[cfg(windows)]
    return 16_777_216;
    #[cfg(unix)]
    return {
        let mut r = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
        // SAFETY: getrlimit fills the struct it is given.
        if unsafe { libc::getrlimit(libc::RLIMIT_NOFILE, &mut r) } == 0 { r.rlim_cur as i64 } else { 0 }
    };
    #[allow(unreachable_code)]
    0
}

/// A statement as `--log` writes it: on one line, and never one that carries a password.
fn loggable(sql: &str) -> String {
    let u = sql.to_ascii_uppercase();
    let first = u.split_whitespace().take(2).collect::<Vec<_>>().join(" ");
    if u.contains("IDENTIFIED") || first == "SET PASSWORD" || first == "ALTER USER" || first == "CREATE USER" || (u.trim_start().starts_with("PHAI") && (u.contains("PASSWORD") || u.contains("RECOVERY"))) {
        return "(a statement with a password: not logged)".into();
    }
    sql.replace('\n', " ")
}

/// long_query_time, in seconds: a statement longer than this counts in Slow_queries (there is no
/// slow query log).
const LONG_QUERY_TIME: f64 = 10.0;

/// Closes a connection whose login takes longer than allowed (the whole login, not each read).
/// Dropped when the login ends: its thread then stops at once.
struct Watchdog {
    /// Dropped with the watchdog: the thread waiting on it stops.
    _stop: Option<std::sync::mpsc::Sender<()>>,
}

impl Watchdog {
    fn start(stream: &Stream, limit: std::time::Duration) -> Watchdog {
        let closer: Option<Box<dyn FnOnce() + Send>> = match stream {
            Stream::Plain(s) => s.try_clone().ok().map(|t| Box::new(move || drop(t.shutdown(std::net::Shutdown::Both))) as Box<dyn FnOnce() + Send>),
            #[cfg(unix)]
            Stream::Unix(s) => s.try_clone().ok().map(|t| Box::new(move || drop(t.shutdown(std::net::Shutdown::Both))) as Box<dyn FnOnce() + Send>),
            _ => None,
        };
        let Some(close) = closer else { return Watchdog { _stop: None } };
        let (tx, rx) = std::sync::mpsc::channel::<()>();
        let made = std::thread::Builder::new().stack_size(64 << 10).spawn(move || {
            if let Err(std::sync::mpsc::RecvTimeoutError::Timeout) = rx.recv_timeout(limit) {
                close();
            }
        });
        Watchdog { _stop: made.ok().map(|_| tx) }
    }
}

/// What a client's handshake response (HandshakeResponse41) says.
pub(super) struct Response {
    pub(super) caps: u32,
    pub(super) user: String,
    pub(super) answer: Vec<u8>,
    pub(super) db: Option<String>,
    pub(super) plugin: String,
}

/// Reads a handshake response, the first thing a stranger sends: `None` for a client older than
/// protocol 4.1, an error for one cut short. Never panics, whatever the bytes (fuzzed through
/// `server::fuzz_input`).
pub(super) fn parse_response(resp: &[u8]) -> io::Result<Option<Response>> {
    let mut r = Reader::new(resp);
    let caps = r.u32()?;
    if caps & CLIENT_PROTOCOL_41 == 0 {
        return Ok(None);
    }
    let _max = r.u32()?;
    let _charset = r.u8()?;
    r.bytes(23)?;
    let user = String::from_utf8_lossy(r.nul_str()).into_owned();
    let answer = if caps & CLIENT_PLUGIN_AUTH_LENENC_CLIENT_DATA != 0 {
        r.lenenc_bytes()?.to_vec()
    } else if caps & CLIENT_SECURE_CONNECTION != 0 {
        let n = r.u8()?;
        r.bytes(usize::from(n))?.to_vec()
    } else {
        r.nul_str().to_vec()
    };
    let db = if caps & CLIENT_CONNECT_WITH_DB != 0 && r.left() > 0 { Some(String::from_utf8_lossy(r.nul_str()).into_owned()).filter(|d| !d.is_empty()) } else { None };
    let plugin = if caps & CLIENT_PLUGIN_AUTH != 0 && r.left() > 0 { String::from_utf8_lossy(r.nul_str()).into_owned() } else { String::new() };
    Ok(Some(Response { caps, user, answer, db, plugin }))
}

pub(super) fn serve(stream: Stream, cfg: &Config, id: u32) -> io::Result<()> {
    // Where the client is: a user made for this computer only ('u'@'localhost') may not log in
    // from another. A unix socket has no address: it is this computer.
    let peer = match &stream {
        Stream::Plain(s) => s.peer_addr().ok().map(|a| a.ip()),
        _ => None,
    };
    stream.prepare(cfg.login_timeout)?;
    // The whole login within login_timeout, not each read: a client trickling a byte at a time
    // would otherwise hold its slot for ever. The watchdog closes the socket when time is up,
    // unless the login ended first (it is dropped then).
    let _watchdog = Watchdog::start(&stream, cfg.login_timeout);
    let socket = stream.is_socket();
    let mut c = Conn::new(stream);
    let scramble = auth::scramble().map_err(|e| io::Error::other(e.to_string()))?;
    let offered = if tls_offered(cfg) { SERVER_CAPS | CLIENT_SSL } else { SERVER_CAPS };
    c.write(&handshake(id, &scramble, offered))?;
    c.flush()?;
    let mut resp = c.read()?;
    let mut tls: Option<(String, String)> = None;
    if resp.len() >= 4 && u32::from_le_bytes([resp[0], resp[1], resp[2], resp[3]]) & CLIENT_SSL != 0 {
        // The SSLRequest: TLS from here on, then the handshake response again inside it.
        if let Some(id) = &cfg.pem_tls {
            let Stream::Plain(tcp) = std::mem::replace(&mut c.io, Stream::Gone) else { unreachable!("plain until now") };
            let t = super::pem_tls::accept(id, tcp)?;
            tls = Some(t.cipher());
            c.io = Stream::Pem(Box::new(t));
            resp = c.read()?;
        }
        #[cfg(windows)]
        if let (None, Some(id)) = (&tls, &cfg.tls) {
            let Stream::Plain(tcp) = std::mem::replace(&mut c.io, Stream::Gone) else { unreachable!("plain until now") };
            let t = super::tls::accept(id, tcp)?;
            tls = Some(t.cipher());
            c.io = Stream::Tls(Box::new(t));
            resp = c.read()?;
        }
        if tls.is_none() {
            c.write(&err_packet(1105, "HY000", "TLS was asked for, but this server has no certificate"))?;
            return c.flush();
        }
    } else if cfg.require_tls && !socket {
        // MySQL's require_secure_transport takes TLS, or a unix socket (only this computer).
        c.write(&err_packet(3159, "HY000", "Connections using insecure transport are prohibited while --require_secure_transport=ON."))?;
        return c.flush();
    }
    let Some(Response { caps, user, mut answer, db, plugin }) = parse_response(&resp)? else {
        c.write(&err_packet(1251, "08004", "Client does not support authentication protocol requested by server; consider upgrading MySQL client"))?;
        return c.flush();
    };
    if !plugin.is_empty() && plugin != auth::PLUGIN {
        // Another method (mysql_native_password): asked to answer with ours instead.
        let mut sw = vec![0xfe];
        sw.extend_from_slice(auth::PLUGIN.as_bytes());
        sw.push(0);
        sw.extend_from_slice(&scramble);
        sw.push(0);
        c.write(&sw)?;
        c.flush()?;
        answer = c.read()?;
    }
    let kept = auth::lookup(&cfg.dir, &user).map_err(|e| io::Error::other(e.to_string()))?;
    // A user that isn't there goes through the same steps, against a hash nobody's password
    // matches, so the answers don't tell which users there are.
    let k: &[u8] = kept.as_ref().map_or(auth::nobody(), |(k, _)| k.as_slice());
    let ok = match auth::fast(&cfg.dir, &user, k, &scramble, &answer) {
        Some(true) => {
            if !answer.is_empty() {
                // caching_sha2_password's "fast authentication succeeded".
                c.write(&[0x01, 0x03])?;
            }
            kept.is_some()
        }
        Some(false) => false,
        None => full_auth(&mut c, cfg, &user, k, &scramble, tls.is_some(), socket)? && kept.is_some(),
    };
    let role = kept.map_or(auth::UserRole::Guest, |(_, r)| r);
    // From another computer, as a user who may connect only from this one: no such account for
    // that host, as MySQL answers (the same words and the same wait as a wrong password).
    let ok = ok && auth::may_connect(&auth::host_of(&cfg.dir, &user).map_err(|e| io::Error::other(e.to_string()))?, peer);
    if !ok {
        // A wrong password costs time, the same for a user that isn't there.
        super::stats::add(&super::stats::ABORTED_CONNECTS, 1);
        std::thread::sleep(std::time::Duration::from_secs(1));
        let using = if answer.is_empty() { "NO" } else { "YES" };
        let from = if auth::is_local_peer(peer) { "localhost".to_string() } else { peer.map(|p| p.to_string()).unwrap_or_default() };
        c.write(&err_packet(1045, "28000", &format!("Access denied for user '{user}'@'{from}' (using password: {using})")))?;
        return c.flush();
    }
    let mut s = Session { tls, local: auth::is_local_peer(peer) || socket, cfg, id, user, role, caps: caps & offered, db_name: None, db: None, held: None, db_gen: 0, autocommit: true, last_id: 0, vars: HashMap::new(), stmts: HashMap::new(), next_stmt: 1, scratch: None, uvars: HashMap::new(), open: None, depth: 0, origins: Default::default(), zone: 0, types: Default::default() };
    // This connection's thread works in the server's time zone ('now' as its local time), and
    // in its database's own once it has one (use_db).
    s.zone = s.cfg.time_zone;
    crate::sql::datetime::set_now_offset(i64::from(s.zone));
    if let Some(d) = db {
        if let Err(e) = s.use_db(&d) {
            c.write(&err_packet(e.code, e.state, &e.msg))?;
            return c.flush();
        }
    }
    c.write_ok(0, 0, s.status(false), 0, false)?;
    c.flush()?;
    drop(_watchdog);
    c.max = MAX_PACKET;
    c.read_ahead();
    c.io.set_read_timeout(cfg.idle_timeout)?;
    let mut p = Vec::with_capacity(256);
    loop {
        match c.read_into(&mut p) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => return Ok(()),
            Err(e) => return Err(e),
        }
        let Some((&cmd, body)) = p.split_first() else { continue };
        let r = match cmd {
            COM_QUIT => return Ok(()),
            COM_PING => s.ok(&mut c, 0, 0, false),
            COM_INIT_DB => match {
                if cfg.log {
                    eprintln!("[{id}] (select database) {}", String::from_utf8_lossy(body));
                }
                s.use_db(&String::from_utf8_lossy(body))
            } {
                Ok(()) => s.ok(&mut c, 0, 0, false),
                Err(e) => Err(e),
            },
            COM_QUERY => {
                super::stats::add(&super::stats::QUESTIONS, 1);
                let sql = String::from_utf8_lossy(body).into_owned();
                if cfg.log {
                    eprintln!("[{id}] {}", loggable(&sql));
                }
                s.query(&mut c, &sql)
            }
            COM_FIELD_LIST => s.field_list(&mut c, body),
            COM_STATISTICS => {
                c.write({ use super::stats::*; let up = uptime(); let q = get(&QUESTIONS); format!("Uptime: {up}  Threads: {}  Questions: {q}  Slow queries: 0  Opens: 0  Open tables: 0  Queries per second avg: {:.3}", get(&OPEN), q as f64 / up.max(1) as f64) }.as_bytes()).map_err(io_err)
            }
            COM_STMT_PREPARE => {
                if cfg.log {
                    eprintln!("[{id}] prepare: {}", loggable(&String::from_utf8_lossy(body)));
                }
                s.prepare(&mut c, &String::from_utf8_lossy(body))
            }
            COM_STMT_EXECUTE => s.execute(&mut c, body),
            COM_STMT_SEND_LONG_DATA => {
                s.long_data(body);
                c.seq = 0;
                continue;
            }
            COM_STMT_CLOSE => {
                if body.len() >= 4 {
                    s.stmts.remove(&u32::from_le_bytes([body[0], body[1], body[2], body[3]]));
                }
                continue;
            }
            COM_STMT_RESET => {
                if body.len() >= 4 {
                    if let Some(p) = s.stmts.get_mut(&u32::from_le_bytes([body[0], body[1], body[2], body[3]])) {
                        p.long.clear();
                    }
                }
                s.ok(&mut c, 0, 0, false)
            }
            COM_SET_OPTION => {
                match body.first() {
                    Some(0) => s.caps |= CLIENT_MULTI_STATEMENTS,
                    Some(1) => s.caps &= !CLIENT_MULTI_STATEMENTS,
                    _ => {}
                }
                let st = s.status(false);
                c.write(&eof_packet(st, 0)).map_err(io_err)
            }
            COM_RESET_CONNECTION => {
                if let Some(db) = &s.db {
                    if db.in_explicit() {
                        let _ = db.execute("ROLLBACK", &[]);
                    }
                }
                s.stmts.clear();
                s.vars.clear();
                s.autocommit = true;
                s.ok(&mut c, 0, 0, false)
            }
            _ => Err(MyErr::new(1047, "08S01", "Unknown command")),
        };
        if let Err(e) = r {
            if cfg.log {
                eprintln!("[{id}] ERROR {} ({}): {}", e.code, e.state, e.msg);
            }
            if e.code == 0 {
                // The connection itself failed.
                return Err(io::Error::other(e.msg));
            }
            c.write(&err_packet(e.code, e.state, &e.msg))?;
        }
        c.flush()?;
    }
}

fn io_err(e: io::Error) -> MyErr {
    MyErr::new(0, "", e.to_string())
}

/// caching_sha2_password's full authentication: the password itself, inside TLS as it is (with
/// a NUL after it); outside TLS encrypted with the server's RSA key, which the client asks for
/// with the byte 2 unless it has it already. A password sent plain outside TLS can't be decrypted
/// and is refused.
fn full_auth(c: &mut C, cfg: &Config, user: &str, kept: &[u8], scramble: &[u8; 20], tls: bool, socket: bool) -> io::Result<bool> {
    c.write(&[0x01, 0x04])?;
    c.flush()?;
    let mut p = c.read()?;
    // Over a unix socket MySQL's clients send the password as they do inside TLS (the transport
    // is secure: it never leaves this computer); one that asks for the public key instead (a
    // single 0x02) gets it.
    let password = if tls || (socket && p != [0x02]) {
        if p.last() == Some(&0) {
            p.pop();
        }
        String::from_utf8(p).ok()
    } else {
        if p == [0x02] {
            let Some(pem) = auth::rsa_public_pem() else { return Ok(false) };
            let mut m = vec![0x01];
            m.extend_from_slice(pem.as_bytes());
            c.write(&m)?;
            c.flush()?;
            p = c.read()?;
        }
        auth::rsa_password(&p, scramble)
    };
    Ok(password.is_some_and(|pw| auth::full(&cfg.dir, user, kept, &pw)))
}

fn handshake(id: u32, scramble: &[u8; 20], caps: u32) -> Vec<u8> {
    let mut p = vec![10];
    p.extend_from_slice(VERSION.as_bytes());
    p.push(0);
    p.extend_from_slice(&id.to_le_bytes());
    p.extend_from_slice(&scramble[..8]);
    p.push(0);
    p.extend_from_slice(&(caps as u16).to_le_bytes());
    p.push(UTF8MB4_BIN as u8);
    p.extend_from_slice(&STATUS_AUTOCOMMIT.to_le_bytes());
    p.extend_from_slice(&((caps >> 16) as u16).to_le_bytes());
    p.push(21);
    p.extend_from_slice(&[0; 10]);
    p.extend_from_slice(&scramble[8..]);
    p.push(0);
    p.extend_from_slice(auth::PLUGIN.as_bytes());
    p.push(0);
    p
}

/// A database name that can only be a file in the served folder: no path, not one of ours.
fn db_file(dir: &std::path::Path, name: &str) -> R<PathBuf> {
    let ok = !name.is_empty() && name.len() <= 64 && !name.starts_with('_') && !name.starts_with('.') && name.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '-' || ('\u{0e00}'..='\u{0e7f}').contains(&c));
    if !ok {
        return Err(MyErr::new(1102, "42000", format!("Incorrect database name '{name}'")));
    }
    Ok(dir.join(format!("{name}.phdb")))
}

/// Opens database `name` at `path`, with the key the server holds when it is encrypted; locked,
/// a clear error saying who can open it.
fn open_db(path: &std::path::Path, name: &str) -> R<Database> {
    keys::open(path).map_err(|e| match e {
        keys::OpenError::Locked => MyErr::new(3185, "HY000", format!("Database '{name}' is encrypted and locked: an owner unlocks it (PHAI UNLOCK DATABASE {name} PASSWORD '...')")),
        keys::OpenError::Db(e) => mysql_error(&e, Some(name)),
    })
}

/// MySQL's LIKE for SHOW ... LIKE: % and _, `\` before a character taking it as it is, ignoring
/// ASCII case. Matched without recursion and with one place to come back to (the last %), so a
/// client's pattern of any length costs at most pattern x text steps, never the stack.
fn like(pattern: &str, s: &str) -> bool {
    enum P {
        Any,
        One,
        Ch(char),
    }
    let mut p = Vec::new();
    let mut it = pattern.chars().peekable();
    while let Some(c) = it.next() {
        p.push(match c {
            '%' => P::Any,
            '_' => P::One,
            '\\' if it.peek().is_some() => P::Ch(it.next().expect("peeked")),
            c => P::Ch(c),
        });
    }
    let s: Vec<char> = s.chars().collect();
    let (mut pi, mut si) = (0, 0);
    let mut back: Option<(usize, usize)> = None;
    while si < s.len() {
        match p.get(pi) {
            Some(P::Any) => {
                back = Some((pi, si));
                pi += 1;
            }
            Some(P::One) => {
                pi += 1;
                si += 1;
            }
            Some(P::Ch(c)) if c.eq_ignore_ascii_case(&s[si]) => {
                pi += 1;
                si += 1;
            }
            _ => match back {
                Some((bp, bs)) => {
                    back = Some((bp, bs + 1));
                    pi = bp + 1;
                    si = bs + 1;
                }
                None => return false,
            },
        }
    }
    p[pi..].iter().all(|x| matches!(x, P::Any))
}

/// A string token's text (the rewrite leaves strings as SQLite literals).
fn unquote(t: &str) -> String {
    if t.len() >= 2 && t.starts_with('\'') && t.ends_with('\'') {
        t[1..t.len() - 1].replace("''", "'")
    } else if t.len() >= 2 && t.starts_with('"') && t.ends_with('"') {
        t[1..t.len() - 1].replace("\"\"", "\"")
    } else {
        t.to_string()
    }
}

/// What `@@license` says: the English name of the licence in the repository's LICENSE (its first line,
/// "ใบอนุญาตไผ่ 1.1 · Phai License 1.1"); a test keeps the two the same.
const LICENSE_NAME: &str = "Phai License 1.1";

const SQL_MODE: &str = "ONLY_FULL_GROUP_BY,STRICT_TRANS_TABLES,NO_ZERO_IN_DATE,NO_ZERO_DATE,ERROR_FOR_DIVISION_BY_ZERO,NO_ENGINE_SUBSTITUTION";

/// The system variables a client may read, with this server's values.
fn system_vars(s: &Session) -> Vec<(&'static str, Value)> {
    let t = |v: &str| Value::Text(v.to_string());
    let i = Value::Integer;
    vec![
        ("auto_increment_increment", i(1)),
        ("auto_increment_offset", i(1)),
        ("autocommit", i(s.autocommit as i64)),
        ("character_set_client", t("utf8mb4")),
        ("character_set_connection", t("utf8mb4")),
        ("character_set_database", t("utf8mb4")),
        ("character_set_results", t("utf8mb4")),
        ("character_set_server", t("utf8mb4")),
        ("character_set_system", t("utf8mb3")),
        ("collation_connection", t("utf8mb4_bin")),
        ("collation_database", t("utf8mb4_bin")),
        ("collation_server", t("utf8mb4_bin")),
        ("default_storage_engine", t("InnoDB")),
        ("storage_engine", t("InnoDB")),
        ("innodb_file_per_table", t("ON")),
        // As they are here: no slow query log (Slow_queries still counts), no MyISAM key cache,
        // a thread made for each connection, none kept; what a query keeps in memory before its
        // temporary rows go to disk (temp_memory) for tmp_table_size.
        ("default_authentication_plugin", t("caching_sha2_password")),
        ("slow_query_log", t("OFF")),
        ("long_query_time", t("10.000000")),
        ("slow_launch_time", i(super::stats::SLOW_LAUNCH_SECS as i64)),
        ("open_files_limit", i(open_files_limit())),
        ("key_buffer_size", i(0)),
        ("thread_cache_size", i(0)),
        ("tmp_table_size", i(crate::database::DEFAULT_TEMP_MEMORY as i64)),
        ("max_heap_table_size", i(crate::database::DEFAULT_TEMP_MEMORY as i64)),
        ("concurrent_insert", t("NEVER")),
        ("version_compile_machine", t(std::env::consts::ARCH)),
        ("version_compile_os", t(std::env::consts::OS)),
        ("innodb_version", t(VERSION.split('-').next().unwrap_or(VERSION))),
        // LOAD DATA LOCAL INFILE is refused.
        ("local_infile", i(0)),
        ("foreign_key_checks", i(1)),
        ("have_ssl", t(if tls_offered(s.cfg) { "YES" } else { "DISABLED" })),
        ("require_secure_transport", i(i64::from(s.cfg.require_tls))),
        ("hostname", t("localhost")),
        ("init_connect", t("")),
        ("interactive_timeout", i(28800)),
        ("license", t(LICENSE_NAME)),
        ("lower_case_table_names", i(1)),
        ("max_allowed_packet", i(MAX_PACKET as i64)),
        ("max_connections", i(s.cfg.max_connections as i64)),
        ("net_buffer_length", i(16384)),
        ("net_write_timeout", i(60)),
        ("performance_schema", i(0)),
        ("port", i(i64::from(s.cfg.addr.port()))),
        ("protocol_version", i(10)),
        ("query_cache_size", i(0)),
        ("query_cache_type", t("OFF")),
        ("sql_mode", t(SQL_MODE)),
        ("sql_select_limit", Value::Integer(i64::MAX)),
        ("system_time_zone", t(&if s.cfg.time_zone == 0 { "UTC".to_string() } else { super::time_zone_text(s.cfg.time_zone) })),
        ("time_zone", t(&super::time_zone_text(s.zone))),
        ("transaction_isolation", t("SERIALIZABLE")),
        ("transaction_read_only", i(0)),
        ("tx_isolation", t("SERIALIZABLE")),
        ("tx_read_only", i(0)),
        ("version", t(VERSION)),
        ("version_comment", t("phai-sql (a SQLite-compatible engine; not MySQL)")),
        ("version_compile_os", t(std::env::consts::OS)),
        ("wait_timeout", i(s.cfg.idle_timeout.as_secs() as i64)),
    ]
}

impl Session<'_> {
    fn status(&self, more: bool) -> u16 {
        let mut st = 0;
        if self.autocommit {
            st |= STATUS_AUTOCOMMIT;
        }
        if self.db.as_ref().is_some_and(|d| d.in_explicit()) {
            st |= STATUS_IN_TRANS;
        }
        if more {
            st |= STATUS_MORE_RESULTS;
        }
        st
    }

    fn ok(&self, c: &mut C, affected: u64, last_id: u64, more: bool) -> R<()> {
        c.write_ok(affected, last_id, self.status(more), 0, false).map_err(io_err)
    }

    /// ONLY_FULL_GROUP_BY is in the session's sql_mode (it is by default, as in MySQL 8).
    fn full_group_by(&self) -> bool {
        match self.vars.get("sql_mode") {
            Some(Value::Text(m)) => m.to_ascii_uppercase().contains("ONLY_FULL_GROUP_BY"),
            Some(_) => false,
            None => true,
        }
    }

    fn deprecate_eof(&self) -> bool {
        self.caps & CLIENT_DEPRECATE_EOF != 0
    }

    fn var(&self, name: &str) -> Option<Value> {
        let n = name.trim_start_matches("@@").to_ascii_lowercase();
        let n = n.strip_prefix("session.").or_else(|| n.strip_prefix("global.")).or_else(|| n.strip_prefix("local.")).unwrap_or(&n).to_string();
        if let Some(v) = self.vars.get(&n) {
            return Some(v.clone());
        }
        system_vars(self).into_iter().find(|(k, _)| *k == n).map(|(_, v)| v)
    }

    /// An AI's or a guest's connection: reads only, private columns masked, and the blueprint's
    /// limits for the role (1,000 rows, 5 seconds a statement), on whatever database it runs on.
    fn limit_role(&self, db: &Database) {
        if self.role != auth::UserRole::Owner {
            db.set_role(if self.role == auth::UserRole::Ai { crate::database::Role::Ai } else { crate::database::Role::Guest });
            db.set_max_rows(Some(1000));
            db.set_time_limit(Some(std::time::Duration::from_secs(5)));
        }
    }

    /// The tables of `db` an AI or a guest may see, its grants (None for an owner, who sees
    /// all): MySQL shows a user only what it holds a privilege on.
    fn grants(&self, db: &str) -> Option<Vec<String>> {
        (self.role != auth::UserRole::Owner).then(|| auth::granted(&self.cfg.dir, &self.user, db).unwrap_or_default())
    }

    /// `grants`' answer for one table.
    fn sees(g: &Option<Vec<String>>, table: &str) -> bool {
        g.as_ref().is_none_or(|g| g.iter().any(|x| x.eq_ignore_ascii_case(table)))
    }

    /// A table's definition asked of by a user who may not see it.
    fn denied(&self, table: &str) -> MyErr {
        MyErr::new(1142, "42000", format!("SHOW command denied to user '{}'@'localhost' for table '{table}'", self.user))
    }

    fn use_db(&mut self, name: &str) -> R<()> {
        self.db_gen = self.db_gen.wrapping_add(1);
        if name.eq_ignore_ascii_case("information_schema") {
            self.db = None;
            self.held = None;
            self.origins.borrow_mut().clear();
            self.open = None;
            self.db_name = Some("information_schema".into());
            self.zone = self.cfg.time_zone;
            crate::sql::datetime::set_now_offset(i64::from(self.zone));
            return Ok(());
        }
        // The `mysql` schema: an owner's (infoschema.rs), as MySQL lets only those with rights.
        if name.eq_ignore_ascii_case("mysql") {
            if self.role != auth::UserRole::Owner {
                return Err(MyErr::new(1044, "42000", format!("Access denied for user '{}'@'localhost' to database 'mysql'", self.user)));
            }
            self.db = None;
            self.held = None;
            self.origins.borrow_mut().clear();
            self.open = None;
            self.db_name = Some("mysql".into());
            self.zone = self.cfg.time_zone;
            crate::sql::datetime::set_now_offset(i64::from(self.zone));
            return Ok(());
        }
        let path = db_file(&self.cfg.dir, name)?;
        // Held before the file is looked for, so a DROP DATABASE either comes first (no file) or waits.
        let held = inuse::InUse::take(&path);
        if !path.exists() {
            return Err(MyErr::new(1049, "42000", format!("Unknown database '{name}'")));
        }
        let db = open_db(&path, name)?;
        // The database's own time zone (else the server's). A connection that named its zone
        // (SET time_zone = '+07:00') keeps it: a database kept in another is refused, as its
        // TIMESTAMPs and NOW() would silently mean another zone.
        let zone = super::database_time_zone(&db).unwrap_or(self.cfg.time_zone);
        if let Some(Value::Text(named)) = self.vars.get("time_zone") {
            if super::parse_time_zone(named).is_some_and(|z| z != zone) {
                return Err(MyErr::new(
                    1235,
                    "42000",
                    format!("phai-sql doesn't support this yet: this connection set time_zone '{named}', and database {name} is kept in {} (SET time_zone = SYSTEM first; docs/dialect.md, 19)", super::time_zone_text(zone)),
                ));
            }
        }
        // Foreign keys are enforced, as MySQL's foreign_key_checks = 1 by default (SQLite's
        // default is off); SET FOREIGN_KEY_CHECKS = 0 turns them off, as mysqldump's files do.
        let fk = match self.vars.get("foreign_key_checks") {
            Some(Value::Integer(n)) => *n != 0,
            Some(Value::Text(t)) => t.eq_ignore_ascii_case("ON") || t == "1",
            _ => true,
        };
        db.execute(&format!("PRAGMA foreign_keys = {}", if fk { "ON" } else { "OFF" }), &[]).map_err(|e| mysql_error(&e, Some(name)))?;
        // An AI's or a guest's connection: reads only, private columns masked, and the
        // blueprint's limits for the role (1,000 rows, 5 seconds per statement).
        if self.role != auth::UserRole::Owner {
            self.limit_role(&db);
            // Only the tables granted to the user (none until the owner grants one).
            db.set_readable_tables(Some(auth::granted(&self.cfg.dir, &self.user, name).map_err(|e| mysql_error(&e, None))?));
        }
        if let Some(old) = &self.db {
            if old.in_explicit() {
                let _ = old.execute("COMMIT", &[]);
            }
        }
        self.db = Some(db);
        self.held = Some(held);
        self.origins.borrow_mut().clear();
        self.open = Some(super::stats::OpenFile::new());
        self.db_name = Some(name.to_string());
        self.zone = zone;
        crate::sql::datetime::set_now_offset(i64::from(zone));
        Ok(())
    }

    fn need_db(&self) -> R<&Database> {
        self.db.as_ref().ok_or_else(|| MyErr::new(1046, "3D000", "No database selected"))
    }

    // ------------------------------------------------------------ result sets

    /// Column definitions, the types from the columns' affinities or else from a first row.
    fn defs(&self, cols: &[(String, Option<Affinity>)], first: Option<&[Value]>) -> Vec<ColDef> {
        cols.iter()
            .enumerate()
            .map(|(i, (name, aff))| {
                let v = first.and_then(|r| r.get(i));
                let ty = match (aff, v) {
                    (Some(Affinity::Integer), _) => T_LONGLONG,
                    (Some(Affinity::Real), _) => T_DOUBLE,
                    (Some(Affinity::Text), _) => T_VAR_STRING,
                    (_, Some(Value::Integer(_))) => T_LONGLONG,
                    (_, Some(Value::Real(_))) => T_DOUBLE,
                    (_, Some(Value::Blob(_))) => T_BLOB,
                    _ => T_VAR_STRING,
                };
                let mut d = ColDef::new(name, ty);
                d.schema = self.db_name.clone().unwrap_or_default();
                d
            })
            .collect()
    }

    /// The columns' tables, own names and key flags, where they come straight from a table
    /// (origin.rs).
    fn with_origins(&self, db: &Database, sql: &str, mut defs: Vec<ColDef>) -> Vec<ColDef> {
        // Only for the database in use (the one in memory and information_schema's come and go),
        // and only while the schema is the one they were worked out under. The cookie is read
        // where the statement's own read is open, so it is the file's.
        let kept = self.db.as_ref().is_some_and(|d| std::ptr::eq(d, db));
        let cookie = db.schema_cookie();
        let known = if kept { self.origins.borrow().get(sql).filter(|(c, o)| *c == cookie && o.as_ref().is_none_or(|o| o.len() == defs.len())).map(|(_, o)| o.clone()) } else { None };
        let found = known.unwrap_or_else(|| {
            let o = origin::origins(db, sql, defs.len());
            if kept {
                let mut m = self.origins.borrow_mut();
                if m.len() >= 256 {
                    m.clear();
                }
                m.insert(sql.to_string(), (cookie, o.clone()));
            }
            o
        });
        if let Some(o) = found {
            for (d, o) in defs.iter_mut().zip(o) {
                if let Some(o) = o {
                    d.table = o.table;
                    d.org_table = o.org_table;
                    d.org_name = o.org_name;
                    // A DECIMAL(p,s) column is MySQL's DECIMAL in every row (not the first
                    // row's type: an integer there made a later 5.5 arrive as 5 in PHP).
                    if let Some((p, s)) = o.decimal {
                        let n = ColDef::new(&d.name, T_NEWDECIMAL);
                        (d.ty, d.charset, d.flags) = (n.ty, n.charset, n.flags);
                        d.decimals = s;
                        d.length = p + 1 + u32::from(s > 0);
                    }
                    d.flags |= o.flags;
                }
            }
        }
        defs
    }

    fn header(&self, c: &mut C, defs: &[ColDef]) -> io::Result<()> {
        c.write_payload_with(|n| lenenc_int(n, defs.len() as u64))?;
        for d in defs {
            c.write_col_def(d)?;
        }
        if !self.deprecate_eof() {
            c.write_eof(self.status(false), 0)?;
        }
        Ok(())
    }

    fn end_rows(&self, c: &mut C, more: bool) -> io::Result<()> {
        if self.deprecate_eof() {
            c.write_ok(0, 0, self.status(more), 0, true)
        } else {
            c.write_eof(self.status(more), 0)
        }
    }

    /// A whole result made here (SHOW, SELECT @@...), in the text protocol.
    fn send_rows(&self, c: &mut C, names: &[&str], rows: Vec<Vec<Value>>, more: bool) -> R<()> {
        let cols: Vec<(String, Option<Affinity>)> = names.iter().map(|n| (n.to_string(), None)).collect();
        let defs = self.defs(&cols, rows.first().map(|r| r.as_slice()));
        self.header(c, &defs).map_err(io_err)?;
        for r in &rows {
            c.write_text_row(r).map_err(io_err)?;
        }
        self.end_rows(c, more).map_err(io_err)
    }

    // ------------------------------------------------------------ COM_QUERY

    fn query(&mut self, c: &mut C, sql: &str) -> R<()> {
        let toks = mysql::tokens(sql).map_err(|e| mysql_error(&e, None))?;
        let stmts = mysql::split(toks);
        if stmts.is_empty() {
            return Err(MyErr::new(1065, "42000", "Query was empty"));
        }
        if stmts.len() > 1 && self.caps & CLIENT_MULTI_STATEMENTS == 0 {
            return Err(MyErr::new(1064, "42000", "You have an error in your SQL syntax: more than one statement, and the client didn't ask for CLIENT_MULTI_STATEMENTS"));
        }
        let n = stmts.len();
        for (k, st) in stmts.into_iter().enumerate() {
            self.one(c, st, k + 1 < n, None)?;
        }
        Ok(())
    }

    /// One statement: the session's own, or phai-sql's after the rewrite. `binary`: the
    /// parameters of a prepared statement, whose rows go in the binary protocol.
    fn one(&mut self, c: &mut C, st: Vec<mysql::Tok>, more: bool, binary: Option<&[Value]>) -> R<()> {
        // Com_select and Slow_queries: every statement, counted at the outermost call.
        let outer = self.depth == 0;
        if outer && mysql::words(&st).first().is_some_and(|w| w == "SELECT") {
            super::stats::add(&super::stats::COM_SELECT, 1);
        }
        let started = std::time::Instant::now();
        self.depth += 1;
        let r = self.one_inner(c, st, more, binary);
        self.depth -= 1;
        if outer && started.elapsed().as_secs_f64() > LONG_QUERY_TIME {
            super::stats::add(&super::stats::SLOW_QUERIES, 1);
        }
        r
    }

    fn one_inner(&mut self, c: &mut C, st: Vec<mysql::Tok>, more: bool, binary: Option<&[Value]>) -> R<()> {
        // Users and their rights (users.rs): CREATE / ALTER / DROP USER, SET PASSWORD, GRANT, REVOKE.
        match super::users::run(&self.cfg.dir, &self.user, self.role, self.db_name.as_deref(), &st) {
            Ok(Some(n)) => return self.ok(c, n, 0, more),
            Ok(None) => {}
            Err((code, state, msg)) => return Err(MyErr::new(code, state, msg)),
        }
        // No database selected, and the statement names one (`shop`.`items`): it runs on that
        // database, and the session is left with none, as MySQL resolves `db.table` without USE.
        if self.db.is_none() && self.db_name.is_none() {
            let named = st.windows(3).find_map(|w| {
                let n = w[0].t.trim_matches('"').to_string();
                (matches!(w[0].k, mysql::K::Word | mysql::K::Name) && w[1].t == "." && matches!(w[2].k, mysql::K::Word | mysql::K::Name) && !n.eq_ignore_ascii_case("information_schema") && !n.eq_ignore_ascii_case("mysql") && db_file(&self.cfg.dir, &n).is_ok_and(|p| p.exists())).then_some(n)
            });
            if let Some(n) = named {
                self.use_db(&n)?;
                let r = self.one(c, st, more, binary);
                self.db = None;
                self.held = None;
                self.origins.borrow_mut().clear();
                self.open = None;
                self.db_name = None;
                return r;
            }
        }
        let st = mysql::strip_current_db(st, self.db_name.as_deref());
        let w = mysql::words(&st);
        let w0 = w.first().map(String::as_str).unwrap_or("");
        let w1 = w.get(1).map(String::as_str).unwrap_or("");
        if binary.is_none() {
            match w0 {
                "SET" => return self.set(c, &st, more),
                "USE" => {
                    let name = st.iter().filter(|t| t.k != mysql::K::Space).nth(1).map(|t| unquote(&t.t)).unwrap_or_default();
                    self.use_db(&name)?;
                    return self.ok(c, 0, 0, more);
                }
                "SHOW" => return self.show(c, &w, &st, more),
                "DESCRIBE" | "DESC" => return self.columns(c, &unquote(w1), false, more),
                "EXPLAIN" if w.len() == 2 => return self.columns(c, &unquote(w1), false, more),
                "CREATE" | "DROP" if w1 == "DATABASE" || w1 == "SCHEMA" => return self.database(c, &w, &st, more),
                "PHAI" => return self.phai(c, &w, &st, more),
                "FLUSH" | "KILL" if w1 != "QUERY" => return self.ok(c, 0, 0, more),
                "LOCK" | "UNLOCK" if w1 == "TABLES" || w1 == "TABLE" => return self.ok(c, 0, 0, more),
                // mysqldump's ALTER TABLE t DISABLE KEYS / ENABLE KEYS: the indexes are kept up to
                // date all along, so there is nothing to put off.
                "ALTER" if w.len() == 5 && w1 == "TABLE" && matches!(w[3].as_str(), "DISABLE" | "ENABLE") && w[4] == "KEYS" => return self.ok(c, 0, 0, more),
                "SELECT" if st.iter().any(|t| t.k == mysql::K::Word && t.t.starts_with("@@")) => return self.select_vars(c, st, more),
                _ => {}
            }
        }
        // information_schema and the `mysql` schema: the statement runs on their tables, made now.
        if let Some(sql) = self.virtual_sql(&st)? {
            let info = infoschema::build(&self.cfg.dir, &self.user, self.role == auth::UserRole::Owner).map_err(|e| mysql_error(&e, None))?;
            self.limit_role(&info);
            return self.rows(c, &info, &sql, binary.unwrap_or(&[]), more, binary.is_some(), Some("information_schema"));
        }
        // MySQL's ALTER TABLE forms SQLite has no statement for (alter.rs).
        if mysql::words(&st).first().is_some_and(|w| w == "ALTER") {
            let dbname = self.db_name.clone();
            let db = self.need_db()?;
            if let Some(stmts) = super::alter::plan(db, &st).map_err(|e| mysql_error(&e, dbname.as_deref()))? {
                return self.run_alter(c, &stmts, more);
            }
        }
        let st = self.prepare_tokens(st)?;
        let types = self.result_types(&st);
        let cx = mysql::Ctx { db: self.db_name.as_deref(), user: &self.user, conn_id: self.id, last_id: self.last_id, version: VERSION, write: false };
        let sqls = mysql::translate(st, &cx).map_err(|e| mysql_error(&e, self.db_name.as_deref()))?;
        *self.types.borrow_mut() = types;
        let r = self.engine(c, &sqls, more, binary);
        self.types.borrow_mut().take();
        r
    }

    /// The types MySQL gives a SELECT's columns, from the tables of the database in use.
    fn result_types(&self, st: &[mysql::Tok]) -> Option<Vec<Option<mysql::Ty>>> {
        let table = |name: &str| -> Option<Vec<(String, String)>> { self.db.as_ref()?.table(name).map(|t| t.columns.iter().map(|c| (c.name.clone(), c.decl_type.clone())).collect()) };
        mysql::result_types(st, &table)
    }

    /// Column definitions given the types MySQL gives them (`types`, from mysql/types.rs), where
    /// those are known: so every row of an expression column goes in one type, and a DECIMAL's
    /// with its scale, whatever the first row held. A declared DECIMAL column keeps its own.
    fn typed(defs: &mut [ColDef], types: Option<&[Option<mysql::Ty>]>) {
        let Some(types) = types.filter(|t| t.len() == defs.len()) else { return };
        for (d, t) in defs.iter_mut().zip(types) {
            if d.ty == T_NEWDECIMAL && !d.org_name.is_empty() {
                continue;
            }
            let ty = match t {
                Some(mysql::Ty::Int(_)) => T_LONGLONG,
                Some(mysql::Ty::Dec(..)) => T_NEWDECIMAL,
                Some(mysql::Ty::Double) => T_DOUBLE,
                Some(mysql::Ty::Text) if matches!(d.ty, T_LONGLONG | T_DOUBLE) => T_VAR_STRING,
                _ => continue,
            };
            let n = ColDef::new(&d.name, ty);
            (d.ty, d.charset, d.length, d.flags, d.decimals) = (n.ty, n.charset, n.length, n.flags | (d.flags & !128), n.decimals);
            // MySQL's lengths for an expression's BIGINT and DOUBLE.
            match ty {
                T_LONGLONG => d.length = 21,
                T_DOUBLE => d.length = 23,
                _ => {}
            }
            if let Some(mysql::Ty::Dec(p, s)) = t {
                d.decimals = *s;
                d.length = p + 1 + u32::from(*s > 0);
            }
        }
    }

    /// MySQL's tokens made ready to translate: a locking read's words taken off (and the write
    /// lock taken inside a transaction); an UPDATE (or ON DUPLICATE KEY UPDATE) with the table's
    /// ON UPDATE CURRENT_TIMESTAMP columns it doesn't set added to its SET list (mysql/updates.rs).
    fn prepare_tokens(&self, mut st: Vec<mysql::Tok>) -> R<Vec<mysql::Tok>> {
        let locking = mysql::locking_read(&mut st).map_err(|e| mysql_error(&e, self.db_name.as_deref()))?;
        let Some(db) = self.db.as_ref() else { return Ok(st) };
        if locking && db.in_explicit() {
            db.begin_write().map_err(|e| mysql_error(&e, self.db_name.as_deref()))?;
        }
        // Every table the statement names: a HAVING alias that is also one of their columns.
        let st = if st.iter().any(|x| x.k == mysql::K::Word && x.t.eq_ignore_ascii_case("HAVING")) {
            let named: Vec<crate::schema::Table> = st.iter().filter(|x| matches!(x.k, mysql::K::Word | mysql::K::Name)).filter_map(|x| db.table(x.t.trim_matches('"'))).collect();
            let is_col = |n: &str| named.iter().any(|t| t.columns.iter().any(|c| c.name.eq_ignore_ascii_case(n)));
            mysql::having_alone(st, &is_col).map_err(|e| mysql_error(&e, self.db_name.as_deref()))?
        } else {
            st
        };
        let st = if st.iter().any(|x| x.k == mysql::K::Word && (x.t.to_ascii_uppercase().contains("CONCAT") || x.t.eq_ignore_ascii_case("CAST"))) {
            let named = st.clone();
            mysql::concat_decimals(st, &|q, c| mysql::decimal_scale(db, &named, q, c))
        } else {
            st
        };
        let kinds = |name: &str| -> Vec<(String, Option<mysql::Store>)> { db.table(name).map(|t| t.columns.iter().map(|c| (c.name.clone(), mysql::store_kind(&c.decl_type))).collect()).unwrap_or_default() };
        let st = mysql::store_values(st, &kinds).map_err(|e| mysql_error(&e, self.db_name.as_deref()))?;
        let st = if st.iter().any(|x| x.k == mysql::K::Word && x.t.eq_ignore_ascii_case("CAST")) {
            let table = |name: &str| -> Option<Vec<(String, String)>> { db.table(name).map(|t| t.columns.iter().map(|c| (c.name.clone(), c.decl_type.clone())).collect()) };
            mysql::signed_casts(st, &table)
        } else {
            st
        };
        let tcols = |name: &str| -> Option<Vec<String>> { db.table(name).map(|t| t.columns.iter().map(|c| c.name.clone()).collect()) };
        let st = mysql::left_to_right(st, &tcols).map_err(|e| mysql_error(&e, self.db_name.as_deref()))?;
        let cols = |name: &str| -> Vec<String> { db.table(name).map(|t| t.columns.iter().filter(|c| super::showcreate::on_update(c)).map(|c| c.name.clone()).collect()).unwrap_or_default() };
        let st = mysql::on_update(st, &cols).map_err(|e| mysql_error(&e, self.db_name.as_deref()))?;
        mysql::order_limit(st, &|name: &str| mysql::limit_info(db, name)).map_err(|e| mysql_error(&e, self.db_name.as_deref()))
    }

    /// An ALTER TABLE planned by alter.rs: after MySQL's implicit commit, in a transaction of its
    /// own, with foreign keys off while a table is rebuilt (dropping the old table must not
    /// cascade into its children), as SQLite's procedure for it says.
    fn run_alter(&mut self, c: &mut C, stmts: &[String], more: bool) -> R<()> {
        let dbname = self.db_name.clone();
        let db = self.need_db()?;
        let err = |e: Error| mysql_error(&e, dbname.as_deref());
        if db.in_explicit() {
            db.execute("COMMIT", &[]).map_err(err)?;
        }
        let rebuild = stmts.iter().any(|s| s.contains("_phai_rebuild_"));
        let fk_was = db.query("PRAGMA foreign_keys", &[]).ok().and_then(|r| r.rows.first().map(|r| r[0] == Value::Integer(1))).unwrap_or(false);
        if rebuild && fk_was {
            db.execute("PRAGMA foreign_keys = OFF", &[]).map_err(err)?;
        }
        let r = (|| -> crate::error::Result<()> {
            db.execute("BEGIN", &[])?;
            for s in stmts {
                if let Err(e) = db.execute(s, &[]) {
                    let _ = db.execute("ROLLBACK", &[]);
                    return Err(e);
                }
            }
            db.execute("COMMIT", &[])?;
            Ok(())
        })();
        if rebuild && fk_was {
            let _ = db.execute("PRAGMA foreign_keys = ON", &[]);
        }
        r.map_err(err)?;
        self.ok(c, 0, 0, more)
    }

    /// Runs rewritten statements on the database: rows, or an OK with the rows changed.
    fn engine(&mut self, c: &mut C, sqls: &[String], more: bool, binary: Option<&[Value]>) -> R<()> {
        let dbname = self.db_name.clone();
        let first = sqls[0].split_whitespace().next().unwrap_or("").to_ascii_uppercase();
        // VACUUM INTO writes a file wherever its name says (another folder, a share): through the
        // server, as MySQL keeps such writes to the FILE privilege, it is refused.
        if sqls.iter().any(|s| {
            let u = s.trim_start().to_ascii_uppercase();
            u.starts_with("VACUUM") && u.split(|ch: char| !ch.is_ascii_alphanumeric()).any(|w| w == "INTO")
        }) {
            return Err(MyErr::new(1227, "42000", "Access denied; you need (at least one of) the FILE privilege(s) for this operation"));
        }
        // A SELECT that reads no table (SELECT DATABASE(), SELECT 1): worked out in memory, so
        // it never waits on the file's locks.
        // Parsed once here, for this and for ONLY_FULL_GROUP_BY's check below.
        let parsed = if matches!(first.as_str(), "SELECT" | "WITH") && sqls.len() == 1 { crate::sql::parser::parse(&sqls[0]).ok() } else { None };
        let tableless = first == "SELECT" && matches!(parsed, Some(crate::sql::ast::Stmt::Select(ref s)) if s.rest.is_empty() && s.with.is_empty() && matches!(&s.first, crate::sql::ast::Core::Select { from: None, .. }) && !sqls[0].to_ascii_uppercase()[6..].contains("SELECT"));
        if (self.db.is_none() || tableless) && first == "SELECT" && self.scratch.is_none() {
            let m = Database::in_memory().map_err(|e| mysql_error(&e, None))?;
            // The role's limits hold here too (a table-free recursive query is still a query).
            self.limit_role(&m);
            self.scratch = Some(m);
        }
        let db = match (&self.db, &self.scratch) {
            (_, Some(m)) if tableless => m,
            (Some(d), _) => d,
            (None, Some(m)) if first == "SELECT" => m,
            _ => return Err(MyErr::new(1046, "3D000", "No database selected")),
        };
        let control = matches!(first.as_str(), "BEGIN" | "COMMIT" | "ROLLBACK" | "SAVEPOINT" | "RELEASE");
        // DDL commits the transaction open first, as MySQL's implicit commit does (and isn't
        // undone by a later ROLLBACK, there as here); it runs on its own.
        let ddl = matches!(first.as_str(), "CREATE" | "ALTER" | "DROP" | "RENAME") || (first == "DELETE" && sqls.len() == 2 && sqls[1].contains("sqlite_sequence"));
        // COMMIT or ROLLBACK with no transaction open: nothing to do, as in MySQL (SQLite calls
        // it an error).
        if matches!(first.as_str(), "COMMIT" | "ROLLBACK") && sqls.len() == 1 && sqls[0].split_whitespace().count() == 1 && !db.in_explicit() {
            return self.ok(c, 0, 0, more);
        }
        if ddl && db.in_explicit() {
            db.execute("COMMIT", &[]).map_err(|e| mysql_error(&e, dbname.as_deref()))?;
        }
        if !self.autocommit && !control && !ddl && !db.in_explicit() {
            // autocommit = 0: every statement is inside a transaction, which COMMIT ends.
            db.execute("BEGIN", &[]).map_err(|e| mysql_error(&e, dbname.as_deref()))?;
        }
        let params = binary.unwrap_or(&[]);
        let rows = matches!(first.as_str(), "SELECT" | "WITH" | "VALUES" | "PRAGMA" | "EXPLAIN") || sqls[0].to_ascii_uppercase().contains("RETURNING");
        if sqls.len() == 1 && rows {
            if matches!(first.as_str(), "SELECT" | "WITH") && self.full_group_by() {
                if let Some(crate::sql::ast::Stmt::Select(sel)) = &parsed {
                    if let Some((code, msg)) = groupby::check(db, dbname.as_deref().unwrap_or(""), sel) {
                        return Err(MyErr::new(code, "42000", msg));
                    }
                }
            }
            return self.rows(c, db, &sqls[0], params, more, binary.is_some(), dbname.as_deref());
        }
        let before = db.last_insert_rowid();
        let (seen0, changed0) = db.update_rows.get();
        let mut changed = 0;
        for s in sqls {
            changed = db.execute(s, params).map_err(|e| mysql_error(&e, dbname.as_deref()))?;
        }
        // An UPDATE's affected rows are those it changed, unless the client asked for the rows
        // it found (CLIENT_FOUND_ROWS), as MySQL counts them (docs/dialect.md, 17).
        let (seen1, changed1) = db.update_rows.get();
        if first == "UPDATE" && seen1 > seen0 && self.caps & CLIENT_FOUND_ROWS == 0 {
            changed = (changed1 - changed0) as usize;
        }
        let after = db.last_insert_rowid();
        let id = if after != before { after.max(0) as u64 } else { 0 };
        if id != 0 {
            self.last_id = id;
        }
        self.ok(c, changed as u64, id, more)
    }

    #[allow(clippy::too_many_arguments)]
    fn rows(&self, c: &mut C, db: &Database, sql: &str, params: &[Value], more: bool, binary: bool, dbname: Option<&str>) -> R<()> {
        let types = self.types.borrow_mut().take();
        let types = types.as_deref();
        let described = db.describe_reading(sql).map_err(|e| mysql_error(&e, dbname))?;
        // A SELECT runs inside the read its columns were described under.
        let Some((cols, _read)) = described else {
            // Not a SELECT (PRAGMA, RETURNING): all its rows, then sent.
            let r = db.query(sql, params).map_err(|e| mysql_error(&e, dbname))?;
            // No columns (a PRAGMA that sets, `PRAGMA foreign_keys = ON`): MySQL's OK, as for any
            // statement without a result. A result set of 0 columns can't be sent: its first
            // packet, the count 0, is what an OK starts with, so the client took it for one and
            // the rest of the answer was read as the next statement's, which then never came.
            if r.columns.is_empty() {
                return self.ok(c, 0, 0, more);
            }
            let cols: Vec<(String, Option<Affinity>)> = r.columns.iter().map(|n| (n.clone(), None)).collect();
            let defs = self.defs(&cols, r.rows.first().map(|x| x.as_slice()));
            self.header(c, &defs).map_err(io_err)?;
            for row in &r.rows {
                self.row(c, row, &defs, binary)?;
            }
            return self.end_rows(c, more).map_err(io_err);
        };
        // The binary protocol gives each column one type, and a column without one fixed (an
        // expression, a DECIMAL's NUMERIC) may hold integers in some rows and reals in others:
        // then all the rows first, and each such column's type from all of them.
        let fixed = |a: &Option<Affinity>| matches!(a, Some(Affinity::Integer | Affinity::Real | Affinity::Text));
        // A column whose type MySQL's rules gave (mysql/types.rs) is one type in every row.
        let known = |i: usize| types.is_some_and(|t| t.len() == cols.len() && matches!(t[i], Some(mysql::Ty::Int(_) | mysql::Ty::Dec(..) | mysql::Ty::Double | mysql::Ty::Text)));
        if binary && cols.iter().enumerate().any(|(i, (_, a))| !fixed(a) && !known(i)) {
            let mut all: Vec<Vec<Value>> = Vec::new();
            db.query_each(sql, params, &mut |row| {
                all.push(row.to_vec());
                true
            })
            .map_err(|e| mysql_error(&e, dbname))?;
            let mut defs = self.with_origins(db, sql, self.defs(&cols, all.first().map(|x| x.as_slice())));
            Self::typed(&mut defs, types);
            // A declared DECIMAL(p,s) keeps its type (with_origins), a typed column its own; the
            // others from their values.
            for (i, d) in defs.iter_mut().enumerate().filter(|(i, d)| !fixed(&cols[*i].1) && !known(*i) && !(d.ty == T_NEWDECIMAL && d.decimals != 31)) {
                let (mut int, mut real, mut text, mut blob) = (false, false, false, false);
                for row in &all {
                    match row.get(i) {
                        Some(Value::Integer(_)) => int = true,
                        Some(Value::Real(_)) => real = true,
                        Some(Value::Text(_)) => text = true,
                        Some(Value::Blob(_)) => blob = true,
                        _ => {}
                    }
                }
                let ty = if blob {
                    T_BLOB
                } else if text {
                    T_VAR_STRING
                } else if int && real {
                    T_NEWDECIMAL
                } else if real {
                    T_DOUBLE
                } else if int {
                    T_LONGLONG
                } else {
                    d.ty
                };
                if ty != d.ty {
                    let n = ColDef::new(&d.name, ty);
                    (d.ty, d.charset, d.length, d.flags, d.decimals) = (n.ty, n.charset, n.length, n.flags | (d.flags & !128), n.decimals);
                }
            }
            self.header(c, &defs).map_err(io_err)?;
            for row in &all {
                self.row(c, row, &defs, true)?;
            }
            return self.end_rows(c, more).map_err(io_err);
        }
        let mut defs: Option<Vec<ColDef>> = None;
        let mut failed: Option<MyErr> = None;
        let r = db.query_each(sql, params, &mut |row| {
            if defs.is_none() {
                let mut d = self.with_origins(db, sql, self.defs(&cols, Some(row)));
                Self::typed(&mut d, types);
                if let Err(e) = self.header(c, &d) {
                    failed = Some(io_err(e));
                    return false;
                }
                defs = Some(d);
            }
            match self.row(c, row, defs.as_ref().expect("made"), binary) {
                Ok(()) => true,
                Err(e) => {
                    failed = Some(e);
                    false
                }
            }
        });
        if let Some(e) = failed {
            return Err(e);
        }
        if let Err(e) = r {
            // An error after rows went: an ERR packet ends the result, as MySQL's does.
            return Err(mysql_error(&e, dbname));
        }
        if defs.is_none() {
            let mut d = self.with_origins(db, sql, self.defs(&cols, None));
            Self::typed(&mut d, types);
            self.header(c, &d).map_err(io_err)?;
        }
        self.end_rows(c, more).map_err(io_err)
    }

    fn row(&self, c: &mut C, row: &[Value], defs: &[ColDef], binary: bool) -> R<()> {
        if binary {
            let io_res = c
                .write_binary_row(row, defs)
                .map_err(|i| MyErr::new(1105, "HY000", format!("column {} holds values of more than one type (SQLite lets a column hold any), which a prepared statement's result can't carry: use a plain query, or CAST the column", defs[i].name)))?;
            io_res.map_err(io_err)
        } else {
            c.write_text_row_typed(row, defs).map_err(io_err)
        }
    }

    // ------------------------------------------------------------ the session's statements

    fn set(&mut self, c: &mut C, st: &[mysql::Tok], more: bool) -> R<()> {
        let solid: Vec<&mysql::Tok> = st.iter().filter(|t| t.k != mysql::K::Space).skip(1).collect();
        let up = |i: usize| solid.get(i).map(|t| t.t.to_ascii_uppercase()).unwrap_or_default();
        match up(0).as_str() {
            "NAMES" | "CHARSET" | "CHARACTER" => {
                let v = if up(0) == "CHARACTER" { up(2) } else { up(1) };
                let v = unquote(&v).to_ascii_uppercase();
                if !(v.starts_with("UTF8") || v == "DEFAULT" || v == "BINARY") {
                    return Err(MyErr::new(1115, "42000", format!("Unknown character set: '{v}' (phai-sql speaks utf8mb4 only)")));
                }
                return self.ok(c, 0, 0, more);
            }
            "TRANSACTION" => return self.ok(c, 0, 0, more),
            "SESSION" | "LOCAL" if up(1) == "TRANSACTION" => return self.ok(c, 0, 0, more),
            "GLOBAL" | "PERSIST" | "PERSIST_ONLY" => return Err(MyErr::new(1227, "42000", "Access denied; you need (at least one of) the SUPER or SYSTEM_VARIABLES_ADMIN privilege(s) for this operation")),
            _ => {}
        }
        // name = value [, name = value ...]
        let mut i = 0;
        while i < solid.len() {
            let mut name = solid[i].t.to_ascii_lowercase();
            if name == "session" || name == "local" {
                i += 1;
                name = solid.get(i).map(|t| t.t.to_ascii_lowercase()).unwrap_or_default();
            } else if name == "global" {
                return Err(MyErr::new(1227, "42000", "Access denied; you need the SYSTEM_VARIABLES_ADMIN privilege for SET GLOBAL"));
            }
            let user_var = name.starts_with('@') && !name.starts_with("@@");
            let name = name.trim_start_matches("@@").trim_start_matches("session.").trim_start_matches("local.").to_string();
            if name.starts_with("global.") {
                return Err(MyErr::new(1227, "42000", "Access denied; you need the SYSTEM_VARIABLES_ADMIN privilege for SET GLOBAL"));
            }
            i += 1;
            if solid.get(i).is_some_and(|t| t.t == "=" || t.t == ":=") {
                i += 1;
            }
            let mut value = Vec::new();
            while i < solid.len() && solid[i].t != "," {
                value.push(solid[i].t.clone());
                i += 1;
            }
            i += 1;
            let raw = value.join(" ");
            // The value of another variable: @@system or @user.
            let resolved = if raw.starts_with("@@") {
                self.var(&raw)
            } else if raw.starts_with('@') {
                Some(self.uvars.get(&raw.to_ascii_lowercase()).cloned().unwrap_or(Value::Null))
            } else {
                None
            };
            if user_var {
                let v = resolved.unwrap_or_else(|| match raw.parse::<i64>() {
                    Ok(n) => Value::Integer(n),
                    Err(_) if raw.eq_ignore_ascii_case("NULL") => Value::Null,
                    Err(_) => Value::Text(unquote(&raw)),
                });
                self.uvars.insert(name.clone(), v);
                continue;
            }
            let v = match resolved {
                Some(Value::Integer(n)) => n.to_string(),
                Some(Value::Text(t)) => t,
                Some(Value::Null) => "DEFAULT".to_string(),
                Some(other) => format!("{other:?}"),
                None => unquote(&raw),
            };
            let vu = v.to_ascii_uppercase();
            match name.as_str() {
                "autocommit" => {
                    let on = matches!(vu.as_str(), "1" | "ON" | "TRUE" | "DEFAULT");
                    if on && !self.autocommit {
                        // Turning autocommit back on commits the transaction open, as MySQL does.
                        if let Some(db) = &self.db {
                            if db.in_explicit() {
                                db.execute("COMMIT", &[]).map_err(|e| mysql_error(&e, self.db_name.as_deref()))?;
                            }
                        }
                    }
                    self.autocommit = on;
                }
                "time_zone" => {
                    // One time zone for each database (its own, else the server's): naming it is
                    // fine; another would need every TIMESTAMP moved, which phai-sql doesn't do.
                    let zone = self.zone;
                    if !(matches!(vu.as_str(), "SYSTEM" | "DEFAULT") || super::parse_time_zone(&v) == Some(zone)) {
                        return Err(MyErr::new(
                            1235,
                            "42000",
                            format!("phai-sql doesn't support this yet: time_zone '{v}': {} works in {} only (the zone it was made in; docs/dialect.md, 19)", self.db_name.as_deref().map_or("this server".to_string(), |d| format!("database {d}")), super::time_zone_text(zone)),
                        ));
                    }
                    // A zone named stays this connection's: a USE of a database kept in another
                    // is refused. SYSTEM / DEFAULT follow the database.
                    if matches!(vu.as_str(), "SYSTEM" | "DEFAULT") {
                        self.vars.remove("time_zone");
                    } else {
                        self.vars.insert("time_zone".into(), Value::Text(v.clone()));
                    }
                }
                "character_set_client" | "character_set_results" | "character_set_connection" => {
                    if !(vu.starts_with("UTF8") || vu == "NULL" || vu == "DEFAULT" || vu == "BINARY") {
                        return Err(MyErr::new(1115, "42000", format!("Unknown character set: '{v}' (phai-sql speaks utf8mb4 only)")));
                    }
                }
                "transaction_isolation" | "tx_isolation" | "sql_mode" | "names" | "sql_log_bin" | "net_write_timeout" | "net_read_timeout" | "wait_timeout" | "interactive_timeout" | "sql_select_limit" | "collation_connection" | "foreign_key_checks" | "unique_checks" | "sql_safe_updates" | "sql_auto_is_null" | "max_execution_time" | "group_concat_max_len" | "sql_quote_show_create" | "transaction_read_only" | "tx_read_only" | "lc_messages" | "profiling" | "sql_notes" | "information_schema_stats_expiry" | "optimizer_switch" | "long_query_time" => {
                    if name == "foreign_key_checks" {
                        if let Some(db) = &self.db {
                            let on = matches!(vu.as_str(), "1" | "ON");
                            db.execute(&format!("PRAGMA foreign_keys = {}", if on { "ON" } else { "OFF" }), &[]).map_err(|e| mysql_error(&e, self.db_name.as_deref()))?;
                        }
                    }
                    let val = v.parse::<i64>().map(Value::Integer).unwrap_or(Value::Text(v.clone()));
                    self.vars.insert(name.clone(), val);
                }
                other => return Err(MyErr::new(1193, "HY000", format!("Unknown system variable '{other}'"))),
            }
        }
        self.ok(c, 0, 0, more)
    }

    /// SELECT @@version_comment LIMIT 1 and the like: each @@variable replaced by its value
    /// (named after itself, as MySQL names the column), the rest left to the engine.
    fn select_vars(&mut self, c: &mut C, st: Vec<mysql::Tok>, more: bool) -> R<()> {
        let mut out = Vec::new();
        let solid_next = |t: &[mysql::Tok], i: usize| t.iter().skip(i).find(|x| x.k != mysql::K::Space).map(|x| x.t.to_ascii_uppercase());
        for (i, t) in st.iter().enumerate() {
            if t.k == mysql::K::Word && t.t.starts_with("@@") {
                let v = self.var(&t.t).ok_or_else(|| MyErr::new(1193, "HY000", format!("Unknown system variable '{}'", t.t.trim_start_matches("@@"))))?;
                let lit = match &v {
                    Value::Integer(n) => n.to_string(),
                    Value::Text(s) => format!("'{}'", s.replace('\'', "''")),
                    _ => "NULL".into(),
                };
                let next = solid_next(&st, i + 1);
                let aliased = next.as_deref() == Some("AS") || next.as_deref().is_some_and(|n| !matches!(n, "," | "FROM" | "LIMIT" | "WHERE" | ")" | "+" | "-" | "*" | "/" | "=" | "<" | ">" | "ORDER" | "UNION"));
                out.push(mysql::Tok { k: mysql::K::Word, t: if aliased { lit } else { format!("{lit} AS \"{}\"", t.t) } });
            } else {
                out.push(t.clone());
            }
        }
        let sql = mysql::join(&out);
        if self.db.is_none() {
            // Nothing to read from a file: the values alone, worked out by a database in memory.
            let mem = Database::in_memory().map_err(|e| mysql_error(&e, None))?;
            let r = mem.query(&sql, &[]).map_err(|e| mysql_error(&e, None))?;
            let names: Vec<&str> = r.columns.iter().map(String::as_str).collect();
            return self.send_rows(c, &names, r.rows, more);
        }
        let db = self.db.as_ref().expect("checked");
        self.rows(c, db, &sql, &[], more, false, self.db_name.as_deref())
    }

    fn database(&mut self, c: &mut C, w: &[String], st: &[mysql::Tok], more: bool) -> R<()> {
        let if_x = w.get(2).map(String::as_str) == Some("IF");
        let at = if if_x { if w[0] == "CREATE" { 5 } else { 4 } } else { 2 };
        // The name as written (the words above are upper-cased).
        let name = unquote(st.iter().filter(|t| t.k != mysql::K::Space).nth(at).map(|t| t.t.as_str()).unwrap_or(""));
        let path = db_file(&self.cfg.dir, &name)?;
        if w[0] == "CREATE" {
            if self.role != auth::UserRole::Owner {
                return Err(MyErr::new(1044, "42000", format!("Access denied for user '{}' to database '{name}' (this user only reads)", self.user)));
            }
            if path.exists() {
                if if_x {
                    return self.ok(c, 0, 0, more);
                }
                return Err(MyErr::new(1007, "HY000", format!("Can't create database '{name}'; database exists")));
            }
            // A new database is in WAL mode: readers and the writer don't wait for each other.
            let db = Database::create(&path).map_err(|e| mysql_error(&e, None))?;
            db.execute("PRAGMA journal_mode = WAL", &[]).map_err(|e| mysql_error(&e, None))?;
            // Its own time zone: the server's (the computer's unless told another), kept in
            // the file, so another server serves it in the same zone.
            super::set_database_time_zone(&db, self.cfg.time_zone).map_err(|e| mysql_error(&e, None))?;
            return self.ok(c, 1, 0, more);
        }
        // DROP DATABASE: as MySQL, an owner's; the tables dropped are the rows affected, and a
        // connection that was using it is left with no database. Refused while another
        // connection has it open (MySQL would drop it from under them; phai-sql doesn't).
        if self.role != auth::UserRole::Owner {
            return Err(MyErr::new(1044, "42000", format!("Access denied for user '{}' to database '{name}' (this user only reads)", self.user)));
        }
        if !path.exists() {
            if if_x {
                return self.ok(c, 0, 0, more);
            }
            return Err(MyErr::new(1008, "HY000", format!("Can't drop database '{name}'; database doesn't exist")));
        }
        let mine = self.held.as_ref().is_some_and(|h| h.is(&path));
        let kept = if mine {
            if self.db.as_ref().is_some_and(Database::in_explicit) {
                // MySQL commits a transaction before DDL; DROP DATABASE is DDL.
                let _ = self.db.as_ref().expect("checked").execute("COMMIT", &[]);
            }
            // Its own hold given back first, or the drop would count this connection.
            self.held = None;
            Some(self.db.take())
        } else {
            None
        };
        let r = inuse::drop_files(&path, || keys::open(&path).map(|db| db.tables().iter().filter(|t| !super::is_internal_table(&t.name)).count() as u64).unwrap_or(0));
        match r {
            Ok(n) => {
                if mine {
                    self.db_gen = self.db_gen.wrapping_add(1);
                    self.origins.borrow_mut().clear();
                    self.open = None;
                    self.db_name = None;
                }
                self.ok(c, n, 0, more)
            }
            Err(e) => {
                if let Some(db) = kept {
                    self.held = Some(inuse::InUse::take(&path));
                    self.db = db;
                }
                Err(match e {
                    inuse::DropError::InUse => MyErr::new(1235, "42000", format!("phai-sql doesn't support this yet: DROP DATABASE while another connection is using '{name}' (close it first)")),
                    inuse::DropError::Io(e) => MyErr::new(1010, "HY000", format!("Error dropping database (can't delete '{name}.phdb': {e})")),
                })
            }
        }
    }

    /// The server's statements about encrypted databases (docs/server-encryption.md), an owner's
    /// only. One that carries a password or a recovery key is taken only inside TLS or from this
    /// computer, is never logged (`loggable`) and can't be prepared.
    fn phai(&mut self, c: &mut C, w: &[String], st: &[mysql::Tok], more: bool) -> R<()> {
        let at = |i: usize| w.get(i).map(String::as_str).unwrap_or("");
        let syntax = || {
            MyErr::new(
                1064,
                "42000",
                "You have an error in your SQL syntax: PHAI UNLOCK DATABASE x PASSWORD '...' | PHAI UNLOCK DATABASE x RECOVERY KEY '...' | PHAI LOCK DATABASE x | PHAI ALTER DATABASE x REMEMBER KEY | PHAI ALTER DATABASE x FORGET KEY | PHAI CREATE DATABASE x ENCRYPTED PASSWORD '...' | PHAI SHOW ENCRYPTION",
            )
        };
        if self.role != auth::UserRole::Owner {
            return Err(MyErr::new(1227, "42000", "Access denied; you need to be an owner for PHAI statements"));
        }
        let secure = || if self.tls.is_some() || self.local { Ok(()) } else { Err(MyErr::new(3159, "HY000", "A password or a recovery key is taken only inside TLS or from this computer")) };
        let string = |i: usize| -> R<String> {
            let t = at(i);
            if t.len() >= 2 && t.starts_with('\'') && t.ends_with('\'') {
                Ok(unquote(t))
            } else {
                Err(syntax())
            }
        };
        if at(1) == "SHOW" && at(2) == "ENCRYPTION" && w.len() == 3 {
            let mut names: Vec<String> = std::fs::read_dir(&self.cfg.dir)
                .map_err(|e| MyErr::new(1105, "HY000", e.to_string()))?
                .filter_map(|e| e.ok())
                .filter_map(|e| e.file_name().to_str().and_then(|n| n.strip_suffix(".phdb")).map(str::to_string))
                .filter(|n| !n.starts_with('_'))
                .collect();
            names.sort();
            let yes = |b: bool| Value::Text(if b { "YES" } else { "NO" }.into());
            let rows = names
                .into_iter()
                .map(|n| {
                    let (enc, slots, server, held) = keys::status(&self.cfg.dir.join(format!("{n}.phdb")));
                    vec![Value::Text(n), yes(enc), yes(slots), yes(server), yes(!enc || held)]
                })
                .collect();
            return self.send_rows(c, &["Database", "Encrypted", "Key_slots", "Server_key", "Open"], rows, more);
        }
        if at(2) != "DATABASE" {
            return Err(syntax());
        }
        // The name as written (the words above are upper-cased).
        let name = unquote(st.iter().filter(|t| t.k != mysql::K::Space).nth(3).map(|t| t.t.as_str()).unwrap_or(""));
        let path = db_file(&self.cfg.dir, &name)?;
        let err = |e: Error| mysql_error(&e, Some(&name));
        let exists = || if path.exists() { Ok(()) } else { Err(MyErr::new(1049, "42000", format!("Unknown database '{name}'"))) };
        match (at(1), w.len()) {
            ("UNLOCK", 6) if at(4) == "PASSWORD" => {
                secure()?;
                exists()?;
                keys::unlock(&path, keys::Secret::Password(&string(5)?)).map_err(err)?;
            }
            ("UNLOCK", 7) if at(4) == "RECOVERY" && at(5) == "KEY" => {
                secure()?;
                exists()?;
                keys::unlock(&path, keys::Secret::Recovery(&string(6)?)).map_err(err)?;
            }
            ("LOCK", 4) => {
                exists()?;
                // With the server's own slot it would open again at the next USE: say so, rather
                // than seem locked.
                if keys::status(&path).2 {
                    return Err(MyErr::new(1105, "HY000", format!("Database '{name}' opens on its own on this server (REMEMBER KEY): PHAI ALTER DATABASE {name} FORGET KEY first, then LOCK")));
                }
                keys::lock(&path);
            }
            ("ALTER", 6) if at(4) == "REMEMBER" && at(5) == "KEY" => {
                exists()?;
                keys::remember(&path).map_err(err)?;
            }
            ("ALTER", 6) if at(4) == "FORGET" && at(5) == "KEY" => {
                exists()?;
                keys::forget(&path).map_err(err)?;
            }
            ("CREATE", 7) if at(4) == "ENCRYPTED" && at(5) == "PASSWORD" => {
                secure()?;
                if path.exists() {
                    return Err(MyErr::new(1007, "HY000", format!("Can't create database '{name}'; database exists")));
                }
                let recovery = keys::create(&path, &self.user, &string(6)?, self.cfg.time_zone).map_err(err)?;
                return self.send_rows(c, &["Recovery_key"], vec![vec![Value::Text(recovery)]], more);
            }
            _ => return Err(syntax()),
        }
        self.ok(c, 0, 0, more)
    }

    fn show(&mut self, c: &mut C, w: &[String], st: &[mysql::Tok], more: bool) -> R<()> {
        let at = |i: usize| w.get(i).map(String::as_str).unwrap_or("");
        let pattern = w.iter().position(|x| x == "LIKE").and_then(|i| w.get(i + 1)).map(|p| unquote(p));
        let keep = |s: &str| pattern.as_deref().is_none_or(|p| like(p, s));
        let mut k = 1;
        let full = at(k) == "FULL";
        if full {
            k += 1;
        }
        if matches!(at(k), "SESSION" | "GLOBAL" | "LOCAL") {
            k += 1;
        }
        let t = |s: &str| Value::Text(s.to_string());
        let t_ = t;
        match at(k) {
            "DATABASES" | "SCHEMAS" => {
                let mut names: Vec<String> = std::fs::read_dir(&self.cfg.dir)
                    .map_err(|e| MyErr::new(1105, "HY000", e.to_string()))?
                    .filter_map(|e| e.ok())
                    .filter_map(|e| e.file_name().to_str().and_then(|n| n.strip_suffix(".phdb")).map(str::to_string))
                    .filter(|n| !n.starts_with('_'))
                    .collect();
                // An AI or a guest: the databases it has a table of.
                names.retain(|n| self.grants(n).is_none_or(|g| !g.is_empty()));
                names.sort();
                names.insert(0, "information_schema".into());
                let rows = names.into_iter().filter(|n| keep(n)).map(|n| vec![Value::Text(n)]).collect();
                self.send_rows(c, &["Database"], rows, more)
            }
            "TABLES" if self.db_name.as_deref().is_some_and(|d| d.eq_ignore_ascii_case("information_schema")) => {
                let info = infoschema::build(&self.cfg.dir, &self.user, self.role == auth::UserRole::Owner).map_err(|e| mysql_error(&e, None))?;
                self.limit_role(&info);
                let rows = info.tables().iter().filter(|t| !t.name.starts_with("mysql_") && keep(&t.name)).map(|t| vec![t_(&t.name)]).collect();
                self.send_rows(c, &["Tables_in_information_schema"], rows, more)
            }
            "TABLES" if self.db_name.as_deref().is_some_and(|d| d.eq_ignore_ascii_case("mysql")) && !matches!(at(k + 1), "FROM" | "IN") => {
                let info = infoschema::build(&self.cfg.dir, &self.user, true).map_err(|e| mysql_error(&e, None))?;
                self.limit_role(&info);
                let rows = info.tables().iter().filter_map(|t| t.name.strip_prefix("mysql_")).filter(|n| keep(n)).map(|n| vec![t_(n)]).collect();
                self.send_rows(c, &["Tables_in_mysql"], rows, more)
            }
            "TABLES" if matches!(at(k + 1), "FROM" | "IN") => {
                // Another database's tables: it is opened to read them, and left as it was.
                let name = st.iter().filter(|x| x.k != mysql::K::Space).nth(k + 2).map(|x| unquote(&x.t)).unwrap_or_default();
                if name.eq_ignore_ascii_case("information_schema") {
                    let info = infoschema::build(&self.cfg.dir, &self.user, self.role == auth::UserRole::Owner).map_err(|e| mysql_error(&e, None))?;
                    self.limit_role(&info);
                    let rows = info.tables().iter().filter(|t| !t.name.starts_with("mysql_") && keep(&t.name)).map(|t| if full { vec![t_(&t.name), t_("SYSTEM VIEW")] } else { vec![t_(&t.name)] }).collect();
                    return if full { self.send_rows(c, &["Tables_in_information_schema", "Table_type"], rows, more) } else { self.send_rows(c, &["Tables_in_information_schema"], rows, more) };
                }
                // The `mysql` schema: an owner's (made from phai-sql's users, infoschema.rs).
                if name.eq_ignore_ascii_case("mysql") {
                    if self.role != auth::UserRole::Owner {
                        return Err(MyErr::new(1044, "42000", format!("Access denied for user '{}'@'localhost' to database 'mysql'", self.user)));
                    }
                    let info = infoschema::build(&self.cfg.dir, &self.user, true).map_err(|e| mysql_error(&e, None))?;
                    self.limit_role(&info);
                    let rows = info.tables().iter().filter_map(|t| t.name.strip_prefix("mysql_")).filter(|n| keep(n)).map(|n| if full { vec![t_(n), t_("BASE TABLE")] } else { vec![t_(n)] }).collect();
                    return if full { self.send_rows(c, &["Tables_in_mysql", "Table_type"], rows, more) } else { self.send_rows(c, &["Tables_in_mysql"], rows, more) };
                }
                let path = db_file(&self.cfg.dir, &name)?;
                let _held = inuse::InUse::take(&path);
                if !path.exists() {
                    return Err(MyErr::new(1049, "42000", format!("Unknown database '{name}'")));
                }
                let other = open_db(&path, &name)?;
                let g = self.grants(&name);
                let mut rows = Vec::new();
                for tb in other.tables().iter().filter(|x| !super::is_internal_table(&x.name) && keep(&x.name) && Self::sees(&g, &x.name)) {
                    rows.push(if full { vec![t(&tb.name), t("BASE TABLE")] } else { vec![t(&tb.name)] });
                }
                for v in other.views().iter().filter(|v| keep(&v.name) && Self::sees(&g, &v.name)) {
                    rows.push(if full { vec![t(&v.name), t("VIEW")] } else { vec![t(&v.name)] });
                }
                let col = format!("Tables_in_{name}");
                if full {
                    self.send_rows(c, &[&col, "Table_type"], rows, more)
                } else {
                    self.send_rows(c, &[&col], rows, more)
                }
            }
            "BINARY" if at(k + 1) == "LOGS" => Err(MyErr::new(1381, "HY000", "You are not using binary logging")),
            // There is no binary log: no events in it.
            "BINLOG" if at(k + 1) == "EVENTS" => self.send_rows(c, &["Log_name", "Pos", "Event_type", "Server_id", "End_log_pos", "Info"], Vec::new(), more),
            // No binary log, no replication: empty, as MySQL answers then.
            "MASTER" | "BINARY" if at(k + 1) == "STATUS" || at(k + 2) == "STATUS" => self.send_rows(c, &["File", "Position", "Binlog_Do_DB", "Binlog_Ignore_DB", "Executed_Gtid_Set"], Vec::new(), more),
            "SLAVE" | "REPLICA" if at(k + 1) == "STATUS" => self.send_rows(c, &["Slave_IO_State", "Master_Host", "Master_User", "Master_Port"], Vec::new(), more),
            "SLAVE" | "REPLICA" if matches!(at(k + 1), "HOSTS") => self.send_rows(c, &["Server_id", "Host", "Port", "Master_id", "Slave_UUID"], Vec::new(), more),
            "TABLES" => {
                let g = self.grants(&self.db_name.clone().unwrap_or_default());
                let db = self.need_db()?;
                let mut rows = Vec::new();
                for tb in db.tables().iter().filter(|x| !super::is_internal_table(&x.name)) {
                    if keep(&tb.name) && Self::sees(&g, &tb.name) {
                        rows.push(if full { vec![t(&tb.name), t("BASE TABLE")] } else { vec![t(&tb.name)] });
                    }
                }
                for v in db.views() {
                    if keep(&v.name) && Self::sees(&g, &v.name) {
                        rows.push(if full { vec![t(&v.name), t("VIEW")] } else { vec![t(&v.name)] });
                    }
                }
                let col = format!("Tables_in_{}", self.db_name.clone().unwrap_or_default());
                if full {
                    self.send_rows(c, &[&col, "Table_type"], rows, more)
                } else {
                    self.send_rows(c, &[&col], rows, more)
                }
            }
            "COLUMNS" | "FIELDS" => {
                // SHOW COLUMNS FROM [db.]t [FROM db]: information_schema's and `mysql`'s tables
                // from their tables made now; another database's as the current one's.
                let solid: Vec<&mysql::Tok> = st.iter().filter(|x| x.k != mysql::K::Space).collect();
                let mut name = solid.get(k + 2).map(|x| unquote(&x.t)).unwrap_or_default();
                let mut qual: Option<String> = None;
                if solid.get(k + 3).is_some_and(|x| x.t == ".") {
                    qual = Some(name.clone());
                    name = solid.get(k + 4).map(|x| unquote(&x.t)).unwrap_or_default();
                } else if solid.get(k + 3).is_some_and(|x| x.t.eq_ignore_ascii_case("FROM") || x.t.eq_ignore_ascii_case("IN")) {
                    qual = solid.get(k + 4).map(|x| unquote(&x.t));
                }
                // In information_schema or `mysql` (after USE), a table named alone is theirs.
                let qual = qual.or_else(|| self.db_name.clone().filter(|d| d.eq_ignore_ascii_case("mysql") || d.eq_ignore_ascii_case("information_schema")));
                match qual.as_deref() {
                    Some(q) if q.eq_ignore_ascii_case("mysql") || q.eq_ignore_ascii_case("information_schema") => {
                        let mysql_db = q.eq_ignore_ascii_case("mysql");
                        if mysql_db && self.role != auth::UserRole::Owner {
                            return Err(MyErr::new(1142, "42000", format!("SELECT command denied to user '{}'@'localhost' for table '{name}'", self.user)));
                        }
                        let info = infoschema::build(&self.cfg.dir, &self.user, self.role == auth::UserRole::Owner).map_err(|e| mysql_error(&e, None))?;
                        self.limit_role(&info);
                        let tname = if mysql_db { format!("mysql_{}", name.to_ascii_lowercase()) } else { name.clone() };
                        if info.table(&tname).is_none() {
                            return Err(MyErr::new(1146, "42S02", format!("Table '{q}.{name}' doesn't exist")));
                        }
                        self.columns_in(c, &info, &tname, full, more)
                    }
                    _ => {
                        let dbn = qual.clone().or_else(|| self.db_name.clone()).unwrap_or_default();
                        if !Self::sees(&self.grants(&dbn), &name) {
                            return Err(self.denied(&name));
                        }
                        self.columns(c, &name, full, more)
                    }
                }
            }
            "CREATE" if at(k + 1) == "TABLE" || at(k + 1) == "VIEW" => {
                let name = st.iter().filter(|x| x.k != mysql::K::Space).nth(k + 2).map(|x| unquote(&x.t)).unwrap_or_default();
                if !Self::sees(&self.grants(&self.db_name.clone().unwrap_or_default()), &name) {
                    return Err(self.denied(&name));
                }
                let db = self.need_db()?;
                if let Some(v) = db.views().into_iter().find(|v| v.name.eq_ignore_ascii_case(&name)) {
                    let sql = showcreate::mysql_view(&v).map_err(|e| mysql_error(&e, self.db_name.as_deref()))?;
                    return self.send_rows(c, &["View", "Create View", "character_set_client", "collation_connection"], vec![vec![t(&v.name), t(&sql), t("utf8mb4"), t("utf8mb4_bin")]], more);
                }
                let tb = db.table(&name).ok_or_else(|| MyErr::new(1146, "42S02", format!("Table '{}.{name}' doesn't exist", self.db_name.clone().unwrap_or_default())))?;
                // In MySQL's form, so that it can be given back (showcreate.rs).
                let sql = showcreate::mysql_create(db, &tb).map_err(|e| mysql_error(&e, self.db_name.as_deref()))?;
                self.send_rows(c, &["Table", "Create Table"], vec![vec![t(&tb.name), t(&sql)]], more)
            }
            "TABLE" if at(k + 1) == "STATUS" => {
                let g = self.grants(&self.db_name.clone().unwrap_or_default());
                let db = self.need_db()?;
                let mut rows = Vec::new();
                let n = Value::Null;
                for tb in db.tables().iter().filter(|x| !super::is_internal_table(&x.name) && keep(&x.name) && Self::sees(&g, &x.name)) {
                    rows.push(vec![t(&tb.name), t("InnoDB"), Value::Integer(10), t("Dynamic"), n.clone(), n.clone(), n.clone(), n.clone(), n.clone(), n.clone(), n.clone(), n.clone(), n.clone(), n.clone(), t("utf8mb4_bin"), n.clone(), t(""), t("")]);
                }
                for v in db.views().iter().filter(|v| keep(&v.name) && Self::sees(&g, &v.name)) {
                    let mut r = vec![t(&v.name)];
                    r.extend(std::iter::repeat_n(Value::Null, 16));
                    r.push(t("VIEW"));
                    rows.push(r);
                }
                self.send_rows(c, &["Name", "Engine", "Version", "Row_format", "Rows", "Avg_row_length", "Data_length", "Max_data_length", "Index_length", "Data_free", "Auto_increment", "Create_time", "Update_time", "Check_time", "Collation", "Checksum", "Create_options", "Comment"], rows, more)
            }
            "TRIGGERS" => {
                // In MySQL's form; one that can't be (WHEN, UPDATE OF, INSTEAD OF) is refused,
                // rather than a dump that leaves it out without a word.
                let g = self.grants(&self.db_name.clone().unwrap_or_default());
                let db = self.need_db()?;
                let r = db.query("SELECT tbl_name, sql FROM sqlite_schema WHERE type = 'trigger' ORDER BY name", &[]).map_err(|e| mysql_error(&e, None))?;
                let mut rows = Vec::new();
                for row in &r.rows {
                    let (Value::Text(tn), Value::Text(sql)) = (&row[0], &row[1]) else { continue };
                    if !keep(tn) || !Self::sees(&g, tn) {
                        continue;
                    }
                    let (name, event, table, timing, create) = showcreate::mysql_trigger(sql).map_err(|e| mysql_error(&e, None))?;
                    let stmt = create.split_once("FOR EACH ROW ").map(|(_, b)| b.to_string()).unwrap_or_default();
                    rows.push(vec![t(&name), t(&event), t(&table), t(&stmt), t(&timing), Value::Null, t(""), t("root@%"), t("utf8mb4"), t("utf8mb4_bin"), t("utf8mb4_bin")]);
                }
                self.send_rows(c, &["Trigger", "Event", "Table", "Statement", "Timing", "Created", "sql_mode", "Definer", "character_set_client", "collation_connection", "Database Collation"], rows, more)
            }
            "CREATE" if at(k + 1) == "TRIGGER" => {
                let name = st.iter().filter(|x| x.k != mysql::K::Space).nth(k + 2).map(|x| unquote(&x.t)).unwrap_or_default();
                let db = self.need_db()?;
                let r = db.query("SELECT sql FROM sqlite_schema WHERE type = 'trigger' AND name = ?1 COLLATE NOCASE", &[Value::Text(name.clone())]).map_err(|e| mysql_error(&e, None))?;
                let Some(Value::Text(sql)) = r.rows.first().map(|r| r[0].clone()) else {
                    return Err(MyErr::new(1360, "HY000", "Trigger does not exist"));
                };
                let (tname, _, _, _, create) = showcreate::mysql_trigger(&sql).map_err(|e| mysql_error(&e, None))?;
                let on: Option<String> = db.query("SELECT tbl_name FROM sqlite_schema WHERE type = 'trigger' AND name = ?1 COLLATE NOCASE", &[Value::Text(name.clone())]).ok().and_then(|r| r.rows.first().and_then(|r| match &r[0] { Value::Text(x) => Some(x.clone()), _ => None }));
                if !Self::sees(&self.grants(&self.db_name.clone().unwrap_or_default()), on.as_deref().unwrap_or("")) {
                    return Err(MyErr::new(1360, "HY000", "Trigger does not exist"));
                }
                self.send_rows(c, &["Trigger", "sql_mode", "SQL Original Statement", "character_set_client", "collation_connection", "Database Collation", "Created"], vec![vec![t(&tname), t(""), t(&create), t("utf8mb4"), t("utf8mb4_bin"), t("utf8mb4_bin"), Value::Null]], more)
            }
            "INDEX" | "INDEXES" | "KEYS" => {
                let name = st.iter().filter(|x| x.k != mysql::K::Space).nth(k + 2).map(|x| unquote(&x.t)).unwrap_or_default();
                if !Self::sees(&self.grants(&self.db_name.clone().unwrap_or_default()), &name) {
                    return Err(self.denied(&name));
                }
                let db = self.need_db()?;
                let tb = db.table(&name).ok_or_else(|| MyErr::new(1146, "42S02", format!("Table '{}.{name}' doesn't exist", self.db_name.clone().unwrap_or_default())))?;
                let mut rows = Vec::new();
                if let Some(a) = tb.rowid_alias {
                    rows.push(vec![t(&tb.name), Value::Integer(0), t("PRIMARY"), Value::Integer(1), t(&tb.columns[a].name), t("A"), Value::Null, Value::Null, Value::Null, t(""), t("BTREE"), t(""), t(""), t("YES"), Value::Null]);
                }
                for ix in db.indexes().iter().filter(|i| i.table.eq_ignore_ascii_case(&tb.name)) {
                    let unique = ix.sql.as_deref().is_none_or(|s| s.to_ascii_uppercase().contains("UNIQUE"));
                    let kname = if ix.sql.is_none() && !tb.primary_key.is_empty() && ix.name.ends_with("_1") { "PRIMARY".to_string() } else { mysql::key_name(&tb.name, &ix.name) };
                    for (seq, col) in ix.columns.iter().flatten().enumerate() {
                        let nullable = tb.columns.iter().find(|x| x.name.eq_ignore_ascii_case(&col.name)).is_some_and(|x| !x.not_null);
                        rows.push(vec![t(&tb.name), Value::Integer(i64::from(!unique)), t(&kname), Value::Integer(seq as i64 + 1), t(&col.name), t(if col.desc { "D" } else { "A" }), Value::Null, Value::Null, Value::Null, t(if nullable { "YES" } else { "" }), t("BTREE"), t(""), t(""), t("YES"), Value::Null]);
                    }
                }
                self.send_rows(c, &["Table", "Non_unique", "Key_name", "Seq_in_index", "Column_name", "Collation", "Cardinality", "Sub_part", "Packed", "Null", "Index_type", "Comment", "Index_comment", "Visible", "Expression"], rows, more)
            }
            "VARIABLES" => {
                let rows = system_vars(self).into_iter().map(|(n, _)| n).filter(|n| keep(n)).map(|n| vec![t(n), self.var(n).map(|v| match v { Value::Integer(i) => t(&i.to_string()), v => v }).unwrap_or(Value::Null)]).collect();
                self.send_rows(c, &["Variable_name", "Value"], rows, more)
            }
            "STATUS" => {
                // Counted by the server since it started; what phai-sql has no counterpart for
                // (MyISAM's key cache and the like) is 0.
                use super::stats::*;
                let n = |v: u64| v.to_string();
                let rows: Vec<(&str, String)> = vec![
                    ("Aborted_clients", n(0)),
                    ("Aborted_connects", n(get(&ABORTED_CONNECTS))),
                    ("Bytes_received", n(get(&BYTES_RECEIVED))),
                    ("Bytes_sent", n(get(&BYTES_SENT))),
                    ("Connections", n(get(&CONNECTIONS))),
                    ("Com_select", n(get(&COM_SELECT))),
                    ("Created_tmp_disk_tables", n(crate::counters::get(&crate::counters::TMP_DISK_TABLES))),
                    ("Created_tmp_tables", n(crate::counters::get(&crate::counters::TMP_TABLES))),
                    ("Handler_read_first", n(crate::counters::get(&crate::counters::FULL_SCANS))),
                    ("Handler_read_rnd", n(0)),
                    ("Handler_read_rnd_next", n(crate::counters::get(&crate::counters::ROWS_SCANNED))),
                    ("Key_blocks_unused", n(0)),
                    ("Key_blocks_used", n(0)),
                    ("Key_read_requests", n(0)),
                    ("Key_reads", n(0)),
                    ("Key_write_requests", n(0)),
                    ("Key_writes", n(0)),
                    ("Max_used_connections", n(get(&MAX_OPEN))),
                    ("Open_files", n(get(&OPEN_FILES))),
                    ("Opened_tables", n(get(&OPENED))),
                    ("Qcache_hits", n(0)),
                    ("Qcache_inserts", n(0)),
                    ("Qcache_not_cached", n(0)),
                    ("Select_full_join", n(crate::counters::get(&crate::counters::FULL_JOINS))),
                    ("Select_range_check", n(0)),
                    ("Select_scan", n(crate::counters::get(&crate::counters::FIRST_SCANS))),
                    ("Slow_launch_threads", n(get(&SLOW_LAUNCHES))),
                    ("Slow_queries", n(get(&SLOW_QUERIES))),
                    ("Sort_merge_passes", n(crate::counters::get(&crate::counters::SORT_MERGES))),
                    // Range sorts aren't told apart: every sort is in Sort_scan.
                    ("Sort_range", n(0)),
                    ("Sort_rows", n(crate::counters::get(&crate::counters::SORT_ROWS))),
                    ("Sort_scan", n(crate::counters::get(&crate::counters::SORTS))),
                    ("Table_locks_immediate", n(crate::counters::get(&crate::counters::LOCKS_TAKEN).saturating_sub(crate::counters::get(&crate::counters::LOCK_WAITS)))),
                    ("Table_locks_waited", n(crate::counters::get(&crate::counters::LOCK_WAITS))),
                    ("Questions", n(get(&QUESTIONS))),
                    ("Queries", n(get(&QUESTIONS))),
                    ("Ssl_cipher", self.tls.as_ref().map_or(String::new(), |t| t.1.clone())),
                    ("Ssl_version", self.tls.as_ref().map_or(String::new(), |t| t.0.clone())),
                    ("Threads_connected", n(get(&OPEN))),
                    ("Threads_created", n(get(&CONNECTIONS))),
                    ("Threads_running", n(1)),
                    ("Uptime", n(uptime())),
                    ("Uptime_since_flush_status", n(uptime())),
                ];
                let rows = rows.into_iter().filter(|(k, _)| keep(k)).map(|(k, v)| vec![t(k), t(&v)]).collect();
                self.send_rows(c, &["Variable_name", "Value"], rows, more)
            }
            "WARNINGS" | "ERRORS" => self.send_rows(c, &["Level", "Code", "Message"], Vec::new(), more),
            "ENGINES" | "STORAGE" => self.send_rows(c, &["Engine", "Support", "Comment", "Transactions", "XA", "Savepoints"], vec![vec![t("InnoDB"), t("DEFAULT"), t("phai-sql: SQLite's file format, transactional"), t("YES"), t("NO"), t("YES")]], more),
            "CHARSET" | "CHARACTER" => self.send_rows(c, &["Charset", "Description", "Default collation", "Maxlen"], vec![vec![t("utf8mb4"), t("UTF-8 Unicode"), t("utf8mb4_bin"), Value::Integer(4)]], more),
            "COLLATION" => self.send_rows(c, &["Collation", "Charset", "Id", "Default", "Compiled", "Sortlen", "Pad_attribute"], vec![vec![t("utf8mb4_bin"), t("utf8mb4"), Value::Integer(46), t("Yes"), t("Yes"), Value::Integer(1), t("NO PAD")]], more),
            "GRANTS" => {
                // SHOW GRANTS [FOR u]: the rights the user has here (users.rs); another's only for an owner.
                let solid: Vec<&mysql::Tok> = st.iter().filter(|x| x.k != mysql::K::Space).collect();
                let mut who = self.user.clone();
                let mut host: Option<String> = None;
                if let Some(f) = solid.iter().position(|x| x.t.eq_ignore_ascii_case("FOR")) {
                    // 'u'@'h': the host, after the @ (a part of its own, or in one word).
                    let unq = |tk: &mysql::Tok| match tk.k {
                        mysql::K::Str => tk.t[1..tk.t.len() - 1].replace("''", "'"),
                        mysql::K::Name => tk.t.trim_matches('"').trim_matches('`').to_string(),
                        _ => tk.t.clone(),
                    };
                    if solid.get(f + 2).is_some_and(|x| x.t == "@") {
                        host = solid.get(f + 3).map(|x| unq(x));
                    } else if let Some((_, h)) = solid.get(f + 1).and_then(|x| x.t.split_once('@')) {
                        host = Some(h.trim_matches('\'').trim_matches('`').to_string());
                    }
                    let tk = solid.get(f + 1).ok_or_else(|| MyErr::new(1064, "42000", "You have an error in your SQL syntax: SHOW GRANTS FOR needs a user"))?;
                    let name = match tk.k {
                        mysql::K::Str => tk.t[1..tk.t.len() - 1].replace("''", "'"),
                        mysql::K::Name => tk.t.trim_matches('"').to_string(),
                        _ => tk.t.split('@').next().unwrap_or("").to_string(),
                    };
                    if !name.eq_ignore_ascii_case("CURRENT_USER") && name != self.user {
                        if self.role != auth::UserRole::Owner {
                            return Err(MyErr::new(1044, "42000", format!("Access denied for user '{}'@'localhost' to database 'mysql'", self.user)));
                        }
                        who = name;
                    }
                }
                let lines = match &host {
                    Some(h) => super::users::grants_for(&self.cfg.dir, &who, h),
                    None => super::users::grants_of(&self.cfg.dir, &who),
                }
                .map_err(|(code, state, msg)| MyErr::new(code, state, msg))?;
                let shown_host = auth::host_of(&self.cfg.dir, &who).unwrap_or_else(|_| "%".into());
                let rows = lines.iter().map(|l| vec![t(l)]).collect();
                self.send_rows(c, &[&format!("Grants for {who}@{shown_host}")], rows, more)
            }
            "PROCESSLIST" => {
                let row = vec![Value::Integer(i64::from(self.id)), t(&self.user), t("localhost"), self.db_name.clone().map_or(Value::Null, Value::Text), t("Query"), Value::Integer(0), t("starting"), t("SHOW PROCESSLIST")];
                self.send_rows(c, &["Id", "User", "Host", "db", "Command", "Time", "State", "Info"], vec![row], more)
            }
            other => Err(MyErr::new(1235, "42000", format!("phai-sql doesn't support this yet: SHOW {other}"))),
        }
    }

    /// DESCRIBE t, SHOW [FULL] COLUMNS FROM t.
    fn columns(&self, c: &mut C, name: &str, full: bool, more: bool) -> R<()> {
        let db = self.need_db()?;
        self.columns_in(c, db, name, full, more)
    }

    /// SHOW COLUMNS of a table of `db` (the current database, or information_schema's / the
    /// `mysql` schema's tables).
    fn columns_in(&self, c: &mut C, db: &Database, name: &str, full: bool, more: bool) -> R<()> {
        // A view: its columns, by what its SELECT gives.
        if db.views().iter().any(|v| v.name.eq_ignore_ascii_case(name)) {
            let cols = db.describe(&format!("SELECT * FROM \"{}\"", name.replace('"', "\"\""))).map_err(|e| mysql_error(&e, self.db_name.as_deref()))?.unwrap_or_default();
            let t = |s: &str| Value::Text(s.to_string());
            let rows = cols.iter().map(|(n, aff)| {
                let ty = match aff {
                    Some(Affinity::Integer) => "bigint",
                    Some(Affinity::Real) => "double",
                    Some(Affinity::Text) => "text",
                    _ => "blob",
                };
                if full {
                    vec![t(n), t(ty), Value::Null, t("YES"), t(""), Value::Null, t(""), t("select"), t("")]
                } else {
                    vec![t(n), t(ty), t("YES"), t(""), Value::Null, t("")]
                }
            }).collect();
            return if full {
                self.send_rows(c, &["Field", "Type", "Collation", "Null", "Key", "Default", "Extra", "Privileges", "Comment"], rows, more)
            } else {
                self.send_rows(c, &["Field", "Type", "Null", "Key", "Default", "Extra"], rows, more)
            };
        }
        let tb = db.table(name).ok_or_else(|| MyErr::new(1146, "42S02", format!("Table '{}.{name}' doesn't exist", self.db_name.clone().unwrap_or_default())))?;
        let t = |s: &str| Value::Text(s.to_string());
        let checks = crate::sql::dml::checks_named(&tb.sql);
        let indexes = db.indexes();
        let mut rows = Vec::new();
        for (i, col) in tb.columns.iter().enumerate() {
            let pk = col.primary_key || tb.primary_key.iter().any(|p| p.eq_ignore_ascii_case(&col.name));
            let first_of = |unique: bool| indexes.iter().filter(|ix| ix.table.eq_ignore_ascii_case(&tb.name)).any(|ix| ix.sql.as_deref().is_none_or(|s| s.to_ascii_uppercase().contains("UNIQUE")) == unique && ix.columns.as_ref().and_then(|c| c.first()).is_some_and(|c| c.name.eq_ignore_ascii_case(&col.name)));
            let key = if pk { "PRI" } else if first_of(true) { "UNI" } else if first_of(false) { "MUL" } else { "" };
            let extra = if Some(i) == tb.rowid_alias && tb.sql.to_ascii_uppercase().contains("AUTOINCREMENT") { "auto_increment" } else { "" };
            let ty = showcreate::column_type(&tb, i, &checks).map_err(|e| mysql_error(&e, self.db_name.as_deref()))?;
            let null = if col.not_null || pk { "NO" } else { "YES" };
            let default = col.default.as_ref().map_or(Value::Null, |v| match v {
                Value::Text(s) => Value::Text(s.clone()),
                Value::Integer(n) => t(&n.to_string()),
                Value::Real(r) => t(&real_text(*r)),
                other => other.clone(),
            });
            if full {
                rows.push(vec![t(&col.name), t(&ty), if col.affinity == Affinity::Text { t("utf8mb4_bin") } else { Value::Null }, t(null), t(key), default, t(extra), t("select,insert,update,references"), t("")]);
            } else {
                rows.push(vec![t(&col.name), t(&ty), t(null), t(key), default, t(extra)]);
            }
        }
        if full {
            self.send_rows(c, &["Field", "Type", "Collation", "Null", "Key", "Default", "Extra", "Privileges", "Comment"], rows, more)
        } else {
            self.send_rows(c, &["Field", "Type", "Null", "Key", "Default", "Extra"], rows, more)
        }
    }

    /// COM_FIELD_LIST (old clients' tab completion): the table's columns, then the end.
    fn field_list(&self, c: &mut C, body: &[u8]) -> R<()> {
        let name = String::from_utf8_lossy(body.split(|&b| b == 0).next().unwrap_or(&[])).into_owned();
        if !Self::sees(&self.grants(&self.db_name.clone().unwrap_or_default()), &name) {
            return Err(self.denied(&name));
        }
        let db = self.need_db()?;
        let tb = db.table(&name).ok_or_else(|| MyErr::new(1146, "42S02", format!("Table '{}.{name}' doesn't exist", self.db_name.clone().unwrap_or_default())))?;
        for col in &tb.columns {
            let mut d = ColDef::new(&col.name, match col.affinity {
                Affinity::Integer => T_LONGLONG,
                Affinity::Real => T_DOUBLE,
                Affinity::Blob => T_BLOB,
                _ => T_VAR_STRING,
            });
            d.table = tb.name.clone();
            let mut p = d.encode();
            p.push(0xfb);
            c.write(&p).map_err(io_err)?;
        }
        self.end_rows(c, false).map_err(io_err)
    }

    // ------------------------------------------------------------ prepared statements

    /// A statement on information_schema or the `mysql` schema, as SQLite SQL on their tables
    /// (infoschema.rs builds them): None when it touches neither.
    fn virtual_sql(&self, st: &[mysql::Tok]) -> R<Option<String>> {
        // The `mysql` schema (users, grants): an owner reads it, made from phai-sql's own users
        // (infoschema.rs); anyone else is answered as MySQL answers a user without the right to
        // read it, with 1142, which clients take as "no such rights".
        let mysql_at = |w: &[mysql::Tok]| (w[0].k == mysql::K::Word || w[0].k == mysql::K::Name) && w[0].t.trim_matches('"').eq_ignore_ascii_case("mysql") && w[1].t == "." && matches!(w[2].k, mysql::K::Word | mysql::K::Name);
        // After USE mysql: its tables named alone, after FROM or JOIN.
        let in_mysql_db = self.db_name.as_deref().is_some_and(|d| d.eq_ignore_ascii_case("mysql"));
        const MYSQL_TABLES: [&str; 10] = ["user", "db", "tables_priv", "columns_priv", "procs_priv", "proxies_priv", "role_edges", "default_roles", "global_grants", "password_history"];
        let in_mysql = in_mysql_db || st.windows(3).any(mysql_at);
        if in_mysql && self.role != auth::UserRole::Owner {
            let table = st.windows(3).find(|w| mysql_at(w)).map(|w| w[2].t.trim_matches('"').to_string()).unwrap_or_default();
            return Err(MyErr::new(1142, "42000", format!("SELECT command denied to user '{}'@'localhost' for table '{table}'", self.user)));
        }
        // information_schema: the statement runs on its tables, made now (infoschema.rs).
        let names_it = |t: &mysql::Tok| (t.k == mysql::K::Word || t.k == mysql::K::Name) && t.t.trim_matches('"').eq_ignore_ascii_case("information_schema");
        let in_info = self.db_name.as_deref().is_some_and(|d| d.eq_ignore_ascii_case("information_schema"));
        if in_info || in_mysql || st.iter().any(names_it) {
            let mut toks = Vec::with_capacity(st.len());
            let mut i = 0;
            while i < st.len() {
                if names_it(&st[i]) && st.get(i + 1).is_some_and(|t| t.t == ".") {
                    i += 2;
                    continue;
                }
                if in_mysql_db && matches!(st[i].k, mysql::K::Word | mysql::K::Name) && MYSQL_TABLES.iter().any(|n| st[i].t.trim_matches('"').eq_ignore_ascii_case(n)) && toks.iter().rev().find(|t: &&mysql::Tok| t.k != mysql::K::Space).is_some_and(|t| t.t.eq_ignore_ascii_case("FROM") || t.t.eq_ignore_ascii_case("JOIN")) {
                    let mut t = st[i].clone();
                    t.k = mysql::K::Name;
                    t.t = format!("\"mysql_{}\"", st[i].t.trim_matches('"').to_ascii_lowercase());
                    toks.push(t);
                    i += 1;
                    continue;
                }
                if i + 2 < st.len() && mysql_at(&st[i..i + 3]) {
                    let mut t = st[i + 2].clone();
                    t.k = mysql::K::Name;
                    t.t = format!("\"mysql_{}\"", st[i + 2].t.trim_matches('"').to_ascii_lowercase());
                    toks.push(t);
                    i += 3;
                    continue;
                }
                toks.push(st[i].clone());
                i += 1;
            }
            let cx = mysql::Ctx { db: self.db_name.as_deref(), user: &self.user, conn_id: self.id, last_id: self.last_id, version: VERSION, write: false };
            let sqls = mysql::translate(toks, &cx).map_err(|e| mysql_error(&e, Some("information_schema")))?;
            // A query only (`(SELECT ...) UNION (SELECT ...)` too).
            let first = sqls[0].trim_start_matches(|ch: char| ch == '(' || ch.is_whitespace()).split(|ch: char| !ch.is_ascii_alphabetic()).next().unwrap_or("").to_ascii_uppercase();
            if sqls.len() != 1 || !matches!(first.as_str(), "SELECT" | "WITH") {
                return Err(MyErr::new(1044, "42000", format!("Access denied for user '{}' to database 'information_schema'", self.user)));
            }
            return Ok(Some(sqls.into_iter().next().expect("one")));
        }
        Ok(None)
    }

    fn prepare(&mut self, c: &mut C, sql: &str) -> R<()> {
        let toks = mysql::tokens(sql).map_err(|e| mysql_error(&e, None))?;
        let mut stmts = mysql::split(toks);
        if stmts.len() != 1 {
            return Err(MyErr::new(1064, "42000", "You have an error in your SQL syntax: a prepared statement is one statement"));
        }
        let st = stmts.remove(0);
        let w0 = mysql::words(&st).first().cloned().unwrap_or_default();
        if matches!(w0.as_str(), "SET" | "USE" | "SHOW" | "DESCRIBE" | "DESC" | "PHAI") || st.iter().any(|t| t.k == mysql::K::Word && t.t.starts_with("@@")) {
            return Err(MyErr::new(1295, "HY000", "This command is not supported in the prepared statement protocol yet"));
        }
        let nparams = mysql::params(&st);
        // CREATE / DROP DATABASE (or SCHEMA), which MySQL prepares: nothing to describe, and kept
        // to run at execute as the text protocol runs them. A database's name is not a value, so
        // a `?` in one is a syntax error, as in MySQL.
        let words = mysql::words(&st);
        let db_ddl = (matches!(w0.as_str(), "CREATE" | "DROP") && matches!(words.get(1).map(String::as_str), Some("DATABASE" | "SCHEMA"))).then(|| st.clone());
        if db_ddl.is_some() && nparams > 0 {
            return Err(MyErr::new(1064, "42000", "You have an error in your SQL syntax: a database's name can't be a parameter (?)"));
        }
        // On information_schema or `mysql`: described, and later run, on their tables.
        let virt = if db_ddl.is_some() { None } else { self.virtual_sql(&st)? };
        let info_stmt = virt.is_some();
        let mut result = None;
        let (sqls, cols) = match virt {
            Some(sql) => {
                let info = infoschema::build(&self.cfg.dir, &self.user, self.role == auth::UserRole::Owner).map_err(|e| mysql_error(&e, None))?;
                self.limit_role(&info);
                let cols = info.describe(&sql).map_err(|e| mysql_error(&e, Some("information_schema")))?;
                (vec![sql], cols)
            }
            None if db_ddl.is_some() => (Vec::new(), None),
            None => {
                let st = self.prepare_tokens(st)?;
                result = self.result_types(&st);
                let cx = mysql::Ctx { db: self.db_name.as_deref(), user: &self.user, conn_id: self.id, last_id: self.last_id, version: VERSION, write: false };
                let sqls = mysql::translate(st, &cx).map_err(|e| mysql_error(&e, self.db_name.as_deref()))?;
                let db = self.need_db()?;
                let cols = if sqls.len() == 1 { db.describe(&sqls[0]).map_err(|e| mysql_error(&e, self.db_name.as_deref()))? } else { None };
                (sqls, cols)
            }
        };

        // MySQL's max_prepared_stmt_count (16382), here for each connection: statements a client
        // prepares and never closes can't fill the memory.
        if self.stmts.len() >= 16_382 {
            return Err(MyErr::new(1461, "42000", "Can't create more than max_prepared_stmt_count statements (current value: 16382)"));
        }
        let id = self.next_stmt;
        self.next_stmt += 1;
        let ncols = cols.as_ref().map_or(0, Vec::len);
        let mut p = vec![0u8];
        p.extend_from_slice(&id.to_le_bytes());
        p.extend_from_slice(&(ncols as u16).to_le_bytes());
        p.extend_from_slice(&(nparams as u16).to_le_bytes());
        p.push(0);
        p.extend_from_slice(&0u16.to_le_bytes());
        c.write(&p).map_err(io_err)?;
        if nparams > 0 {
            for _ in 0..nparams {
                c.write(&ColDef::new("?", T_VAR_STRING).encode()).map_err(io_err)?;
            }
            if !self.deprecate_eof() {
                c.write(&eof_packet(self.status(false), 0)).map_err(io_err)?;
            }
        }
        if let Some(cols) = &cols {
            let mut defs = self.defs(cols, None);
            Self::typed(&mut defs, result.as_deref());
            for d in defs {
                c.write_col_def(&d).map_err(io_err)?;
            }
            if !self.deprecate_eof() {
                c.write_eof(self.status(false), 0).map_err(io_err)?;
            }
        }
        let kind = if let Some(toks) = db_ddl {
            PrepKind::Database(toks)
        } else if !info_stmt && sqls.len() == 1 {
            let s0 = &sqls[0];
            let up = s0.to_ascii_uppercase();
            let first = up.split_whitespace().next().unwrap_or("");
            let has_returning = up.contains("RETURNING");
            let vacuum_into = up.trim_start().starts_with("VACUUM") && up.split(|ch: char| !ch.is_ascii_alphanumeric()).any(|w| w == "INTO");
            if !vacuum_into && !has_returning && matches!(first, "INSERT" | "REPLACE" | "UPDATE" | "DELETE") {
                PrepKind::FastDml { is_update: first == "UPDATE" }
            } else if !vacuum_into && !has_returning && matches!(first, "SELECT" | "WITH") {
                match crate::sql::parser::parse(s0) {
                    Ok(crate::sql::ast::Stmt::Select(sel)) => {
                        let tableless = first == "SELECT"
                            && sel.rest.is_empty()
                            && sel.with.is_empty()
                            && matches!(&sel.first, crate::sql::ast::Core::Select { from: None, .. })
                            && !up[6..].contains("SELECT");
                        let defs_cache = match (&self.db, &cols) {
                            (Some(db), Some(cs))
                                if !tableless
                                    && cs.iter().all(|(_, aff)| matches!(aff, Some(Affinity::Integer | Affinity::Real | Affinity::Text))) =>
                            {
                                let cookie = db.schema_cookie();
                                let mut d = self.with_origins(db, s0, self.defs(cs, None));
                                Self::typed(&mut d, result.as_deref());
                                Some((self.db_gen, cookie, d))
                            }
                            _ => None,
                        };
                        PrepKind::FastSelect { tableless, sel: Box::new(sel), gb_ok: None, defs_cache }
                    }
                    _ => PrepKind::Other,
                }
            } else {
                PrepKind::Other
            }
        } else {
            PrepKind::Other
        };
        self.stmts.insert(
            id,
            Prepared {
                sqls,
                params: nparams,
                types: vec![(T_VAR_STRING, false); nparams],
                values: vec![Value::Null; nparams],
                long: HashMap::new(),
                too_long: false,
                info: info_stmt,
                kind,
                result,
            },
        );
        Ok(())
    }

    fn long_data(&mut self, body: &[u8]) {
        if body.len() < 6 {
            return;
        }
        let id = u32::from_le_bytes([body[0], body[1], body[2], body[3]]);
        let param = usize::from(u16::from_le_bytes([body[4], body[5]]));
        if let Some(p) = self.stmts.get_mut(&id) {
            if param < p.params {
                // No more than max_allowed_packet for all of a statement's long data, as MySQL
                // keeps it: past that the data is dropped and the execute fails (error 1153).
                let had: usize = p.long.values().map(Vec::len).sum();
                if p.too_long || had + body.len() - 6 > MAX_PACKET {
                    p.too_long = true;
                    p.long.clear();
                    return;
                }
                p.long.entry(param).or_default().extend_from_slice(&body[6..]);
            }
        }
    }

    fn execute(&mut self, c: &mut C, body: &[u8]) -> R<()> {
        let mut r = Reader::new(body);
        let bad = |_| MyErr::new(1210, "HY000", "Incorrect arguments to mysqld_stmt_execute");
        let id = r.u32().map_err(bad)?;
        let _flags = r.u8().map_err(bad)?;
        let _iterations = r.u32().map_err(bad)?;
        let p = self.stmts.get_mut(&id).ok_or_else(|| MyErr::new(1243, "HY000", format!("Unknown prepared statement handler ({id}) given to mysqld_stmt_execute")))?;
        if p.params > 0 {
            let nulls = r.bytes(p.params.div_ceil(8)).map_err(bad)?;
            let bound = r.u8().map_err(bad)?;
            if bound == 1 {
                for k in 0..p.params {
                    let ty = r.u8().map_err(bad)?;
                    let flag = r.u8().map_err(bad)?;
                    p.types[k] = (ty, flag & 0x80 != 0);
                }
            }
            if p.too_long {
                p.too_long = false;
                return Err(MyErr::new(1153, "HY000", "Got a packet bigger than 'max_allowed_packet' bytes"));
            }
            let has_long = !p.long.is_empty();
            for k in 0..p.params {
                // Long data first: a client sends it for a parameter it binds as NULL (PHP's
                // bind_param('b', $null) then send_long_data), and MySQL takes the data then.
                if has_long {
                    if let Some(data) = p.long.remove(&k) {
                        p.values[k] = if (249..=252).contains(&p.types[k].0) {
                            Value::Blob(data)
                        } else {
                            match String::from_utf8(data) {
                                Ok(s) => Value::Text(s),
                                Err(e) => Value::Blob(e.into_bytes()),
                            }
                        };
                        continue;
                    }
                }
                if nulls[k / 8] & (1 << (k % 8)) != 0 {
                    p.values[k] = Value::Null;
                } else {
                    let (ty, unsigned) = p.types[k];
                    binary_param_into(&mut r, ty, unsigned, &mut p.values[k]).map_err(bad)?;
                }
            }
        }
        match &mut p.kind {
            PrepKind::FastDml { is_update } => {
                let is_update = *is_update;
                let Some(db) = &self.db else {
                    return Err(MyErr::new(1046, "3D000", "No database selected"));
                };
                let dbname = self.db_name.as_deref();
                if !self.autocommit && !db.in_explicit() {
                    db.execute("BEGIN", &[]).map_err(|e| mysql_error(&e, dbname))?;
                }
                let before = db.last_insert_rowid();
                let (seen0, changed0) = db.update_rows.get();
                let mut changed = db.execute(&p.sqls[0], &p.values).map_err(|e| mysql_error(&e, dbname))?;
                let (seen1, changed1) = db.update_rows.get();
                if is_update && seen1 > seen0 && self.caps & CLIENT_FOUND_ROWS == 0 {
                    changed = (changed1 - changed0) as usize;
                }
                let after = db.last_insert_rowid();
                let last_id = if after != before { after.max(0) as u64 } else { 0 };
                if last_id != 0 {
                    self.last_id = last_id;
                }
                let mut st = 0;
                if self.autocommit {
                    st |= STATUS_AUTOCOMMIT;
                }
                if db.in_explicit() {
                    st |= STATUS_IN_TRANS;
                }
                c.write_ok(changed as u64, last_id, st, 0, false).map_err(io_err)
            }
            PrepKind::Database(toks) => {
                let toks = toks.clone();
                let words = mysql::words(&toks);
                self.database(c, &words, &toks, false)
            }
            PrepKind::FastSelect { tableless: false, sel, gb_ok, defs_cache } if self.db.is_some() => {
                let full_gb = matches!(self.vars.get("sql_mode"), None)
                    || matches!(self.vars.get("sql_mode"), Some(Value::Text(m)) if m.to_ascii_uppercase().contains("ONLY_FULL_GROUP_BY"));
                let db = self.db.as_ref().expect("checked");
                let dbname = self.db_name.as_deref();
                if !self.autocommit && !db.in_explicit() {
                    db.execute("BEGIN", &[]).map_err(|e| mysql_error(&e, dbname))?;
                }
                let read = db.begin_read().map_err(|e| mysql_error(&e, dbname))?;
                let cookie = db.schema_cookie();
                let db_gen = self.db_gen;
                if full_gb && *gb_ok != Some((db_gen, cookie)) {
                    if let Some((code, msg)) = groupby::check(db, dbname.unwrap_or(""), sel) {
                        return Err(MyErr::new(code, "42000", msg));
                    }
                    *gb_ok = Some((db_gen, cookie));
                }
                if let Some((cg, cc, cached_defs)) = defs_cache.as_ref() {
                    if *cg == db_gen && *cc == cookie {
                        let deprecate_eof = self.caps & CLIENT_DEPRECATE_EOF != 0;
                        let st_false = {
                            let mut st = 0;
                            if self.autocommit {
                                st |= STATUS_AUTOCOMMIT;
                            }
                            if db.in_explicit() {
                                st |= STATUS_IN_TRANS;
                            }
                            st
                        };
                        let mut sent_header = false;
                        let mut failed: Option<MyErr> = None;
                        let r = db.query_each_rows(&p.sqls[0], &p.values, &mut |row| {
                            if !sent_header {
                                let hr = (|| -> io::Result<()> {
                                    c.write_payload_with(|n| lenenc_int(n, cached_defs.len() as u64))?;
                                    for d in cached_defs {
                                        c.write_col_def(d)?;
                                    }
                                    if !deprecate_eof {
                                        c.write_eof(st_false, 0)?;
                                    }
                                    Ok(())
                                })();
                                if let Err(e) = hr {
                                    failed = Some(io_err(e));
                                    return false;
                                }
                                sent_header = true;
                            }
                            match c.write_binary_row(row, cached_defs) {
                                Ok(Ok(())) => true,
                                Ok(Err(e)) => {
                                    failed = Some(io_err(e));
                                    false
                                }
                                Err(i) => {
                                    failed = Some(MyErr::new(1105, "HY000", format!("column {} holds values of more than one type (SQLite lets a column hold any), which a prepared statement's result can't carry: use a plain query, or CAST the column", cached_defs[i].name)));
                                    false
                                }
                            }
                        });
                        drop(read);
                        if let Some(e) = failed {
                            return Err(e);
                        }
                        if let Err(e) = r {
                            return Err(mysql_error(&e, dbname));
                        }
                        if !sent_header {
                            c.write_payload_with(|n| lenenc_int(n, cached_defs.len() as u64)).map_err(io_err)?;
                            for d in cached_defs {
                                c.write_col_def(d).map_err(io_err)?;
                            }
                            if !deprecate_eof {
                                c.write_eof(st_false, 0).map_err(io_err)?;
                            }
                        }
                        return if deprecate_eof {
                            c.write_ok(0, 0, st_false, 0, true).map_err(io_err)
                        } else {
                            c.write_eof(st_false, 0).map_err(io_err)
                        };
                    }
                }
                drop(read);
                let sql = p.sqls[0].clone();
                let values = p.values.clone();
                *self.types.borrow_mut() = p.result.clone();
                let r = self.rows(c, db, &sql, &values, false, true, dbname);
                self.types.borrow_mut().take();
                r
            }
            _ => {
                let sqls = p.sqls.clone();
                let values = p.values.clone();
                if p.info {
                    let info = infoschema::build(&self.cfg.dir, &self.user, self.role == auth::UserRole::Owner).map_err(|e| mysql_error(&e, None))?;
                    self.limit_role(&info);
                    return self.rows(c, &info, &sqls[0], &values, false, true, Some("information_schema"));
                }
                *self.types.borrow_mut() = p.result.clone();
                let r = self.engine(c, &sqls, false, Some(&values));
                self.types.borrow_mut().take();
                r
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn license_variable_names_the_licence_in_license() {
        let first = include_str!("../../LICENSE").lines().next().unwrap_or("");
        let english = first.rsplit(" · ").next().unwrap_or("").trim();
        assert_eq!(LICENSE_NAME, english, "@@license and LICENSE's first line ({first}) disagree");
    }

    #[test]
    fn like_as_show_uses_it() {
        assert!(like("char%", "character_set_client"));
        assert!(like("%_timeout", "wait_timeout"));
        assert!(!like("x%", "wait_timeout"));
        assert!(like("Tab_e", "TABLE"));
    }

    #[test]
    fn a_password_for_an_encrypted_database_is_never_logged() {
        for q in ["PHAI UNLOCK DATABASE hr PASSWORD 'x'", "phai unlock database hr recovery key 'AB'", "  PHAI CREATE DATABASE hr ENCRYPTED PASSWORD 'x'"] {
            assert_eq!(loggable(q), "(a statement with a password: not logged)", "{q}");
        }
        assert_eq!(loggable("PHAI LOCK DATABASE hr"), "PHAI LOCK DATABASE hr");
    }

    #[test]
    fn database_names_stay_in_the_folder() {
        let d = std::path::Path::new("/srv");
        assert!(db_file(d, "shop").is_ok());
        assert!(db_file(d, "ร้านค้า").is_ok());
        for bad in ["../x", "_users", "a/b", "a\\b", "", ".hidden", "c:x"] {
            assert!(db_file(d, bad).is_err(), "{bad}");
        }
    }
}
