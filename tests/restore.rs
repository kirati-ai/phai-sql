//! `Database::restore_from`: a database restored into an open one as one transaction, as SQLite's
//! `sqlite3_backup` does with an open destination (Phai Database Studio's Restore, its
//! ENGINE-NEEDS.md item 2). Checked against SQLite's own backup: the same rows, the same header
//! fields; other connections see the old database or the new one; a power cut at every write
//! leaves one or the other; what can't be done exactly is refused.

mod common;

use common::{contents, integrity, temp};
use phai_sql::{Database, Error, Key, Value};
use rusqlite::Connection;
use std::path::{Path, PathBuf};

fn side(p: &Path, ext: &str) -> PathBuf {
    PathBuf::from(format!("{}{ext}", p.display()))
}

fn copy_all(from: &Path, to: &Path) {
    for ext in ["", "-wal", "-journal"] {
        let _ = std::fs::remove_file(side(to, ext));
        if side(from, ext).exists() {
            std::fs::copy(side(from, ext), side(to, ext)).unwrap();
        }
    }
}

/// A file made by SQLite with `rows` rows (and an index, a view, a trigger), in WAL mode or not.
fn make(p: &Path, rows: usize, tag: &str, wal: bool) {
    let c = Connection::open(p).unwrap();
    if wal {
        c.execute_batch("PRAGMA journal_mode = WAL").unwrap();
    }
    c.execute_batch(&format!(
        "CREATE TABLE t_{tag}(id INTEGER PRIMARY KEY, k TEXT, v BLOB);
         CREATE INDEX t_{tag}_k ON t_{tag}(k);
         CREATE VIEW v_{tag} AS SELECT k FROM t_{tag};
         CREATE TABLE log_{tag}(x);
         CREATE TRIGGER tr_{tag} AFTER INSERT ON t_{tag} BEGIN INSERT INTO log_{tag} VALUES (new.id); END;
         WITH RECURSIVE s(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM s WHERE i < {rows})
         INSERT INTO t_{tag}(k, v) SELECT '{tag}-แถว-' || i, zeroblob(i % 700) FROM s;"
    ))
    .unwrap();
    // Everything in the file itself (the WAL copied in), as each side sees the same bytes.
    if wal {
        c.execute_batch("PRAGMA wal_checkpoint(TRUNCATE)").unwrap();
    }
}

/// Page 1's fields a restore sets: the WAL mark (as the file holds it), the size and the schema
/// cookie (through SQLite, so a WAL's newest page 1 counts).
fn header(p: &Path) -> (u8, u8, u32, u32) {
    let c = Connection::open(p).unwrap();
    let size: u32 = c.query_row("PRAGMA page_count", [], |r| r.get(0)).unwrap();
    let cookie: u32 = c.query_row("PRAGMA schema_version", [], |r| r.get(0)).unwrap();
    drop(c);
    let b = std::fs::read(p).unwrap();
    (b[18], b[19], size, cookie)
}

/// For every pairing of WAL and rollback, and the source larger or smaller than the destination:
/// phai-sql's restore and SQLite's backup into copies of the same destination give the same rows
/// and the same header fields; the file passes integrity_check.
#[test]
fn the_same_as_sqlite_backup() {
    for (dest_wal, src_wal) in [(false, false), (true, false), (false, true), (true, true)] {
        for (dest_rows, src_rows) in [(3000, 200), (200, 3000)] {
            let what = format!("dest WAL {dest_wal}, src WAL {src_wal}, {dest_rows} -> {src_rows} rows");
            let src = temp("restore-src");
            make(&src, src_rows, "src", src_wal);
            let base = temp("restore-dest");
            make(&base, dest_rows, "old", dest_wal);
            let ours = temp("restore-ours");
            let theirs = temp("restore-theirs");
            copy_all(&base, &ours);
            copy_all(&base, &theirs);
            {
                let s = Connection::open(&src).unwrap();
                let mut d = Connection::open(&theirs).unwrap();
                let b = rusqlite::backup::Backup::new(&s, &mut d).unwrap();
                b.run_to_completion(i32::MAX, std::time::Duration::ZERO, None).unwrap();
            }
            {
                let s = Database::open(&src).unwrap();
                let d = Database::open_writable(&ours).unwrap();
                d.restore_from(&s).unwrap();
                // This connection sees the new schema at once.
                let n = d.query("SELECT count(*) FROM t_src", &[]).unwrap().rows[0][0].clone();
                assert_eq!(n, Value::Integer(src_rows as i64), "{what}");
                assert!(d.query("SELECT count(*) FROM t_old", &[]).is_err(), "{what}: the old table is gone");
            }
            integrity(&ours);
            assert_eq!(contents(&ours), contents(&theirs), "{what}: rows");
            assert_eq!(header(&ours), header(&theirs), "{what}: header (WAL mark, size, cookie)");
            let len = |p: &Path| std::fs::metadata(p).unwrap().len();
            // In WAL mode the file grows or shrinks at the checkpoint; compare after one each.
            for p in [&ours, &theirs] {
                Connection::open(p).unwrap().execute_batch("PRAGMA wal_checkpoint(TRUNCATE)").unwrap();
            }
            assert_eq!(len(&ours), len(&theirs), "{what}: file size");
        }
    }
}

