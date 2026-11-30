// Made by Phai Studio from history_window.phf - do not change this file; change the form.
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
    "Query History",
    "Find",
    "Words in the SQL, where it ran, or what came of it",
    "When",
    "Where",
    "Took",
    "Result",
    "SQL",
    "Use",
    "The query back in the SQL box it came from",
    "Open in a Query Window",
    "Delete",
    "Clear History...",
    "Close",
];

const ID_FIND_CHANGED: i32 = 1000;
const ID_USE_CLICKED: i32 = 1001;
const ID_OPEN_QUERY_CLICKED: i32 = 1002;
const ID_DELETE_CLICKED: i32 = 1003;
const ID_CLEAR_ALL_CLICKED: i32 = 1004;
const ID_TOOLBAR: i32 = 1999;
const CONTROL_FIND_LABEL: i32 = 2000;
const CONTROL_FIND: i32 = 2001;
const CONTROL_COUNT: i32 = 2002;
const CONTROL_ENTRIES: i32 = 2003;
const CONTROL_PREVIEW: i32 = 2004;
const CONTROL_USE_QUERY: i32 = 2005;
const CONTROL_OPEN_QUERY: i32 = 2006;
const CONTROL_DELETE: i32 = 2007;
const CONTROL_CLEAR_ALL: i32 = 2008;
const CONTROL_CLOSE: i32 = 2009;

/// The window and every control in it, by the ids the form gives them.
pub struct HistoryWindowUi {
    pub hwnd: HWND,
    pub font: HFONT,
    /// The Label `find_label` on this window: `ui.find_label.` lists what it can do.
    /// ไทย: Label ชื่อ find_label บนหน้าต่างนี้ - พิมพ์ ui.find_label. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub find_label: phai_ui::ctl::Label,
    /// The TextBox `find` on this window: `ui.find.` lists what it can do.
    /// ไทย: TextBox ชื่อ find บนหน้าต่างนี้ - พิมพ์ ui.find. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub find: phai_ui::ctl::TextBox,
    /// The Label `count` on this window: `ui.count.` lists what it can do.
    /// ไทย: Label ชื่อ count บนหน้าต่างนี้ - พิมพ์ ui.count. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub count: phai_ui::ctl::Label,
    /// The Grid `entries` on this window: `ui.entries.` lists what it can do.
    /// ไทย: Grid ชื่อ entries บนหน้าต่างนี้ - พิมพ์ ui.entries. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub entries: phai_ui::ctl::Grid,
    /// The TextBox `preview` on this window: `ui.preview.` lists what it can do.
    /// ไทย: TextBox ชื่อ preview บนหน้าต่างนี้ - พิมพ์ ui.preview. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub preview: phai_ui::ctl::TextBox,
    /// The Button `use_query` on this window: `ui.use_query.` lists what it can do.
    /// ไทย: Button ชื่อ use_query บนหน้าต่างนี้ - พิมพ์ ui.use_query. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub use_query: phai_ui::ctl::Button,
    /// The Button `open_query` on this window: `ui.open_query.` lists what it can do.
    /// ไทย: Button ชื่อ open_query บนหน้าต่างนี้ - พิมพ์ ui.open_query. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub open_query: phai_ui::ctl::Button,
    /// The Button `delete` on this window: `ui.delete.` lists what it can do.
    /// ไทย: Button ชื่อ delete บนหน้าต่างนี้ - พิมพ์ ui.delete. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub delete: phai_ui::ctl::Button,
    /// The Button `clear_all` on this window: `ui.clear_all.` lists what it can do.
    /// ไทย: Button ชื่อ clear_all บนหน้าต่างนี้ - พิมพ์ ui.clear_all. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub clear_all: phai_ui::ctl::Button,
    /// The Button `close` on this window: `ui.close.` lists what it can do.
    /// ไทย: Button ชื่อ close บนหน้าต่างนี้ - พิมพ์ ui.close. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub close: phai_ui::ctl::Button,
    layout: Layout,
}

/// What the window tells the program. Every method does nothing until the program says otherwise.
pub trait HistoryWindowEvents {
    /// The window is made and about to show.
    fn loaded(&mut self, ui: &HistoryWindowUi) {}
    fn find_changed(&mut self, ui: &HistoryWindowUi) {}
    fn use_clicked(&mut self, ui: &HistoryWindowUi) {}
    fn open_query_clicked(&mut self, ui: &HistoryWindowUi) {}
    fn delete_clicked(&mut self, ui: &HistoryWindowUi) {}
    fn clear_all_clicked(&mut self, ui: &HistoryWindowUi) {}
    fn entry_chosen(&mut self, ui: &HistoryWindowUi) {}
}

