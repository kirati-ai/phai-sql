// Made by Phai Studio from table_designer.phf - do not change this file; change the form.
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
    "Table Designer",
    "Ready",
    "Table name",
    "Columns",
    "Indexes",
    "Foreign keys",
    "SQL",
    "Name",
    "Data type",
    "Allow nulls",
    "Primary key",
    "Auto number",
    "Default",
    "Add",
    "Remove",
    "Move up",
    "Move down",
    "Unique",
    "References table",
    "Referenced columns",
    "On delete",
    "On update",
    "Save",
    "Close",
];

const ID_DESIGN_CHANGED: i32 = 1000;
const ID_PAGE_CHANGED: i32 = 1001;
const ID_ADD_COLUMN_CLICKED: i32 = 1002;
const ID_REMOVE_COLUMN_CLICKED: i32 = 1003;
const ID_COLUMN_UP_CLICKED: i32 = 1004;
const ID_COLUMN_DOWN_CLICKED: i32 = 1005;
const ID_ADD_INDEX_CLICKED: i32 = 1006;
const ID_REMOVE_INDEX_CLICKED: i32 = 1007;
const ID_ADD_FKEY_CLICKED: i32 = 1008;
const ID_REMOVE_FKEY_CLICKED: i32 = 1009;
const ID_SAVE_CLICKED: i32 = 1010;
const ID_CLOSE_CLICKED: i32 = 1011;
const ID_TOOLBAR: i32 = 1999;
const CONTROL_STATUS: i32 = 2000;
const CONTROL_NAME_LABEL: i32 = 2001;
const CONTROL_TABLE_NAME: i32 = 2002;
const CONTROL_WHERE_LABEL: i32 = 2003;
const CONTROL_PAGES: i32 = 2004;
const CONTROL_COLUMNS: i32 = 2005;
const CONTROL_ADD_COLUMN: i32 = 2006;
const CONTROL_REMOVE_COLUMN: i32 = 2007;
const CONTROL_COLUMN_UP: i32 = 2008;
const CONTROL_COLUMN_DOWN: i32 = 2009;
const CONTROL_INDEXES: i32 = 2010;
const CONTROL_ADD_INDEX: i32 = 2011;
const CONTROL_REMOVE_INDEX: i32 = 2012;
const CONTROL_FKEYS: i32 = 2013;
const CONTROL_ADD_FKEY: i32 = 2014;
const CONTROL_REMOVE_FKEY: i32 = 2015;
const CONTROL_SCRIPT: i32 = 2016;
const CONTROL_HINT: i32 = 2017;
const CONTROL_SAVE: i32 = 2018;
const CONTROL_CLOSE: i32 = 2019;

