//! Stage 3's referee: the same statements run by phai-sql on one file and by real SQLite on
//! another must leave the same rows, and every file phai-sql writes must pass SQLite's own
//! `PRAGMA integrity_check`.

use phai_sql::{Database, Value};
use rusqlite::types::ValueRef;
use rusqlite::{Connection, OpenFlags};
use std::path::{Path, PathBuf};

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join("phai-sql-tests");
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join(format!("{}-w-{name}.db", std::process::id()));
    for ext in ["", "-wal", "-shm", "-journal"] {
        let _ = std::fs::remove_file(format!("{}{ext}", p.display()));
    }
    p
}

fn key(v: ValueRef) -> String {
    match v {
        ValueRef::Null => "N".into(),
        ValueRef::Integer(i) => format!("I:{i}"),
        ValueRef::Real(r) => format!("R:{r:?}"),
        ValueRef::Text(t) => format!("T:{}", String::from_utf8_lossy(t)),
        ValueRef::Blob(b) => format!("B:{}", b.len()),
    }
}

/// SQLite's integrity check of a file must say "ok".
fn integrity(path: &Path) {
    // Read-write, so that SQLite plays back a hot journal it finds.
    let c = Connection::open(path).unwrap();
    let mut st = c.prepare("PRAGMA integrity_check").unwrap();
    let lines: Vec<String> = st.query_map([], |r| r.get(0)).unwrap().map(|r| r.unwrap()).collect();
    assert_eq!(lines, ["ok"], "integrity_check of {}", path.display());
}

/// Every table's rows (by rowid) and every index's entry count, read by SQLite.
fn contents(path: &Path) -> Vec<String> {
    let c = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let mut out = Vec::new();
    let tables: Vec<(String, String)> = c.prepare("SELECT type, name FROM sqlite_schema WHERE type IN ('table', 'index', 'view') ORDER BY type, name").unwrap().query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().map(|r| r.unwrap()).collect();
    for (kind, name) in tables {
        out.push(format!("{kind} {name}"));
        if kind != "table" {
            continue;
        }
        let q = format!("SELECT rowid, * FROM \"{name}\" ORDER BY rowid");
        let mut st = c.prepare(&q).unwrap();
        let n = st.column_count();
        for row in st.query_map([], |r| Ok((0..n).map(|i| key(r.get_ref(i).unwrap())).collect::<Vec<_>>().join("|"))).unwrap() {
            out.push(row.unwrap());
        }
    }
    out
}

/// Runs each statement on a SQLite file and a phai-sql file; both must agree on success or
/// failure, and in the end on every row.
fn mirror(name: &str, page_size: u32, statements: &[&str]) -> (PathBuf, PathBuf) {
    let ours = temp(&format!("{name}-ours"));
    let theirs = temp(&format!("{name}-theirs"));
    let c = Connection::open(&theirs).unwrap();
    c.execute_batch(&format!("PRAGMA page_size = {page_size}; PRAGMA journal_mode = DELETE;")).unwrap();
    // Our file starts as SQLite's empty file, so both have the same page size.
    c.execute_batch("CREATE TABLE _seed(x); DROP TABLE _seed;").unwrap();
    drop(c);
    std::fs::copy(&theirs, &ours).unwrap();
    let c = Connection::open(&theirs).unwrap();
    let db = Database::open_writable(&ours).unwrap();
    for s in statements {
        let a = c.execute_batch(s);
        let b = db.execute(s, &[]);
        assert_eq!(a.is_ok(), b.is_ok(), "{s}\n  SQLite: {a:?}\n  phai-sql: {b:?}");
    }
    drop(db);
    drop(c);
    integrity(&ours);
    let (a, b) = (contents(&theirs), contents(&ours));
    for (i, (x, y)) in a.iter().zip(&b).enumerate() {
        assert_eq!(x, y, "{name}: line {i} differs");
    }
    assert_eq!(a.len(), b.len(), "{name}: different number of lines");
    (ours, theirs)
}

