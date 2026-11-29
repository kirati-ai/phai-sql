// Made by Phai Studio from main_window.phf - do not change this file; change the form.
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
    "Phai Database Studio",
    "&File",
    "Add Connection...",
    "Remove Connection",
    "Key Slots...",
    "New Query",
    "Run SQL File...",
    "Export as SQL...",
    "Exit",
    "&Table",
    "New Table...",
    "Design Table...",
    "Edit Rows",
    "Select Top 1000 Rows",
    "Delete Table...",
    "&View",
    "Refresh",
    "Ready",
    "Name",
    "Type",
    "Null",
    "Key",
    "Default",
];

const ID_ADD_CONNECTION: i32 = 1000;
const ID_REMOVE_CONNECTION: i32 = 1001;
const ID_KEY_SLOTS: i32 = 1002;
const ID_NEW_QUERY: i32 = 1003;
const ID_RUN_SQL_FILE: i32 = 1004;
const ID_EXPORT_SQL: i32 = 1005;
const ID_EXIT: i32 = 1006;
const ID_NEW_TABLE: i32 = 1007;
const ID_DESIGN_TABLE: i32 = 1008;
const ID_EDIT_ROWS: i32 = 1009;
const ID_SELECT_ROWS: i32 = 1010;
const ID_DROP_TABLE: i32 = 1011;
const ID_REFRESH: i32 = 1012;
const ID_EXPLORER_SELECTED: i32 = 1013;
const ID_TOOLBAR: i32 = 1999;
const CONTROL_STATUS: i32 = 2000;
const CONTROL_EXPLORER: i32 = 2001;
const CONTROL_DETAILS: i32 = 2002;

/// The window and every control in it, by the ids the form gives them.
pub struct MainWindowUi {
    pub hwnd: HWND,
    pub font: HFONT,
    pub toolbar: HWND,
    /// The StatusBar `status` on this window: `ui.status.` lists what it can do.
    /// ไทย: StatusBar ชื่อ status บนหน้าต่างนี้ - พิมพ์ ui.status. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub status: phai_ui::ctl::StatusBar,
    /// The TreeView `explorer` on this window: `ui.explorer.` lists what it can do.
    /// ไทย: TreeView ชื่อ explorer บนหน้าต่างนี้ - พิมพ์ ui.explorer. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub explorer: phai_ui::ctl::TreeView,
    /// The ListView `details` on this window: `ui.details.` lists what it can do.
    /// ไทย: ListView ชื่อ details บนหน้าต่างนี้ - พิมพ์ ui.details. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub details: phai_ui::ctl::ListView,
    layout: Layout,
}

/// What the window tells the program. Every method does nothing until the program says otherwise.
pub trait MainWindowEvents {
    /// The window is made and about to show.
    fn loaded(&mut self, ui: &MainWindowUi) {}
    fn add_connection(&mut self, ui: &MainWindowUi) {}
    fn remove_connection(&mut self, ui: &MainWindowUi) {}
    fn key_slots(&mut self, ui: &MainWindowUi) {}
    fn new_query(&mut self, ui: &MainWindowUi) {}
    fn run_sql_file(&mut self, ui: &MainWindowUi) {}
    fn export_sql(&mut self, ui: &MainWindowUi) {}
    fn exit(&mut self, ui: &MainWindowUi) {}
    fn new_table(&mut self, ui: &MainWindowUi) {}
    fn design_table(&mut self, ui: &MainWindowUi) {}
    fn edit_rows(&mut self, ui: &MainWindowUi) {}
    fn select_rows(&mut self, ui: &MainWindowUi) {}
    fn drop_table(&mut self, ui: &MainWindowUi) {}
    fn refresh(&mut self, ui: &MainWindowUi) {}
    fn explorer_selected(&mut self, ui: &MainWindowUi) {}
}

struct Host<E> {
    ui: MainWindowUi,
    events: E,
    /// The program's main window: the program ends with it.
    main: bool,
}

