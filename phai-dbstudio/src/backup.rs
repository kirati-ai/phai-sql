//! Back Up and Restore, as SSMS's (Tasks > Back Up..., Restore Database...), for a phai-sql file.
//!
//! - **Back up**: phai-sql's `Database::backup_to` - the file as it is at one moment, page by page
//!   (a WAL's changes in it), encrypted with the same key - into a new file; its key slots
//!   (`<file>-keys`) beside it too, so the same people open it; then the copy opened and checked
//!   (`PRAGMA integrity_check`).
//! - **Restore**: the backup checked first (it opens with the connection's password and its
//!   integrity_check is ok); the file must not be open anywhere (opened alone, as Windows lets a
//!   file be only when no one else has it); the file as it is now is not deleted but kept beside
//!   it (`shop.before-restore-20261130-1530.phdb`, with its -wal, -shm, -journal and -keys), then
//!   the backup copied in its place.
//!
//! A server's backup is its own tool's (mysqldump, pg_dump): refused here, with a word saying so.

use std::path::{Path, PathBuf};

use phai_data::{Connection, Kind};
use phai_sql::{Database, KeySlots};

/// What a file beside a database ends with: its WAL, its WAL index, its journal, its key slots.
const BESIDE: [&str; 4] = ["-wal", "-shm", "-journal", "-keys"];

/// `20261130-1530`, this computer's time now.
pub fn stamp() -> String {
    let n = crate::history::now();
    format!("{}-{}", n[..10].replace('-', ""), n[11..16].replace(':', ""))
}

/// Why a connection's database can't be backed up or restored here, or `None` when it can.
pub fn refused(c: &Connection) -> Option<String> {
    (c.kind != Kind::Sqlite).then(|| phai_ui::text::tf("not supported: a {0} server's backup is its own tool's (mysqldump, pg_dump); Export as SQL writes its tables and rows", &[&c.kind.name()]))
}

/// The name a backup of `file` is offered under: `shop-20261130-1530.bak`.
pub fn backup_name(file: &str) -> String {
    let stem = Path::new(file).file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "backup".into());
    format!("{stem}-{}.bak", stamp())
}

/// `path` with `suffix` after its whole name: `shop.phdb-wal`.
fn beside(path: &Path, suffix: &str) -> PathBuf {
    let mut s = path.as_os_str().to_owned();
    s.push(suffix);
    PathBuf::from(s)
}

/// `path` opened to read, with `password` (or its key slots).
fn open_read(path: &Path, password: &str) -> Result<Database, String> {
    let p = path.to_string_lossy();
    match crate::engine::key_for(&p, password)? {
        Some(k) => Database::open_encrypted(path, &k),
        None => Database::open(path),
    }
    .map_err(|e| e.to_string())
}

/// `path` opened with `password` and checked as SQLite checks a file; its tables counted.
pub fn verify(path: &Path, password: &str) -> Result<usize, String> {
    let db = open_read(path, password).map_err(|e| phai_ui::text::tf("{0} could not be opened: {1}", &[&path.display(), &e]))?;
    let said = db.query("PRAGMA integrity_check", &[]).map_err(|e| e.to_string())?;
    let first = match said.rows.first().and_then(|r| r.first()) {
        Some(phai_sql::Value::Text(t)) => t.clone(),
        other => format!("{other:?}"),
    };
    if first != "ok" {
        return Err(phai_ui::text::tf("{0} is damaged: {1}", &[&path.display(), &first]));
    }
    Ok(db.tables().iter().filter(|t| !t.name.starts_with("sqlite_")).count())
}

/// The file `c` names backed up to `dest` (which must not be there yet) and the copy checked:
/// how many tables it has.
pub fn back_up(c: &Connection, dest: &Path) -> Result<usize, String> {
    if let Some(why) = refused(c) {
        return Err(why);
    }
    let src = Path::new(&c.host);
    if dest.exists() {
        return Err(phai_ui::text::tf("{0} is there already: choose another name", &[&dest.display()]));
    }
    let db = open_read(src, &c.password)?;
    db.backup_to(dest).map_err(|e| e.to_string())?;
    drop(db);
    let slots = KeySlots::path_for(src);
    if slots.is_file() {
        std::fs::copy(&slots, KeySlots::path_for(dest)).map_err(|e| e.to_string())?;
    }
    verify(dest, &c.password)
}

/// Whether `path` can be had alone - no program has it open; there is nothing to have when it is
/// not there.
fn alone(path: &Path) -> bool {
    if !path.exists() {
        return true;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        std::fs::OpenOptions::new().read(true).write(true).share_mode(0).open(path).is_ok()
    }
    #[cfg(not(windows))]
    {
        true
    }
}