fn thai(n: usize, seed: usize) -> String {
    const W: &[&str] = &["สวัสดี", "อันดา", "ร้านค้า", "Phai", "โรงเรียน", "น้ำ", " "];
    let mut s = String::new();
    let mut k = seed;
    while s.chars().count() < n {
        s.push_str(W[k % W.len()]);
        k = k.wrapping_mul(31).wrapping_add(7);
    }
    s.chars().take(n).collect()
}

#[test]
fn a_new_phdb_file() {
    let p = temp("new");
    let db = Database::create(&p).unwrap();
    db.execute("CREATE TABLE customers(id INTEGER PRIMARY KEY, name TEXT NOT NULL, phone TEXT UNIQUE, balance REAL DEFAULT 0)", &[]).unwrap();
    db.execute("INSERT INTO customers(name, phone) VALUES ('อันดา', '0812345678'), ('สมชาย', NULL)", &[]).unwrap();
    db.execute("INSERT INTO customers(name, phone, balance) VALUES (?, ?, ?)", &[Value::Text("ร้านค้า".into()), Value::Text("021234567".into()), Value::Real(12.5)]).unwrap();
    let r = db.query("SELECT id, name, phone, balance FROM customers ORDER BY id", &[]).unwrap();
    assert_eq!(r.rows.len(), 3);
    assert_eq!(r.rows[0][1], Value::Text("อันดา".into()));
    assert_eq!(r.rows[1][3], Value::Real(0.0));
    drop(db);
    integrity(&p);
    let c = Connection::open(&p).unwrap();
    let app: i64 = c.query_row("PRAGMA application_id", [], |r| r.get(0)).unwrap();
    assert_eq!(app, 0x5048_4149, "marked as Phai's");
    let n: i64 = c.query_row("SELECT count(*) FROM customers WHERE phone IS NOT NULL", [], |r| r.get(0)).unwrap();
    assert_eq!(n, 2);
}

#[test]
fn tables_rows_and_indexes_like_sqlite() {
    let mut s: Vec<String> = vec![
        "CREATE TABLE items(id INTEGER PRIMARY KEY, name TEXT, price REAL, qty INTEGER, note, photo BLOB)".into(),
        "CREATE INDEX items_name ON items(name)".into(),
        "CREATE INDEX items_qty ON items(qty DESC, name)".into(),
        "CREATE TABLE tags(item INTEGER, tag TEXT COLLATE NOCASE, UNIQUE(item, tag))".into(),
    ];
    for i in 0..400usize {
        let len = if i % 37 == 0 { 3000 } else { i % 120 };
        s.push(format!("INSERT INTO items(name, price, qty, note, photo) VALUES ('{}', {}, {}, {}, randomblob(0))", thai(len, i), i as f64 * 1.5, (i * 7) % 50, if i % 3 == 0 { "NULL".to_string() } else { format!("'{}'", i % 17) }));
        s.push(format!("INSERT OR IGNORE INTO tags VALUES ({}, '{}')", i % 50, ["New", "new", "Sale", "ลดราคา"][i % 4]));
    }
    s.push("UPDATE items SET price = price * 2, name = name || '!' WHERE id % 5 = 0".into());
    s.push("UPDATE items SET qty = NULL WHERE qty > 40".into());
    s.push("DELETE FROM items WHERE id % 7 = 0".into());
    s.push("DELETE FROM tags WHERE tag = 'sale'".into());
    s.push("INSERT INTO items(id, name) VALUES (1000000, 'far away')".into());
    s.push("UPDATE items SET id = 2000000 WHERE id = 3".into());
    let refs: Vec<&str> = s.iter().map(String::as_str).collect();
    mirror("items", 1024, &refs);
}

