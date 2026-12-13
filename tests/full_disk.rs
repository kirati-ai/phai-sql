//! A write that fails part way through a commit when there is no journal on disk (a storage given to
//! `Database::from_storage`, or journal_mode MEMORY/OFF): the originals kept in memory are put back, so the
//! file stays as it was, the error is the storage's own, and once the storage takes writes again the next
//! commit goes in. Found by phai-phs's tests of a site on a full disk (2026-12-13): before, the file was left
//! half written ("the header says 29 pages, the file holds 25").
use std::cell::Cell;
use std::io;
use std::rc::Rc;

use phai_sql::{Database, MemoryStorage, Storage, Value};

/// A disk with room for `room` bytes; writes and growth past it fail as a full disk does.
struct SmallDisk {
    inner: Rc<MemoryStorage>,
    room: Rc<Cell<u64>>,
}

fn full() -> io::Error {
    io::Error::other("No space left on device")
}

impl Storage for SmallDisk {
    fn read_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<()> {
        self.inner.read_at(offset, buf)
    }
    fn len(&self) -> io::Result<u64> {
        self.inner.len()
    }
    fn write_at(&self, offset: u64, buf: &[u8]) -> io::Result<()> {
        if offset + buf.len() as u64 > self.room.get() {
            // As a real disk may: the part that fits is written, then the error.
            let fits = self.room.get().saturating_sub(offset) as usize;
            if fits > 0 {
                self.inner.write_at(offset, &buf[..fits.min(buf.len())])?;
            }
            return Err(full());
        }
        self.inner.write_at(offset, buf)
    }
    fn set_len(&self, len: u64) -> io::Result<()> {
        if len > self.room.get() {
            return Err(full());
        }
        self.inner.set_len(len)
    }
    fn writable(&self) -> bool {
        true
    }
}

fn int(db: &Database, sql: &str) -> i64 {
    match db.query(sql, &[]).unwrap().rows[0][0] {
        Value::Integer(n) => n,
        ref v => panic!("{sql}: {v:?}"),
    }
}

fn ok(db: &Database) {
    let q = db.query("PRAGMA integrity_check", &[]).unwrap();
    assert_eq!(q.rows, vec![vec![Value::Text("ok".into())]]);
}

/// A database of `rows` rows on a disk with `extra` pages of room beyond what it holds.
fn on_small_disk(rows: i64, extra: u64) -> (Database, Rc<MemoryStorage>, Rc<Cell<u64>>) {
    let seed = Database::in_memory().unwrap();
    seed.execute("CREATE TABLE note (id INTEGER PRIMARY KEY, body TEXT)", &[]).unwrap();
    for i in 0..rows {
        seed.execute("INSERT INTO note (body) VALUES (?)", &[format!("แถว {i} {}", "ไผ่".repeat(300)).into()]).unwrap();
    }
    let file = common_bytes(&seed);
    let room = Rc::new(Cell::new(file.len() as u64 + extra * 4096));
    let disk = Rc::new(MemoryStorage::new(file));
    let db = Database::from_storage(Box::new(SmallDisk { inner: disk.clone(), room: room.clone() }), 64).unwrap();
    (db, disk, room)
}

/// The bytes of an in-memory database, through a backup to a file.
fn common_bytes(db: &Database) -> Vec<u8> {
    let dir = std::env::temp_dir().join(format!("phai-sql-full-disk-{}-{:?}", std::process::id(), std::thread::current().id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("seed.db");
    db.backup_to(&path).unwrap();
    let bytes = std::fs::read(&path).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    bytes
}

#[test]
fn inserts_until_full_then_more_once_there_is_room() {
    let (db, disk, room) = on_small_disk(1, 24);
    let body = "ไผ่".repeat(2000);
    let mut written = 0;
    let err = loop {
        match db.execute("INSERT INTO note (body) VALUES (?)", &[body.as_str().into()]) {
            Ok(_) => written += 1,
            Err(e) => break e,
        }
        assert!(written < 100, "the disk never filled");
    };
    assert!(written >= 2, "{written}");
    assert!(err.to_string().contains("No space left"), "{err}");
    let before = disk.len().unwrap();
    assert_eq!(int(&db, "SELECT count(*) FROM note"), 1 + written);
    ok(&db);
    // Again on the same full disk: the same answer, nothing more broken.
    assert!(db.execute("INSERT INTO note (body) VALUES (?)", &[body.as_str().into()]).is_err());
    assert_eq!(disk.len().unwrap(), before, "the file is cut back to its size");
    ok(&db);
    room.set(u64::MAX);
    db.execute("INSERT INTO note (body) VALUES (?)", &[body.as_str().into()]).unwrap();
    assert_eq!(int(&db, "SELECT count(*) FROM note"), 2 + written);
    ok(&db);
}

#[test]
fn an_update_of_old_pages_that_fails_puts_them_back() {
    // Room for no new page: the update rewrites existing pages and grows the file, and fails part way.
    let (db, _disk, room) = on_small_disk(200, 0);
    let sum = int(&db, "SELECT sum(length(body)) FROM note");
    let r = db.execute("UPDATE note SET body = body || body", &[]);
    assert!(r.is_err(), "the disk is full");
    assert_eq!(int(&db, "SELECT sum(length(body)) FROM note"), sum, "every row as it was");
    ok(&db);
    // In an explicit transaction too.
    db.execute("BEGIN", &[]).unwrap();
    db.execute("DELETE FROM note WHERE id <= 100", &[]).unwrap();
    // A row of 2.7 KB takes a page; four times as long, three: 300 pages where 200 were.
    let r = db.execute("UPDATE note SET body = body || body || body || body", &[]);
    if r.is_ok() {
        assert!(db.execute("COMMIT", &[]).is_err(), "the commit meets the full disk");
    }
    let _ = db.execute("ROLLBACK", &[]);
    assert_eq!(int(&db, "SELECT count(*) FROM note"), 200);
    assert_eq!(int(&db, "SELECT sum(length(body)) FROM note"), sum);
    ok(&db);
    room.set(u64::MAX);
    db.execute("UPDATE note SET body = body || body", &[]).unwrap();
    assert_eq!(int(&db, "SELECT sum(length(body)) FROM note"), 2 * sum);
    ok(&db);
}

#[test]
fn a_vacuum_that_fails_leaves_the_file_whole() {
    let (db, _disk, _room) = on_small_disk(200, 2);
    db.execute("DELETE FROM note WHERE id % 2 = 0", &[]).unwrap();
    let sum = int(&db, "SELECT sum(length(body)) FROM note");
    // VACUUM needs room for a copy: refused or done, the rows are the same and the file whole.
    let _ = db.execute("VACUUM", &[]);
    assert_eq!(int(&db, "SELECT count(*) FROM note"), 100);
    assert_eq!(int(&db, "SELECT sum(length(body)) FROM note"), sum);
    ok(&db);
}
