//! PRAGMA integrity_check and quick_check, against SQLite: on sound files ("ok"), and on files
//! damaged on purpose, where both must say the same.

mod common;
use common::{temp, Pair};
use phai_sql::Database;
use rusqlite::Connection;
use std::path::Path;

fn theirs(p: &Path, sql: &str) -> Vec<String> {
    let c = Connection::open(p).unwrap();
    let mut st = c.prepare(sql).unwrap();
    st.query_map([], |r| r.get::<_, String>(0)).unwrap().map(|r| r.unwrap()).collect()
}

fn ours(p: &Path, sql: &str) -> Vec<String> {
    let db = Database::open(p).unwrap();
    db.query(sql, &[]).unwrap().rows.iter().map(|r| match &r[0] {
        phai_sql::Value::Text(t) => t.clone(),
        v => format!("{v:?}"),
    }).collect()
}

fn same(p: &Path) {
    for sql in ["PRAGMA integrity_check", "PRAGMA quick_check", "PRAGMA integrity_check(2)"] {
        assert_eq!(theirs(p, sql), ours(p, sql), "{sql} on {}", p.display());
    }
}

/// Where SQLite's check itself fails ("database disk image is malformed", reading a table it
/// can't read): ours says what it found instead, never "ok".
fn not_ok(p: &Path) {
    let c = Connection::open(p).unwrap();
    let mut st = c.prepare("PRAGMA integrity_check").unwrap();
    let r: Result<Vec<String>, _> = st.query_map([], |r| r.get::<_, String>(0)).unwrap().collect();
    assert!(r.is_err(), "SQLite now checks {} without failing: compare with same()", p.display());
    let o = ours(p, "PRAGMA integrity_check");
    assert!(o != ["ok"], "{o:?}");
}

#[test]
fn sound_files_are_ok() {
    let p = Pair::new("ic-sound");
    p.run("CREATE TABLE t(id INTEGER PRIMARY KEY, a TEXT NOT NULL, b REAL CHECK (b >= 0), c BLOB)");
    p.run("CREATE INDEX t_a ON t(a COLLATE NOCASE, b DESC)");
    p.run("CREATE UNIQUE INDEX t_c ON t(c)");
    p.run("CREATE INDEX t_part ON t(b) WHERE b > 10");
    p.run("CREATE INDEX t_expr ON t(length(a) + 1)");
    p.run("CREATE TABLE w(k TEXT PRIMARY KEY, v) WITHOUT ROWID");
    p.run("CREATE INDEX w_v ON w(v)");
    for i in 0..400 {
        p.run(&format!("INSERT INTO t(a, b, c) VALUES ('{}', {}.0, randomblob({}))", "x".repeat(i % 50 + 1), i, i * 7 % 3000));
        p.run(&format!("INSERT INTO w VALUES ('k{i}', {i})"));
    }
    p.run("DELETE FROM t WHERE id % 3 = 0");
    p.run("UPDATE t SET a = a || 'yy' WHERE id % 5 = 0");
    p.same("PRAGMA integrity_check");
    p.same("PRAGMA quick_check");
    p.same("PRAGMA integrity_check(t)");
    p.same("PRAGMA integrity_check(5)");
    p.finish();
}

/// A file SQLite made, then changed by `damage` with writable_schema or by bytes.
fn made(name: &str, setup: &str) -> std::path::PathBuf {
    let p = temp(name);
    let c = Connection::open(&p).unwrap();
    c.execute_batch(setup).unwrap();
    drop(c);
    p
}

#[test]
fn indexes_that_disagree_with_their_table() {
    let p = made("ic-index", "CREATE TABLE t(a, b); CREATE INDEX ia ON t(a); INSERT INTO t VALUES (1, 10), (2, 20), (3, 30);");
    let c = Connection::open(&p).unwrap();
    // The index said to be on b: its entries are a's.
    c.execute_batch("PRAGMA writable_schema = ON; UPDATE sqlite_schema SET sql = 'CREATE INDEX ia ON t(b)' WHERE name = 'ia'; PRAGMA writable_schema = OFF;").unwrap();
    drop(c);
    same(&p);
}

