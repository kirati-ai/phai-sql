//! The referee: real SQLite (rusqlite, bundled) writes each file, then every table is read by
//! phai-database and by SQLite, and the rows must be the same, value for value and bit for bit.

use phai_database::{Database, Error, MemoryStorage, Value};
use rusqlite::types::ValueRef;
use rusqlite::{params, Connection, OpenFlags};
use std::path::{Path, PathBuf};

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join("phai-database-tests");
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join(format!("{}-{name}.db", std::process::id()));
    for ext in ["", "-wal", "-shm", "-journal"] {
        let _ = std::fs::remove_file(format!("{}{ext}", p.display()));
    }
    p
}

fn ours(v: &Value) -> String {
    match v {
        Value::Null => "N".into(),
        Value::Integer(i) => format!("I:{i}"),
        Value::Real(r) => format!("R:{:016x}", r.to_bits()),
        Value::Text(s) => format!("T:{s}"),
        Value::Blob(b) => format!("B:{}", b.iter().map(|x| format!("{x:02x}")).collect::<String>()),
    }
}

fn theirs(v: ValueRef) -> String {
    match v {
        ValueRef::Null => "N".into(),
        ValueRef::Integer(i) => format!("I:{i}"),
        ValueRef::Real(r) => format!("R:{:016x}", r.to_bits()),
        ValueRef::Text(t) => format!("T:{}", String::from_utf8_lossy(t)),
        ValueRef::Blob(b) => format!("B:{}", b.iter().map(|x| format!("{x:02x}")).collect::<String>()),
    }
}