/// Other connections: a SQLite reader in the middle of a read keeps seeing the old database (WAL
/// mode), a phai-sql connection and a SQLite one opened before the restore see the new schema
/// after it; in rollback mode a SQLite reader holding its lock makes the restore busy and leaves
/// the file as it was.
#[test]
fn other_connections_see_old_or_new() {
    let src = temp("restore-others-src");
    make(&src, 500, "src", false);
    for wal in [true, false] {
        let p = temp("restore-others");
        make(&p, 800, "old", wal);
        let before = contents(&p);
        let reader = Connection::open(&p).unwrap();
        let other = Database::open(&p).unwrap();
        assert_eq!(other.query("SELECT count(*) FROM t_old", &[]).unwrap().rows[0][0], Value::Integer(800));
        let d = Database::open_writable(&p).unwrap();
        d.set_busy_timeout(100);
        let s = Database::open(&src).unwrap();
        reader.execute_batch("BEGIN").unwrap();
        let n: i64 = reader.query_row("SELECT count(*) FROM t_old", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 800);
        let r = d.restore_from(&s);
        if wal {
            r.unwrap();
            // Still its old snapshot.
            let n: i64 = reader.query_row("SELECT count(*) FROM t_old", [], |r| r.get(0)).unwrap();
            assert_eq!(n, 800);
            reader.execute_batch("COMMIT").unwrap();
        } else {
            assert!(matches!(r, Err(Error::Busy(_))), "rollback mode with a reader: {r:?}");
            reader.execute_batch("COMMIT").unwrap();
            drop(d);
            assert_eq!(contents(&p), before, "a refused restore changes nothing");
            let d = Database::open_writable(&p).unwrap();
            d.restore_from(&s).unwrap();
        }
        let n: i64 = reader.query_row("SELECT count(*) FROM t_src", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 500);
        assert_eq!(other.query("SELECT count(*) FROM t_src", &[]).unwrap().rows[0][0], Value::Integer(500));
        assert!(other.query("SELECT * FROM t_old", &[]).is_err());
        drop(reader);
        drop(other);
        integrity(&p);
        assert_eq!(contents(&p), contents(&src));
    }
}

/// What is refused, and that a refusal leaves the destination usable and as it was.
#[test]
fn refusals() {
    let src = temp("restore-ref-src");
    make(&src, 50, "src", false);
    let p = temp("restore-ref");
    make(&p, 50, "old", false);
    let before = contents(&p);
    let d = Database::open_writable(&p).unwrap();
    let s = Database::open(&src).unwrap();
    let msg = |r: phai_sql::Result<()>| r.unwrap_err().to_string();
    assert!(msg(d.restore_from(&d)).contains("source and destination must be distinct"));
    d.execute("BEGIN", &[]).unwrap();
    assert!(msg(d.restore_from(&s)).contains("destination database is in use"));
    d.execute("ROLLBACK", &[]).unwrap();
    // The source in a write transaction.
    let sw = Database::open_writable(&src).unwrap();
    sw.execute("BEGIN; INSERT INTO t_src(k) VALUES ('x');", &[]).unwrap();
    assert!(matches!(d.restore_from(&sw), Err(Error::Busy(_))));
    sw.execute("ROLLBACK", &[]).unwrap();
    // Another page size: in rollback mode refused (SQLite would change the page size); in WAL
    // mode SQLite's own refusal.
    let big = temp("restore-ref-8k");
    {
        let c = Connection::open(&big).unwrap();
        c.execute_batch("PRAGMA page_size = 8192; CREATE TABLE z(x); INSERT INTO z VALUES (1);").unwrap();
    }
    let b = Database::open(&big).unwrap();
    assert!(matches!(d.restore_from(&b), Err(Error::Unsupported(_))));
    d.execute("PRAGMA journal_mode = WAL", &[]).unwrap();
    assert!(msg(d.restore_from(&b)).contains("attempt to write a readonly database"));
    d.execute("PRAGMA journal_mode = DELETE", &[]).unwrap();
    // An encrypted source into a plain file.
    let enc = temp("restore-ref-enc");
    let e = Database::create_encrypted(&enc, &Key::Raw([0x44; 32])).unwrap();
    e.execute("CREATE TABLE z(x); INSERT INTO z VALUES ('ลับ');", &[]).unwrap();
    assert!(matches!(d.restore_from(&e), Err(Error::Unsupported(_))));
    // Still usable, and still the same.
    assert_eq!(d.query("SELECT count(*) FROM t_old", &[]).unwrap().rows[0][0], Value::Integer(50));
    drop(d);
    assert_eq!(contents(&p), before);
    integrity(&p);
}

