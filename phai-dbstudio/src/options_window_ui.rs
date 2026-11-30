// Made by Phai Studio from options_window.phf - do not change this file; change the form.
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
    "Options",
    "General",
    "Fonts and Colors",
    "SQL Editor",
    "Query Execution",
    "Query Results",
    "Results to Grid",
    "Results to Text",
    "Commands",
    "Language",
    "English",
    "Thai",
    "Menus and windows change at once; words the program writes as it works change as they are written next.",
    "Color theme:",
    "Use the Windows setting",
    "Light",
    "Dark",
    "Show settings for:",
    "Text Editor",
    "Grid Results",
    "Text Results",
    "Font:",
    "Size:",
    "Sample",
    "AaBbCcXxYyZz 0123 ภาษาไทย",
    "Display items:",
    "Keyword",
    "Type",
    "String",
    "Number",
    "Comment",
    "Accent",
    "Item color:",
    "Choose...",
    "Default",
    "Line numbers",
    "Highlight the matching bracket",
    "Tab size:",
    "Insert spaces",
    "Keep tabs",
    "Rows a result keeps at most (SET ROWCOUNT):",
    "Execution time-out, seconds (0 = none):",
    "The time-out stops a statement on a phai-sql file. A server's own limits are set on the server.",
    "Default destination for results:",
    "Results to grid",
    "Results to text",
    "Play a sound when a query is done",
    "Include column headers when copying",
    "Output format:",
    "Column aligned",
    "Comma delimited",
    "Tab delimited",
    "Space delimited",
    "Include column headers in the result set",
    "Most characters shown in each column:",
    "Value for Select Top <n> Rows command:",
    "Value for Edit Top <n> Rows command:",
    "Rows on a page of Browse:",
    "Reset All",
    "OK",
    "Cancel",
];

const ID_PAGE_CHOSEN: i32 = 1000;
const ID_THEME_CHANGED: i32 = 1001;
const ID_FONT_FOR_CHANGED: i32 = 1002;
const ID_FONT_CHANGED: i32 = 1003;
const ID_COLOR_ITEM_CHOSEN: i32 = 1004;
const ID_CHOOSE_COLOR_CLICKED: i32 = 1005;
const ID_DEFAULT_COLOR_CLICKED: i32 = 1006;
const ID_RESET_CLICKED: i32 = 1007;
const ID_OK_CLICKED: i32 = 1008;
const ID_CANCEL_CLICKED: i32 = 1009;
const ID_TOOLBAR: i32 = 1999;
const CONTROL_PAGES: i32 = 2000;
const CONTROL_PAGE_TABS: i32 = 2001;
const CONTROL_HEADING: i32 = 2002;
const CONTROL_LANGUAGE_LABEL: i32 = 2003;
const CONTROL_ENGLISH: i32 = 2004;
const CONTROL_THAI: i32 = 2005;
const CONTROL_LANGUAGE_NOTE: i32 = 2006;
const CONTROL_THEME_LABEL: i32 = 2007;
const CONTROL_THEME: i32 = 2008;
const CONTROL_FONT_FOR_LABEL: i32 = 2009;
const CONTROL_FONT_FOR: i32 = 2010;
const CONTROL_FONT_NAME_LABEL: i32 = 2011;
const CONTROL_FONT_NAME: i32 = 2012;
const CONTROL_FONT_SIZE_LABEL: i32 = 2013;
const CONTROL_FONT_SIZE: i32 = 2014;
const CONTROL_SAMPLE_LABEL: i32 = 2015;
const CONTROL_SAMPLE: i32 = 2016;
const CONTROL_COLOR_ITEMS_LABEL: i32 = 2017;
const CONTROL_COLOR_ITEMS: i32 = 2018;
const CONTROL_ITEM_COLOR_LABEL: i32 = 2019;
const CONTROL_COLOR_SWATCH: i32 = 2020;
const CONTROL_COLOR_VALUE: i32 = 2021;
const CONTROL_CHOOSE_COLOR: i32 = 2022;
const CONTROL_DEFAULT_COLOR: i32 = 2023;
const CONTROL_LINE_NUMBERS: i32 = 2024;
const CONTROL_BRACES: i32 = 2025;
const CONTROL_TAB_SIZE_LABEL: i32 = 2026;
const CONTROL_TAB_SIZE: i32 = 2027;
const CONTROL_SPACES: i32 = 2028;
const CONTROL_KEEP_TABS: i32 = 2029;
const CONTROL_RESULT_ROWS_LABEL: i32 = 2030;
const CONTROL_RESULT_ROWS: i32 = 2031;
const CONTROL_TIMEOUT_LABEL: i32 = 2032;
const CONTROL_TIMEOUT: i32 = 2033;
const CONTROL_TIMEOUT_NOTE: i32 = 2034;
const CONTROL_DESTINATION_LABEL: i32 = 2035;
const CONTROL_DESTINATION: i32 = 2036;
const CONTROL_BEEP: i32 = 2037;
const CONTROL_COPY_HEADERS: i32 = 2038;
const CONTROL_TEXT_FORMAT_LABEL: i32 = 2039;
const CONTROL_TEXT_FORMAT: i32 = 2040;
const CONTROL_TEXT_HEADERS: i32 = 2041;
const CONTROL_TEXT_WIDTH_LABEL: i32 = 2042;
const CONTROL_TEXT_WIDTH: i32 = 2043;
const CONTROL_SELECT_TOP_LABEL: i32 = 2044;
const CONTROL_SELECT_TOP: i32 = 2045;
const CONTROL_EDIT_TOP_LABEL: i32 = 2046;
const CONTROL_EDIT_TOP: i32 = 2047;
const CONTROL_BROWSE_PAGE_LABEL: i32 = 2048;
const CONTROL_BROWSE_PAGE: i32 = 2049;
const CONTROL_RESET: i32 = 2050;
const CONTROL_OK: i32 = 2051;
const CONTROL_CANCEL: i32 = 2052;

