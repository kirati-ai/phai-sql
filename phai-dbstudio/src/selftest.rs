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
            other => Err(format!("no scenario {other}")),
        };
        match r {
            Ok(()) => {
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
    let id = if yes { wm::IDYES } else { wm::IDNO };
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

fn paging() -> Result<(), String> {
    let w = main_window()?;
    wait_text(w, "page_info", "Rows 1-25 of 60")?;
    if enabled(w, "prev_page")? || enabled(w, "first_page")? {
        return Err("previous or first clickable on the first page".into());
    }
    click(w, "next_page")?;
    wait_text(w, "page_info", "Rows 26-50 of 60")?;
    if cell(w, "browse", 0, 0)? != "26" {
        return Err(format!("page 2 starts at {}", cell(w, "browse", 0, 0)?));
    }
    click(w, "last_page")?;
    wait_text(w, "page_info", "Rows 51-60 of 60")?;
    if enabled(w, "next_page")? || enabled(w, "last_page")? {
        return Err("next or last clickable on the last page".into());
    }
    click(w, "prev_page")?;
    wait_text(w, "page_info", "Rows 26-50 of 60")?;
    click(w, "first_page")?;
    wait_text(w, "page_info", "Rows 1-25 of 60")?;
    // 50 rows a page, chosen as a person chooses it.
    let combo = ctl(w, "page_size")?;
    let cb = phai_ui::ctl::ComboBox(combo);
    let at = (0..cb.items_count()).position(|i| cb.item(i) == "50").ok_or("no 50 rows a page")?;
    cb.set_selected_index(Some(at));
    let cid = unsafe { wm::GetDlgCtrlID(combo) } as usize;
    let parent = unsafe { wm::GetParent(combo) }.map_err(|e| e.to_string())?;
    // CBN_SELCHANGE, as the list sends it.
    unsafe { wm::PostMessageW(Some(parent), wm::WM_COMMAND, WPARAM((1 << 16) | cid), LPARAM(combo.0 as isize)) }.map_err(|e| e.to_string())?;
    wait_text(w, "page_info", "Rows 1-50 of 60")?;
    wait_until("50 rows shown", || (rows_in(w, "browse").ok() == Some(50)).then_some(()))?;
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
