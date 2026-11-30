//! Stage 4.5's "safe when": the crash tests on encrypted files. A power cut at every write (the cut
//! write torn in half) during a commit in rollback and in WAL mode, during a re-key, during
//! encrypting or decrypting a file where it is, and during a key slot save or a re-key of the
//! slots. After each cut the file opens with the key it should have, holds the rows from before
//! or after, and a plain copy of its pages passes SQLite's own integrity_check.

use phai_sql::{Database, Key, KeySlots, Value};
use rusqlite::Connection;
use std::path::{Path, PathBuf};

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join("phai-sql-tests");
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join(format!("{}-ce-{name}.db", std::process::id()));
    for ext in ["", "-wal", "-shm", "-journal", ".rekey", ".convert", "-keys", "-keys.next", "-keys.tmp"] {
        let _ = std::fs::remove_file(format!("{}{ext}", p.display()));
    }
    p
}

fn side(p: &Path, ext: &str) -> PathBuf {
    PathBuf::from(format!("{}{ext}", p.display()))
}

/// Copies a database and whatever lies beside it.
fn copy_all(from: &Path, to: &Path) {
    for ext in ["", "-wal", "-journal", "-keys"] {
        let f = side(from, ext);
        if f.exists() {
            std::fs::copy(&f, side(to, ext)).unwrap();
        }
    }
}

const OLD: Key = Key::Raw([0x11; 32]);
const NEW: Key = Key::Raw([0x22; 32]);

/// SQLite's integrity_check of an encrypted file, through a plain copy of its pages.
fn integrity(p: &Path, key: &Key) {
    let plain = side(p, ".plain");
    phai_sql::testing::decrypt_copy(p, key, &plain).unwrap();
    let c = Connection::open(&plain).unwrap();
    let lines: Vec<String> = c.prepare("PRAGMA integrity_check").unwrap().query_map([], |r| r.get(0)).unwrap().map(|r| r.unwrap()).collect();
    assert_eq!(lines, ["ok"], "integrity_check of {}", p.display());
    drop(c);
    let _ = std::fs::remove_file(plain);
}

/// Every row, and the index's count agreeing with the table's.
fn rows(db: &Database) -> Vec<String> {
    let all: Vec<String> = db.query("SELECT id, k, length(v) FROM t ORDER BY id", &[]).unwrap().rows.into_iter().map(|r| format!("{r:?}")).collect();
    let by_index = &db.query("SELECT count(*) FROM t WHERE k >= ''", &[]).unwrap().rows[0][0];
    assert_eq!(*by_index, Value::Integer(all.len() as i64), "the index and the table disagree");
    all
}

fn fill(db: &Database, n: usize) {
    db.execute("CREATE TABLE t(id INTEGER PRIMARY KEY, k TEXT, v BLOB); CREATE INDEX t_k ON t(k);", &[]).unwrap();
    db.execute("BEGIN", &[]).unwrap();
    for i in 0..n {
        db.execute("INSERT INTO t(k, v) VALUES (?, zeroblob(?))", &[Value::Text(format!("ลับ{}", i * 7919 % 1000)), Value::Integer((i * 13 % 700) as i64)]).unwrap();
    }
    db.execute("COMMIT", &[]).unwrap();
}

const TXN: &str = "BEGIN;
    INSERT INTO t(k, v) SELECT k || 'ใหม่', v FROM t WHERE id % 3 = 0;
    UPDATE t SET k = 'แก้' || k WHERE id % 5 = 0;
    DELETE FROM t WHERE id % 7 = 0;
    COMMIT;";

/// Runs `step` with a cut planned after `cut_at` writes; gives whether the cut happened.
fn cut(cut_at: u64, step: impl FnOnce() -> phai_sql::Result<()>) -> bool {
    phai_sql::testing::crash_after(Some(cut_at));
    let r = step();
    let crashed = phai_sql::testing::has_crashed();
    phai_sql::testing::crash_after(None);
    // A cut may also land in the checkpoint after a WAL commit that already stands; the
    // statement then succeeds.
    if !crashed {
        r.unwrap();
    }
    crashed
}