/// The window and every control in it, by the ids the form gives them.
pub struct TableDesignerUi {
    pub hwnd: HWND,
    pub font: HFONT,
    /// The StatusBar `status` on this window: `ui.status.` lists what it can do.
    /// ไทย: StatusBar ชื่อ status บนหน้าต่างนี้ - พิมพ์ ui.status. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub status: phai_ui::ctl::StatusBar,
    /// The Label `name_label` on this window: `ui.name_label.` lists what it can do.
    /// ไทย: Label ชื่อ name_label บนหน้าต่างนี้ - พิมพ์ ui.name_label. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub name_label: phai_ui::ctl::Label,
    /// The TextBox `table_name` on this window: `ui.table_name.` lists what it can do.
    /// ไทย: TextBox ชื่อ table_name บนหน้าต่างนี้ - พิมพ์ ui.table_name. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub table_name: phai_ui::ctl::TextBox,
    /// The Label `where_label` on this window: `ui.where_label.` lists what it can do.
    /// ไทย: Label ชื่อ where_label บนหน้าต่างนี้ - พิมพ์ ui.where_label. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub where_label: phai_ui::ctl::Label,
    /// The TabControl `pages` on this window: `ui.pages.` lists what it can do.
    /// ไทย: TabControl ชื่อ pages บนหน้าต่างนี้ - พิมพ์ ui.pages. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub pages: phai_ui::ctl::TabControl,
    /// The Grid `columns` on this window: `ui.columns.` lists what it can do.
    /// ไทย: Grid ชื่อ columns บนหน้าต่างนี้ - พิมพ์ ui.columns. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub columns: phai_ui::ctl::Grid,
    /// The Button `add_column` on this window: `ui.add_column.` lists what it can do.
    /// ไทย: Button ชื่อ add_column บนหน้าต่างนี้ - พิมพ์ ui.add_column. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub add_column: phai_ui::ctl::Button,
    /// The Button `remove_column` on this window: `ui.remove_column.` lists what it can do.
    /// ไทย: Button ชื่อ remove_column บนหน้าต่างนี้ - พิมพ์ ui.remove_column. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub remove_column: phai_ui::ctl::Button,
    /// The Button `column_up` on this window: `ui.column_up.` lists what it can do.
    /// ไทย: Button ชื่อ column_up บนหน้าต่างนี้ - พิมพ์ ui.column_up. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub column_up: phai_ui::ctl::Button,
    /// The Button `column_down` on this window: `ui.column_down.` lists what it can do.
    /// ไทย: Button ชื่อ column_down บนหน้าต่างนี้ - พิมพ์ ui.column_down. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub column_down: phai_ui::ctl::Button,
    /// The Grid `indexes` on this window: `ui.indexes.` lists what it can do.
    /// ไทย: Grid ชื่อ indexes บนหน้าต่างนี้ - พิมพ์ ui.indexes. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub indexes: phai_ui::ctl::Grid,
    /// The Button `add_index` on this window: `ui.add_index.` lists what it can do.
    /// ไทย: Button ชื่อ add_index บนหน้าต่างนี้ - พิมพ์ ui.add_index. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub add_index: phai_ui::ctl::Button,
    /// The Button `remove_index` on this window: `ui.remove_index.` lists what it can do.
    /// ไทย: Button ชื่อ remove_index บนหน้าต่างนี้ - พิมพ์ ui.remove_index. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub remove_index: phai_ui::ctl::Button,
    /// The Grid `fkeys` on this window: `ui.fkeys.` lists what it can do.
    /// ไทย: Grid ชื่อ fkeys บนหน้าต่างนี้ - พิมพ์ ui.fkeys. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub fkeys: phai_ui::ctl::Grid,
    /// The Button `add_fkey` on this window: `ui.add_fkey.` lists what it can do.
    /// ไทย: Button ชื่อ add_fkey บนหน้าต่างนี้ - พิมพ์ ui.add_fkey. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub add_fkey: phai_ui::ctl::Button,
    /// The Button `remove_fkey` on this window: `ui.remove_fkey.` lists what it can do.
    /// ไทย: Button ชื่อ remove_fkey บนหน้าต่างนี้ - พิมพ์ ui.remove_fkey. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub remove_fkey: phai_ui::ctl::Button,
    /// The TextBox `script` on this window: `ui.script.` lists what it can do.
    /// ไทย: TextBox ชื่อ script บนหน้าต่างนี้ - พิมพ์ ui.script. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub script: phai_ui::ctl::TextBox,
    /// The Label `hint` on this window: `ui.hint.` lists what it can do.
    /// ไทย: Label ชื่อ hint บนหน้าต่างนี้ - พิมพ์ ui.hint. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub hint: phai_ui::ctl::Label,
    /// The Button `save` on this window: `ui.save.` lists what it can do.
    /// ไทย: Button ชื่อ save บนหน้าต่างนี้ - พิมพ์ ui.save. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub save: phai_ui::ctl::Button,
    /// The Button `close` on this window: `ui.close.` lists what it can do.
    /// ไทย: Button ชื่อ close บนหน้าต่างนี้ - พิมพ์ ui.close. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub close: phai_ui::ctl::Button,
    layout: Layout,
}

/// What the window tells the program. Every method does nothing until the program says otherwise.
pub trait TableDesignerEvents {
    /// The window is made and about to show.
    fn loaded(&mut self, ui: &TableDesignerUi) {}
    fn design_changed(&mut self, ui: &TableDesignerUi) {}
    fn page_changed(&mut self, ui: &TableDesignerUi) {}
    fn add_column_clicked(&mut self, ui: &TableDesignerUi) {}
    fn remove_column_clicked(&mut self, ui: &TableDesignerUi) {}
    fn column_up_clicked(&mut self, ui: &TableDesignerUi) {}
    fn column_down_clicked(&mut self, ui: &TableDesignerUi) {}
    fn add_index_clicked(&mut self, ui: &TableDesignerUi) {}
    fn remove_index_clicked(&mut self, ui: &TableDesignerUi) {}
    fn add_fkey_clicked(&mut self, ui: &TableDesignerUi) {}
    fn remove_fkey_clicked(&mut self, ui: &TableDesignerUi) {}
    fn save_clicked(&mut self, ui: &TableDesignerUi) {}
    fn close_clicked(&mut self, ui: &TableDesignerUi) {}
}