#[test]
fn not_null_and_check_broken() {
    let p = made("ic-nn", "CREATE TABLE t(a, b); INSERT INTO t VALUES (1, NULL), (NULL, -5), (3, 4);");
    let c = Connection::open(&p).unwrap();
    c.execute_batch("PRAGMA writable_schema = ON; UPDATE sqlite_schema SET sql = 'CREATE TABLE t(a NOT NULL, b NOT NULL CHECK (b > 0))' WHERE name = 't'; PRAGMA writable_schema = OFF;").unwrap();
    drop(c);
    same(&p);
}

fn page_size(p: &Path) -> usize {
    let b = std::fs::read(p).unwrap();
    u16::from_be_bytes([b[16], b[17]]) as usize
}

fn patch(p: &Path, f: impl FnOnce(&mut Vec<u8>, usize)) {
    let mut b = std::fs::read(p).unwrap();
    let ps = page_size(p);
    f(&mut b, ps);
    std::fs::write(p, b).unwrap();
}

/// The root page of `name`.
fn root(p: &Path, name: &str) -> usize {
    let c = Connection::open(p).unwrap();
    c.query_row("SELECT rootpage FROM sqlite_schema WHERE name = ?1", [name], |r| r.get::<_, i64>(0)).unwrap() as usize
}

#[test]
fn damaged_pages() {
    let setup = "PRAGMA page_size = 1024; CREATE TABLE t(id INTEGER PRIMARY KEY, v); WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 300) INSERT INTO t SELECT i, printf('%0100d', i) FROM n; CREATE TABLE big(x); INSERT INTO big VALUES (randomblob(5000)); CREATE TABLE gone(x); INSERT INTO gone SELECT randomblob(900) FROM t LIMIT 20; DROP TABLE gone;";
    // Two cells of a leaf swapped: rowids out of order.
    let p = made("ic-order", setup);
    let r = root(&p, "t");
    patch(&p, |b, ps| {
        // The root is interior; its first child is a leaf.
        let page = (r - 1) * ps;
        let off = u16::from_be_bytes([b[page + 12], b[page + 13]]) as usize;
        let leaf = u32::from_be_bytes(b[page + off..page + off + 4].try_into().unwrap()) as usize;
        let lp = (leaf - 1) * ps;
        let (x, y) = (lp + 8, lp + 10);
        let (a, c) = ([b[x], b[x + 1]], [b[y], b[y + 1]]);
        b[x..x + 2].copy_from_slice(&c);
        b[y..y + 2].copy_from_slice(&a);
    });
    same(&p);
    // The fragment count of a page made wrong.
    let p = made("ic-frag", setup);
    let r = root(&p, "t");
    patch(&p, |b, ps| b[(r - 1) * ps + 7] = b[(r - 1) * ps + 7].wrapping_add(3));
    same(&p);
    // The freelist said to be shorter than it is.
    let p = made("ic-free", setup);
    patch(&p, |b, _| {
        let n = u32::from_be_bytes(b[36..40].try_into().unwrap());
        b[36..40].copy_from_slice(&(n - 2).to_be_bytes());
    });
    same(&p);
    // An overflow chain cut: its first page's next pointer zeroed.
    let p = made("ic-overflow", setup);
    let r = root(&p, "big");
    patch(&p, |b, ps| {
        let page = (r - 1) * ps;
        let mut at = page + u16::from_be_bytes([b[page + 8], b[page + 9]]) as usize;
        let (payload, n) = varint(&b[at..]);
        at += n;
        at += varint(&b[at..]).1;
        let (u, p) = (ps, payload as usize);
        let (x, m) = (u - 35, (u - 12) * 32 / 255 - 23);
        let k = m + (p - m) % (u - 4);
        let local = if k <= x { k } else { m };
        b[at + local..at + local + 4].copy_from_slice(&[0, 0, 0, 0]);
    });
    same(&p);
    // A page left out of everything: one more page at the end of the file.
    let p = made("ic-unused", setup);
    patch(&p, |b, ps| {
        b.extend(std::iter::repeat_n(0u8, ps));
        let n = u32::from_be_bytes(b[28..32].try_into().unwrap()) + 1;
        b[28..32].copy_from_slice(&n.to_be_bytes());
    });
    same(&p);
}

fn varint(b: &[u8]) -> (u64, usize) {
    let mut v = 0u64;
    for (i, &x) in b.iter().enumerate().take(9) {
        if i == 8 {
            return ((v << 8) | u64::from(x), 9);
        }
        v = (v << 7) | u64::from(x & 0x7f);
        if x & 0x80 == 0 {
            return (v, i + 1);
        }
    }
    (v, 9)
}

