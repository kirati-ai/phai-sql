// Made by Phai Studio from query_window.phf - do not change this file; change the form.
// Everything here is written again on every save.

#![allow(dead_code, unused_imports, unused_variables, clippy::all)]

use phai_ui::controls;
use phai_ui::layout::{scale, unscale, Anchor, Dock, Item, Layout, Rect};
use phai_ui::text::t;
use phai_ui::theme;
use phai_ui::win::{self, wide};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{self, HFONT};
use windows::Win32::UI::WindowsAndMessaging as wm;

/// Every English sentence this window shows - for the project's Thai table and its test.
pub const TEXTS: &[&str] = &[
    "Query",
    "&Query",
    "Run",
    "Display Plan",
    "History...",
    "Open SQL File...",
    "Save SQL File...",
    "Export Results to CSV...",
    "Close",
    "Run (F5)",
    "Ready",
    "As text",
    "Result",
];

const ID_RUN: i32 = 1000;
const ID_PLAN: i32 = 1001;
const ID_HISTORY: i32 = 1002;
const ID_OPEN_SQL: i32 = 1003;
const ID_SAVE_SQL: i32 = 1004;
const ID_EXPORT_CSV: i32 = 1005;
const ID_CLOSE_WINDOW: i32 = 1006;
const ID_SET_CHOSEN: i32 = 1007;
const ID_AS_TEXT_CLICKED: i32 = 1008;
const ID_TOOLBAR: i32 = 1999;
const CONTROL_STATUS: i32 = 2000;
const CONTROL_HALVES: i32 = 2001;
const CONTROL_SQL: i32 = 2002;
const CONTROL_SETS: i32 = 2003;
const CONTROL_AS_TEXT: i32 = 2004;
const CONTROL_RESULTS: i32 = 2005;
const CONTROL_TEXT: i32 = 2006;
const CONTROL_MESSAGES: i32 = 2007;

/// The window and every control in it, by the ids the form gives them.
pub struct QueryWindowUi {
    pub hwnd: HWND,
    pub font: HFONT,
    pub toolbar: HWND,
    /// The StatusBar `status` on this window: `ui.status.` lists what it can do.
    /// ไทย: StatusBar ชื่อ status บนหน้าต่างนี้ - พิมพ์ ui.status. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub status: phai_ui::ctl::StatusBar,
    /// The SplitContainer `halves` on this window: `ui.halves.` lists what it can do.
    /// ไทย: SplitContainer ชื่อ halves บนหน้าต่างนี้ - พิมพ์ ui.halves. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub halves: phai_ui::ctl::SplitContainer,
    /// The TextBox `sql` on this window: `ui.sql.` lists what it can do.
    /// ไทย: TextBox ชื่อ sql บนหน้าต่างนี้ - พิมพ์ ui.sql. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub sql: phai_ui::ctl::TextBox,
    /// The ComboBox `sets` on this window: `ui.sets.` lists what it can do.
    /// ไทย: ComboBox ชื่อ sets บนหน้าต่างนี้ - พิมพ์ ui.sets. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub sets: phai_ui::ctl::ComboBox,
    /// The CheckBox `as_text` on this window: `ui.as_text.` lists what it can do.
    /// ไทย: CheckBox ชื่อ as_text บนหน้าต่างนี้ - พิมพ์ ui.as_text. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub as_text: phai_ui::ctl::CheckBox,
    /// The Grid `results` on this window: `ui.results.` lists what it can do.
    /// ไทย: Grid ชื่อ results บนหน้าต่างนี้ - พิมพ์ ui.results. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub results: phai_ui::ctl::Grid,
    /// The TextBox `text` on this window: `ui.text.` lists what it can do.
    /// ไทย: TextBox ชื่อ text บนหน้าต่างนี้ - พิมพ์ ui.text. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub text: phai_ui::ctl::TextBox,
    /// The TextBox `messages` on this window: `ui.messages.` lists what it can do.
    /// ไทย: TextBox ชื่อ messages บนหน้าต่างนี้ - พิมพ์ ui.messages. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub messages: phai_ui::ctl::TextBox,
    layout: Layout,
}

