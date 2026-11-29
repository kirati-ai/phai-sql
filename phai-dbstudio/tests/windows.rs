//! Phai Database Studio's real windows, driven by its `--selftest` scenarios (src/selftest.rs):
//! the program runs on a scratch file, its windows typed into and clicked by messages (no mouse,
//! no keyboard, no window taking the foreground), and afterwards the file is checked - by SQLite
//! itself where it can read it, by phai-sql's key slots where it is encrypted.

use std::path::{Path, PathBuf};
use std::process::Command;

/// A scratch folder with `shop.phdb` in it (customers a, b and Narin, Narin without a phone).
fn scratch(name: &str) -> (PathBuf, PathBuf) {
    let dir = std::env::temp_dir().join(format!("phai-dbstudio-windows-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let db = dir.join("shop.phdb");
    let c = rusqlite::Connection::open(&db).unwrap();
    c.execute_batch("CREATE TABLE customer (id INTEGER PRIMARY KEY, name TEXT NOT NULL, phone TEXT); INSERT INTO customer (name, phone) VALUES ('a', '1'), ('b', '2'), ('Narin', NULL);").unwrap();
    (dir, db)
}

/// The program run on `db` with `args`; it must end 0 (the scenario got through).
fn run(dir: &Path, db: &Path, args: &[&str]) {
    let out = Command::new(env!("CARGO_BIN_EXE_phai-dbstudio")).arg(db).args(args).env("PHAI_DBSTUDIO_SETTINGS", dir).output().unwrap();
    assert!(out.status.success(), "{:?}: {}", out.status.code(), String::from_utf8_lossy(&out.stderr));
}

fn sqlite_says(db: &Path) -> String {
    rusqlite::Connection::open(db).unwrap().query_row("PRAGMA integrity_check", [], |r| r.get(0)).unwrap()
}

/// The Table Designer: a new table typed in and saved with Save, then closed with Close.
#[test]
fn the_table_designer_makes_a_table() {
    let (dir, db) = scratch("designer");
    run(&dir, &db, &["--new-table", "--selftest", "designer"]);
    let c = rusqlite::Connection::open(&db).unwrap();
    let cols: Vec<String> = c.prepare("SELECT name FROM pragma_table_info('items')").unwrap().query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect();
    assert_eq!(cols, ["id", "title"]);
    drop(c);
    assert_eq!(sqlite_says(&db), "ok");
    let _ = std::fs::remove_dir_all(dir);
}

/// Edit Rows: a cell changed and saved, a row added and saved, the window closed.
#[test]
fn edit_rows_saves_a_change_and_a_new_row() {
    let (dir, db) = scratch("rows");
    run(&dir, &db, &["--rows", "customer", "--selftest", "rows"]);
    let c = rusqlite::Connection::open(&db).unwrap();
    let rows: Vec<(i64, String, Option<String>)> = c.prepare("SELECT id, name, phone FROM customer ORDER BY id").unwrap().query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).unwrap().map(Result::unwrap).collect();
    assert_eq!(rows[0].1, "สมชาย ใจดี");
    assert_eq!(rows[3], (4, "Ploy".to_string(), Some("02-555-0000".to_string())));
    assert_eq!(rows.len(), 4);
    drop(c);
    assert_eq!(sqlite_says(&db), "ok");
    let _ = std::fs::remove_dir_all(dir);
}

/// The Query window: a query run as it opens, then another typed and run from the menu.
#[test]
fn the_query_window_runs_what_is_typed() {
    let (dir, db) = scratch("query");
    run(&dir, &db, &["--query", "SELECT count(*) FROM customer", "--selftest", "query"]);
    assert_eq!(sqlite_says(&db), "ok");
    let _ = std::fs::remove_dir_all(dir);
}

/// A field chosen in the explorer: its Change tab renames it, and Save keeps the rows.
#[test]
fn a_fields_change_tab_renames_it() {
    let (dir, db) = scratch("field");
    run(&dir, &db, &["--select", "customer.phone", "--selftest", "field"]);
    let c = rusqlite::Connection::open(&db).unwrap();
    let cols: Vec<String> = c.prepare("SELECT name FROM pragma_table_info('customer')").unwrap().query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect();
    assert_eq!(cols, ["id", "name", "mobile"]);
    let phones: Vec<Option<String>> = c.prepare("SELECT mobile FROM customer ORDER BY id").unwrap().query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect();
    assert_eq!(phones, [Some("1".to_string()), Some("2".to_string()), None]);
    drop(c);
    assert_eq!(sqlite_says(&db), "ok");
    let _ = std::fs::remove_dir_all(dir);
}

/// Key Slots: a plain file put under key slots by its first person, the recovery key kept, a
/// second person added - then each password, and the recovery key, open the file; nothing else
/// does.
#[test]
fn key_slots_are_set_up_and_a_person_added() {
    let (dir, db) = scratch("keys");
    let out = dir.join("recovery.txt");
    run(&dir, &db, &["--keys", "--selftest", "keys", "--selftest-out", out.to_str().unwrap()]);
    let slots = phai_sql::KeySlots::load(&db).unwrap();
    let names: Vec<String> = slots.list().into_iter().map(|s| s.name).collect();
    assert_eq!(names, ["somchai", "recovery key", "malee"]);
    let key = slots.unlock_password("second-pass-2").unwrap();
    assert!(slots.unlock_password("wrong-password").is_err());
    let recovery = std::fs::read_to_string(&out).unwrap();
    assert!(slots.unlock_recovery(&recovery).is_ok(), "the key shown opens the file");
    let file = phai_sql::Database::open_encrypted(&db, &key).unwrap();
    assert_eq!(file.query("SELECT count(*) FROM customer", &[]).unwrap().rows[0][0], phai_sql::Value::Integer(3));
    drop(file);
    // SQLite can't read it without the key; decrypted with it, SQLite finds it sound.
    assert!(rusqlite::Connection::open(&db).unwrap().query_row("SELECT count(*) FROM customer", [], |r| r.get::<_, i64>(0)).is_err());
    phai_sql::Database::decrypt_file(&db, &key).unwrap();
    assert_eq!(sqlite_says(&db), "ok");
    let _ = std::fs::remove_dir_all(dir);
}
