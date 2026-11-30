//! `phai-dbstudio <file> --selftest <scenario> [--selftest-out <file>]`: the real windows driven
//! as a person would use them - text typed into a field, a cell changed, a button or a menu item
//! clicked - by messages sent to the controls, found by their form ids, from a thread of its own.
//! Nothing touches the mouse or keyboard (phai-ui's quiet mode: the windows show without taking
//! the foreground and ignore real input). The program ends 0 when the scenario got through, else
//! with a line on stderr saying where it stopped. tests/windows.rs runs each scenario and checks
//! the file afterwards with SQLite.
//!
//! Scenarios (each with the program started on a file and the option that opens the window):
//! - `designer` (`--new-table`): a table named, a column added and named, Save, Close.
//! - `rows` (`--rows customer`): a cell changed and Save; a row added, filled, Save; Close.
//! - `query` (`--query ...`): the result read; new SQL typed and Query > Run; the result read.
//! - `field` (`--select customer.phone`): the field's Change tab - renamed to mobile, Save.
//! - `field_drop` (`--select customer.phone`): Drop Column - No first (nothing happens), then Yes.
//! - `field_default` (`--select customer.phone`): a default given; the table made anew - No
//!   first, then Yes.
//! - `field_values` (`--select customer.phone`): the Values tab counts each value.
//! - `sidebar`: the explorer clicked - a table, a field, another field, the database, a view, the
//!   table again - and the right side follows each: the table's tabs, the field's, the
//!   database's, the view's (Insert greyed).
//! - `search` (`--select customer --tab 3`): a value alone (contains / equals), IS NULL, Clear.
//! - `insert` (`--select customer --tab 4`): a row typed and Go.
//! - `paging` (`--select sale`, 60 rows): next, last, previous, first, 50 rows a page.
//! - `operations` (`--select customer --tab 7`): copy with rows, rename, check, empty (No, then
//!   Yes), delete.
//! - `export_import` (`--select customer --tab 5`, PHAI_FILE_ANSWERS): CSV and SQL out, a CSV
//!   and a SQL file in.
//! - `database` (`--select .`, PHAI_FILE_ANSWERS): the database's SQL, Structure, Export, Import,
//!   Check, then Encryption - two keys not the same refused, a key given twice encrypts the file,
//!   Remove Encryption (No, then Yes) decrypts it.
//!
//! - `structure` (`--select customer --tab 1`): the Structure tab edited in place - a column
//!   renamed, one added, an index added, a default given (the table made anew, asked first), a
//!   column removed - each saved.
//! - `db_tables` (`--select .`, PHAI_MENU_ANSWERS): the database's tables - a double-click opens
//!   one on Browse; its right-click menu opens Structure, Search, Insert, and empties and deletes.
//! - `values_paging` (`--select sale.qty`, 60 values): the Values tab's pages.
//!
//! A question box is answered as a person answers it (Yes or No, posted to it); a file dialog by
//! PHAI_FILE_ANSWERS (phai-ui's quiet mode).
//! - `keys` (`--keys`): Set Up Key Slots, a person typed, the recovery key kept (written to the
//!   `--selftest-out` file), the slots listed; a second person added; Close.

use std::time::{Duration, Instant};

use phai_ui::win;
use windows::core::BOOL;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging as wm;

/// The scenario asked for on the command line, if any: phai-ui is put in quiet mode before the
/// first window shows, and the driver starts.
pub fn start() {
    let args: Vec<String> = std::env::args().collect();
    let Some(name) = args.iter().position(|a| a == "--selftest").and_then(|i| args.get(i + 1)).cloned() else { return };
    // Before any other thread runs.
    std::env::set_var("PHAI_QUIET", "1");
    let out = args.iter().position(|a| a == "--selftest-out").and_then(|i| args.get(i + 1)).cloned();
    std::thread::spawn(move || {
        let r = match name.as_str() {
            "designer" => designer(),
            "rows" => rows(),
            "query" => query(),
            "keys" => keys(out.as_deref()),
            "field" => field(),
            "field_drop" => field_drop(),
            "field_default" => field_default(),
            "field_values" => field_values(),
            "sidebar" => sidebar(),
            "search" => search(),
            "insert" => insert(),
            "paging" => paging(),
            "operations" => operations(),
            "export_import" => export_import(),
            "database" => database(),
            "structure" => structure(),
            "db_tables" => db_tables(),
            "values_paging" => values_paging(),
            "sql_tab" => sql_tab(),
            "history" => history(),
            "script_as" => script_as(),
            "diagram" => diagram(),
            "backup" => backup(),
            "options" => options(),
            "theme" => theme(),
            "lessons" => lessons(),
            "lessons_picture" => lessons_picture(),
            "guide_pictures" => guide_pictures(),
            other => Err(format!("no scenario {other}")),
        };
        match r {
            Ok(()) => {
                // Said, so a program that ended before its scenario did is not taken for one
                // that passed (tests/windows.rs looks for it).
                eprintln!("selftest {name}: done");
                // The main window closed as a person closes it; the program ends on its own.
                if let Ok(main) = window("Phai Database Studio") {
                    post_close(main);
                }
                std::thread::sleep(Duration::from_secs(10));
                eprintln!("selftest: the program did not end after its window closed");
                std::process::exit(4);
            }
            Err(e) => {
                eprintln!("selftest {name}: {e}");
                std::process::exit(3);
            }
        }
    });
}

const WAIT: Duration = Duration::from_secs(20);

