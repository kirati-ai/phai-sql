// Made by Phai Studio from lessons_window.phf - do not change this file; change the form.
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
    "SQL Lessons",
    "&Lesson",
    "Run",
    "Display Plan",
    "Check My Answer",
    "Previous Lesson",
    "Next Lesson",
    "Reset Practice Data",
    "Close",
    "< Previous",
    "Next >",
    "The practice data made again as it starts: what you changed with Run is gone",
    "Runs the SQL in the box on the practice data (F5)",
    "Plan",
    "The plan the database chooses for the query, without running it (Ctrl+L)",
    "Example",
    "The lesson's example back in the box",
    "Runs your SQL and the answer each on a fresh copy of the practice data and compares them (F6)",
    "Show Answer",
    "Open in a Query",
    "The SQL in a Query window of its own, on the practice data",
    "Result",
    "Ready",
];

const ID_RUN: i32 = 1000;
const ID_PLAN: i32 = 1001;
const ID_CHECK: i32 = 1002;
const ID_PREVIOUS: i32 = 1003;
const ID_NEXT: i32 = 1004;
const ID_RESET: i32 = 1005;
const ID_CLOSE_WINDOW: i32 = 1006;
const ID_LESSON_CHOSEN: i32 = 1007;
const ID_PAGE_MESSAGE: i32 = 1008;
const ID_SHOW_EXAMPLE: i32 = 1009;
const ID_SHOW_ANSWER: i32 = 1010;
const ID_OPEN_QUERY: i32 = 1011;
const ID_TOOLBAR: i32 = 1999;
const CONTROL_LESSONS: i32 = 2000;
const CONTROL_PREVIOUS_BUTTON: i32 = 2001;
const CONTROL_NEXT_BUTTON: i32 = 2002;
const CONTROL_RESET_BUTTON: i32 = 2003;
const CONTROL_PAGE: i32 = 2004;
const CONTROL_SQL: i32 = 2005;
const CONTROL_RUN_BUTTON: i32 = 2006;
const CONTROL_PLAN_BUTTON: i32 = 2007;
const CONTROL_EXAMPLE_BUTTON: i32 = 2008;
const CONTROL_CHECK_BUTTON: i32 = 2009;
const CONTROL_ANSWER_BUTTON: i32 = 2010;
const CONTROL_QUERY_BUTTON: i32 = 2011;
const CONTROL_SAID: i32 = 2012;
const CONTROL_RESULTS: i32 = 2013;
const CONTROL_STATUS: i32 = 2014;

