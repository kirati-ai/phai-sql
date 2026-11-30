// Made by Phai Studio from user_dialog.phf - do not change this file; change the form.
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
    "User Account",
    "User name",
    "Password",
    "Password again",
    "Can connect from",
    "This computer only (localhost)",
    "Any computer on the network (%)",
    "Rights",
    "Every right: ALL PRIVILEGES ON *.* (an owner)",
    "Read only the tables ticked (SELECT)",
    "OK",
    "Cancel",
];

const ID_RIGHTS_CLICKED: i32 = 1000;
const ID_OK_CLICKED: i32 = 1001;
const ID_TOOLBAR: i32 = 1999;
const CONTROL_NAME_LABEL: i32 = 2000;
const CONTROL_NAME: i32 = 2001;
const CONTROL_PASSWORD_LABEL: i32 = 2002;
const CONTROL_PASSWORD: i32 = 2003;
const CONTROL_AGAIN_LABEL: i32 = 2004;
const CONTROL_AGAIN: i32 = 2005;
const CONTROL_FROM_LABEL: i32 = 2006;
const CONTROL_FROM_LOCAL: i32 = 2007;
const CONTROL_FROM_ANY: i32 = 2008;
const CONTROL_RIGHTS_LABEL: i32 = 2009;
const CONTROL_RIGHT_ALL: i32 = 2010;
const CONTROL_RIGHT_READ: i32 = 2011;
const CONTROL_TABLES: i32 = 2012;
const CONTROL_PROBLEM: i32 = 2013;
const CONTROL_OK: i32 = 2014;
const CONTROL_CANCEL: i32 = 2015;

/// The window and every control in it, by the ids the form gives them.
pub struct UserDialogUi {
    pub hwnd: HWND,
    pub font: HFONT,
    /// The Label `name_label` on this window: `ui.name_label.` lists what it can do.
    /// ไทย: Label ชื่อ name_label บนหน้าต่างนี้ - พิมพ์ ui.name_label. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub name_label: phai_ui::ctl::Label,
    /// The TextBox `name` on this window: `ui.name.` lists what it can do.
    /// ไทย: TextBox ชื่อ name บนหน้าต่างนี้ - พิมพ์ ui.name. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub name: phai_ui::ctl::TextBox,
    /// The Label `password_label` on this window: `ui.password_label.` lists what it can do.
    /// ไทย: Label ชื่อ password_label บนหน้าต่างนี้ - พิมพ์ ui.password_label. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub password_label: phai_ui::ctl::Label,
    /// The TextBox `password` on this window: `ui.password.` lists what it can do.
    /// ไทย: TextBox ชื่อ password บนหน้าต่างนี้ - พิมพ์ ui.password. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub password: phai_ui::ctl::TextBox,
    /// The Label `again_label` on this window: `ui.again_label.` lists what it can do.
    /// ไทย: Label ชื่อ again_label บนหน้าต่างนี้ - พิมพ์ ui.again_label. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub again_label: phai_ui::ctl::Label,
    /// The TextBox `again` on this window: `ui.again.` lists what it can do.
    /// ไทย: TextBox ชื่อ again บนหน้าต่างนี้ - พิมพ์ ui.again. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub again: phai_ui::ctl::TextBox,
    /// The Label `from_label` on this window: `ui.from_label.` lists what it can do.
    /// ไทย: Label ชื่อ from_label บนหน้าต่างนี้ - พิมพ์ ui.from_label. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub from_label: phai_ui::ctl::Label,
    /// The RadioButton `from_local` on this window: `ui.from_local.` lists what it can do.
    /// ไทย: RadioButton ชื่อ from_local บนหน้าต่างนี้ - พิมพ์ ui.from_local. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub from_local: phai_ui::ctl::RadioButton,
    /// The RadioButton `from_any` on this window: `ui.from_any.` lists what it can do.
    /// ไทย: RadioButton ชื่อ from_any บนหน้าต่างนี้ - พิมพ์ ui.from_any. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub from_any: phai_ui::ctl::RadioButton,
    /// The Label `rights_label` on this window: `ui.rights_label.` lists what it can do.
    /// ไทย: Label ชื่อ rights_label บนหน้าต่างนี้ - พิมพ์ ui.rights_label. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub rights_label: phai_ui::ctl::Label,
    /// The RadioButton `right_all` on this window: `ui.right_all.` lists what it can do.
    /// ไทย: RadioButton ชื่อ right_all บนหน้าต่างนี้ - พิมพ์ ui.right_all. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub right_all: phai_ui::ctl::RadioButton,
    /// The RadioButton `right_read` on this window: `ui.right_read.` lists what it can do.
    /// ไทย: RadioButton ชื่อ right_read บนหน้าต่างนี้ - พิมพ์ ui.right_read. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub right_read: phai_ui::ctl::RadioButton,
    /// The CheckedListBox `tables` on this window: `ui.tables.` lists what it can do.
    /// ไทย: CheckedListBox ชื่อ tables บนหน้าต่างนี้ - พิมพ์ ui.tables. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub tables: phai_ui::ctl::CheckedListBox,
    /// The Label `problem` on this window: `ui.problem.` lists what it can do.
    /// ไทย: Label ชื่อ problem บนหน้าต่างนี้ - พิมพ์ ui.problem. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub problem: phai_ui::ctl::Label,
    /// The Button `ok` on this window: `ui.ok.` lists what it can do.
    /// ไทย: Button ชื่อ ok บนหน้าต่างนี้ - พิมพ์ ui.ok. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub ok: phai_ui::ctl::Button,
    /// The Button `cancel` on this window: `ui.cancel.` lists what it can do.
    /// ไทย: Button ชื่อ cancel บนหน้าต่างนี้ - พิมพ์ ui.cancel. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub cancel: phai_ui::ctl::Button,
    layout: Layout,
}