/// The file `c` names made again from the backup `from`: checked, the file as it is now kept
/// beside it, the backup copied in its place. Where the old file was kept.
pub fn restore(c: &Connection, from: &Path) -> Result<PathBuf, String> {
    if let Some(why) = refused(c) {
        return Err(why);
    }
    let target = PathBuf::from(&c.host);
    if std::fs::canonicalize(&target).ok() == std::fs::canonicalize(from).ok() {
        return Err(phai_ui::text::t("The backup is the file itself").to_string());
    }
    verify(from, &c.password)?;
    for p in std::iter::once(target.clone()).chain(BESIDE[..3].iter().map(|s| beside(&target, s))) {
        if !alone(&p) {
            return Err(phai_ui::text::tf("{0} is open in another program: close it there, then restore", &[&p.display()]));
        }
    }
    // The backup copied first, beside the file: the file is not touched until it is all there.
    let coming = beside(&target, ".restoring");
    let _ = std::fs::remove_file(&coming);
    std::fs::copy(from, &coming).map_err(|e| e.to_string())?;
    let stem = target.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let ext = target.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    let kept = target.with_file_name(format!("{stem}.before-restore-{}{ext}", stamp()));
    if target.exists() {
        if let Err(e) = std::fs::rename(&target, &kept) {
            let _ = std::fs::remove_file(&coming);
            return Err(e.to_string());
        }
    }
    // What was beside the old file goes with it: an old WAL or journal must not be played over
    // the restored file.
    for s in BESIDE {
        let b = beside(&target, s);
        if b.exists() {
            let _ = std::fs::rename(&b, beside(&kept, s));
        }
    }
    if let Err(e) = std::fs::rename(&coming, &target) {
        let _ = std::fs::rename(&kept, &target);
        for s in BESIDE {
            let _ = std::fs::rename(beside(&kept, s), beside(&target, s));
        }
        return Err(e.to_string());
    }
    let slots = KeySlots::path_for(from);
    if slots.is_file() {
        std::fs::copy(&slots, KeySlots::path_for(&target)).map_err(|e| e.to_string())?;
    }
    crate::engine::forget(&c.host);
    Ok(kept)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn conn(path: &Path, password: &str) -> Connection {
        Connection { kind: Kind::Sqlite, host: path.to_string_lossy().to_string(), password: password.into(), ..Default::default() }
    }

    fn rows(c: &Connection) -> Vec<Vec<String>> {
        c.query(None, "SELECT name FROM customer ORDER BY id").unwrap().rows
    }

    /// A file in WAL mode backed up (its WAL's change in the copy), changed, then restored: the
    /// rows as they were, the changed file kept beside it with its WAL. Plain, both files are
    /// checked by SQLite itself; encrypted, by phai-sql's integrity_check, and the copy opens only
    /// with the file's password.
    fn backed_up_changed_and_restored(password: &str) {
        crate::engine::install();
        let dir = std::env::temp_dir().join(format!("phai-dbstudio-backup-{}-{}", password.len(), std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("shop.phdb");
        let c = conn(&file, password);
        c.query(None, "PRAGMA journal_mode=WAL; CREATE TABLE customer (id INTEGER PRIMARY KEY, name TEXT); INSERT INTO customer (name) VALUES ('a'), ('b');").unwrap();
        let bak = dir.join(backup_name(&c.host));
        assert!(bak.file_name().unwrap().to_string_lossy().starts_with("shop-2"), "{bak:?}");
        assert_eq!(back_up(&c, &bak).unwrap(), 1, "one table, checked");
        assert!(back_up(&c, &bak).unwrap_err().contains("there already"));
        if !password.is_empty() {
            assert!(verify(&bak, "wrong").is_err(), "encrypted with the file's key");
        }
        c.query(None, "DELETE FROM customer WHERE name = 'a'; INSERT INTO customer (name) VALUES ('c');").unwrap();
        // A program with the file open: refused, nothing moved.
        {
            let held = std::fs::File::open(&file).unwrap();
            assert!(restore(&c, &bak).unwrap_err().contains("open in another program"));
            drop(held);
        }
        let kept = restore(&c, &bak).unwrap();
        assert_eq!(rows(&c), vec![vec!["a".to_string()], vec!["b".to_string()]], "as it was backed up");
        assert!(kept.file_name().unwrap().to_string_lossy().starts_with("shop.before-restore-2") && kept.extension().unwrap() == "phdb", "{kept:?}");
        let old = rows(&conn(&kept, password));
        assert_eq!(old, vec![vec!["b".to_string()], vec!["c".to_string()]], "the changed file kept, its WAL with it");
        for f in [&file, &kept] {
            if password.is_empty() {
                let ok: String = rusqlite::Connection::open(f).unwrap().query_row("PRAGMA integrity_check", [], |r| r.get(0)).unwrap();
                assert_eq!(ok, "ok", "SQLite on {f:?}");
            }
            assert_eq!(verify(f, password), Ok(1), "{f:?}");
        }
        assert!(restore(&c, &file).unwrap_err().contains("the file itself"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_plain_file_backed_up_and_restored() {
        backed_up_changed_and_restored("");
    }

    #[test]
    fn an_encrypted_file_backed_up_and_restored() {
        backed_up_changed_and_restored("ไผ่");
    }

    #[test]
    fn a_server_is_refused_with_a_word() {
        let c = Connection { kind: Kind::MySql, ..Default::default() };
        let why = back_up(&c, Path::new("x.bak")).unwrap_err();
        assert!(why.starts_with("not supported") && why.contains("mysqldump"), "{why}");
        assert!(restore(&c, Path::new("x.bak")).is_err());
    }
}