fn wait_until<T>(what: &str, mut f: impl FnMut() -> Option<T>) -> Result<T, String> {
    let began = Instant::now();
    loop {
        if let Some(v) = f() {
            return Ok(v);
        }
        if began.elapsed() > WAIT {
            return Err(format!("waited {}s for {what}", WAIT.as_secs()));
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// A shown window of this program whose title has `words`.
fn find_window(words: &str) -> Option<HWND> {
    struct Find<'a>(&'a str, Option<HWND>);
    unsafe extern "system" fn each(h: HWND, l: LPARAM) -> BOOL {
        let find = unsafe { &mut *(l.0 as *mut Find) };
        let mut pid = 0u32;
        unsafe {
            wm::GetWindowThreadProcessId(h, Some(&mut pid));
        }
        if pid == std::process::id() && unsafe { wm::IsWindowVisible(h) }.as_bool() && win::text_of(h).contains(find.0) {
            find.1 = Some(h);
            return false.into();
        }
        true.into()
    }
    let mut find = Find(words, None);
    unsafe {
        let _ = wm::EnumWindows(Some(each), LPARAM(&mut find as *mut Find as isize));
    }
    find.1
}

fn window(words: &str) -> Result<HWND, String> {
    wait_until(&format!("a window titled \"{words}\""), || find_window(words))
}

fn gone(words: &str) -> Result<(), String> {
    wait_until(&format!("the window \"{words}\" to close"), || find_window(words).is_none().then_some(()))
}

fn ctl(form: HWND, id: &str) -> Result<HWND, String> {
    wait_until(&format!("control {id}"), || win::control_by_id(form, id))
}

/// Typed into a field: its text set (the field tells its window it changed, as typing does).
fn type_into(form: HWND, id: &str, text: &str) -> Result<(), String> {
    let h = ctl(form, id)?;
    let w = win::wide(text);
    unsafe {
        wm::SendMessageW(h, wm::WM_SETTEXT, Some(WPARAM(0)), Some(LPARAM(w.as_ptr() as isize)));
    }
    Ok(())
}

/// A click on a button: the BN_CLICKED its window gets from one, posted - a click that opens a
/// dialog returns at once, as it does for a person.
fn click(form: HWND, id: &str) -> Result<(), String> {
    let h = ctl(form, id)?;
    if !unsafe { windows::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled(h) }.as_bool() {
        return Err(format!("{id} is greyed"));
    }
    let cid = unsafe { wm::GetDlgCtrlID(h) } as usize;
    let parent = unsafe { wm::GetParent(h) }.map_err(|e| e.to_string())?;
    unsafe { wm::PostMessageW(Some(parent), wm::WM_COMMAND, WPARAM(cid), LPARAM(h.0 as isize)) }.map_err(|e| e.to_string())
}

/// A menu item clicked, by its label.
fn menu(form: HWND, label: &str) -> Result<(), String> {
    let id = win::menu_command(form, label).ok_or_else(|| format!("no menu item {label}"))?;
    unsafe { wm::PostMessageW(Some(form), wm::WM_COMMAND, WPARAM(id as usize), LPARAM(0)) }.map_err(|e| e.to_string())
}

fn post_close(h: HWND) {
    unsafe {
        let _ = wm::PostMessageW(Some(h), wm::WM_CLOSE, WPARAM(0), LPARAM(0));
    }
}

fn status(form: HWND) -> Result<String, String> {
    let h = ctl(form, "status")?;
    let mut buf = vec![0u16; 512];
    // SB_GETTEXTW, part 0.
    let n = unsafe { wm::SendMessageW(h, 0x040D, Some(WPARAM(0)), Some(LPARAM(buf.as_mut_ptr() as isize))) }.0 as usize & 0xFFFF;
    Ok(String::from_utf16_lossy(&buf[..n.min(512)]))
}

fn wait_status(form: HWND, starts: &str) -> Result<String, String> {
    wait_until(&format!("the status bar to say \"{starts}...\""), || status(form).ok().filter(|s| s.starts_with(starts))).map_err(|e| format!("{e} (it says \"{}\")", status(form).unwrap_or_default()))
}

fn cell(form: HWND, grid: &str, row: usize, col: usize) -> Result<String, String> {
    Ok(phai_ui::grid::cell(ctl(form, grid)?, row, col))
}

fn set_cell(form: HWND, grid: &str, row: usize, col: usize, text: &str) -> Result<(), String> {
    phai_ui::grid::set_cell(ctl(form, grid)?, row, col, text);
    Ok(())
}

fn designer() -> Result<(), String> {
    let w = window("Table Designer")?;
    type_into(w, "table_name", "items")?;
    click(w, "add_column")?;
    let grid = ctl(w, "columns")?;
    wait_until("the new column's row", || (phai_ui::ctl::Grid(grid).rows_count() == 2).then_some(()))?;
    set_cell(w, "columns", 1, 0, "title")?;
    // The edit of a cell tells the window as typing in it does.
    type_into(w, "table_name", "items")?;
    wait_status(w, "1 statement")?;
    click(w, "save")?;
    wait_status(w, "Saved items")?;
    click(w, "close")?;
    gone("Table Designer")
}

fn rows() -> Result<(), String> {
    let w = window("customer")?;
    wait_until("the rows", || cell(w, "rows", 0, 1).ok().filter(|s| !s.is_empty()))?;
    set_cell(w, "rows", 0, 1, "สมชาย ใจดี")?;
    menu(w, "Save")?;
    wait_status(w, "Saved: 1")?;
    menu(w, "Add Row")?;
    let grid = ctl(w, "rows")?;
    let n = wait_until("the new row", || {
        let n = phai_ui::ctl::Grid(grid).rows_count();
        (n == 4).then_some(n)
    })?;
    set_cell(w, "rows", n - 1, 1, "Ploy")?;
    set_cell(w, "rows", n - 1, 2, "02-555-0000")?;
    menu(w, "Save")?;
    wait_status(w, "Saved: 1")?;
    menu(w, "Close")?;
    gone("customer")
}

fn query() -> Result<(), String> {
    let w = window("Query")?;
    wait_until("the first result", || cell(w, "results", 0, 0).ok().filter(|s| s == "3"))?;
    type_into(w, "sql", "SELECT name FROM customer WHERE phone IS NULL")?;
    menu(w, "Run")?;
    wait_until("the second result", || cell(w, "results", 0, 0).ok().filter(|s| s == "Narin"))?;
    menu(w, "Close")?;
    gone("Query")
}

fn keys(out: Option<&str>) -> Result<(), String> {
    let w = window("Key Slots")?;
    click(w, "set_up")?;
    let p = window("Person")?;
    type_into(p, "person", "somchai")?;
    type_into(p, "password", "first-pass-1")?;
    type_into(p, "again", "first-pass-1")?;
    click(p, "ok")?;
    let r = window("Recovery Key")?;
    let key = wait_until("the recovery key", || ctl(r, "key_text").ok().map(win::text_of).filter(|k| !k.is_empty()))?;
    if let Some(out) = out {
        std::fs::write(out, &key).map_err(|e| e.to_string())?;
    }
    if click(r, "ok").is_ok() {
        return Err("OK worked before the key was said to be kept".into());
    }
    phai_ui::ctl::CheckBox(ctl(r, "kept")?).set_checked(true);
    click(r, "kept")?;
    wait_until("OK to be clickable", || ctl(r, "ok").ok().filter(|h| unsafe { windows::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled(*h) }.as_bool()))?;
    click(r, "ok")?;
    gone("Recovery Key")?;
    let slots = ctl(w, "slots")?;
    wait_until("two slots listed", || (phai_ui::ctl::ListView(slots).items_count() == 2).then_some(()))?;
    click(w, "add_person")?;
    let p = window("Person")?;
    type_into(p, "person", "malee")?;
    type_into(p, "password", "second-pass-2")?;
    type_into(p, "again", "second-pass-2")?;
    click(p, "ok")?;
    gone("Person")?;
    wait_until("three slots listed", || (phai_ui::ctl::ListView(slots).items_count() == 3).then_some(()))?;
    click(w, "close")?;
    gone("Key Slots")
}

fn field() -> Result<(), String> {
    let w = window("Phai Database Studio")?;
    wait_until("the field's form", || ctl(w, "fc_name").ok().map(win::text_of).filter(|s| s == "phone"))?;
    type_into(w, "fc_name", "mobile")?;
    let sql = ctl(w, "fc_sql")?;
    wait_until("the SQL to rename it", || Some(win::text_of(sql)).filter(|s| s.contains("mobile")))?;
    click(w, "fc_save")?;
    let result = ctl(w, "fc_result")?;
    wait_until("Saved mobile", || Some(win::text_of(result)).filter(|s| s.contains("mobile"))).map_err(|e| format!("{e} (it says \"{}\")", win::text_of(result)))?;
    wait_until("the form on the renamed field", || ctl(w, "fc_name").ok().map(win::text_of).filter(|s| s == "mobile"))?;
    Ok(())
}

/// The question box (a message box of this program) whose words have `words`, answered Yes or No.
fn answer(words: &str, yes: bool) -> Result<(), String> {
    answer_with(words, if yes { wm::IDYES } else { wm::IDNO })
}

/// A message box saying `words` answered with the button `id` (IDCANCEL for one with OK alone).
fn answer_with(words: &str, id: wm::MESSAGEBOX_RESULT) -> Result<(), String> {
    fn boxes() -> Vec<HWND> {
        unsafe extern "system" fn each(h: HWND, l: LPARAM) -> BOOL {
            let all = unsafe { &mut *(l.0 as *mut Vec<HWND>) };
            let mut pid = 0u32;
            unsafe {
                wm::GetWindowThreadProcessId(h, Some(&mut pid));
            }
            let mut class = [0u16; 16];
            let n = unsafe { wm::GetClassNameW(h, &mut class) } as usize;
            if pid == std::process::id() && unsafe { wm::IsWindowVisible(h) }.as_bool() && String::from_utf16_lossy(&class[..n]) == "#32770" {
                all.push(h);
            }
            true.into()
        }
        let mut all: Vec<HWND> = Vec::new();
        unsafe {
            let _ = wm::EnumWindows(Some(each), LPARAM(&mut all as *mut Vec<HWND> as isize));
        }
        all
    }
    fn words_of(h: HWND) -> String {
        unsafe extern "system" fn each(c: HWND, l: LPARAM) -> BOOL {
            let text = unsafe { &mut *(l.0 as *mut String) };
            text.push_str(&win::text_of(c));
            text.push('\n');
            true.into()
        }
        let mut text = String::new();
        unsafe {
            let _ = wm::EnumChildWindows(Some(h), Some(each), LPARAM(&mut text as *mut String as isize));
        }
        text
    }
    let b = wait_until(&format!("a question saying \"{words}\""), || boxes().into_iter().find(|h| words_of(*h).contains(words)))?;
    unsafe { wm::PostMessageW(Some(b), wm::WM_COMMAND, WPARAM(id.0 as usize), LPARAM(0)) }.map_err(|e| e.to_string())?;
    wait_until("the question to close", || (!unsafe { wm::IsWindow(Some(b)) }.as_bool()).then_some(()))
}

fn text(form: HWND, id: &str) -> Result<String, String> {
    Ok(win::text_of(ctl(form, id)?))
}

/// Control `id`'s text, once it has `words`.
fn wait_text(form: HWND, id: &str, words: &str) -> Result<String, String> {
    let h = ctl(form, id)?;
    wait_until(&format!("{id} to say \"{words}\""), || Some(win::text_of(h)).filter(|s| s.contains(words))).map_err(|e| format!("{e} (it says \"{}\")", win::text_of(h)))
}

fn rows_in(form: HWND, grid: &str) -> Result<usize, String> {
    Ok(phai_ui::ctl::Grid(ctl(form, grid)?).rows_count())
}

fn tick(form: HWND, id: &str, on: bool) -> Result<(), String> {
    phai_ui::ctl::CheckBox(ctl(form, id)?).set_checked(on);
    Ok(())
}

fn enabled(form: HWND, id: &str) -> Result<bool, String> {
    Ok(unsafe { windows::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled(ctl(form, id)?) }.as_bool())
}

/// Which tab set the right side shows: "detail", "db" or "field".
fn tabs_shown(form: HWND) -> Result<&'static str, String> {
    let on: Vec<&str> = [("detail", "detail_tabs"), ("db", "db_tabs"), ("field", "field_tabs")].into_iter().filter(|(_, id)| ctl(form, id).map(|h| unsafe { wm::IsWindowVisible(h) }.as_bool()).unwrap_or(false)).map(|(n, _)| n).collect();
    match on.as_slice() {
        [one] => Ok(one),
        other => Err(format!("tab sets shown: {other:?}")),
    }
}

/// Every node of the explorer, with its text (the words before two spaces: a field's name).
fn tree_nodes(tree: HWND) -> Vec<(phai_ui::ctl::Node, String)> {
    const NEXT: usize = 1;
    const CHILD: usize = 4;
    const ROOT: usize = 0;
    const GETNEXTITEM: u32 = 0x110A;
    let next = |code: usize, from: isize| unsafe { wm::SendMessageW(tree, GETNEXTITEM, Some(WPARAM(code)), Some(LPARAM(from))) }.0;
    let t = phai_ui::ctl::TreeView(tree);
    let mut out = Vec::new();
    let mut stack = vec![next(ROOT, 0)];
    while let Some(mut h) = stack.pop() {
        while h != 0 {
            let words = t.node_text(phai_ui::ctl::Node(h));
            out.push((phai_ui::ctl::Node(h), words.split("  ").next().unwrap_or("").to_string()));
            stack.push(next(CHILD, h));
            h = next(NEXT, h);
        }
    }
    out
}

/// The program's main window, once the explorer has been filled.
fn main_window() -> Result<HWND, String> {
    let w = window("Phai Database Studio")?;
    let tree = ctl(w, "explorer")?;
    wait_until("the explorer filled", || (!tree_nodes(tree).is_empty()).then_some(()))?;
    Ok(w)
}

fn field_drop() -> Result<(), String> {
    let w = main_window()?;
    wait_text(w, "fc_name", "phone")?;
    click(w, "fc_drop")?;
    answer("Drop the column phone", false)?;
    if status(w)?.starts_with("Dropped") {
        return Err("dropped after No".into());
    }
    click(w, "fc_drop")?;
    answer("Drop the column phone", true)?;
    wait_status(w, "Dropped phone")?;
    // The table's tabs again, the column gone from the explorer.
    wait_until("the table's tabs", || (tabs_shown(w).ok() == Some("detail")).then_some(()))?;
    let tree = ctl(w, "explorer")?;
    if tree_nodes(tree).iter().any(|(_, t)| t == "phone") {
        return Err("phone still in the explorer".into());
    }
    Ok(())
}

fn field_default() -> Result<(), String> {
    let w = main_window()?;
    wait_text(w, "fc_name", "phone")?;
    type_into(w, "fc_default", "'-'")?;
    wait_text(w, "fc_sql", "DEFAULT '-'")?;
    click(w, "fc_save")?;
    answer("makes the table anew", false)?;
    if text(w, "fc_result")?.contains("Saved") {
        return Err("saved after No".into());
    }
    click(w, "fc_save")?;
    answer("makes the table anew", true)?;
    wait_text(w, "fc_result", "Saved phone")?;
    wait_text(w, "fc_default", "'-'")?;
    Ok(())
}

fn field_values() -> Result<(), String> {
    let w = main_window()?;
    wait_text(w, "fc_name", "phone")?;
    wait_until("three values", || (rows_in(w, "fc_values").ok() == Some(3)).then_some(()))?;
    let mut seen: Vec<(String, String)> = (0..3).map(|r| (cell(w, "fc_values", r, 0).unwrap_or_default(), cell(w, "fc_values", r, 1).unwrap_or_default())).collect();
    seen.sort();
    let values: Vec<&str> = seen.iter().map(|(v, _)| v.as_str()).collect();
    if !seen.iter().all(|(_, n)| n == "1") || !values.contains(&"1") || !values.contains(&"2") {
        return Err(format!("values {seen:?}"));
    }
    Ok(())
}

fn sidebar() -> Result<(), String> {
    let w = main_window()?;
    let tree = ctl(w, "explorer")?;
    let choose = |words: &str, title: &str, tabs: &str| -> Result<(), String> {
        let n = wait_until(&format!("the node {words}"), || tree_nodes(tree).into_iter().find(|(_, t)| t == words).map(|(n, _)| n))?;
        phai_ui::ctl::TreeView(tree).select(n);
        wait_text(w, "details_title", title)?;
        let on = tabs_shown(w)?;
        if on != tabs {
            return Err(format!("{words}: the {on} tabs shown, not the {tabs}"));
        }
        Ok(())
    };
    choose("customer", "customer  (table)", "detail")?;
    choose("phone", "customer.phone", "field")?;
    wait_text(w, "fc_name", "phone")?;
    choose("name", "customer.name", "field")?;
    wait_text(w, "fc_name", "name")?;
    choose("shop.phdb", "shop.phdb", "db")?;
    choose("lucky (view)", "lucky", "detail")?;
    if enabled(w, "insert_row")? {
        return Err("a view's Insert is not greyed".into());
    }
    choose("customer", "customer  (table)", "detail")?;
    if !enabled(w, "insert_row")? {
        return Err("a table's Insert is greyed".into());
    }
    Ok(())
}

fn search() -> Result<(), String> {
    let w = main_window()?;
    wait_until("the search form", || (rows_in(w, "search_form").ok() == Some(3)).then_some(()))?;
    // A value alone: a text column finds rows containing it.
    set_cell(w, "search_form", 1, 3, "ari")?;
    click(w, "run_search")?;
    wait_text(w, "search_result", "1 row")?;
    if cell(w, "search_results", 0, 1)? != "Narin" || cell(w, "search_form", 1, 2)? != "LIKE %...%" {
        return Err(format!("found {:?} with {:?}", cell(w, "search_results", 0, 1)?, cell(w, "search_form", 1, 2)?));
    }
    click(w, "clear_search")?;
    wait_until("the form cleared", || (cell(w, "search_form", 1, 3).ok().as_deref() == Some("")).then_some(()))?;
    // A number column's equals it.
    set_cell(w, "search_form", 0, 3, "2")?;
    click(w, "run_search")?;
    wait_until("b found", || (cell(w, "search_results", 0, 1).ok().as_deref() == Some("b") && rows_in(w, "search_results").ok() == Some(1)).then_some(()))?;
    if cell(w, "search_form", 0, 2)? != "=" {
        return Err("a number's operator is not =".into());
    }
    click(w, "clear_search")?;
    wait_until("the form cleared", || (cell(w, "search_form", 0, 3).ok().as_deref() == Some("")).then_some(()))?;
    // An operator chosen: IS NULL.
    set_cell(w, "search_form", 2, 2, "IS NULL")?;
    click(w, "run_search")?;
    wait_until("Narin found", || (cell(w, "search_results", 0, 1).ok().as_deref() == Some("Narin") && rows_in(w, "search_results").ok() == Some(1)).then_some(()))?;
    Ok(())
}

fn insert() -> Result<(), String> {
    let w = main_window()?;
    wait_until("the insert form", || (rows_in(w, "insert_form").ok() == Some(3)).then_some(()))?;
    set_cell(w, "insert_form", 1, 3, "Ploy")?;
    set_cell(w, "insert_form", 2, 3, "099")?;
    click(w, "insert_row")?;
    wait_text(w, "details_info", "4 row(s)")?;
    Ok(())
}

/// Grid `grid`'s paging bar (Phai Studio's: the grid's own, PageSize).
fn paging_bar(w: HWND, grid: &str) -> Result<HWND, String> {
    let g = ctl(w, grid)?;
    wait_until(&format!("{grid}'s paging bar"), || phai_ui::grid::paging_bar(g))
}

fn bar_item(bar: HWND, id: i32) -> Result<HWND, String> {
    unsafe { wm::GetDlgItem(Some(bar), id) }.map_err(|e| e.to_string())
}

fn bar_enabled(bar: HWND, id: i32) -> Result<bool, String> {
    Ok(unsafe { windows::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled(bar_item(bar, id)?) }.as_bool())
}

/// Whether window `h` is shown (its own WS_VISIBLE).
fn shown(h: HWND) -> bool {
    (unsafe { wm::GetWindowLongW(h, wm::GWL_STYLE) } as u32) & wm::WS_VISIBLE.0 != 0
}

/// A window's class name.
fn class_name(h: HWND) -> String {
    let mut buf = [0u16; 64];
    let n = unsafe { wm::GetClassNameW(h, &mut buf) }.max(0) as usize;
    String::from_utf16_lossy(&buf[..n])
}

/// What a click at the middle of control `c` reaches: the window under it, from the form
/// down through what is shown - the control itself, or something over it.
fn under_middle_of(c: HWND) -> HWND {
    let mut r = windows::Win32::Foundation::RECT::default();
    unsafe {
        let _ = wm::GetWindowRect(c, &mut r);
    }
    let middle = windows::Win32::Foundation::POINT { x: (r.left + r.right) / 2, y: (r.top + r.bottom) / 2 };
    let mut at = unsafe { wm::GetAncestor(c, wm::GA_ROOT) };
    loop {
        let mut p = middle;
        unsafe {
            let _ = windows::Win32::Graphics::Gdi::ScreenToClient(at, &mut p);
        }
        let next = unsafe { wm::ChildWindowFromPointEx(at, p, wm::CWP_SKIPINVISIBLE) };
        if next.is_invalid() || next == at {
            return at;
        }
        at = next;
    }
}

/// A click on one of the bar's buttons, as a person's: refused when it is greyed, or when what
/// is under the mouse there is not the button (the bar hidden, its picture left on the screen);
/// then pressed and let go on it.
fn bar_click(bar: HWND, id: i32) -> Result<(), String> {
    if !bar_enabled(bar, id)? {
        return Err(format!("the bar's button {id} is greyed"));
    }
    let b = bar_item(bar, id)?;
    let under = under_middle_of(b);
    if under != b {
        return Err(format!("a click on the bar's button {id} reaches {} {:?}, not the button", class_name(under), win::text_of(under)));
    }
    // Sent, not posted: a quiet program drops mouse messages in its queue (a test never takes
    // the person's mouse).
    unsafe {
        wm::SendMessageW(b, wm::WM_LBUTTONDOWN, Some(WPARAM(1)), Some(LPARAM(0x000A_000A)));
        wm::SendMessageW(b, wm::WM_LBUTTONUP, Some(WPARAM(0)), Some(LPARAM(0x000A_000A)));
    }
    Ok(())
}

fn bar_says(bar: HWND, words: &str) -> Result<(), String> {
    let info = bar_item(bar, phai_ui::grid::BAR_INFO)?;
    wait_until(&format!("the paging bar to say \"{words}\""), || win::text_of(info).contains(words).then_some(())).map_err(|e| format!("{e} (it says \"{}\")", win::text_of(info)))
}

/// Grid `grid` paged through its bar: 60 rows, 25 a page - next, last, previous, first, then 50
/// a page. `second` is the first cell of page 2.
fn page_through(w: HWND, grid: &str, second: &str) -> Result<(), String> {
    use phai_ui::grid::{BAR_FIRST, BAR_LAST, BAR_NEXT, BAR_PREV, BAR_SIZE};
    let bar = paging_bar(w, grid)?;
    bar_says(bar, "Rows 1-25 of 60")?;
    if bar_enabled(bar, BAR_PREV)? || bar_enabled(bar, BAR_FIRST)? {
        return Err("previous or first clickable on the first page".into());
    }
    bar_click(bar, BAR_NEXT)?;
    bar_says(bar, "Rows 26-50 of 60")?;
    wait_until(&format!("page 2 starting at {second}"), || (cell(w, grid, 0, 0).ok().as_deref() == Some(second)).then_some(())).map_err(|e| format!("{e} (it starts at {:?})", cell(w, grid, 0, 0)))?;
    bar_click(bar, BAR_LAST)?;
    bar_says(bar, "Rows 51-60 of 60")?;
    if bar_enabled(bar, BAR_NEXT)? || bar_enabled(bar, BAR_LAST)? {
        return Err("next or last clickable on the last page".into());
    }
    bar_click(bar, BAR_PREV)?;
    bar_says(bar, "Rows 26-50 of 60")?;
    bar_click(bar, BAR_FIRST)?;
    bar_says(bar, "Rows 1-25 of 60")?;
    // 50 a page, chosen as a person chooses it.
    let combo = bar_item(bar, BAR_SIZE)?;
    let cb = phai_ui::ctl::ComboBox(combo);
    let at = (0..cb.items_count()).position(|i| cb.item(i) == "50").ok_or("no 50 a page")?;
    cb.set_selected_index(Some(at));
    unsafe { wm::PostMessageW(Some(bar), wm::WM_COMMAND, WPARAM((1 << 16) | BAR_SIZE as usize), LPARAM(combo.0 as isize)) }.map_err(|e| e.to_string())?;
    bar_says(bar, "Rows 1-50 of 60")?;
    wait_until("50 rows shown", || (rows_in(w, grid).ok() == Some(50)).then_some(()))?;
    Ok(())
}

fn paging() -> Result<(), String> {
    let w = main_window()?;
    page_through(w, "browse", "26")?;
    // Another tab and back: the bar goes and comes back with the grid, and its page numbers
    // take a click (once it stayed hidden, its picture still on the screen).
    let bar = paging_bar(w, "browse")?;
    let tabs = phai_ui::ctl::TabControl(ctl(w, "detail_tabs")?);
    tabs.select_tab(1);
    wait_until("the paging bar hidden on Structure", || (!shown(bar)).then_some(()))?;
    tabs.select_tab(0);
    wait_until("the paging bar back on Browse", || shown(bar).then_some(()))?;
    bar_click(bar, phai_ui::grid::BAR_PAGES + 1)?;
    bar_says(bar, "Rows 51-60 of 60")?;
    Ok(())
}

/// The table's SQL tab as phpMyAdmin's: the table's fields beside the box, put in at the caret
/// (chosen and <<, or a double-click); SELECT * / SELECT / INSERT / UPDATE / DELETE, Clear,
/// Format; then Go.
fn sql_tab() -> Result<(), String> {
    let w = main_window()?;
    phai_ui::ctl::TabControl(ctl(w, "detail_tabs")?).select_tab(2);
    wait_text(w, "sql_title", "table customer:")?;
    wait_text(w, "sql", "SELECT * FROM \"customer\" WHERE 1")?;
    // PHAI_SELFTEST_SHOT=<png> (not PHAI_SHOT: phai-ui photographs a window with that and ends): the SQL tab as it looks here kept, to be looked at.
    if let Ok(p) = std::env::var("PHAI_SELFTEST_SHOT") {
        phai_ui::shot::save(w, std::path::Path::new(&p)).map_err(|e| e.to_string())?;
    }
    let list = ctl(w, "sql_fields")?;
    let fields = phai_ui::ctl::ListBox(list);
    let names: Vec<String> = (0..fields.items_count()).map(|i| fields.item(i)).collect();
    if names != ["id", "name", "phone"] {
        return Err(format!("the fields listed: {names:?}"));
    }
    let says = |what: &str| -> Result<(), String> {
        let h = ctl(w, "sql")?;
        wait_until(&format!("the SQL box to say {what:?}"), || (win::text_of(h) == what).then_some(())).map_err(|e| format!("{e} (it says {:?})", win::text_of(h)))
    };
    click(w, "sql_select")?;
    says("SELECT \"id\", \"name\", \"phone\" FROM \"customer\" WHERE 1")?;
    click(w, "sql_insert")?;
    says("INSERT INTO \"customer\" (\"id\", \"name\", \"phone\") VALUES ('[value-1]', '[value-2]', '[value-3]')")?;
    click(w, "sql_update")?;
    says("UPDATE \"customer\" SET \"id\" = '[value-1]', \"name\" = '[value-2]', \"phone\" = '[value-3]' WHERE 1")?;
    click(w, "sql_delete")?;
    says("DELETE FROM \"customer\" WHERE 0")?;
    click(w, "sql_clear")?;
    says("")?;
    // Two fields chosen, << : in at the caret, between SELECT and FROM.
    let sql = ctl(w, "sql")?;
    type_into(w, "sql", "SELECT  FROM customer")?;
    const EM_SETSEL: u32 = 0x00B1;
    const LB_SETSEL: u32 = 0x0185;
    unsafe {
        wm::SendMessageW(sql, EM_SETSEL, Some(WPARAM(7)), Some(LPARAM(7)));
        wm::SendMessageW(list, LB_SETSEL, Some(WPARAM(0)), Some(LPARAM(-1)));
        wm::SendMessageW(list, LB_SETSEL, Some(WPARAM(1)), Some(LPARAM(1)));
        wm::SendMessageW(list, LB_SETSEL, Some(WPARAM(1)), Some(LPARAM(2)));
    }
    click(w, "sql_put_fields")?;
    says("SELECT \"name\", \"phone\" FROM customer")?;
    // A double-click on a field: that one in at the caret (the end).
    unsafe {
        wm::SendMessageW(list, LB_SETSEL, Some(WPARAM(0)), Some(LPARAM(-1)));
        wm::SendMessageW(list, LB_SETSEL, Some(WPARAM(1)), Some(LPARAM(0)));
        let end = win::text_of(sql).encode_utf16().count();
        wm::SendMessageW(sql, EM_SETSEL, Some(WPARAM(end)), Some(LPARAM(end as isize)));
        wm::SendMessageW(list, wm::WM_LBUTTONDBLCLK, Some(WPARAM(1)), Some(LPARAM(0x0005_0005)));
    }
    says("SELECT \"name\", \"phone\" FROM customer\"id\"")?;
    // Format: a clause a line, keywords in capitals.
    type_into(w, "sql", "select id, name from customer where phone is null")?;
    click(w, "sql_format")?;
    says("SELECT\r\n    id,\r\n    name\r\nFROM\r\n    customer\r\nWHERE\r\n    phone IS NULL")?;
    // Go: the formatted query runs.
    click(w, "run_sql")?;
    wait_until("Narin found", || (cell(w, "sql_results", 0, 1).ok().as_deref() == Some("Narin")).then_some(())).map_err(|e| format!("{e} ({:?})", cell(w, "sql_results", 0, 1)))?;
    // A script as SSMS runs it: each statement its own result set, what ran before an error
    // kept, Messages saying each one's rows and the error.
    type_into(w, "sql", "SELECT name FROM customer WHERE id = 1; UPDATE customer SET phone = phone; SELECT * FROM nowhere; SELECT 3")?;
    click(w, "run_sql")?;
    let messages = ctl(w, "sql_messages")?;
    wait_until("Messages", || win::text_of(messages).contains("Error:").then_some(())).map_err(|e| format!("{e} ({:?})", win::text_of(messages)))?;
    let m = win::text_of(messages);
    if !m.starts_with("(1 row(s))\r\n(3 row(s) affected)\r\nError: ") || !m.contains("nowhere") {
        return Err(format!("Messages: {m:?}"));
    }
    let sets = phai_ui::ctl::ComboBox(ctl(w, "sql_sets")?);
    if sets.items_count() != 2 || !shown(ctl(w, "sql_sets")?) {
        return Err(format!("{} result sets listed", sets.items_count()));
    }
    if cell(w, "sql_results", 0, 0)? != "a" {
        return Err(format!("the first set shown: {:?}", cell(w, "sql_results", 0, 0)));
    }
    // The second set chosen, as a person chooses it.
    sets.set_selected_index(Some(1));
    let cid = unsafe { wm::GetDlgCtrlID(sets.hwnd()) } as usize;
    unsafe { wm::PostMessageW(Some(w), wm::WM_COMMAND, WPARAM((1 << 16) | cid), LPARAM(sets.hwnd().0 as isize)) }.map_err(|e| e.to_string())?;
    wait_until("the second set", || cell(w, "sql_results", 0, 0).ok().filter(|v| v.contains("3 row(s) changed")))?;
    // As text: every set, lined up, in the grid's place.
    tick(w, "sql_as_text", true)?;
    click(w, "sql_as_text")?;
    let text = ctl(w, "sql_text")?;
    wait_until("the text shown", || (shown(text) && !shown(ctl(w, "sql_results").ok()?)).then_some(()))?;
    let as_text = win::text_of(text);
    if !as_text.starts_with("name\r\n----\r\na") || !as_text.contains("(3 row(s) affected)") {
        return Err(format!("as text: {as_text:?}"));
    }
    // Another tab and back: the text stays, the grid stays hidden.
    let tabs = phai_ui::ctl::TabControl(ctl(w, "detail_tabs")?);
    tabs.select_tab(0);
    tabs.select_tab(2);
    wait_until("the text still shown after another tab", || (shown(text) && !shown(ctl(w, "sql_results").ok()?)).then_some(()))?;
    tick(w, "sql_as_text", false)?;
    click(w, "sql_as_text")?;
    wait_until("the grid back", || (!shown(text) && shown(ctl(w, "sql_results").ok()?)).then_some(()))?;
    // Plan: the engine's own (nothing run): customer read by its rowid.
    type_into(w, "sql", "SELECT name FROM customer WHERE id = 2")?;
    win::set_text(ctl(w, "sql_result")?, "");
    click(w, "sql_plan")?;
    wait_text(w, "sql_result", "Plan: 1 step(s)")?;
    let step = cell(w, "sql_results", 0, 1)?;
    if !step.contains("SEARCH customer USING INTEGER PRIMARY KEY (rowid=?)") {
        return Err(format!("the plan: {step:?}"));
    }
    // Not a query: refused by the engine, with its word.
    type_into(w, "sql", "DELETE FROM customer WHERE id = 2")?;
    click(w, "sql_plan")?;
    wait_text(w, "sql_result", "SELECT only")?;
    Ok(())
}

/// History: the queries run are remembered; found by a word, one used again goes back in the SQL
/// box it was asked from.
fn history() -> Result<(), String> {
    let w = main_window()?;
    phai_ui::ctl::TabControl(ctl(w, "detail_tabs")?).select_tab(2);
    let said = ctl(w, "sql_result")?;
    for (sql, words) in [("SELECT name FROM customer WHERE id = 3", "1 row(s)"), ("SELECT count(*) FROM customer", "1 row(s)")] {
        type_into(w, "sql", sql)?;
        // Said again from nothing: two queries may well say the same words, to the hundredth.
        win::set_text(said, "");
        click(w, "run_sql")?;
        wait_until("the query run", || win::text_of(said).contains(words).then_some(()))?;
        std::thread::sleep(Duration::from_millis(20));
    }
    type_into(w, "sql", "")?;
    click(w, "sql_history")?;
    let h = window("Query History")?;
    wait_until("both queries listed", || (rows_in(h, "entries").ok() == Some(2)).then_some(()))?;
    if cell(h, "entries", 0, 4)? != "SELECT count(*) FROM customer" {
        return Err(format!("the latest first: {:?}", cell(h, "entries", 0, 4)));
    }
    wait_text(h, "count", "2 of 2")?;
    type_into(h, "find", "id = 3")?;
    wait_until("one found", || (rows_in(h, "entries").ok() == Some(1)).then_some(()))?;
    wait_text(h, "preview", "SELECT name FROM customer WHERE id = 3")?;
    click(h, "use_query")?;
    gone("Query History")?;
    wait_text(w, "sql", "SELECT name FROM customer WHERE id = 3")?;
    Ok(())
}

/// The explorer's menu opened on the node chosen, as a right-click or the menu key opens it; the
/// item chosen is the next of PHAI_MENU_ANSWERS (popup.rs).
fn explorer_menu(w: HWND) -> Result<(), String> {
    let tree = ctl(w, "explorer")?;
    unsafe { wm::PostMessageW(Some(w), wm::WM_CONTEXTMENU, WPARAM(tree.0 as usize), LPARAM(-1)) }.map_err(|e| e.to_string())
}

/// A Query window's SQL, read once it is open; the window closed after.
fn query_says(words: &str) -> Result<String, String> {
    let q = window("Query -")?;
    let sql = wait_text(q, "sql", words)?;
    post_close(q);
    gone("Query -")?;
    Ok(sql)
}

/// The explorer's node named `name` chosen.
fn choose_node(w: HWND, name: &str) -> Result<(), String> {
    let tree = ctl(w, "explorer")?;
    let n = tree_nodes(tree).into_iter().find(|(_, t)| t == name).map(|(n, _)| n).ok_or_else(|| format!("no {name} in the explorer"))?;
    phai_ui::ctl::TreeView(tree).select(n);
    Ok(())
}

/// Script Table as, and a table's indexes and triggers in the explorer (SSMS's): the menu's
/// answers are, in order, `Script as CREATE To New Query` (not offered on a table: nothing
/// happens), `CREATE To New Query`, `INSERT To New Query`, `Script as CREATE To New Query` (on the
/// index) and `Delete...` (on the trigger).
fn script_as() -> Result<(), String> {
    let w = main_window()?;
    let tree = ctl(w, "explorer")?;
    let names: Vec<String> = tree_nodes(tree).into_iter().map(|(_, t)| t).collect();
    for want in ["Indexes (1)", "ix_customer_name", "Triggers (1)", "customer_added"] {
        if !names.iter().any(|n| n == want) {
            return Err(format!("{want} is not in the explorer: {names:?}"));
        }
    }
    // On the table, an index's item is not there: the first answer chooses nothing.
    explorer_menu(w)?;
    std::thread::sleep(Duration::from_millis(400));
    if find_window("Query -").is_some() {
        return Err("Script as CREATE ran on a table".into());
    }
    explorer_menu(w)?;
    let create = query_says("CREATE TABLE customer")?;
    for part in ["CREATE INDEX ix_customer_name ON customer (name);", "CREATE TRIGGER customer_added AFTER INSERT ON customer"] {
        if !create.contains(part) {
            return Err(format!("CREATE has no {part}: {create}"));
        }
    }
    explorer_menu(w)?;
    let insert = query_says("INSERT INTO")?;
    if !insert.contains("(\"name\", \"phone\")") || !insert.contains("<name, TEXT>") || insert.contains("<id,") {
        return Err(format!("INSERT: {insert}"));
    }
    // The index: the table's Structure, and its own statement.
    choose_node(w, "ix_customer_name")?;
    wait_until("the Structure tab", || (phai_ui::ctl::TabControl(ctl(w, "detail_tabs").ok()?).selected_index() == 1).then_some(()))?;
    explorer_menu(w)?;
    query_says("CREATE INDEX ix_customer_name ON customer (name);")?;
    // The trigger deleted, once the person says so.
    choose_node(w, "customer_added")?;
    explorer_menu(w)?;
    answer("Delete customer_added", true)?;
    wait_status(w, "customer_added deleted")?;
    if tree_nodes(tree).iter().any(|(_, t)| t == "customer_added" || t == "Triggers (1)") {
        return Err("the trigger still in the explorer".into());
    }
    Ok(())
}

/// The mouse on a control the program draws, sent (a posted one is dropped while quiet): `msg`
/// at `x, y` of it, the left button down for a move.
fn mouse_at(c: HWND, msg: u32, x: i32, y: i32) {
    let down = if msg == wm::WM_MOUSEMOVE { 1 } else { 0 }; // MK_LBUTTON
    let at = ((y as u16 as isize) << 16) | (x as u16 as isize);
    unsafe {
        wm::SendMessageW(c, msg, Some(WPARAM(down)), Some(LPARAM(at)));
    }
}

/// The database diagram: two tables and their foreign key; a box chosen and dragged, the space
/// around clicked, the diagram saved as a picture (PHAI_FILE_ANSWERS), laid out again.
fn diagram() -> Result<(), String> {
    let w = main_window()?;
    menu(w, "Database Diagram")?;
    let d = window("Database Diagram -")?;
    wait_status(d, "2 table(s), 1 relationship(s)")?;
    let canvas = ctl(d, "canvas")?;
    // customer refers to no table: the first box, at the top left.
    let m = crate::diagram::MARGIN;
    mouse_at(canvas, wm::WM_LBUTTONDOWN, m + 10, m + 10);
    wait_status(d, "customer: 3 column(s)")?;
    mouse_at(canvas, wm::WM_MOUSEMOVE, m + 200, m + 300);
    mouse_at(canvas, wm::WM_LBUTTONUP, m + 200, m + 300);
    wait_status(d, "customer moved")?;
    // Where customer was is empty now: the whole diagram said again.
    mouse_at(canvas, wm::WM_LBUTTONDOWN, m + 10, m + 10);
    mouse_at(canvas, wm::WM_LBUTTONUP, m + 10, m + 10);
    wait_status(d, "2 table(s)")?;
    menu(d, "Save as Picture...")?;
    wait_status(d, "Saved ")?;
    // A menu's command is posted, the mouse sent (it would come first): Arrange's own words waited for.
    menu(d, "Arrange Tables")?;
    wait_status(d, "2 table(s)")?;
    mouse_at(canvas, wm::WM_LBUTTONDOWN, m + 10, m + 10);
    mouse_at(canvas, wm::WM_LBUTTONUP, m + 10, m + 10);
    wait_status(d, "customer: 3 column(s)")?;
    post_close(d);
    gone("Database Diagram -")
}

/// Back Up and Restore: the file backed up (PHAI_FILE_ANSWERS' first path), its rows deleted on
/// the SQL tab, then restored from the backup (the second) once the person says so.
fn backup() -> Result<(), String> {
    let w = main_window()?;
    menu(w, "Back Up...")?;
    wait_status(w, "Backed up to")?;
    if !status(w)?.contains("(1 table(s), checked)") {
        return Err(format!("the backup: {}", status(w)?));
    }
    phai_ui::ctl::TabControl(ctl(w, "detail_tabs")?).select_tab(2);
    type_into(w, "sql", "DELETE FROM customer")?;
    win::set_text(ctl(w, "sql_result")?, "");
    click(w, "run_sql")?;
    wait_text(w, "sql_result", "3 row(s)")?;
    menu(w, "Restore...")?;
    answer("Restore shop.phdb", true)?;
    wait_status(w, "Restored shop.phdb")?;
    if !status(w)?.contains("kept as shop.before-restore-") {
        return Err(format!("the restore: {}", status(w)?));
    }
    Ok(())
}

fn operations() -> Result<(), String> {
    let w = main_window()?;
    type_into(w, "copy_to", "customer2")?;
    tick(w, "copy_rows", true)?;
    click(w, "copy_go")?;
    wait_text(w, "operations_result", "Copied to customer2")?;
    type_into(w, "rename_to", "client")?;
    click(w, "rename_go")?;
    wait_text(w, "operations_result", "Renamed to client")?;
    wait_text(w, "details_title", "client")?;
    click(w, "check_db")?;
    wait_text(w, "operations_result", "ok")?;
    click(w, "empty_table")?;
    answer("Delete every row of client", false)?;
    click(w, "empty_table")?;
    answer("Delete every row of client", true)?;
    wait_text(w, "operations_result", "3 row(s) deleted")?;
    click(w, "drop_table_button")?;
    answer("Delete client", true)?;
    let tree = ctl(w, "explorer")?;
    wait_until("client gone from the explorer", || (!tree_nodes(tree).iter().any(|(_, t)| t == "client")).then_some(()))?;
    Ok(())
}

fn export_import() -> Result<(), String> {
    let w = main_window()?;
    // CSV out.
    tick(w, "export_as_sql", false)?;
    tick(w, "export_as_csv", true)?;
    click(w, "export_go")?;
    wait_text(w, "export_result", "out.csv")?;
    // SQL out.
    tick(w, "export_as_csv", false)?;
    tick(w, "export_as_sql", true)?;
    click(w, "export_go")?;
    wait_text(w, "export_result", "out.sql")?;
    // A CSV in.
    click(w, "import_csv")?;
    wait_text(w, "import_result", "2 row(s) imported")?;
    // A SQL file run, asked first.
    click(w, "import_sql")?;
    answer("Run in.sql", true)?;
    wait_text(w, "import_result", "in.sql")?;
    Ok(())
}

fn database() -> Result<(), String> {
    let w = main_window()?;
    wait_until("the database's tabs", || (tabs_shown(w).ok() == Some("db")).then_some(()))?;
    let path = std::env::args().nth(1).ok_or("no file")?;
    // SQL, and the Structure tab lists what it made.
    type_into(w, "db_sql", "CREATE TABLE note (t TEXT); INSERT INTO note VALUES ('hi')")?;
    click(w, "db_run_sql")?;
    wait_until("note in the Structure tab", || (0..rows_in(w, "db_tables").unwrap_or(0)).any(|r| cell(w, "db_tables", r, 0).ok().as_deref() == Some("note")).then_some(()))?;
    // Export, Import (asked first), Check.
    click(w, "db_export")?;
    wait_text(w, "db_export_result", "all.sql")?;
    click(w, "db_import")?;
    answer("Run in.sql", true)?;
    wait_text(w, "db_import_result", "in.sql")?;
    click(w, "db_check")?;
    wait_text(w, "db_operations_result", "ok")?;
    // Encryption: two keys not the same, then the same.
    type_into(w, "enc_key", "secret-key-1")?;
    type_into(w, "enc_again", "secret-key-2")?;
    click(w, "enc_go")?;
    wait_text(w, "enc_result", "not the same")?;
    type_into(w, "enc_again", "secret-key-1")?;
    click(w, "enc_go")?;
    wait_text(w, "enc_result", "Done: the file opens only with the new key")?;
    let reads_plain = || phai_sql::Database::open(&path).and_then(|d| d.query("SELECT count(*) FROM customer", &[])).is_ok();
    let key = phai_sql::Key::Password("secret-key-1".into());
    drop(phai_sql::Database::open_encrypted(&path, &key).map_err(|e| format!("the new key does not open it: {e}"))?);
    if reads_plain() {
        return Err("the file still reads without a key".into());
    }
    // Remove Encryption: No, then Yes.
    click(w, "enc_remove")?;
    answer("Remove the encryption?", false)?;
    if reads_plain() {
        return Err("decrypted after No".into());
    }
    click(w, "enc_remove")?;
    answer("Remove the encryption?", true)?;
    wait_text(w, "enc_result", "plain again")?;
    if !reads_plain() {
        return Err("not plain after Remove Encryption".into());
    }
    Ok(())
}

/// A cell edited as a person edits one: its text, then the grid telling its window, as the grid's
/// own editor does when the edit is done.
fn edit_cell(form: HWND, grid: &str, row: usize, col: usize, text: &str) -> Result<(), String> {
    let h = ctl(form, grid)?;
    phai_ui::grid::set_cell(h, row, col, text);
    let id = unsafe { wm::GetDlgCtrlID(h) } as usize;
    let parent = unsafe { wm::GetParent(h) }.map_err(|e| e.to_string())?;
    unsafe { wm::PostMessageW(Some(parent), wm::WM_COMMAND, WPARAM(((win::VALUE_CHANGED as usize) << 16) | (id & 0xFFFF)), LPARAM(h.0 as isize)) }.map_err(|e| e.to_string())
}

/// This program's question boxes now showing.
fn question_boxes() -> Vec<(HWND, String)> {
    unsafe extern "system" fn each(h: HWND, l: LPARAM) -> BOOL {
        let all = unsafe { &mut *(l.0 as *mut Vec<HWND>) };
        let mut pid = 0u32;
        unsafe {
            wm::GetWindowThreadProcessId(h, Some(&mut pid));
        }
        let mut class = [0u16; 16];
        let n = unsafe { wm::GetClassNameW(h, &mut class) } as usize;
        if pid == std::process::id() && unsafe { wm::IsWindowVisible(h) }.as_bool() && String::from_utf16_lossy(&class[..n]) == "#32770" {
            all.push(h);
        }
        true.into()
    }
    unsafe extern "system" fn words(c: HWND, l: LPARAM) -> BOOL {
        let text = unsafe { &mut *(l.0 as *mut String) };
        text.push_str(&win::text_of(c));
        text.push('\n');
        true.into()
    }
    let mut all: Vec<HWND> = Vec::new();
    unsafe {
        let _ = wm::EnumWindows(Some(each), LPARAM(&mut all as *mut Vec<HWND> as isize));
    }
    all.into_iter()
        .map(|h| {
            let mut text = String::new();
            unsafe {
                let _ = wm::EnumChildWindows(Some(h), Some(words), LPARAM(&mut text as *mut String as isize));
            }
            (h, text)
        })
        .collect()
}

/// The Structure tab's Execute, answering Yes if it asks to make the table anew; done when the
/// status line says it saved.
fn structure_save(w: HWND) -> Result<(), String> {
    click(w, "s_execute")?;
    let status = ctl(w, "s_status")?;
    wait_until("Saved customer", || {
        for (b, words) in question_boxes() {
            if words.contains("makes the table anew") {
                unsafe {
                    let _ = wm::PostMessageW(Some(b), wm::WM_COMMAND, WPARAM(wm::IDYES.0 as usize), LPARAM(0));
                }
            }
        }
        win::text_of(status).contains("Saved customer").then_some(())
    })
    .map_err(|e| format!("{e} (it says \"{}\")", win::text_of(status)))?;
    if tabs_shown(w)? != "detail" || phai_ui::ctl::TabControl(ctl(w, "detail_tabs")?).selected_index() != 1 {
        return Err("not on the Structure tab after Execute".into());
    }
    Ok(())
}

fn structure() -> Result<(), String> {
    let w = main_window()?;
    wait_until("the fields", || (rows_in(w, "fields").ok() == Some(3)).then_some(()))?;
    if enabled(w, "s_execute")? || enabled(w, "s_cancel")? {
        return Err("Execute or Cancel clickable with nothing changed".into());
    }
    // A mistake (a foreign key with no columns of its own), then Cancel: Execute stays greyed
    // while it is wrong, Cancel takes the edits away and the grids are the table again.
    click(w, "s_add_fkey")?;
    wait_until("the new foreign key's row", || (rows_in(w, "fkeys").ok() == Some(1)).then_some(()))?;
    edit_cell(w, "fkeys", 0, 2, "customer")?;
    edit_cell(w, "fkeys", 0, 3, "id")?;
    wait_text(w, "s_status", "needs as many referenced columns as columns")?;
    if enabled(w, "s_execute")? || !enabled(w, "s_cancel")? {
        return Err("with a mistake: Execute should be greyed, Cancel clickable".into());
    }
    edit_cell(w, "fields", 2, 0, "mobile2")?;
    click(w, "s_cancel")?;
    wait_text(w, "s_status", "Changes thrown away")?;
    wait_until("the foreign key gone", || (rows_in(w, "fkeys").ok() == Some(0)).then_some(()))?;
    if cell(w, "fields", 2, 0)? != "phone" {
        return Err(format!("the renamed field not put back: {:?}", cell(w, "fields", 2, 0)));
    }
    if enabled(w, "s_execute")? || enabled(w, "s_cancel")? {
        return Err("Execute or Cancel clickable after Cancel".into());
    }
    // A column renamed.
    edit_cell(w, "fields", 2, 0, "mobile")?;
    wait_text(w, "s_sql", "mobile")?;
    structure_save(w)?;
    wait_until("mobile read back", || (cell(w, "fields", 2, 0).ok().as_deref() == Some("mobile")).then_some(()))?;
    // A column added.
    click(w, "s_add_column")?;
    wait_until("the new column's row", || (rows_in(w, "fields").ok() == Some(4)).then_some(()))?;
    edit_cell(w, "fields", 3, 0, "email")?;
    wait_text(w, "s_sql", "email")?;
    structure_save(w)?;
    wait_until("email read back", || (cell(w, "fields", 3, 0).ok().as_deref() == Some("email")).then_some(()))?;
    // An index on name.
    click(w, "s_add_index")?;
    wait_until("the new index's row", || (rows_in(w, "indexes").ok() == Some(1)).then_some(()))?;
    edit_cell(w, "indexes", 0, 1, "name")?;
    wait_text(w, "s_sql", "CREATE INDEX")?;
    structure_save(w)?;
    wait_until("the index read back", || (rows_in(w, "indexes").ok() == Some(1) && cell(w, "indexes", 0, 1).ok().as_deref() == Some("name")).then_some(()))?;
    // A default: the table made anew (asked first).
    edit_cell(w, "fields", 3, 5, "'none'")?;
    wait_text(w, "s_sql", "'none'")?;
    structure_save(w)?;
    wait_until("the default read back", || (cell(w, "fields", 3, 5).ok().as_deref() == Some("'none'")).then_some(()))?;
    // A column removed.
    phai_ui::ctl::Grid(ctl(w, "fields")?).select_row(3);
    click(w, "s_remove_column")?;
    wait_until("the row gone", || (rows_in(w, "fields").ok() == Some(3)).then_some(()))?;
    structure_save(w)?;
    wait_until("email gone", || (rows_in(w, "fields").ok() == Some(3)).then_some(()))?;
    Ok(())
}

/// Row `name` of the database's tables chosen.
fn choose_db_table(w: HWND, name: &str) -> Result<(), String> {
    let tree = ctl(w, "explorer")?;
    let db = wait_until("the database's node", || tree_nodes(tree).into_iter().next().map(|(n, _)| n))?;
    phai_ui::ctl::TreeView(tree).select(db);
    wait_until("the database's tabs", || (tabs_shown(w).ok() == Some("db")).then_some(()))?;
    let row = wait_until(&format!("{name} in the tables"), || (0..rows_in(w, "db_tables").unwrap_or(0)).find(|r| cell(w, "db_tables", *r, 0).ok().as_deref() == Some(name)))?;
    phai_ui::ctl::Grid(ctl(w, "db_tables")?).select_row(row);
    Ok(())
}

/// A right-click on the database's tables (the menu's choice is PHAI_MENU_ANSWERS' next).
fn right_click_db_tables(w: HWND) -> Result<(), String> {
    let g = ctl(w, "db_tables")?;
    unsafe { wm::PostMessageW(Some(w), wm::WM_CONTEXTMENU, WPARAM(g.0 as usize), LPARAM(-1)) }.map_err(|e| e.to_string())
}

fn on_tab(w: HWND, title: &str, tab: usize) -> Result<(), String> {
    wait_text(w, "details_title", title)?;
    let tabs = ctl(w, "detail_tabs")?;
    wait_until(&format!("tab {tab}"), || (tabs_shown(w).ok() == Some("detail") && phai_ui::ctl::TabControl(tabs).selected_index() == tab).then_some(()))
}

fn db_tables() -> Result<(), String> {
    let w = main_window()?;
    if ctl(w, "open_db_table").is_ok() {
        return Err("Open Table is still there".into());
    }
    // A double-click opens a table on Browse.
    choose_db_table(w, "customer")?;
    let g = ctl(w, "db_tables")?;
    let row = phai_ui::ctl::Grid(g).selected_row().ok_or("no row chosen")?;
    let mut r = windows::Win32::Foundation::RECT::default();
    unsafe {
        // LVM_GETITEMRECT, LVIR_BOUNDS.
        wm::SendMessageW(g, 0x100E, Some(WPARAM(row)), Some(LPARAM(&mut r as *mut _ as isize)));
    }
    let at = (((r.top + 4) as u32) << 16 | ((r.left + 8) as u32 & 0xFFFF)) as isize;
    // Sent, not posted: a quiet program drops mouse messages from its queue (a person's).
    unsafe {
        wm::SendMessageW(g, wm::WM_LBUTTONDBLCLK, Some(WPARAM(1)), Some(LPARAM(at)));
    }
    on_tab(w, "customer  (table)", 0)?;
    // The menu: Structure, Search, Insert, Empty, Delete.
    choose_db_table(w, "orders")?;
    right_click_db_tables(w)?;
    on_tab(w, "orders  (table)", 1)?;
    choose_db_table(w, "product")?;
    right_click_db_tables(w)?;
    on_tab(w, "product  (table)", 3)?;
    choose_db_table(w, "customer")?;
    right_click_db_tables(w)?;
    on_tab(w, "customer  (table)", 4)?;
    choose_db_table(w, "orders")?;
    right_click_db_tables(w)?;
    answer("Delete every row of orders", true)?;
    wait_text(w, "operations_result", "2 row(s) deleted")?;
    choose_db_table(w, "product")?;
    right_click_db_tables(w)?;
    answer("Delete product", true)?;
    let tree = ctl(w, "explorer")?;
    wait_until("product gone", || (!tree_nodes(tree).iter().any(|(_, t)| t == "product")).then_some(()))?;
    Ok(())
}

fn values_paging() -> Result<(), String> {
    let w = main_window()?;
    phai_ui::ctl::TabControl(ctl(w, "field_tabs")?).select_tab(1);
    page_through(w, "fc_values", "52")
}

/// A choice in a list, as a person makes it: chosen, and its window told (CBN_SELCHANGE).
fn choose(form: HWND, id: &str, i: usize) -> Result<(), String> {
    let h = ctl(form, id)?;
    phai_ui::ctl::ComboBox(h).set_selected_index(Some(i));
    let cid = unsafe { wm::GetDlgCtrlID(h) } as usize;
    let parent = unsafe { wm::GetParent(h) }.map_err(|e| e.to_string())?;
    unsafe { wm::SendMessageW(parent, wm::WM_COMMAND, Some(WPARAM(cid | (1 << 16))), Some(LPARAM(h.0 as isize))) };
    Ok(())
}

/// The face of the font a control draws with.
fn font_face(h: HWND) -> String {
    use windows::Win32::Graphics::Gdi;
    unsafe {
        let f = Gdi::HFONT(wm::SendMessageW(h, wm::WM_GETFONT, None, None).0 as *mut _);
        let mut lf = Gdi::LOGFONTW::default();
        Gdi::GetObjectW(f.into(), std::mem::size_of::<Gdi::LOGFONTW>() as i32, Some(&mut lf as *mut _ as *mut _));
        let n = lf.lfFaceName.iter().position(|c| *c == 0).unwrap_or(32);
        String::from_utf16_lossy(&lf.lfFaceName[..n])
    }
}

/// Tools > Options: a page found by the tree; the language, results to text in comma-delimited
/// columns, Select Top's number and the grid's font changed and kept with OK - the menus in Thai
/// at once, the number in the menu, the results' grid in its font, a query's text as asked; the
/// window again shows them as kept, and Reset All then Cancel leaves them so.
fn options() -> Result<(), String> {
    let w = main_window()?;
    menu(w, "Options...")?;
    let o = window("Options")?;
    let tree = ctl(o, "pages")?;
    let page = |name: &str| tree_nodes(tree).into_iter().find(|(_, s)| s == name).map(|(n, _)| n).ok_or(format!("no page {name}"));
    phai_ui::ctl::TreeView(tree).select(page("Results to Text")?);
    wait_text(o, "heading", "Query Results > Results to Text")?;
    if !shown(ctl(o, "text_width")?) || shown(ctl(o, "timeout")?) {
        return Err("Results to Text's page is not the one shown".into());
    }
    choose(o, "text_format", 1)?;
    phai_ui::ctl::TreeView(tree).select(page("Fonts and Colors")?);
    wait_text(o, "heading", "Environment > Fonts and Colors")?;
    choose(o, "font_for", 1)?;
    let fonts = phai_ui::ctl::ComboBox(ctl(o, "font_name")?);
    let consolas = fonts.find_string_exact("Consolas").ok_or("no Consolas on this computer")?;
    choose(o, "font_name", consolas)?;
    phai_ui::ctl::NumericUpDown(ctl(o, "select_top")?).set_value(7);
    phai_ui::ctl::NumericUpDown(ctl(o, "result_rows")?).set_value(2);
    choose(o, "destination", 1)?;
    phai_ui::ctl::RadioButton(ctl(o, "english")?).set_checked(false);
    phai_ui::ctl::RadioButton(ctl(o, "thai")?).set_checked(true);
    click(o, "ok")?;
    gone("Options")?;
    wait_status(w, "บันทึกตัวเลือกแล้ว")?;
    for item in ["ตัวเลือก...", "เลือก 7 แถวแรก"] {
        if win::menu_command(w, item).is_none() {
            return Err(format!("no menu item {item} after Options"));
        }
    }
    if font_face(ctl(w, "sql_results")?) != "Consolas" {
        return Err(format!("the results' grid draws in {}", font_face(ctl(w, "sql_results")?)));
    }
    if !phai_ui::ctl::CheckBox(ctl(w, "sql_as_text")?).checked() {
        return Err("results are not to text after Options".into());
    }
    phai_ui::ctl::TabControl(ctl(w, "detail_tabs")?).select_tab(2);
    type_into(w, "sql", "SELECT id, name FROM customer ORDER BY id")?;
    click(w, "run_sql")?;
    // Two rows kept of three (SET ROWCOUNT), as comma-delimited text.
    let said = wait_text(w, "sql_text", "id,name\r\n1,a\r\n2,b\r\n\r\n")?;
    if said.contains("Narin") {
        return Err(format!("more rows than the result keeps: {said:?}"));
    }
    // Again: as kept; Reset All, then Cancel - nothing changes.
    menu(w, "ตัวเลือก...")?;
    let o = window("ตัวเลือก")?;
    let top = phai_ui::ctl::NumericUpDown(ctl(o, "select_top")?);
    wait_until("Select Top's number as kept", || (top.value() == 7).then_some(()))?;
    click(o, "reset")?;
    wait_until("Select Top's number reset", || (top.value() == 1000).then_some(()))?;
    click(o, "cancel")?;
    gone("ตัวเลือก")?;
    if win::menu_command(w, "เลือก 7 แถวแรก").is_none() {
        return Err("Cancel changed the settings".into());
    }
    Ok(())
}

/// A choice in a list box, as a person makes it: chosen, and its window told (LBN_SELCHANGE).
fn pick(form: HWND, id: &str, i: usize) -> Result<(), String> {
    let h = ctl(form, id)?;
    phai_ui::ctl::ListBox(h).set_selected_index(Some(i));
    let cid = unsafe { wm::GetDlgCtrlID(h) } as usize;
    let parent = unsafe { wm::GetParent(h) }.map_err(|e| e.to_string())?;
    unsafe { wm::SendMessageW(parent, wm::WM_COMMAND, Some(WPARAM(cid | (1 << 16))), Some(LPARAM(h.0 as isize))) };
    Ok(())
}

/// How many shown windows of this program have `words` in their titles.
fn windows_titled(words: &str) -> usize {
    struct Count<'a>(&'a str, usize);
    unsafe extern "system" fn each(h: HWND, l: LPARAM) -> BOOL {
        let c = unsafe { &mut *(l.0 as *mut Count) };
        let mut pid = 0u32;
        unsafe {
            wm::GetWindowThreadProcessId(h, Some(&mut pid));
        }
        if pid == std::process::id() && unsafe { wm::IsWindowVisible(h) }.as_bool() && win::text_of(h).contains(c.0) {
            c.1 += 1;
        }
        true.into()
    }
    let mut c = Count(words, 0);
    unsafe {
        let _ = wm::EnumWindows(Some(each), LPARAM(&mut c as *mut Count as isize));
    }
    c.1
}