#[test]
fn constraints_and_conflicts_like_sqlite() {
    mirror(
        "constraints",
        4096,
        &[
            "CREATE TABLE u(id INTEGER PRIMARY KEY AUTOINCREMENT, email TEXT NOT NULL UNIQUE, age INTEGER CHECK (age >= 0), code TEXT DEFAULT 'none', made TEXT DEFAULT (upper('x')))",
            "INSERT INTO u(email, age) VALUES ('a@x', 20), ('b@x', 30)",
            "INSERT INTO u(email, age) VALUES ('a@x', 40)",
            "INSERT OR IGNORE INTO u(email, age) VALUES ('a@x', 40)",
            "INSERT OR REPLACE INTO u(email, age) VALUES ('a@x', 41)",
            "INSERT INTO u(email, age) VALUES (NULL, 1)",
            "INSERT INTO u(email, age) VALUES ('c@x', -1)",
            "INSERT INTO u(email) VALUES ('d@x')",
            "UPDATE u SET email = 'b@x' WHERE email = 'd@x'",
            "UPDATE OR IGNORE u SET email = 'b@x' WHERE email = 'd@x'",
            "UPDATE OR REPLACE u SET email = 'b@x' WHERE email = 'd@x'",
            "DELETE FROM u WHERE id = (SELECT max(id) FROM u)",
            "INSERT INTO u(email, age) VALUES ('e@x', 5)",
            "INSERT INTO u(id, email) VALUES (2, 'dup id')",
            "INSERT INTO u(id, email) VALUES ('abc', 'bad id')",
            "INSERT INTO u(id, email) VALUES ('100', 'text id')",
            "CREATE TABLE t2(a, b NOT NULL DEFAULT 7)",
            "INSERT INTO t2 DEFAULT VALUES",
            "INSERT INTO t2(a) SELECT email FROM u",
            "INSERT INTO t2 VALUES (1)",
            "ALTER TABLE t2 ADD COLUMN c TEXT DEFAULT 'เพิ่ม'",
            "INSERT INTO t2(a, c) VALUES ('x', 'y')",
            "ALTER TABLE t2 ADD COLUMN d NOT NULL",
            "CREATE VIEW v AS SELECT email FROM u",
            "CREATE UNIQUE INDEX t2_a ON t2(a)",
            "DROP VIEW v",
            "DROP INDEX t2_a",
            "DROP TABLE t2",
            "CREATE TABLE IF NOT EXISTS u(x)",
            "CREATE TABLE u(x)",
            "DROP TABLE IF EXISTS no_such_table",
        ],
    );
}

#[test]
fn transactions() {
    mirror(
        "txn",
        4096,
        &[
            "CREATE TABLE t(a INTEGER PRIMARY KEY, b)",
            "BEGIN",
            "INSERT INTO t(b) VALUES ('one'), ('two')",
            "ROLLBACK",
            "BEGIN",
            "INSERT INTO t(b) VALUES ('three')",
            "INSERT INTO t(a, b) VALUES (1, 'clash')",
            "INSERT INTO t(b) VALUES ('four')",
            "COMMIT",
            "COMMIT",
            "BEGIN; INSERT INTO t(b) VALUES ('five'); COMMIT;",
        ],
    );
}

/// Random inserts, updates and deletes on small pages, so pages split and merge all the time;
/// compared with SQLite and checked with integrity_check.
#[test]
fn random_changes_on_small_pages() {
    let mut seed: u64 = 0x1234_5678_9abc_def1;
    let mut rnd = |n: u64| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed % n
    };
    let mut s: Vec<String> = vec!["CREATE TABLE r(id INTEGER PRIMARY KEY, k TEXT, v BLOB, n INTEGER)".into(), "CREATE INDEX r_k ON r(k)".into(), "CREATE INDEX r_n ON r(n, k)".into()];
    for _ in 0..1500 {
        let id = rnd(600) + 1;
        let len = if rnd(10) == 0 { 400 + rnd(1200) } else { rnd(60) };
        let text = thai(len as usize, rnd(1000) as usize);
        s.push(match rnd(5) {
            0 | 1 => format!("INSERT OR REPLACE INTO r VALUES ({id}, '{text}', zeroblob({}), {})", rnd(900), rnd(30)),
            2 => format!("UPDATE r SET k = '{text}', n = n + 1 WHERE id = {id}"),
            3 => format!("DELETE FROM r WHERE id = {id}"),
            _ => format!("DELETE FROM r WHERE n = {}", rnd(30)),
        });
    }
    s.push("DELETE FROM r WHERE id % 2 = 0".into());
    let refs: Vec<&str> = s.iter().map(String::as_str).collect();
    mirror("random", 512, &refs);
}

