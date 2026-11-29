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