/// The window and every control in it, by the ids the form gives them.
pub struct OptionsWindowUi {
    pub hwnd: HWND,
    pub font: HFONT,
    /// The TreeView `pages` on this window: `ui.pages.` lists what it can do.
    /// ไทย: TreeView ชื่อ pages บนหน้าต่างนี้ - พิมพ์ ui.pages. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub pages: phai_ui::ctl::TreeView,
    /// The TabControl `page_tabs` on this window: `ui.page_tabs.` lists what it can do.
    /// ไทย: TabControl ชื่อ page_tabs บนหน้าต่างนี้ - พิมพ์ ui.page_tabs. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub page_tabs: phai_ui::ctl::TabControl,
    /// The Label `heading` on this window: `ui.heading.` lists what it can do.
    /// ไทย: Label ชื่อ heading บนหน้าต่างนี้ - พิมพ์ ui.heading. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub heading: phai_ui::ctl::Label,
    /// The Label `language_label` on this window: `ui.language_label.` lists what it can do.
    /// ไทย: Label ชื่อ language_label บนหน้าต่างนี้ - พิมพ์ ui.language_label. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub language_label: phai_ui::ctl::Label,
    /// The RadioButton `english` on this window: `ui.english.` lists what it can do.
    /// ไทย: RadioButton ชื่อ english บนหน้าต่างนี้ - พิมพ์ ui.english. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub english: phai_ui::ctl::RadioButton,
    /// The RadioButton `thai` on this window: `ui.thai.` lists what it can do.
    /// ไทย: RadioButton ชื่อ thai บนหน้าต่างนี้ - พิมพ์ ui.thai. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub thai: phai_ui::ctl::RadioButton,
    /// The Label `language_note` on this window: `ui.language_note.` lists what it can do.
    /// ไทย: Label ชื่อ language_note บนหน้าต่างนี้ - พิมพ์ ui.language_note. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub language_note: phai_ui::ctl::Label,
    /// The Label `theme_label` on this window: `ui.theme_label.` lists what it can do.
    /// ไทย: Label ชื่อ theme_label บนหน้าต่างนี้ - พิมพ์ ui.theme_label. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub theme_label: phai_ui::ctl::Label,
    /// The ComboBox `theme` on this window: `ui.theme.` lists what it can do.
    /// ไทย: ComboBox ชื่อ theme บนหน้าต่างนี้ - พิมพ์ ui.theme. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub theme: phai_ui::ctl::ComboBox,
    /// The Label `font_for_label` on this window: `ui.font_for_label.` lists what it can do.
    /// ไทย: Label ชื่อ font_for_label บนหน้าต่างนี้ - พิมพ์ ui.font_for_label. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub font_for_label: phai_ui::ctl::Label,
    /// The ComboBox `font_for` on this window: `ui.font_for.` lists what it can do.
    /// ไทย: ComboBox ชื่อ font_for บนหน้าต่างนี้ - พิมพ์ ui.font_for. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub font_for: phai_ui::ctl::ComboBox,
    /// The Label `font_name_label` on this window: `ui.font_name_label.` lists what it can do.
    /// ไทย: Label ชื่อ font_name_label บนหน้าต่างนี้ - พิมพ์ ui.font_name_label. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub font_name_label: phai_ui::ctl::Label,
    /// The ComboBox `font_name` on this window: `ui.font_name.` lists what it can do.
    /// ไทย: ComboBox ชื่อ font_name บนหน้าต่างนี้ - พิมพ์ ui.font_name. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub font_name: phai_ui::ctl::ComboBox,
    /// The Label `font_size_label` on this window: `ui.font_size_label.` lists what it can do.
    /// ไทย: Label ชื่อ font_size_label บนหน้าต่างนี้ - พิมพ์ ui.font_size_label. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub font_size_label: phai_ui::ctl::Label,
    /// The NumericUpDown `font_size` on this window: `ui.font_size.` lists what it can do.
    /// ไทย: NumericUpDown ชื่อ font_size บนหน้าต่างนี้ - พิมพ์ ui.font_size. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub font_size: phai_ui::ctl::NumericUpDown,
    /// The Label `sample_label` on this window: `ui.sample_label.` lists what it can do.
    /// ไทย: Label ชื่อ sample_label บนหน้าต่างนี้ - พิมพ์ ui.sample_label. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub sample_label: phai_ui::ctl::Label,
    /// The Label `sample` on this window: `ui.sample.` lists what it can do.
    /// ไทย: Label ชื่อ sample บนหน้าต่างนี้ - พิมพ์ ui.sample. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub sample: phai_ui::ctl::Label,
    /// The Label `color_items_label` on this window: `ui.color_items_label.` lists what it can do.
    /// ไทย: Label ชื่อ color_items_label บนหน้าต่างนี้ - พิมพ์ ui.color_items_label. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub color_items_label: phai_ui::ctl::Label,
    /// The ListBox `color_items` on this window: `ui.color_items.` lists what it can do.
    /// ไทย: ListBox ชื่อ color_items บนหน้าต่างนี้ - พิมพ์ ui.color_items. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub color_items: phai_ui::ctl::ListBox,
    /// The Label `item_color_label` on this window: `ui.item_color_label.` lists what it can do.
    /// ไทย: Label ชื่อ item_color_label บนหน้าต่างนี้ - พิมพ์ ui.item_color_label. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub item_color_label: phai_ui::ctl::Label,
    /// The Label `color_swatch` on this window: `ui.color_swatch.` lists what it can do.
    /// ไทย: Label ชื่อ color_swatch บนหน้าต่างนี้ - พิมพ์ ui.color_swatch. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub color_swatch: phai_ui::ctl::Label,
    /// The Label `color_value` on this window: `ui.color_value.` lists what it can do.
    /// ไทย: Label ชื่อ color_value บนหน้าต่างนี้ - พิมพ์ ui.color_value. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub color_value: phai_ui::ctl::Label,
    /// The Button `choose_color` on this window: `ui.choose_color.` lists what it can do.
    /// ไทย: Button ชื่อ choose_color บนหน้าต่างนี้ - พิมพ์ ui.choose_color. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub choose_color: phai_ui::ctl::Button,
    /// The Button `default_color` on this window: `ui.default_color.` lists what it can do.
    /// ไทย: Button ชื่อ default_color บนหน้าต่างนี้ - พิมพ์ ui.default_color. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub default_color: phai_ui::ctl::Button,
    /// The CheckBox `line_numbers` on this window: `ui.line_numbers.` lists what it can do.
    /// ไทย: CheckBox ชื่อ line_numbers บนหน้าต่างนี้ - พิมพ์ ui.line_numbers. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub line_numbers: phai_ui::ctl::CheckBox,
    /// The CheckBox `braces` on this window: `ui.braces.` lists what it can do.
    /// ไทย: CheckBox ชื่อ braces บนหน้าต่างนี้ - พิมพ์ ui.braces. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub braces: phai_ui::ctl::CheckBox,
    /// The Label `tab_size_label` on this window: `ui.tab_size_label.` lists what it can do.
    /// ไทย: Label ชื่อ tab_size_label บนหน้าต่างนี้ - พิมพ์ ui.tab_size_label. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub tab_size_label: phai_ui::ctl::Label,
    /// The NumericUpDown `tab_size` on this window: `ui.tab_size.` lists what it can do.
    /// ไทย: NumericUpDown ชื่อ tab_size บนหน้าต่างนี้ - พิมพ์ ui.tab_size. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub tab_size: phai_ui::ctl::NumericUpDown,
    /// The RadioButton `spaces` on this window: `ui.spaces.` lists what it can do.
    /// ไทย: RadioButton ชื่อ spaces บนหน้าต่างนี้ - พิมพ์ ui.spaces. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub spaces: phai_ui::ctl::RadioButton,
    /// The RadioButton `keep_tabs` on this window: `ui.keep_tabs.` lists what it can do.
    /// ไทย: RadioButton ชื่อ keep_tabs บนหน้าต่างนี้ - พิมพ์ ui.keep_tabs. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub keep_tabs: phai_ui::ctl::RadioButton,
    /// The Label `result_rows_label` on this window: `ui.result_rows_label.` lists what it can do.
    /// ไทย: Label ชื่อ result_rows_label บนหน้าต่างนี้ - พิมพ์ ui.result_rows_label. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub result_rows_label: phai_ui::ctl::Label,
    /// The NumericUpDown `result_rows` on this window: `ui.result_rows.` lists what it can do.
    /// ไทย: NumericUpDown ชื่อ result_rows บนหน้าต่างนี้ - พิมพ์ ui.result_rows. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub result_rows: phai_ui::ctl::NumericUpDown,
    /// The Label `timeout_label` on this window: `ui.timeout_label.` lists what it can do.
    /// ไทย: Label ชื่อ timeout_label บนหน้าต่างนี้ - พิมพ์ ui.timeout_label. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub timeout_label: phai_ui::ctl::Label,
    /// The NumericUpDown `timeout` on this window: `ui.timeout.` lists what it can do.
    /// ไทย: NumericUpDown ชื่อ timeout บนหน้าต่างนี้ - พิมพ์ ui.timeout. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub timeout: phai_ui::ctl::NumericUpDown,
    /// The Label `timeout_note` on this window: `ui.timeout_note.` lists what it can do.
    /// ไทย: Label ชื่อ timeout_note บนหน้าต่างนี้ - พิมพ์ ui.timeout_note. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub timeout_note: phai_ui::ctl::Label,
    /// The Label `destination_label` on this window: `ui.destination_label.` lists what it can do.
    /// ไทย: Label ชื่อ destination_label บนหน้าต่างนี้ - พิมพ์ ui.destination_label. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub destination_label: phai_ui::ctl::Label,
    /// The ComboBox `destination` on this window: `ui.destination.` lists what it can do.
    /// ไทย: ComboBox ชื่อ destination บนหน้าต่างนี้ - พิมพ์ ui.destination. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub destination: phai_ui::ctl::ComboBox,
    /// The CheckBox `beep` on this window: `ui.beep.` lists what it can do.
    /// ไทย: CheckBox ชื่อ beep บนหน้าต่างนี้ - พิมพ์ ui.beep. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub beep: phai_ui::ctl::CheckBox,
    /// The CheckBox `copy_headers` on this window: `ui.copy_headers.` lists what it can do.
    /// ไทย: CheckBox ชื่อ copy_headers บนหน้าต่างนี้ - พิมพ์ ui.copy_headers. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub copy_headers: phai_ui::ctl::CheckBox,
    /// The Label `text_format_label` on this window: `ui.text_format_label.` lists what it can do.
    /// ไทย: Label ชื่อ text_format_label บนหน้าต่างนี้ - พิมพ์ ui.text_format_label. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub text_format_label: phai_ui::ctl::Label,
    /// The ComboBox `text_format` on this window: `ui.text_format.` lists what it can do.
    /// ไทย: ComboBox ชื่อ text_format บนหน้าต่างนี้ - พิมพ์ ui.text_format. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub text_format: phai_ui::ctl::ComboBox,
    /// The CheckBox `text_headers` on this window: `ui.text_headers.` lists what it can do.
    /// ไทย: CheckBox ชื่อ text_headers บนหน้าต่างนี้ - พิมพ์ ui.text_headers. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub text_headers: phai_ui::ctl::CheckBox,
    /// The Label `text_width_label` on this window: `ui.text_width_label.` lists what it can do.
    /// ไทย: Label ชื่อ text_width_label บนหน้าต่างนี้ - พิมพ์ ui.text_width_label. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub text_width_label: phai_ui::ctl::Label,
    /// The NumericUpDown `text_width` on this window: `ui.text_width.` lists what it can do.
    /// ไทย: NumericUpDown ชื่อ text_width บนหน้าต่างนี้ - พิมพ์ ui.text_width. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub text_width: phai_ui::ctl::NumericUpDown,
    /// The Label `select_top_label` on this window: `ui.select_top_label.` lists what it can do.
    /// ไทย: Label ชื่อ select_top_label บนหน้าต่างนี้ - พิมพ์ ui.select_top_label. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub select_top_label: phai_ui::ctl::Label,
    /// The NumericUpDown `select_top` on this window: `ui.select_top.` lists what it can do.
    /// ไทย: NumericUpDown ชื่อ select_top บนหน้าต่างนี้ - พิมพ์ ui.select_top. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub select_top: phai_ui::ctl::NumericUpDown,
    /// The Label `edit_top_label` on this window: `ui.edit_top_label.` lists what it can do.
    /// ไทย: Label ชื่อ edit_top_label บนหน้าต่างนี้ - พิมพ์ ui.edit_top_label. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub edit_top_label: phai_ui::ctl::Label,
    /// The NumericUpDown `edit_top` on this window: `ui.edit_top.` lists what it can do.
    /// ไทย: NumericUpDown ชื่อ edit_top บนหน้าต่างนี้ - พิมพ์ ui.edit_top. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub edit_top: phai_ui::ctl::NumericUpDown,
    /// The Label `browse_page_label` on this window: `ui.browse_page_label.` lists what it can do.
    /// ไทย: Label ชื่อ browse_page_label บนหน้าต่างนี้ - พิมพ์ ui.browse_page_label. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub browse_page_label: phai_ui::ctl::Label,
    /// The NumericUpDown `browse_page` on this window: `ui.browse_page.` lists what it can do.
    /// ไทย: NumericUpDown ชื่อ browse_page บนหน้าต่างนี้ - พิมพ์ ui.browse_page. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub browse_page: phai_ui::ctl::NumericUpDown,
    /// The Button `reset` on this window: `ui.reset.` lists what it can do.
    /// ไทย: Button ชื่อ reset บนหน้าต่างนี้ - พิมพ์ ui.reset. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub reset: phai_ui::ctl::Button,
    /// The Button `ok` on this window: `ui.ok.` lists what it can do.
    /// ไทย: Button ชื่อ ok บนหน้าต่างนี้ - พิมพ์ ui.ok. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub ok: phai_ui::ctl::Button,
    /// The Button `cancel` on this window: `ui.cancel.` lists what it can do.
    /// ไทย: Button ชื่อ cancel บนหน้าต่างนี้ - พิมพ์ ui.cancel. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub cancel: phai_ui::ctl::Button,
    layout: Layout,
}

