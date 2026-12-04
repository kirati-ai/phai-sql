//! Encrypted databases through phai-sql-server (docs/server-encryption.md), with MySQL 8.0's
//! `mysql` command (skipped, with a note, where it isn't there): an owner makes one, locks and
//! unlocks it with the password or the recovery key, lets the server open it on its own and takes
//! that back; nothing of it is on the disk in the clear, and the file, decrypted, passes SQLite's
//! integrity_check.

use phai_sql::server::{set_password, set_user, Config, Server, UserRole};
use phai_sql::{Database, KeySlots};
use std::path::{Path, PathBuf};
use std::process::Command;

fn mysql_bin() -> Option<PathBuf> {
    let p = std::env::var("PHAI_MYSQL").map(PathBuf::from).unwrap_or_else(|_| PathBuf::from(r"D:\DesktopServer\mysql80\bin\mysql.exe"));
    p.exists().then_some(p)
}

/// A server over a new folder on `addr`, with the owner `phai` / `p-123` and the guest `g`.
fn start(name: &str, addr: &str) -> (PathBuf, u16) {
    let dir = std::env::temp_dir().join("phai-sql-tests").join(format!("{}-srvenc-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    set_password(&dir, "phai", "p-123").unwrap();
    set_user(&dir, "g", "g-123", Some(UserRole::Guest)).unwrap();
    let mut cfg = Config::new(&dir);
    cfg.addr = addr.parse().unwrap();
    let server = Server::bind(cfg).unwrap();
    let port = server.local_addr().unwrap().port();
    std::thread::spawn(move || server.run());
    (dir, port)
}

/// SQL through the `mysql` command as `user`, to `host`: its output, or its error.
fn sql(bin: &Path, host: &str, port: u16, user: &str, password: &str, db: Option<&str>, q: &str) -> Result<String, String> {
    let mut cmd = Command::new(bin);
    cmd.args(["--protocol=TCP", "--get-server-public-key", "-h", host, "-P", &port.to_string(), "-u", user, "--batch", "--skip-column-names", "--default-character-set=utf8mb4"]);
    cmd.arg(format!("--password={password}"));
    if let Some(d) = db {
        cmd.args(["-D", d]);
    }
    cmd.args(["-e", q]);
    let out = cmd.output().unwrap();
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n"))
    } else {
        Err(String::from_utf8_lossy(&out.stderr).into_owned())
    }
}

fn has(bytes: &[u8], what: &str) -> bool {
    bytes.windows(what.len()).any(|w| w == what.as_bytes())
}

#[test]
fn an_encrypted_database_through_the_server() {
    let Some(bin) = mysql_bin() else {
        eprintln!("no mysql here: skipped");
        return;
    };
    let (dir, port) = start("main", "127.0.0.1:0");
    let owner = |db: Option<&str>, q: &str| sql(&bin, "127.0.0.1", port, "phai", "p-123", db, q);
    let guest = |db: Option<&str>, q: &str| sql(&bin, "127.0.0.1", port, "g", "g-123", db, q);

    // Made through the server: the recovery key comes back once.
    let recovery = owner(None, "PHAI CREATE DATABASE salary ENCRYPTED PASSWORD 'pw-salary-1'").unwrap().trim().to_string();
    assert_eq!(recovery.len(), 79, "64 hex digits in groups of four: {recovery}");
    owner(Some("salary"), "CREATE TABLE pay(id INT PRIMARY KEY, person VARCHAR(40), amount INT); INSERT INTO pay VALUES (1, 'secret-somchai', 51000), (2, 'secret-anda', 47000);").unwrap();
    assert_eq!(owner(Some("salary"), "SELECT person, amount FROM pay ORDER BY id").unwrap(), "secret-somchai\t51000\nsecret-anda\t47000\n");
    let path = dir.join("salary.phdb");
    assert!(KeySlots::path_for(&path).exists());
    assert_eq!(owner(None, "PHAI SHOW ENCRYPTION").unwrap(), "salary\tYES\tYES\tNO\tYES\n");

    // Only an owner, and only the statements there are.
    assert!(guest(None, "PHAI LOCK DATABASE salary").unwrap_err().contains("owner"));
    assert!(owner(None, "PHAI UNLOCK DATABASE salary WITH 'x'").unwrap_err().contains("syntax"));

    // Locked: listed, encrypted, and refused with words saying who opens it.
    owner(None, "PHAI LOCK DATABASE salary").unwrap();
    let e = owner(Some("salary"), "SELECT 1").unwrap_err();
    assert!(e.contains("3185") && e.contains("locked"), "{e}");
    assert_eq!(owner(None, "SELECT DEFAULT_ENCRYPTION FROM information_schema.SCHEMATA WHERE SCHEMA_NAME = 'salary'").unwrap(), "YES\n");
    assert_eq!(owner(None, "PHAI SHOW ENCRYPTION").unwrap(), "salary\tYES\tYES\tNO\tNO\n");

    // A wrong password unlocks nothing; the right one, or the recovery key, does.
    assert!(owner(None, "PHAI UNLOCK DATABASE salary PASSWORD 'pw-salary-2'").is_err());
    assert!(owner(Some("salary"), "SELECT 1").is_err());
    owner(None, "PHAI UNLOCK DATABASE salary PASSWORD 'pw-salary-1'").unwrap();
    assert_eq!(guest(None, "SELECT 1").unwrap(), "1\n");
    assert_eq!(owner(Some("salary"), "SELECT count(*) FROM pay").unwrap(), "2\n");
    owner(None, "PHAI LOCK DATABASE salary").unwrap();
    owner(None, &format!("PHAI UNLOCK DATABASE salary RECOVERY KEY '{recovery}'")).unwrap();
    assert_eq!(owner(Some("salary"), "SELECT sum(amount) FROM pay").unwrap(), "98000\n");
    if cfg!(windows) {
        // Windows' names ignore case: the key unlocked for salary opens SALARY.
        assert_eq!(owner(Some("SALARY"), "SELECT count(*) FROM pay").unwrap(), "2\n");
    }

    // The server's own key (Windows: DPAPI for the account it runs as): it opens on its own,
    // so LOCK says so instead of seeming to lock; FORGET KEY takes that back.
    if cfg!(windows) {
        owner(None, "PHAI ALTER DATABASE salary REMEMBER KEY").unwrap();
        assert_eq!(owner(None, "PHAI SHOW ENCRYPTION").unwrap(), "salary\tYES\tYES\tYES\tYES\n");
        assert!(owner(None, "PHAI LOCK DATABASE salary").unwrap_err().contains("FORGET KEY"));
        owner(None, "PHAI ALTER DATABASE salary FORGET KEY").unwrap();
        owner(None, "PHAI LOCK DATABASE salary").unwrap();
        assert!(owner(Some("salary"), "SELECT 1").is_err());
        // Remembered again: after a restart (no key held) the server's slot alone gives the key,
        // to this Windows account, which is the test's too.
        owner(None, "PHAI UNLOCK DATABASE salary PASSWORD 'pw-salary-1'").unwrap();
        owner(None, "PHAI ALTER DATABASE salary REMEMBER KEY").unwrap();
        let slots = KeySlots::load(&path).unwrap();
        let name = slots.list().into_iter().map(|s| s.name).find(|n| n.starts_with("PhaiSQL Server: ")).expect("the server's slot");
        let k = slots.unlock_windows_user_named(&name).unwrap();
        assert!(Database::open_encrypted(&path, &k).is_ok());
        assert!(slots.unlock_windows_user_named("PhaiSQL Server: elsewhere/someone").is_err());
    }

    // Nothing in the clear on the disk; plain SQLite can't read it.
    let mut all = std::fs::read(&path).unwrap();
    if let Ok(w) = std::fs::read(format!("{}-wal", path.display())) {
        all.extend(w);
    }
    for w in ["secret-somchai", "secret-anda", "CREATE TABLE pay", "person"] {
        assert!(!has(&all, w), "{w} on the disk in the clear");
    }
    let c = rusqlite::Connection::open_with_flags(&path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    assert!(c.query_row("SELECT count(*) FROM sqlite_schema", [], |r| r.get::<_, i64>(0)).is_err());
    drop(c);

    // A copy, decrypted with the owner's password slot, passes SQLite's integrity_check and holds
    // the rows.
    let copy = dir.join("copy.db");
    std::fs::copy(&path, &copy).unwrap();
    if let Ok(w) = std::fs::read(format!("{}-wal", path.display())) {
        std::fs::write(format!("{}-wal", copy.display()), w).unwrap();
    }
    let key = KeySlots::load(&path).unwrap().unlock_password("pw-salary-1").unwrap();
    Database::decrypt_file(&copy, &key).unwrap();
    let c = rusqlite::Connection::open(&copy).unwrap();
    assert_eq!(c.query_row("PRAGMA integrity_check", [], |r| r.get::<_, String>(0)).unwrap(), "ok");
    assert_eq!(c.query_row("SELECT sum(amount) FROM pay", [], |r| r.get::<_, i64>(0)).unwrap(), 98000);
}

/// A file under one password (SQLCipher's own way, no key slots) is unlocked with it, and the
/// server keeps the derived key, not the password; REMEMBER KEY asks for key slots first.
#[test]
fn a_file_under_one_password() {
    let Some(bin) = mysql_bin() else {
        eprintln!("no mysql here: skipped");
        return;
    };
    let (dir, port) = start("onepw", "127.0.0.1:0");
    let owner = |db: Option<&str>, q: &str| sql(&bin, "127.0.0.1", port, "phai", "p-123", db, q);
    {
        let db = Database::create_encrypted(dir.join("shop.phdb"), &phai_sql::Key::Password("one-pw".into())).unwrap();
        db.execute("CREATE TABLE t(x); INSERT INTO t VALUES ('hidden-row');", &[]).unwrap();
    }
    assert!(owner(Some("shop"), "SELECT x FROM t").unwrap_err().contains("locked"));
    assert!(owner(None, "PHAI UNLOCK DATABASE shop PASSWORD 'two-pw'").is_err());
    assert!(owner(None, "PHAI UNLOCK DATABASE shop RECOVERY KEY 'ABCD'").unwrap_err().contains("no key slots"));
    owner(None, "PHAI UNLOCK DATABASE shop PASSWORD 'one-pw'").unwrap();
    assert_eq!(owner(Some("shop"), "SELECT x FROM t").unwrap(), "hidden-row\n");
    assert!(owner(None, "PHAI ALTER DATABASE shop REMEMBER KEY").unwrap_err().contains("key slots"));
    // A plain database is no business of these statements.
    owner(None, "CREATE DATABASE plain").unwrap();
    assert!(owner(None, "PHAI UNLOCK DATABASE plain PASSWORD 'x'").unwrap_err().contains("not encrypted"));
    assert_eq!(owner(None, "PHAI SHOW ENCRYPTION").unwrap(), "plain\tNO\tNO\tNO\tYES\nshop\tYES\tNO\tNO\tYES\n");
}

/// From another computer outside TLS, a password or a recovery key is refused before it is
/// looked at; LOCK, which carries none, is taken.
#[test]
fn a_password_only_inside_tls_or_from_this_computer() {
    let Some(bin) = mysql_bin() else {
        eprintln!("no mysql here: skipped");
        return;
    };
    // This computer's address on its network: connecting to it is not "from 127.0.0.1". (A UDP
    // connect sends nothing; it only picks the way out.)
    let ip = std::net::UdpSocket::bind("0.0.0.0:0").and_then(|s| s.connect("192.0.2.1:9").and_then(|_| s.local_addr())).map(|a| a.ip());
    let Ok(ip) = ip.map_err(|_| ()).and_then(|ip| if ip.is_loopback() || ip.is_unspecified() { Err(()) } else { Ok(ip) }) else {
        eprintln!("no network address here: skipped");
        return;
    };
    let (_dir, port) = start("far", "0.0.0.0:0");
    let host = ip.to_string();
    let far = |q: &str| sql(&bin, &host, port, "phai", "p-123", None, q);
    let near = |q: &str| sql(&bin, "127.0.0.1", port, "phai", "p-123", None, q);
    near("PHAI CREATE DATABASE hr ENCRYPTED PASSWORD 'hr-pw'").unwrap();
    let e = far("PHAI UNLOCK DATABASE hr PASSWORD 'hr-pw'").unwrap_err();
    assert!(e.contains("3159") && e.contains("TLS"), "{e}");
    assert!(far("PHAI CREATE DATABASE hr2 ENCRYPTED PASSWORD 'x'").unwrap_err().contains("TLS"));
    far("PHAI LOCK DATABASE hr").unwrap();
    near("PHAI UNLOCK DATABASE hr PASSWORD 'hr-pw'").unwrap();
}
