//! Journals SQLite leaves behind, played back by phai-sql as SQLite plays them (review step 2,
//! 2026-11-30): a journal of many parts (SQLite starts a new header after every spill), one that
//! names a super-journal which is gone, and a hot journal whose count is 0. Each journal is made
//! by SQLite itself: the database and its journal are copied while SQLite's transaction is still
//! open, as a power cut would leave them. Then one copy is opened by SQLite and another by
//! phai-sql, and both must end the same.

mod common;
use phai_sql::Database;
use rusqlite::Connection;
use std::path::{Path, PathBuf};

fn copy_pair(from: &Path, to: &Path) {
    for ext in ["", "-journal"] {
        let (a, b) = (format!("{}{ext}", from.display()), format!("{}{ext}", to.display()));
        let _ = std::fs::remove_file(&b);
        std::fs::copy(&a, &b).unwrap();
    }
}

/// A database of `rows` rows of 900 bytes, and a copy of it with its journal taken in the middle
/// of a transaction that changed every row with a cache of 10 pages (so SQLite spilled, writing a
/// new journal header each time). Returns the copy's path and the rows before the transaction.
fn hot_copy(name: &str, rows: i64) -> (PathBuf, Vec<String>) {
    let base = common::temp(&format!("{name}-base"));
    let c = Connection::open(&base).unwrap();
    c.execute_batch("PRAGMA journal_mode = DELETE; CREATE TABLE t(id INTEGER PRIMARY KEY, v TEXT)").unwrap();
    c.execute_batch("BEGIN").unwrap();
    for i in 0..rows {
        c.execute("INSERT INTO t VALUES (?1, ?2)", rusqlite::params![i, format!("{i:05}{}", "a".repeat(895))]).unwrap();
    }
    c.execute_batch("COMMIT").unwrap();
    let before = common::rows_sqlite(&c, "SELECT id, substr(v, 1, 8), length(v) FROM t ORDER BY id");
    c.execute_batch("PRAGMA cache_size = 10; BEGIN; UPDATE t SET v = 'b' || v").unwrap();
    let hot = common::temp(&format!("{name}-hot"));
    copy_pair(&base, &hot);
    c.execute_batch("ROLLBACK").unwrap();
    drop(c);
    (hot, before)
}

/// Opens one copy with SQLite and another with phai-sql (writable, so the journal is played),
/// and gives both one's rows.
fn recover_both(hot: &Path, name: &str) -> (Vec<String>, Vec<String>) {
    let (a, b) = (common::temp(&format!("{name}-s")), common::temp(&format!("{name}-p")));
    copy_pair(hot, &a);
    copy_pair(hot, &b);
    let q = "SELECT id, substr(v, 1, 8), length(v) FROM t ORDER BY id";
    let s = {
        let c = Connection::open(&a).unwrap();
        common::rows_sqlite(&c, q)
    };
    let p = {
        let db = Database::open_writable(&b).unwrap();
        common::rows_ours(&db, q)
    };
    assert!(!Path::new(&format!("{}-journal", b.display())).exists(), "{name}: the journal is still there");
    common::integrity(&a);
    common::integrity(&b);
    (s, p)
}

#[test]
fn a_journal_of_many_parts() {
    let (hot, before) = hot_copy("jsq-parts", 3000);
    let len = std::fs::metadata(format!("{}-journal", hot.display())).unwrap().len();
    // More than one part: the journal is much longer than one header and the records of 10 pages.
    assert!(len > 200_000, "the journal is {len} bytes: SQLite didn't spill");
    let (s, p) = recover_both(&hot, "jsq-parts");
    assert_eq!(s, before, "SQLite's own recovery");
    assert_eq!(p, s, "phai-sql's recovery");
}

#[test]
fn a_super_journal_that_is_gone() {
    let (hot, _) = hot_copy("jsq-super", 600);
    // A super-journal record at the end, as SQLite's writeSuperJournal writes it, naming a file
    // that doesn't exist: the transaction counts as committed, nothing is played back.
    let name = format!("{}-mj1234569AB", hot.display()).replace('\\', "/");
    let j = format!("{}-journal", hot.display());
    let mut bytes = std::fs::read(&j).unwrap();
    let at = bytes.len().div_ceil(512) * 512;
    bytes.resize(at, 0);
    let sum = name.bytes().fold(0u32, |c, b| c.wrapping_add(b as i8 as i32 as u32));
    bytes.extend_from_slice(&1_073_741_825u32.to_be_bytes()); // the lock page of 1 KB pages, any number will do
    bytes.extend_from_slice(name.as_bytes());
    bytes.extend_from_slice(&(name.len() as u32).to_be_bytes());
    bytes.extend_from_slice(&sum.to_be_bytes());
    bytes.extend_from_slice(&[0xd9, 0xd5, 0x05, 0xf9, 0x20, 0xa1, 0x63, 0xd7]);
    std::fs::write(&j, &bytes).unwrap();
    let (s, p) = recover_both(&hot, "jsq-super");
    assert_eq!(p, s);
}

#[test]
fn a_hot_journal_counting_nothing() {
    let (hot, _) = hot_copy("jsq-zero", 600);
    // The first header's record count made 0: SQLite plays nothing from a hot journal so marked
    // (the file is only cut to its size before the transaction).
    let j = format!("{}-journal", hot.display());
    let mut bytes = std::fs::read(&j).unwrap();
    bytes[8..12].copy_from_slice(&0u32.to_be_bytes());
    std::fs::write(&j, &bytes).unwrap();
    let (s, p) = recover_both(&hot, "jsq-zero");
    assert_eq!(p, s);
}

/// Out of WAL mode while another program committed since this connection last read: the switch
/// must start from the file as it is, not from what this connection had cached (it wrote an old
/// page 1 and cut the file to an old size).
#[test]
fn leaving_wal_after_another_programs_commit() {
    let path = common::temp("jsq-to-rollback");
    let ours = Database::create(&path).unwrap();
    ours.execute("PRAGMA journal_mode = WAL", &[]).unwrap();
    ours.execute("CREATE TABLE t(id INTEGER PRIMARY KEY, v TEXT)", &[]).unwrap();
    ours.execute("INSERT INTO t VALUES (1, 'one')", &[]).unwrap();
    assert_eq!(common::rows_ours(&ours, "SELECT count(*) FROM t"), ["1"]);
    {
        let c = Connection::open(&path).unwrap();
        c.execute_batch("BEGIN").unwrap();
        for i in 2..=3000 {
            c.execute("INSERT INTO t VALUES (?1, ?2)", rusqlite::params![i, "x".repeat(500)]).unwrap();
        }
        c.execute_batch("COMMIT; CREATE TABLE u(a)").unwrap();
    }
    ours.execute("PRAGMA journal_mode = DELETE", &[]).unwrap();
    assert_eq!(common::rows_ours(&ours, "SELECT count(*) FROM t"), ["3000"]);
    drop(ours);
    let c = Connection::open(&path).unwrap();
    assert_eq!(common::rows_sqlite(&c, "SELECT count(*) FROM t"), ["3000"]);
    assert_eq!(common::rows_sqlite(&c, "SELECT count(*) FROM sqlite_schema WHERE name = 'u'"), ["1"]);
    drop(c);
    common::integrity(&path);
}