/// What the window tells the program. Every method does nothing until the program says otherwise.
pub trait OptionsWindowEvents {
    /// The window is made and about to show.
    fn loaded(&mut self, ui: &OptionsWindowUi) {}
    fn page_chosen(&mut self, ui: &OptionsWindowUi) {}
    fn theme_changed(&mut self, ui: &OptionsWindowUi) {}
    fn font_for_changed(&mut self, ui: &OptionsWindowUi) {}
    fn font_changed(&mut self, ui: &OptionsWindowUi) {}
    fn color_item_chosen(&mut self, ui: &OptionsWindowUi) {}
    fn choose_color_clicked(&mut self, ui: &OptionsWindowUi) {}
    fn default_color_clicked(&mut self, ui: &OptionsWindowUi) {}
    fn reset_clicked(&mut self, ui: &OptionsWindowUi) {}
    fn ok_clicked(&mut self, ui: &OptionsWindowUi) {}
    fn cancel_clicked(&mut self, ui: &OptionsWindowUi) {}
}

struct Host<E> {
    ui: OptionsWindowUi,
    events: E,
    /// The program's main window: the program ends with it.
    main: bool,
}

impl OptionsWindowUi {
    /// Makes the window and runs it until it is closed.
    pub fn run<E: OptionsWindowEvents + 'static>(events: E) {
        let hwnd = Self::create(events);
        win::run_loop(Some(hwnd));
    }

    /// Makes the window and shows it; the caller runs the message loop.
    pub fn create<E: OptionsWindowEvents + 'static>(events: E) -> HWND {
        Self::make(None, events)
    }

    /// Opens this window inside `parent`, an MDI container (`is_mdi_container`), as WinForms'
    /// `MdiParent` and `Show()`; it closes with it.
    pub fn show_mdi_child<E: OptionsWindowEvents + 'static>(parent: HWND, events: E) -> HWND {
        phai_ui::mdi::set_next_parent(parent);
        Self::make(Some(parent), events)
    }

    /// Shows this window beside `owner` (another window of the program) and returns at once,
    /// as `Show()` in WinForms. Closing it leaves the program running.
    pub fn show<E: OptionsWindowEvents + 'static>(owner: HWND, events: E) -> HWND {
        Self::make(Some(owner), events)
    }

    /// Shows this window over `owner` and waits until it is closed, `owner` taking no input
    /// meanwhile - as `ShowDialog()` in WinForms. What it answers: the DialogResult of the
    /// button that closed it, or `Cancel`.
    pub fn show_dialog<E: OptionsWindowEvents + 'static>(owner: HWND, events: E) -> phai_ui::form::DialogResult {
        let hwnd = Self::make(Some(owner), events);
        win::modal_loop(hwnd, owner);
        phai_ui::form::take_result(hwnd)
    }

    /// As [`Self::show_dialog`], `events` given back when the window has closed - to read what
    /// was typed in it, as a WinForms form's fields after `ShowDialog()`:
    /// `if let (DialogResult::Ok, Some(f)) = Ui::show_dialog_for(owner, f) { f.answer }`.
    pub fn show_dialog_for<E: OptionsWindowEvents + 'static>(owner: HWND, events: E) -> (phai_ui::form::DialogResult, Option<E>) {
        let hwnd = Self::make(Some(owner), events);
        phai_ui::form::want_back(hwnd);
        win::modal_loop(hwnd, owner);
        (phai_ui::form::take_result(hwnd), phai_ui::form::take_kept::<E>(hwnd))
    }

    fn make<E: OptionsWindowEvents + 'static>(owner: Option<HWND>, events: E) -> HWND {
        win::init();
        if let Ok(sheet) = theme::Theme::parse(include_str!("../theme.css")) {
            theme::set_from_form(sheet);
        }
        let class = win::register("Phai.OptionsWindow", Some(proc_::<E>), None);
        let title = wide(t("Options"));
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
            let shown = win::visible_flag(host.ui.page_tabs.hwnd());
            host.ui.show_page(if shown { host.ui.page_tabs.selected_index() } else { usize::MAX });
            win::set_state(hwnd, host);
            win::theme_frame(hwnd);
            phai_ui::form::set_icon(hwnd, include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/phai-dbstudio.ico")));
            let style = wm::GetWindowLongW(hwnd, wm::GWL_STYLE) as u32;
            let ex = wm::GetWindowLongW(hwnd, wm::GWL_EXSTYLE) as u32;
            let mut r = RECT { left: 0, top: 0, right: win::px(hwnd, 720), bottom: win::px(hwnd, 500) };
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
            phai_ui::inspect::attach(hwnd, std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/src/options_window.phf")));
            hwnd
        }
    }

    fn build(hwnd: HWND) -> OptionsWindowUi {
        let font = win::font(hwnd, 0, false);
        let dpi = win::dpi(hwnd);
        #[allow(unused_mut)]
        let mut layout = Layout::new((720, 500));
        let pages = { let h = win::tree(hwnd, CONTROL_PAGES, font); win::tree_items(h, &[]); h };
        win::set_css(pages, "", "pages");
        layout.add(pages, Item { bounds: Rect::new(12, 12, 200, 446), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let page_tabs = controls::tabs(hwnd, CONTROL_PAGE_TABS, font, &[t("General"), t("Fonts and Colors"), t("SQL Editor"), t("Query Execution"), t("Query Results"), t("Results to Grid"), t("Results to Text"), t("Commands")]);
        win::set_css(page_tabs, "", "page_tabs");
        phai_ui::props::tab_strip(page_tabs, false);
        layout.add(page_tabs, Item { bounds: Rect::new(12, 466, 696, 26), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let heading = win::label(hwnd, t(""), CONTROL_HEADING, font);
        win::set_css(heading, "", "heading");
        let _ = win::set_own_style(heading, "font-weight: bold");
        layout.add(heading, Item { bounds: Rect::new(224, 12, 484, 23), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let language_label = win::label(hwnd, t("Language"), CONTROL_LANGUAGE_LABEL, font);
        win::set_css(language_label, "", "language_label");
        layout.add(language_label, Item { bounds: Rect::new(224, 48, 300, 23), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let english = win::radio(hwnd, t("English"), CONTROL_ENGLISH, font, 1, false);
        win::set_css(english, "", "english");
        layout.add(english, Item { bounds: Rect::new(240, 74, 300, 23), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let thai = win::radio(hwnd, t("Thai"), CONTROL_THAI, font, 1, false);
        win::set_css(thai, "", "thai");
        layout.add(thai, Item { bounds: Rect::new(240, 100, 300, 23), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let language_note = win::label(hwnd, t("Menus and windows change at once; words the program writes as it works change as they are written next."), CONTROL_LANGUAGE_NOTE, font);
        win::set_css(language_note, "muted", "language_note");
        layout.add(language_note, Item { bounds: Rect::new(224, 134, 484, 40), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let theme_label = win::label(hwnd, t("Color theme:"), CONTROL_THEME_LABEL, font);
        win::set_css(theme_label, "", "theme_label");
        layout.add(theme_label, Item { bounds: Rect::new(224, 190, 140, 23), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let theme = win::combo_with(hwnd, CONTROL_THEME, font, &[t("Use the Windows setting"), t("Light"), t("Dark")], false);
        win::set_css(theme, "", "theme");
        layout.add(theme, Item { bounds: Rect::new(370, 188, 240, 23), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let font_for_label = win::label(hwnd, t("Show settings for:"), CONTROL_FONT_FOR_LABEL, font);
        win::set_css(font_for_label, "", "font_for_label");
        win::show_on_page(font_for_label, false);
        layout.add(font_for_label, Item { bounds: Rect::new(224, 48, 140, 23), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let font_for = win::combo_with(hwnd, CONTROL_FONT_FOR, font, &[t("Text Editor"), t("Grid Results"), t("Text Results")], false);
        win::set_css(font_for, "", "font_for");
        win::show_on_page(font_for, false);
        layout.add(font_for, Item { bounds: Rect::new(370, 46, 240, 23), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let font_name_label = win::label(hwnd, t("Font:"), CONTROL_FONT_NAME_LABEL, font);
        win::set_css(font_name_label, "", "font_name_label");
        win::show_on_page(font_name_label, false);
        layout.add(font_name_label, Item { bounds: Rect::new(224, 84, 140, 23), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let font_name = win::combo_with(hwnd, CONTROL_FONT_NAME, font, &[], false);
        win::set_css(font_name, "", "font_name");
        phai_ui::props::max_drop_down_items(font_name, 20);
        win::show_on_page(font_name, false);
        layout.add(font_name, Item { bounds: Rect::new(370, 82, 240, 23), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let font_size_label = win::label(hwnd, t("Size:"), CONTROL_FONT_SIZE_LABEL, font);
        win::set_css(font_size_label, "", "font_size_label");
        win::show_on_page(font_size_label, false);
        layout.add(font_size_label, Item { bounds: Rect::new(224, 118, 140, 23), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let font_size = win::number(hwnd, CONTROL_FONT_SIZE, font, 6, 40, 10);
        win::set_css(font_size, "", "font_size");
        win::show_on_page(font_size, false);
        layout.add(font_size, Item { bounds: Rect::new(370, 116, 60, 23), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let sample_label = win::label(hwnd, t("Sample"), CONTROL_SAMPLE_LABEL, font);
        win::set_css(sample_label, "", "sample_label");
        win::show_on_page(sample_label, false);
        layout.add(sample_label, Item { bounds: Rect::new(224, 156, 140, 23), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let sample = win::label(hwnd, t("AaBbCcXxYyZz 0123 ภาษาไทย"), CONTROL_SAMPLE, font);
        win::set_css(sample, "", "sample");
        phai_ui::props::border(sample, "fixed");
        win::show_on_page(sample, false);
        layout.add(sample, Item { bounds: Rect::new(224, 180, 484, 70), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let color_items_label = win::label(hwnd, t("Display items:"), CONTROL_COLOR_ITEMS_LABEL, font);
        win::set_css(color_items_label, "", "color_items_label");
        win::show_on_page(color_items_label, false);
        layout.add(color_items_label, Item { bounds: Rect::new(224, 266, 200, 23), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let color_items = phai_ui::extra::list_box(hwnd, CONTROL_COLOR_ITEMS, font, &[t("Keyword"), t("Type"), t("String"), t("Number"), t("Comment"), t("Accent")], false, false);
        win::set_css(color_items, "", "color_items");
        win::show_on_page(color_items, false);
        layout.add(color_items, Item { bounds: Rect::new(224, 290, 200, 130), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let item_color_label = win::label(hwnd, t("Item color:"), CONTROL_ITEM_COLOR_LABEL, font);
        win::set_css(item_color_label, "", "item_color_label");
        win::show_on_page(item_color_label, false);
        layout.add(item_color_label, Item { bounds: Rect::new(440, 290, 120, 23), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let color_swatch = win::label(hwnd, t(""), CONTROL_COLOR_SWATCH, font);
        win::set_css(color_swatch, "", "color_swatch");
        phai_ui::props::border(color_swatch, "fixed");
        win::show_on_page(color_swatch, false);
        layout.add(color_swatch, Item { bounds: Rect::new(440, 316, 60, 25), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let color_value = win::label(hwnd, t(""), CONTROL_COLOR_VALUE, font);
        win::set_css(color_value, "muted", "color_value");
        win::show_on_page(color_value, false);
        layout.add(color_value, Item { bounds: Rect::new(508, 318, 100, 23), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let choose_color = win::button(hwnd, t("Choose..."), CONTROL_CHOOSE_COLOR, font, false);
        win::set_css(choose_color, "", "choose_color");
        win::show_on_page(choose_color, false);
        layout.add(choose_color, Item { bounds: Rect::new(440, 352, 100, 28), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let default_color = win::button(hwnd, t("Default"), CONTROL_DEFAULT_COLOR, font, false);
        win::set_css(default_color, "", "default_color");
        win::show_on_page(default_color, false);
        layout.add(default_color, Item { bounds: Rect::new(548, 352, 100, 28), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let line_numbers = win::checkbox(hwnd, t("Line numbers"), CONTROL_LINE_NUMBERS, font, false);
        win::set_css(line_numbers, "", "line_numbers");
        win::show_on_page(line_numbers, false);
        layout.add(line_numbers, Item { bounds: Rect::new(224, 48, 400, 23), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let braces = win::checkbox(hwnd, t("Highlight the matching bracket"), CONTROL_BRACES, font, false);
        win::set_css(braces, "", "braces");
        win::show_on_page(braces, false);
        layout.add(braces, Item { bounds: Rect::new(224, 76, 400, 23), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let tab_size_label = win::label(hwnd, t("Tab size:"), CONTROL_TAB_SIZE_LABEL, font);
        win::set_css(tab_size_label, "", "tab_size_label");
        win::show_on_page(tab_size_label, false);
        layout.add(tab_size_label, Item { bounds: Rect::new(224, 112, 120, 23), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let tab_size = win::number(hwnd, CONTROL_TAB_SIZE, font, 1, 16, 4);
        win::set_css(tab_size, "", "tab_size");
        win::show_on_page(tab_size, false);
        layout.add(tab_size, Item { bounds: Rect::new(350, 110, 60, 23), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let spaces = win::radio(hwnd, t("Insert spaces"), CONTROL_SPACES, font, 2, false);
        win::set_css(spaces, "", "spaces");
        win::show_on_page(spaces, false);
        layout.add(spaces, Item { bounds: Rect::new(240, 142, 300, 23), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let keep_tabs = win::radio(hwnd, t("Keep tabs"), CONTROL_KEEP_TABS, font, 2, false);
        win::set_css(keep_tabs, "", "keep_tabs");
        win::show_on_page(keep_tabs, false);
        layout.add(keep_tabs, Item { bounds: Rect::new(240, 168, 300, 23), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let result_rows_label = win::label(hwnd, t("Rows a result keeps at most (SET ROWCOUNT):"), CONTROL_RESULT_ROWS_LABEL, font);
        win::set_css(result_rows_label, "", "result_rows_label");
        win::show_on_page(result_rows_label, false);
        layout.add(result_rows_label, Item { bounds: Rect::new(224, 48, 330, 23), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let result_rows = win::number(hwnd, CONTROL_RESULT_ROWS, font, 1, 1000000, 1000);
        win::set_css(result_rows, "", "result_rows");
        win::show_on_page(result_rows, false);
        layout.add(result_rows, Item { bounds: Rect::new(560, 46, 100, 23), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let timeout_label = win::label(hwnd, t("Execution time-out, seconds (0 = none):"), CONTROL_TIMEOUT_LABEL, font);
        win::set_css(timeout_label, "", "timeout_label");
        win::show_on_page(timeout_label, false);
        layout.add(timeout_label, Item { bounds: Rect::new(224, 82, 330, 23), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let timeout = win::number(hwnd, CONTROL_TIMEOUT, font, 0, 86400, 0);
        win::set_css(timeout, "", "timeout");
        win::show_on_page(timeout, false);
        layout.add(timeout, Item { bounds: Rect::new(560, 80, 100, 23), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let timeout_note = win::label(hwnd, t("The time-out stops a statement on a phai-sql file. A server's own limits are set on the server."), CONTROL_TIMEOUT_NOTE, font);
        win::set_css(timeout_note, "muted", "timeout_note");
        win::show_on_page(timeout_note, false);
        layout.add(timeout_note, Item { bounds: Rect::new(224, 114, 484, 40), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let destination_label = win::label(hwnd, t("Default destination for results:"), CONTROL_DESTINATION_LABEL, font);
        win::set_css(destination_label, "", "destination_label");
        win::show_on_page(destination_label, false);
        layout.add(destination_label, Item { bounds: Rect::new(224, 48, 220, 23), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let destination = win::combo_with(hwnd, CONTROL_DESTINATION, font, &[t("Results to grid"), t("Results to text")], false);
        win::set_css(destination, "", "destination");
        win::show_on_page(destination, false);
        layout.add(destination, Item { bounds: Rect::new(450, 46, 200, 23), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let beep = win::checkbox(hwnd, t("Play a sound when a query is done"), CONTROL_BEEP, font, false);
        win::set_css(beep, "", "beep");
        win::show_on_page(beep, false);
        layout.add(beep, Item { bounds: Rect::new(224, 82, 400, 23), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let copy_headers = win::checkbox(hwnd, t("Include column headers when copying"), CONTROL_COPY_HEADERS, font, false);
        win::set_css(copy_headers, "", "copy_headers");
        win::show_on_page(copy_headers, false);
        layout.add(copy_headers, Item { bounds: Rect::new(224, 48, 400, 23), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let text_format_label = win::label(hwnd, t("Output format:"), CONTROL_TEXT_FORMAT_LABEL, font);
        win::set_css(text_format_label, "", "text_format_label");
        win::show_on_page(text_format_label, false);
        layout.add(text_format_label, Item { bounds: Rect::new(224, 48, 220, 23), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let text_format = win::combo_with(hwnd, CONTROL_TEXT_FORMAT, font, &[t("Column aligned"), t("Comma delimited"), t("Tab delimited"), t("Space delimited")], false);
        win::set_css(text_format, "", "text_format");
        win::show_on_page(text_format, false);
        layout.add(text_format, Item { bounds: Rect::new(450, 46, 200, 23), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let text_headers = win::checkbox(hwnd, t("Include column headers in the result set"), CONTROL_TEXT_HEADERS, font, false);
        win::set_css(text_headers, "", "text_headers");
        win::show_on_page(text_headers, false);
        layout.add(text_headers, Item { bounds: Rect::new(224, 82, 400, 23), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let text_width_label = win::label(hwnd, t("Most characters shown in each column:"), CONTROL_TEXT_WIDTH_LABEL, font);
        win::set_css(text_width_label, "", "text_width_label");
        win::show_on_page(text_width_label, false);
        layout.add(text_width_label, Item { bounds: Rect::new(224, 116, 220, 23), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let text_width = win::number(hwnd, CONTROL_TEXT_WIDTH, font, 1, 8192, 60);
        win::set_css(text_width, "", "text_width");
        win::show_on_page(text_width, false);
        layout.add(text_width, Item { bounds: Rect::new(450, 114, 80, 23), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let select_top_label = win::label(hwnd, t("Value for Select Top <n> Rows command:"), CONTROL_SELECT_TOP_LABEL, font);
        win::set_css(select_top_label, "", "select_top_label");
        win::show_on_page(select_top_label, false);
        layout.add(select_top_label, Item { bounds: Rect::new(224, 48, 300, 23), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let select_top = win::number(hwnd, CONTROL_SELECT_TOP, font, 1, 1000000, 1000);
        win::set_css(select_top, "", "select_top");
        win::show_on_page(select_top, false);
        layout.add(select_top, Item { bounds: Rect::new(530, 46, 100, 23), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let edit_top_label = win::label(hwnd, t("Value for Edit Top <n> Rows command:"), CONTROL_EDIT_TOP_LABEL, font);
        win::set_css(edit_top_label, "", "edit_top_label");
        win::show_on_page(edit_top_label, false);
        layout.add(edit_top_label, Item { bounds: Rect::new(224, 82, 300, 23), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let edit_top = win::number(hwnd, CONTROL_EDIT_TOP, font, 1, 1000000, 1000);
        win::set_css(edit_top, "", "edit_top");
        win::show_on_page(edit_top, false);
        layout.add(edit_top, Item { bounds: Rect::new(530, 80, 100, 23), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let browse_page_label = win::label(hwnd, t("Rows on a page of Browse:"), CONTROL_BROWSE_PAGE_LABEL, font);
        win::set_css(browse_page_label, "", "browse_page_label");
        win::show_on_page(browse_page_label, false);
        layout.add(browse_page_label, Item { bounds: Rect::new(224, 116, 300, 23), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let browse_page = win::number(hwnd, CONTROL_BROWSE_PAGE, font, 5, 1000, 25);
        win::set_css(browse_page, "", "browse_page");
        win::show_on_page(browse_page, false);
        layout.add(browse_page, Item { bounds: Rect::new(530, 114, 100, 23), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let reset = win::button(hwnd, t("Reset All"), CONTROL_RESET, font, false);
        win::set_css(reset, "", "reset");
        layout.add(reset, Item { bounds: Rect::new(224, 430, 100, 28), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let ok = win::button(hwnd, t("OK"), CONTROL_OK, font, false);
        win::set_css(ok, "primary", "ok");
        layout.add(ok, Item { bounds: Rect::new(540, 430, 80, 28), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let cancel = win::button(hwnd, t("Cancel"), CONTROL_CANCEL, font, false);
        win::set_css(cancel, "", "cancel");
        layout.add(cancel, Item { bounds: Rect::new(628, 430, 80, 28), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        OptionsWindowUi {
            hwnd,
            font,
            pages: phai_ui::ctl::TreeView(pages),
            page_tabs: phai_ui::ctl::TabControl(page_tabs),
            heading: phai_ui::ctl::Label(heading),
            language_label: phai_ui::ctl::Label(language_label),
            english: phai_ui::ctl::RadioButton(english),
            thai: phai_ui::ctl::RadioButton(thai),
            language_note: phai_ui::ctl::Label(language_note),
            theme_label: phai_ui::ctl::Label(theme_label),
            theme: phai_ui::ctl::ComboBox(theme),
            font_for_label: phai_ui::ctl::Label(font_for_label),
            font_for: phai_ui::ctl::ComboBox(font_for),
            font_name_label: phai_ui::ctl::Label(font_name_label),
            font_name: phai_ui::ctl::ComboBox(font_name),
            font_size_label: phai_ui::ctl::Label(font_size_label),
            font_size: phai_ui::ctl::NumericUpDown(font_size),
            sample_label: phai_ui::ctl::Label(sample_label),
            sample: phai_ui::ctl::Label(sample),
            color_items_label: phai_ui::ctl::Label(color_items_label),
            color_items: phai_ui::ctl::ListBox(color_items),
            item_color_label: phai_ui::ctl::Label(item_color_label),
            color_swatch: phai_ui::ctl::Label(color_swatch),
            color_value: phai_ui::ctl::Label(color_value),
            choose_color: phai_ui::ctl::Button(choose_color),
            default_color: phai_ui::ctl::Button(default_color),
            line_numbers: phai_ui::ctl::CheckBox(line_numbers),
            braces: phai_ui::ctl::CheckBox(braces),
            tab_size_label: phai_ui::ctl::Label(tab_size_label),
            tab_size: phai_ui::ctl::NumericUpDown(tab_size),
            spaces: phai_ui::ctl::RadioButton(spaces),
            keep_tabs: phai_ui::ctl::RadioButton(keep_tabs),
            result_rows_label: phai_ui::ctl::Label(result_rows_label),
            result_rows: phai_ui::ctl::NumericUpDown(result_rows),
            timeout_label: phai_ui::ctl::Label(timeout_label),
            timeout: phai_ui::ctl::NumericUpDown(timeout),
            timeout_note: phai_ui::ctl::Label(timeout_note),
            destination_label: phai_ui::ctl::Label(destination_label),
            destination: phai_ui::ctl::ComboBox(destination),
            beep: phai_ui::ctl::CheckBox(beep),
            copy_headers: phai_ui::ctl::CheckBox(copy_headers),
            text_format_label: phai_ui::ctl::Label(text_format_label),
            text_format: phai_ui::ctl::ComboBox(text_format),
            text_headers: phai_ui::ctl::CheckBox(text_headers),
            text_width_label: phai_ui::ctl::Label(text_width_label),
            text_width: phai_ui::ctl::NumericUpDown(text_width),
            select_top_label: phai_ui::ctl::Label(select_top_label),
            select_top: phai_ui::ctl::NumericUpDown(select_top),
            edit_top_label: phai_ui::ctl::Label(edit_top_label),
            edit_top: phai_ui::ctl::NumericUpDown(edit_top),
            browse_page_label: phai_ui::ctl::Label(browse_page_label),
            browse_page: phai_ui::ctl::NumericUpDown(browse_page),
            reset: phai_ui::ctl::Button(reset),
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

    /// From any thread: `f` runs on the window's thread with the program's OptionsWindow and the
    /// controls, soon; returns at once - WinForms' BeginInvoke. `false` when the window is gone.
    pub fn begin_invoke<E: OptionsWindowEvents + 'static>(inv: phai_ui::invoke::Invoker, f: impl FnOnce(&mut E, &OptionsWindowUi) + Send + 'static) -> bool {
        inv.post(Box::new(move |e, ui| {
            if let (Some(e), Some(ui)) = (e.downcast_mut::<E>(), ui.downcast_ref::<OptionsWindowUi>()) {
                f(e, ui);
            }
        }))
    }

    /// As [`Self::begin_invoke`], waiting until `f` has run - WinForms' Invoke.
    pub fn invoke<E: OptionsWindowEvents + 'static>(inv: phai_ui::invoke::Invoker, f: impl FnOnce(&mut E, &OptionsWindowUi) + Send + 'static) {
        inv.send(Box::new(move |e, ui| {
            if let (Some(e), Some(ui)) = (e.downcast_mut::<E>(), ui.downcast_ref::<OptionsWindowUi>()) {
                f(e, ui);
            }
        }))
    }

    /// Every word again in the language now chosen - after `phai_ui::text::set_thai`.
    pub fn relabel(&self) {
        win::set_text(self.hwnd, t("Options"));
        controls::tabs_relabel(self.page_tabs.hwnd(), &[t("General"), t("Fonts and Colors"), t("SQL Editor"), t("Query Execution"), t("Query Results"), t("Results to Grid"), t("Results to Text"), t("Commands")]);
        win::set_text(self.heading, t(""));
        win::set_text(self.language_label, t("Language"));
        win::set_text(self.english, t("English"));
        win::set_text(self.thai, t("Thai"));
        win::set_text(self.language_note, t("Menus and windows change at once; words the program writes as it works change as they are written next."));
        win::set_text(self.theme_label, t("Color theme:"));
        win::set_text(self.font_for_label, t("Show settings for:"));
        win::set_text(self.font_name_label, t("Font:"));
        win::set_text(self.font_size_label, t("Size:"));
        win::set_text(self.sample_label, t("Sample"));
        win::set_text(self.sample, t("AaBbCcXxYyZz 0123 ภาษาไทย"));
        win::set_text(self.color_items_label, t("Display items:"));
        win::set_text(self.item_color_label, t("Item color:"));
        win::set_text(self.color_swatch, t(""));
        win::set_text(self.color_value, t(""));
        win::set_text(self.choose_color, t("Choose..."));
        win::set_text(self.default_color, t("Default"));
        win::set_text(self.line_numbers, t("Line numbers"));
        win::set_text(self.braces, t("Highlight the matching bracket"));
        win::set_text(self.tab_size_label, t("Tab size:"));
        win::set_text(self.spaces, t("Insert spaces"));
        win::set_text(self.keep_tabs, t("Keep tabs"));
        win::set_text(self.result_rows_label, t("Rows a result keeps at most (SET ROWCOUNT):"));
        win::set_text(self.timeout_label, t("Execution time-out, seconds (0 = none):"));
        win::set_text(self.timeout_note, t("The time-out stops a statement on a phai-sql file. A server's own limits are set on the server."));
        win::set_text(self.destination_label, t("Default destination for results:"));
        win::set_text(self.beep, t("Play a sound when a query is done"));
        win::set_text(self.copy_headers, t("Include column headers when copying"));
        win::set_text(self.text_format_label, t("Output format:"));
        win::set_text(self.text_headers, t("Include column headers in the result set"));
        win::set_text(self.text_width_label, t("Most characters shown in each column:"));
        win::set_text(self.select_top_label, t("Value for Select Top <n> Rows command:"));
        win::set_text(self.edit_top_label, t("Value for Edit Top <n> Rows command:"));
        win::set_text(self.browse_page_label, t("Rows on a page of Browse:"));
        win::set_text(self.reset, t("Reset All"));
        win::set_text(self.ok, t("OK"));
        win::set_text(self.cancel, t("Cancel"));
    }

    /// Shows the controls of page_tabs's chosen page and hides its others.
    /// Drawn once when all have changed, so the page does not flicker.
    fn show_page(&self, page: usize) {
        win::without_flicker(self.hwnd, || {
            win::show_on_page(self.language_label, page == 0);
            win::show_on_page(self.english, page == 0);
            win::show_on_page(self.thai, page == 0);
            win::show_on_page(self.language_note, page == 0);
            win::show_on_page(self.theme_label, page == 0);
            win::show_on_page(self.theme, page == 0);
            win::show_on_page(self.font_for_label, page == 1);
            win::show_on_page(self.font_for, page == 1);
            win::show_on_page(self.font_name_label, page == 1);
            win::show_on_page(self.font_name, page == 1);
            win::show_on_page(self.font_size_label, page == 1);
            win::show_on_page(self.font_size, page == 1);
            win::show_on_page(self.sample_label, page == 1);
            win::show_on_page(self.sample, page == 1);
            win::show_on_page(self.color_items_label, page == 1);
            win::show_on_page(self.color_items, page == 1);
            win::show_on_page(self.item_color_label, page == 1);
            win::show_on_page(self.color_swatch, page == 1);
            win::show_on_page(self.color_value, page == 1);
            win::show_on_page(self.choose_color, page == 1);
            win::show_on_page(self.default_color, page == 1);
            win::show_on_page(self.line_numbers, page == 2);
            win::show_on_page(self.braces, page == 2);
            win::show_on_page(self.tab_size_label, page == 2);
            win::show_on_page(self.tab_size, page == 2);
            win::show_on_page(self.spaces, page == 2);
            win::show_on_page(self.keep_tabs, page == 2);
            win::show_on_page(self.result_rows_label, page == 3);
            win::show_on_page(self.result_rows, page == 3);
            win::show_on_page(self.timeout_label, page == 3);
            win::show_on_page(self.timeout, page == 3);
            win::show_on_page(self.timeout_note, page == 3);
            win::show_on_page(self.destination_label, page == 4);
            win::show_on_page(self.destination, page == 4);
            win::show_on_page(self.beep, page == 4);
            win::show_on_page(self.copy_headers, page == 5);
            win::show_on_page(self.text_format_label, page == 6);
            win::show_on_page(self.text_format, page == 6);
            win::show_on_page(self.text_headers, page == 6);
            win::show_on_page(self.text_width_label, page == 6);
            win::show_on_page(self.text_width, page == 6);
            win::show_on_page(self.select_top_label, page == 7);
            win::show_on_page(self.select_top, page == 7);
            win::show_on_page(self.edit_top_label, page == 7);
            win::show_on_page(self.edit_top, page == 7);
            win::show_on_page(self.browse_page_label, page == 7);
            win::show_on_page(self.browse_page, page == 7);
        });
    }
}

extern "system" fn proc_<E: OptionsWindowEvents + 'static>(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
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
                CONTROL_PAGE_TABS => { ui.show_page(code as usize); }
                CONTROL_THEME if code == 1 => events.theme_changed(ui), // CBN_SELCHANGE
                CONTROL_FONT_FOR if code == 1 => events.font_for_changed(ui), // CBN_SELCHANGE
                CONTROL_FONT_NAME if code == 1 => events.font_changed(ui), // CBN_SELCHANGE
                CONTROL_FONT_SIZE if code == 0x0300 => events.font_changed(ui), // EN_CHANGE, win::VALUE_CHANGED
                CONTROL_COLOR_ITEMS if code == phai_ui::extra::LBN_SELCHANGE => events.color_item_chosen(ui),
                CONTROL_CHOOSE_COLOR if code == 0 => events.choose_color_clicked(ui),
                CONTROL_DEFAULT_COLOR if code == 0 => events.default_color_clicked(ui),
                CONTROL_RESET if code == 0 => events.reset_clicked(ui),
                CONTROL_OK if code == 0 => events.ok_clicked(ui),
                CONTROL_CANCEL if code == 0 => events.cancel_clicked(ui),
                _ => {}
            }
            LRESULT(0)
        }
        wm::WM_NOTIFY => {
            use windows::Win32::UI::Controls as cc;
            let hdr = unsafe { &*(l.0 as *const cc::NMHDR) };
            let Host { ui, events, .. } = host;
            if hdr.idFrom == CONTROL_PAGES as usize && hdr.code == (-451i32) as u32 { // TVN_SELCHANGEDW
                events.page_chosen(ui);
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