/// What the window tells the program. Every method does nothing until the program says otherwise.
pub trait UserDialogEvents {
    /// The window is made and about to show.
    fn loaded(&mut self, ui: &UserDialogUi) {}
    fn rights_clicked(&mut self, ui: &UserDialogUi) {}
    fn ok_clicked(&mut self, ui: &UserDialogUi) {}
}

struct Host<E> {
    ui: UserDialogUi,
    events: E,
    /// The program's main window: the program ends with it.
    main: bool,
}

impl UserDialogUi {
    /// Makes the window and runs it until it is closed.
    pub fn run<E: UserDialogEvents + 'static>(events: E) {
        let hwnd = Self::create(events);
        win::run_loop(Some(hwnd));
    }

    /// Makes the window and shows it; the caller runs the message loop.
    pub fn create<E: UserDialogEvents + 'static>(events: E) -> HWND {
        Self::make(None, events)
    }

    /// Opens this window inside `parent`, an MDI container (`is_mdi_container`), as WinForms'
    /// `MdiParent` and `Show()`; it closes with it.
    pub fn show_mdi_child<E: UserDialogEvents + 'static>(parent: HWND, events: E) -> HWND {
        phai_ui::mdi::set_next_parent(parent);
        Self::make(Some(parent), events)
    }

    /// Shows this window beside `owner` (another window of the program) and returns at once,
    /// as `Show()` in WinForms. Closing it leaves the program running.
    pub fn show<E: UserDialogEvents + 'static>(owner: HWND, events: E) -> HWND {
        Self::make(Some(owner), events)
    }

    /// Shows this window over `owner` and waits until it is closed, `owner` taking no input
    /// meanwhile - as `ShowDialog()` in WinForms. What it answers: the DialogResult of the
    /// button that closed it, or `Cancel`.
    pub fn show_dialog<E: UserDialogEvents + 'static>(owner: HWND, events: E) -> phai_ui::form::DialogResult {
        let hwnd = Self::make(Some(owner), events);
        win::modal_loop(hwnd, owner);
        phai_ui::form::take_result(hwnd)
    }

    /// As [`Self::show_dialog`], `events` given back when the window has closed - to read what
    /// was typed in it, as a WinForms form's fields after `ShowDialog()`:
    /// `if let (DialogResult::Ok, Some(f)) = Ui::show_dialog_for(owner, f) { f.answer }`.
    pub fn show_dialog_for<E: UserDialogEvents + 'static>(owner: HWND, events: E) -> (phai_ui::form::DialogResult, Option<E>) {
        let hwnd = Self::make(Some(owner), events);
        phai_ui::form::want_back(hwnd);
        win::modal_loop(hwnd, owner);
        (phai_ui::form::take_result(hwnd), phai_ui::form::take_kept::<E>(hwnd))
    }

    fn make<E: UserDialogEvents + 'static>(owner: Option<HWND>, events: E) -> HWND {
        win::init();
        if let Ok(sheet) = theme::Theme::parse(include_str!("../theme.css")) {
            theme::set_from_form(sheet);
        }
        let class = win::register("Phai.UserDialog", Some(proc_::<E>), None);
        let title = wide(t("User Account"));
        let (style, ex) = phai_ui::form::frame("fixed_dialog", false, false, true, false);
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
            let mut r = RECT { left: 0, top: 0, right: win::px(hwnd, 520), bottom: win::px(hwnd, 470) };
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
            phai_ui::inspect::attach(hwnd, std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/src/user_dialog.phf")));
            hwnd
        }
    }

    fn build(hwnd: HWND) -> UserDialogUi {
        let font = win::font(hwnd, 0, false);
        let dpi = win::dpi(hwnd);
        #[allow(unused_mut)]
        let mut layout = Layout::new((520, 470));
        let name_label = win::label(hwnd, t("User name"), CONTROL_NAME_LABEL, font);
        win::set_css(name_label, "", "name_label");
        layout.add(name_label, Item { bounds: Rect::new(12, 14, 130, 23), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let name = win::edit(hwnd, "", CONTROL_NAME, font, false);
        win::set_css(name, "", "name");
        layout.add(name, Item { bounds: Rect::new(148, 12, 360, 23), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let password_label = win::label(hwnd, t("Password"), CONTROL_PASSWORD_LABEL, font);
        win::set_css(password_label, "", "password_label");
        layout.add(password_label, Item { bounds: Rect::new(12, 46, 130, 23), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let password = win::edit(hwnd, "", CONTROL_PASSWORD, font, true);
        win::set_css(password, "", "password");
        layout.add(password, Item { bounds: Rect::new(148, 44, 360, 23), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let again_label = win::label(hwnd, t("Password again"), CONTROL_AGAIN_LABEL, font);
        win::set_css(again_label, "", "again_label");
        layout.add(again_label, Item { bounds: Rect::new(12, 78, 130, 23), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let again = win::edit(hwnd, "", CONTROL_AGAIN, font, true);
        win::set_css(again, "", "again");
        layout.add(again, Item { bounds: Rect::new(148, 76, 360, 23), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let from_label = win::label(hwnd, t("Can connect from"), CONTROL_FROM_LABEL, font);
        win::set_css(from_label, "", "from_label");
        let _ = win::set_own_style(from_label, "font-weight: bold");
        layout.add(from_label, Item { bounds: Rect::new(12, 114, 300, 20), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let from_local = win::radio(hwnd, t("This computer only (localhost)"), CONTROL_FROM_LOCAL, font, 1, true);
        win::set_css(from_local, "", "from_local");
        layout.add(from_local, Item { bounds: Rect::new(24, 138, 480, 23), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let from_any = win::radio(hwnd, t("Any computer on the network (%)"), CONTROL_FROM_ANY, font, 1, false);
        win::set_css(from_any, "", "from_any");
        layout.add(from_any, Item { bounds: Rect::new(24, 162, 480, 23), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let rights_label = win::label(hwnd, t("Rights"), CONTROL_RIGHTS_LABEL, font);
        win::set_css(rights_label, "", "rights_label");
        let _ = win::set_own_style(rights_label, "font-weight: bold");
        layout.add(rights_label, Item { bounds: Rect::new(12, 198, 300, 20), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let right_all = win::radio(hwnd, t("Every right: ALL PRIVILEGES ON *.* (an owner)"), CONTROL_RIGHT_ALL, font, 2, false);
        win::set_css(right_all, "", "right_all");
        layout.add(right_all, Item { bounds: Rect::new(24, 222, 480, 23), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let right_read = win::radio(hwnd, t("Read only the tables ticked (SELECT)"), CONTROL_RIGHT_READ, font, 2, true);
        win::set_css(right_read, "", "right_read");
        layout.add(right_read, Item { bounds: Rect::new(24, 246, 480, 23), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let tables = phai_ui::extra::checked_list(hwnd, CONTROL_TABLES, font, &[]);
        win::set_css(tables, "", "tables");
        layout.add(tables, Item { bounds: Rect::new(44, 272, 464, 120), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let problem = win::label(hwnd, t(""), CONTROL_PROBLEM, font);
        win::set_css(problem, "muted", "problem");
        layout.add(problem, Item { bounds: Rect::new(12, 400, 496, 23), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let ok = win::button(hwnd, t("OK"), CONTROL_OK, font, false);
        win::set_css(ok, "primary", "ok");
        layout.add(ok, Item { bounds: Rect::new(352, 432, 75, 25), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let cancel = win::button(hwnd, t("Cancel"), CONTROL_CANCEL, font, false);
        win::set_css(cancel, "", "cancel");
        layout.add(cancel, Item { bounds: Rect::new(433, 432, 75, 25), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        UserDialogUi {
            hwnd,
            font,
            name_label: phai_ui::ctl::Label(name_label),
            name: phai_ui::ctl::TextBox(name),
            password_label: phai_ui::ctl::Label(password_label),
            password: phai_ui::ctl::TextBox(password),
            again_label: phai_ui::ctl::Label(again_label),
            again: phai_ui::ctl::TextBox(again),
            from_label: phai_ui::ctl::Label(from_label),
            from_local: phai_ui::ctl::RadioButton(from_local),
            from_any: phai_ui::ctl::RadioButton(from_any),
            rights_label: phai_ui::ctl::Label(rights_label),
            right_all: phai_ui::ctl::RadioButton(right_all),
            right_read: phai_ui::ctl::RadioButton(right_read),
            tables: phai_ui::ctl::CheckedListBox(tables),
            problem: phai_ui::ctl::Label(problem),
            ok: phai_ui::ctl::Button(ok),
            cancel: phai_ui::ctl::Button(cancel),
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

    /// From any thread: `f` runs on the window's thread with the program's UserDialog and the
    /// controls, soon; returns at once - WinForms' BeginInvoke. `false` when the window is gone.
    pub fn begin_invoke<E: UserDialogEvents + 'static>(inv: phai_ui::invoke::Invoker, f: impl FnOnce(&mut E, &UserDialogUi) + Send + 'static) -> bool {
        inv.post(Box::new(move |e, ui| {
            if let (Some(e), Some(ui)) = (e.downcast_mut::<E>(), ui.downcast_ref::<UserDialogUi>()) {
                f(e, ui);
            }
        }))
    }

    /// As [`Self::begin_invoke`], waiting until `f` has run - WinForms' Invoke.
    pub fn invoke<E: UserDialogEvents + 'static>(inv: phai_ui::invoke::Invoker, f: impl FnOnce(&mut E, &UserDialogUi) + Send + 'static) {
        inv.send(Box::new(move |e, ui| {
            if let (Some(e), Some(ui)) = (e.downcast_mut::<E>(), ui.downcast_ref::<UserDialogUi>()) {
                f(e, ui);
            }
        }))
    }

    /// Every word again in the language now chosen - after `phai_ui::text::set_thai`.
    pub fn relabel(&self) {
        win::set_text(self.hwnd, t("User Account"));
        win::set_text(self.name_label, t("User name"));
        win::set_text(self.password_label, t("Password"));
        win::set_text(self.again_label, t("Password again"));
        win::set_text(self.from_label, t("Can connect from"));
        win::set_text(self.from_local, t("This computer only (localhost)"));
        win::set_text(self.from_any, t("Any computer on the network (%)"));
        win::set_text(self.rights_label, t("Rights"));
        win::set_text(self.right_all, t("Every right: ALL PRIVILEGES ON *.* (an owner)"));
        win::set_text(self.right_read, t("Read only the tables ticked (SELECT)"));
        win::set_text(self.problem, t(""));
        win::set_text(self.ok, t("OK"));
        win::set_text(self.cancel, t("Cancel"));
    }
}

extern "system" fn proc_<E: UserDialogEvents + 'static>(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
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
                1 => phai_ui::form::click(ui.ok.hwnd()), // Enter: AcceptButton
                2 => phai_ui::form::click(ui.cancel.hwnd()), // Escape: CancelButton
                CONTROL_RIGHT_ALL if code == 0 => events.rights_clicked(ui),
                CONTROL_RIGHT_READ if code == 0 => events.rights_clicked(ui),
                CONTROL_OK if code == 0 => events.ok_clicked(ui),
                CONTROL_CANCEL if code == 0 => { phai_ui::form::close_with(hwnd, phai_ui::form::DialogResult::Cancel); }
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