impl MainWindowUi {
    /// Makes the window and runs it until it is closed.
    pub fn run<E: MainWindowEvents + 'static>(events: E) {
        let hwnd = Self::create(events);
        win::run_loop(Some(hwnd));
    }

    /// Makes the window and shows it; the caller runs the message loop.
    pub fn create<E: MainWindowEvents + 'static>(events: E) -> HWND {
        Self::make(None, events)
    }

    /// Opens this window inside `parent`, an MDI container (`is_mdi_container`), as WinForms'
    /// `MdiParent` and `Show()`; it closes with it.
    pub fn show_mdi_child<E: MainWindowEvents + 'static>(parent: HWND, events: E) -> HWND {
        phai_ui::mdi::set_next_parent(parent);
        Self::make(Some(parent), events)
    }

    /// Shows this window beside `owner` (another window of the program) and returns at once,
    /// as `Show()` in WinForms. Closing it leaves the program running.
    pub fn show<E: MainWindowEvents + 'static>(owner: HWND, events: E) -> HWND {
        Self::make(Some(owner), events)
    }

    /// Shows this window over `owner` and waits until it is closed, `owner` taking no input
    /// meanwhile - as `ShowDialog()` in WinForms. What it answers: the DialogResult of the
    /// button that closed it, or `Cancel`.
    pub fn show_dialog<E: MainWindowEvents + 'static>(owner: HWND, events: E) -> phai_ui::form::DialogResult {
        let hwnd = Self::make(Some(owner), events);
        win::modal_loop(hwnd, owner);
        phai_ui::form::take_result(hwnd)
    }

    /// As [`Self::show_dialog`], `events` given back when the window has closed - to read what
    /// was typed in it, as a WinForms form's fields after `ShowDialog()`:
    /// `if let (DialogResult::Ok, Some(f)) = Ui::show_dialog_for(owner, f) { f.answer }`.
    pub fn show_dialog_for<E: MainWindowEvents + 'static>(owner: HWND, events: E) -> (phai_ui::form::DialogResult, Option<E>) {
        let hwnd = Self::make(Some(owner), events);
        phai_ui::form::want_back(hwnd);
        win::modal_loop(hwnd, owner);
        (phai_ui::form::take_result(hwnd), phai_ui::form::take_kept::<E>(hwnd))
    }

    fn make<E: MainWindowEvents + 'static>(owner: Option<HWND>, events: E) -> HWND {
        win::init();
        if let Ok(sheet) = theme::Theme::parse(include_str!("../theme.css")) {
            theme::set(sheet);
        }
        let class = win::register("Phai.MainWindow", Some(proc_::<E>), None);
        let title = wide(t("Phai Database Studio"));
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
            let style = wm::GetWindowLongW(hwnd, wm::GWL_STYLE) as u32;
            let ex = wm::GetWindowLongW(hwnd, wm::GWL_EXSTYLE) as u32;
            let mut r = RECT { left: 0, top: 0, right: win::px(hwnd, 760), bottom: win::px(hwnd, 480) };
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
                win::show_maximized(hwnd);
            }
            // A debug build follows the theme file as it is saved.
            #[cfg(debug_assertions)]
            win::watch_theme(hwnd, std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/theme.css")));
            // F12 in a debug build: the Live Inspector, which saves into the form.
            #[cfg(debug_assertions)]
            phai_ui::inspect::attach(hwnd, std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/src/main_window.phf")));
            hwnd
        }
    }

    fn menu() -> wm::HMENU {
        unsafe {
            let bar = wm::CreateMenu().unwrap_or_default();
            let m1 = wm::CreatePopupMenu().unwrap_or_default();
            let s = wide(&format!("{}{}", t("Add Connection..."), "\tCtrl+N"));
            let _ = wm::AppendMenuW(m1, wm::MF_STRING, ID_ADD_CONNECTION as usize, PCWSTR(s.as_ptr()));
            let s = wide(t("Remove Connection"));
            let _ = wm::AppendMenuW(m1, wm::MF_STRING, ID_REMOVE_CONNECTION as usize, PCWSTR(s.as_ptr()));
            let s = wide(t("Key Slots..."));
            let _ = wm::AppendMenuW(m1, wm::MF_STRING, ID_KEY_SLOTS as usize, PCWSTR(s.as_ptr()));
            let _ = wm::AppendMenuW(m1, wm::MF_SEPARATOR, 0, None);
            let s = wide(&format!("{}{}", t("New Query"), "\tCtrl+Q"));
            let _ = wm::AppendMenuW(m1, wm::MF_STRING, ID_NEW_QUERY as usize, PCWSTR(s.as_ptr()));
            let s = wide(t("Run SQL File..."));
            let _ = wm::AppendMenuW(m1, wm::MF_STRING, ID_RUN_SQL_FILE as usize, PCWSTR(s.as_ptr()));
            let s = wide(t("Export as SQL..."));
            let _ = wm::AppendMenuW(m1, wm::MF_STRING, ID_EXPORT_SQL as usize, PCWSTR(s.as_ptr()));
            let _ = wm::AppendMenuW(m1, wm::MF_SEPARATOR, 0, None);
            let s = wide(t("Exit"));
            let _ = wm::AppendMenuW(m1, wm::MF_STRING, ID_EXIT as usize, PCWSTR(s.as_ptr()));
            let s = wide(t("&File"));
            let _ = wm::AppendMenuW(bar, wm::MF_POPUP, m1.0 as usize, PCWSTR(s.as_ptr()));
            let m2 = wm::CreatePopupMenu().unwrap_or_default();
            let s = wide(&format!("{}{}", t("New Table..."), "\tCtrl+T"));
            let _ = wm::AppendMenuW(m2, wm::MF_STRING, ID_NEW_TABLE as usize, PCWSTR(s.as_ptr()));
            let s = wide(&format!("{}{}", t("Design Table..."), "\tCtrl+D"));
            let _ = wm::AppendMenuW(m2, wm::MF_STRING, ID_DESIGN_TABLE as usize, PCWSTR(s.as_ptr()));
            let s = wide(&format!("{}{}", t("Edit Rows"), "\tCtrl+E"));
            let _ = wm::AppendMenuW(m2, wm::MF_STRING, ID_EDIT_ROWS as usize, PCWSTR(s.as_ptr()));
            let s = wide(t("Select Top 1000 Rows"));
            let _ = wm::AppendMenuW(m2, wm::MF_STRING, ID_SELECT_ROWS as usize, PCWSTR(s.as_ptr()));
            let _ = wm::AppendMenuW(m2, wm::MF_SEPARATOR, 0, None);
            let s = wide(t("Delete Table..."));
            let _ = wm::AppendMenuW(m2, wm::MF_STRING, ID_DROP_TABLE as usize, PCWSTR(s.as_ptr()));
            let s = wide(t("&Table"));
            let _ = wm::AppendMenuW(bar, wm::MF_POPUP, m2.0 as usize, PCWSTR(s.as_ptr()));
            let m3 = wm::CreatePopupMenu().unwrap_or_default();
            let s = wide(&format!("{}{}", t("Refresh"), "\tF5"));
            let _ = wm::AppendMenuW(m3, wm::MF_STRING, ID_REFRESH as usize, PCWSTR(s.as_ptr()));
            let s = wide(t("&View"));
            let _ = wm::AppendMenuW(bar, wm::MF_POPUP, m3.0 as usize, PCWSTR(s.as_ptr()));
            bar
        }
    }

    fn toolbar_items() -> Vec<(i32, &'static str, u16)> {
        vec![
            (ID_ADD_CONNECTION, t("Add Connection..."), phai_ui::icon::glyph::LINK),
            (ID_NEW_QUERY, t("New Query"), phai_ui::icon::glyph::CODE),
            (ID_NEW_TABLE, t("New Table..."), phai_ui::icon::glyph::NEW),
            (ID_DESIGN_TABLE, t("Design Table..."), phai_ui::icon::glyph::LAY_GRID),
            (ID_EDIT_ROWS, t("Edit Rows"), phai_ui::icon::glyph::LIST),
            (ID_REFRESH, t("Refresh"), phai_ui::icon::glyph::REFRESH),
        ]
    }

    fn build(hwnd: HWND) -> MainWindowUi {
        let font = win::font(hwnd, 0, false);
        let dpi = win::dpi(hwnd);
        #[allow(unused_mut)]
        let mut layout = Layout::new((760, 480));
        let toolbar = win::toolbar(hwnd, ID_TOOLBAR, &Self::toolbar_items());
        layout.add(toolbar, Item { bounds: Rect::new(0, 0, 0, win::TOOLBAR_HEIGHT), dock: Dock::Top, anchor: Anchor::default() });
        let status = controls::status_bar(hwnd, CONTROL_STATUS, font);
        win::set_css(status, "", "status");
        controls::status_text(status, 0, t("Ready"));
        layout.add(status, Item { bounds: Rect::new(0, 0, 0, unscale(controls::status_height(status), dpi)), dock: Dock::Bottom, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let explorer = { let h = win::tree(hwnd, CONTROL_EXPLORER, font); win::tree_items(h, &[]); h };
        win::set_css(explorer, "", "explorer");
        layout.add(explorer, Item { bounds: Rect::new(0, 0, 260, 0), dock: Dock::Left, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let details = win::list(hwnd, CONTROL_DETAILS, font, &[(t("Name"), 180), (t("Type"), 120), (t("Null"), 60), (t("Key"), 60), (t("Default"), 160)]);
        win::set_css(details, "", "details");
        layout.add(details, Item { bounds: Rect::new(0, 0, 0, 0), dock: Dock::Fill, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        MainWindowUi {
            hwnd,
            font,
            toolbar,
            status: phai_ui::ctl::StatusBar(status),
            explorer: phai_ui::ctl::TreeView(explorer),
            details: phai_ui::ctl::ListView(details),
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
        match item { "add_connection" => ID_ADD_CONNECTION, "remove_connection" => ID_REMOVE_CONNECTION, "key_slots" => ID_KEY_SLOTS, "new_query" => ID_NEW_QUERY, "run_sql_file" => ID_RUN_SQL_FILE, "export_sql" => ID_EXPORT_SQL, "exit" => ID_EXIT, "new_table" => ID_NEW_TABLE, "design_table" => ID_DESIGN_TABLE, "edit_rows" => ID_EDIT_ROWS, "select_rows" => ID_SELECT_ROWS, "drop_table" => ID_DROP_TABLE, "refresh" => ID_REFRESH, _ => 0 }
    }

    /// Whether menu item (or toolbar button) `item` is ticked - its id in the form.
    pub fn item_checked(&self, item: &str) -> bool {
        phai_ui::form::item_checked(self.hwnd, Some(self.toolbar), Self::item_id(item))
    }

    /// Ticks menu item (and toolbar button) `item`, or takes the tick away - Checked.
    pub fn set_item_checked(&self, item: &str, on: bool) {
        phai_ui::form::set_item_checked(self.hwnd, Some(self.toolbar), Self::item_id(item), on)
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

    /// From any thread: `f` runs on the window's thread with the program's MainWindow and the
    /// controls, soon; returns at once - WinForms' BeginInvoke. `false` when the window is gone.
    pub fn begin_invoke<E: MainWindowEvents + 'static>(inv: phai_ui::invoke::Invoker, f: impl FnOnce(&mut E, &MainWindowUi) + Send + 'static) -> bool {
        inv.post(Box::new(move |e, ui| {
            if let (Some(e), Some(ui)) = (e.downcast_mut::<E>(), ui.downcast_ref::<MainWindowUi>()) {
                f(e, ui);
            }
        }))
    }

    /// As [`Self::begin_invoke`], waiting until `f` has run - WinForms' Invoke.
    pub fn invoke<E: MainWindowEvents + 'static>(inv: phai_ui::invoke::Invoker, f: impl FnOnce(&mut E, &MainWindowUi) + Send + 'static) {
        inv.send(Box::new(move |e, ui| {
            if let (Some(e), Some(ui)) = (e.downcast_mut::<E>(), ui.downcast_ref::<MainWindowUi>()) {
                f(e, ui);
            }
        }))
    }

    /// Every word again in the language now chosen - after `phai_ui::text::set_thai`.
    pub fn relabel(&self) {
        win::set_text(self.hwnd, t("Phai Database Studio"));
        unsafe {
            let old = wm::GetMenu(self.hwnd);
            let _ = wm::SetMenu(self.hwnd, Some(Self::menu()));
            let _ = wm::DestroyMenu(old);
        }
        win::set_toolbar(self.toolbar, &Self::toolbar_items());
        controls::status_text(self.status, 0, t("Ready"));
    }
}

extern "system" fn proc_<E: MainWindowEvents + 'static>(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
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
                ID_ADD_CONNECTION => events.add_connection(ui),
                ID_REMOVE_CONNECTION => events.remove_connection(ui),
                ID_KEY_SLOTS => events.key_slots(ui),
                ID_NEW_QUERY => events.new_query(ui),
                ID_RUN_SQL_FILE => events.run_sql_file(ui),
                ID_EXPORT_SQL => events.export_sql(ui),
                ID_EXIT => events.exit(ui),
                ID_NEW_TABLE => events.new_table(ui),
                ID_DESIGN_TABLE => events.design_table(ui),
                ID_EDIT_ROWS => events.edit_rows(ui),
                ID_SELECT_ROWS => events.select_rows(ui),
                ID_DROP_TABLE => events.drop_table(ui),
                ID_REFRESH => events.refresh(ui),
                _ => {}
            }
            LRESULT(0)
        }
        wm::WM_NOTIFY => {
            use windows::Win32::UI::Controls as cc;
            let hdr = unsafe { &*(l.0 as *const cc::NMHDR) };
            let Host { ui, events, .. } = host;
            if hdr.idFrom == CONTROL_EXPLORER as usize && hdr.code == (-451i32) as u32 { // TVN_SELCHANGEDW
                events.explorer_selected(ui);
            }
            win::def(hwnd, msg, w, l)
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