/// A commit, cut at every write, in rollback mode and in WAL mode (with checkpoints after every
/// commit in the last round, so cuts land while frames are copied into the file too). phai-sql
/// plays the journal back, or reads the WAL, and copies the WAL in when it closes last.
#[test]
fn power_cut_at_every_write_of_an_encrypted_commit() {
    // The last two with a cache of 10 pages: the transaction spills before its commit.
    for (wal, autocheckpoint, small) in [(false, 0, false), (true, 0, false), (true, 1, false), (false, 0, true), (true, 0, true)] {
        let txn = if small { format!("PRAGMA cache_size = 10; {TXN}") } else { TXN.to_string() };
        let base = temp("commit-base");
        {
            let db = Database::create_encrypted(&base, &OLD).unwrap();
            if wal {
                db.execute("PRAGMA journal_mode = WAL", &[]).unwrap();
            }
            fill(&db, 300);
        }
        assert!(!side(&base, "-wal").exists());
        let before = rows(&Database::open_encrypted(&base, &OLD).unwrap());
        let full = temp("commit-full");
        copy_all(&base, &full);
        {
            let db = Database::open_writable_encrypted(&full, &OLD).unwrap();
            db.set_wal_autocheckpoint(autocheckpoint);
            db.execute(&txn, &[]).unwrap();
        }
        let after = rows(&Database::open_encrypted(&full, &OLD).unwrap());
        assert_ne!(before, after);
        let mut cuts = 0;
        for cut_at in 0.. {
            let p = temp("commit-run");
            copy_all(&base, &p);
            let db = Database::open_writable_encrypted(&p, &OLD).unwrap();
            db.set_wal_autocheckpoint(autocheckpoint);
            let crashed = cut(cut_at, || db.execute(&txn, &[]).map(|_| ()));
            drop(db);
            if !crashed {
                assert_eq!(rows(&Database::open_encrypted(&p, &OLD).unwrap()), after);
                break;
            }
            cuts += 1;
            {
                // Opened again: the journal is played back, or the WAL read.
                let db = Database::open_writable_encrypted(&p, &OLD).unwrap();
                let got = rows(&db);
                assert!(got == before || got == after, "a cut at write {cut_at} (WAL {wal}, autocheckpoint {autocheckpoint}): neither the old rows nor the new");
            }
            // A journal cut off before its header went in (magic number and count still zero) is
            // not hot, and stays where it is, as SQLite leaves one (hasHotJournal: "at least one
            // non-zero byte at the start"); the next transaction writes over it.
            let j = side(&p, "-journal");
            assert!(!j.exists() || std::fs::read(&j).unwrap().iter().take(12).all(|&b| b == 0), "a hot journal is still there after recovery");
            assert!(!side(&p, "-wal").exists(), "the WAL is still there after recovery");
            integrity(&p, &OLD);
        }
        assert!(cuts > 5, "only {cuts} cuts");
        eprintln!("WAL {wal}, autocheckpoint {autocheckpoint}, small cache {small}: {cuts} cuts, all recovered");
    }
}

/// `Database::rekey_file`, cut at every write: the file stays under the old key, whole, until the
/// re-keyed copy replaces it; a WAL with pending frames is copied in first.
#[test]
fn power_cut_at_every_write_of_a_rekey() {
    let base = temp("rekey-base");
    {
        let db = Database::create_encrypted(&base, &OLD).unwrap();
        db.execute("PRAGMA journal_mode = WAL; PRAGMA wal_autocheckpoint = 0;", &[]).unwrap();
        fill(&db, 200);
        // Left in the WAL: the re-key has to copy it in first.
        db.execute(TXN, &[]).unwrap();
        std::mem::forget(db);
    }
    let base_copy = temp("rekey-base-copy");
    copy_all(&base, &base_copy);
    assert!(side(&base_copy, "-wal").exists());
    let want = rows(&Database::open_encrypted(&base_copy, &OLD).unwrap());
    let mut cuts = 0;
    for cut_at in 0.. {
        let p = temp("rekey-run");
        copy_all(&base, &p);
        if !cut(cut_at, || Database::rekey_file(&p, &OLD, &NEW)) {
            assert!(Database::open_encrypted(&p, &OLD).is_err());
            assert_eq!(rows(&Database::open_encrypted(&p, &NEW).unwrap()), want);
            integrity(&p, &NEW);
            break;
        }
        cuts += 1;
        assert!(Database::open_encrypted(&p, &NEW).is_err(), "a cut at write {cut_at}: the new key opens a file that wasn't swapped");
        let db = Database::open_writable_encrypted(&p, &OLD).unwrap_or_else(|e| panic!("a cut at write {cut_at}: the old key no longer opens it: {e}"));
        assert_eq!(rows(&db), want, "a cut at write {cut_at}");
        drop(db);
        assert!(!side(&p, "-wal").exists());
        integrity(&p, &OLD);
        // And it can be re-keyed after all, over the half-written copy.
        if cut_at % 4 == 0 {
            Database::rekey_file(&p, &OLD, &NEW).unwrap();
            assert_eq!(rows(&Database::open_encrypted(&p, &NEW).unwrap()), want);
        }
    }
    assert!(cuts > 5, "only {cuts} cuts");
}