struct Host<E> {
    ui: TableDesignerUi,
    events: E,
    /// The program's main window: the program ends with it.
    main: bool,
}

impl TableDesignerUi {
    /// Makes the window and runs it until it is closed.
    pub fn run<E: TableDesignerEvents + 'static>(events: E) {
        let hwnd = Self::create(events);
        win::run_loop(Some(hwnd));
    }

    /// Makes the window and shows it; the caller runs the message loop.
    pub fn create<E: TableDesignerEvents + 'static>(events: E) -> HWND {
        Self::make(None, events)
    }

    /// Opens this window inside `parent`, an MDI container (`is_mdi_container`), as WinForms'
    /// `MdiParent` and `Show()`; it closes with it.
    pub fn show_mdi_child<E: TableDesignerEvents + 'static>(parent: HWND, events: E) -> HWND {
        phai_ui::mdi::set_next_parent(parent);
        Self::make(Some(parent), events)
    }

    /// Shows this window beside `owner` (another window of the program) and returns at once,
    /// as `Show()` in WinForms. Closing it leaves the program running.
    pub fn show<E: TableDesignerEvents + 'static>(owner: HWND, events: E) -> HWND {
        Self::make(Some(owner), events)
    }

    /// Shows this window over `owner` and waits until it is closed, `owner` taking no input
    /// meanwhile - as `ShowDialog()` in WinForms. What it answers: the DialogResult of the
    /// button that closed it, or `Cancel`.
    pub fn show_dialog<E: TableDesignerEvents + 'static>(owner: HWND, events: E) -> phai_ui::form::DialogResult {
        let hwnd = Self::make(Some(owner), events);
        win::modal_loop(hwnd, owner);
        phai_ui::form::take_result(hwnd)
    }

    /// As [`Self::show_dialog`], `events` given back when the window has closed - to read what
    /// was typed in it, as a WinForms form's fields after `ShowDialog()`:
    /// `if let (DialogResult::Ok, Some(f)) = Ui::show_dialog_for(owner, f) { f.answer }`.
    pub fn show_dialog_for<E: TableDesignerEvents + 'static>(owner: HWND, events: E) -> (phai_ui::form::DialogResult, Option<E>) {
        let hwnd = Self::make(Some(owner), events);
        phai_ui::form::want_back(hwnd);
        win::modal_loop(hwnd, owner);
        (phai_ui::form::take_result(hwnd), phai_ui::form::take_kept::<E>(hwnd))
    }

    fn make<E: TableDesignerEvents + 'static>(owner: Option<HWND>, events: E) -> HWND {
        win::init();
        if let Ok(sheet) = theme::Theme::parse(include_str!("../theme.css")) {
            theme::set_from_form(sheet);
        }
        let class = win::register("Phai.TableDesigner", Some(proc_::<E>), None);
        let title = wide(t("Table Designer"));
        let (style, ex) = phai_ui::form::frame("sizable", true, true, true, false);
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
            let shown = win::visible_flag(host.ui.pages.hwnd());
            host.ui.show_page(if shown { host.ui.pages.selected_index() } else { usize::MAX });
            win::set_state(hwnd, host);
            win::theme_frame(hwnd);
            phai_ui::form::set_icon(hwnd, include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/phai-dbstudio.ico")));
            let style = wm::GetWindowLongW(hwnd, wm::GWL_STYLE) as u32;
            let ex = wm::GetWindowLongW(hwnd, wm::GWL_EXSTYLE) as u32;
            let mut r = RECT { left: 0, top: 0, right: win::px(hwnd, 860), bottom: win::px(hwnd, 560) };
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
            phai_ui::inspect::attach(hwnd, std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/src/table_designer.phf")));
            hwnd
        }
    }

    fn build(hwnd: HWND) -> TableDesignerUi {
        let font = win::font(hwnd, 0, false);
        let dpi = win::dpi(hwnd);
        #[allow(unused_mut)]
        let mut layout = Layout::new((860, 560));
        let status = controls::status_bar(hwnd, CONTROL_STATUS, font);
        win::set_css(status, "", "status");
        controls::status_text(status, 0, t("Ready"));
        layout.add(status, Item { bounds: Rect::new(0, 0, 0, unscale(controls::status_height(status), dpi)), dock: Dock::Bottom, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let name_label = win::label(hwnd, t("Table name"), CONTROL_NAME_LABEL, font);
        win::set_css(name_label, "", "name_label");
        layout.add(name_label, Item { bounds: Rect::new(12, 14, 80, 23), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let table_name = win::edit(hwnd, "", CONTROL_TABLE_NAME, font, false);
        win::set_css(table_name, "", "table_name");
        layout.add(table_name, Item { bounds: Rect::new(96, 12, 260, 23), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let where_label = win::label(hwnd, t(""), CONTROL_WHERE_LABEL, font);
        win::set_css(where_label, "muted", "where_label");
        layout.add(where_label, Item { bounds: Rect::new(372, 14, 476, 23), dock: Dock::None, anchor: Anchor { left: true, top: true, right: true, bottom: false } });
        let pages = controls::tabs(hwnd, CONTROL_PAGES, font, &[t("Columns"), t("Indexes"), t("Foreign keys"), t("SQL")]);
        win::set_css(pages, "", "pages");
        layout.add(pages, Item { bounds: Rect::new(12, 46, 836, 30), dock: Dock::None, anchor: Anchor { left: true, top: true, right: true, bottom: false } });
        let columns = phai_ui::grid::grid(hwnd, CONTROL_COLUMNS, font, &[(t("Name"), 170), (t("Data type"), 150), (t("Allow nulls"), 80), (t("Primary key"), 80), (t("Auto number"), 90), (t("Default"), 150)]);
        win::set_css(columns, "", "columns");
        phai_ui::props::allow_add_rows(columns, false);
        phai_ui::props::allow_delete_rows(columns, false);
        phai_ui::props::allow_filter(columns, false);
        phai_ui::props::header_menu(columns, false);
        phai_ui::grid::set_column(columns, 0, phai_ui::grid::Column { allow_sort: false, ..phai_ui::grid::Column::new() });
        phai_ui::grid::set_column(columns, 1, phai_ui::grid::Column { editor: phai_ui::grid::Editor::Combo(vec![]), allow_sort: false, ..phai_ui::grid::Column::new() });
        phai_ui::grid::set_column(columns, 2, phai_ui::grid::Column { align: phai_ui::grid::Align::Center, editor: phai_ui::grid::Editor::Check, allow_sort: false, ..phai_ui::grid::Column::new() });
        phai_ui::grid::set_column(columns, 3, phai_ui::grid::Column { align: phai_ui::grid::Align::Center, editor: phai_ui::grid::Editor::Check, allow_sort: false, ..phai_ui::grid::Column::new() });
        phai_ui::grid::set_column(columns, 4, phai_ui::grid::Column { align: phai_ui::grid::Align::Center, editor: phai_ui::grid::Editor::Check, allow_sort: false, ..phai_ui::grid::Column::new() });
        phai_ui::grid::set_column(columns, 5, phai_ui::grid::Column { allow_sort: false, ..phai_ui::grid::Column::new() });
        layout.add(columns, Item { bounds: Rect::new(12, 80, 728, 400), dock: Dock::None, anchor: Anchor { left: true, top: true, right: true, bottom: true } });
        let add_column = win::button(hwnd, t("Add"), CONTROL_ADD_COLUMN, font, false);
        win::set_css(add_column, "", "add_column");
        layout.add(add_column, Item { bounds: Rect::new(752, 80, 96, 25), dock: Dock::None, anchor: Anchor { left: false, top: true, right: true, bottom: false } });
        let remove_column = win::button(hwnd, t("Remove"), CONTROL_REMOVE_COLUMN, font, false);
        win::set_css(remove_column, "", "remove_column");
        layout.add(remove_column, Item { bounds: Rect::new(752, 110, 96, 25), dock: Dock::None, anchor: Anchor { left: false, top: true, right: true, bottom: false } });
        let column_up = win::button(hwnd, t("Move up"), CONTROL_COLUMN_UP, font, false);
        win::set_css(column_up, "", "column_up");
        layout.add(column_up, Item { bounds: Rect::new(752, 150, 96, 25), dock: Dock::None, anchor: Anchor { left: false, top: true, right: true, bottom: false } });
        let column_down = win::button(hwnd, t("Move down"), CONTROL_COLUMN_DOWN, font, false);
        win::set_css(column_down, "", "column_down");
        layout.add(column_down, Item { bounds: Rect::new(752, 180, 96, 25), dock: Dock::None, anchor: Anchor { left: false, top: true, right: true, bottom: false } });
        let indexes = phai_ui::grid::grid(hwnd, CONTROL_INDEXES, font, &[(t("Name"), 200), (t("Columns"), 380), (t("Unique"), 80)]);
        win::set_css(indexes, "", "indexes");
        phai_ui::props::allow_add_rows(indexes, false);
        phai_ui::props::allow_delete_rows(indexes, false);
        phai_ui::props::allow_filter(indexes, false);
        phai_ui::props::header_menu(indexes, false);
        phai_ui::grid::set_column(indexes, 0, phai_ui::grid::Column { allow_sort: false, ..phai_ui::grid::Column::new() });
        phai_ui::grid::set_column(indexes, 1, phai_ui::grid::Column { allow_sort: false, ..phai_ui::grid::Column::new() });
        phai_ui::grid::set_column(indexes, 2, phai_ui::grid::Column { align: phai_ui::grid::Align::Center, editor: phai_ui::grid::Editor::Check, allow_sort: false, ..phai_ui::grid::Column::new() });
        win::show_on_page(indexes, false);
        layout.add(indexes, Item { bounds: Rect::new(12, 80, 728, 400), dock: Dock::None, anchor: Anchor { left: true, top: true, right: true, bottom: true } });
        let add_index = win::button(hwnd, t("Add"), CONTROL_ADD_INDEX, font, false);
        win::set_css(add_index, "", "add_index");
        win::show_on_page(add_index, false);
        layout.add(add_index, Item { bounds: Rect::new(752, 80, 96, 25), dock: Dock::None, anchor: Anchor { left: false, top: true, right: true, bottom: false } });
        let remove_index = win::button(hwnd, t("Remove"), CONTROL_REMOVE_INDEX, font, false);
        win::set_css(remove_index, "", "remove_index");
        win::show_on_page(remove_index, false);
        layout.add(remove_index, Item { bounds: Rect::new(752, 110, 96, 25), dock: Dock::None, anchor: Anchor { left: false, top: true, right: true, bottom: false } });
        let fkeys = phai_ui::grid::grid(hwnd, CONTROL_FKEYS, font, &[(t("Name"), 130), (t("Columns"), 120), (t("References table"), 140), (t("Referenced columns"), 130), (t("On delete"), 95), (t("On update"), 95)]);
        win::set_css(fkeys, "", "fkeys");
        phai_ui::props::allow_add_rows(fkeys, false);
        phai_ui::props::allow_delete_rows(fkeys, false);
        phai_ui::props::allow_filter(fkeys, false);
        phai_ui::props::header_menu(fkeys, false);
        phai_ui::grid::set_column(fkeys, 0, phai_ui::grid::Column { allow_sort: false, ..phai_ui::grid::Column::new() });
        phai_ui::grid::set_column(fkeys, 1, phai_ui::grid::Column { allow_sort: false, ..phai_ui::grid::Column::new() });
        phai_ui::grid::set_column(fkeys, 2, phai_ui::grid::Column { editor: phai_ui::grid::Editor::Combo(vec![]), allow_sort: false, ..phai_ui::grid::Column::new() });
        phai_ui::grid::set_column(fkeys, 3, phai_ui::grid::Column { allow_sort: false, ..phai_ui::grid::Column::new() });
        phai_ui::grid::set_column(fkeys, 4, phai_ui::grid::Column { editor: phai_ui::grid::Editor::Combo(vec!["NO ACTION".to_string(), "RESTRICT".to_string(), "CASCADE".to_string(), "SET NULL".to_string(), "SET DEFAULT".to_string()]), allow_sort: false, ..phai_ui::grid::Column::new() });
        phai_ui::grid::set_column(fkeys, 5, phai_ui::grid::Column { editor: phai_ui::grid::Editor::Combo(vec!["NO ACTION".to_string(), "RESTRICT".to_string(), "CASCADE".to_string(), "SET NULL".to_string(), "SET DEFAULT".to_string()]), allow_sort: false, ..phai_ui::grid::Column::new() });
        win::show_on_page(fkeys, false);
        layout.add(fkeys, Item { bounds: Rect::new(12, 80, 728, 400), dock: Dock::None, anchor: Anchor { left: true, top: true, right: true, bottom: true } });
        let add_fkey = win::button(hwnd, t("Add"), CONTROL_ADD_FKEY, font, false);
        win::set_css(add_fkey, "", "add_fkey");
        win::show_on_page(add_fkey, false);
        layout.add(add_fkey, Item { bounds: Rect::new(752, 80, 96, 25), dock: Dock::None, anchor: Anchor { left: false, top: true, right: true, bottom: false } });
        let remove_fkey = win::button(hwnd, t("Remove"), CONTROL_REMOVE_FKEY, font, false);
        win::set_css(remove_fkey, "", "remove_fkey");
        win::show_on_page(remove_fkey, false);
        layout.add(remove_fkey, Item { bounds: Rect::new(752, 110, 96, 25), dock: Dock::None, anchor: Anchor { left: false, top: true, right: true, bottom: false } });
        let script = win::textarea_with(hwnd, "", CONTROL_SCRIPT, font, true, "vertical");
        win::set_css(script, "", "script");
        let _ = win::set_own_style(script, "font-family: Consolas");
        phai_ui::props::read_only(script, true);
        win::show_on_page(script, false);
        layout.add(script, Item { bounds: Rect::new(12, 80, 836, 400), dock: Dock::None, anchor: Anchor { left: true, top: true, right: true, bottom: true } });
        let hint = win::label(hwnd, t(""), CONTROL_HINT, font);
        win::set_css(hint, "muted", "hint");
        layout.add(hint, Item { bounds: Rect::new(12, 496, 640, 23), dock: Dock::None, anchor: Anchor { left: true, top: false, right: true, bottom: true } });
        let save = win::button(hwnd, t("Save"), CONTROL_SAVE, font, false);
        win::set_css(save, "primary", "save");
        layout.add(save, Item { bounds: Rect::new(672, 492, 85, 25), dock: Dock::None, anchor: Anchor { left: false, top: false, right: true, bottom: true } });
        let close = win::button(hwnd, t("Close"), CONTROL_CLOSE, font, false);
        win::set_css(close, "", "close");
        layout.add(close, Item { bounds: Rect::new(763, 492, 85, 25), dock: Dock::None, anchor: Anchor { left: false, top: false, right: true, bottom: true } });
        TableDesignerUi {
            hwnd,
            font,
            status: phai_ui::ctl::StatusBar(status),
            name_label: phai_ui::ctl::Label(name_label),
            table_name: phai_ui::ctl::TextBox(table_name),
            where_label: phai_ui::ctl::Label(where_label),
            pages: phai_ui::ctl::TabControl(pages),
            columns: phai_ui::ctl::Grid(columns),
            add_column: phai_ui::ctl::Button(add_column),
            remove_column: phai_ui::ctl::Button(remove_column),
            column_up: phai_ui::ctl::Button(column_up),
            column_down: phai_ui::ctl::Button(column_down),
            indexes: phai_ui::ctl::Grid(indexes),
            add_index: phai_ui::ctl::Button(add_index),
            remove_index: phai_ui::ctl::Button(remove_index),
            fkeys: phai_ui::ctl::Grid(fkeys),
            add_fkey: phai_ui::ctl::Button(add_fkey),
            remove_fkey: phai_ui::ctl::Button(remove_fkey),
            script: phai_ui::ctl::TextBox(script),
            hint: phai_ui::ctl::Label(hint),
            save: phai_ui::ctl::Button(save),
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

    /// From any thread: `f` runs on the window's thread with the program's TableDesigner and the
    /// controls, soon; returns at once - WinForms' BeginInvoke. `false` when the window is gone.
    pub fn begin_invoke<E: TableDesignerEvents + 'static>(inv: phai_ui::invoke::Invoker, f: impl FnOnce(&mut E, &TableDesignerUi) + Send + 'static) -> bool {
        inv.post(Box::new(move |e, ui| {
            if let (Some(e), Some(ui)) = (e.downcast_mut::<E>(), ui.downcast_ref::<TableDesignerUi>()) {
                f(e, ui);
            }
        }))
    }

    /// As [`Self::begin_invoke`], waiting until `f` has run - WinForms' Invoke.
    pub fn invoke<E: TableDesignerEvents + 'static>(inv: phai_ui::invoke::Invoker, f: impl FnOnce(&mut E, &TableDesignerUi) + Send + 'static) {
        inv.send(Box::new(move |e, ui| {
            if let (Some(e), Some(ui)) = (e.downcast_mut::<E>(), ui.downcast_ref::<TableDesignerUi>()) {
                f(e, ui);
            }
        }))
    }

    /// Every word again in the language now chosen - after `phai_ui::text::set_thai`.
    pub fn relabel(&self) {
        win::set_text(self.hwnd, t("Table Designer"));
        controls::status_text(self.status, 0, t("Ready"));
        win::set_text(self.name_label, t("Table name"));
        win::set_text(self.where_label, t(""));
        controls::tabs_relabel(self.pages.hwnd(), &[t("Columns"), t("Indexes"), t("Foreign keys"), t("SQL")]);
        win::set_text(self.add_column, t("Add"));
        win::set_text(self.remove_column, t("Remove"));
        win::set_text(self.column_up, t("Move up"));
        win::set_text(self.column_down, t("Move down"));
        win::set_text(self.add_index, t("Add"));
        win::set_text(self.remove_index, t("Remove"));
        win::set_text(self.add_fkey, t("Add"));
        win::set_text(self.remove_fkey, t("Remove"));
        win::set_text(self.hint, t(""));
        win::set_text(self.save, t("Save"));
        win::set_text(self.close, t("Close"));
    }

    /// Shows the controls of pages's chosen page and hides its others.
    /// Drawn once when all have changed, so the page does not flicker.
    fn show_page(&self, page: usize) {
        win::without_flicker(self.hwnd, || {
            win::show_on_page(self.columns, page == 0);
            win::show_on_page(self.add_column, page == 0);
            win::show_on_page(self.remove_column, page == 0);
            win::show_on_page(self.column_up, page == 0);
            win::show_on_page(self.column_down, page == 0);
            win::show_on_page(self.indexes, page == 1);
            win::show_on_page(self.add_index, page == 1);
            win::show_on_page(self.remove_index, page == 1);
            win::show_on_page(self.fkeys, page == 2);
            win::show_on_page(self.add_fkey, page == 2);
            win::show_on_page(self.remove_fkey, page == 2);
            win::show_on_page(self.script, page == 3);
        });
    }
}

extern "system" fn proc_<E: TableDesignerEvents + 'static>(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if msg == wm::WM_GETMINMAXINFO {
        phai_ui::form::min_max(hwnd, l, Some((640, 420)), None, false);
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
                2 => phai_ui::form::click(ui.close.hwnd()), // Escape: CancelButton
                CONTROL_TABLE_NAME if code == 0x0300 => events.design_changed(ui), // EN_CHANGE, win::VALUE_CHANGED
                CONTROL_PAGES => { ui.show_page(code as usize); events.page_changed(ui); }
                CONTROL_COLUMNS if code == 0x0300 => events.design_changed(ui), // EN_CHANGE, win::VALUE_CHANGED
                CONTROL_ADD_COLUMN if code == 0 => events.add_column_clicked(ui),
                CONTROL_REMOVE_COLUMN if code == 0 => events.remove_column_clicked(ui),
                CONTROL_COLUMN_UP if code == 0 => events.column_up_clicked(ui),
                CONTROL_COLUMN_DOWN if code == 0 => events.column_down_clicked(ui),
                CONTROL_INDEXES if code == 0x0300 => events.design_changed(ui), // EN_CHANGE, win::VALUE_CHANGED
                CONTROL_ADD_INDEX if code == 0 => events.add_index_clicked(ui),
                CONTROL_REMOVE_INDEX if code == 0 => events.remove_index_clicked(ui),
                CONTROL_FKEYS if code == 0x0300 => events.design_changed(ui), // EN_CHANGE, win::VALUE_CHANGED
                CONTROL_ADD_FKEY if code == 0 => events.add_fkey_clicked(ui),
                CONTROL_REMOVE_FKEY if code == 0 => events.remove_fkey_clicked(ui),
                CONTROL_SAVE if code == 0 => events.save_clicked(ui),
                CONTROL_CLOSE if code == 0 => events.close_clicked(ui),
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