fn quote(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

fn query(c: &Connection, sql: &str) -> Vec<Vec<String>> {
    let mut st = c.prepare(sql).unwrap_or_else(|e| panic!("{sql}: {e}"));
    let n = st.column_count();
    st.query_map([], |r| Ok((0..n).map(|i| theirs(r.get_ref(i).unwrap())).collect())).unwrap().map(|r| r.unwrap()).collect()
}

fn assert_same(what: &str, expected: &[Vec<String>], got: &[Vec<String>]) {
    for (i, (e, g)) in expected.iter().zip(got).enumerate() {
        let short = |v: &Vec<String>| v.iter().map(|s| if s.len() > 60 { format!("{}…({} chars)", &s[..s.char_indices().nth(40).map_or(s.len(), |(k, _)| k)], s.len()) } else { s.clone() }).collect::<Vec<_>>();
        assert_eq!(short(e), short(g), "{what}: row {i} differs");
        assert_eq!(e, g, "{what}: row {i} differs");
    }
    assert_eq!(expected.len(), got.len(), "{what}: SQLite has {} rows, phai-database {}", expected.len(), got.len());
}

/// Reads every table and index both ways and compares. Returns how many tables were compared.
fn compare(path: &Path) -> usize {
    let db = Database::open(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let c = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    // The same tables, indexes and views as SQLite lists.
    let listed = query(&c, "SELECT type, name FROM sqlite_schema WHERE type IN ('table', 'index', 'view') ORDER BY rowid");
    let mut mine: Vec<Vec<String>> = Vec::new();
    for t in db.tables() {
        mine.push(vec!["T:table".into(), format!("T:{}", t.name)]);
    }
    for i in db.indexes() {
        mine.push(vec!["T:index".into(), format!("T:{}", i.name)]);
    }
    for v in db.views() {
        mine.push(vec!["T:view".into(), format!("T:{}", v.name)]);
    }
    let mut sorted_listed = listed.clone();
    sorted_listed.sort();
    mine.sort();
    assert_eq!(sorted_listed, mine, "the schema's entries");

    let mut compared = 0;
    for t in db.tables() {
        if t.unsupported.is_some() {
            continue;
        }
        let sql = if t.without_rowid {
            // In primary key order, from SQLite's own account of the key (a covering index could
            // otherwise give another order).
            let mut pk: Vec<(i64, String)> = query(&c, &format!("PRAGMA table_info({})", quote(&t.name)))
                .into_iter()
                .filter_map(|r| Some((r[5].strip_prefix("I:")?.parse().ok().filter(|&k: &i64| k > 0)?, quote(r[1].strip_prefix("T:")?))))
                .collect();
            pk.sort();
            let order = pk.into_iter().map(|(_, name)| name).collect::<Vec<_>>().join(", ");
            format!("SELECT * FROM {} ORDER BY {order}", quote(&t.name))
        } else {
            format!("SELECT rowid, * FROM {} ORDER BY rowid", quote(&t.name))
        };
        let expected = query(&c, &sql);
        let got: Vec<Vec<String>> = db
            .rows(&t.name)
            .unwrap()
            .map(|r| {
                let r = r.unwrap_or_else(|e| panic!("{}: {e}", t.name));
                r.rowid.map(|id| format!("I:{id}")).into_iter().chain(r.values.iter().map(ours)).collect()
            })
            .collect();
        assert_same(&t.name, &expected, &got);
        compared += 1;
    }
    for i in db.indexes() {
        let Some(t) = db.table(&i.table) else { continue };
        if t.unsupported.is_some() || i.root == 0 {
            continue;
        }
        let got: Vec<Vec<String>> = db.index_entries(&i.name).unwrap().map(|e| e.unwrap().iter().map(ours).collect()).collect();
        let partial = i.sql.as_deref().is_some_and(|s| s.to_ascii_uppercase().contains(" WHERE "));
        if !partial {
            let rows: i64 = c.query_row(&format!("SELECT count(*) FROM {}", quote(&t.name)), [], |r| r.get(0)).unwrap();
            assert_eq!(got.len() as i64, rows, "index {}: one entry per row", i.name);
        }
        if t.without_rowid || partial {
            continue;
        }
        // The entries in order, compared with SQLite reading through the same index.
        let cols: Vec<Option<String>> = query(&c, &format!("PRAGMA index_info({})", quote(&i.name))).into_iter().map(|r| r[2].strip_prefix("T:").map(str::to_string)).collect();
        if cols.iter().any(Option::is_none) {
            continue; // an index on an expression
        }
        let list = cols.iter().map(|c| quote(c.as_ref().unwrap())).collect::<Vec<_>>().join(", ");
        let sql = format!("SELECT {list}, rowid FROM {} INDEXED BY {} ORDER BY {list}, rowid", quote(&t.name), quote(&i.name));
        assert_same(&format!("index {}", i.name), &query(&c, &sql), &got);
    }
    compared
}

fn thai(len: usize, seed: usize) -> String {
    const WORDS: &[&str] = &["สวัสดี", "ชาวโลก", "อันดา", "น้ำ", "ข้าว", "โรงเรียน", "ร้านค้า", "Phai", "123", " "];
    let mut s = String::new();
    let mut k = seed;
    while s.chars().count() < len {
        s.push_str(WORDS[k % WORDS.len()]);
        k = k.wrapping_mul(31).wrapping_add(7);
    }
    s.chars().take(len).collect()
}

#[test]
fn every_kind_of_value() {
    let p = temp("values");
    let c = Connection::open(&p).unwrap();
    c.execute_batch("CREATE TABLE v(a, b INTEGER, c REAL, d TEXT, e BLOB)").unwrap();
    let ints = [0i64, 1, -1, 2, 127, 128, -128, -129, 32767, 32768, -32769, 8388607, 8388608, 2147483647, 2147483648, -2147483649, 140737488355327, 140737488355328, i64::MAX, i64::MIN];
    for i in ints {
        c.execute("INSERT INTO v VALUES (?1, ?1, ?1, ?1, ?1)", params![i]).unwrap();
    }
    for r in [0.0f64, -0.0, 1.5, -2.25, 1e300, -1e-300, f64::MIN_POSITIVE, 2.0, 3.0e15] {
        c.execute("INSERT INTO v VALUES (?1, ?1, ?1, ?1, ?1)", params![r]).unwrap();
    }
    for s in ["", "อันดา", "ไม่มี", "a'b\"c", "line\nbreak", "😀 emoji", "0812345678", "12.50"] {
        c.execute("INSERT INTO v VALUES (?1, ?1, ?1, ?1, ?1)", params![s]).unwrap();
    }
    c.execute("INSERT INTO v VALUES (NULL, NULL, NULL, NULL, NULL)", []).unwrap();
    c.execute("INSERT INTO v VALUES (?1, ?1, ?1, ?1, ?1)", params![Vec::<u8>::new()]).unwrap();
    c.execute("INSERT INTO v VALUES (?1, ?1, ?1, ?1, ?1)", params![vec![0u8, 1, 2, 255]]).unwrap();
    drop(c);
    assert_eq!(compare(&p), 1);
}

#[test]
fn big_tables_at_every_page_size() {
    for page_size in [512usize, 1024, 4096, 8192, 65536] {
        let p = temp(&format!("big-{page_size}"));
        let c = Connection::open(&p).unwrap();
        c.execute_batch(&format!(
            "PRAGMA page_size = {page_size};
             CREATE TABLE items(id INTEGER PRIMARY KEY, name TEXT, price REAL, qty INTEGER, photo BLOB, note);
             CREATE INDEX items_name ON items(name);
             CREATE INDEX items_qty ON items(qty, name);"
        ))
        .unwrap();
        c.execute_batch("BEGIN").unwrap();
        for i in 0..3000usize {
            // Mostly short, every 50th longer than three pages: overflow chains, in the table and in
            // the index's interior pages.
            let len = if i % 50 == 0 { (i % 3 + 1) * page_size } else { i % 300 };
            let photo: Vec<u8> = (0..(if i % 70 == 0 { page_size * 2 } else { i % 40 })).map(|k| (k * 7 + i) as u8).collect();
            c.execute(
                "INSERT INTO items(name, price, qty, photo, note) VALUES (?1, ?2, ?3, ?4, ?5)",
                params![thai(len, i), i as f64 * 1.25, (i * 37 % 1000) as i64 - 500, photo, if i % 3 == 0 { None } else { Some(i as i64) }],
            )
            .unwrap();
        }
        c.execute_batch("COMMIT; DELETE FROM items WHERE id % 7 = 0; UPDATE items SET name = name || 'แก้' WHERE id % 11 = 0;").unwrap();
        drop(c);
        assert_eq!(compare(&p), 1, "page size {page_size}");
    }
}

#[test]
fn rowid_alias_and_added_columns() {
    let p = temp("alter");
    let c = Connection::open(&p).unwrap();
    c.execute_batch(
        "CREATE TABLE a(id INTEGER PRIMARY KEY, name TEXT);
         INSERT INTO a(name) VALUES ('หนึ่ง'), ('สอง');
         INSERT INTO a(id, name) VALUES (-5, 'ติดลบ'), (9007199254740993, 'ใหญ่');
         ALTER TABLE a ADD COLUMN score REAL DEFAULT 1.5;
         ALTER TABLE a ADD COLUMN note TEXT DEFAULT 'ไม่มี';
         ALTER TABLE a ADD COLUMN n INTEGER DEFAULT -3;
         ALTER TABLE a ADD COLUMN z DEFAULT NULL;
         ALTER TABLE a ADD COLUMN w REAL DEFAULT 2;
         ALTER TABLE a ADD COLUMN b BLOB DEFAULT x'00ff';
         INSERT INTO a(name, score, note, n, z, w) VALUES ('สาม', 9.5, 'มี', 7, 'z', 4);
         CREATE TABLE r(x REAL, y DOUBLE, z FLOAT, d DECIMAL(10,2), i INT);
         INSERT INTO r VALUES (2.0, 3, -0.0, 4.0, 5.0), (2.5, '7', '8.5', '9', '10.0');",
    )
    .unwrap();
    drop(c);
    assert_eq!(compare(&p), 2);
}

#[test]
fn without_rowid_tables() {
    let p = temp("without-rowid");
    let c = Connection::open(&p).unwrap();
    c.execute_batch(
        "CREATE TABLE w(b TEXT, a INTEGER, c REAL, PRIMARY KEY(a, b)) WITHOUT ROWID;
         CREATE TABLE k(code TEXT PRIMARY KEY, label TEXT, n INTEGER) WITHOUT ROWID;
         CREATE INDEX w_c ON w(c);",
    )
    .unwrap();
    for i in 0..2000i64 {
        c.execute("INSERT INTO w VALUES (?1, ?2, ?3)", params![thai((i % 90) as usize, i as usize), i % 37, i as f64 / 3.0]).unwrap_or_default();
        c.execute("INSERT OR IGNORE INTO k VALUES (?1, ?2, ?3)", params![format!("รหัส{i:05}"), thai((i % 500) as usize, i as usize), i]).unwrap();
    }
    drop(c);
    assert_eq!(compare(&p), 2);
}

#[test]
fn utf16_databases() {
    for enc in ["UTF-16le", "UTF-16be"] {
        let p = temp(enc);
        let c = Connection::open(&p).unwrap();
        c.execute_batch(&format!("PRAGMA encoding = '{enc}'; CREATE TABLE \"ลูกค้า\"(\"ชื่อ\" TEXT, n INTEGER); CREATE INDEX i ON \"ลูกค้า\"(\"ชื่อ\");")).unwrap();
        for i in 0..500usize {
            c.execute("INSERT INTO \"ลูกค้า\" VALUES (?1, ?2)", params![thai(i % 120, i), i as i64]).unwrap();
        }
        drop(c);
        assert_eq!(compare(&p), 1, "{enc}");
    }
}

#[test]
fn vacuum_modes_and_free_pages() {
    for mode in ["FULL", "INCREMENTAL", "NONE"] {
        let p = temp(&format!("vacuum-{mode}"));
        let c = Connection::open(&p).unwrap();
        c.execute_batch(&format!("PRAGMA page_size = 1024; PRAGMA auto_vacuum = {mode}; CREATE TABLE t(a, b); CREATE TABLE u(x);")).unwrap();
        c.execute_batch("BEGIN").unwrap();
        for i in 0..2000usize {
            c.execute("INSERT INTO t VALUES (?1, ?2)", params![i as i64, thai(i % 700, i)]).unwrap();
            c.execute("INSERT INTO u VALUES (?1)", params![thai(i % 50, i)]).unwrap();
        }
        c.execute_batch("COMMIT; DELETE FROM t WHERE a % 3 = 0; DROP TABLE u; PRAGMA incremental_vacuum(5);").unwrap();
        drop(c);
        assert_eq!(compare(&p), 1, "auto_vacuum {mode}");
    }
}

#[test]
fn names_quotes_comments_and_views() {
    let p = temp("names");
    let c = Connection::open(&p).unwrap();
    c.execute_batch(
        "CREATE TABLE \"ลูกค้า ทั้งหมด\" ( -- the customers
            [รหัส] INTEGER PRIMARY KEY,
            `ชื่อ` VARCHAR(50) NOT NULL DEFAULT 'ไม่มีชื่อ' COLLATE NOCASE,
            \"เบอร์\" TEXT UNIQUE, /* a phone */
            ยอด DECIMAL(10, 2) CHECK (ยอด >= 0),
            CONSTRAINT pk_check CHECK (length(\"เบอร์\") <= 10)
         );
         INSERT INTO \"ลูกค้า ทั้งหมด\"(`ชื่อ`, \"เบอร์\", ยอด) VALUES ('อันดา', '0812345678', 120.5), ('สมชาย', NULL, 0);
         CREATE VIEW v AS SELECT * FROM \"ลูกค้า ทั้งหมด\";
         CREATE TABLE empty(a, b, c);
         CREATE TABLE wide(c0, c1, c2, c3, c4, c5, c6, c7, c8, c9, c10, c11, c12, c13, c14, c15, c16, c17, c18, c19);
         INSERT INTO wide VALUES (0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19);
         CREATE TABLE seq(id INTEGER PRIMARY KEY AUTOINCREMENT, v);
         INSERT INTO seq(v) VALUES (1), (2);
         CREATE TRIGGER tr AFTER INSERT ON seq BEGIN SELECT 1; END;",
    )
    .unwrap();
    drop(c);
    // ลูกค้า ทั้งหมด, empty, wide, seq and sqlite_sequence.
    assert_eq!(compare(&p), 5);
}

#[test]
fn stored_and_virtual_generated_columns() {
    let p = temp("generated");
    let c = Connection::open(&p).unwrap();
    c.execute_batch(
        "CREATE TABLE s(a INTEGER, b TEXT, c INTEGER AS (a * 2) STORED, d);
         INSERT INTO s(a, b, d) VALUES (1, 'x', 'y'), (5, 'ห้า', NULL);
         CREATE TABLE v(a INTEGER, b INTEGER AS (a + 1), c);
         INSERT INTO v(a, c) VALUES (1, 'z');",
    )
    .unwrap();
    drop(c);
    assert_eq!(compare(&p), 1);
    let db = Database::open(&p).unwrap();
    assert!(matches!(db.rows("v"), Err(Error::Unsupported(_))));
}

#[test]
fn a_big_blob_on_a_long_overflow_chain() {
    let p = temp("blob");
    let c = Connection::open(&p).unwrap();
    c.execute_batch("PRAGMA page_size = 512; CREATE TABLE f(name TEXT, data BLOB)").unwrap();
    let data: Vec<u8> = (0..1_500_000u32).map(|k| (k.wrapping_mul(2654435761) >> 24) as u8).collect();
    c.execute("INSERT INTO f VALUES ('ภาพ.png', ?1)", params![data]).unwrap();
    drop(c);
    assert_eq!(compare(&p), 1);
}

#[test]
fn wal_files_are_read_with_their_pending_changes() {
    let p = temp("wal");
    let c = Connection::open(&p).unwrap();
    c.execute_batch("PRAGMA journal_mode = WAL; PRAGMA wal_autocheckpoint = 0; CREATE TABLE t(x); INSERT INTO t VALUES ('ยังอยู่ใน wal');").unwrap();
    // The connection is open, so the changes are still in the -wal file.
    let db = Database::open(&p).unwrap();
    assert!(db.header().wal());
    assert_eq!(db.query("SELECT x FROM t", &[]).unwrap().rows, vec![vec![Value::Text("ยังอยู่ใน wal".into())]]);
    assert_eq!(compare(&p), 1);
    // More frames, a new table, then a checkpoint that copies them into the file: each is seen.
    c.execute_batch("INSERT INTO t SELECT x || '!' FROM t; CREATE TABLE u(y); INSERT INTO u VALUES (1);").unwrap();
    assert_eq!(db.query("SELECT count(*) FROM t", &[]).unwrap().rows[0][0], Value::Integer(2));
    assert!(db.table("u").is_some());
    c.execute_batch("PRAGMA wal_checkpoint(TRUNCATE); INSERT INTO u VALUES (2);").unwrap();
    assert_eq!(db.query("SELECT sum(y) FROM u", &[]).unwrap().rows[0][0], Value::Integer(3));
    assert_eq!(compare(&p), 2);
    assert!(db.execute("INSERT INTO u VALUES (3)", &[]).is_err(), "WAL mode isn't written yet");

    // A copy of the file and its -wal with no -shm (nobody has built the wal-index): phai-database
    // finds the committed frames by their checksums.
    let q = temp("wal-copy");
    c.execute_batch("INSERT INTO u VALUES (4)").unwrap();
    std::fs::copy(&p, &q).unwrap();
    std::fs::copy(format!("{}-wal", p.display()), format!("{}-wal", q.display())).unwrap();
    let copy = Database::open(&q).unwrap();
    assert_eq!(copy.query("SELECT sum(y) FROM u", &[]).unwrap().rows[0][0], Value::Integer(7));
    drop(copy);
    assert_eq!(compare(&q), 2);
    drop(db);
    drop(c);
}

#[test]
fn a_file_switched_to_wal_while_open() {
    let p = temp("to-wal");
    let c = Connection::open(&p).unwrap();
    c.execute_batch("CREATE TABLE t(x); INSERT INTO t VALUES (1);").unwrap();
    let db = Database::open(&p).unwrap();
    assert_eq!(db.query("SELECT sum(x) FROM t", &[]).unwrap().rows[0][0], Value::Integer(1));
    c.execute_batch("PRAGMA journal_mode = WAL; PRAGMA wal_autocheckpoint = 0; INSERT INTO t VALUES (2);").unwrap();
    assert_eq!(db.query("SELECT sum(x) FROM t", &[]).unwrap().rows[0][0], Value::Integer(3));
    assert!(db.header().wal());
}

#[test]
fn virtual_tables_are_listed_but_not_read() {
    let p = temp("fts");
    let c = Connection::open(&p).unwrap();
    if c.execute_batch("CREATE VIRTUAL TABLE docs USING fts5(title, body); INSERT INTO docs VALUES ('ชื่อ', 'เนื้อหา');").is_err() {
        eprintln!("this SQLite has no FTS5; skipped");
        return;
    }
    drop(c);
    let db = Database::open(&p).unwrap();
    let docs = db.table("docs").unwrap();
    assert_eq!(docs.virtual_module.as_deref(), Some("fts5"));
    assert!(matches!(db.rows("docs"), Err(Error::Unsupported(_))));
    // Its shadow tables are ordinary tables and read normally.
    assert!(compare(&p) >= 2);
}

#[test]
fn the_phai_mark_and_the_header() {
    let p = temp("phai");
    let c = Connection::open(&p).unwrap();
    c.execute_batch("PRAGMA application_id = 1346912585; PRAGMA user_version = 7; CREATE TABLE t(x);").unwrap();
    drop(c);
    let db = Database::open(&p).unwrap();
    assert!(db.header().is_phai());
    assert_eq!(db.header().user_version, 7);
    assert_eq!(phai_database::PHAI_APPLICATION_ID, 1346912585);
}

#[test]
fn not_a_database() {
    assert!(matches!(Database::from_storage(Box::new(MemoryStorage::new(vec![])), 100), Err(Error::NotADatabase(_))));
    assert!(matches!(Database::from_storage(Box::new(MemoryStorage::new(b"hello, this is not SQLite at all".repeat(10))), 100), Err(Error::NotADatabase(_))));
}

/// A small fuzz: thousands of damaged copies of a real file must give errors or rows, never a
/// panic, a hang or a runaway allocation.
#[test]
fn damaged_files_never_panic() {
    let p = temp("fuzz");
    let c = Connection::open(&p).unwrap();
    c.execute_batch("PRAGMA page_size = 512; CREATE TABLE t(id INTEGER PRIMARY KEY, a TEXT, b BLOB); CREATE INDEX ta ON t(a);").unwrap();
    for i in 0..300usize {
        c.execute("INSERT INTO t(a, b) VALUES (?1, ?2)", params![thai(i % 400, i), vec![i as u8; i % 900]]).unwrap();
    }
    drop(c);
    let good = std::fs::read(&p).unwrap();
    let mut seed: u64 = 0x9e37_79b9_7f4a_7c15;
    let mut rand = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    for _ in 0..3000 {
        let mut bytes = good.clone();
        for _ in 0..(rand() % 8 + 1) {
            let at = (rand() % bytes.len() as u64) as usize;
            bytes[at] = rand() as u8;
        }
        let Ok(db) = Database::from_storage(Box::new(MemoryStorage::new(bytes)), 64) else { continue };
        for t in db.tables().iter().map(|t| t.name.clone()).collect::<Vec<_>>() {
            if let Ok(rows) = db.rows(&t) {
                for r in rows.take(10_000) {
                    if r.is_err() {
                        break;
                    }
                }
            }
        }
        for i in db.indexes().iter().map(|i| i.name.clone()).collect::<Vec<_>>() {
            if let Ok(entries) = db.index_entries(&i) {
                for e in entries.take(10_000) {
                    if e.is_err() {
                        break;
                    }
                }
            }
        }
    }
}

/// phai-database opens a WAL file first (no wal-index yet), then SQLite builds the index over an
/// empty WAL and writes: both orders of arriving work.
#[test]
fn wal_index_built_after_phai_database_opened() {
    let p = temp("wal-late");
    {
        let c = Connection::open(&p).unwrap();
        c.execute_batch("PRAGMA journal_mode = WAL; CREATE TABLE t(x); INSERT INTO t VALUES (1);").unwrap();
    }
    let db = Database::open(&p).unwrap();
    assert_eq!(db.query("SELECT sum(x) FROM t", &[]).unwrap().rows[0][0], Value::Integer(1));
    let c = Connection::open(&p).unwrap();
    c.execute_batch("PRAGMA wal_autocheckpoint = 0").unwrap();
    let n: i64 = c.query_row("SELECT count(*) FROM t", [], |r| r.get(0)).unwrap();
    assert_eq!(n, 1);
    assert_eq!(db.query("SELECT sum(x) FROM t", &[]).unwrap().rows[0][0], Value::Integer(1));
    c.execute_batch("INSERT INTO t VALUES (2)").unwrap();
    assert_eq!(db.query("SELECT sum(x) FROM t", &[]).unwrap().rows[0][0], Value::Integer(3));
}