#[test]
fn trees_pointing_wrong() {
    let setup = "PRAGMA page_size = 1024; CREATE TABLE a(x); CREATE TABLE b(y); CREATE TABLE c(z); CREATE INDEX cz ON c(z); INSERT INTO a VALUES (1), (2); INSERT INTO b VALUES (3); INSERT INTO c VALUES (4), (5);";
    // Two tables on one root.
    let p = made("ic-shared", setup);
    let c = Connection::open(&p).unwrap();
    c.execute_batch("PRAGMA writable_schema = ON; UPDATE sqlite_schema SET rootpage = (SELECT rootpage FROM sqlite_schema WHERE name = 'a') WHERE name = 'b'; PRAGMA writable_schema = OFF;").unwrap();
    drop(c);
    same(&p);
    // A table page with an index page's type.
    let p = made("ic-type", setup);
    let r = root(&p, "b");
    patch(&p, |b, ps| b[(r - 1) * ps] = 10);
    not_ok(&p);
    // An index short of entries: an empty one said to be c's.
    let p = made("ic-short", &format!("{setup} CREATE TABLE e(z); CREATE INDEX ez ON e(z);"));
    let c = Connection::open(&p).unwrap();
    c.execute_batch("PRAGMA writable_schema = ON; UPDATE sqlite_schema SET rootpage = (SELECT rootpage FROM sqlite_schema WHERE name = 'ez') WHERE name = 'cz'; DELETE FROM sqlite_schema WHERE name = 'ez'; PRAGMA writable_schema = OFF;").unwrap();
    drop(c);
    same(&p);
}

#[test]
fn auto_vacuum_files() {
    let p = made("ic-autovac", "PRAGMA auto_vacuum = FULL; CREATE TABLE t(x); CREATE INDEX tx ON t(x); WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 2000) INSERT INTO t SELECT randomblob(300) FROM n; DELETE FROM t WHERE rowid % 2 = 0;");
    same(&p);
    let p = made("ic-incr", "PRAGMA auto_vacuum = INCREMENTAL; CREATE TABLE t(x); WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 500) INSERT INTO t SELECT randomblob(2000) FROM n; DELETE FROM t WHERE rowid > 100;");
    same(&p);
}

/// A row spilled to overflow pages whose first overflow page number is 0, met by statements, not
/// the check. DELETE's scan read the payload in place, past the page's end, and panicked
/// (cargo-fuzz, 2026-12-02). Now the row is refused as damaged wherever it is read: where SQLite
/// refuses too, and where SQLite gets by on the row's header alone (length() of the blob).
#[test]
fn a_spilled_row_whose_chain_starts_at_page_0() {
    // An index on the table: DELETE's scan reads each row it deletes, to delete its index entries.
    let setup = "PRAGMA page_size = 1024; CREATE TABLE big(x, y); CREATE INDEX big_y ON big(y); INSERT INTO big(rowid, x, y) VALUES (2, zeroblob(10), 2), (3, randomblob(5000), 1);";
    for sql in ["DELETE FROM big WHERE rowid % 3 = 0", "DELETE FROM big WHERE y = 1", "DELETE FROM big WHERE length(x) > 100", "UPDATE big SET y = y + 1", "SELECT count(*) FROM big WHERE length(x) > 100", "SELECT y FROM big ORDER BY x"] {
        let p = made("ic-ovfl0", setup);
        let r = root(&p, "big");
        patch(&p, |b, ps| {
            // The first cell (the content area's last-written one may differ: find the 5000-byte row).
            let page = (r - 1) * ps;
            let n = u16::from_be_bytes([b[page + 3], b[page + 4]]) as usize;
            for i in 0..n {
                let mut at = page + u16::from_be_bytes([b[page + 8 + 2 * i], b[page + 9 + 2 * i]]) as usize;
                let (payload, k) = varint(&b[at..]);
                if payload < 1000 {
                    continue;
                }
                at += k;
                at += varint(&b[at..]).1;
                let (u, p) = (ps, payload as usize);
                let (x, m) = (u - 35, (u - 12) * 32 / 255 - 23);
                let k = m + (p - m) % (u - 4);
                let local = if k <= x { k } else { m };
                b[at + local..at + local + 4].copy_from_slice(&[0, 0, 0, 0]);
            }
        });
        let theirs = Connection::open(&p).unwrap().execute_batch(sql);
        assert_eq!(theirs.is_err(), !(sql.starts_with("SELECT") && sql.contains("length")), "SQLite on {sql}: {theirs:?}");
        let db = Database::open_writable(&p).unwrap();
        let ours = if sql.starts_with("SELECT") { db.query(sql, &[]).map(|_| ()) } else { db.execute(sql, &[]).map(|_| ()) };
        assert!(ours.is_err(), "phai-sql ran {sql}");
    }
}

