//! Stage 5's "done when", the part this computer can check: real MySQL clients log in to
//! phai-sql-server, create a table, list, query, insert, update and delete, with plain queries and
//! with prepared statements. The clients are MySQL 8.0's `mysql` command and PHP 8.2's mysqli and
//! PDO (mysqlnd), from `D:\DesktopServer` or from PHAI_MYSQL / PHAI_PHP. A client that isn't
//! there is skipped, with a note.
//!
//! The files the server writes are then checked by SQLite: integrity_check, and the rows.

mod common;

use phai_sql::server::{grant, set_password, set_user, Config, Server, UserRole};
use std::path::{Path, PathBuf};
use std::process::Command;

fn tool(env: &str, default: &str) -> Option<PathBuf> {
    let p = std::env::var(env).map(PathBuf::from).unwrap_or_else(|_| PathBuf::from(default));
    p.exists().then_some(p)
}

/// A server on a free port over a new folder, with user `phai` / password `ลับ-123`.
fn start(name: &str) -> (PathBuf, u16) {
    let dir = std::env::temp_dir().join("phai-sql-tests").join(format!("{}-server-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    set_password(&dir, "phai", "ลับ-123").unwrap();
    let mut cfg = Config::new(&dir);
    cfg.addr = "127.0.0.1:0".parse().unwrap();
    let server = Server::bind(cfg).unwrap();
    let port = server.local_addr().unwrap().port();
    std::thread::spawn(move || server.run());
    (dir, port)
}

/// Runs SQL through the `mysql` command (batch mode: tab-separated, a header line).
fn mysql(bin: &Path, port: u16, db: Option<&str>, password: &str, sql: &str) -> Result<String, String> {
    let mut cmd = Command::new(bin);
    cmd.args(["--protocol=TCP", "--get-server-public-key", "-h", "127.0.0.1", "-P", &port.to_string(), "-u", "phai", "--batch", "--default-character-set=utf8mb4"]);
    cmd.arg(format!("--password={password}"));
    if let Some(d) = db {
        cmd.args(["-D", d]);
    }
    cmd.args(["-e", sql]);
    let out = cmd.output().unwrap();
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n"))
    } else {
        Err(String::from_utf8_lossy(&out.stderr).into_owned())
    }
}

/// mysqldump of a database, fed back through the server into another, gives the same tables
/// and rows, and a second dump the same as the first; foreign keys are enforced as MySQL's are.
#[test]
fn mysqldump_and_back() {
    let (Some(bin), Some(dump)) = (tool("PHAI_MYSQL", r"D:\DesktopServer\mysql80\bin\mysql.exe"), tool("PHAI_MYSQLDUMP", r"D:\DesktopServer\mysql80\bin\mysqldump.exe")) else {
        eprintln!("no mysql / mysqldump here: skipped");
        return;
    };
    let (dir, port) = start("dump");
    // mysqldump.exe takes --password through the console's code page, which loses Thai: an ASCII
    // password for what it runs.
    set_password(&dir, "dumper", "dump-123").unwrap();
    mysql(&bin, port, None, "ลับ-123", "CREATE DATABASE shop; CREATE DATABASE copy;").unwrap();
    let setup = r#"CREATE TABLE items (id INT AUTO_INCREMENT PRIMARY KEY, name VARCHAR(40) NOT NULL, price DOUBLE DEFAULT 1.5, kind ENUM('a','b') DEFAULT 'a', note TEXT, at DATETIME DEFAULT CURRENT_TIMESTAMP, UNIQUE KEY u_name (name), KEY k_price (price), CONSTRAINT price_pos CHECK (price >= 0));
        INSERT INTO items(name, price, kind, note) VALUES ('ข้าว', 10.5, 'a', 'บรรทัด\nใหม่'), ('it\'s', NULL, 'b', 'back\\slash'), ('"q"', 0, 'a', NULL);
        CREATE TABLE lines (id INT AUTO_INCREMENT PRIMARY KEY, item_id INT, qty SMALLINT UNSIGNED, FOREIGN KEY (item_id) REFERENCES items(id) ON DELETE CASCADE);
        INSERT INTO lines(item_id, qty) VALUES (1, 3), (2, 4), (1, 5);
        CREATE VIEW cheap AS SELECT id, name AS `the name`, 'x''y' AS q FROM items WHERE price < 20;
        CREATE OR REPLACE ALGORITHM=UNDEFINED DEFINER=`someone`@`%` SQL SECURITY DEFINER VIEW cheap AS SELECT id, name AS `the name`, 'x''y' AS q FROM items WHERE price < 20;
        CREATE DEFINER=`someone`@`%` TRIGGER lines_note AFTER INSERT ON lines FOR EACH ROW UPDATE items SET note = CONCAT('มี ', NEW.qty) WHERE id = NEW.item_id;
        INSERT INTO lines(item_id, qty) VALUES (3, 7);"#;
    mysql(&bin, port, Some("shop"), "ลับ-123", setup).unwrap();
    let run_dump = |db: &str| {
        let out = Command::new(&dump).args(["--protocol=TCP", "--get-server-public-key", "-h", "127.0.0.1", "-P", &port.to_string(), "-u", "dumper", "--password=dump-123", "--default-character-set=utf8mb4", db]).output().unwrap();
        assert!(out.status.success(), "mysqldump {db}: {}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8_lossy(&out.stdout).lines().filter(|l| !l.starts_with("-- Dump completed") && !l.starts_with("-- Host")).collect::<Vec<_>>().join("
")
    };
    let first = run_dump("shop");
    assert!(first.contains("CREATE TABLE `items`") && first.contains("enum('a','b')") && first.contains("CONSTRAINT `price_pos` CHECK") && first.contains("TRIGGER `lines_note` AFTER INSERT ON `lines`"), "{first}");
    let file = dir.join("dump.sql");
    std::fs::write(&file, &first).unwrap();
    let out = Command::new(&bin).args(["--protocol=TCP", "--get-server-public-key", "-h", "127.0.0.1", "-P", &port.to_string(), "-u", "phai", "--password=ลับ-123", "--default-character-set=utf8mb4", "copy"]).stdin(std::fs::File::open(&file).unwrap()).output().unwrap();
    assert!(out.status.success(), "import: {}", String::from_utf8_lossy(&out.stderr));
    let q = "SELECT * FROM items ORDER BY id; SELECT * FROM lines ORDER BY id; SELECT * FROM cheap ORDER BY id";
    assert_eq!(mysql(&bin, port, Some("copy"), "ลับ-123", q).unwrap(), mysql(&bin, port, Some("shop"), "ลับ-123", q).unwrap());
    assert_eq!(run_dump("copy").replace("Database: copy", "Database: shop"), first);
    // Foreign keys enforced, as in MySQL: the cascade deletes, a missing parent is refused.
    let out = mysql(&bin, port, Some("copy"), "ลับ-123", "DELETE FROM items WHERE id = 1; SELECT count(*) AS n FROM lines").unwrap();
    assert_eq!(out, "n
2
");
    // The trigger came back too: it runs in the copy.
    let out = mysql(&bin, port, Some("copy"), "ลับ-123", "INSERT INTO lines(item_id, qty) VALUES (2, 9); SELECT note FROM items WHERE id = 2").unwrap();
    assert_eq!(out, "note
มี 9
");
    assert!(mysql(&bin, port, Some("copy"), "ลับ-123", "INSERT INTO lines(item_id, qty) VALUES (99, 1)").unwrap_err().contains("1452"));
    for db in ["shop", "copy"] {
        common::integrity(&dir.join(format!("{db}.phdb")));
    }
}

#[test]
fn the_mysql_command() {
    let Some(bin) = tool("PHAI_MYSQL", r"D:\DesktopServer\mysql80\bin\mysql.exe") else {
        eprintln!("no mysql command here: skipped");
        return;
    };
    let (dir, port) = start("cli");
    // Outside TLS the first login needs the server's RSA key (the password is kept as a slow
    // hash, the fast path only after a full login): without asking for it, MySQL's client
    // refuses by itself, as it does with MySQL.
    let out = Command::new(&bin).args(["--protocol=TCP", "-h", "127.0.0.1", "-P", &port.to_string(), "-u", "phai", "--password=ลับ-123", "-e", "SELECT 1"]).output().unwrap();
    assert!(String::from_utf8_lossy(&out.stderr).contains("ERROR 2061"), "{}", String::from_utf8_lossy(&out.stderr));
    let kept = std::fs::read(dir.join("_users.phdb")).unwrap();
    assert!(kept.windows(10).any(|w| w == b"$argon2id$"), "the slow hash is on disk");
    // A wrong password, and an unknown user, are refused alike.
    let e = mysql(&bin, port, None, "wrong", "SELECT 1").unwrap_err();
    assert!(e.contains("1045") && e.contains("Access denied"), "{e}");
    let out = mysql(&bin, port, None, "ลับ-123", "SELECT @@version, 1 + 1 AS two").unwrap();
    assert!(out.contains("8.0.27-PhaiSQL-") && out.contains("\t2"), "{out}");
    mysql(&bin, port, None, "ลับ-123", "CREATE DATABASE shop").unwrap();
    let out = mysql(&bin, port, None, "ลับ-123", "SHOW DATABASES").unwrap();
    assert_eq!(out, "Database\ninformation_schema\nshop\n");
    let sql = "CREATE TABLE `items` (`id` int(11) NOT NULL AUTO_INCREMENT, `name` varchar(50) NOT NULL, `price` double DEFAULT NULL, `kind` enum('food','drink') DEFAULT 'food', PRIMARY KEY (`id`), KEY `items_name` (`name`)) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4;
        INSERT INTO items(name, price) VALUES ('ข้าวผัด', 45.5), (\"ต้มยำ\", 80), ('it\\'s', NULL);
        UPDATE items SET price = price * 2 WHERE name = 'ต้มยำ';
        DELETE FROM items WHERE price IS NULL;
        INSERT INTO items(name, kind) VALUES ('ชาเย็น', 'drink');
        SELECT id, name, price, kind FROM items ORDER BY id;";
    let out = mysql(&bin, port, Some("shop"), "ลับ-123", sql).unwrap();
    assert_eq!(out, "id\tname\tprice\tkind\n1\tข้าวผัด\t45.5\tfood\n2\tต้มยำ\t160\tfood\n4\tชาเย็น\tNULL\tdrink\n");
    let out = mysql(&bin, port, Some("shop"), "ลับ-123", "SHOW TABLES; DESCRIBE items; SELECT LAST_INSERT_ID()").unwrap();
    assert!(out.starts_with("Tables_in_shop\nitems\n"), "{out}");
    // As MySQL describes them: `int` (kept as SQLite's INTEGER PRIMARY KEY), the ENUM's values.
    assert!(out.contains("id\tint\tNO\tPRI\tNULL\tauto_increment"), "{out}");
    assert!(out.contains("kind\tenum('food','drink')\tYES\t\tfood"), "{out}");
    assert!(out.contains("name\tvarchar(50)\tNO\tMUL\tNULL\t"), "{out}");
    // MySQL's strict mode, with its error numbers: an ENUM value it doesn't list, a text longer
    // than the VARCHAR, an INT out of range or not an integer, a date that isn't one, a duplicate.
    mysql(&bin, port, Some("shop"), "ลับ-123", "CREATE TABLE typed (n INT, u TINYINT UNSIGNED, d DATE, at DATETIME, s CHAR(3))").unwrap();
    for (sql, code) in [
        ("INSERT INTO items(name, kind) VALUES ('x', 'other')", "1265"),
        ("INSERT INTO items(name) VALUES ('ยาวเกินห้าสิบตัวอักษร ยาวเกินห้าสิบตัวอักษร ยาวเกินห้าสิบตัวอักษร')", "1406"),
        ("INSERT INTO typed(n) VALUES (2147483648)", "1264"),
        ("INSERT INTO typed(n) VALUES ('12abc')", "1264"),
        ("INSERT INTO typed(u) VALUES (-1)", "1264"),
        ("INSERT INTO typed(d) VALUES ('2024-02-30')", "1292"),
        ("INSERT INTO typed(at) VALUES ('yesterday')", "1292"),
        ("INSERT INTO typed(s) VALUES ('abcd')", "1406"),
        ("INSERT INTO typed(n) VALUES (10 / 0)", "1365"),
        ("INSERT INTO typed(n) SELECT 1 / (2 - 2)", "1365"),
    ] {
        let e = mysql(&bin, port, Some("shop"), "ลับ-123", sql).unwrap_err();
        assert!(e.contains(code), "{sql}: {e}");
    }
    // 7 / 2 is DECIMAL with 4 digits in MySQL (`3.5000`, its own mysql client's answer).
    let out = mysql(&bin, port, Some("shop"), "ลับ-123", "INSERT INTO typed VALUES (-5, 255, '2024-02-29', '2024-02-29 23:59:59', 'กขค'); SELECT n, u, d, at, s, 7 / 2 AS half FROM typed").unwrap();
    assert_eq!(out, "n	u	d	at	s	half
-5	255	2024-02-29	2024-02-29 23:59:59	กขค	3.5000
");
    let e = mysql(&bin, port, Some("shop"), "ลับ-123", "INSERT INTO items(id, name) VALUES (1, 'x')").unwrap_err();
    assert!(e.contains("1062"), "{e}");
    let e = mysql(&bin, port, Some("shop"), "ลับ-123", "SELECT * FROM nothing").unwrap_err();
    assert!(e.contains("1146") && e.contains("shop.nothing"), "{e}");
    // information_schema, as the GUI tools read it.
    let out = mysql(&bin, port, None, "ลับ-123", "SELECT TABLE_NAME, TABLE_TYPE, ENGINE FROM information_schema.TABLES WHERE TABLE_SCHEMA = 'shop' ORDER BY TABLE_NAME").unwrap();
    assert_eq!(out, "TABLE_NAME\tTABLE_TYPE\tENGINE\nitems\tBASE TABLE\tInnoDB\ntyped\tBASE TABLE\tInnoDB\n");
    let out = mysql(&bin, port, Some("shop"), "ลับ-123", "SELECT COLUMN_NAME, DATA_TYPE, CHARACTER_MAXIMUM_LENGTH, IS_NULLABLE, COLUMN_KEY, EXTRA FROM `information_schema`.`COLUMNS` WHERE TABLE_SCHEMA = DATABASE() AND TABLE_NAME = 'items' ORDER BY ORDINAL_POSITION").unwrap();
    assert_eq!(out, "COLUMN_NAME\tDATA_TYPE\tCHARACTER_MAXIMUM_LENGTH\tIS_NULLABLE\tCOLUMN_KEY\tEXTRA\nid\tint\tNULL\tNO\tPRI\tauto_increment\nname\tvarchar\t50\tNO\tMUL\t\nprice\tdouble\tNULL\tYES\t\t\nkind\tenum\t5\tYES\t\t\n");
    let out = mysql(&bin, port, Some("information_schema"), "ลับ-123", "SELECT INDEX_NAME, COLUMN_NAME, NON_UNIQUE FROM STATISTICS WHERE TABLE_NAME = 'items' ORDER BY INDEX_NAME").unwrap();
    assert_eq!(out, "INDEX_NAME\tCOLUMN_NAME\tNON_UNIQUE\nPRIMARY\tid\t0\nitems_name\tname\t1\n");
    assert!(mysql(&bin, port, None, "ลับ-123", "DELETE FROM information_schema.TABLES").unwrap_err().contains("1044"));
    // ONLY_FULL_GROUP_BY, as MySQL 8 has it by default: a column neither grouped nor
    // aggregated is refused; one of a table whose primary key is grouped is fine; and with the
    // mode turned off the query runs.
    let e = mysql(&bin, port, Some("shop"), "ลับ-123", "SELECT kind, name, count(*) FROM items GROUP BY kind").unwrap_err();
    assert!(e.contains("1055") && e.contains("shop.items.name"), "{e}");
    let e = mysql(&bin, port, Some("shop"), "ลับ-123", "SELECT name, count(*) FROM items").unwrap_err();
    assert!(e.contains("1140"), "{e}");
    let out = mysql(&bin, port, Some("shop"), "ลับ-123", "SELECT id, name, count(*) AS n FROM items GROUP BY id ORDER BY id LIMIT 1; SELECT kind, count(*) AS n FROM items GROUP BY kind HAVING n > 1 ORDER BY kind").unwrap();
    assert_eq!(out, "id	name	n
1	ข้าวผัด	1
kind	n
food	2
");
    let out = mysql(&bin, port, Some("shop"), "ลับ-123", "SET sql_mode = ''; SELECT count(*) AS n, max(name) AS m, kind FROM items WHERE kind = 'drink'").unwrap();
    assert_eq!(out, "n	m	kind
1	ชาเย็น	drink
");
    // A transaction with autocommit off, rolled back.
    let out = mysql(&bin, port, Some("shop"), "ลับ-123", "SET autocommit = 0; DELETE FROM items; ROLLBACK; SELECT count(*) AS n FROM items").unwrap();
    assert_eq!(out, "n\n3\n");
    // SQLite reads what the server wrote.
    let file = dir.join("shop.phdb");
    common::integrity(&file);
    let c = rusqlite::Connection::open(&file).unwrap();
    let names: Vec<String> = c.prepare("SELECT name FROM items ORDER BY id").unwrap().query_map([], |r| r.get(0)).unwrap().map(|r| r.unwrap()).collect();
    assert_eq!(names, ["ข้าวผัด", "ต้มยำ", "ชาเย็น"]);
    drop(c);
    // A user with the role ai: reads, sees the private column masked, writes nothing.
    mysql(&bin, port, Some("shop"), "ลับ-123", "CREATE TABLE _phai_columns(`table` TEXT, `column` TEXT, label TEXT, mask TEXT); INSERT INTO _phai_columns VALUES ('items', 'name', 'personal', 'keep:2,0')").unwrap();
    set_user(&dir, "agent", "เอไอ", Some(UserRole::Ai)).unwrap();
    grant(&dir, "agent", "shop", "items").unwrap();
    let as_ai = |sql: &str| {
        let mut cmd = Command::new(&bin);
        cmd.args(["--protocol=TCP", "--get-server-public-key", "-h", "127.0.0.1", "-P", &port.to_string(), "-u", "agent", "--password=เอไอ", "--batch", "--default-character-set=utf8mb4", "-D", "shop", "-e", sql]);
        let out = cmd.output().unwrap();
        (String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n"), String::from_utf8_lossy(&out.stderr).into_owned())
    };
    let (out, _) = as_ai("SELECT id, name, price FROM items ORDER BY id");
    assert_eq!(out, "id\tname\tprice\n1\tข้*****\t45.5\n2\tต้***\t160\n4\tชา****\tNULL\n");
    let (out, err) = as_ai("SELECT id FROM items WHERE name LIKE 'ข%'");
    assert!(out.is_empty() && err.contains("private"), "{out} {err}");
    let (out, err) = as_ai("DELETE FROM items WHERE id = 1");
    assert!(out.is_empty() && err.contains("only reads"), "{out} {err}");
    let (_, err) = as_ai("CREATE DATABASE other");
    assert!(err.contains("1044"), "{err}");
    // Only the tables granted.
    let (out, err) = as_ai("SELECT * FROM typed");
    assert!(out.is_empty() && err.contains("isn't one of the tables shared"), "{out} {err}");
}

const PHP: &str = r#"<?php
mysqli_report(MYSQLI_REPORT_ERROR | MYSQLI_REPORT_STRICT);
$port = (int)$argv[1];
$m = new mysqli('127.0.0.1', 'phai', 'ลับ-123', '', $port);
$m->set_charset('utf8mb4');
$m->query('CREATE DATABASE IF NOT EXISTS app');
$m->select_db('app');
$m->query('CREATE TABLE people (id INT AUTO_INCREMENT PRIMARY KEY, name VARCHAR(40), age INT, photo BLOB, score DOUBLE)');
$st = $m->prepare('INSERT INTO people(name, age, photo, score) VALUES (?, ?, ?, ?)');
$name = ''; $age = 0; $photo = ''; $score = 0.0;
$st->bind_param('sisd', $name, $age, $photo, $score);
foreach ([['สมชาย', 41, "\x00\x01\xff", 9.5], ['Anna', 30, '', 7.25], ["O'Brien", 55, 'x', -1.0]] as $r) {
    [$name, $age, $photo, $score] = $r;
    $st->execute();
}
echo "insert_id ", $m->insert_id, "\n";
$st = $m->prepare('SELECT id, name, age, photo, score FROM people WHERE age > ? ORDER BY id');
$min = 35;
$st->bind_param('i', $min);
$st->execute();
$res = $st->get_result();
while ($row = $res->fetch_assoc()) {
    echo $row['id'], '|', $row['name'], '|', gettype($row['age']), $row['age'], '|', bin2hex($row['photo']), '|', $row['score'], "\n";
}
$r = $m->query("SELECT name FROM people WHERE name LIKE 'A%'");
echo "plain ", $r->fetch_row()[0], "\n";
$m->query("UPDATE people SET age = age + 1 WHERE id <= 2");
echo "affected ", $m->affected_rows, "\n";
$m->query("UPDATE people SET age = age WHERE id <= 2");
echo "unchanged ", $m->affected_rows, "\n";
foreach ([true, false] as $emulate) {
    $pdo = new PDO("mysql:host=127.0.0.1;port=$port;dbname=app;charset=utf8mb4", 'phai', 'ลับ-123', [PDO::ATTR_ERRMODE => PDO::ERRMODE_EXCEPTION, PDO::ATTR_EMULATE_PREPARES => $emulate]);
    $q = $pdo->prepare('SELECT name, age FROM people WHERE name = :n');
    $q->execute([':n' => 'สมชาย']);
    $row = $q->fetch(PDO::FETCH_ASSOC);
    echo "pdo ", $emulate ? 'emulated' : 'server', ' ', $row['name'], ' ', $row['age'], "\n";
    try {
        $pdo->exec('INSERT INTO people(id, name) VALUES (1, "dup")');
    } catch (PDOException $e) {
        echo "pdo error ", $e->errorInfo[1], "\n";
    }
}
$pdo->beginTransaction();
$pdo->exec("DELETE FROM people WHERE id = 3");
$pdo->rollBack();
echo "count ", $pdo->query('SELECT count(*) FROM people')->fetchColumn(), "\n";
"#;

/// A PRAGMA that sets and gives nothing back (`PRAGMA foreign_keys = ON`, as a site written for
/// SQLite sends first) is answered OK, and the statements after it on the connection answer: a
/// result of 0 columns was sent once, which a client took for an OK, and then read the rest as
/// the next statement's answer (PHS's board waited on its CREATE TABLE forever, 2026-12-16).
#[test]
fn a_pragma_without_rows_then_more() {
    let Some(bin) = tool("PHAI_MYSQL", r"D:\DesktopServer\mysql80\bin\mysql.exe") else {
        eprintln!("no mysql here: skipped");
        return;
    };
    let (_dir, port) = start("pragma");
    mysql(&bin, port, None, "ลับ-123", "CREATE DATABASE board").unwrap();
    let sql = "PRAGMA foreign_keys = ON; CREATE TABLE IF NOT EXISTS topics (id INTEGER PRIMARY KEY, title TEXT NOT NULL); INSERT INTO topics (title) VALUES ('ไผ่'); SELECT id, title FROM topics";
    assert_eq!(mysql(&bin, port, Some("board"), "ลับ-123", sql).unwrap(), "id\ttitle\n1\tไผ่\n");
    assert_eq!(mysql(&bin, port, Some("board"), "ลับ-123", "PRAGMA journal_mode = WAL; PRAGMA foreign_keys").unwrap(), "journal_mode\nwal\nforeign_keys\n1\n");
}

#[test]
fn php_mysqli_and_pdo() {
    let Some(php) = tool("PHAI_PHP", r"D:\DesktopServer\php82\php.exe") else {
        eprintln!("no php here: skipped");
        return;
    };
    let (dir, port) = start("php");
    let script = dir.join("t.php");
    std::fs::write(&script, PHP).unwrap();
    let out = Command::new(&php).arg(&script).arg(port.to_string()).output().unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    assert!(out.status.success(), "php failed:\n{stdout}\n{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(
        stdout,
        "insert_id 3\n1|สมชาย|integer41|0001ff|9.5\n3|O'Brien|integer55|78|-1\nplain Anna\naffected 2\nunchanged 0\npdo emulated สมชาย 42\npdo error 1062\npdo server สมชาย 42\npdo error 1062\ncount 3\n"
    );
    common::integrity(&dir.join("app.phdb"));
}

/// DROP DATABASE, as Phai ERP's installer and tests use it: an owner's; the tables dropped are
/// the rows affected; IF EXISTS; refused while another connection is using it (phai-sql doesn't
/// drop a file from under one); the connection that was using it is left with none; the files
/// gone; a database of the same name made again starts empty. A reader can't drop.
#[test]
fn drop_database() {
    let Some(php) = tool("PHAI_PHP", r"D:\DesktopServer\php82\php.exe") else {
        eprintln!("no php here: skipped");
        return;
    };
    let (dir, port) = start("drop");
    set_user(&dir, "reader", "อ่าน-1", Some(UserRole::Guest)).unwrap();
    grant(&dir, "reader", "shop", "items").unwrap();
    let script = dir.join("t.php");
    std::fs::write(&script, DROP).unwrap();
    let out = Command::new(&php).arg(&script).arg(port.to_string()).output().unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout).replace("
", "
");
    assert!(out.status.success(), "php failed:
{stdout}
{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(
        stdout,
        "in use 1235
still 2
reader 1044
dropped 2
db none
files 0
again 1008
if exists ok
new 0
"
    );
    common::integrity(&dir.join("shop.phdb"));
}

const DROP: &str = r#"<?php
mysqli_report(MYSQLI_REPORT_OFF);
$port = (int)$argv[1];
$dir = dirname(__FILE__);
$a = new mysqli('127.0.0.1', 'phai', 'ลับ-123', '', $port);
$a->query('CREATE DATABASE shop');
$a->select_db('shop');
$a->query('CREATE TABLE items (id INT PRIMARY KEY, name VARCHAR(20))');
$a->query('CREATE TABLE orders (id INT PRIMARY KEY)');
$a->query("INSERT INTO items VALUES (1, 'ข้าว')");
$b = new mysqli('127.0.0.1', 'phai', 'ลับ-123', 'shop', $port);
$a->query('DROP DATABASE shop');
echo "in use ", $b->errno ?: $a->errno, "
";
echo "still ", $a->query("SELECT count(*) FROM information_schema.TABLES WHERE TABLE_SCHEMA = 'shop'")->fetch_row()[0], "
";
$b->close();
$r = new mysqli('127.0.0.1', 'reader', 'อ่าน-1', '', $port);
$r->query('DROP DATABASE shop');
echo "reader ", $r->errno, "
";
$a->query('START TRANSACTION');
$a->query("INSERT INTO items VALUES (2, 'น้ำ')");
$a->query('DROP DATABASE shop');
echo "dropped ", $a->errno ?: $a->affected_rows, "
";
echo "db ", $a->query('SELECT DATABASE()')->fetch_row()[0] ?? 'none', "
";
echo "files ", count(glob($dir . '/shop.phdb*')), "
";
$a->query('DROP DATABASE shop');
echo "again ", $a->errno, "
";
$a->query('DROP DATABASE IF EXISTS shop');
echo "if exists ", $a->errno ? $a->errno : 'ok', "
";
$a->query('CREATE DATABASE shop');
echo "new ", $a->query("SELECT count(*) FROM information_schema.TABLES WHERE TABLE_SCHEMA = 'shop'")->fetch_row()[0], "
";
"#;

/// CREATE / DROP DATABASE (and SCHEMA) as prepared statements, as MySQL 8 takes them (Phai
/// Database Studio's phai-data prepares every statement; PDO with emulation off does too): the
/// same answers as the text protocol's, each checked again at every execute (a statement run
/// twice finds the database already there, or already gone); a `?` for the name refused at
/// prepare (1064, as MySQL); a reader's refused at execute; a Thai name; IF [NOT] EXISTS; the
/// drop refused while another connection uses it, then done, leaving the dropper with none.
#[test]
fn databases_as_prepared_statements() {
    let Some(php) = tool("PHAI_PHP", r"D:\DesktopServer\php82\php.exe") else {
        eprintln!("no php here: skipped");
        return;
    };
    let (dir, port) = start("prepdb");
    set_user(&dir, "reader", "อ่าน-1", Some(UserRole::Guest)).unwrap();
    let script = dir.join("t.php");
    std::fs::write(&script, PREPARED_DATABASES).unwrap();
    let out = Command::new(&php).arg(&script).arg(port.to_string()).output().unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    assert!(out.status.success(), "php failed:\n{stdout}\n{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(
        stdout,
        "create 1\nfile 1\ncreate again 1007\nif not exists 0\nthai 1\nparam 1064\nreader 1044\nin use 1235\ndropped 2\ndb none\nfiles 0\ndrop again 1008\nif exists 0\nthai dropped 0\npdo create 1\npdo drop 0\npdo again 1008\nstill serving 7\n"
    );
}

const PREPARED_DATABASES: &str = r#"<?php
mysqli_report(MYSQLI_REPORT_OFF);
$port = (int)$argv[1];
$dir = dirname(__FILE__);
$a = new mysqli('127.0.0.1', 'phai', 'ลับ-123', '', $port);
function run($m, $sql) {
    $st = $m->prepare($sql);
    if (!$st) return 'prepare ' . $m->errno;
    $r = $st->execute() ? $st->affected_rows : $st->errno;
    $st->close();
    return $r;
}
$st = $a->prepare('CREATE DATABASE shop');
echo "create ", $st->execute() ? $st->affected_rows : $st->errno, "\n";
echo "file ", count(glob($dir . '/shop.phdb')), "\n";
echo "create again ", $st->execute() ? $st->affected_rows : $st->errno, "\n";
$st->close();
echo "if not exists ", run($a, 'CREATE DATABASE IF NOT EXISTS shop'), "\n";
echo "thai ", run($a, 'CREATE SCHEMA `ร้านค้า`'), "\n";
$st = $a->prepare('CREATE DATABASE ?');
echo "param ", $st ? 'prepared' : $a->errno, "\n";
$r = new mysqli('127.0.0.1', 'reader', 'อ่าน-1', '', $port);
echo "reader ", run($r, 'DROP DATABASE shop'), "\n";
$a->select_db('shop');
$a->query('CREATE TABLE items (id INT PRIMARY KEY)');
$a->query('CREATE TABLE orders (id INT PRIMARY KEY)');
$b = new mysqli('127.0.0.1', 'phai', 'ลับ-123', 'shop', $port);
$drop = $a->prepare('DROP DATABASE shop');
echo "in use ", $drop->execute() ? 'dropped' : $drop->errno, "\n";
$b->close();
echo "dropped ", $drop->execute() ? $drop->affected_rows : $drop->errno, "\n";
echo "db ", $a->query('SELECT DATABASE()')->fetch_row()[0] ?? 'none', "\n";
echo "files ", count(glob($dir . '/shop.phdb*')), "\n";
echo "drop again ", $drop->execute() ? $drop->affected_rows : $drop->errno, "\n";
$drop->close();
echo "if exists ", run($a, 'DROP DATABASE IF EXISTS shop'), "\n";
echo "thai dropped ", run($a, 'DROP SCHEMA `ร้านค้า`'), "\n";
$pdo = new PDO("mysql:host=127.0.0.1;port=$port", 'phai', 'ลับ-123', [PDO::ATTR_EMULATE_PREPARES => false, PDO::ATTR_ERRMODE => PDO::ERRMODE_SILENT]);
$s = $pdo->prepare('CREATE DATABASE pdo_made');
echo "pdo create ", $s->execute() ? $s->rowCount() : $s->errorInfo()[1], "\n";
$s = $pdo->prepare('DROP DATABASE pdo_made');
echo "pdo drop ", $s->execute() ? $s->rowCount() : $s->errorInfo()[1], "\n";
echo "pdo again ", $s->execute() ? $s->rowCount() : $s->errorInfo()[1], "\n";
echo "still serving ", $a->query('SELECT 7')->fetch_row()[0], "\n";
"#;

/// DECIMAL past about 15 significant digits (dialect 25; the owner, 2026-12-07: refuse the value,
/// not the column): a column of any size is made; a value it can keep exactly goes in and comes
/// back with the same digits; one it can't is refused (1235), never stored changed, whether it
/// comes as a literal, a prepared string, a client's DOUBLE, worked out by an UPDATE, or a CAST.
/// The row is left as it was.
#[test]
fn decimals_past_fifteen_digits() {
    let Some(php) = tool("PHAI_PHP", r"D:\DesktopServer\php82\php.exe") else {
        eprintln!("no php here: skipped");
        return;
    };
    let (dir, port) = start("dec15");
    let script = dir.join("t.php");
    std::fs::write(&script, DECIMALS_15).unwrap();
    let out = Command::new(&php).arg(&script).arg(port.to_string()).output().unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    assert!(out.status.success(), "php failed:\n{stdout}\n{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(
        stdout,
        "table 0\nfits 1\nbig whole 1\nliteral 1235\nprepared 1235\ndouble 1235\nupdate 1235\ncast 1235\nfine cast 0.10000000000000000000\nrows 1234567890123.45|0.12345678901234500000 / 12345678901234567.00|0.10000000000000000000\nmessage phai-sql doesn't support this yet: 12345678901234567.89 for column 'big'\n"
    );
    common::integrity(&dir.join("shop.phdb"));
}

const DECIMALS_15: &str = r#"<?php
mysqli_report(MYSQLI_REPORT_OFF);
$port = (int)$argv[1];
$a = new mysqli('127.0.0.1', 'phai', 'ลับ-123', '', $port);
$a->query('CREATE DATABASE shop');
$a->select_db('shop');
$a->query('CREATE TABLE m (id INT PRIMARY KEY, big DECIMAL(20,2), fine DECIMAL(30,20))');
echo "table ", $a->errno, "\n";
$a->query("INSERT INTO m VALUES (1, 1234567890123.45, 0.123456789012345)");
echo "fits ", $a->errno ?: $a->affected_rows, "\n";
$a->query("INSERT INTO m VALUES (2, '12345678901234567', 0.1)");
echo "big whole ", $a->errno ?: $a->affected_rows, "\n";
$a->query("INSERT INTO m VALUES (3, 12345678901234567.89, 0)");
echo "literal ", $a->errno, "\n";
$message = $a->error;
$st = $a->prepare('INSERT INTO m VALUES (4, ?, 0)');
$v = '12345678901234567.89';
$st->bind_param('s', $v);
echo "prepared ", $st->execute() ? 'stored' : $st->errno, "\n";
$st = $a->prepare('UPDATE m SET fine = ? WHERE id = 2');
$d = 0.1 + 0.2;
$st->bind_param('d', $d);
echo "double ", $st->execute() ? 'stored' : $st->errno, "\n";
$a->query('UPDATE m SET big = 99, fine = fine + 0.2 WHERE id = 2');
echo "update ", $a->errno, "\n";
$r = $a->query('SELECT CAST(0.1 + 0.2 AS DECIMAL(30,20))');
echo "cast ", $r ? 'answered' : $a->errno, "\n";
echo "fine cast ", $a->query('SELECT CAST(0.1 AS DECIMAL(30,20))')->fetch_row()[0], "\n";
// Row 2 keeps its digits through the refused statements.
$rows = [];
foreach ($a->query('SELECT big, fine FROM m ORDER BY id')->fetch_all() as $row) $rows[] = implode('|', $row);
echo "rows ", implode(' / ', $rows), "\n";
echo "message ", substr($message, 0, strpos($message, ': a DECIMAL')), "\n";
"#;

/// What Phai ERP needs of the server (blueprint ก8), through PHP mysqli with prepared
/// statements, as the ERP sends them: the server's time zone (`SET time_zone` naming it, another
/// refused; NOW() in it), ON UPDATE CURRENT_TIMESTAMP (moved only when another column changes,
/// not when the statement sets it), UPDATE ... JOIN and UPDATE with an alias, HAVING without
/// GROUP BY, GROUP BY an alias, SELECT ... FOR UPDATE, MySQL's date functions, DATE_ADD, and a
/// DECIMAL column of whole and fractional numbers in a prepared statement's result.
#[test]
fn phai_erp_forms() {
    let Some(php) = tool("PHAI_PHP", r"D:\DesktopServer\php82\php.exe") else {
        eprintln!("no php here: skipped");
        return;
    };
    let dir = std::env::temp_dir().join("phai-sql-tests").join(format!("{}-server-erp", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    set_password(&dir, "phai", "ลับ-123").unwrap();
    let mut cfg = Config::new(&dir);
    cfg.addr = "127.0.0.1:0".parse().unwrap();
    cfg.time_zone = 7 * 3600;
    let server = Server::bind(cfg).unwrap();
    let port = server.local_addr().unwrap().port();
    std::thread::spawn(move || server.run());
    let script = dir.join("t.php");
    std::fs::write(&script, ERP).unwrap();
    let out = Command::new(&php).arg(&script).arg(port.to_string()).output().unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    assert!(out.status.success(), "php failed:\n{stdout}\n{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(
        stdout,
        "tz ok 1235 +07:00\nthai 1\nmoved A1:1 A2:0 A3:0\njoin A1 100.00 P x\nalias B1 150.00\nhaving P2\ngroup 2026-11:1 2026-12:2\nlock 7\ndates 2026 5 2026-12 2027-01-05 2024-02-29 3\ndecimal 10.00|10.50\nstored 2026-12-09 07:05:00 2026-12-06 2026-12-06 10:00:00.123|2026-12-07 00:00:00 2026-12-07 2027-01-01 00:00:00.000|2026-12-08 00:00:00   1292\nltr 11 1 16|2 42 2|7 7 0\nlimit 1 b 10|3 b 30|4 a 5 1064\ndecimal '30.00000' '10.00' '7'|'5.50000' '0.00' '-3'|NULL '0.13' '0' / '30.00000' '10.00' '7'|'5.50000' '0.00' '-3'|NULL '0.13' '0'\nconcat O200.00 a:7 7/7.00000 200.00-2.50-7-7|P0.13 b:3 0.1/2.50000 0.13-2.50-7-0.1 200.00;0.13 O200.00,P0.13\nexpr '400.00' '66.666667' '15.0000' '200.0' '200.0' '4.00' 200 2 200 '200.00' '200.00' 201.5 '30.0' 4.0|'0.26' '0.043333' '2.0000' '0.1' '0.1' '0.13' 0 2 1 '0.13' '0.13' 2.63 '4.0' 1.0|NULL NULL NULL NULL NULL NULL NULL NULL NULL '0.00' NULL NULL NULL NULL / '400.00' '66.666667' '15.0000' '200.0' '200.0' '4.00' 200 2 200 '200.00' '200.00' 201.5 '30.0' 4.0|'0.26' '0.043333' '2.0000' '0.1' '0.1' '0.13' 0 2 1 '0.13' '0.13' 2.63 '4.0' 1.0|NULL NULL NULL NULL NULL NULL NULL NULL NULL '0.00' NULL NULL NULL NULL / '200.13' '100.065000' '34' 3 '400.26' 1264 1366 66.67 99999999.99\n"
    );
    common::integrity(&dir.join("erp.phdb"));
}

/// Each database keeps the time zone it was made in (the owner, 2026-12-06: a new database is
/// given the system's zone): made by a server at +07:00, it is served at +07:00 by a server
/// set to UTC too; a file without a zone of its own is served in the server's; a connection
/// that named its zone can't move into a database kept in another.
#[test]
fn each_database_keeps_its_time_zone() {
    let Some(php) = tool("PHAI_PHP", r"D:\DesktopServer\php82\php.exe") else {
        eprintln!("no php here: skipped");
        return;
    };
    let dir = std::env::temp_dir().join("phai-sql-tests").join(format!("{}-server-zones", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    set_password(&dir, "phai", "ลับ-123").unwrap();
    // A file made before databases had zones (or by another program): none of its own.
    phai_sql::Database::create(dir.join("old.phdb")).unwrap();
    let serve = |zone: i32| {
        let mut cfg = Config::new(&dir);
        cfg.addr = "127.0.0.1:0".parse().unwrap();
        cfg.time_zone = zone;
        let server = Server::bind(cfg).unwrap();
        let port = server.local_addr().unwrap().port();
        std::thread::spawn(move || server.run());
        port
    };
    let (bangkok, utc) = (serve(7 * 3600), serve(0));
    let script = dir.join("t.php");
    std::fs::write(&script, ZONES).unwrap();
    let out = Command::new(&php).arg(&script).arg(bangkok.to_string()).arg(utc.to_string()).output().unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    assert!(out.status.success(), "php failed:\n{stdout}\n{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(stdout, "made +07:00 420\nmoved +07:00 420 2026-12-06 10:00:00\nold +00:00 0\nnamed 1235 1235 ok\nhidden 1146 1146 1\n");
    let db = phai_sql::Database::open(dir.join("tz.phdb")).unwrap();
    assert_eq!(phai_sql::server::database_time_zone(&db), Some(7 * 3600));
    assert_eq!(phai_sql::server::database_time_zone(&phai_sql::Database::open(dir.join("old.phdb")).unwrap()), None);
    common::integrity(&dir.join("tz.phdb"));
}

/// A database's zone in its file: every offset MySQL takes, back as written; a zone outside
/// MySQL's range or not in whole minutes refused; the computer's zone is in that range.
#[test]
fn database_time_zone_in_the_file() {
    let dir = std::env::temp_dir().join("phai-sql-tests").join(format!("{}-zone-header", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let db = phai_sql::Database::create(dir.join("z.phdb")).unwrap();
    assert_eq!(phai_sql::server::database_time_zone(&db), None);
    for z in ["+07:00", "+00:00", "-03:30", "+05:45", "-13:59", "+14:00", "+12:45"] {
        let secs = phai_sql::server::parse_time_zone(z).unwrap();
        phai_sql::server::set_database_time_zone(&db, secs).unwrap();
        assert_eq!(phai_sql::server::database_time_zone(&db).map(phai_sql::server::time_zone_text).as_deref(), Some(z));
    }
    for bad in [15 * 3600, -14 * 3600, 7 * 3600 + 30] {
        assert!(phai_sql::server::set_database_time_zone(&db, bad).is_err(), "{bad}");
    }
    // Kept as text in Phai's own table, which SQLite reads too.
    assert_eq!(db.query("SELECT value FROM _phai_settings WHERE name = 'time_zone'", &[]).unwrap().rows[0][0], phai_sql::Value::Text("+12:45".into()));
    drop(db);
    common::integrity(&dir.join("z.phdb"));
    let sys = phai_sql::server::system_time_zone();
    assert!(sys % 60 == 0 && (-(13 * 3600 + 59 * 60)..=14 * 3600).contains(&sys), "{sys}");
}

const ZONES: &str = r#"<?php
mysqli_report(MYSQLI_REPORT_OFF);
[$_, $bkk, $utc] = $argv;
$diff = fn ($m) => (int) round((strtotime(($r = $m->query('SELECT NOW(), UTC_TIMESTAMP()')->fetch_row())[0] . ' UTC') - strtotime($r[1] . ' UTC')) / 60);
$a = new mysqli('127.0.0.1', 'phai', 'ลับ-123', '', (int) $bkk);
$a->query('CREATE DATABASE tz');
$a->select_db('tz');
$a->query("CREATE TABLE ev (id INT PRIMARY KEY, at TIMESTAMP)");
$a->query("INSERT INTO ev VALUES (1, '2026-12-06 10:00:00')");
echo "made ", $a->query('SELECT @@time_zone')->fetch_row()[0], " ", $diff($a), "\n";
$b = new mysqli('127.0.0.1', 'phai', 'ลับ-123', 'tz', (int) $utc);
echo "moved ", $b->query('SELECT @@time_zone')->fetch_row()[0], " ", $diff($b), " ", $b->query('SELECT at FROM ev')->fetch_row()[0], "\n";
$b->select_db('old');
echo "old ", $b->query('SELECT @@time_zone')->fetch_row()[0], " ", $diff($b), "\n";
$c = new mysqli('127.0.0.1', 'phai', 'ลับ-123', '', (int) $utc);
$c->query("SET time_zone = '+00:00'");
$x = $c->select_db('tz') ? 'ok' : $c->errno;
$y = $c->query("SET time_zone = '+07:00'") ? 'ok' : $c->errno;
$c->query("SET time_zone = SYSTEM");
$z = $c->select_db('tz') ? 'ok' : $c->errno;
echo "named $x $y $z\n";
// Phai's own table: not there for the client, read or written; SHOW TABLES has ev alone.
$h = [$a->query('SELECT * FROM _phai_settings') ? 'ok' : $a->errno, $a->query("UPDATE `_phai_settings` SET value = '+00:00'") ? 'ok' : $a->errno, $a->query("SHOW TABLES")->num_rows];
echo "hidden ", implode(' ', $h), "\n";
"#;

const ERP: &str = r#"<?php
mysqli_report(MYSQLI_REPORT_OFF);
$port = (int)$argv[1];
$m = new mysqli('127.0.0.1', 'phai', 'ลับ-123', '', $port);
$m->set_charset('utf8mb4');
$m->query('CREATE DATABASE erp');
$m->select_db('erp');
$ok = $m->query("SET time_zone = '+07:00'") ? 'ok' : $m->errno;
$m->query("SET time_zone = '+00:00'");
echo "tz $ok {$m->errno} ", $m->query('SELECT @@time_zone')->fetch_row()[0], "\n";
echo "thai ", $m->query("SELECT TIMESTAMPDIFF_IS_7 FROM (SELECT (strftime('%H', NOW()) - strftime('%H', UTC_TIMESTAMP()) + 24) % 24 = 7 AS TIMESTAMPDIFF_IS_7) x")->fetch_row()[0], "\n";
$m->query("CREATE TABLE ih (inv VARCHAR(10) PRIMARY KEY, tot DECIMAL(10,2), paid DECIMAL(10,2) DEFAULT 0, st CHAR(1) DEFAULT 'U', updated_by VARCHAR(10), updated_at TIMESTAMP NOT NULL DEFAULT CURRENT_TIMESTAMP ON UPDATE CURRENT_TIMESTAMP)");
$m->query("CREATE TABLE ar (nbr VARCHAR(10) PRIMARY KEY, st CHAR(1), amt DECIMAL(10,2))");
$m->query("INSERT INTO ih (inv, tot, updated_at) VALUES ('A1',100,'2020-01-01 00:00:00'),('A2',200,'2020-01-01 00:00:00'),('A3',300,'2020-01-01 00:00:00')");
$m->query("INSERT INTO ar VALUES ('A1','P',100)");
$s = $m->prepare('UPDATE ih SET tot = ? WHERE inv = ?');
foreach ([['101', 'A1'], ['200', 'A2']] as [$t, $i]) { $s->bind_param('ss', $t, $i); $s->execute(); }
$m->query("UPDATE ih SET tot = 1, updated_at = '2021-01-01 00:00:00' WHERE inv = 'A3'");
$r = $m->query("SELECT inv, updated_at > '2025-01-01' FROM ih ORDER BY inv")->fetch_all();
echo "moved ", implode(' ', array_map(fn ($x) => "$x[0]:$x[1]", $r)), "\n";
$s = $m->prepare("UPDATE ih h JOIN ar a ON a.nbr = h.inv SET h.paid = IF(a.st = 'P', h.tot - 1, 0), h.st = a.st, h.updated_by = ? WHERE h.inv = ?");
$u = 'x'; $i = 'A1'; $s->bind_param('ss', $u, $i); $s->execute();
echo "join ", implode(' ', $m->query("SELECT inv, paid, st, updated_by FROM ih WHERE inv = 'A1'")->fetch_row()), "\n";
$m->query("CREATE TABLE bl (nbr VARCHAR(10) PRIMARY KEY, amt DECIMAL(10,2))");
$m->query("INSERT INTO bl VALUES ('B1', 0)");
$s = $m->prepare("UPDATE bl b SET b.amt = (SELECT SUM(h.tot) FROM ih h WHERE h.inv IN ('A1', 'A2')) - ? WHERE b.nbr = ?");
$x = 151; $n = 'B1'; $s->bind_param('is', $x, $n); $s->execute();
echo "alias ", implode(' ', $m->query("SELECT nbr, amt FROM bl")->fetch_row()), "\n";
$m->query("CREATE TABLE ps (part VARCHAR(5), safe INT, rop INT)");
$m->query("INSERT INTO ps VALUES ('P1', 5, 2), ('P2', 0, 9)");
echo "having ", $m->query("SELECT part, GREATEST(safe, rop) AS point, (SELECT 4) AS oh FROM ps WHERE GREATEST(safe, rop) > 0 HAVING oh < point ORDER BY oh / point LIMIT 5")->fetch_row()[0], "\n";
$m->query("CREATE TABLE gl (d DATE, amt INT)");
$m->query("INSERT INTO gl VALUES ('2026-11-30', 1), ('2026-12-01', 1), ('2026-12-06', 1)");
$r = $m->query("SELECT DATE_FORMAT(d, '%Y-%m') AS ym, COUNT(*) FROM gl GROUP BY ym ORDER BY ym")->fetch_all();
echo "group ", implode(' ', array_map(fn ($x) => "$x[0]:$x[1]", $r)), "\n";
$m->query("CREATE TABLE ctrl (id INT PRIMARY KEY, n INT)");
$m->query("INSERT INTO ctrl VALUES (1, 6)");
$m->begin_transaction();
$n = $m->query("SELECT n FROM ctrl WHERE id = 1 FOR UPDATE")->fetch_row()[0];
$m->query("UPDATE ctrl SET n = " . ($n + 1) . " WHERE id = 1");
$m->commit();
echo "lock ", $m->query("SELECT n FROM ctrl")->fetch_row()[0], "\n";
$s = $m->prepare("SELECT YEAR(?), DATEDIFF(?, '2026-12-01'), DATE_FORMAT(?, '%Y-%m'), DATE_ADD(?, INTERVAL 30 DAY), LAST_DAY('2024-02-10'), MONTH(DATE_SUB('2026-04-30', INTERVAL 1 MONTH))");
$d = '2026-12-06'; $s->bind_param('ssss', $d, $d, $d, $d); $s->execute();
echo "dates ", implode(' ', $s->get_result()->fetch_row()), "\n";
$m->query("CREATE TABLE dec_t (id INT PRIMARY KEY, q DECIMAL(10,2))");
$m->query("INSERT INTO dec_t VALUES (1, 10), (2, 10.5)");
$s = $m->prepare("SELECT q FROM dec_t WHERE id > ? ORDER BY id");
$z = 0; $s->bind_param('i', $z); $s->execute();
echo "decimal ", implode('|', array_map(fn ($x) => $x[0], $s->get_result()->fetch_all())), "\n";
$m->query("CREATE TABLE ev (id INT PRIMARY KEY, at DATETIME, day DATE, ms DATETIME(3))");
$m->query("INSERT INTO ev VALUES (1, '2026-12-06', '2026-12-06 10:00', '2026-12-06 10:00:00.1234'), (2, 20261207, '2026/12/7', '2026-12-31 23:59:59.9996')");
$s = $m->prepare("INSERT INTO ev (id, at) VALUES (3, ?)");
$d = '2026-12-08'; $s->bind_param('s', $d); $s->execute();
$m->query("UPDATE ev SET at = '2026-12-09 7:5' WHERE id = 1");
$bad = $m->query("INSERT INTO ev (id, at) VALUES (4, '2026-02-30')") ? 'ok' : $m->errno;
echo "stored ", implode('|', array_map(fn ($x) => implode(' ', $x), $m->query("SELECT at, day, ms FROM ev ORDER BY id")->fetch_all())), " $bad\n";
$m->query("CREATE TABLE lw (id INT PRIMARY KEY, a INT, b INT, c INT)");
$m->query("CREATE TABLE lo (id INT PRIMARY KEY, z INT)");
$m->query("CREATE TABLE lp (id INT PRIMARY KEY, a INT)");
$m->query("INSERT INTO lw VALUES (1, 1, 0, 0)"); $m->query("INSERT INTO lo VALUES (1, 5)"); $m->query("INSERT INTO lp VALUES (1, 42)");
$s = $m->prepare("UPDATE lw SET a = a + ?, b = IF(a >= ?, 1, 2), c = (SELECT z + a FROM lo LIMIT 1) WHERE id = ?");
$x = 10; $y = 11; $one = 1; $s->bind_param('iii', $x, $y, $one); $s->execute();
$r = [implode(' ', $m->query("SELECT a, b, c FROM lw")->fetch_row())];
$m->query("UPDATE lw SET a = 2, b = (SELECT max(a) FROM lp), c = (SELECT a FROM lp UNION SELECT a FROM lo ORDER BY 1 LIMIT 1) WHERE id = 1");
$r[] = implode(' ', $m->query("SELECT a, b, c FROM lw")->fetch_row());
$m->query("INSERT INTO lw VALUES (1, 0, 0, 0) ON DUPLICATE KEY UPDATE a = a + 5, b = a, c = VALUES(a)");
$r[] = implode(' ', $m->query("SELECT a, b, c FROM lw")->fetch_row());
echo "ltr ", implode('|', $r), "\n";
$m->query("CREATE TABLE lq (id INT PRIMARY KEY AUTO_INCREMENT, k VARCHAR(5), n INT)");
$m->query("INSERT INTO lq (k, n) VALUES ('b', 1), ('a', 2), ('b', 3), ('a', 4), ('b', 5)");
$m->query("UPDATE lq SET n = n * 10 WHERE k = 'b' LIMIT 2");
$s = $m->prepare("UPDATE lq SET n = n + 1 WHERE k = ? ORDER BY n DESC LIMIT ?");
$k = 'a'; $one = 1; $s->bind_param('si', $k, $one); $s->execute();
$m->query("DELETE FROM lq ORDER BY n LIMIT 1");
$m->query("DELETE FROM lq AS x WHERE x.k = 'b' ORDER BY x.id DESC LIMIT 1");
$bad = $m->query("DELETE FROM lq LIMIT 1, 1") ? 'ok' : $m->errno;
echo "limit ", implode('|', array_map(fn ($x) => implode(' ', $x), $m->query("SELECT id, k, n FROM lq ORDER BY id")->fetch_all())), " $bad\n";
// A DECIMAL column as MySQL sends it, to a client that takes numbers as numbers (the bug: a first
// row's integer made the column LONGLONG, and a later 5.5 arrived as 5).
$d = mysqli_init(); $d->options(MYSQLI_OPT_INT_AND_FLOAT_NATIVE, 1); $d->real_connect('127.0.0.1', 'phai', 'ลับ-123', 'erp', $port);
$d->query("CREATE TABLE dq (id INT PRIMARY KEY, q DECIMAL(15,5), s DECIMAL(5,2), n DECIMAL(10,0))");
$d->query("INSERT INTO dq VALUES (1, 30, 10, 7), (2, 5.5, -0.001, -3), (3, NULL, 0.125, 0)");
$st = $d->prepare("SELECT q, s, n FROM dq WHERE id > ? ORDER BY id");
$z = 0; $st->bind_param('i', $z); $st->execute();
$bin = array_map(fn ($r) => implode(' ', array_map(fn ($x) => var_export($x, true), $r)), $st->get_result()->fetch_all());
$txt = array_map(fn ($r) => implode(' ', array_map(fn ($x) => var_export($x, true), $r)), $d->query("SELECT q, s, n FROM dq ORDER BY id")->fetch_all());
echo "decimal ", implode('|', $bin), " / ", implode('|', $txt), "\n";
$d->query("CREATE TABLE cq (nbr VARCHAR(5) PRIMARY KEY, st CHAR(1), amt DECIMAL(10,2), q DECIMAL(15,5), r DOUBLE)");
$d->query("INSERT INTO cq VALUES ('a', 'O', 200, 7, 7), ('b', 'P', 0.125, 2.5, 0.1)");
$cc = array_map(fn ($x) => implode(' ', $x), $d->query("SELECT CONCAT(st, amt), CONCAT(nbr, ':', ROUND(q)), CONCAT(r, '/', q), CONCAT_WS('-', amt, 2.50, 7, NULL, r) FROM cq ORDER BY nbr")->fetch_all());
$d->query("CREATE VIEW cv AS SELECT CONCAT(st, amt) AS s FROM cq");
echo "concat ", implode('|', $cc), " ", $d->query("SELECT GROUP_CONCAT(amt ORDER BY nbr SEPARATOR ';') FROM cq")->fetch_row()[0], " ", implode(',', array_column($d->query("SELECT s FROM cv ORDER BY s")->fetch_all(), 0)), "\n";
// Expressions typed as MySQL types them (mysql/types.rs) and DECIMAL values stored as MySQL
// stores them (0.125 into DECIMAL(10,2) is 0.13, and every sum after it adds 0.13).
$d->query("CREATE TABLE eq (id INT PRIMARY KEY, i INT, amt DECIMAL(10,2), r DOUBLE, v VARCHAR(5))");
$d->query("INSERT INTO eq VALUES (1, 30, 200, 1.5, '3'), (2, 4, 0.125, 2.5, 'x'), (3, NULL, NULL, NULL, NULL)");
$sql = "SELECT amt * 2, amt / 3, i / 2, ROUND(amt, 1), TRUNCATE(amt, 1), amt % 7, CAST(amt AS SIGNED), CAST(r AS SIGNED), CEIL(amt), IFNULL(amt, 0), CAST(amt AS CHAR), amt + r, i * 1.0, v + 1 FROM eq ORDER BY id";
$row = fn ($r) => implode(' ', array_map(fn ($x) => var_export($x, true), $r));
$txt = array_map($row, $d->query($sql)->fetch_all());
$st = $d->prepare($sql); $st->execute(); $bin = array_map($row, $st->get_result()->fetch_all());
$sum = $row($d->query("SELECT SUM(amt), AVG(amt), SUM(i), COUNT(*), SUM(amt * 2) FROM eq")->fetch_row());
$bad = [];
foreach (["999999999.995", "'abc'"] as $v) { $bad[] = $d->query("INSERT INTO eq (id, amt) VALUES (9, $v)") ? 'ok' : $d->errno; }
$d->query("INSERT IGNORE INTO eq (id, amt) VALUES (9, 99999999999)");
$d->query("UPDATE eq SET amt = amt / 3 WHERE id = 1");
echo "expr ", implode('|', $txt), " / ", implode('|', $bin), " / $sum ", implode(' ', $bad), " ", implode(' ', array_column($d->query("SELECT amt FROM eq WHERE id IN (1, 9) ORDER BY id")->fetch_all(), 0)), "\n";
"#;

/// What phpMyAdmin does: its own SQL export (tables made without keys, then ALTER TABLE adding the
/// primary keys, indexes, AUTO_INCREMENT and the foreign key) imported through mysqli; then the
/// counter, the foreign key, MySQL's DIV and SUBSTRING_INDEX, a `db`.`table` name with no database
/// selected, and the column flags phpMyAdmin finds the key by.
const PMA: &str = r#"<?php
mysqli_report(MYSQLI_REPORT_OFF);
$port = (int)$argv[1];
$m = new mysqli('127.0.0.1', 'phai', 'ลับ-123', '', $port);
$m->set_charset('utf8mb4');
$m->query('CREATE DATABASE shop');
$m->select_db('shop');
$dump = <<<'SQL'
SET SQL_MODE = "NO_AUTO_VALUE_ON_ZERO";
START TRANSACTION;
SET time_zone = "+00:00";
CREATE TABLE `items` (
  `id` int NOT NULL,
  `name` varchar(50) NOT NULL,
  `price` double NOT NULL,
  `note` text DEFAULT NULL
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_bin;
INSERT INTO `items` (`id`, `name`, `price`, `note`) VALUES
(1, 'ข้าวผัดกุ้ง', 65.5, NULL),
(2, 'ต้มยำ', 120, 'เผ็ดน้อย'),
(4, 'it\'s \"quoted\"', 0, 'back\\slash');
CREATE TABLE `orders` (
  `id` int NOT NULL,
  `item_id` int NOT NULL,
  `qty` int NOT NULL DEFAULT '1'
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_bin;
INSERT INTO `orders` (`id`, `item_id`, `qty`) VALUES
(1, 1, 2),
(2, 2, 1);
ALTER TABLE `items`
  ADD PRIMARY KEY (`id`),
  ADD KEY `items_name` (`name`);
ALTER TABLE `orders`
  ADD PRIMARY KEY (`id`),
  ADD KEY `item_id` (`item_id`);
ALTER TABLE `items`
  MODIFY `id` int NOT NULL AUTO_INCREMENT, AUTO_INCREMENT=8;
ALTER TABLE `orders`
  MODIFY `id` int NOT NULL AUTO_INCREMENT, AUTO_INCREMENT=3;
ALTER TABLE `orders`
  ADD CONSTRAINT `orders_ibfk_1` FOREIGN KEY (`item_id`) REFERENCES `items` (`id`) ON DELETE CASCADE;
COMMIT;
SQL;
$n = 0;
if ($m->multi_query($dump)) {
    do {
        $n++;
        if ($r = $m->store_result()) $r->free();
    } while ($m->more_results() && $m->next_result());
}
echo "import ", $n, " ", $m->errno, "\n";
$m->query("INSERT INTO items (name, price) VALUES ('ชาเย็น', 40)");
echo "next id ", $m->insert_id, "\n";
$r = $m->query("INSERT INTO orders (item_id) VALUES (99)");
echo "fk ", $m->errno, "\n";
$m->query("DELETE FROM items WHERE id = 1");
echo "cascade ", $m->query("SELECT count(*) FROM orders")->fetch_row()[0], "\n";
$row = $m->query("SELECT 7 DIV 2, -7 DIV 2, SUBSTRING_INDEX('a.b.c', '.', 2), SUBSTRING_INDEX('a.b.c', '.', -1)")->fetch_row();
echo "funcs ", implode('|', $row), "\n";
$m2 = new mysqli('127.0.0.1', 'phai', 'ลับ-123', '', $port);
$m2->set_charset('utf8mb4');
echo "qualified ", $m2->query("SELECT name FROM `shop`.`items` WHERE id = 4")->fetch_row()[0], "\n";
$r = $m->query("SELECT id, name, note FROM items LIMIT 1");
foreach ($r->fetch_fields() as $f) {
    echo "field ", $f->name, " ", $f->table, " ", $f->orgtable, " ", $f->flags & (1 | 2 | 8 | 512), "\n";
}
$c = $m->query("SHOW CREATE TABLE orders")->fetch_row()[1];
echo strpos($c, 'PRIMARY KEY (`id`)') !== false ? "pk" : "no pk", " ", strpos($c, 'CONSTRAINT `orders_ibfk_1` FOREIGN KEY (`item_id`) REFERENCES `items` (`id`) ON DELETE CASCADE') !== false ? "fk" : "no fk", "\n";
"#;

#[test]
fn phpmyadmin_import_and_alter() {
    let Some(php) = tool("PHAI_PHP", r"D:\DesktopServer\php82\php.exe") else {
        eprintln!("no php here: skipped");
        return;
    };
    let (dir, port) = start("pma");
    let script = dir.join("t.php");
    std::fs::write(&script, PMA).unwrap();
    let out = Command::new(&php).arg(&script).arg(port.to_string()).output().unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    assert!(out.status.success(), "php failed:\n{stdout}\n{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(
        stdout,
        "import 13 0\nnext id 8\nfk 1452\ncascade 1\nfuncs 3|-3|a.b|c\nqualified it's \"quoted\"\nfield id items items 515\nfield name items items 9\nfield note items items 0\npk fk\n"
    );
    common::integrity(&dir.join("shop.phdb"));
}

/// TLS through SChannel: a certificate made here with OpenSSL's command (from PHAI_OPENSSL or
/// `D:\DesktopServer`), a server that refuses logins outside TLS (MySQL's 3159), the `mysql`
/// command checking the certificate and the name, TLS 1.2 and 1.3, and PHP's mysqli and PDO
/// sending and reading back a value of many TLS records.
#[cfg(windows)]
#[test]
fn tls() {
    let (Some(openssl), Some(bin), Some(php)) = (
        tool("PHAI_OPENSSL", r"D:\DesktopServer\apache24\bin\openssl.exe"),
        tool("PHAI_MYSQL", r"D:\DesktopServer\mysql80\bin\mysql.exe"),
        tool("PHAI_PHP", r"D:\DesktopServer\php82\php.exe"),
    ) else {
        eprintln!("no openssl / mysql / php here: skipped");
        return;
    };
    let dir = std::env::temp_dir().join("phai-sql-tests").join(format!("{}-server-tls", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let certs = dir.join("certs");
    std::fs::create_dir_all(&certs).unwrap();
    std::fs::write(certs.join("min.cnf"), "[req]\ndistinguished_name=dn\n[dn]\n").unwrap();
    let ossl = |args: &[&str]| {
        let out = Command::new(&openssl).args(args).current_dir(&certs).env("OPENSSL_CONF", certs.join("min.cnf")).output().unwrap();
        assert!(out.status.success(), "openssl {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    };
    ossl(&["req", "-x509", "-newkey", "rsa:2048", "-nodes", "-keyout", "key.pem", "-out", "cert.pem", "-days", "2", "-subj", "/CN=localhost", "-addext", "subjectAltName=DNS:localhost,IP:127.0.0.1"]);
    ossl(&["pkcs12", "-export", "-in", "cert.pem", "-inkey", "key.pem", "-out", "server.pfx", "-passout", "pass:test-pfx-123"]);
    let ca = certs.join("cert.pem");

    set_password(&dir, "phai", "ลับ-123").unwrap();
    let mut cfg = Config::new(&dir);
    cfg.addr = "127.0.0.1:0".parse().unwrap();
    cfg.tls = Some(std::sync::Arc::new(phai_sql::server::tls::Identity::from_pfx_file(&certs.join("server.pfx"), "test-pfx-123").unwrap()));
    cfg.require_tls = true;
    assert!(phai_sql::server::tls::Identity::from_pfx_file(&certs.join("server.pfx"), "wrong").is_err());
    let server = Server::bind(cfg).unwrap();
    let port = server.local_addr().unwrap().port();
    std::thread::spawn(move || server.run());

    let run = |extra: &[String], sql: &str| -> Result<String, String> {
        let out = Command::new(&bin)
            .args(["--protocol=TCP", "-h", "127.0.0.1", "-P", &port.to_string(), "-u", "phai", "--password=ลับ-123", "--batch", "--skip-column-names", "--default-character-set=utf8mb4"])
            .args(extra)
            .args(["-e", sql])
            .output()
            .unwrap();
        if out.status.success() {
            Ok(String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n"))
        } else {
            Err(String::from_utf8_lossy(&out.stderr).into_owned())
        }
    };
    let verify = vec!["--ssl-mode=VERIFY_IDENTITY".to_string(), format!("--ssl-ca={}", ca.display())];
    assert_eq!(run(&verify, "SHOW SESSION STATUS LIKE 'Ssl_version'").unwrap(), "Ssl_version\tTLSv1.3\n");
    assert_eq!(run(&["--tls-version=TLSv1.2".to_string()], "SHOW SESSION STATUS LIKE 'Ssl_version'; SELECT @@have_ssl, @@require_secure_transport").unwrap(), "Ssl_version\tTLSv1.2\nYES\t1\n");
    let e = run(&["--ssl-mode=DISABLED".to_string()], "SELECT 1").unwrap_err();
    assert!(e.contains("ERROR 3159"), "{e}");

    let script = dir.join("t.php");
    std::fs::write(
        &script,
        r#"<?php
mysqli_report(MYSQLI_REPORT_OFF);
[$_, $port, $ca] = $argv;
$m = mysqli_init();
$m->ssl_set(null, null, $ca, null, null);
$m->options(MYSQLI_OPT_SSL_VERIFY_SERVER_CERT, true);
if (!$m->real_connect('127.0.0.1', 'phai', 'ลับ-123', '', (int)$port, null, MYSQLI_CLIENT_SSL)) { echo "connect ", $m->connect_errno, "\n"; exit(1); }
$m->query("CREATE DATABASE big");
$m->select_db('big');
$m->query("CREATE TABLE b(id INT AUTO_INCREMENT PRIMARY KEY, v LONGTEXT)");
$v = str_repeat("ข้อมูล-", 150000);
$st = $m->prepare("INSERT INTO b(v) VALUES (?)");
$st->bind_param('s', $v);
$st->execute();
$back = $m->query("SELECT v FROM b WHERE id = " . $m->insert_id)->fetch_row()[0];
echo "big ", strlen($v), " ", $back === $v ? "same" : "different", "\n";
$pdo = new PDO("mysql:host=127.0.0.1;port=$port;dbname=big", 'phai', 'ลับ-123', [PDO::MYSQL_ATTR_SSL_CA => $ca, PDO::ATTR_ERRMODE => PDO::ERRMODE_EXCEPTION]);
echo "pdo ", $pdo->query("SHOW SESSION STATUS LIKE 'Ssl_version'")->fetch(PDO::FETCH_NUM)[1], " ", $pdo->query("SELECT count(*) FROM b")->fetchColumn(), "\n";
"#,
    )
    .unwrap();
    let out = Command::new(&php).arg(&script).arg(port.to_string()).arg(&ca).output().unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    assert!(out.status.success(), "php failed:\n{stdout}\n{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(stdout, "big 2850000 same\npdo TLSv1.3 1\n");
    common::integrity(&dir.join("big.phdb"));
}

/// TLS from PEM files (`--tls-cert` / `--tls-key`: rustls with RustCrypto, the path Linux takes),
/// checked as the SChannel path is: the `mysql` command verifying the certificate and the name,
/// TLS 1.2 and 1.3, a login outside TLS refused, and PHP's mysqli and PDO sending and reading back
/// a value of many TLS records; once with an RSA key, once with an ECDSA (P-256) key in SEC1.
#[test]
fn tls_from_pem_files() {
    let (Some(openssl), Some(bin), Some(php)) = (
        tool("PHAI_OPENSSL", r"D:\DesktopServer\apache24\bin\openssl.exe"),
        tool("PHAI_MYSQL", r"D:\DesktopServer\mysql80\bin\mysql.exe"),
        tool("PHAI_PHP", r"D:\DesktopServer\php82\php.exe"),
    ) else {
        eprintln!("no openssl / mysql / php here: skipped");
        return;
    };
    for kind in ["rsa", "ecdsa"] {
        let dir = std::env::temp_dir().join("phai-sql-tests").join(format!("{}-server-pem-{kind}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let certs = dir.join("certs");
        std::fs::create_dir_all(&certs).unwrap();
        std::fs::write(certs.join("min.cnf"), "[req]\ndistinguished_name=dn\n[dn]\n").unwrap();
        let ossl = |args: &[&str]| {
            let out = Command::new(&openssl).args(args).current_dir(&certs).env("OPENSSL_CONF", certs.join("min.cnf")).output().unwrap();
            assert!(out.status.success(), "openssl {args:?}: {}", String::from_utf8_lossy(&out.stderr));
        };
        let newkey = if kind == "rsa" { "rsa:2048" } else { "ec" };
        let mut req = vec!["req", "-x509", "-newkey", newkey];
        if kind == "ecdsa" {
            req.extend(["-pkeyopt", "ec_paramgen_curve:P-256"]);
        }
        req.extend(["-nodes", "-keyout", "key.pem", "-out", "cert.pem", "-days", "2", "-subj", "/CN=localhost", "-addext", "subjectAltName=DNS:localhost,IP:127.0.0.1"]);
        ossl(&req);
        if kind == "ecdsa" {
            // SEC1 ("BEGIN EC PRIVATE KEY"), as many servers keep an EC key.
            ossl(&["ec", "-in", "key.pem", "-out", "key-sec1.pem"]);
            std::fs::rename(certs.join("key-sec1.pem"), certs.join("key.pem")).unwrap();
        }
        let ca = certs.join("cert.pem");
        // A key that is not the certificate's is refused when the server starts.
        assert!(phai_sql::server::pem_tls::Identity::from_pem(&std::fs::read(&ca).unwrap(), b"not a key").is_err());

        set_password(&dir, "phai", "ลับ-123").unwrap();
        let mut cfg = Config::new(&dir);
        cfg.addr = "127.0.0.1:0".parse().unwrap();
        cfg.pem_tls = Some(std::sync::Arc::new(phai_sql::server::pem_tls::Identity::from_pem_files(&ca, &certs.join("key.pem")).unwrap()));
        cfg.require_tls = true;
        let server = Server::bind(cfg).unwrap();
        let port = server.local_addr().unwrap().port();
        std::thread::spawn(move || server.run());

        let run = |extra: &[String], sql: &str| -> Result<String, String> {
            let out = Command::new(&bin)
                .args(["--protocol=TCP", "-h", "127.0.0.1", "-P", &port.to_string(), "-u", "phai", "--password=ลับ-123", "--batch", "--skip-column-names", "--default-character-set=utf8mb4"])
                .args(extra)
                .args(["-e", sql])
                .output()
                .unwrap();
            if out.status.success() {
                Ok(String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n"))
            } else {
                Err(String::from_utf8_lossy(&out.stderr).into_owned())
            }
        };
        let verify = vec!["--ssl-mode=VERIFY_IDENTITY".to_string(), format!("--ssl-ca={}", ca.display())];
        assert_eq!(run(&verify, "SHOW SESSION STATUS LIKE 'Ssl_version'").unwrap(), "Ssl_version\tTLSv1.3\n", "{kind}");
        let cipher = run(&verify, "SHOW SESSION STATUS LIKE 'Ssl_cipher'").unwrap();
        assert!(cipher.starts_with("Ssl_cipher\tTLS_"), "{kind}: {cipher}");
        let v12 = run(&["--tls-version=TLSv1.2".to_string()], "SHOW SESSION STATUS LIKE 'Ssl_version'; SHOW SESSION STATUS LIKE 'Ssl_cipher'; SELECT @@have_ssl").unwrap();
        assert!(v12.starts_with("Ssl_version\tTLSv1.2\nSsl_cipher\tTLS_ECDHE_"), "{kind}: {v12}");
        assert!(!v12.contains("CHACHA20"), "{kind}: TLS 1.2 ChaCha20 is left out: {v12}");
        let e = run(&["--ssl-mode=DISABLED".to_string()], "SELECT 1").unwrap_err();
        assert!(e.contains("ERROR 3159"), "{kind}: {e}");

        let script = dir.join("t.php");
        std::fs::write(
            &script,
            r#"<?php
mysqli_report(MYSQLI_REPORT_OFF);
[$_, $port, $ca] = $argv;
$m = mysqli_init();
$m->ssl_set(null, null, $ca, null, null);
$m->options(MYSQLI_OPT_SSL_VERIFY_SERVER_CERT, true);
if (!$m->real_connect('127.0.0.1', 'phai', 'ลับ-123', '', (int)$port, null, MYSQLI_CLIENT_SSL)) { echo "connect ", $m->connect_errno, "\n"; exit(1); }
$m->query("CREATE DATABASE big");
$m->select_db('big');
$m->query("CREATE TABLE b(id INT AUTO_INCREMENT PRIMARY KEY, v LONGTEXT)");
$v = str_repeat("ข้อมูล-", 150000);
$st = $m->prepare("INSERT INTO b(v) VALUES (?)");
$st->bind_param('s', $v);
$st->execute();
$back = $m->query("SELECT v FROM b WHERE id = " . $m->insert_id)->fetch_row()[0];
echo "big ", strlen($v), " ", $back === $v ? "same" : "different", "\n";
$pdo = new PDO("mysql:host=127.0.0.1;port=$port;dbname=big", 'phai', 'ลับ-123', [PDO::MYSQL_ATTR_SSL_CA => $ca, PDO::ATTR_ERRMODE => PDO::ERRMODE_EXCEPTION]);
echo "pdo ", $pdo->query("SHOW SESSION STATUS LIKE 'Ssl_version'")->fetch(PDO::FETCH_NUM)[1], " ", $pdo->query("SELECT count(*) FROM b")->fetchColumn(), "\n";
"#,
        )
        .unwrap();
        let out = Command::new(&php).arg(&script).arg(port.to_string()).arg(&ca).output().unwrap();
        let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
        assert!(out.status.success(), "{kind}: php failed:\n{stdout}\n{}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(stdout, "big 2850000 same\npdo TLSv1.3 1\n", "{kind}");
        common::integrity(&dir.join("big.phdb"));
    }
}

/// Stage 6's user accounts through SQL (phpMyAdmin's "User accounts" page): users made, granted,
/// shown and dropped on phai-sql's roles; the `mysql` schema readable by an owner only; what has no
/// counterpart refused; SHOW STATUS counting for real.
#[test]
fn user_accounts() {
    let Some(bin) = tool("PHAI_MYSQL", r"D:\DesktopServer\mysql80\bin\mysql.exe") else {
        eprintln!("no mysql command here: skipped");
        return;
    };
    let (dir, port) = start("users");
    let run = |user: &str, pw: &str, db: Option<&str>, sql: &str| -> Result<String, String> {
        let mut cmd = Command::new(&bin);
        cmd.args(["--protocol=TCP", "--get-server-public-key", "-h", "127.0.0.1", "-P", &port.to_string(), "-u", user, "--batch", "--skip-column-names", "--default-character-set=utf8mb4"]);
        cmd.arg(format!("--password={pw}"));
        if let Some(d) = db {
            cmd.args(["-D", d]);
        }
        let out = cmd.args(["-e", sql]).output().unwrap();
        if out.status.success() {
            Ok(String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n"))
        } else {
            Err(String::from_utf8_lossy(&out.stderr).into_owned())
        }
    };
    let owner = |sql: &str| run("phai", "ลับ-123", None, sql);
    owner("CREATE DATABASE shop; USE shop; CREATE TABLE items (id INT AUTO_INCREMENT PRIMARY KEY, name VARCHAR(20)); CREATE TABLE secret (x INT); INSERT INTO items (name) VALUES ('a'), ('b')").unwrap();
    // phpMyAdmin's way of adding a user, then a table granted.
    owner("CREATE USER 'reader'@'%' IDENTIFIED WITH caching_sha2_password BY 'r-1'; GRANT USAGE ON *.* TO 'reader'@'%' REQUIRE NONE WITH MAX_QUERIES_PER_HOUR 0 MAX_CONNECTIONS_PER_HOUR 0 MAX_UPDATES_PER_HOUR 0 MAX_USER_CONNECTIONS 0; ALTER USER 'reader'@'%' REQUIRE NONE WITH MAX_QUERIES_PER_HOUR 0; GRANT SELECT ON `shop`.`items` TO 'reader'@'%'").unwrap();
    assert_eq!(owner("SHOW GRANTS FOR 'reader'@'%'").unwrap(), "GRANT USAGE ON *.* TO `reader`@`%`\nGRANT SELECT ON `shop`.`items` TO `reader`@`%`\n");
    assert_eq!(owner("SELECT User, Host, Select_priv, Create_user_priv FROM mysql.user ORDER BY User").unwrap(), "phai\t%\tY\tY\nreader\t%\tN\tN\n");
    assert_eq!(owner("SELECT Db, User, Table_name, Table_priv FROM mysql.tables_priv").unwrap(), "shop\treader\titems\tSelect\n");
    assert_eq!(owner("USE mysql; SELECT count(*) FROM user; SHOW TABLES LIKE 'user'").unwrap(), "2\nuser\n");
    assert!(owner("SHOW COLUMNS FROM `mysql`.`user`").unwrap().starts_with("Host\tchar(255)"));
    // MySQL's compound with its parts in parentheses, as phpMyAdmin lists the users.
    assert_eq!(owner("(SELECT DISTINCT `User` FROM `mysql`.`user`) UNION (SELECT DISTINCT `User` FROM `mysql`.`tables_priv`) ORDER BY `User`").unwrap(), "phai\nreader\n");
    // The user reads what was granted, and nothing else; can't manage users or read `mysql`.
    let reader = |sql: &str| run("reader", "r-1", Some("shop"), sql);
    assert_eq!(reader("SELECT count(*) FROM items").unwrap(), "2\n");
    assert!(reader("SELECT * FROM secret").is_err());
    assert!(reader("INSERT INTO items (name) VALUES ('c')").is_err());
    assert!(reader("CREATE USER x IDENTIFIED BY 'y'").unwrap_err().contains("1227"));
    assert!(reader("SELECT * FROM mysql.user").unwrap_err().contains("1142"));
    assert!(reader("SHOW GRANTS FOR phai").unwrap_err().contains("1044"));
    reader("SET PASSWORD = 'r-2'").unwrap();
    assert!(run("reader", "r-2", Some("shop"), "SELECT 1").is_ok());
    // What has no counterpart here is refused, with what there is instead.
    for bad in ["GRANT INSERT ON shop.items TO reader", "GRANT SELECT ON shop.* TO reader", "CREATE USER 'h'@'10.0.0.1' IDENTIFIED BY 'z'", "RENAME USER reader TO r2"] {
        let e = owner(bad).unwrap_err();
        assert!(e.contains("1235") && e.contains("roles"), "{bad}: {e}");
    }
    assert!(owner("CREATE USER reader IDENTIFIED BY 'z'").unwrap_err().contains("1396"));
    // This computer only, or anywhere: 'u'@'localhost' and 'u'@'%' as MySQL keeps them - one host a
    // user here, the other host no such account.
    owner("CREATE USER 'clerk'@'localhost' IDENTIFIED BY 'c-123456'; GRANT SELECT ON shop.items TO 'clerk'@'localhost'").unwrap();
    assert_eq!(owner("SELECT User, Host FROM mysql.user WHERE User = 'clerk'").unwrap(), "clerk	localhost
");
    assert_eq!(owner("SHOW GRANTS FOR 'clerk'@'localhost'").unwrap(), "GRANT USAGE ON *.* TO `clerk`@`localhost`
GRANT SELECT ON `shop`.`items` TO `clerk`@`localhost`
");
    assert!(owner("SHOW GRANTS FOR 'clerk'@'%'").unwrap_err().contains("1141"));
    assert!(owner("DROP USER 'clerk'@'%'").unwrap_err().contains("1396"));
    assert!(owner("CREATE USER 'clerk'@'%' IDENTIFIED BY 'x-123456'").unwrap_err().contains("1235"));
    assert_eq!(owner("SELECT Host, User, Table_name FROM mysql.tables_priv WHERE User = 'clerk'").unwrap(), "localhost	clerk	items
");
    assert_eq!(run("clerk", "c-123456", Some("shop"), "SELECT count(*) FROM items").unwrap(), "2
", "from this computer it logs in");
    owner("DROP USER 'clerk'@'127.0.0.1'").unwrap();
    // The last owner can't be dropped or demoted; another owner first, then it can.
    assert!(owner("REVOKE ALL PRIVILEGES, GRANT OPTION FROM phai").unwrap_err().contains("no owner"));
    owner("GRANT ALL PRIVILEGES ON *.* TO reader").unwrap();
    assert!(owner("SHOW GRANTS FOR reader").unwrap().contains("CREATE USER ON *.*"));
    owner("REVOKE ALL PRIVILEGES, GRANT OPTION FROM reader").unwrap();
    owner("DROP USER 'reader'@'%'").unwrap();
    assert_eq!(owner("SELECT User FROM mysql.user").unwrap(), "phai\n");
    assert!(owner("DROP USER phai").unwrap_err().contains("no owner"));
    // SHOW STATUS counts what the server does (the Advisor reads these).
    let status = owner("SELECT 1; SELECT 2; SHOW GLOBAL STATUS LIKE 'Com_select'; SHOW GLOBAL STATUS LIKE 'Select_scan'; SHOW VARIABLES LIKE 'version'").unwrap();
    assert!(status.contains("Com_select\t") && status.contains("Select_scan\t") && status.contains("8.0.27-PhaiSQL-"), "{status}");
    common::integrity(&dir.join("shop.phdb"));
    common::integrity(&dir.join("_users.phdb"));
}
