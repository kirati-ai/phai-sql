//! What review step 3 (Fable 5.2 on the server, 2026-11-30) found, each through a real client:
//! a statement nested deep enough to overflow a session's stack took the whole server down, SHOW
//! ... LIKE recursed per character, a login trickled a byte at a time held its slot for ever,
//! long data and prepared statements had no cap, an AI or a guest ran unlimited table-free
//! queries and saw every database's schema, and VACUUM INTO wrote files anywhere.

mod common;

use phai_sql::server::{grant, set_password, set_user, Config, Server, UserRole};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

fn php() -> Option<PathBuf> {
    let p = std::env::var("PHAI_PHP").map(PathBuf::from).unwrap_or_else(|_| PathBuf::from(r"D:\DesktopServer\php82\php.exe"));
    p.exists().then_some(p)
}

/// A server on a free port: owner `phai` / `ลับ-123`, guest `guest` / `g-123` granted `shop.items`.
fn start(name: &str, login: Duration) -> (PathBuf, u16) {
    let dir = std::env::temp_dir().join("phai-sql-tests").join(format!("{}-sec-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    set_password(&dir, "phai", "ลับ-123").unwrap();
    {
        let shop = phai_sql::Database::create(dir.join("shop.phdb")).unwrap();
        shop.execute("CREATE TABLE items(id INTEGER PRIMARY KEY, name TEXT); CREATE TABLE secret(code TEXT DEFAULT 'hidden'); INSERT INTO items VALUES (1, 'a')", &[]).unwrap();
        let other = phai_sql::Database::create(dir.join("hr.phdb")).unwrap();
        other.execute("CREATE TABLE salaries(person TEXT, amount INT)", &[]).unwrap();
    }
    set_user(&dir, "guest", "g-123", Some(UserRole::Guest)).unwrap();
    grant(&dir, "guest", "shop", "items").unwrap();
    let mut cfg = Config::new(&dir);
    cfg.addr = "127.0.0.1:0".parse().unwrap();
    cfg.login_timeout = login;
    let server = Server::bind(cfg).unwrap();
    let port = server.local_addr().unwrap().port();
    std::thread::spawn(move || server.run());
    (dir, port)
}

fn run_php(php: &Path, dir: &Path, port: u16, script: &str) -> String {
    let f = dir.join("t.php");
    std::fs::write(&f, script).unwrap();
    let out = Command::new(php).arg(&f).arg(port.to_string()).output().unwrap();
    let s = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    assert!(out.status.success(), "php failed:\n{s}\n{}", String::from_utf8_lossy(&out.stderr));
    s
}

#[test]
fn deep_statements_and_patterns_dont_bring_the_server_down() {
    let Some(php) = php() else { return eprintln!("no php here: skipped") };
    let (dir, port) = start("deep", Duration::from_secs(10));
    let out = run_php(&php, &dir, port, r#"<?php
mysqli_report(MYSQLI_REPORT_OFF);
$port = (int)$argv[1];
$m = new mysqli('127.0.0.1', 'guest', 'g-123', '', $port);
$r = $m->query('SELECT ' . str_repeat('(', 50000) . '1' . str_repeat(')', 50000));
echo $r ? "answered\n" : "refused {$m->errno}\n";
$r = $m->query('SELECT 1' . str_repeat('+1', 999));
echo $r ? 'sum ' . $r->fetch_row()[0] . "\n" : "refused {$m->errno} {$m->error}\n";
$r = $m->query('SELECT ' . str_repeat('~', 1000) . '1');
echo $r ? "answered\n" : "too large {$m->errno}\n";
$st = $m->prepare('SELECT ' . str_repeat('(', 50000) . '1' . str_repeat(')', 50000));
echo $st ? "prepared\n" : "prepare refused\n";
$r = $m->query("SHOW VARIABLES LIKE '" . str_repeat('%', 200000) . "x'");
echo $r ? 'like rows ' . $r->num_rows . "\n" : "like refused {$m->errno}\n";
$r = $m->query("SHOW VARIABLES LIKE '" . str_repeat('%_', 40) . "!'");
echo $r ? 'backtracking rows ' . $r->num_rows . "\n" : "refused\n";
$n = new mysqli('127.0.0.1', 'phai', 'ลับ-123', '', $port);
echo 'still serving ' . $n->query('SELECT 7')->fetch_row()[0] . "\n";
"#);
    assert_eq!(out, "refused 1235\nsum 1000\ntoo large 1105\nprepare refused\nlike rows 0\nbacktracking rows 0\nstill serving 7\n", "{out}");
}

#[test]
fn caps_on_long_data_and_prepared_statements() {
    let Some(php) = php() else { return eprintln!("no php here: skipped") };
    let (dir, port) = start("caps", Duration::from_secs(10));
    let out = run_php(&php, &dir, port, r#"<?php
mysqli_report(MYSQLI_REPORT_OFF);
ini_set('memory_limit', '512M');
$port = (int)$argv[1];
$m = new mysqli('127.0.0.1', 'phai', 'ลับ-123', 'shop', $port);
$st = $m->prepare('SELECT length(?)');
$null = null;
$st->bind_param('b', $null);
$chunk = str_repeat('x', 16 << 20);
for ($i = 0; $i < 5; $i++) { $st->send_long_data(0, $chunk); }
echo $st->execute() ? "executed\n" : "long data refused {$st->errno}\n";
$st->close();
$st = $m->prepare('SELECT length(?)');
$st->bind_param('b', $null);
$st->send_long_data(0, 'abc');
$st->execute();
$st->bind_result($len);
$st->fetch();
echo "small long data $len\n";
$st->close();
$keep = [];
for ($i = 0; $i < 16383; $i++) {
    $s = $m->prepare('SELECT 1');
    if (!$s) { echo "prepare $i refused {$m->errno}\n"; break; }
    $keep[] = $s;
}
"#);
    assert_eq!(out, "long data refused 1153\nsmall long data 3\nprepare 16382 refused 1461\n", "{out}");
}

#[test]
fn a_guest_sees_and_runs_only_what_it_may() {
    let Some(php) = php() else { return eprintln!("no php here: skipped") };
    let (dir, port) = start("guest", Duration::from_secs(10));
    let out = run_php(&php, &dir, port, r#"<?php
mysqli_report(MYSQLI_REPORT_OFF);
$port = (int)$argv[1];
$m = new mysqli('127.0.0.1', 'guest', 'g-123', '', $port);
$t = microtime(true);
$r = $m->query('SELECT count(*) FROM (WITH RECURSIVE c(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM c) SELECT x FROM c)');
printf("endless query: %s after %ds\n", $r ? 'answered' : 'stopped', (int)round(microtime(true) - $t));
$dbs = array_map(fn($r) => $r[0], $m->query('SHOW DATABASES')->fetch_all());
echo 'databases ' . implode(',', $dbs) . "\n";
$r = $m->query("SELECT table_schema, table_name FROM information_schema.tables WHERE table_schema <> 'information_schema' ORDER BY 1, 2");
echo 'tables ' . implode(',', array_map(fn($r) => "$r[0].$r[1]", $r->fetch_all())) . "\n";
$r = $m->query("SELECT count(*) FROM information_schema.columns WHERE table_name = 'secret'");
echo 'secret columns ' . $r->fetch_row()[0] . "\n";
$m->select_db('shop');
echo 'show tables ' . implode(',', array_map(fn($r) => $r[0], $m->query('SHOW TABLES')->fetch_all())) . "\n";
echo $m->query('SHOW CREATE TABLE secret') ? "create shown\n" : "create refused {$m->errno}\n";
echo $m->query('SHOW COLUMNS FROM secret') ? "columns shown\n" : "columns refused {$m->errno}\n";
echo $m->query('SHOW INDEX FROM secret') ? "index shown\n" : "index refused {$m->errno}\n";
echo $m->query('SHOW CREATE TABLE items') ? "items shown\n" : "items refused\n";
$o = new mysqli('127.0.0.1', 'phai', 'ลับ-123', 'shop', $port);
echo $o->query("VACUUM INTO 'C:/Users/Public/phai-test-copy.db'") ? "vacuumed\n" : "vacuum into refused {$o->errno}\n";
echo $o->query('VACUUM') ? "vacuum ok\n" : "vacuum refused {$o->errno} {$o->error}\n";
"#);
    // The 5-second limit stops it; on a machine busy with the rest of the suite the stop can
    // land past 5.5 s and round to 6 (seen twice while the whole suite ran in parallel).
    let out = out.replacen("endless query: stopped after 6s", "endless query: stopped after 5s", 1);
    assert_eq!(
        out,
        "endless query: stopped after 5s\ndatabases information_schema,shop\ntables shop.items\nsecret columns 0\nshow tables items\ncreate refused 1142\ncolumns refused 1142\nindex refused 1142\nitems shown\nvacuum into refused 1227\nvacuum ok\n",
        "{out}"
    );
    assert!(!Path::new("C:/Users/Public/phai-test-copy.db").exists());
}

/// A login trickled a byte at a time: closed when login_timeout is up, though each byte comes
/// well within it.
#[test]
fn a_slow_login_is_cut_off() {
    let (_dir, port) = start("slow", Duration::from_secs(2));
    let mut s = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    let mut greeting = [0u8; 4];
    s.read_exact(&mut greeting).unwrap();
    let len = usize::from(greeting[0]) | usize::from(greeting[1]) << 8 | usize::from(greeting[2]) << 16;
    let mut rest = vec![0u8; len];
    s.read_exact(&mut rest).unwrap();
    let t = Instant::now();
    // A handshake response's header announcing 200 bytes, then one byte every 500 ms.
    let mut cut = false;
    if s.write_all(&[200, 0, 0, 1]).is_ok() {
        for _ in 0..40 {
            std::thread::sleep(Duration::from_millis(500));
            if s.write_all(&[0]).is_err() {
                cut = true;
                break;
            }
            let mut b = [0u8; 1];
            s.set_nonblocking(true).unwrap();
            let r = s.read(&mut b);
            s.set_nonblocking(false).unwrap();
            if matches!(r, Ok(0)) || matches!(&r, Err(e) if e.kind() != std::io::ErrorKind::WouldBlock) {
                cut = true;
                break;
            }
        }
    }
    assert!(cut, "the slow login was never cut off");
    assert!(t.elapsed() < Duration::from_secs(6), "cut off after {:?}", t.elapsed());
}