#[test]
fn cells_that_overlap_on_a_leaf() {
    // Three rows of 147-byte cells on a 512-byte leaf; the last one written (the lowest in the
    // content area) then claims 400 payload bytes in place of 144, running over the cells above
    // it. Once a DELETE takes the first row, the rows it keeps add up to more than the page holds
    // (cargo-fuzz found this, 2026-12-03: the rewrite sliced outside the page and panicked).
    let setup = "PRAGMA page_size = 512; CREATE TABLE t(x, y); CREATE INDEX t_y ON t(y); INSERT INTO t(rowid, x, y) VALUES (1, zeroblob(139), 1), (2, zeroblob(139), 2), (3, zeroblob(139), 3);";
    for sql in ["DELETE FROM t WHERE rowid = 1", "DELETE FROM t WHERE rowid % 3 = 1", "DELETE FROM t WHERE y = 1", "DELETE FROM t WHERE y % 3 = 1", "UPDATE t SET y = 1 WHERE rowid = 1"] {
        let p = made("ic-overlap", setup);
        let r = root(&p, "t");
        patch(&p, |b, ps| {
            let page = (r - 1) * ps;
            let n = u16::from_be_bytes([b[page + 3], b[page + 4]]) as usize;
            assert_eq!(n, 3);
            let at = (0..n).map(|i| page + u16::from_be_bytes([b[page + 8 + 2 * i], b[page + 9 + 2 * i]]) as usize).min().unwrap();
            assert_eq!(varint(&b[at..]), (144, 2));
            b[at..at + 2].copy_from_slice(&[0x83, 0x10]); // 400
        });
        let theirs = Connection::open(&p).unwrap().execute_batch(sql);
        let db = Database::open_writable(&p).unwrap();
        let ours = db.execute(sql, &[]).map(|_| ());
        // SQLite refuses the DELETE that scans (it reads the page whole); the others touch one cell.
        assert_eq!(ours.is_err(), theirs.is_err(), "{sql}: phai-sql {ours:?}, SQLite {theirs:?}");
    }
}

/// A damaged file (512-byte pages, auto_vacuum) whose DELETE changed a page numbered 2,195,765,378
/// in a file of 8 pages; the commit wrote it, growing the storage toward 1 TB (cargo-fuzz,
/// 2026-12-16). Now the commit refuses it as damaged before writing anything, as SQLite refuses
/// the DELETE ("database disk image is malformed"), and the file reads as it did.
#[test]
fn a_changed_page_past_the_end_of_the_file() {
    let data = include_bytes!("found/page-past-the-end.db").to_vec();
    let db = phai_sql::Database::from_storage(Box::new(phai_sql::MemoryStorage::new(data.clone())), 64).unwrap();
    let e = db.execute("DELETE FROM \"g\" WHERE rowid % 3 = 0", &[]).unwrap_err();
    assert!(matches!(e, phai_sql::Error::Corrupt(_)), "{e}");
    assert!(db.query("SELECT count(*) FROM sqlite_schema", &[]).is_ok());
    let p = std::env::temp_dir().join(format!("phai-sql-past-end-{}.db", std::process::id()));
    std::fs::write(&p, &data).unwrap();
    let theirs = Connection::open(&p).unwrap().execute_batch("DELETE FROM \"g\" WHERE rowid % 3 = 0");
    assert!(theirs.is_err(), "SQLite ran it");
    // On a file on disk too: refused, and the file not grown.
    let db = Database::open_writable(&p).unwrap();
    assert!(db.execute("DELETE FROM \"g\" WHERE rowid % 3 = 0", &[]).is_err());
    drop(db);
    assert!(std::fs::metadata(&p).unwrap().len() <= data.len() as u64);
    let _ = std::fs::remove_file(&p);
}