/// Writing into a file SQLite made, with its own UNIQUE indexes.
#[test]
fn changing_a_file_sqlite_made() {
    let p = temp("sqlite-made");
    let q = temp("sqlite-made-ref");
    let c = Connection::open(&p).unwrap();
    c.execute_batch(
        "PRAGMA journal_mode = DELETE;
         CREATE TABLE people(id INTEGER PRIMARY KEY, name TEXT, email TEXT UNIQUE, city TEXT);
         CREATE INDEX people_city ON people(city);",
    )
    .unwrap();
    for i in 0..300 {
        c.execute("INSERT INTO people(name, email, city) VALUES (?1, ?2, ?3)", rusqlite::params![thai(i % 40, i), format!("p{i}@x"), ["กรุงเทพ", "เชียงใหม่", "Bangkok"][i % 3]]).unwrap();
    }
    drop(c);
    std::fs::copy(&p, &q).unwrap();
    let changes = [
        "UPDATE people SET city = 'ขอนแก่น' WHERE id % 4 = 0",
        "DELETE FROM people WHERE city = 'Bangkok'",
        "INSERT INTO people(name, email, city) VALUES ('ใหม่', 'new@x', 'ภูเก็ต')",
        "INSERT INTO people(name, email) VALUES ('dup', 'p1@x')",
        "CREATE INDEX people_name ON people(name)",
    ];
    let db = Database::open_writable(&p).unwrap();
    let c = Connection::open(&q).unwrap();
    for s in changes {
        assert_eq!(db.execute(s, &[]).is_ok(), c.execute_batch(s).is_ok(), "{s}");
    }
    drop(db);
    drop(c);
    integrity(&p);
    assert_eq!(contents(&p), contents(&q));
}

/// The crash test: a transaction is cut off at every write it makes, in turn (the write itself
/// torn in half). After each cut the file, opened again (which plays the journal back), must pass
/// integrity_check and hold exactly the rows from before the transaction, or exactly those from
/// after it.
#[test]
fn power_cut_at_every_write() {
    let base = temp("crash-base");
    {
        let db = Database::create(&base).unwrap();
        db.execute("CREATE TABLE t(id INTEGER PRIMARY KEY, k TEXT, v BLOB); CREATE INDEX t_k ON t(k);", &[]).unwrap();
        for i in 0..200 {
            db.execute("INSERT INTO t(k, v) VALUES (?, zeroblob(?))", &[Value::Text(thai(i % 50, i)), Value::Integer((i * 13 % 700) as i64)]).unwrap();
        }
    }
    let before = contents(&base);
    let txn = "BEGIN;
        INSERT INTO t(k, v) SELECT k || 'x', v FROM t WHERE id % 3 = 0;
        UPDATE t SET k = 'แก้' || k WHERE id % 5 = 0;
        DELETE FROM t WHERE id % 7 = 0;
        COMMIT;";
    // The state after the transaction, made without a cut.
    let full = temp("crash-full");
    std::fs::copy(&base, &full).unwrap();
    Database::open_writable(&full).unwrap().execute(txn, &[]).unwrap();
    let after = contents(&full);
    assert_ne!(before, after);
    let mut cut_at = 0u64;
    let mut cuts = 0;
    loop {
        let p = temp("crash-run");
        std::fs::copy(&base, &p).unwrap();
        let db = Database::open_writable(&p).unwrap();
        phai_sql::testing::crash_after(Some(cut_at));
        let r = db.execute(txn, &[]);
        let crashed = phai_sql::testing::has_crashed();
        phai_sql::testing::crash_after(None);
        drop(db);
        if !crashed {
            r.unwrap();
            assert_eq!(contents(&p), after);
            break;
        }
        assert!(r.is_err());
        cuts += 1;
        // Every other time SQLite does the recovery, else phai-sql.
        if cut_at % 2 == 0 {
            drop(Database::open_writable(&p).unwrap());
        }
        integrity(&p);
        let got = contents(&p);
        assert!(got == before || got == after, "cut at write {cut_at}: the file holds neither the old rows nor the new");
        cut_at += 1;
    }
    assert!(cuts > 5, "the transaction was cut only {cuts} times");
}

