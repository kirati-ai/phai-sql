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

/// One program at a time: fifteen starting at once on a busy computer wait on each other past a
/// scenario's patience.
static ONE_AT_A_TIME: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// The program run on `db` with `args`; it must end 0 (the scenario got through).
fn run(dir: &Path, db: &Path, args: &[&str]) {
    run_with(dir, db, args, &[]);
}

/// [`run`], with these in its environment too.
fn run_with(dir: &Path, db: &Path, args: &[&str], vars: &[(&str, &str)]) {
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let out = Command::new(env!("CARGO_BIN_EXE_phai-dbstudio")).arg(db).args(args).env("PHAI_DBSTUDIO_SETTINGS", dir).envs(vars.iter().copied()).output().unwrap();
    assert!(out.status.success(), "{:?}: {}", out.status.code(), String::from_utf8_lossy(&out.stderr));
    // The scenario ran to its end: the program did not just close before it.
    if let Some(name) = args.iter().position(|a| *a == "--selftest").and_then(|i| args.get(i + 1)) {
        let said = String::from_utf8_lossy(&out.stderr);
        assert!(said.contains(&format!("selftest {name}: done")), "the program ended before scenario {name} did: {said}");
    }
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

/// The program run on `db` with `args` and `PHAI_FILE_ANSWERS` (the files its dialogs choose);
/// it must end 0.
fn run_answering(dir: &Path, db: &Path, args: &[&str], files: &[&Path]) {
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let answers = files.iter().map(|p| p.display().to_string()).collect::<Vec<_>>().join("|");
    let out = Command::new(env!("CARGO_BIN_EXE_phai-dbstudio")).arg(db).args(args).env("PHAI_DBSTUDIO_SETTINGS", dir).env("PHAI_FILE_ANSWERS", answers).output().unwrap();
    assert!(out.status.success(), "{:?}: {}", out.status.code(), String::from_utf8_lossy(&out.stderr));
}

fn columns(db: &Path, table: &str) -> Vec<String> {
    let c = rusqlite::Connection::open(db).unwrap();
    let v = c.prepare(&format!("SELECT name FROM pragma_table_info('{table}')")).unwrap().query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect();
    v
}

fn tables(db: &Path) -> Vec<String> {
    let c = rusqlite::Connection::open(db).unwrap();
    let v = c.prepare("SELECT name FROM sqlite_schema WHERE type = 'table' ORDER BY name").unwrap().query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect();
    v
}

fn count(db: &Path, sql: &str) -> i64 {
    rusqlite::Connection::open(db).unwrap().query_row(sql, [], |r| r.get(0)).unwrap()
}

/// Drop Column: No leaves it; Yes drops it, the other columns' values kept.
#[test]
fn a_fields_drop_column_asks_then_drops() {
    let (dir, db) = scratch("field-drop");
    run(&dir, &db, &["--select", "customer.phone", "--selftest", "field_drop"]);
    assert_eq!(columns(&db, "customer"), ["id", "name"]);
    assert_eq!(count(&db, "SELECT count(*) FROM customer WHERE name IN ('a', 'b', 'Narin')"), 3);
    assert_eq!(sqlite_says(&db), "ok");
    let _ = std::fs::remove_dir_all(dir);
}

/// A default given on the Change tab: the table made anew (asked first - No, then Yes), its rows
/// kept, the new default in force.
#[test]
fn a_fields_change_tab_gives_a_default() {
    let (dir, db) = scratch("field-default");
    run(&dir, &db, &["--select", "customer.phone", "--selftest", "field_default"]);
    assert_eq!(columns(&db, "customer"), ["id", "name", "phone"]);
    assert_eq!(count(&db, "SELECT count(*) FROM customer"), 3);
    let c = rusqlite::Connection::open(&db).unwrap();
    c.execute("INSERT INTO customer (name) VALUES ('d')", []).unwrap();
    let phone: String = c.query_row("SELECT phone FROM customer WHERE name = 'd'", [], |r| r.get(0)).unwrap();
    assert_eq!(phone, "-");
    drop(c);
    assert_eq!(sqlite_says(&db), "ok");
    let _ = std::fs::remove_dir_all(dir);
}

/// The Values tab: each value of the column and how many rows hold it.
#[test]
fn a_fields_values_tab_counts_them() {
    let (dir, db) = scratch("field-values");
    run(&dir, &db, &["--select", "customer.phone", "--selftest", "field_values"]);
    let _ = std::fs::remove_dir_all(dir);
}

/// The right side follows what the explorer has chosen: a table, a field, the database, a view.
#[test]
fn the_right_side_follows_the_explorer() {
    let (dir, db) = scratch("sidebar");
    rusqlite::Connection::open(&db).unwrap().execute_batch("CREATE VIEW lucky AS SELECT name AS who FROM customer WHERE phone IS NOT NULL").unwrap();
    run(&dir, &db, &["--selftest", "sidebar"]);
    let _ = std::fs::remove_dir_all(dir);
}

/// Search: a value alone, then a number, then IS NULL.
#[test]
fn search_finds_rows() {
    let (dir, db) = scratch("search");
    run(&dir, &db, &["--select", "customer", "--tab", "3", "--selftest", "search"]);
    let _ = std::fs::remove_dir_all(dir);
}

/// Insert: a row typed into the form and Go.
#[test]
fn insert_adds_a_row() {
    let (dir, db) = scratch("insert");
    run(&dir, &db, &["--select", "customer", "--tab", "4", "--selftest", "insert"]);
    assert_eq!(count(&db, "SELECT count(*) FROM customer WHERE name = 'Ploy' AND phone = '099'"), 1);
    assert_eq!(sqlite_says(&db), "ok");
    let _ = std::fs::remove_dir_all(dir);
}

/// Browse's paging: the buttons under the table, and the rows a page.
#[test]
fn browse_pages_through_a_table() {
    let (dir, db) = scratch("paging");
    rusqlite::Connection::open(&db).unwrap().execute_batch("CREATE TABLE sale (id INTEGER PRIMARY KEY, qty INTEGER); WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 60) INSERT INTO sale SELECT i, i * 2 FROM n;").unwrap();
    run(&dir, &db, &["--select", "sale", "--selftest", "paging"]);
    let _ = std::fs::remove_dir_all(dir);
}

/// Operations: copy with rows, rename, check, empty (No, then Yes), delete.
#[test]
fn operations_copy_rename_empty_and_delete() {
    let (dir, db) = scratch("operations");
    run(&dir, &db, &["--select", "customer", "--tab", "7", "--selftest", "operations"]);
    assert_eq!(tables(&db), ["customer2"]);
    assert_eq!(count(&db, "SELECT count(*) FROM customer2"), 3);
    assert_eq!(sqlite_says(&db), "ok");
    let _ = std::fs::remove_dir_all(dir);
}

/// Export (CSV, SQL) and Import (a CSV, a SQL file) on a table's tabs.
#[test]
fn a_table_exported_and_imported() {
    let (dir, db) = scratch("export-import");
    let (csv, sql, csv_in, sql_in) = (dir.join("out.csv"), dir.join("out.sql"), dir.join("new.csv"), dir.join("in.sql"));
    std::fs::write(&csv_in, "name,phone\nPloy,09\nDao,\n").unwrap();
    std::fs::write(&sql_in, "CREATE TABLE extra (x INTEGER); INSERT INTO extra VALUES (7);").unwrap();
    run_answering(&dir, &db, &["--select", "customer", "--tab", "5", "--selftest", "export_import"], &[&csv, &sql, &csv_in, &sql_in]);
    let out = std::fs::read_to_string(&csv).unwrap();
    // A BOM first, so Excel reads Thai as UTF-8.
    assert!(out.trim_start_matches(char::from_u32(0xFEFF).unwrap()).starts_with("id,name,phone"), "{out}");
    assert!(out.contains("Narin"), "{out}");
    let dump = std::fs::read_to_string(&sql).unwrap();
    assert!(dump.contains("CREATE TABLE") && dump.contains("Narin"), "{dump}");
    assert_eq!(count(&db, "SELECT count(*) FROM customer"), 5);
    assert_eq!(count(&db, "SELECT count(*) FROM customer WHERE name = 'Dao' AND phone IS NULL"), 1);
    assert_eq!(count(&db, "SELECT x FROM extra"), 7);
    // The SQL exported makes the table again, in a new file.
    let again = dir.join("again.db");
    rusqlite::Connection::open(&again).unwrap().execute_batch(&dump).unwrap();
    assert_eq!(count(&again, "SELECT count(*) FROM customer"), 3);
    assert_eq!(sqlite_says(&db), "ok");
    let _ = std::fs::remove_dir_all(dir);
}

/// A database's tabs: SQL, Structure, Export, Import, Check, and Encryption both ways.
#[test]
fn a_databases_tabs_and_its_encryption() {
    let (dir, db) = scratch("database");
    let (all, sql_in) = (dir.join("all.sql"), dir.join("in.sql"));
    std::fs::write(&sql_in, "CREATE TABLE extra (x INTEGER); INSERT INTO extra VALUES (7);").unwrap();
    run_answering(&dir, &db, &["--select", ".", "--selftest", "database"], &[&all, &sql_in]);
    let dump = std::fs::read_to_string(&all).unwrap();
    assert!(dump.contains("note") && dump.contains("customer"), "{dump}");
    // Plain again after Remove Encryption, everything in it.
    assert_eq!(tables(&db), ["customer", "extra", "note"]);
    assert_eq!(count(&db, "SELECT count(*) FROM customer"), 3);
    assert_eq!(sqlite_says(&db), "ok");
    let _ = std::fs::remove_dir_all(dir);
}

/// The Structure tab, edited in place: rename, add, index, default (the table made anew), remove.
#[test]
fn the_structure_tab_changes_the_table_in_place() {
    let (dir, db) = scratch("structure");
    run(&dir, &db, &["--select", "customer", "--tab", "1", "--selftest", "structure"]);
    assert_eq!(columns(&db, "customer"), ["id", "name", "mobile"]);
    let c = rusqlite::Connection::open(&db).unwrap();
    let phones: Vec<Option<String>> = c.prepare("SELECT mobile FROM customer ORDER BY id").unwrap().query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect();
    assert_eq!(phones, [Some("1".to_string()), Some("2".to_string()), None]);
    drop(c);
    assert_eq!(count(&db, "SELECT count(*) FROM pragma_index_list('customer') AS l, pragma_index_info(l.name) AS i WHERE i.name = 'name'"), 1);
    assert_eq!(sqlite_says(&db), "ok");
    let _ = std::fs::remove_dir_all(dir);
}

/// The database's tables: a double-click and the right-click menu.
#[test]
fn the_databases_tables_open_by_double_click_and_menu() {
    let (dir, db) = scratch("db-tables");
    rusqlite::Connection::open(&db).unwrap().execute_batch("CREATE TABLE orders (id INTEGER PRIMARY KEY, n INTEGER); INSERT INTO orders (n) VALUES (1), (2); CREATE TABLE product (id INTEGER PRIMARY KEY);").unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_phai-dbstudio"))
        .arg(&db)
        .args(["--select", ".", "--selftest", "db_tables"])
        .env("PHAI_DBSTUDIO_SETTINGS", &dir)
        .env("PHAI_MENU_ANSWERS", "Structure|Search|Insert|Empty the Table...|Delete the Table...")
        .output()
        .unwrap();
    assert!(out.status.success(), "{:?}: {}", out.status.code(), String::from_utf8_lossy(&out.stderr));
    assert_eq!(tables(&db), ["customer", "orders"]);
    assert_eq!(count(&db, "SELECT count(*) FROM orders"), 0);
    assert_eq!(sqlite_says(&db), "ok");
    let _ = std::fs::remove_dir_all(dir);
}

/// A field's Values tab, paged as Browse is.
#[test]
fn a_fields_values_are_paged() {
    let (dir, db) = scratch("values-paging");
    rusqlite::Connection::open(&db).unwrap().execute_batch("CREATE TABLE sale (id INTEGER PRIMARY KEY, qty INTEGER); WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 60) INSERT INTO sale SELECT i, i * 2 FROM n;").unwrap();
    run(&dir, &db, &["--select", "sale.qty", "--selftest", "values_paging"]);
    let _ = std::fs::remove_dir_all(dir);
}

/// The table's SQL tab as phpMyAdmin's: its fields beside the box and put in at the caret, the
/// statements to start from, Clear, Format, then Go.
#[test]
fn the_sql_tab_writes_with_the_tables_fields() {
    let (dir, db) = scratch("sql-tab");
    run(&dir, &db, &["--select", "customer", "--selftest", "sql_tab"]);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Script Table as and the explorer's indexes and triggers: a table scripted into Query windows,
/// an index's own statement, a trigger deleted from the explorer's menu.
#[test]
fn a_table_scripted_and_its_indexes_and_triggers() {
    let (dir, db) = scratch("script-as");
    rusqlite::Connection::open(&db).unwrap().execute_batch("CREATE INDEX ix_customer_name ON customer (name); CREATE TABLE log (what TEXT); CREATE TRIGGER customer_added AFTER INSERT ON customer BEGIN INSERT INTO log VALUES (new.name); END;").unwrap();
    let answers = "Script as CREATE To New Query|CREATE To New Query|INSERT To New Query|Script as CREATE To New Query|Delete...";
    run_with(&dir, &db, &["--select", "customer", "--selftest", "script_as"], &[("PHAI_MENU_ANSWERS", answers)]);
    let c = rusqlite::Connection::open(&db).unwrap();
    let left: i64 = c.query_row("SELECT count(*) FROM sqlite_master WHERE type = 'trigger'", [], |r| r.get(0)).unwrap();
    assert_eq!(left, 0, "the trigger deleted");
    drop(c);
    assert_eq!(sqlite_says(&db), "ok");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The database diagram: its boxes and line, a box dragged, the diagram saved as a PNG and laid
/// out again.
#[test]
fn a_database_diagram_drawn_dragged_and_saved() {
    let (dir, db) = scratch("diagram");
    rusqlite::Connection::open(&db).unwrap().execute_batch("CREATE TABLE orders (id INTEGER PRIMARY KEY, customer_id INTEGER REFERENCES customer (id), total REAL);").unwrap();
    let png = dir.join("diagram.png");
    run_with(&dir, &db, &["--select", "customer", "--selftest", "diagram"], &[("PHAI_FILE_ANSWERS", png.to_str().unwrap())]);
    let bytes = std::fs::read(&png).unwrap();
    assert!(bytes.starts_with(&[0x89, b'P', b'N', b'G']) && bytes.len() > 1000, "a PNG of the diagram, {} bytes", bytes.len());
    let _ = std::fs::remove_dir_all(&dir);
}

/// Back Up and Restore: the file backed up, its rows deleted, restored - the rows back, the file
/// as it was before the restore kept beside it, both whole for SQLite.
#[test]
fn a_file_backed_up_and_restored() {
    let (dir, db) = scratch("backup");
    let bak = dir.join("shop.bak");
    let answers = format!("{}|{}", bak.display(), bak.display());
    run_with(&dir, &db, &["--select", "customer", "--selftest", "backup"], &[("PHAI_FILE_ANSWERS", answers.as_str())]);
    let count = |f: &Path| -> i64 { rusqlite::Connection::open(f).unwrap().query_row("SELECT count(*) FROM customer", [], |r| r.get(0)).unwrap() };
    assert_eq!(count(&db), 3, "the rows back");
    let kept: Vec<PathBuf> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().path()).filter(|p| p.file_name().unwrap().to_string_lossy().starts_with("shop.before-restore-")).collect();
    assert_eq!(kept.len(), 1, "{kept:?}");
    assert_eq!(count(&kept[0]), 0, "the file as it was before the restore");
    for f in [&db, &kept[0], &bak] {
        assert_eq!(sqlite_says(f), "ok", "{f:?}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// History: the queries run remembered, found by a word, one used again.
#[test]
fn queries_run_are_remembered() {
    let (dir, db) = scratch("history");
    run(&dir, &db, &["--select", "customer", "--selftest", "history"]);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Tools > Options, as SSMS's: settings chosen in its pages, taken at once (the menus in Thai,
/// Select Top's number, the results' font, results as comma-delimited text) and kept in
/// settings.txt for the next run.
#[test]
fn options_are_chosen_taken_and_kept() {
    let (dir, db) = scratch("options");
    run(&dir, &db, &["--select", "customer", "--selftest", "options"]);
    let kept = std::fs::read_to_string(dir.join("settings.txt")).unwrap();
    for line in ["option.thai = true", "option.select_top = 7", "option.text_format = comma", "option.to_text = true", "option.grid_font = Consolas", "option.result_rows = 2"] {
        assert!(kept.lines().any(|l| l == line), "{line} not in {kept:?}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Help > About, and Tools > Options' colour theme and colours: dark, a keyword's colour from the
/// colour box, Thai - taken by the windows open, kept by one opened afterwards and in settings.txt.
#[test]
fn the_dark_theme_and_a_colour_are_taken_by_every_window() {
    let (dir, db) = scratch("theme");
    run_with(&dir, &db, &["--select", "customer", "--selftest", "theme"], &[("PHAI_COLOR_ANSWERS", "#FF8800")]);
    let kept = std::fs::read_to_string(dir.join("settings.txt")).unwrap();
    for line in ["option.theme = 2", "option.color.code-keyword = #ff8800", "option.color.accent = ", "option.thai = true"] {
        assert!(kept.lines().any(|l| l.trim_end() == line.trim_end()), "{line} not in {kept:?}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Help > SQL Lessons: the guide's pages made and shown, a page's Try it button running its
/// example, an answer checked wrong then right, a plan before and after an index, the practice data
/// made again. The practice file passes SQLite's integrity_check and the page reached is remembered.
#[test]
fn the_sql_lessons_are_run_checked_and_reset() {
    let (dir, db) = scratch("lessons");
    run(&dir, &db, &["--select", "customer", "--selftest", "lessons"]);
    let practice = dir.join("lessons").join("practice.phdb");
    assert_eq!(sqlite_says(&practice), "ok");
    let n: i64 = rusqlite::Connection::open(&practice).unwrap().query_row("SELECT count(*) FROM order_item", [], |r| r.get(0)).unwrap();
    assert_eq!(n, 28, "the practice data as it starts");
    let kept = std::fs::read_to_string(dir.join("settings.txt")).unwrap();
    assert!(kept.lines().any(|l| l == "lesson = 18"), "{kept:?}");
    for page in ["index.html", "start.html", "practice-data.html", "lesson-01.html", "lesson-18.html", "practice-diagram.png"] {
        assert!(dir.join("lessons").join("guide").join(page).is_file(), "the guide's {page}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}