/// Both encrypted, under different keys: the destination keeps its own key and holds the
/// source's rows.
#[test]
fn encrypted_into_encrypted() {
    let (ks, kd) = (Key::Raw([0x51; 32]), Key::Password("ปลายทาง".into()));
    let sp = temp("restore-enc-src");
    let dp = temp("restore-enc-dest");
    for wal in [false, true] {
        let _ = std::fs::remove_file(&sp);
        let _ = std::fs::remove_file(&dp);
        let s = Database::create_encrypted(&sp, &ks).unwrap();
        s.execute("CREATE TABLE a(id INTEGER PRIMARY KEY, t TEXT); INSERT INTO a(t) SELECT 'ข้อมูลลับ ' || value FROM generate_series(1, 2000);", &[])
            .or_else(|_| s.execute("WITH RECURSIVE g(value) AS (SELECT 1 UNION ALL SELECT value + 1 FROM g WHERE value < 2000) INSERT INTO a(t) SELECT 'ข้อมูลลับ ' || value FROM g;", &[]))
            .unwrap();
        let d = Database::create_encrypted(&dp, &kd).unwrap();
        if wal {
            d.execute("PRAGMA journal_mode = WAL", &[]).unwrap();
        }
        d.execute("CREATE TABLE old(x); INSERT INTO old VALUES (zeroblob(100000));", &[]).unwrap();
        d.restore_from(&s).unwrap();
        drop(d);
        let d = Database::open_encrypted(&dp, &kd).unwrap();
        assert_eq!(d.query("SELECT count(*), max(t) FROM a", &[]).unwrap().rows[0], vec![Value::Integer(2000), Value::Text("ข้อมูลลับ 999".into())]);
        assert!(Database::open_encrypted(&dp, &ks).is_err() || Database::open_encrypted(&dp, &ks).unwrap().query("SELECT * FROM a", &[]).is_err());
        let raw = std::fs::read(&dp).unwrap();
        assert!(!raw.windows("ข้อมูลลับ".len()).any(|w| w == "ข้อมูลลับ".as_bytes()), "plain text in the file");
    }
}

/// A power cut at every write of a restore (rollback mode, WAL mode, and a small cache so the
/// transaction spills first): opened again, the file holds the old database or the new one, and
/// passes integrity_check.
#[test]
fn power_cut_at_every_write() {
    let src = temp("restore-cut-src");
    make(&src, 1500, "src", false);
    let want_new = contents(&src);
    for (wal, small) in [(false, false), (true, false), (false, true), (true, true)] {
        let base = temp("restore-cut-base");
        make(&base, 2500, "old", wal);
        let want_old = contents(&base);
        let mut cuts = 0;
        for cut_at in 0.. {
            let p = temp("restore-cut-run");
            copy_all(&base, &p);
            let d = Database::open_writable(&p).unwrap();
            if small {
                d.execute("PRAGMA cache_size = 10", &[]).unwrap();
            }
            d.set_wal_autocheckpoint(0);
            let s = Database::open(&src).unwrap();
            phai_sql::testing::crash_after(Some(cut_at));
            let r = d.restore_from(&s);
            let crashed = phai_sql::testing::has_crashed();
            phai_sql::testing::crash_after(None);
            drop(d);
            drop(s);
            if !crashed {
                r.unwrap();
                assert_eq!(contents(&p), want_new);
                break;
            }
            cuts += 1;
            // Opened again by phai-sql: the journal played back or the WAL read.
            drop(Database::open_writable(&p).unwrap());
            let got = contents(&p);
            assert!(got == want_old || got == want_new, "a cut at write {cut_at} (WAL {wal}, small cache {small}): neither the old database nor the new");
            integrity(&p);
        }
        assert!(cuts > 5, "only {cuts} cuts");
        eprintln!("WAL {wal}, small cache {small}: {cuts} cuts, all recovered");
    }
}