/// Encrypting a plain file where it is, and decrypting it again, cut at every write: the file
/// stays as it was (plain, or under its key) until the converted copy replaces it.
#[test]
fn power_cut_at_every_write_of_encrypting_and_decrypting() {
    let plain = temp("convert-plain");
    {
        let db = Database::create(&plain).unwrap();
        fill(&db, 200);
    }
    let want = rows(&Database::open(&plain).unwrap());
    let sqlite_ok = |p: &Path| {
        let c = Connection::open(p).unwrap();
        let ok: String = c.query_row("PRAGMA integrity_check", [], |r| r.get(0)).unwrap();
        assert_eq!(ok, "ok");
    };
    // Encrypting.
    let mut cuts = 0;
    for cut_at in 0.. {
        let p = temp("convert-run");
        copy_all(&plain, &p);
        if !cut(cut_at, || Database::encrypt_file(&p, &OLD)) {
            assert!(Database::open(&p).is_err());
            assert_eq!(rows(&Database::open_encrypted(&p, &OLD).unwrap()), want);
            integrity(&p, &OLD);
            break;
        }
        cuts += 1;
        assert_eq!(rows(&Database::open_writable(&p).unwrap()), want, "encrypting, a cut at write {cut_at}");
        sqlite_ok(&p);
        if cut_at % 4 == 0 {
            Database::encrypt_file(&p, &OLD).unwrap();
            assert_eq!(rows(&Database::open_encrypted(&p, &OLD).unwrap()), want);
        }
    }
    assert!(cuts > 5, "encrypting: only {cuts} cuts");
    // Decrypting.
    let enc = temp("convert-enc");
    copy_all(&plain, &enc);
    Database::encrypt_file(&enc, &OLD).unwrap();
    let mut cuts = 0;
    for cut_at in 0.. {
        let p = temp("convert-run");
        copy_all(&enc, &p);
        if !cut(cut_at, || Database::decrypt_file(&p, &OLD)) {
            assert_eq!(rows(&Database::open(&p).unwrap()), want);
            sqlite_ok(&p);
            break;
        }
        cuts += 1;
        assert_eq!(rows(&Database::open_writable_encrypted(&p, &OLD).unwrap()), want, "decrypting, a cut at write {cut_at}");
        integrity(&p, &OLD);
    }
    assert!(cuts > 5, "decrypting: only {cuts} cuts");
}

/// The key slots: a save (adding a person) cut at its write leaves the old slots; a re-key of
/// the database and its slots together (`KeySlots::rekey`), cut at every write, always leaves a
/// file the owner's password opens, under the old key with the old slots or the new key with
/// the new ones, and the old recovery key keeps working until the swap.
#[test]
fn power_cut_during_key_slot_changes() {
    let base = temp("slots-base");
    let (mut slots, key, old_recovery) = KeySlots::create(&base, "owner", "owner pass phrase").unwrap();
    {
        let db = Database::create_encrypted(&base, &key).unwrap();
        fill(&db, 60);
    }
    let want = rows(&Database::open_encrypted(&base, &key).unwrap());

    // A save, cut.
    let p = temp("slots-add");
    copy_all(&base, &p);
    let mut s = KeySlots::load(&p).unwrap();
    assert!(cut(0, || s.add_password(&key, "clerk", "clerk pass phrase")));
    let s = KeySlots::load(&p).unwrap();
    assert_eq!(s.list().len(), 2, "the torn save left the old slots");
    assert!(s.unlock_password("clerk pass phrase").is_err());
    assert!(s.unlock_password("owner pass phrase").is_ok());
    slots.add_password(&key, "clerk", "clerk pass phrase").unwrap();
    copy_all(&base, &p);

    // A re-key, cut at every write.
    let (mut cuts, mut finished_by_load) = (0, 0);
    for cut_at in 0.. {
        let p = temp("slots-run");
        copy_all(&base, &p);
        let mut s = KeySlots::load(&p).unwrap();
        let mut new_recovery = String::new();
        let crashed = cut(cut_at, || s.rekey(&p, &key, "owner", "owner pass phrase").map(|r| new_recovery = r));
        let s = KeySlots::load(&p).unwrap();
        assert!(!side(&p, "-keys.next").exists(), "load left a pending -keys.next");
        let k = s.unlock_password("owner pass phrase").unwrap_or_else(|e| panic!("a cut at write {cut_at}: the owner is locked out: {e}"));
        let db = Database::open_writable_encrypted(&p, &k).unwrap_or_else(|e| panic!("a cut at write {cut_at}: the slots' key doesn't open the file: {e}"));
        assert_eq!(rows(&db), want, "a cut at write {cut_at}");
        drop(db);
        integrity(&p, &k);
        let old = Database::open_encrypted(&p, &key).is_ok();
        if !crashed {
            assert!(!old, "the re-key didn't change the key");
            assert!(s.unlock_password("clerk pass phrase").is_err(), "the clerk is gone after a re-key");
            assert!(s.unlock_recovery(&old_recovery).is_err());
            Database::open_encrypted(&p, &s.unlock_recovery(&new_recovery).unwrap()).unwrap();
            break;
        }
        cuts += 1;
        if !old {
            // Cut after the database was swapped: load took the next slots over.
            finished_by_load += 1;
        }
        if old {
            Database::open_encrypted(&p, &s.unlock_recovery(&old_recovery).unwrap()).unwrap_or_else(|e| panic!("a cut at write {cut_at}: the old recovery key: {e}"));
            assert!(s.unlock_password("clerk pass phrase").is_ok());
        }
    }
    assert!(cuts > 5, "only {cuts} cuts");
    assert!(finished_by_load > 0, "no cut landed between the database's swap and the slots'");
}