/// The window and every control in it, by the ids the form gives them.
pub struct LessonsWindowUi {
    pub hwnd: HWND,
    pub font: HFONT,
    /// The ListBox `lessons` on this window: `ui.lessons.` lists what it can do.
    /// ไทย: ListBox ชื่อ lessons บนหน้าต่างนี้ - พิมพ์ ui.lessons. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub lessons: phai_ui::ctl::ListBox,
    /// The Button `previous_button` on this window: `ui.previous_button.` lists what it can do.
    /// ไทย: Button ชื่อ previous_button บนหน้าต่างนี้ - พิมพ์ ui.previous_button. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub previous_button: phai_ui::ctl::Button,
    /// The Button `next_button` on this window: `ui.next_button.` lists what it can do.
    /// ไทย: Button ชื่อ next_button บนหน้าต่างนี้ - พิมพ์ ui.next_button. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub next_button: phai_ui::ctl::Button,
    /// The Button `reset_button` on this window: `ui.reset_button.` lists what it can do.
    /// ไทย: Button ชื่อ reset_button บนหน้าต่างนี้ - พิมพ์ ui.reset_button. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub reset_button: phai_ui::ctl::Button,
    /// The WebBrowser `page` on this window: `ui.page.` lists what it can do.
    /// ไทย: WebBrowser ชื่อ page บนหน้าต่างนี้ - พิมพ์ ui.page. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub page: phai_ui::ctl::WebBrowser,
    /// The TextBox `sql` on this window: `ui.sql.` lists what it can do.
    /// ไทย: TextBox ชื่อ sql บนหน้าต่างนี้ - พิมพ์ ui.sql. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub sql: phai_ui::ctl::TextBox,
    /// The Button `run_button` on this window: `ui.run_button.` lists what it can do.
    /// ไทย: Button ชื่อ run_button บนหน้าต่างนี้ - พิมพ์ ui.run_button. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub run_button: phai_ui::ctl::Button,
    /// The Button `plan_button` on this window: `ui.plan_button.` lists what it can do.
    /// ไทย: Button ชื่อ plan_button บนหน้าต่างนี้ - พิมพ์ ui.plan_button. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub plan_button: phai_ui::ctl::Button,
    /// The Button `example_button` on this window: `ui.example_button.` lists what it can do.
    /// ไทย: Button ชื่อ example_button บนหน้าต่างนี้ - พิมพ์ ui.example_button. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub example_button: phai_ui::ctl::Button,
    /// The Button `check_button` on this window: `ui.check_button.` lists what it can do.
    /// ไทย: Button ชื่อ check_button บนหน้าต่างนี้ - พิมพ์ ui.check_button. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub check_button: phai_ui::ctl::Button,
    /// The Button `answer_button` on this window: `ui.answer_button.` lists what it can do.
    /// ไทย: Button ชื่อ answer_button บนหน้าต่างนี้ - พิมพ์ ui.answer_button. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub answer_button: phai_ui::ctl::Button,
    /// The Button `query_button` on this window: `ui.query_button.` lists what it can do.
    /// ไทย: Button ชื่อ query_button บนหน้าต่างนี้ - พิมพ์ ui.query_button. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub query_button: phai_ui::ctl::Button,
    /// The Label `said` on this window: `ui.said.` lists what it can do.
    /// ไทย: Label ชื่อ said บนหน้าต่างนี้ - พิมพ์ ui.said. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub said: phai_ui::ctl::Label,
    /// The Grid `results` on this window: `ui.results.` lists what it can do.
    /// ไทย: Grid ชื่อ results บนหน้าต่างนี้ - พิมพ์ ui.results. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub results: phai_ui::ctl::Grid,
    /// The StatusBar `status` on this window: `ui.status.` lists what it can do.
    /// ไทย: StatusBar ชื่อ status บนหน้าต่างนี้ - พิมพ์ ui.status. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub status: phai_ui::ctl::StatusBar,
    layout: Layout,
}

/// What the window tells the program. Every method does nothing until the program says otherwise.
pub trait LessonsWindowEvents {
    /// The window is made and about to show.
    fn loaded(&mut self, ui: &LessonsWindowUi) {}
    fn run(&mut self, ui: &LessonsWindowUi) {}
    fn plan(&mut self, ui: &LessonsWindowUi) {}
    fn check(&mut self, ui: &LessonsWindowUi) {}
    fn previous(&mut self, ui: &LessonsWindowUi) {}
    fn next(&mut self, ui: &LessonsWindowUi) {}
    fn reset(&mut self, ui: &LessonsWindowUi) {}
    fn close_window(&mut self, ui: &LessonsWindowUi) {}
    fn lesson_chosen(&mut self, ui: &LessonsWindowUi) {}
    fn page_message(&mut self, ui: &LessonsWindowUi) {}
    fn show_example(&mut self, ui: &LessonsWindowUi) {}
    fn show_answer(&mut self, ui: &LessonsWindowUi) {}
    fn open_query(&mut self, ui: &LessonsWindowUi) {}
}

struct Host<E> {
    ui: LessonsWindowUi,
    events: E,
    /// The program's main window: the program ends with it.
    main: bool,
}