/// Whole-number REALs in REAL columns are stored as integers, as SQLite stores them, in the
/// table and in its indexes (one of them UNIQUE), through INSERT, UPDATE and DELETE: SQLite
/// reads every value back as REAL, finds rows through both indexes, and integrity_check is ok.
#[test]
fn whole_reals_stored_as_integers() {
    let p = temp("reals");
    let db = Database::create(&p).unwrap();
    db.execute("CREATE TABLE r(id INTEGER PRIMARY KEY, x REAL, y REAL, s TEXT); CREATE INDEX r_x ON r(x); CREATE UNIQUE INDEX r_y ON r(y);", &[]).unwrap();
    let xs = [2.0, 2.5, -0.0, 0.0, 1e15, 3.0e300, 4_503_599_627_370_496.0, -7.0, 0.1];
    for (i, x) in xs.iter().enumerate() {
        db.execute("INSERT INTO r(x, y, s) VALUES (?, ?, ?)", &[Value::Real(*x), Value::Real(i as f64 * 10.0), Value::Text(format!("แถว{i}"))]).unwrap();
    }
    db.execute("UPDATE r SET x = x + 1, y = y + 0.5 WHERE id % 2 = 0", &[]).unwrap();
    // Odd ids keep their values; even ones: x + 1, y + 0.5 (id 2: 3.5 and 10.5, id 8: -6).
    db.execute("DELETE FROM r WHERE x = 2.0", &[]).unwrap();
    assert!(db.execute("INSERT INTO r(x, y) VALUES (1, 20.0)", &[]).is_err(), "y is UNIQUE: 20.0 (id 3) is there");
    drop(db);
    integrity(&p);
    let c = Connection::open(&p).unwrap();
    let rows: Vec<(f64, String, f64)> = c.prepare("SELECT x, typeof(x), y FROM r ORDER BY id").unwrap().query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).unwrap().map(|r| r.unwrap()).collect();
    assert_eq!(rows.len(), xs.len() - 1);
    assert!(rows.iter().all(|(_, t, _)| t == "real"), "{rows:?}");
    // Through the indexes, with whole numbers and not.
    let by = |q: &str| -> i64 { c.query_row(q, [], |r| r.get(0)).unwrap() };
    assert_eq!(by("SELECT count(*) FROM r INDEXED BY r_x WHERE x = -6.0"), 1);
    assert_eq!(by("SELECT count(*) FROM r INDEXED BY r_x WHERE x = 0"), 1);
    assert_eq!(by("SELECT count(*) FROM r INDEXED BY r_x WHERE x > 1e14"), 3);
    assert_eq!(by("SELECT count(*) FROM r INDEXED BY r_y WHERE y = 20.0"), 1);
    assert_eq!(by("SELECT count(*) FROM r INDEXED BY r_y WHERE y = 10.5"), 1);
    let db = Database::open(&p).unwrap();
    let ours = db.query("SELECT x, y FROM r ORDER BY id", &[]).unwrap().rows;
    for (o, t) in ours.iter().zip(&rows) {
        assert_eq!((&o[0], &o[1]), (&Value::Real(t.0), &Value::Real(t.2)));
    }
}