struct Host<E> {
    ui: HistoryWindowUi,
    events: E,
    /// The program's main window: the program ends with it.
    main: bool,
}

impl HistoryWindowUi {
    /// Makes the window and runs it until it is closed.
    pub fn run<E: HistoryWindowEvents + 'static>(events: E) {
        let hwnd = Self::create(events);
        win::run_loop(Some(hwnd));
    }

    /// Makes the window and shows it; the caller runs the message loop.
    pub fn create<E: HistoryWindowEvents + 'static>(events: E) -> HWND {
        Self::make(None, events)
    }

    /// Opens this window inside `parent`, an MDI container (`is_mdi_container`), as WinForms'
    /// `MdiParent` and `Show()`; it closes with it.
    pub fn show_mdi_child<E: HistoryWindowEvents + 'static>(parent: HWND, events: E) -> HWND {
        phai_ui::mdi::set_next_parent(parent);
        Self::make(Some(parent), events)
    }

    /// Shows this window beside `owner` (another window of the program) and returns at once,
    /// as `Show()` in WinForms. Closing it leaves the program running.
    pub fn show<E: HistoryWindowEvents + 'static>(owner: HWND, events: E) -> HWND {
        Self::make(Some(owner), events)
    }

    /// Shows this window over `owner` and waits until it is closed, `owner` taking no input
    /// meanwhile - as `ShowDialog()` in WinForms. What it answers: the DialogResult of the
    /// button that closed it, or `Cancel`.
    pub fn show_dialog<E: HistoryWindowEvents + 'static>(owner: HWND, events: E) -> phai_ui::form::DialogResult {
        let hwnd = Self::make(Some(owner), events);
        win::modal_loop(hwnd, owner);
        phai_ui::form::take_result(hwnd)
    }

    /// As [`Self::show_dialog`], `events` given back when the window has closed - to read what
    /// was typed in it, as a WinForms form's fields after `ShowDialog()`:
    /// `if let (DialogResult::Ok, Some(f)) = Ui::show_dialog_for(owner, f) { f.answer }`.
    pub fn show_dialog_for<E: HistoryWindowEvents + 'static>(owner: HWND, events: E) -> (phai_ui::form::DialogResult, Option<E>) {
        let hwnd = Self::make(Some(owner), events);
        phai_ui::form::want_back(hwnd);
        win::modal_loop(hwnd, owner);
        (phai_ui::form::take_result(hwnd), phai_ui::form::take_kept::<E>(hwnd))
    }

    fn make<E: HistoryWindowEvents + 'static>(owner: Option<HWND>, events: E) -> HWND {
        win::init();
        if let Ok(sheet) = theme::Theme::parse(include_str!("../theme.css")) {
            theme::set_from_form(sheet);
        }
        let class = win::register("Phai.HistoryWindow", Some(proc_::<E>), None);
        let title = wide(t("Query History"));
        let (style, ex) = phai_ui::form::frame("sizable", true, false, true, false);
        let main = owner.is_none();
        let over = owner;
        unsafe {
            // Inside an MDI container when show_mdi_child asked; a window of its own otherwise.
            let mdi_frame = phai_ui::mdi::take_next();
            let hwnd = match mdi_frame {
                Some(frame) => phai_ui::mdi::create_child(frame, &class, &title, style),
                None => wm::CreateWindowExW(ex, PCWSTR(class.as_ptr()), PCWSTR(title.as_ptr()), style, wm::CW_USEDEFAULT, wm::CW_USEDEFAULT, 100, 100, owner, None, Some(win::instance()), None).unwrap_or_default(),
            };
            let ui = Self::build(hwnd);
            let mut host = Box::new(Host { ui, events, main });
            host.events.loaded(&host.ui);
            win::set_state(hwnd, host);
            win::theme_frame(hwnd);
            phai_ui::form::set_icon(hwnd, include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/phai-dbstudio.ico")));
            let style = wm::GetWindowLongW(hwnd, wm::GWL_STYLE) as u32;
            let ex = wm::GetWindowLongW(hwnd, wm::GWL_EXSTYLE) as u32;
            let mut r = RECT { left: 0, top: 0, right: win::px(hwnd, 820), bottom: win::px(hwnd, 520) };
            let _ = windows::Win32::UI::HiDpi::AdjustWindowRectExForDpi(&mut r, wm::WINDOW_STYLE(style), false, wm::WINDOW_EX_STYLE(ex), win::dpi(hwnd) as u32);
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
            phai_ui::inspect::attach(hwnd, std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/src/history_window.phf")));
            hwnd
        }
    }

    fn build(hwnd: HWND) -> HistoryWindowUi {
        let font = win::font(hwnd, 0, false);
        let dpi = win::dpi(hwnd);
        #[allow(unused_mut)]
        let mut layout = Layout::new((820, 520));
        let find_label = win::label(hwnd, t("Find"), CONTROL_FIND_LABEL, font);
        win::set_css(find_label, "", "find_label");
        layout.add(find_label, Item { bounds: Rect::new(12, 15, 44, 20), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let find = win::edit(hwnd, "", CONTROL_FIND, font, false);
        win::set_css(find, "", "find");
        phai_ui::props::placeholder(find, t("Words in the SQL, where it ran, or what came of it"));
        layout.add(find, Item { bounds: Rect::new(60, 12, 360, 23), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let count = win::label(hwnd, t(""), CONTROL_COUNT, font);
        win::set_css(count, "muted", "count");
        layout.add(count, Item { bounds: Rect::new(430, 15, 378, 20), dock: Dock::None, anchor: Anchor { left: true, top: true, right: true, bottom: false } });
        let entries = phai_ui::grid::grid(hwnd, CONTROL_ENTRIES, font, &[(t("When"), 140), (t("Where"), 190), (t("Took"), 60), (t("Result"), 170), (t("SQL"), 420)]);
        win::set_css(entries, "", "entries");
        phai_ui::props::read_only(entries, true);
        phai_ui::props::allow_add_rows(entries, false);
        phai_ui::props::allow_delete_rows(entries, false);
        phai_ui::props::alternate_row_color(entries, "var(--grid-alt, #fdf6f6)");
        phai_ui::props::header_back_color(entries, "var(--grid-header, #fbeeee)");
        layout.add(entries, Item { bounds: Rect::new(12, 44, 796, 268), dock: Dock::None, anchor: Anchor { left: true, top: true, right: true, bottom: true } });
        let preview = { let e = phai_editor::view::create(hwnd, CONTROL_PREVIEW, "", ""); phai_editor::view::set_language(e, phai_editor::syntax::Language::named("sql")); phai_editor::view::set_framed(e, true); e };
        win::set_css(preview, "", "preview");
        let _ = win::set_own_style(preview, "font-family: Consolas");
        layout.add(preview, Item { bounds: Rect::new(12, 320, 796, 144), dock: Dock::None, anchor: Anchor { left: true, top: false, right: true, bottom: true } });
        let use_query = win::button(hwnd, t("Use"), CONTROL_USE_QUERY, font, false);
        win::set_css(use_query, "primary", "use_query");
        phai_ui::props::tooltip(use_query, t("The query back in the SQL box it came from"));
        layout.add(use_query, Item { bounds: Rect::new(12, 476, 90, 28), dock: Dock::None, anchor: Anchor { left: true, top: false, right: false, bottom: true } });
        let open_query = win::button(hwnd, t("Open in a Query Window"), CONTROL_OPEN_QUERY, font, false);
        win::set_css(open_query, "", "open_query");
        layout.add(open_query, Item { bounds: Rect::new(108, 476, 190, 28), dock: Dock::None, anchor: Anchor { left: true, top: false, right: false, bottom: true } });
        let delete = win::button(hwnd, t("Delete"), CONTROL_DELETE, font, false);
        win::set_css(delete, "", "delete");
        layout.add(delete, Item { bounds: Rect::new(304, 476, 90, 28), dock: Dock::None, anchor: Anchor { left: true, top: false, right: false, bottom: true } });
        let clear_all = win::button(hwnd, t("Clear History..."), CONTROL_CLEAR_ALL, font, false);
        win::set_css(clear_all, "", "clear_all");
        layout.add(clear_all, Item { bounds: Rect::new(400, 476, 130, 28), dock: Dock::None, anchor: Anchor { left: true, top: false, right: false, bottom: true } });
        let close = win::button(hwnd, t("Close"), CONTROL_CLOSE, font, false);
        win::set_css(close, "", "close");
        layout.add(close, Item { bounds: Rect::new(718, 476, 90, 28), dock: Dock::None, anchor: Anchor { left: false, top: false, right: true, bottom: true } });
        phai_ui::events::hook(entries, hwnd, 2003, phai_ui::events::bit(phai_ui::events::DOUBLE_CLICK), false);
        HistoryWindowUi {
            hwnd,
            font,
            find_label: phai_ui::ctl::Label(find_label),
            find: phai_ui::ctl::TextBox(find),
            count: phai_ui::ctl::Label(count),
            entries: phai_ui::ctl::Grid(entries),
            preview: phai_ui::ctl::TextBox(preview),
            use_query: phai_ui::ctl::Button(use_query),
            open_query: phai_ui::ctl::Button(open_query),
            delete: phai_ui::ctl::Button(delete),
            clear_all: phai_ui::ctl::Button(clear_all),
            close: phai_ui::ctl::Button(close),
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

    /// From any thread: `f` runs on the window's thread with the program's HistoryWindow and the
    /// controls, soon; returns at once - WinForms' BeginInvoke. `false` when the window is gone.
    pub fn begin_invoke<E: HistoryWindowEvents + 'static>(inv: phai_ui::invoke::Invoker, f: impl FnOnce(&mut E, &HistoryWindowUi) + Send + 'static) -> bool {
        inv.post(Box::new(move |e, ui| {
            if let (Some(e), Some(ui)) = (e.downcast_mut::<E>(), ui.downcast_ref::<HistoryWindowUi>()) {
                f(e, ui);
            }
        }))
    }

    /// As [`Self::begin_invoke`], waiting until `f` has run - WinForms' Invoke.
    pub fn invoke<E: HistoryWindowEvents + 'static>(inv: phai_ui::invoke::Invoker, f: impl FnOnce(&mut E, &HistoryWindowUi) + Send + 'static) {
        inv.send(Box::new(move |e, ui| {
            if let (Some(e), Some(ui)) = (e.downcast_mut::<E>(), ui.downcast_ref::<HistoryWindowUi>()) {
                f(e, ui);
            }
        }))
    }

    /// Every word again in the language now chosen - after `phai_ui::text::set_thai`.
    pub fn relabel(&self) {
        win::set_text(self.hwnd, t("Query History"));
        win::set_text(self.find_label, t("Find"));
        phai_ui::props::placeholder(self.find.hwnd(), t("Words in the SQL, where it ran, or what came of it"));
        win::set_text(self.count, t(""));
        win::set_text(self.use_query, t("Use"));
        phai_ui::props::tooltip(self.use_query.hwnd(), t("The query back in the SQL box it came from"));
        win::set_text(self.open_query, t("Open in a Query Window"));
        win::set_text(self.delete, t("Delete"));
        win::set_text(self.clear_all, t("Clear History..."));
        win::set_text(self.close, t("Close"));
    }
}

extern "system" fn proc_<E: HistoryWindowEvents + 'static>(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if msg == wm::WM_GETMINMAXINFO {
        phai_ui::form::min_max(hwnd, l, Some((600, 380)), None, false);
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
                1 => phai_ui::form::click(ui.use_query.hwnd()), // Enter: AcceptButton
                2 => phai_ui::form::click(ui.close.hwnd()), // Escape: CancelButton
                CONTROL_FIND if code == 0x0300 => events.find_changed(ui), // EN_CHANGE, win::VALUE_CHANGED
                CONTROL_USE_QUERY if code == 0 => events.use_clicked(ui),
                CONTROL_OPEN_QUERY if code == 0 => events.open_query_clicked(ui),
                CONTROL_DELETE if code == 0 => events.delete_clicked(ui),
                CONTROL_CLEAR_ALL if code == 0 => events.clear_all_clicked(ui),
                CONTROL_CLOSE if code == 0 => { phai_ui::form::close_with(hwnd, phai_ui::form::DialogResult::Cancel); }
                _ => {}
            }
            LRESULT(0)
        }
        wm::WM_NOTIFY => {
            use windows::Win32::UI::Controls as cc;
            let hdr = unsafe { &*(l.0 as *const cc::NMHDR) };
            let Host { ui, events, .. } = host;
            if hdr.idFrom == CONTROL_ENTRIES as usize && hdr.code == cc::LVN_ITEMCHANGED {
                let it = unsafe { &*(l.0 as *const cc::NMLISTVIEW) };
                if it.uNewState & cc::LVIS_SELECTED.0 != 0 && it.uOldState & cc::LVIS_SELECTED.0 == 0 {
                    events.entry_chosen(ui);
                }
            }
            win::def(hwnd, msg, w, l)
        }
        phai_ui::events::WM_EVENT => {
            let Host { ui, events, .. } = host;
            match phai_ui::events::decode(w) {
                (CONTROL_ENTRIES, phai_ui::events::DOUBLE_CLICK) => events.use_clicked(ui),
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