impl LessonsWindowUi {
    /// Makes the window and runs it until it is closed.
    pub fn run<E: LessonsWindowEvents + 'static>(events: E) {
        let hwnd = Self::create(events);
        win::run_loop(Some(hwnd));
    }

    /// Makes the window and shows it; the caller runs the message loop.
    pub fn create<E: LessonsWindowEvents + 'static>(events: E) -> HWND {
        Self::make(None, events)
    }

    /// Opens this window inside `parent`, an MDI container (`is_mdi_container`), as WinForms'
    /// `MdiParent` and `Show()`; it closes with it.
    pub fn show_mdi_child<E: LessonsWindowEvents + 'static>(parent: HWND, events: E) -> HWND {
        phai_ui::mdi::set_next_parent(parent);
        Self::make(Some(parent), events)
    }

    /// Shows this window beside `owner` (another window of the program) and returns at once,
    /// as `Show()` in WinForms. Closing it leaves the program running.
    pub fn show<E: LessonsWindowEvents + 'static>(owner: HWND, events: E) -> HWND {
        Self::make(Some(owner), events)
    }

    /// Shows this window over `owner` and waits until it is closed, `owner` taking no input
    /// meanwhile - as `ShowDialog()` in WinForms. What it answers: the DialogResult of the
    /// button that closed it, or `Cancel`.
    pub fn show_dialog<E: LessonsWindowEvents + 'static>(owner: HWND, events: E) -> phai_ui::form::DialogResult {
        let hwnd = Self::make(Some(owner), events);
        win::modal_loop(hwnd, owner);
        phai_ui::form::take_result(hwnd)
    }

    /// As [`Self::show_dialog`], `events` given back when the window has closed - to read what
    /// was typed in it, as a WinForms form's fields after `ShowDialog()`:
    /// `if let (DialogResult::Ok, Some(f)) = Ui::show_dialog_for(owner, f) { f.answer }`.
    pub fn show_dialog_for<E: LessonsWindowEvents + 'static>(owner: HWND, events: E) -> (phai_ui::form::DialogResult, Option<E>) {
        let hwnd = Self::make(Some(owner), events);
        phai_ui::form::want_back(hwnd);
        win::modal_loop(hwnd, owner);
        (phai_ui::form::take_result(hwnd), phai_ui::form::take_kept::<E>(hwnd))
    }

    fn make<E: LessonsWindowEvents + 'static>(owner: Option<HWND>, events: E) -> HWND {
        win::init();
        if let Ok(sheet) = theme::Theme::parse(include_str!("../theme.css")) {
            theme::set_from_form(sheet);
        }
        let class = win::register("Phai.LessonsWindow", Some(proc_::<E>), None);
        let title = wide(t("SQL Lessons"));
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
            let mut r = RECT { left: 0, top: 0, right: win::px(hwnd, 1100), bottom: win::px(hwnd, 800) };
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
            phai_ui::inspect::attach(hwnd, std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/src/lessons_window.phf")));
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
            let s = wide(&format!("{}{}", t("Check My Answer"), "\tF6"));
            let _ = wm::AppendMenuW(m1, wm::MF_STRING, ID_CHECK as usize, PCWSTR(s.as_ptr()));
            let _ = wm::AppendMenuW(m1, wm::MF_SEPARATOR, 0, None);
            let s = wide(&format!("{}{}", t("Previous Lesson"), "\tAlt+Left"));
            let _ = wm::AppendMenuW(m1, wm::MF_STRING, ID_PREVIOUS as usize, PCWSTR(s.as_ptr()));
            let s = wide(&format!("{}{}", t("Next Lesson"), "\tAlt+Right"));
            let _ = wm::AppendMenuW(m1, wm::MF_STRING, ID_NEXT as usize, PCWSTR(s.as_ptr()));
            let _ = wm::AppendMenuW(m1, wm::MF_SEPARATOR, 0, None);
            let s = wide(t("Reset Practice Data"));
            let _ = wm::AppendMenuW(m1, wm::MF_STRING, ID_RESET as usize, PCWSTR(s.as_ptr()));
            let s = wide(t("Close"));
            let _ = wm::AppendMenuW(m1, wm::MF_STRING, ID_CLOSE_WINDOW as usize, PCWSTR(s.as_ptr()));
            let s = wide(t("&Lesson"));
            let _ = wm::AppendMenuW(bar, wm::MF_POPUP, m1.0 as usize, PCWSTR(s.as_ptr()));
            bar
        }
    }

    fn build(hwnd: HWND) -> LessonsWindowUi {
        let font = win::font(hwnd, 0, false);
        let dpi = win::dpi(hwnd);
        #[allow(unused_mut)]
        let mut layout = Layout::new((1100, 800));
        let lessons = phai_ui::extra::list_box(hwnd, CONTROL_LESSONS, font, &[], false, false);
        win::set_css(lessons, "", "lessons");
        layout.add(lessons, Item { bounds: Rect::new(12, 12, 250, 640), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: true } });
        let previous_button = win::button(hwnd, t("< Previous"), CONTROL_PREVIOUS_BUTTON, font, false);
        win::set_css(previous_button, "", "previous_button");
        layout.add(previous_button, Item { bounds: Rect::new(12, 660, 122, 28), dock: Dock::None, anchor: Anchor { left: true, top: false, right: false, bottom: true } });
        let next_button = win::button(hwnd, t("Next >"), CONTROL_NEXT_BUTTON, font, false);
        win::set_css(next_button, "primary", "next_button");
        layout.add(next_button, Item { bounds: Rect::new(140, 660, 122, 28), dock: Dock::None, anchor: Anchor { left: true, top: false, right: false, bottom: true } });
        let reset_button = win::button(hwnd, t("Reset Practice Data"), CONTROL_RESET_BUTTON, font, false);
        win::set_css(reset_button, "", "reset_button");
        phai_ui::props::tooltip(reset_button, t("The practice data made again as it starts: what you changed with Run is gone"));
        layout.add(reset_button, Item { bounds: Rect::new(12, 694, 250, 28), dock: Dock::None, anchor: Anchor { left: true, top: false, right: false, bottom: true } });
        let page = phai_ui::browser::browser(hwnd, CONTROL_PAGE, "");
        win::set_css(page, "", "page");
        layout.add(page, Item { bounds: Rect::new(276, 12, 812, 360), dock: Dock::None, anchor: Anchor { left: true, top: true, right: true, bottom: false } });
        let sql = { let e = phai_editor::view::create(hwnd, CONTROL_SQL, "", ""); phai_editor::view::set_language(e, phai_editor::syntax::Language::named("sql")); phai_editor::view::set_framed(e, true); e };
        win::set_css(sql, "", "sql");
        let _ = win::set_own_style(sql, "font-family: Consolas");
        layout.add(sql, Item { bounds: Rect::new(276, 380, 812, 96), dock: Dock::None, anchor: Anchor { left: true, top: true, right: true, bottom: false } });
        let run_button = win::button(hwnd, t("Run"), CONTROL_RUN_BUTTON, font, false);
        win::set_css(run_button, "primary", "run_button");
        phai_ui::props::tooltip(run_button, t("Runs the SQL in the box on the practice data (F5)"));
        layout.add(run_button, Item { bounds: Rect::new(276, 484, 90, 28), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let plan_button = win::button(hwnd, t("Plan"), CONTROL_PLAN_BUTTON, font, false);
        win::set_css(plan_button, "", "plan_button");
        phai_ui::props::tooltip(plan_button, t("The plan the database chooses for the query, without running it (Ctrl+L)"));
        layout.add(plan_button, Item { bounds: Rect::new(372, 484, 80, 28), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let example_button = win::button(hwnd, t("Example"), CONTROL_EXAMPLE_BUTTON, font, false);
        win::set_css(example_button, "", "example_button");
        phai_ui::props::tooltip(example_button, t("The lesson's example back in the box"));
        layout.add(example_button, Item { bounds: Rect::new(458, 484, 90, 28), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let check_button = win::button(hwnd, t("Check My Answer"), CONTROL_CHECK_BUTTON, font, false);
        win::set_css(check_button, "", "check_button");
        phai_ui::props::tooltip(check_button, t("Runs your SQL and the answer each on a fresh copy of the practice data and compares them (F6)"));
        layout.add(check_button, Item { bounds: Rect::new(554, 484, 150, 28), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let answer_button = win::button(hwnd, t("Show Answer"), CONTROL_ANSWER_BUTTON, font, false);
        win::set_css(answer_button, "", "answer_button");
        layout.add(answer_button, Item { bounds: Rect::new(710, 484, 120, 28), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let query_button = win::button(hwnd, t("Open in a Query"), CONTROL_QUERY_BUTTON, font, false);
        win::set_css(query_button, "", "query_button");
        phai_ui::props::tooltip(query_button, t("The SQL in a Query window of its own, on the practice data"));
        layout.add(query_button, Item { bounds: Rect::new(936, 484, 152, 28), dock: Dock::None, anchor: Anchor { left: false, top: true, right: true, bottom: false } });
        let said = win::label(hwnd, t(""), CONTROL_SAID, font);
        win::set_css(said, "", "said");
        layout.add(said, Item { bounds: Rect::new(276, 518, 812, 34), dock: Dock::None, anchor: Anchor { left: true, top: true, right: true, bottom: false } });
        let results = phai_ui::grid::grid(hwnd, CONTROL_RESULTS, font, &[(t("Result"), 200)]);
        win::set_css(results, "", "results");
        phai_ui::props::read_only(results, true);
        phai_ui::props::alternate_row_color(results, "var(--grid-alt, #fdf6f6)");
        phai_ui::props::header_back_color(results, "var(--grid-header, #fbeeee)");
        layout.add(results, Item { bounds: Rect::new(276, 556, 812, 166), dock: Dock::None, anchor: Anchor { left: true, top: true, right: true, bottom: true } });
        let status = controls::status_bar(hwnd, CONTROL_STATUS, font);
        win::set_css(status, "", "status");
        controls::status_parts(status, &[420]);
        controls::status_text(status, 0, t("Ready"));
        layout.add(status, Item { bounds: Rect::new(0, 0, 0, unscale(controls::status_height(status), dpi)), dock: Dock::Bottom, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        LessonsWindowUi {
            hwnd,
            font,
            lessons: phai_ui::ctl::ListBox(lessons),
            previous_button: phai_ui::ctl::Button(previous_button),
            next_button: phai_ui::ctl::Button(next_button),
            reset_button: phai_ui::ctl::Button(reset_button),
            page: phai_ui::ctl::WebBrowser(page),
            sql: phai_ui::ctl::TextBox(sql),
            run_button: phai_ui::ctl::Button(run_button),
            plan_button: phai_ui::ctl::Button(plan_button),
            example_button: phai_ui::ctl::Button(example_button),
            check_button: phai_ui::ctl::Button(check_button),
            answer_button: phai_ui::ctl::Button(answer_button),
            query_button: phai_ui::ctl::Button(query_button),
            said: phai_ui::ctl::Label(said),
            results: phai_ui::ctl::Grid(results),
            status: phai_ui::ctl::StatusBar(status),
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
        match item { "run" => ID_RUN, "plan" => ID_PLAN, "check" => ID_CHECK, "previous" => ID_PREVIOUS, "next" => ID_NEXT, "reset" => ID_RESET, "close_window" => ID_CLOSE_WINDOW, _ => 0 }
    }

    /// Whether menu item (or toolbar button) `item` is ticked - its id in the form.
    pub fn item_checked(&self, item: &str) -> bool {
        phai_ui::form::item_checked(self.hwnd, None, Self::item_id(item))
    }

    /// Ticks menu item (and toolbar button) `item`, or takes the tick away - Checked.
    pub fn set_item_checked(&self, item: &str, on: bool) {
        phai_ui::form::set_item_checked(self.hwnd, None, Self::item_id(item), on)
    }

    /// Menu bar item `item`'s words now `text`, its shortcut kept - Text. (A relabel makes the menu
    /// again from the form: set it again after one.)
    pub fn set_item_text(&self, item: &str, text: &str) {
        phai_ui::form::set_item_text(self.hwnd, Self::item_id(item), text)
    }

    /// Menu item (and toolbar button) `item` usable or greyed - Enabled.
    pub fn set_item_enabled(&self, item: &str, on: bool) {
        phai_ui::form::set_item_enabled(self.hwnd, None, Self::item_id(item), on)
    }

    fn toolbar_handle(&self) -> isize {
        0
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

    /// From any thread: `f` runs on the window's thread with the program's LessonsWindow and the
    /// controls, soon; returns at once - WinForms' BeginInvoke. `false` when the window is gone.
    pub fn begin_invoke<E: LessonsWindowEvents + 'static>(inv: phai_ui::invoke::Invoker, f: impl FnOnce(&mut E, &LessonsWindowUi) + Send + 'static) -> bool {
        inv.post(Box::new(move |e, ui| {
            if let (Some(e), Some(ui)) = (e.downcast_mut::<E>(), ui.downcast_ref::<LessonsWindowUi>()) {
                f(e, ui);
            }
        }))
    }

    /// As [`Self::begin_invoke`], waiting until `f` has run - WinForms' Invoke.
    pub fn invoke<E: LessonsWindowEvents + 'static>(inv: phai_ui::invoke::Invoker, f: impl FnOnce(&mut E, &LessonsWindowUi) + Send + 'static) {
        inv.send(Box::new(move |e, ui| {
            if let (Some(e), Some(ui)) = (e.downcast_mut::<E>(), ui.downcast_ref::<LessonsWindowUi>()) {
                f(e, ui);
            }
        }))
    }

    /// Every word again in the language now chosen - after `phai_ui::text::set_thai`.
    pub fn relabel(&self) {
        win::set_text(self.hwnd, t("SQL Lessons"));
        unsafe {
            let old = wm::GetMenu(self.hwnd);
            let _ = wm::SetMenu(self.hwnd, Some(Self::menu()));
            let _ = wm::DestroyMenu(old);
        }
        win::set_text(self.previous_button, t("< Previous"));
        win::set_text(self.next_button, t("Next >"));
        win::set_text(self.reset_button, t("Reset Practice Data"));
        phai_ui::props::tooltip(self.reset_button.hwnd(), t("The practice data made again as it starts: what you changed with Run is gone"));
        win::set_text(self.run_button, t("Run"));
        phai_ui::props::tooltip(self.run_button.hwnd(), t("Runs the SQL in the box on the practice data (F5)"));
        win::set_text(self.plan_button, t("Plan"));
        phai_ui::props::tooltip(self.plan_button.hwnd(), t("The plan the database chooses for the query, without running it (Ctrl+L)"));
        win::set_text(self.example_button, t("Example"));
        phai_ui::props::tooltip(self.example_button.hwnd(), t("The lesson's example back in the box"));
        win::set_text(self.check_button, t("Check My Answer"));
        phai_ui::props::tooltip(self.check_button.hwnd(), t("Runs your SQL and the answer each on a fresh copy of the practice data and compares them (F6)"));
        win::set_text(self.answer_button, t("Show Answer"));
        win::set_text(self.query_button, t("Open in a Query"));
        phai_ui::props::tooltip(self.query_button.hwnd(), t("The SQL in a Query window of its own, on the practice data"));
        win::set_text(self.said, t(""));
        controls::status_text(self.status, 0, t("Ready"));
    }
}

extern "system" fn proc_<E: LessonsWindowEvents + 'static>(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if msg == wm::WM_GETMINMAXINFO {
        phai_ui::form::min_max(hwnd, l, Some((900, 640)), None, true);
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
                ID_CHECK => events.check(ui),
                ID_PREVIOUS => events.previous(ui),
                ID_NEXT => events.next(ui),
                ID_RESET => events.reset(ui),
                ID_CLOSE_WINDOW => events.close_window(ui),
                CONTROL_LESSONS if code == phai_ui::extra::LBN_SELCHANGE => events.lesson_chosen(ui),
                CONTROL_PREVIOUS_BUTTON if code == 0 => events.previous(ui),
                CONTROL_NEXT_BUTTON if code == 0 => events.next(ui),
                CONTROL_RESET_BUTTON if code == 0 => events.reset(ui),
                CONTROL_PAGE if code == phai_ui::browser::MESSAGE_RECEIVED => events.page_message(ui), // the page's postMessage
                CONTROL_RUN_BUTTON if code == 0 => events.run(ui),
                CONTROL_PLAN_BUTTON if code == 0 => events.plan(ui),
                CONTROL_EXAMPLE_BUTTON if code == 0 => events.show_example(ui),
                CONTROL_CHECK_BUTTON if code == 0 => events.check(ui),
                CONTROL_ANSWER_BUTTON if code == 0 => events.show_answer(ui),
                CONTROL_QUERY_BUTTON if code == 0 => events.open_query(ui),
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