/// Cells put into freeblocks, into pages defragmented in place, and taken out where they are:
/// rows that grow and shrink at random on small pages, so that pages fill with freeblocks and
/// fragments. Every 50 changes the file must pass integrity_check and hold SQLite's rows.
#[test]
fn rows_growing_and_shrinking_in_place() {
    let p = temp("grow-shrink");
    let q = temp("grow-shrink-sqlite");
    let c = Connection::open(&q).unwrap();
    let schema = "PRAGMA page_size = 512; CREATE TABLE g(id INTEGER PRIMARY KEY, k TEXT, v TEXT); CREATE INDEX g_k ON g(k);";
    c.execute_batch(&format!("PRAGMA journal_mode = DELETE; {schema}")).unwrap();
    drop(c);
    {
        let c = Connection::open(&p).unwrap();
        c.execute_batch(&format!("PRAGMA journal_mode = DELETE; {schema}")).unwrap();
    }
    let db = Database::open_writable(&p).unwrap();
    let c = Connection::open(&q).unwrap();
    let mut seed = 0x2545_f491_4f6c_dd1du64;
    let mut rnd = |n: u64| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed % n
    };
    for step in 0..1500 {
        let id = 1 + rnd(120) as i64;
        let big = rnd(10) == 0;
        let len = rnd(if big { 260 } else { 40 }) as usize;
        let v = "ข".repeat(len);
        let k = format!("k{}", rnd(50));
        let sql = match rnd(10) {
            0..=3 => "INSERT OR REPLACE INTO g(id, k, v) VALUES (?1, ?2, ?3)",
            4..=7 => "UPDATE g SET v = ?3, k = ?2 WHERE id = ?1",
            _ => "DELETE FROM g WHERE id = ?1 OR (?2 = 'never' AND ?3 = '')",
        };
        db.execute(sql, &[Value::Integer(id), Value::Text(k.clone()), Value::Text(v.clone())]).unwrap();
        c.execute(sql, rusqlite::params![id, k, v]).unwrap();
        if step % 50 == 49 {
            integrity(&p);
            assert_eq!(contents(&p), contents(&q), "after change {step}");
        }
    }
}

/// Rows that grow by a character at a time, many on each page: each one's old place is then the
/// page's one freeblock, and the cells before it are moved up over it (insert_in_place's third
/// way). Fragments are made on the way by rows shrinking by a byte or two.
#[test]
fn rows_growing_a_byte_at_a_time() {
    let mut s = vec!["CREATE TABLE items(id INTEGER PRIMARY KEY, name TEXT, price REAL)".to_string(), "CREATE INDEX items_name ON items(name)".to_string()];
    for i in 0..600 {
        s.push(format!("INSERT INTO items(name, price) VALUES ('{}', {})", thai(3 + i % 7, i), i));
    }
    for round in 0..6 {
        s.push(format!("UPDATE items SET price = price * 2, name = name || 'x' WHERE id % 10 = {round}"));
        s.push(format!("UPDATE items SET name = substr(name, 1, length(name) - 1) WHERE id % 7 = {round}"));
        s.push(format!("UPDATE items SET name = name || 'ab' WHERE id % 3 = {}", round % 3));
    }
    let statements: Vec<&str> = s.iter().map(String::as_str).collect();
    mirror("grow-a-byte", 512, &statements);
    mirror("grow-a-byte-4k", 4096, &statements);
}

/// What phai-sql can't keep right it refuses to write, rather than leave wrong without a
/// word: tables with triggers. (Tables with generated columns are written since 2026-11-28:
/// the generated value is worked out, which this checks too.)
#[test]
fn tables_it_cannot_keep_right_are_refused() {
    let p = temp("refused");
    {
        let c = Connection::open(&p).unwrap();
        c.execute_batch(
            "CREATE TABLE a(x, y); CREATE TABLE log(m); CREATE TRIGGER a_ins AFTER INSERT ON a BEGIN INSERT INTO log VALUES ('added'); END;
             CREATE TABLE g(price REAL, qty INTEGER, total REAL GENERATED ALWAYS AS (price * qty) STORED);
             CREATE TABLE ok(x);",
        )
        .unwrap();
    }
    let db = Database::open_writable(&p).unwrap();
    for sql in ["INSERT INTO a VALUES (1, 2)", "UPDATE a SET x = 1", "DELETE FROM a"] {
        assert!(matches!(db.execute(sql, &[]), Err(phai_sql::Error::Unsupported(_))), "{sql} wasn't refused");
    }
    db.execute("INSERT INTO ok VALUES (1)", &[]).unwrap();
    db.execute("INSERT INTO g(price, qty) VALUES (2.5, 4)", &[]).unwrap();
    db.execute("UPDATE g SET qty = 6", &[]).unwrap();
    drop(db);
    integrity(&p);
    let c = Connection::open(&p).unwrap();
    let total: f64 = c.query_row("SELECT total FROM g", [], |r| r.get(0)).unwrap();
    assert_eq!(total, 15.0);
}