/// What the window tells the program. Every method does nothing until the program says otherwise.
pub trait QueryWindowEvents {
    /// The window is made and about to show.
    fn loaded(&mut self, ui: &QueryWindowUi) {}
    fn run(&mut self, ui: &QueryWindowUi) {}
    fn plan(&mut self, ui: &QueryWindowUi) {}
    fn history(&mut self, ui: &QueryWindowUi) {}
    fn open_sql(&mut self, ui: &QueryWindowUi) {}
    fn save_sql(&mut self, ui: &QueryWindowUi) {}
    fn export_csv(&mut self, ui: &QueryWindowUi) {}
    fn close_window(&mut self, ui: &QueryWindowUi) {}
    fn set_chosen(&mut self, ui: &QueryWindowUi) {}
    fn as_text_clicked(&mut self, ui: &QueryWindowUi) {}
}

struct Host<E> {
    ui: QueryWindowUi,
    events: E,
    /// The program's main window: the program ends with it.
    main: bool,
}

impl QueryWindowUi {
    /// Makes the window and runs it until it is closed.
    pub fn run<E: QueryWindowEvents + 'static>(events: E) {
        let hwnd = Self::create(events);
        win::run_loop(Some(hwnd));
    }

    /// Makes the window and shows it; the caller runs the message loop.
    pub fn create<E: QueryWindowEvents + 'static>(events: E) -> HWND {
        Self::make(None, events)
    }

    /// Opens this window inside `parent`, an MDI container (`is_mdi_container`), as WinForms'
    /// `MdiParent` and `Show()`; it closes with it.
    pub fn show_mdi_child<E: QueryWindowEvents + 'static>(parent: HWND, events: E) -> HWND {
        phai_ui::mdi::set_next_parent(parent);
        Self::make(Some(parent), events)
    }

    /// Shows this window beside `owner` (another window of the program) and returns at once,
    /// as `Show()` in WinForms. Closing it leaves the program running.
    pub fn show<E: QueryWindowEvents + 'static>(owner: HWND, events: E) -> HWND {
        Self::make(Some(owner), events)
    }

    /// Shows this window over `owner` and waits until it is closed, `owner` taking no input
    /// meanwhile - as `ShowDialog()` in WinForms. What it answers: the DialogResult of the
    /// button that closed it, or `Cancel`.
    pub fn show_dialog<E: QueryWindowEvents + 'static>(owner: HWND, events: E) -> phai_ui::form::DialogResult {
        let hwnd = Self::make(Some(owner), events);
        win::modal_loop(hwnd, owner);
        phai_ui::form::take_result(hwnd)
    }

    /// As [`Self::show_dialog`], `events` given back when the window has closed - to read what
    /// was typed in it, as a WinForms form's fields after `ShowDialog()`:
    /// `if let (DialogResult::Ok, Some(f)) = Ui::show_dialog_for(owner, f) { f.answer }`.
    pub fn show_dialog_for<E: QueryWindowEvents + 'static>(owner: HWND, events: E) -> (phai_ui::form::DialogResult, Option<E>) {
        let hwnd = Self::make(Some(owner), events);
        phai_ui::form::want_back(hwnd);
        win::modal_loop(hwnd, owner);
        (phai_ui::form::take_result(hwnd), phai_ui::form::take_kept::<E>(hwnd))
    }

    fn make<E: QueryWindowEvents + 'static>(owner: Option<HWND>, events: E) -> HWND {
        win::init();
        if let Ok(sheet) = theme::Theme::parse(include_str!("../theme.css")) {
            theme::set_from_form(sheet);
        }
        let class = win::register("Phai.QueryWindow", Some(proc_::<E>), None);
        let title = wide(t("Query"));
        let (style, ex) = phai_ui::form::frame("sizable", true, true, true, false);
        let main = owner.is_none();
        let over = owner;
        unsafe {
            // Inside an MDI container when show_mdi_child asked; a window of its own otherwise.
            let mdi_frame = phai_ui::mdi::take_next();
            let hwnd = match mdi_frame {
                Some(frame) => phai_ui::mdi::create_child(frame, &class, &title, style),
                None => wm::CreateWindowExW(ex, PCWSTR(class.as_ptr()), PCWSTR(title.as_ptr()), style, wm::CW_USEDEFAULT, wm::CW_USEDEFAULT, 100, 100, owner, Some(Self::menu()), Some(win::instance()), None).unwrap_or_default(),
            };
            let ui = Self::build(hwnd);
            let mut host = Box::new(Host { ui, events, main });
            host.events.loaded(&host.ui);
            win::set_state(hwnd, host);
            win::theme_frame(hwnd);
            phai_ui::form::set_icon(hwnd, include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/phai-dbstudio.ico")));
            let style = wm::GetWindowLongW(hwnd, wm::GWL_STYLE) as u32;
            let ex = wm::GetWindowLongW(hwnd, wm::GWL_EXSTYLE) as u32;
            let mut r = RECT { left: 0, top: 0, right: win::px(hwnd, 900), bottom: win::px(hwnd, 600) };
            let _ = windows::Win32::UI::HiDpi::AdjustWindowRectExForDpi(&mut r, wm::WINDOW_STYLE(style), true, wm::WINDOW_EX_STYLE(ex), win::dpi(hwnd) as u32);
            let _ = wm::SetWindowPos(hwnd, None, 0, 0, r.right - r.left, r.bottom - r.top, wm::SWP_NOMOVE | wm::SWP_NOZORDER | wm::SWP_NOACTIVATE);
            if mdi_frame.is_some() {
                // Windows places a child form inside its container.
            } else if let Some(o) = over {
                win::center_on(hwnd, o);
            } else {
                win::center_on_screen(hwnd);
            }
            if mdi_frame.is_some() {
                win::show(hwnd, true);
            } else {
                win::show_top(hwnd);
            }
            // A debug build follows the theme file as it is saved.
            #[cfg(debug_assertions)]
            win::watch_theme(hwnd, std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/theme.css")));
            // F12 in a debug build: the Live Inspector, which saves into the form.
            #[cfg(debug_assertions)]
            phai_ui::inspect::attach(hwnd, std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/src/query_window.phf")));
            hwnd
        }
    }

    fn menu() -> wm::HMENU {
        unsafe {
            let bar = wm::CreateMenu().unwrap_or_default();
            let m1 = wm::CreatePopupMenu().unwrap_or_default();
            let s = wide(&format!("{}{}", t("Run"), "\tF5"));
            let _ = wm::AppendMenuW(m1, wm::MF_STRING, ID_RUN as usize, PCWSTR(s.as_ptr()));
            let s = wide(&format!("{}{}", t("Display Plan"), "\tCtrl+L"));
            let _ = wm::AppendMenuW(m1, wm::MF_STRING, ID_PLAN as usize, PCWSTR(s.as_ptr()));
            let s = wide(&format!("{}{}", t("History..."), "\tCtrl+H"));
            let _ = wm::AppendMenuW(m1, wm::MF_STRING, ID_HISTORY as usize, PCWSTR(s.as_ptr()));
            let _ = wm::AppendMenuW(m1, wm::MF_SEPARATOR, 0, None);
            let s = wide(&format!("{}{}", t("Open SQL File..."), "\tCtrl+O"));
            let _ = wm::AppendMenuW(m1, wm::MF_STRING, ID_OPEN_SQL as usize, PCWSTR(s.as_ptr()));
            let s = wide(&format!("{}{}", t("Save SQL File..."), "\tCtrl+S"));
            let _ = wm::AppendMenuW(m1, wm::MF_STRING, ID_SAVE_SQL as usize, PCWSTR(s.as_ptr()));
            let _ = wm::AppendMenuW(m1, wm::MF_SEPARATOR, 0, None);
            let s = wide(t("Export Results to CSV..."));
            let _ = wm::AppendMenuW(m1, wm::MF_STRING, ID_EXPORT_CSV as usize, PCWSTR(s.as_ptr()));
            let _ = wm::AppendMenuW(m1, wm::MF_SEPARATOR, 0, None);
            let s = wide(&format!("{}{}", t("Close"), "\tCtrl+W"));
            let _ = wm::AppendMenuW(m1, wm::MF_STRING, ID_CLOSE_WINDOW as usize, PCWSTR(s.as_ptr()));
            let s = wide(t("&Query"));
            let _ = wm::AppendMenuW(bar, wm::MF_POPUP, m1.0 as usize, PCWSTR(s.as_ptr()));
            bar
        }
    }

    fn toolbar_items() -> Vec<(i32, &'static str, u16)> {
        vec![
            (ID_RUN, t("Run (F5)"), phai_ui::icon::glyph::PLAY),
            (ID_PLAN, t("Display Plan"), phai_ui::icon::glyph::SEARCH),
            (ID_OPEN_SQL, t("Open SQL File..."), phai_ui::icon::glyph::OPEN),
            (ID_SAVE_SQL, t("Save SQL File..."), phai_ui::icon::glyph::SAVE),
            (ID_EXPORT_CSV, t("Export Results to CSV..."), phai_ui::icon::glyph::DOWNLOAD),
        ]
    }

    fn build(hwnd: HWND) -> QueryWindowUi {
        let font = win::font(hwnd, 0, false);
        let dpi = win::dpi(hwnd);
        #[allow(unused_mut)]
        let mut layout = Layout::new((900, 600));
        let toolbar = win::toolbar(hwnd, ID_TOOLBAR, &Self::toolbar_items());
        layout.add(toolbar, Item { bounds: Rect::new(0, 0, 0, win::TOOLBAR_HEIGHT), dock: Dock::Top, anchor: Anchor::default() });
        let status = controls::status_bar(hwnd, CONTROL_STATUS, font);
        win::set_css(status, "", "status");
        controls::status_parts(status, &[160]);
        controls::status_text(status, 0, t("Ready"));
        layout.add(status, Item { bounds: Rect::new(0, 0, 0, unscale(controls::status_height(status), dpi)), dock: Dock::Bottom, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let halves = phai_ui::split::split(hwnd, CONTROL_HALVES, false, 220);
        win::set_css(halves, "", "halves");
        layout.add(halves, Item { bounds: Rect::new(0, 0, 900, 540), dock: Dock::Fill, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let sql = { let e = phai_editor::view::create(hwnd, CONTROL_SQL, "", ""); phai_editor::view::set_language(e, phai_editor::syntax::Language::named("sql")); phai_editor::view::set_framed(e, true); e };
        win::set_css(sql, "", "sql");
        let _ = win::set_own_style(sql, "font-family: Consolas");
        layout.add(sql, Item { bounds: Rect::new(0, 0, 900, 218), dock: Dock::None, anchor: Anchor { left: true, top: true, right: true, bottom: true } });
        let sets = win::combo_with(hwnd, CONTROL_SETS, font, &[], false);
        win::set_css(sets, "", "sets");
        layout.add(sets, Item { bounds: Rect::new(4, 226, 220, 25), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let as_text = win::checkbox(hwnd, t("As text"), CONTROL_AS_TEXT, font, false);
        win::set_css(as_text, "", "as_text");
        layout.add(as_text, Item { bounds: Rect::new(234, 228, 140, 22), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let results = phai_ui::grid::grid(hwnd, CONTROL_RESULTS, font, &[(t("Result"), 200)]);
        win::set_css(results, "", "results");
        phai_ui::props::read_only(results, true);
        phai_ui::props::allow_add_rows(results, false);
        phai_ui::props::allow_delete_rows(results, false);
        layout.add(results, Item { bounds: Rect::new(0, 256, 900, 200), dock: Dock::None, anchor: Anchor { left: true, top: true, right: true, bottom: true } });
        let text = win::textarea_with(hwnd, "", CONTROL_TEXT, font, false, "both");
        win::set_css(text, "", "text");
        let _ = win::set_own_style(text, "font-family: Consolas");
        phai_ui::props::read_only(text, true);
        win::set_held(text, true);
        layout.add(text, Item { bounds: Rect::new(0, 256, 900, 200), dock: Dock::None, anchor: Anchor { left: true, top: true, right: true, bottom: true } });
        let messages = win::textarea_with(hwnd, "", CONTROL_MESSAGES, font, true, "vertical");
        win::set_css(messages, "", "messages");
        let _ = win::set_own_style(messages, "font-family: Consolas");
        phai_ui::props::read_only(messages, true);
        layout.add(messages, Item { bounds: Rect::new(0, 460, 900, 80), dock: Dock::None, anchor: Anchor { left: true, top: false, right: true, bottom: true } });
        layout.add_split(halves, &[sql], &[sets, as_text, results, text, messages]);
        QueryWindowUi {
            hwnd,
            font,
            toolbar,
            status: phai_ui::ctl::StatusBar(status),
            halves: phai_ui::ctl::SplitContainer(halves),
            sql: phai_ui::ctl::TextBox(sql),
            sets: phai_ui::ctl::ComboBox(sets),
            as_text: phai_ui::ctl::CheckBox(as_text),
            results: phai_ui::ctl::Grid(results),
            text: phai_ui::ctl::TextBox(text),
            messages: phai_ui::ctl::TextBox(messages),
            layout,
        }
    }

    /// Closes the window, as its close box would - its FormClosing comes first.
    ///
    /// ไทย: ปิดหน้าต่าง เหมือนกดปุ่มปิด - FormClosing ทำงานก่อน
    /// Example: `ui.close();`
    pub fn close(&self) {
        unsafe {
            let _ = wm::PostMessageW(Some(self.hwnd), wm::WM_CLOSE, WPARAM(0), LPARAM(0));
        }
    }

    fn item_id(item: &str) -> i32 {
        match item { "run" => ID_RUN, "plan" => ID_PLAN, "history" => ID_HISTORY, "open_sql" => ID_OPEN_SQL, "save_sql" => ID_SAVE_SQL, "export_csv" => ID_EXPORT_CSV, "close_window" => ID_CLOSE_WINDOW, _ => 0 }
    }

    /// Whether menu item (or toolbar button) `item` is ticked - its id in the form.
    pub fn item_checked(&self, item: &str) -> bool {
        phai_ui::form::item_checked(self.hwnd, Some(self.toolbar), Self::item_id(item))
    }

    /// Ticks menu item (and toolbar button) `item`, or takes the tick away - Checked.
    pub fn set_item_checked(&self, item: &str, on: bool) {
        phai_ui::form::set_item_checked(self.hwnd, Some(self.toolbar), Self::item_id(item), on)
    }

    /// Menu bar item `item`'s words now `text`, its shortcut kept - Text. (A relabel makes the menu
    /// again from the form: set it again after one.)
    pub fn set_item_text(&self, item: &str, text: &str) {
        phai_ui::form::set_item_text(self.hwnd, Self::item_id(item), text)
    }

    /// Menu item (and toolbar button) `item` usable or greyed - Enabled.
    pub fn set_item_enabled(&self, item: &str, on: bool) {
        phai_ui::form::set_item_enabled(self.hwnd, Some(self.toolbar), Self::item_id(item), on)
    }

    fn toolbar_handle(&self) -> isize {
        self.toolbar.0 as isize
    }

    /// Hides the window; the program keeps running and `ui.show_window()` brings it back.
    ///
    /// ไทย: ซ่อนหน้าต่าง โปรแกรมยังทำงานอยู่ ui.show_window() เรียกกลับมาได้
    /// Example: `ui.hide();`
    pub fn hide(&self) {
        win::show(self.hwnd, false);
    }

    /// Shows the window again after `ui.hide()`.
    ///
    /// ไทย: แสดงหน้าต่างอีกครั้งหลัง ui.hide()
    /// Example: `ui.show_window();`
    pub fn show_window(&self) {
        win::show(self.hwnd, true);
    }

    /// Brings the window to the front, the keyboard on it.
    ///
    /// ไทย: ยกหน้าต่างขึ้นมาข้างหน้า ให้แป้นพิมพ์อยู่ที่มัน
    /// Example: `ui.activate();`
    pub fn activate(&self) {
        unsafe {
            let _ = wm::SetForegroundWindow(self.hwnd);
        }
    }

    /// A message box with the buttons and the icon you choose, its title `caption`; the button
    /// pressed comes back - DialogResult::Yes, No, Ok, Cancel... For a plain notice `ui.alert` is
    /// shorter, for Yes or No `ui.confirm`.
    ///
    /// ไทย: กล่องข้อความที่เลือกปุ่มและไอคอนเองได้ หัวเรื่องคือ caption ได้ปุ่มที่ถูกกดกลับมา (DialogResult::Yes, No, Ok, Cancel...) - แค่แจ้งเฉย ๆ ใช้ ui.alert สั้นกว่า ถามใช่/ไม่ใช่ใช้ ui.confirm
    /// Example: `if ui.message_box("Delete it?", "Files", MessageBoxButtons::YesNo, MessageBoxIcon::Question) == DialogResult::Yes { ... }`
    pub fn message_box(&self, text: &str, caption: &str, buttons: phai_ui::form::MessageBoxButtons, icon: phai_ui::form::MessageBoxIcon) -> phai_ui::form::DialogResult {
        phai_ui::form::message_box(self.hwnd, text, caption, buttons, icon)
    }

    /// Shows a message with an OK button and waits until it is pressed; the title is the
    /// window's - as JavaScript's alert.
    ///
    /// ไทย: แสดงข้อความพร้อมปุ่ม OK แล้วรอจนกด หัวเรื่องเป็นชื่อหน้าต่าง - เหมือน alert ของ JavaScript
    /// Example: `ui.alert("Saved");`
    pub fn alert(&self, text: &str) {
        phai_ui::form::message_box(self.hwnd, text, &self.title(), phai_ui::form::MessageBoxButtons::Ok, phai_ui::form::MessageBoxIcon::Information);
    }

    /// Asks a question with Yes and No buttons: `true` when Yes is pressed - as JavaScript's
    /// confirm.
    ///
    /// ไทย: ถามคำถามที่มีปุ่ม Yes กับ No ได้ true เมื่อกด Yes - เหมือน confirm ของ JavaScript
    /// Example: `if ui.confirm("Delete it?") { ... }`
    pub fn confirm(&self, text: &str) -> bool {
        phai_ui::form::message_box(self.hwnd, text, &self.title(), phai_ui::form::MessageBoxButtons::YesNo, phai_ui::form::MessageBoxIcon::Question) == phai_ui::form::DialogResult::Yes
    }

    /// Asks for words in a small window with a box to type in: what was typed, or `None` when
    /// Cancel is pressed; `default` is in the box at first - as JavaScript's prompt.
    ///
    /// ไทย: ถามให้พิมพ์ในหน้าต่างเล็ก ได้สิ่งที่พิมพ์ หรือ None เมื่อกด Cancel - default คือคำที่ใส่ไว้ให้ก่อน เหมือน prompt ของ JavaScript
    /// Example: `if let Some(name) = ui.prompt("Your name?", "") { ui.alert(&name); }`
    pub fn prompt(&self, prompt: &str, default: &str) -> Option<String> {
        phai_ui::dialogs::ask_fields(Some(self.hwnd), &self.title(), &[phai_ui::dialogs::Field::Text(prompt, default)]).and_then(|a| a.into_iter().next())
    }

    /// Lets the user choose a file to open: its path, or `None` when Cancel is pressed. The
    /// filter is name|pattern - empty for every file.
    ///
    /// ไทย: ให้ผู้ใช้เลือกไฟล์ที่จะเปิด ได้ที่อยู่ไฟล์ หรือ None เมื่อกด Cancel - filter เขียนแบบ ชื่อ|รูปแบบ ว่างไว้คือทุกไฟล์
    /// Example: `if let Some(path) = ui.open_file("Text files|*.txt") { ... }`
    pub fn open_file(&self, filter: &str) -> Option<std::path::PathBuf> {
        phai_ui::components::OpenFileDialog::new(self.hwnd, "", filter, "", "", false).show_dialog()
    }

    /// Lets the user choose where to save a file: its path, or `None` when Cancel is pressed;
    /// `name` is the file name offered at first.
    ///
    /// ไทย: ให้ผู้ใช้เลือกว่าจะบันทึกไฟล์ที่ไหน ได้ที่อยู่ไฟล์ หรือ None เมื่อกด Cancel - name คือชื่อไฟล์ที่เสนอให้ก่อน
    /// Example: `if let Some(path) = ui.save_file("Text files|*.txt", "notes.txt") { ... }`
    pub fn save_file(&self, filter: &str, name: &str) -> Option<std::path::PathBuf> {
        phai_ui::components::SaveFileDialog::new(self.hwnd, "", filter, "", "").show_dialog_named(name)
    }

    /// Lets the user choose a folder: its path, or `None` when Cancel is pressed.
    ///
    /// ไทย: ให้ผู้ใช้เลือกโฟลเดอร์ ได้ที่อยู่โฟลเดอร์ หรือ None เมื่อกด Cancel
    /// Example: `if let Some(folder) = ui.choose_folder() { ... }`
    pub fn choose_folder(&self) -> Option<std::path::PathBuf> {
        phai_ui::components::FolderBrowserDialog::new(self.hwnd, "", "").show_dialog()
    }

    /// Moves the window to the middle of the screen.
    ///
    /// ไทย: ย้ายหน้าต่างไปกลางจอ
    /// Example: `ui.center_to_screen();`
    pub fn center_to_screen(&self) {
        win::center_on_screen(self.hwnd);
    }

    /// The words in the window's title bar.
    ///
    /// ไทย: ข้อความบนแถบชื่อหน้าต่าง
    /// Example: `let t = ui.title();`
    pub fn title(&self) -> String {
        win::text_of(self.hwnd)
    }

    /// Changes the words in the window's title bar.
    ///
    /// ไทย: เปลี่ยนข้อความบนแถบชื่อหน้าต่าง
    /// Example: `ui.set_title("Score book - 2026");`
    pub fn set_title(&self, s: &str) {
        win::set_text(self.hwnd, s);
    }

    /// A handle other threads use to run work on this window's thread - [`Self::begin_invoke`].
    pub fn invoker(&self) -> phai_ui::invoke::Invoker {
        phai_ui::invoke::Invoker::new(self.hwnd)
    }

    /// From any thread: `f` runs on the window's thread with the program's QueryWindow and the
    /// controls, soon; returns at once - WinForms' BeginInvoke. `false` when the window is gone.
    pub fn begin_invoke<E: QueryWindowEvents + 'static>(inv: phai_ui::invoke::Invoker, f: impl FnOnce(&mut E, &QueryWindowUi) + Send + 'static) -> bool {
        inv.post(Box::new(move |e, ui| {
            if let (Some(e), Some(ui)) = (e.downcast_mut::<E>(), ui.downcast_ref::<QueryWindowUi>()) {
                f(e, ui);
            }
        }))
    }

    /// As [`Self::begin_invoke`], waiting until `f` has run - WinForms' Invoke.
    pub fn invoke<E: QueryWindowEvents + 'static>(inv: phai_ui::invoke::Invoker, f: impl FnOnce(&mut E, &QueryWindowUi) + Send + 'static) {
        inv.send(Box::new(move |e, ui| {
            if let (Some(e), Some(ui)) = (e.downcast_mut::<E>(), ui.downcast_ref::<QueryWindowUi>()) {
                f(e, ui);
            }
        }))
    }

    /// Every word again in the language now chosen - after `phai_ui::text::set_thai`.
    pub fn relabel(&self) {
        win::set_text(self.hwnd, t("Query"));
        unsafe {
            let old = wm::GetMenu(self.hwnd);
            let _ = wm::SetMenu(self.hwnd, Some(Self::menu()));
            let _ = wm::DestroyMenu(old);
        }
        win::set_toolbar(self.toolbar, &Self::toolbar_items());
        controls::status_text(self.status, 0, t("Ready"));
        win::set_text(self.as_text, t("As text"));
    }
}

extern "system" fn proc_<E: QueryWindowEvents + 'static>(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if msg == wm::WM_GETMINMAXINFO {
        phai_ui::form::min_max(hwnd, l, Some((480, 320)), None, true);
        return LRESULT(0);
    }
    let Some(host) = (unsafe { win::state::<Host<E>>(hwnd) }) else { return win::def(hwnd, msg, w, l) };
    match msg {
        wm::WM_SIZE => {
            host.ui.layout.apply(hwnd);
            LRESULT(0)
        }
        wm::WM_COMMAND => {
            let (id, code) = (win::loword(w.0) as i32, win::hiword(w.0));
            let Host { ui, events, .. } = host;
            match id {
                ID_RUN => events.run(ui),
                ID_PLAN => events.plan(ui),
                ID_HISTORY => events.history(ui),
                ID_OPEN_SQL => events.open_sql(ui),
                ID_SAVE_SQL => events.save_sql(ui),
                ID_EXPORT_CSV => events.export_csv(ui),
                ID_CLOSE_WINDOW => events.close_window(ui),
                CONTROL_SETS if code == 1 => events.set_chosen(ui), // CBN_SELCHANGE
                CONTROL_AS_TEXT if code == 0 => events.as_text_clicked(ui),
                _ => {}
            }
            LRESULT(0)
        }
        phai_ui::invoke::WM_INVOKE => {
            // Work handed over from another thread (begin_invoke, invoke).
            LRESULT(unsafe { phai_ui::invoke::run(l, &mut host.events, &host.ui) })
        }
        0x02E0 => {
            // WM_DPICHANGED: the window, its font and its icons at the new scale.
            let r = unsafe { &*(l.0 as *const RECT) };
            unsafe {
                let _ = wm::SetWindowPos(hwnd, None, r.left, r.top, r.right - r.left, r.bottom - r.top, wm::SWP_NOZORDER | wm::SWP_NOACTIVATE);
                let _ = Gdi::DeleteObject(host.ui.font.into());
            }
            host.ui.font = win::font(hwnd, 0, false);
            win::set_font_all(hwnd, host.ui.font);
            win::retheme(hwnd);
            host.ui.layout.apply(hwnd);
            LRESULT(0)
        }
        wm::WM_DESTROY => {
            // The program ends with its main window; a window shown over another only closes.
            if host.main {
                unsafe { wm::PostQuitMessage(0) };
            }
            LRESULT(0)
        }
        wm::WM_NCDESTROY => {
            if let Some(host) = unsafe { win::take_state::<Host<E>>(hwnd) } {
                unsafe {
                    let _ = Gdi::DeleteObject(host.ui.font.into());
                }
                // Given back to show_dialog_for, when it asked.
                phai_ui::form::keep(hwnd, Box::new(host.events));
            }
            win::def(hwnd, msg, w, l)
        }
        _ => win::def(hwnd, msg, w, l),
    }
}