/// Help > About says the program and its version; then Tools > Options with a Query window open:
/// the dark theme and a keyword colour (PHAI_COLOR_ANSWERS) chosen, the language Thai. The program
/// draws in them at once, the open Query window's menus are in Thai at once, and a window opened
/// afterwards keeps the dark theme (its form's light sheet is not put back).
fn theme() -> Result<(), String> {
    let w = main_window()?;
    menu(w, "About Phai Database Studio")?;
    // A box with OK alone: its button is IDCANCEL (so Esc closes it too).
    answer_with(&format!("Phai Database Studio {}", env!("CARGO_PKG_VERSION")), wm::IDCANCEL)?;
    menu(w, "New Query")?;
    let q = window("Query")?;
    menu(w, "Options...")?;
    let o = window("Options")?;
    choose(o, "theme", 2)?;
    let tree = ctl(o, "pages")?;
    let page = tree_nodes(tree).into_iter().find(|(_, s)| s == "Fonts and Colors").map(|(n, _)| n).ok_or("no Fonts and Colors page")?;
    phai_ui::ctl::TreeView(tree).select(page);
    pick(o, "color_items", 0)?;
    // The dark theme's own keyword colour first, then the one chosen.
    wait_text(o, "color_value", "#569cd6")?;
    click(o, "choose_color")?;
    wait_text(o, "color_value", "#ff8800")?;
    phai_ui::ctl::RadioButton(ctl(o, "english")?).set_checked(false);
    phai_ui::ctl::RadioButton(ctl(o, "thai")?).set_checked(true);
    click(o, "ok")?;
    gone("Options")?;
    let keyword = || phai_ui::theme::current().var_color("--code-keyword").map(|c| c.hex());
    wait_until("the dark theme with the keyword's colour", || (phai_ui::theme::current().is_dark() && keyword().as_deref() == Some("#ff8800")).then_some(()))?;
    wait_until("the open Query window's menus in Thai", || win::menu_command(q, "รัน"))?;
    menu(w, "Query ใหม่")?;
    wait_until("a second Query window", || (windows_titled("Query") >= 2).then_some(()))?;
    if !phai_ui::theme::current().is_dark() {
        return Err("a window opened afterwards put the light theme back".into());
    }
    // PHAI_SELFTEST_SHOT=<png> (not PHAI_SHOT: phai-ui photographs a window with that and ends): the main window kept as a picture, the first Query window beside it
    // (<png>.query.png).
    if let Ok(p) = std::env::var("PHAI_SELFTEST_SHOT") {
        phai_ui::win::retheme(w);
        std::thread::sleep(Duration::from_millis(300));
        phai_ui::shot::save(w, std::path::Path::new(&p)).map_err(|e| e.to_string())?;
        phai_ui::shot::save(q, std::path::Path::new(&format!("{p}.query.png"))).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Help > SQL Lessons as a learner goes through them: the guide opens on "What SQL is"; lesson 1's
/// page shown, its Try it button (the page's message) puts the example in the box and runs it (the
/// customers in the grid); a wrong answer told why, the answer shown and passing; Next; lesson 16's
/// plan a SCAN, then a SEARCH once the index is made with Run; Reset Practice Data (asked first)
/// and the plan a SCAN again. PHAI_SELFTEST_SHOT=<png>: the window kept as a picture once lesson 1
/// is shown and its example has run.
fn lessons() -> Result<(), String> {
    let w = main_window()?;
    menu(w, "SQL Lessons")?;
    let l = window("SQL Lessons")?;
    wait_status(l, "Start here")?;
    let page = ctl(l, "page")?;
    wait_until("the first page", || phai_ui::browser::url(page).ends_with("/index.html").then_some(()))?;
    pick(l, "lessons", 3)?;
    wait_status(l, "Lesson 1 of 18")?;
    wait_until("lesson 1's page", || phai_ui::browser::url(page).ends_with("/lesson-01.html").then_some(()))?;
    // The page's Try it button, as the page sends it.
    type_into(l, "sql", "")?;
    phai_ui::browser::receive(page, "SELECT name, city FROM customer;");
    wait_until("the customers in the grid", || cell(l, "results", 0, 0).ok().filter(|s| s == "Somchai Jaidee"))?;
    if !text(l, "sql")?.contains("SELECT name, city FROM customer;") {
        return Err(format!("the Try it button's SQL is not in the box: {:?}", text(l, "sql")?));
    }
    if let Ok(p) = std::env::var("PHAI_SELFTEST_SHOT") {
        // The page drawn by WebView2 first.
        let began = Instant::now();
        while !phai_ui::browser::ready(page) && began.elapsed() < WAIT {
            std::thread::sleep(Duration::from_millis(100));
        }
        std::thread::sleep(Duration::from_millis(2500));
        phai_ui::shot::save(l, std::path::Path::new(&p)).map_err(|e| e.to_string())?;
    }
    type_into(l, "sql", "SELECT name FROM product")?;
    click(l, "check_button")?;
    wait_text(l, "said", "Not yet: Your rows have 1 column(s); the answer has 2")?;
    click(l, "answer_button")?;
    click(l, "check_button")?;
    wait_text(l, "said", "Correct!")?;
    click(l, "next_button")?;
    wait_status(l, "Lesson 2 of 18")?;
    pick(l, "lessons", 18)?;
    wait_status(l, "Lesson 16 of 18")?;
    click(l, "plan_button")?;
    wait_until("the plan: a scan", || cell(l, "results", 0, 1).ok().filter(|s| s.contains("SCAN order_item")))?;
    type_into(l, "sql", "CREATE INDEX order_item_product ON order_item (product_id)")?;
    click(l, "run_button")?;
    wait_text(l, "said", "row(s) changed")?;
    click(l, "example_button")?;
    click(l, "plan_button")?;
    wait_until("the plan: the index", || cell(l, "results", 0, 1).ok().filter(|s| s.contains("SEARCH order_item USING INDEX order_item_product")))?;
    click(l, "reset_button")?;
    answer("Make the practice data again", true)?;
    wait_text(l, "said", "as it starts again")?;
    click(l, "plan_button")?;
    wait_until("the plan: a scan again", || cell(l, "results", 0, 1).ok().filter(|s| s.contains("SCAN order_item")))?;
    menu(l, "Close")?;
    gone("SQL Lessons")
}

/// A picture of the SQL Lessons window for the guide, in the language the program shows
/// (`--thai`): lesson 1's page, its example run from the page's Try it button. Kept at
/// PHAI_SELFTEST_SHOT.
fn lessons_picture() -> Result<(), String> {
    let w = main_window()?;
    let lessons = win::menu_command(w, "SQL Lessons").or_else(|| win::menu_command(w, "บทเรียน SQL")).ok_or("no SQL Lessons in the menu")?;
    unsafe { wm::PostMessageW(Some(w), wm::WM_COMMAND, WPARAM(lessons as usize), LPARAM(0)) }.map_err(|e| e.to_string())?;
    let l = wait_until("the lessons window", || find_window("SQL Lessons").or_else(|| find_window("บทเรียน SQL")).filter(|h| ctl(*h, "page").is_ok()))?;
    let page = ctl(l, "page")?;
    // PHAI_SELFTEST_PAGE: another page of the guide (2 the practice data); lesson 1's otherwise.
    let at: usize = std::env::var("PHAI_SELFTEST_PAGE").ok().and_then(|v| v.parse().ok()).unwrap_or(3);
    pick(l, "lessons", at)?;
    if at == 3 {
        wait_until("lesson 1's page", || phai_ui::browser::url(page).ends_with("/lesson-01.html").then_some(()))?;
        phai_ui::browser::receive(page, "SELECT name, city FROM customer;");
        wait_until("the customers in the grid", || cell(l, "results", 0, 0).ok().filter(|s| s == "Somchai Jaidee"))?;
    }
    let began = Instant::now();
    while !phai_ui::browser::ready(page) && began.elapsed() < WAIT {
        std::thread::sleep(Duration::from_millis(100));
    }
    std::thread::sleep(Duration::from_millis(2500));
    let p = std::env::var("PHAI_SELFTEST_SHOT").map_err(|_| "PHAI_SELFTEST_SHOT names no file".to_string())?;
    phai_ui::shot::save(l, std::path::Path::new(&p)).map_err(|e| e.to_string())?;
    post_close(l);
    Ok(())
}

/// The guide's pictures of the other windows, in the language the program shows (`--thai`), the
/// program started on the practice data with `--select product`: the main window (Browse), the
/// Structure tab, the SQL tab with a JOIN run, a plan, the Database Diagram, a Query window, Edit
/// Rows. Each kept as `<name>-<en|th>.png` in the folder PHAI_SELFTEST_SHOT_DIR names. The words
/// it looks for are the program's own in that language (t()).
fn guide_pictures() -> Result<(), String> {
    use phai_ui::text::t;
    let dir = std::path::PathBuf::from(std::env::var("PHAI_SELFTEST_SHOT_DIR").map_err(|_| "PHAI_SELFTEST_SHOT_DIR names no folder".to_string())?);
    let lang = if phai_ui::text::is_thai() { "th" } else { "en" };
    let shot = |h: HWND, name: &str| -> Result<(), String> {
        phai_ui::win::retheme(h);
        std::thread::sleep(Duration::from_millis(700));
        phai_ui::shot::save(h, &dir.join(format!("{name}-{lang}.png"))).map_err(|e| e.to_string())
    };
    let w = main_window()?;
    wait_until("product's rows in Browse", || cell(w, "browse", 0, 1).ok().filter(|s| !s.is_empty()))?;
    shot(w, "main")?;
    let tabs = phai_ui::ctl::TabControl(ctl(w, "detail_tabs")?);
    tabs.select_tab(1);
    wait_until("product's fields", || cell(w, "fields", 0, 0).ok().filter(|s| !s.is_empty()))?;
    shot(w, "structure")?;
    tabs.select_tab(2);
    type_into(w, "sql", "SELECT p.name, c.name AS category, p.price\r\nFROM product p JOIN category c ON c.id = p.category_id\r\nORDER BY p.price DESC;")?;
    click(w, "run_sql")?;
    wait_until("the JOIN's rows", || cell(w, "sql_results", 0, 0).ok().filter(|s| s == "Cashew Nuts"))?;
    shot(w, "sql-tab")?;
    type_into(w, "sql", "SELECT * FROM order_item WHERE product_id = 1;")?;
    click(w, "sql_plan")?;
    wait_until("the plan", || cell(w, "sql_results", 0, 1).ok().filter(|s| s.contains("SCAN order_item")))?;
    shot(w, "plan")?;
    menu(w, t("Database Diagram"))?;
    let d = window(&format!("{} -", t("Database Diagram")))?;
    shot(d, "diagram")?;
    post_close(d);
    gone(&format!("{} -", t("Database Diagram")))?;
    menu(w, t("Edit Rows"))?;
    let r = window("product -")?;
    wait_until("the rows to edit", || cell(r, "rows", 0, 1).ok().filter(|s| !s.is_empty()))?;
    shot(r, "edit-rows")?;
    post_close(r);
    gone("product -")?;
    menu(w, t("New Query"))?;
    let q = window(&format!("{} -", t("Query")))?;
    type_into(q, "sql", "SELECT c.name, count(o.id) AS orders\r\nFROM customer c LEFT JOIN orders o ON o.customer_id = c.id\r\nGROUP BY c.id\r\nORDER BY orders DESC;")?;
    menu(q, t("Run"))?;
    wait_until("the query's rows", || cell(q, "results", 0, 0).ok().filter(|s| !s.is_empty()))?;
    shot(q, "query")?;
    post_close(q);
    Ok(())
}
