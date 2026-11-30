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
    "Back Up...",
    "Restore...",
    "Exit",
    "&Table",
    "New Table...",
    "Structure",
    "Edit Rows",
    "Select Top 1000 Rows",
    "Display Plan",
    "Delete Table...",
    "&View",
    "Database Diagram",
    "Refresh",
    "T&ools",
    "Options...",
    "&Help",
    "SQL Lessons",
    "About Phai Database Studio",
    "Connect",
    "SQL Query",
    "New Table",
    "Diagram",
    "Ready",
    "Browse",
    "Script Table as",
    "CREATE To New Query",
    "DROP To New Query",
    "DROP And CREATE To New Query",
    "SELECT To New Query",
    "INSERT To New Query",
    "UPDATE To New Query",
    "DELETE To New Query",
    "Script as CREATE To New Query",
    "Delete...",
    "Search",
    "Insert",
    "Empty the Table...",
    "Delete the Table...",
    "Open in a Query",
    "Export This Page to CSV...",
    "Explorer",
    "Choose a table on the left",
    "SQL",
    "Export",
    "Import",
    "Operations",
    "Filter rows on this page",
    "Add Column",
    "Remove Column",
    "Move up",
    "Move down",
    "Execute",
    "Runs the SQL shown above",
    "Cancel",
    "Throws the changes away: the table as the database has it",
    "Name",
    "Data type",
    "Allow nulls",
    "Primary key",
    "Auto number",
    "Default",
    "Indexes",
    "Add",
    "Remove",
    "Columns",
    "Unique",
    "Foreign keys",
    "References table",
    "Referenced columns",
    "On delete",
    "On update",
    "The SQL it runs",
    "Run SQL query/queries on the table:",
    "Fields",
    "Double-click, or choose and <<: the field's name in at the caret",
    "<<",
    "The chosen fields in at the caret",
    "SELECT *",
    "SELECT",
    "INSERT",
    "UPDATE",
    "DELETE",
    "Clear",
    "Format",
    "Go",
    "Plan",
    "The plan the database chooses for the query, without running it (Ctrl+L)",
    "History...",
    "The queries run before: find one, use it again",
    "As text",
    "Result",
    "Messages",
    "Type a value beside a column, then Search: text finds rows containing it, a number rows equal to it. Operator offers > < BETWEEN IS NULL.",
    "Column",
    "Type",
    "Operator",
    "Value",
    "Null",
    "Then insert another row",
    "Export the table - or, with a database chosen, the whole database.",
    "SQL (makes it again: CREATE and INSERT)",
    "CSV (the rows, for Excel)",
    "A CSV whose first line names the columns goes into this table; a SQL file runs on the database.",
    "Import a CSV...",
    "Run a SQL File...",
    "Rename table to",
    "Rename",
    "Copy table to",
    "With its rows",
    "Copy",
    "Maintenance",
    "Check",
    "PRAGMA integrity_check",
    "Optimize",
    "VACUUM: the file written again, without its free pages",
    "Users",
    "Encryption",
    "Double-click a table to open it; right-click for more.",
    "Table",
    "Kind",
    "Rows",
    "The whole database as a SQL script that makes it again: its tables, rows, indexes, views and triggers.",
    "A SQL file run on the database - one Export as SQL wrote, or another.",
    "Add User...",
    "Edit...",
    "Remove...",
    "User",
    "Connects from",
    "Rights",
    "AES-256 as SQLCipher 4 encrypts: the file opens in SQLCipher with the same key. Without the key, nobody reads it - keep it safe.",
    "New key",
    "New key again",
    "Encrypt",
    "Remove Encryption...",
    "A key for each person, a recovery key",
    "Change",
    "Values",
    "None",
    "Allow nulls (NULL)",
    "Auto number (AUTO_INCREMENT)",
    "Save",
    "Drop Column...",
];

const ID_ADD_CONNECTION: i32 = 1000;
const ID_REMOVE_CONNECTION: i32 = 1001;
const ID_KEY_SLOTS: i32 = 1002;
const ID_NEW_QUERY: i32 = 1003;
const ID_RUN_SQL_FILE: i32 = 1004;
const ID_EXPORT_SQL: i32 = 1005;
const ID_BACK_UP: i32 = 1006;
const ID_RESTORE_DATABASE: i32 = 1007;
const ID_EXIT: i32 = 1008;
const ID_NEW_TABLE: i32 = 1009;
const ID_DESIGN_TABLE: i32 = 1010;
const ID_EDIT_ROWS: i32 = 1011;
const ID_SELECT_ROWS: i32 = 1012;
const ID_DISPLAY_PLAN: i32 = 1013;
const ID_DROP_TABLE: i32 = 1014;
const ID_DATABASE_DIAGRAM: i32 = 1015;
const ID_REFRESH: i32 = 1016;
const ID_OPTIONS: i32 = 1017;
const ID_SQL_LESSONS: i32 = 1018;
const ID_ABOUT: i32 = 1019;
const ID_BROWSE_TABLE: i32 = 1020;
const ID_SCRIPT_CREATE: i32 = 1021;
const ID_SCRIPT_DROP: i32 = 1022;
const ID_SCRIPT_DROP_CREATE: i32 = 1023;
const ID_SCRIPT_SELECT: i32 = 1024;
const ID_SCRIPT_INSERT: i32 = 1025;
const ID_SCRIPT_UPDATE: i32 = 1026;
const ID_SCRIPT_DELETE: i32 = 1027;
const ID_SCRIPT_PART: i32 = 1028;
const ID_DROP_PART: i32 = 1029;
const ID_DB_TABLE_BROWSE: i32 = 1030;
const ID_DB_TABLE_STRUCTURE: i32 = 1031;
const ID_DB_TABLE_SEARCH: i32 = 1032;
const ID_DB_TABLE_INSERT: i32 = 1033;
const ID_DB_TABLE_EMPTY: i32 = 1034;
const ID_DB_TABLE_DROP: i32 = 1035;
const ID_EXPORT_PAGE_CSV: i32 = 1036;
const ID_PANES_MOVED: i32 = 1037;
const ID_EXPLORER_SELECTED: i32 = 1038;
const ID_DETAIL_PAGE_CHANGED: i32 = 1039;
const ID_FILTER_CHANGED: i32 = 1040;
const ID_STRUCTURE_ADD_COLUMN: i32 = 1041;
const ID_STRUCTURE_REMOVE_COLUMN: i32 = 1042;
const ID_STRUCTURE_UP: i32 = 1043;
const ID_STRUCTURE_DOWN: i32 = 1044;
const ID_STRUCTURE_EXECUTE_CLICKED: i32 = 1045;
const ID_STRUCTURE_CANCEL_CLICKED: i32 = 1046;
const ID_STRUCTURE_CHANGED: i32 = 1047;
const ID_STRUCTURE_ADD_INDEX: i32 = 1048;
const ID_STRUCTURE_REMOVE_INDEX: i32 = 1049;
const ID_STRUCTURE_ADD_FKEY: i32 = 1050;
const ID_STRUCTURE_REMOVE_FKEY: i32 = 1051;
const ID_SQL_PUT_FIELDS_CLICKED: i32 = 1052;
const ID_SQL_SELECT_ALL_CLICKED: i32 = 1053;
const ID_SQL_SELECT_CLICKED: i32 = 1054;
const ID_SQL_INSERT_CLICKED: i32 = 1055;
const ID_SQL_UPDATE_CLICKED: i32 = 1056;
const ID_SQL_DELETE_CLICKED: i32 = 1057;
const ID_SQL_CLEAR_CLICKED: i32 = 1058;
const ID_SQL_FORMAT_CLICKED: i32 = 1059;
const ID_RUN_SQL_CLICKED: i32 = 1060;
const ID_SQL_PLAN_CLICKED: i32 = 1061;
const ID_SQL_HISTORY_CLICKED: i32 = 1062;
const ID_SQL_SET_CHOSEN: i32 = 1063;
const ID_SQL_AS_TEXT_CLICKED: i32 = 1064;
const ID_SEARCH_FORM_CHANGED: i32 = 1065;
const ID_RUN_SEARCH_CLICKED: i32 = 1066;
const ID_CLEAR_SEARCH_CLICKED: i32 = 1067;
const ID_INSERT_ROW_CLICKED: i32 = 1068;
const ID_EXPORT_CLICKED: i32 = 1069;
const ID_IMPORT_CSV_CLICKED: i32 = 1070;
const ID_RENAME_CLICKED: i32 = 1071;
const ID_COPY_CLICKED: i32 = 1072;
const ID_CHECK_CLICKED: i32 = 1073;
const ID_VACUUM_CLICKED: i32 = 1074;
const ID_EMPTY_CLICKED: i32 = 1075;
const ID_DB_PAGE_CHANGED: i32 = 1076;
const ID_DB_RUN_SQL_CLICKED: i32 = 1077;
const ID_DB_SQL_PLAN_CLICKED: i32 = 1078;
const ID_DB_SQL_HISTORY_CLICKED: i32 = 1079;
const ID_DB_SQL_SET_CHOSEN: i32 = 1080;
const ID_DB_SQL_AS_TEXT_CLICKED: i32 = 1081;
const ID_ADD_USER_CLICKED: i32 = 1082;
const ID_EDIT_USER_CLICKED: i32 = 1083;
const ID_DROP_USER_CLICKED: i32 = 1084;
const ID_ENCRYPT_CLICKED: i32 = 1085;
const ID_DECRYPT_CLICKED: i32 = 1086;
const ID_FIELD_PAGE_CHANGED: i32 = 1087;
const ID_FIELD_FORM_CHANGED: i32 = 1088;
const ID_FIELD_SAVE_CLICKED: i32 = 1089;
const ID_FIELD_DROP_CLICKED: i32 = 1090;
const ID_TOOLBAR: i32 = 1999;
const CONTROL_STATUS: i32 = 2000;
const CONTROL_EXPLORER_MENU: i32 = 2001;
const CONTROL_DB_TABLE_MENU: i32 = 2002;
const CONTROL_BROWSE_MENU: i32 = 2003;
const CONTROL_PANES: i32 = 2004;
const CONTROL_EXPLORER_HEAD: i32 = 2005;
const CONTROL_EXPLORER_TITLE: i32 = 2006;
const CONTROL_EXPLORER_LINE: i32 = 2007;
const CONTROL_EXPLORER: i32 = 2008;
const CONTROL_DETAILS_HEAD: i32 = 2009;
const CONTROL_DETAILS_TITLE: i32 = 2010;
const CONTROL_DETAILS_INFO: i32 = 2011;
const CONTROL_DETAILS_LINE: i32 = 2012;
const CONTROL_DETAIL_TABS: i32 = 2013;
const CONTROL_FILTER: i32 = 2014;
const CONTROL_BROWSE: i32 = 2015;
const CONTROL_S_ADD_COLUMN: i32 = 2016;
const CONTROL_S_REMOVE_COLUMN: i32 = 2017;
const CONTROL_S_UP: i32 = 2018;
const CONTROL_S_DOWN: i32 = 2019;
const CONTROL_S_EXECUTE: i32 = 2020;
const CONTROL_S_CANCEL: i32 = 2021;
const CONTROL_S_STATUS: i32 = 2022;
const CONTROL_FIELDS: i32 = 2023;
const CONTROL_INDEXES_LABEL: i32 = 2024;
const CONTROL_S_ADD_INDEX: i32 = 2025;
const CONTROL_S_REMOVE_INDEX: i32 = 2026;
const CONTROL_INDEXES: i32 = 2027;
const CONTROL_FKEYS_LABEL: i32 = 2028;
const CONTROL_S_ADD_FKEY: i32 = 2029;
const CONTROL_S_REMOVE_FKEY: i32 = 2030;
const CONTROL_FKEYS: i32 = 2031;
const CONTROL_S_SQL_LABEL: i32 = 2032;
const CONTROL_S_SQL: i32 = 2033;
const CONTROL_SQL_TITLE: i32 = 2034;
const CONTROL_SQL: i32 = 2035;
const CONTROL_SQL_FIELDS_LABEL: i32 = 2036;
const CONTROL_SQL_FIELDS: i32 = 2037;
const CONTROL_SQL_PUT_FIELDS: i32 = 2038;
const CONTROL_SQL_SELECT_ALL: i32 = 2039;
const CONTROL_SQL_SELECT: i32 = 2040;
const CONTROL_SQL_INSERT: i32 = 2041;
const CONTROL_SQL_UPDATE: i32 = 2042;
const CONTROL_SQL_DELETE: i32 = 2043;
const CONTROL_SQL_CLEAR: i32 = 2044;
const CONTROL_SQL_FORMAT: i32 = 2045;
const CONTROL_RUN_SQL: i32 = 2046;
const CONTROL_SQL_PLAN: i32 = 2047;
const CONTROL_SQL_HISTORY: i32 = 2048;
const CONTROL_SQL_RESULT: i32 = 2049;
const CONTROL_SQL_SETS: i32 = 2050;
const CONTROL_SQL_AS_TEXT: i32 = 2051;
const CONTROL_SQL_RESULTS: i32 = 2052;
const CONTROL_SQL_TEXT: i32 = 2053;
const CONTROL_SQL_MESSAGES_LABEL: i32 = 2054;
const CONTROL_SQL_MESSAGES: i32 = 2055;
const CONTROL_SEARCH_INTRO: i32 = 2056;
const CONTROL_SEARCH_FORM: i32 = 2057;
const CONTROL_RUN_SEARCH: i32 = 2058;
const CONTROL_CLEAR_SEARCH: i32 = 2059;
const CONTROL_SEARCH_RESULT: i32 = 2060;
const CONTROL_SEARCH_RESULTS: i32 = 2061;
const CONTROL_INSERT_FORM: i32 = 2062;
const CONTROL_INSERT_ROW: i32 = 2063;
const CONTROL_INSERT_AGAIN: i32 = 2064;
const CONTROL_INSERT_RESULT: i32 = 2065;
const CONTROL_EXPORT_INTRO: i32 = 2066;
const CONTROL_EXPORT_AS_SQL: i32 = 2067;
const CONTROL_EXPORT_AS_CSV: i32 = 2068;
const CONTROL_EXPORT_GO: i32 = 2069;
const CONTROL_EXPORT_RESULT: i32 = 2070;
const CONTROL_IMPORT_INTRO: i32 = 2071;
const CONTROL_IMPORT_CSV: i32 = 2072;
const CONTROL_IMPORT_SQL: i32 = 2073;
const CONTROL_IMPORT_RESULT: i32 = 2074;
const CONTROL_RENAME_LABEL: i32 = 2075;
const CONTROL_RENAME_TO: i32 = 2076;
const CONTROL_RENAME_GO: i32 = 2077;
const CONTROL_COPY_LABEL: i32 = 2078;
const CONTROL_COPY_TO: i32 = 2079;
const CONTROL_COPY_ROWS: i32 = 2080;
const CONTROL_COPY_GO: i32 = 2081;
const CONTROL_MAINTENANCE_LABEL: i32 = 2082;
const CONTROL_CHECK_DB: i32 = 2083;
const CONTROL_VACUUM_DB: i32 = 2084;
const CONTROL_EMPTY_TABLE: i32 = 2085;
const CONTROL_DROP_TABLE_BUTTON: i32 = 2086;
const CONTROL_OPERATIONS_RESULT: i32 = 2087;
const CONTROL_DB_TABS: i32 = 2088;
const CONTROL_DB_NEW_TABLE: i32 = 2089;
const CONTROL_DB_TABLES_HINT: i32 = 2090;
const CONTROL_DB_TABLES: i32 = 2091;
const CONTROL_DB_SQL: i32 = 2092;
const CONTROL_DB_RUN_SQL: i32 = 2093;
const CONTROL_DB_SQL_PLAN: i32 = 2094;
const CONTROL_DB_SQL_HISTORY: i32 = 2095;
const CONTROL_DB_SQL_RESULT: i32 = 2096;
const CONTROL_DB_SQL_SETS: i32 = 2097;
const CONTROL_DB_SQL_AS_TEXT: i32 = 2098;
const CONTROL_DB_SQL_RESULTS: i32 = 2099;
const CONTROL_DB_SQL_TEXT: i32 = 2100;
const CONTROL_DB_SQL_MESSAGES_LABEL: i32 = 2101;
const CONTROL_DB_SQL_MESSAGES: i32 = 2102;
const CONTROL_DB_EXPORT_INTRO: i32 = 2103;
const CONTROL_DB_EXPORT: i32 = 2104;
const CONTROL_DB_EXPORT_RESULT: i32 = 2105;
const CONTROL_DB_IMPORT_INTRO: i32 = 2106;
const CONTROL_DB_IMPORT: i32 = 2107;
const CONTROL_DB_IMPORT_RESULT: i32 = 2108;
const CONTROL_USERS_NOTE: i32 = 2109;
const CONTROL_ADD_USER: i32 = 2110;
const CONTROL_EDIT_USER: i32 = 2111;
const CONTROL_DROP_USER: i32 = 2112;
const CONTROL_USERS: i32 = 2113;
const CONTROL_ENC_STATE: i32 = 2114;
const CONTROL_ENC_NOTE: i32 = 2115;
const CONTROL_ENC_KEY_LABEL: i32 = 2116;
const CONTROL_ENC_KEY: i32 = 2117;
const CONTROL_ENC_AGAIN_LABEL: i32 = 2118;
const CONTROL_ENC_AGAIN: i32 = 2119;
const CONTROL_ENC_GO: i32 = 2120;
const CONTROL_ENC_REMOVE: i32 = 2121;
const CONTROL_ENC_SLOTS: i32 = 2122;
const CONTROL_ENC_RESULT: i32 = 2123;
const CONTROL_DB_CHECK: i32 = 2124;
const CONTROL_DB_VACUUM: i32 = 2125;
const CONTROL_DB_KEYS: i32 = 2126;
const CONTROL_DB_OPERATIONS_RESULT: i32 = 2127;
const CONTROL_FIELD_TABS: i32 = 2128;
const CONTROL_FC_NAME_LABEL: i32 = 2129;
const CONTROL_FC_NAME: i32 = 2130;
const CONTROL_FC_TYPE_LABEL: i32 = 2131;
const CONTROL_FC_TYPE: i32 = 2132;
const CONTROL_FC_DEFAULT_LABEL: i32 = 2133;
const CONTROL_FC_DEFAULT: i32 = 2134;
const CONTROL_FC_NULL: i32 = 2135;
const CONTROL_FC_PK: i32 = 2136;
const CONTROL_FC_AUTO: i32 = 2137;
const CONTROL_FC_SAVE: i32 = 2138;
const CONTROL_FC_DROP: i32 = 2139;
const CONTROL_FC_RESULT: i32 = 2140;
const CONTROL_FC_SQL_LABEL: i32 = 2141;
const CONTROL_FC_SQL: i32 = 2142;
const CONTROL_FC_VALUES: i32 = 2143;

/// The window and every control in it, by the ids the form gives them.
pub struct MainWindowUi {
    pub hwnd: HWND,
    pub font: HFONT,
    pub toolbar: HWND,
    /// The StatusBar `status` on this window: `ui.status.` lists what it can do.
    /// ไทย: StatusBar ชื่อ status บนหน้าต่างนี้ - พิมพ์ ui.status. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub status: phai_ui::ctl::StatusBar,
    /// The ContextMenu `explorer_menu` on this window: `ui.explorer_menu.` lists what it can do.
    /// ไทย: ContextMenu ชื่อ explorer_menu บนหน้าต่างนี้ - พิมพ์ ui.explorer_menu. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub explorer_menu: phai_ui::ctl::ContextMenu,
    /// The ContextMenu `db_table_menu` on this window: `ui.db_table_menu.` lists what it can do.
    /// ไทย: ContextMenu ชื่อ db_table_menu บนหน้าต่างนี้ - พิมพ์ ui.db_table_menu. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub db_table_menu: phai_ui::ctl::ContextMenu,
    /// The ContextMenu `browse_menu` on this window: `ui.browse_menu.` lists what it can do.
    /// ไทย: ContextMenu ชื่อ browse_menu บนหน้าต่างนี้ - พิมพ์ ui.browse_menu. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub browse_menu: phai_ui::ctl::ContextMenu,
    /// The SplitContainer `panes` on this window: `ui.panes.` lists what it can do.
    /// ไทย: SplitContainer ชื่อ panes บนหน้าต่างนี้ - พิมพ์ ui.panes. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub panes: phai_ui::ctl::SplitContainer,
    /// The Panel `explorer_head` on this window: `ui.explorer_head.` lists what it can do.
    /// ไทย: Panel ชื่อ explorer_head บนหน้าต่างนี้ - พิมพ์ ui.explorer_head. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub explorer_head: phai_ui::ctl::Panel,
    /// The Label `explorer_title` on this window: `ui.explorer_title.` lists what it can do.
    /// ไทย: Label ชื่อ explorer_title บนหน้าต่างนี้ - พิมพ์ ui.explorer_title. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub explorer_title: phai_ui::ctl::Label,
    /// The Panel `explorer_line` on this window: `ui.explorer_line.` lists what it can do.
    /// ไทย: Panel ชื่อ explorer_line บนหน้าต่างนี้ - พิมพ์ ui.explorer_line. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub explorer_line: phai_ui::ctl::Panel,
    /// The TreeView `explorer` on this window: `ui.explorer.` lists what it can do.
    /// ไทย: TreeView ชื่อ explorer บนหน้าต่างนี้ - พิมพ์ ui.explorer. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub explorer: phai_ui::ctl::TreeView,
    /// The Panel `details_head` on this window: `ui.details_head.` lists what it can do.
    /// ไทย: Panel ชื่อ details_head บนหน้าต่างนี้ - พิมพ์ ui.details_head. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub details_head: phai_ui::ctl::Panel,
    /// The Label `details_title` on this window: `ui.details_title.` lists what it can do.
    /// ไทย: Label ชื่อ details_title บนหน้าต่างนี้ - พิมพ์ ui.details_title. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub details_title: phai_ui::ctl::Label,
    /// The Label `details_info` on this window: `ui.details_info.` lists what it can do.
    /// ไทย: Label ชื่อ details_info บนหน้าต่างนี้ - พิมพ์ ui.details_info. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub details_info: phai_ui::ctl::Label,
    /// The Panel `details_line` on this window: `ui.details_line.` lists what it can do.
    /// ไทย: Panel ชื่อ details_line บนหน้าต่างนี้ - พิมพ์ ui.details_line. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub details_line: phai_ui::ctl::Panel,
    /// The TabControl `detail_tabs` on this window: `ui.detail_tabs.` lists what it can do.
    /// ไทย: TabControl ชื่อ detail_tabs บนหน้าต่างนี้ - พิมพ์ ui.detail_tabs. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub detail_tabs: phai_ui::ctl::TabControl,
    /// The TextBox `filter` on this window: `ui.filter.` lists what it can do.
    /// ไทย: TextBox ชื่อ filter บนหน้าต่างนี้ - พิมพ์ ui.filter. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub filter: phai_ui::ctl::TextBox,
    /// The Grid `browse` on this window: `ui.browse.` lists what it can do.
    /// ไทย: Grid ชื่อ browse บนหน้าต่างนี้ - พิมพ์ ui.browse. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub browse: phai_ui::ctl::Grid,
    /// The Button `s_add_column` on this window: `ui.s_add_column.` lists what it can do.
    /// ไทย: Button ชื่อ s_add_column บนหน้าต่างนี้ - พิมพ์ ui.s_add_column. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub s_add_column: phai_ui::ctl::Button,
    /// The Button `s_remove_column` on this window: `ui.s_remove_column.` lists what it can do.
    /// ไทย: Button ชื่อ s_remove_column บนหน้าต่างนี้ - พิมพ์ ui.s_remove_column. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub s_remove_column: phai_ui::ctl::Button,
    /// The Button `s_up` on this window: `ui.s_up.` lists what it can do.
    /// ไทย: Button ชื่อ s_up บนหน้าต่างนี้ - พิมพ์ ui.s_up. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub s_up: phai_ui::ctl::Button,
    /// The Button `s_down` on this window: `ui.s_down.` lists what it can do.
    /// ไทย: Button ชื่อ s_down บนหน้าต่างนี้ - พิมพ์ ui.s_down. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub s_down: phai_ui::ctl::Button,
    /// The Button `s_execute` on this window: `ui.s_execute.` lists what it can do.
    /// ไทย: Button ชื่อ s_execute บนหน้าต่างนี้ - พิมพ์ ui.s_execute. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub s_execute: phai_ui::ctl::Button,
    /// The Button `s_cancel` on this window: `ui.s_cancel.` lists what it can do.
    /// ไทย: Button ชื่อ s_cancel บนหน้าต่างนี้ - พิมพ์ ui.s_cancel. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub s_cancel: phai_ui::ctl::Button,
    /// The Label `s_status` on this window: `ui.s_status.` lists what it can do.
    /// ไทย: Label ชื่อ s_status บนหน้าต่างนี้ - พิมพ์ ui.s_status. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub s_status: phai_ui::ctl::Label,
    /// The Grid `fields` on this window: `ui.fields.` lists what it can do.
    /// ไทย: Grid ชื่อ fields บนหน้าต่างนี้ - พิมพ์ ui.fields. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub fields: phai_ui::ctl::Grid,
    /// The Label `indexes_label` on this window: `ui.indexes_label.` lists what it can do.
    /// ไทย: Label ชื่อ indexes_label บนหน้าต่างนี้ - พิมพ์ ui.indexes_label. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub indexes_label: phai_ui::ctl::Label,
    /// The Button `s_add_index` on this window: `ui.s_add_index.` lists what it can do.
    /// ไทย: Button ชื่อ s_add_index บนหน้าต่างนี้ - พิมพ์ ui.s_add_index. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub s_add_index: phai_ui::ctl::Button,
    /// The Button `s_remove_index` on this window: `ui.s_remove_index.` lists what it can do.
    /// ไทย: Button ชื่อ s_remove_index บนหน้าต่างนี้ - พิมพ์ ui.s_remove_index. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub s_remove_index: phai_ui::ctl::Button,
    /// The Grid `indexes` on this window: `ui.indexes.` lists what it can do.
    /// ไทย: Grid ชื่อ indexes บนหน้าต่างนี้ - พิมพ์ ui.indexes. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub indexes: phai_ui::ctl::Grid,
    /// The Label `fkeys_label` on this window: `ui.fkeys_label.` lists what it can do.
    /// ไทย: Label ชื่อ fkeys_label บนหน้าต่างนี้ - พิมพ์ ui.fkeys_label. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub fkeys_label: phai_ui::ctl::Label,
    /// The Button `s_add_fkey` on this window: `ui.s_add_fkey.` lists what it can do.
    /// ไทย: Button ชื่อ s_add_fkey บนหน้าต่างนี้ - พิมพ์ ui.s_add_fkey. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub s_add_fkey: phai_ui::ctl::Button,
    /// The Button `s_remove_fkey` on this window: `ui.s_remove_fkey.` lists what it can do.
    /// ไทย: Button ชื่อ s_remove_fkey บนหน้าต่างนี้ - พิมพ์ ui.s_remove_fkey. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub s_remove_fkey: phai_ui::ctl::Button,
    /// The Grid `fkeys` on this window: `ui.fkeys.` lists what it can do.
    /// ไทย: Grid ชื่อ fkeys บนหน้าต่างนี้ - พิมพ์ ui.fkeys. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub fkeys: phai_ui::ctl::Grid,
    /// The Label `s_sql_label` on this window: `ui.s_sql_label.` lists what it can do.
    /// ไทย: Label ชื่อ s_sql_label บนหน้าต่างนี้ - พิมพ์ ui.s_sql_label. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub s_sql_label: phai_ui::ctl::Label,
    /// The TextBox `s_sql` on this window: `ui.s_sql.` lists what it can do.
    /// ไทย: TextBox ชื่อ s_sql บนหน้าต่างนี้ - พิมพ์ ui.s_sql. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub s_sql: phai_ui::ctl::TextBox,
    /// The Label `sql_title` on this window: `ui.sql_title.` lists what it can do.
    /// ไทย: Label ชื่อ sql_title บนหน้าต่างนี้ - พิมพ์ ui.sql_title. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub sql_title: phai_ui::ctl::Label,
    /// The TextBox `sql` on this window: `ui.sql.` lists what it can do.
    /// ไทย: TextBox ชื่อ sql บนหน้าต่างนี้ - พิมพ์ ui.sql. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub sql: phai_ui::ctl::TextBox,
    /// The Label `sql_fields_label` on this window: `ui.sql_fields_label.` lists what it can do.
    /// ไทย: Label ชื่อ sql_fields_label บนหน้าต่างนี้ - พิมพ์ ui.sql_fields_label. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub sql_fields_label: phai_ui::ctl::Label,
    /// The ListBox `sql_fields` on this window: `ui.sql_fields.` lists what it can do.
    /// ไทย: ListBox ชื่อ sql_fields บนหน้าต่างนี้ - พิมพ์ ui.sql_fields. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub sql_fields: phai_ui::ctl::ListBox,
    /// The Button `sql_put_fields` on this window: `ui.sql_put_fields.` lists what it can do.
    /// ไทย: Button ชื่อ sql_put_fields บนหน้าต่างนี้ - พิมพ์ ui.sql_put_fields. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub sql_put_fields: phai_ui::ctl::Button,
    /// The Button `sql_select_all` on this window: `ui.sql_select_all.` lists what it can do.
    /// ไทย: Button ชื่อ sql_select_all บนหน้าต่างนี้ - พิมพ์ ui.sql_select_all. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub sql_select_all: phai_ui::ctl::Button,
    /// The Button `sql_select` on this window: `ui.sql_select.` lists what it can do.
    /// ไทย: Button ชื่อ sql_select บนหน้าต่างนี้ - พิมพ์ ui.sql_select. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub sql_select: phai_ui::ctl::Button,
    /// The Button `sql_insert` on this window: `ui.sql_insert.` lists what it can do.
    /// ไทย: Button ชื่อ sql_insert บนหน้าต่างนี้ - พิมพ์ ui.sql_insert. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub sql_insert: phai_ui::ctl::Button,
    /// The Button `sql_update` on this window: `ui.sql_update.` lists what it can do.
    /// ไทย: Button ชื่อ sql_update บนหน้าต่างนี้ - พิมพ์ ui.sql_update. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub sql_update: phai_ui::ctl::Button,
    /// The Button `sql_delete` on this window: `ui.sql_delete.` lists what it can do.
    /// ไทย: Button ชื่อ sql_delete บนหน้าต่างนี้ - พิมพ์ ui.sql_delete. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub sql_delete: phai_ui::ctl::Button,
    /// The Button `sql_clear` on this window: `ui.sql_clear.` lists what it can do.
    /// ไทย: Button ชื่อ sql_clear บนหน้าต่างนี้ - พิมพ์ ui.sql_clear. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub sql_clear: phai_ui::ctl::Button,
    /// The Button `sql_format` on this window: `ui.sql_format.` lists what it can do.
    /// ไทย: Button ชื่อ sql_format บนหน้าต่างนี้ - พิมพ์ ui.sql_format. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub sql_format: phai_ui::ctl::Button,
    /// The Button `run_sql` on this window: `ui.run_sql.` lists what it can do.
    /// ไทย: Button ชื่อ run_sql บนหน้าต่างนี้ - พิมพ์ ui.run_sql. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub run_sql: phai_ui::ctl::Button,
    /// The Button `sql_plan` on this window: `ui.sql_plan.` lists what it can do.
    /// ไทย: Button ชื่อ sql_plan บนหน้าต่างนี้ - พิมพ์ ui.sql_plan. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub sql_plan: phai_ui::ctl::Button,
    /// The Button `sql_history` on this window: `ui.sql_history.` lists what it can do.
    /// ไทย: Button ชื่อ sql_history บนหน้าต่างนี้ - พิมพ์ ui.sql_history. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub sql_history: phai_ui::ctl::Button,
    /// The Label `sql_result` on this window: `ui.sql_result.` lists what it can do.
    /// ไทย: Label ชื่อ sql_result บนหน้าต่างนี้ - พิมพ์ ui.sql_result. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub sql_result: phai_ui::ctl::Label,
    /// The ComboBox `sql_sets` on this window: `ui.sql_sets.` lists what it can do.
    /// ไทย: ComboBox ชื่อ sql_sets บนหน้าต่างนี้ - พิมพ์ ui.sql_sets. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub sql_sets: phai_ui::ctl::ComboBox,
    /// The CheckBox `sql_as_text` on this window: `ui.sql_as_text.` lists what it can do.
    /// ไทย: CheckBox ชื่อ sql_as_text บนหน้าต่างนี้ - พิมพ์ ui.sql_as_text. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub sql_as_text: phai_ui::ctl::CheckBox,
    /// The Grid `sql_results` on this window: `ui.sql_results.` lists what it can do.
    /// ไทย: Grid ชื่อ sql_results บนหน้าต่างนี้ - พิมพ์ ui.sql_results. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub sql_results: phai_ui::ctl::Grid,
    /// The TextBox `sql_text` on this window: `ui.sql_text.` lists what it can do.
    /// ไทย: TextBox ชื่อ sql_text บนหน้าต่างนี้ - พิมพ์ ui.sql_text. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub sql_text: phai_ui::ctl::TextBox,
    /// The Label `sql_messages_label` on this window: `ui.sql_messages_label.` lists what it can do.
    /// ไทย: Label ชื่อ sql_messages_label บนหน้าต่างนี้ - พิมพ์ ui.sql_messages_label. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub sql_messages_label: phai_ui::ctl::Label,
    /// The TextBox `sql_messages` on this window: `ui.sql_messages.` lists what it can do.
    /// ไทย: TextBox ชื่อ sql_messages บนหน้าต่างนี้ - พิมพ์ ui.sql_messages. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub sql_messages: phai_ui::ctl::TextBox,
    /// The Label `search_intro` on this window: `ui.search_intro.` lists what it can do.
    /// ไทย: Label ชื่อ search_intro บนหน้าต่างนี้ - พิมพ์ ui.search_intro. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub search_intro: phai_ui::ctl::Label,
    /// The Grid `search_form` on this window: `ui.search_form.` lists what it can do.
    /// ไทย: Grid ชื่อ search_form บนหน้าต่างนี้ - พิมพ์ ui.search_form. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub search_form: phai_ui::ctl::Grid,
    /// The Button `run_search` on this window: `ui.run_search.` lists what it can do.
    /// ไทย: Button ชื่อ run_search บนหน้าต่างนี้ - พิมพ์ ui.run_search. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub run_search: phai_ui::ctl::Button,
    /// The Button `clear_search` on this window: `ui.clear_search.` lists what it can do.
    /// ไทย: Button ชื่อ clear_search บนหน้าต่างนี้ - พิมพ์ ui.clear_search. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub clear_search: phai_ui::ctl::Button,
    /// The Label `search_result` on this window: `ui.search_result.` lists what it can do.
    /// ไทย: Label ชื่อ search_result บนหน้าต่างนี้ - พิมพ์ ui.search_result. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub search_result: phai_ui::ctl::Label,
    /// The Grid `search_results` on this window: `ui.search_results.` lists what it can do.
    /// ไทย: Grid ชื่อ search_results บนหน้าต่างนี้ - พิมพ์ ui.search_results. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub search_results: phai_ui::ctl::Grid,
    /// The Grid `insert_form` on this window: `ui.insert_form.` lists what it can do.
    /// ไทย: Grid ชื่อ insert_form บนหน้าต่างนี้ - พิมพ์ ui.insert_form. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub insert_form: phai_ui::ctl::Grid,
    /// The Button `insert_row` on this window: `ui.insert_row.` lists what it can do.
    /// ไทย: Button ชื่อ insert_row บนหน้าต่างนี้ - พิมพ์ ui.insert_row. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub insert_row: phai_ui::ctl::Button,
    /// The CheckBox `insert_again` on this window: `ui.insert_again.` lists what it can do.
    /// ไทย: CheckBox ชื่อ insert_again บนหน้าต่างนี้ - พิมพ์ ui.insert_again. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub insert_again: phai_ui::ctl::CheckBox,
    /// The Label `insert_result` on this window: `ui.insert_result.` lists what it can do.
    /// ไทย: Label ชื่อ insert_result บนหน้าต่างนี้ - พิมพ์ ui.insert_result. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub insert_result: phai_ui::ctl::Label,
    /// The Label `export_intro` on this window: `ui.export_intro.` lists what it can do.
    /// ไทย: Label ชื่อ export_intro บนหน้าต่างนี้ - พิมพ์ ui.export_intro. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub export_intro: phai_ui::ctl::Label,
    /// The RadioButton `export_as_sql` on this window: `ui.export_as_sql.` lists what it can do.
    /// ไทย: RadioButton ชื่อ export_as_sql บนหน้าต่างนี้ - พิมพ์ ui.export_as_sql. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub export_as_sql: phai_ui::ctl::RadioButton,
    /// The RadioButton `export_as_csv` on this window: `ui.export_as_csv.` lists what it can do.
    /// ไทย: RadioButton ชื่อ export_as_csv บนหน้าต่างนี้ - พิมพ์ ui.export_as_csv. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub export_as_csv: phai_ui::ctl::RadioButton,
    /// The Button `export_go` on this window: `ui.export_go.` lists what it can do.
    /// ไทย: Button ชื่อ export_go บนหน้าต่างนี้ - พิมพ์ ui.export_go. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub export_go: phai_ui::ctl::Button,
    /// The Label `export_result` on this window: `ui.export_result.` lists what it can do.
    /// ไทย: Label ชื่อ export_result บนหน้าต่างนี้ - พิมพ์ ui.export_result. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub export_result: phai_ui::ctl::Label,
    /// The Label `import_intro` on this window: `ui.import_intro.` lists what it can do.
    /// ไทย: Label ชื่อ import_intro บนหน้าต่างนี้ - พิมพ์ ui.import_intro. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub import_intro: phai_ui::ctl::Label,
    /// The Button `import_csv` on this window: `ui.import_csv.` lists what it can do.
    /// ไทย: Button ชื่อ import_csv บนหน้าต่างนี้ - พิมพ์ ui.import_csv. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub import_csv: phai_ui::ctl::Button,
    /// The Button `import_sql` on this window: `ui.import_sql.` lists what it can do.
    /// ไทย: Button ชื่อ import_sql บนหน้าต่างนี้ - พิมพ์ ui.import_sql. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub import_sql: phai_ui::ctl::Button,
    /// The Label `import_result` on this window: `ui.import_result.` lists what it can do.
    /// ไทย: Label ชื่อ import_result บนหน้าต่างนี้ - พิมพ์ ui.import_result. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub import_result: phai_ui::ctl::Label,
    /// The Label `rename_label` on this window: `ui.rename_label.` lists what it can do.
    /// ไทย: Label ชื่อ rename_label บนหน้าต่างนี้ - พิมพ์ ui.rename_label. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub rename_label: phai_ui::ctl::Label,
    /// The TextBox `rename_to` on this window: `ui.rename_to.` lists what it can do.
    /// ไทย: TextBox ชื่อ rename_to บนหน้าต่างนี้ - พิมพ์ ui.rename_to. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub rename_to: phai_ui::ctl::TextBox,
    /// The Button `rename_go` on this window: `ui.rename_go.` lists what it can do.
    /// ไทย: Button ชื่อ rename_go บนหน้าต่างนี้ - พิมพ์ ui.rename_go. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub rename_go: phai_ui::ctl::Button,
    /// The Label `copy_label` on this window: `ui.copy_label.` lists what it can do.
    /// ไทย: Label ชื่อ copy_label บนหน้าต่างนี้ - พิมพ์ ui.copy_label. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub copy_label: phai_ui::ctl::Label,
    /// The TextBox `copy_to` on this window: `ui.copy_to.` lists what it can do.
    /// ไทย: TextBox ชื่อ copy_to บนหน้าต่างนี้ - พิมพ์ ui.copy_to. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub copy_to: phai_ui::ctl::TextBox,
    /// The CheckBox `copy_rows` on this window: `ui.copy_rows.` lists what it can do.
    /// ไทย: CheckBox ชื่อ copy_rows บนหน้าต่างนี้ - พิมพ์ ui.copy_rows. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub copy_rows: phai_ui::ctl::CheckBox,
    /// The Button `copy_go` on this window: `ui.copy_go.` lists what it can do.
    /// ไทย: Button ชื่อ copy_go บนหน้าต่างนี้ - พิมพ์ ui.copy_go. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub copy_go: phai_ui::ctl::Button,
    /// The Label `maintenance_label` on this window: `ui.maintenance_label.` lists what it can do.
    /// ไทย: Label ชื่อ maintenance_label บนหน้าต่างนี้ - พิมพ์ ui.maintenance_label. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub maintenance_label: phai_ui::ctl::Label,
    /// The Button `check_db` on this window: `ui.check_db.` lists what it can do.
    /// ไทย: Button ชื่อ check_db บนหน้าต่างนี้ - พิมพ์ ui.check_db. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub check_db: phai_ui::ctl::Button,
    /// The Button `vacuum_db` on this window: `ui.vacuum_db.` lists what it can do.
    /// ไทย: Button ชื่อ vacuum_db บนหน้าต่างนี้ - พิมพ์ ui.vacuum_db. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub vacuum_db: phai_ui::ctl::Button,
    /// The Button `empty_table` on this window: `ui.empty_table.` lists what it can do.
    /// ไทย: Button ชื่อ empty_table บนหน้าต่างนี้ - พิมพ์ ui.empty_table. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub empty_table: phai_ui::ctl::Button,
    /// The Button `drop_table_button` on this window: `ui.drop_table_button.` lists what it can do.
    /// ไทย: Button ชื่อ drop_table_button บนหน้าต่างนี้ - พิมพ์ ui.drop_table_button. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub drop_table_button: phai_ui::ctl::Button,
    /// The Label `operations_result` on this window: `ui.operations_result.` lists what it can do.
    /// ไทย: Label ชื่อ operations_result บนหน้าต่างนี้ - พิมพ์ ui.operations_result. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub operations_result: phai_ui::ctl::Label,
    /// The TabControl `db_tabs` on this window: `ui.db_tabs.` lists what it can do.
    /// ไทย: TabControl ชื่อ db_tabs บนหน้าต่างนี้ - พิมพ์ ui.db_tabs. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub db_tabs: phai_ui::ctl::TabControl,
    /// The Button `db_new_table` on this window: `ui.db_new_table.` lists what it can do.
    /// ไทย: Button ชื่อ db_new_table บนหน้าต่างนี้ - พิมพ์ ui.db_new_table. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub db_new_table: phai_ui::ctl::Button,
    /// The Label `db_tables_hint` on this window: `ui.db_tables_hint.` lists what it can do.
    /// ไทย: Label ชื่อ db_tables_hint บนหน้าต่างนี้ - พิมพ์ ui.db_tables_hint. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub db_tables_hint: phai_ui::ctl::Label,
    /// The Grid `db_tables` on this window: `ui.db_tables.` lists what it can do.
    /// ไทย: Grid ชื่อ db_tables บนหน้าต่างนี้ - พิมพ์ ui.db_tables. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub db_tables: phai_ui::ctl::Grid,
    /// The TextBox `db_sql` on this window: `ui.db_sql.` lists what it can do.
    /// ไทย: TextBox ชื่อ db_sql บนหน้าต่างนี้ - พิมพ์ ui.db_sql. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub db_sql: phai_ui::ctl::TextBox,
    /// The Button `db_run_sql` on this window: `ui.db_run_sql.` lists what it can do.
    /// ไทย: Button ชื่อ db_run_sql บนหน้าต่างนี้ - พิมพ์ ui.db_run_sql. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub db_run_sql: phai_ui::ctl::Button,
    /// The Button `db_sql_plan` on this window: `ui.db_sql_plan.` lists what it can do.
    /// ไทย: Button ชื่อ db_sql_plan บนหน้าต่างนี้ - พิมพ์ ui.db_sql_plan. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub db_sql_plan: phai_ui::ctl::Button,
    /// The Button `db_sql_history` on this window: `ui.db_sql_history.` lists what it can do.
    /// ไทย: Button ชื่อ db_sql_history บนหน้าต่างนี้ - พิมพ์ ui.db_sql_history. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub db_sql_history: phai_ui::ctl::Button,
    /// The Label `db_sql_result` on this window: `ui.db_sql_result.` lists what it can do.
    /// ไทย: Label ชื่อ db_sql_result บนหน้าต่างนี้ - พิมพ์ ui.db_sql_result. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub db_sql_result: phai_ui::ctl::Label,
    /// The ComboBox `db_sql_sets` on this window: `ui.db_sql_sets.` lists what it can do.
    /// ไทย: ComboBox ชื่อ db_sql_sets บนหน้าต่างนี้ - พิมพ์ ui.db_sql_sets. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub db_sql_sets: phai_ui::ctl::ComboBox,
    /// The CheckBox `db_sql_as_text` on this window: `ui.db_sql_as_text.` lists what it can do.
    /// ไทย: CheckBox ชื่อ db_sql_as_text บนหน้าต่างนี้ - พิมพ์ ui.db_sql_as_text. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub db_sql_as_text: phai_ui::ctl::CheckBox,
    /// The Grid `db_sql_results` on this window: `ui.db_sql_results.` lists what it can do.
    /// ไทย: Grid ชื่อ db_sql_results บนหน้าต่างนี้ - พิมพ์ ui.db_sql_results. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub db_sql_results: phai_ui::ctl::Grid,
    /// The TextBox `db_sql_text` on this window: `ui.db_sql_text.` lists what it can do.
    /// ไทย: TextBox ชื่อ db_sql_text บนหน้าต่างนี้ - พิมพ์ ui.db_sql_text. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub db_sql_text: phai_ui::ctl::TextBox,
    /// The Label `db_sql_messages_label` on this window: `ui.db_sql_messages_label.` lists what it can do.
    /// ไทย: Label ชื่อ db_sql_messages_label บนหน้าต่างนี้ - พิมพ์ ui.db_sql_messages_label. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub db_sql_messages_label: phai_ui::ctl::Label,
    /// The TextBox `db_sql_messages` on this window: `ui.db_sql_messages.` lists what it can do.
    /// ไทย: TextBox ชื่อ db_sql_messages บนหน้าต่างนี้ - พิมพ์ ui.db_sql_messages. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub db_sql_messages: phai_ui::ctl::TextBox,
    /// The Label `db_export_intro` on this window: `ui.db_export_intro.` lists what it can do.
    /// ไทย: Label ชื่อ db_export_intro บนหน้าต่างนี้ - พิมพ์ ui.db_export_intro. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub db_export_intro: phai_ui::ctl::Label,
    /// The Button `db_export` on this window: `ui.db_export.` lists what it can do.
    /// ไทย: Button ชื่อ db_export บนหน้าต่างนี้ - พิมพ์ ui.db_export. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub db_export: phai_ui::ctl::Button,
    /// The Label `db_export_result` on this window: `ui.db_export_result.` lists what it can do.
    /// ไทย: Label ชื่อ db_export_result บนหน้าต่างนี้ - พิมพ์ ui.db_export_result. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub db_export_result: phai_ui::ctl::Label,
    /// The Label `db_import_intro` on this window: `ui.db_import_intro.` lists what it can do.
    /// ไทย: Label ชื่อ db_import_intro บนหน้าต่างนี้ - พิมพ์ ui.db_import_intro. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub db_import_intro: phai_ui::ctl::Label,
    /// The Button `db_import` on this window: `ui.db_import.` lists what it can do.
    /// ไทย: Button ชื่อ db_import บนหน้าต่างนี้ - พิมพ์ ui.db_import. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub db_import: phai_ui::ctl::Button,
    /// The Label `db_import_result` on this window: `ui.db_import_result.` lists what it can do.
    /// ไทย: Label ชื่อ db_import_result บนหน้าต่างนี้ - พิมพ์ ui.db_import_result. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub db_import_result: phai_ui::ctl::Label,
    /// The Label `users_note` on this window: `ui.users_note.` lists what it can do.
    /// ไทย: Label ชื่อ users_note บนหน้าต่างนี้ - พิมพ์ ui.users_note. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub users_note: phai_ui::ctl::Label,
    /// The Button `add_user` on this window: `ui.add_user.` lists what it can do.
    /// ไทย: Button ชื่อ add_user บนหน้าต่างนี้ - พิมพ์ ui.add_user. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub add_user: phai_ui::ctl::Button,
    /// The Button `edit_user` on this window: `ui.edit_user.` lists what it can do.
    /// ไทย: Button ชื่อ edit_user บนหน้าต่างนี้ - พิมพ์ ui.edit_user. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub edit_user: phai_ui::ctl::Button,
    /// The Button `drop_user` on this window: `ui.drop_user.` lists what it can do.
    /// ไทย: Button ชื่อ drop_user บนหน้าต่างนี้ - พิมพ์ ui.drop_user. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub drop_user: phai_ui::ctl::Button,
    /// The Grid `users` on this window: `ui.users.` lists what it can do.
    /// ไทย: Grid ชื่อ users บนหน้าต่างนี้ - พิมพ์ ui.users. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub users: phai_ui::ctl::Grid,
    /// The Label `enc_state` on this window: `ui.enc_state.` lists what it can do.
    /// ไทย: Label ชื่อ enc_state บนหน้าต่างนี้ - พิมพ์ ui.enc_state. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub enc_state: phai_ui::ctl::Label,
    /// The Label `enc_note` on this window: `ui.enc_note.` lists what it can do.
    /// ไทย: Label ชื่อ enc_note บนหน้าต่างนี้ - พิมพ์ ui.enc_note. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub enc_note: phai_ui::ctl::Label,
    /// The Label `enc_key_label` on this window: `ui.enc_key_label.` lists what it can do.
    /// ไทย: Label ชื่อ enc_key_label บนหน้าต่างนี้ - พิมพ์ ui.enc_key_label. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub enc_key_label: phai_ui::ctl::Label,
    /// The TextBox `enc_key` on this window: `ui.enc_key.` lists what it can do.
    /// ไทย: TextBox ชื่อ enc_key บนหน้าต่างนี้ - พิมพ์ ui.enc_key. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub enc_key: phai_ui::ctl::TextBox,
    /// The Label `enc_again_label` on this window: `ui.enc_again_label.` lists what it can do.
    /// ไทย: Label ชื่อ enc_again_label บนหน้าต่างนี้ - พิมพ์ ui.enc_again_label. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub enc_again_label: phai_ui::ctl::Label,
    /// The TextBox `enc_again` on this window: `ui.enc_again.` lists what it can do.
    /// ไทย: TextBox ชื่อ enc_again บนหน้าต่างนี้ - พิมพ์ ui.enc_again. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub enc_again: phai_ui::ctl::TextBox,
    /// The Button `enc_go` on this window: `ui.enc_go.` lists what it can do.
    /// ไทย: Button ชื่อ enc_go บนหน้าต่างนี้ - พิมพ์ ui.enc_go. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub enc_go: phai_ui::ctl::Button,
    /// The Button `enc_remove` on this window: `ui.enc_remove.` lists what it can do.
    /// ไทย: Button ชื่อ enc_remove บนหน้าต่างนี้ - พิมพ์ ui.enc_remove. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub enc_remove: phai_ui::ctl::Button,
    /// The Button `enc_slots` on this window: `ui.enc_slots.` lists what it can do.
    /// ไทย: Button ชื่อ enc_slots บนหน้าต่างนี้ - พิมพ์ ui.enc_slots. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub enc_slots: phai_ui::ctl::Button,
    /// The Label `enc_result` on this window: `ui.enc_result.` lists what it can do.
    /// ไทย: Label ชื่อ enc_result บนหน้าต่างนี้ - พิมพ์ ui.enc_result. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub enc_result: phai_ui::ctl::Label,
    /// The Button `db_check` on this window: `ui.db_check.` lists what it can do.
    /// ไทย: Button ชื่อ db_check บนหน้าต่างนี้ - พิมพ์ ui.db_check. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub db_check: phai_ui::ctl::Button,
    /// The Button `db_vacuum` on this window: `ui.db_vacuum.` lists what it can do.
    /// ไทย: Button ชื่อ db_vacuum บนหน้าต่างนี้ - พิมพ์ ui.db_vacuum. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub db_vacuum: phai_ui::ctl::Button,
    /// The Button `db_keys` on this window: `ui.db_keys.` lists what it can do.
    /// ไทย: Button ชื่อ db_keys บนหน้าต่างนี้ - พิมพ์ ui.db_keys. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub db_keys: phai_ui::ctl::Button,
    /// The Label `db_operations_result` on this window: `ui.db_operations_result.` lists what it can do.
    /// ไทย: Label ชื่อ db_operations_result บนหน้าต่างนี้ - พิมพ์ ui.db_operations_result. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub db_operations_result: phai_ui::ctl::Label,
    /// The TabControl `field_tabs` on this window: `ui.field_tabs.` lists what it can do.
    /// ไทย: TabControl ชื่อ field_tabs บนหน้าต่างนี้ - พิมพ์ ui.field_tabs. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub field_tabs: phai_ui::ctl::TabControl,
    /// The Label `fc_name_label` on this window: `ui.fc_name_label.` lists what it can do.
    /// ไทย: Label ชื่อ fc_name_label บนหน้าต่างนี้ - พิมพ์ ui.fc_name_label. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub fc_name_label: phai_ui::ctl::Label,
    /// The TextBox `fc_name` on this window: `ui.fc_name.` lists what it can do.
    /// ไทย: TextBox ชื่อ fc_name บนหน้าต่างนี้ - พิมพ์ ui.fc_name. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub fc_name: phai_ui::ctl::TextBox,
    /// The Label `fc_type_label` on this window: `ui.fc_type_label.` lists what it can do.
    /// ไทย: Label ชื่อ fc_type_label บนหน้าต่างนี้ - พิมพ์ ui.fc_type_label. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub fc_type_label: phai_ui::ctl::Label,
    /// The ComboBox `fc_type` on this window: `ui.fc_type.` lists what it can do.
    /// ไทย: ComboBox ชื่อ fc_type บนหน้าต่างนี้ - พิมพ์ ui.fc_type. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub fc_type: phai_ui::ctl::ComboBox,
    /// The Label `fc_default_label` on this window: `ui.fc_default_label.` lists what it can do.
    /// ไทย: Label ชื่อ fc_default_label บนหน้าต่างนี้ - พิมพ์ ui.fc_default_label. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub fc_default_label: phai_ui::ctl::Label,
    /// The TextBox `fc_default` on this window: `ui.fc_default.` lists what it can do.
    /// ไทย: TextBox ชื่อ fc_default บนหน้าต่างนี้ - พิมพ์ ui.fc_default. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub fc_default: phai_ui::ctl::TextBox,
    /// The CheckBox `fc_null` on this window: `ui.fc_null.` lists what it can do.
    /// ไทย: CheckBox ชื่อ fc_null บนหน้าต่างนี้ - พิมพ์ ui.fc_null. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub fc_null: phai_ui::ctl::CheckBox,
    /// The CheckBox `fc_pk` on this window: `ui.fc_pk.` lists what it can do.
    /// ไทย: CheckBox ชื่อ fc_pk บนหน้าต่างนี้ - พิมพ์ ui.fc_pk. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub fc_pk: phai_ui::ctl::CheckBox,
    /// The CheckBox `fc_auto` on this window: `ui.fc_auto.` lists what it can do.
    /// ไทย: CheckBox ชื่อ fc_auto บนหน้าต่างนี้ - พิมพ์ ui.fc_auto. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub fc_auto: phai_ui::ctl::CheckBox,
    /// The Button `fc_save` on this window: `ui.fc_save.` lists what it can do.
    /// ไทย: Button ชื่อ fc_save บนหน้าต่างนี้ - พิมพ์ ui.fc_save. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub fc_save: phai_ui::ctl::Button,
    /// The Button `fc_drop` on this window: `ui.fc_drop.` lists what it can do.
    /// ไทย: Button ชื่อ fc_drop บนหน้าต่างนี้ - พิมพ์ ui.fc_drop. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub fc_drop: phai_ui::ctl::Button,
    /// The Label `fc_result` on this window: `ui.fc_result.` lists what it can do.
    /// ไทย: Label ชื่อ fc_result บนหน้าต่างนี้ - พิมพ์ ui.fc_result. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub fc_result: phai_ui::ctl::Label,
    /// The Label `fc_sql_label` on this window: `ui.fc_sql_label.` lists what it can do.
    /// ไทย: Label ชื่อ fc_sql_label บนหน้าต่างนี้ - พิมพ์ ui.fc_sql_label. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub fc_sql_label: phai_ui::ctl::Label,
    /// The TextBox `fc_sql` on this window: `ui.fc_sql.` lists what it can do.
    /// ไทย: TextBox ชื่อ fc_sql บนหน้าต่างนี้ - พิมพ์ ui.fc_sql. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub fc_sql: phai_ui::ctl::TextBox,
    /// The Grid `fc_values` on this window: `ui.fc_values.` lists what it can do.
    /// ไทย: Grid ชื่อ fc_values บนหน้าต่างนี้ - พิมพ์ ui.fc_values. แล้วเลือกได้ว่ามันทำอะไรได้บ้าง
    pub fc_values: phai_ui::ctl::Grid,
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
    fn back_up(&mut self, ui: &MainWindowUi) {}
    fn restore_database(&mut self, ui: &MainWindowUi) {}
    fn exit(&mut self, ui: &MainWindowUi) {}
    fn new_table(&mut self, ui: &MainWindowUi) {}
    fn design_table(&mut self, ui: &MainWindowUi) {}
    fn edit_rows(&mut self, ui: &MainWindowUi) {}
    fn select_rows(&mut self, ui: &MainWindowUi) {}
    fn display_plan(&mut self, ui: &MainWindowUi) {}
    fn drop_table(&mut self, ui: &MainWindowUi) {}
    fn database_diagram(&mut self, ui: &MainWindowUi) {}
    fn refresh(&mut self, ui: &MainWindowUi) {}
    fn options(&mut self, ui: &MainWindowUi) {}
    fn sql_lessons(&mut self, ui: &MainWindowUi) {}
    fn about(&mut self, ui: &MainWindowUi) {}
    fn browse_table(&mut self, ui: &MainWindowUi) {}
    fn script_create(&mut self, ui: &MainWindowUi) {}
    fn script_drop(&mut self, ui: &MainWindowUi) {}
    fn script_drop_create(&mut self, ui: &MainWindowUi) {}
    fn script_select(&mut self, ui: &MainWindowUi) {}
    fn script_insert(&mut self, ui: &MainWindowUi) {}
    fn script_update(&mut self, ui: &MainWindowUi) {}
    fn script_delete(&mut self, ui: &MainWindowUi) {}
    fn script_part(&mut self, ui: &MainWindowUi) {}
    fn drop_part(&mut self, ui: &MainWindowUi) {}
    fn db_table_browse(&mut self, ui: &MainWindowUi) {}
    fn db_table_structure(&mut self, ui: &MainWindowUi) {}
    fn db_table_search(&mut self, ui: &MainWindowUi) {}
    fn db_table_insert(&mut self, ui: &MainWindowUi) {}
    fn db_table_empty(&mut self, ui: &MainWindowUi) {}
    fn db_table_drop(&mut self, ui: &MainWindowUi) {}
    fn export_page_csv(&mut self, ui: &MainWindowUi) {}
    fn panes_moved(&mut self, ui: &MainWindowUi) {}
    fn explorer_selected(&mut self, ui: &MainWindowUi) {}
    fn detail_page_changed(&mut self, ui: &MainWindowUi) {}
    fn filter_changed(&mut self, ui: &MainWindowUi) {}
    fn structure_add_column(&mut self, ui: &MainWindowUi) {}
    fn structure_remove_column(&mut self, ui: &MainWindowUi) {}
    fn structure_up(&mut self, ui: &MainWindowUi) {}
    fn structure_down(&mut self, ui: &MainWindowUi) {}
    fn structure_execute_clicked(&mut self, ui: &MainWindowUi) {}
    fn structure_cancel_clicked(&mut self, ui: &MainWindowUi) {}
    fn structure_changed(&mut self, ui: &MainWindowUi) {}
    fn structure_add_index(&mut self, ui: &MainWindowUi) {}
    fn structure_remove_index(&mut self, ui: &MainWindowUi) {}
    fn structure_add_fkey(&mut self, ui: &MainWindowUi) {}
    fn structure_remove_fkey(&mut self, ui: &MainWindowUi) {}
    fn sql_put_fields_clicked(&mut self, ui: &MainWindowUi) {}
    fn sql_select_all_clicked(&mut self, ui: &MainWindowUi) {}
    fn sql_select_clicked(&mut self, ui: &MainWindowUi) {}
    fn sql_insert_clicked(&mut self, ui: &MainWindowUi) {}
    fn sql_update_clicked(&mut self, ui: &MainWindowUi) {}
    fn sql_delete_clicked(&mut self, ui: &MainWindowUi) {}
    fn sql_clear_clicked(&mut self, ui: &MainWindowUi) {}
    fn sql_format_clicked(&mut self, ui: &MainWindowUi) {}
    fn run_sql_clicked(&mut self, ui: &MainWindowUi) {}
    fn sql_plan_clicked(&mut self, ui: &MainWindowUi) {}
    fn sql_history_clicked(&mut self, ui: &MainWindowUi) {}
    fn sql_set_chosen(&mut self, ui: &MainWindowUi) {}
    fn sql_as_text_clicked(&mut self, ui: &MainWindowUi) {}
    fn search_form_changed(&mut self, ui: &MainWindowUi) {}
    fn run_search_clicked(&mut self, ui: &MainWindowUi) {}
    fn clear_search_clicked(&mut self, ui: &MainWindowUi) {}
    fn insert_row_clicked(&mut self, ui: &MainWindowUi) {}
    fn export_clicked(&mut self, ui: &MainWindowUi) {}
    fn import_csv_clicked(&mut self, ui: &MainWindowUi) {}
    fn rename_clicked(&mut self, ui: &MainWindowUi) {}
    fn copy_clicked(&mut self, ui: &MainWindowUi) {}
    fn check_clicked(&mut self, ui: &MainWindowUi) {}
    fn vacuum_clicked(&mut self, ui: &MainWindowUi) {}
    fn empty_clicked(&mut self, ui: &MainWindowUi) {}
    fn db_page_changed(&mut self, ui: &MainWindowUi) {}
    fn db_run_sql_clicked(&mut self, ui: &MainWindowUi) {}
    fn db_sql_plan_clicked(&mut self, ui: &MainWindowUi) {}
    fn db_sql_history_clicked(&mut self, ui: &MainWindowUi) {}
    fn db_sql_set_chosen(&mut self, ui: &MainWindowUi) {}
    fn db_sql_as_text_clicked(&mut self, ui: &MainWindowUi) {}
    fn add_user_clicked(&mut self, ui: &MainWindowUi) {}
    fn edit_user_clicked(&mut self, ui: &MainWindowUi) {}
    fn drop_user_clicked(&mut self, ui: &MainWindowUi) {}
    fn encrypt_clicked(&mut self, ui: &MainWindowUi) {}
    fn decrypt_clicked(&mut self, ui: &MainWindowUi) {}
    fn field_page_changed(&mut self, ui: &MainWindowUi) {}
    fn field_form_changed(&mut self, ui: &MainWindowUi) {}
    fn field_save_clicked(&mut self, ui: &MainWindowUi) {}
    fn field_drop_clicked(&mut self, ui: &MainWindowUi) {}
    fn explorer_menu_opening(&mut self, ui: &MainWindowUi) {}
    fn browse_page_changed(&mut self, ui: &MainWindowUi) {}
    fn sql_field_chosen(&mut self, ui: &MainWindowUi) {}
    fn open_db_table_clicked(&mut self, ui: &MainWindowUi) {}
    fn values_page_changed(&mut self, ui: &MainWindowUi) {}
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
            theme::set_from_form(sheet);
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
            let shown = win::visible_flag(host.ui.detail_tabs.hwnd());
            host.ui.show_page(if shown { host.ui.detail_tabs.selected_index() } else { usize::MAX });
            let shown = win::visible_flag(host.ui.db_tabs.hwnd());
            host.ui.show_page_db_tabs(if shown { host.ui.db_tabs.selected_index() } else { usize::MAX });
            let shown = win::visible_flag(host.ui.field_tabs.hwnd());
            host.ui.show_page_field_tabs(if shown { host.ui.field_tabs.selected_index() } else { usize::MAX });
            win::set_state(hwnd, host);
            win::theme_frame(hwnd);
            phai_ui::form::set_icon(hwnd, include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/phai-dbstudio.ico")));
            let style = wm::GetWindowLongW(hwnd, wm::GWL_STYLE) as u32;
            let ex = wm::GetWindowLongW(hwnd, wm::GWL_EXSTYLE) as u32;
            let mut r = RECT { left: 0, top: 0, right: win::px(hwnd, 1000), bottom: win::px(hwnd, 620) };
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
            let s = wide(t("Back Up..."));
            let _ = wm::AppendMenuW(m1, wm::MF_STRING, ID_BACK_UP as usize, PCWSTR(s.as_ptr()));
            let s = wide(t("Restore..."));
            let _ = wm::AppendMenuW(m1, wm::MF_STRING, ID_RESTORE_DATABASE as usize, PCWSTR(s.as_ptr()));
            let _ = wm::AppendMenuW(m1, wm::MF_SEPARATOR, 0, None);
            let s = wide(t("Exit"));
            let _ = wm::AppendMenuW(m1, wm::MF_STRING, ID_EXIT as usize, PCWSTR(s.as_ptr()));
            let s = wide(t("&File"));
            let _ = wm::AppendMenuW(bar, wm::MF_POPUP, m1.0 as usize, PCWSTR(s.as_ptr()));
            let m2 = wm::CreatePopupMenu().unwrap_or_default();
            let s = wide(&format!("{}{}", t("New Table..."), "\tCtrl+T"));
            let _ = wm::AppendMenuW(m2, wm::MF_STRING, ID_NEW_TABLE as usize, PCWSTR(s.as_ptr()));
            let s = wide(&format!("{}{}", t("Structure"), "\tCtrl+D"));
            let _ = wm::AppendMenuW(m2, wm::MF_STRING, ID_DESIGN_TABLE as usize, PCWSTR(s.as_ptr()));
            let s = wide(&format!("{}{}", t("Edit Rows"), "\tCtrl+E"));
            let _ = wm::AppendMenuW(m2, wm::MF_STRING, ID_EDIT_ROWS as usize, PCWSTR(s.as_ptr()));
            let s = wide(t("Select Top 1000 Rows"));
            let _ = wm::AppendMenuW(m2, wm::MF_STRING, ID_SELECT_ROWS as usize, PCWSTR(s.as_ptr()));
            let s = wide(&format!("{}{}", t("Display Plan"), "\tCtrl+L"));
            let _ = wm::AppendMenuW(m2, wm::MF_STRING, ID_DISPLAY_PLAN as usize, PCWSTR(s.as_ptr()));
            let _ = wm::AppendMenuW(m2, wm::MF_SEPARATOR, 0, None);
            let s = wide(t("Delete Table..."));
            let _ = wm::AppendMenuW(m2, wm::MF_STRING, ID_DROP_TABLE as usize, PCWSTR(s.as_ptr()));
            let s = wide(t("&Table"));
            let _ = wm::AppendMenuW(bar, wm::MF_POPUP, m2.0 as usize, PCWSTR(s.as_ptr()));
            let m3 = wm::CreatePopupMenu().unwrap_or_default();
            let s = wide(&format!("{}{}", t("Database Diagram"), "\tCtrl+G"));
            let _ = wm::AppendMenuW(m3, wm::MF_STRING, ID_DATABASE_DIAGRAM as usize, PCWSTR(s.as_ptr()));
            let _ = wm::AppendMenuW(m3, wm::MF_SEPARATOR, 0, None);
            let s = wide(&format!("{}{}", t("Refresh"), "\tF5"));
            let _ = wm::AppendMenuW(m3, wm::MF_STRING, ID_REFRESH as usize, PCWSTR(s.as_ptr()));
            let s = wide(t("&View"));
            let _ = wm::AppendMenuW(bar, wm::MF_POPUP, m3.0 as usize, PCWSTR(s.as_ptr()));
            let m4 = wm::CreatePopupMenu().unwrap_or_default();
            let s = wide(t("Options..."));
            let _ = wm::AppendMenuW(m4, wm::MF_STRING, ID_OPTIONS as usize, PCWSTR(s.as_ptr()));
            let s = wide(t("T&ools"));
            let _ = wm::AppendMenuW(bar, wm::MF_POPUP, m4.0 as usize, PCWSTR(s.as_ptr()));
            let m5 = wm::CreatePopupMenu().unwrap_or_default();
            let s = wide(&format!("{}{}", t("SQL Lessons"), "\tF1"));
            let _ = wm::AppendMenuW(m5, wm::MF_STRING, ID_SQL_LESSONS as usize, PCWSTR(s.as_ptr()));
            let _ = wm::AppendMenuW(m5, wm::MF_SEPARATOR, 0, None);
            let s = wide(t("About Phai Database Studio"));
            let _ = wm::AppendMenuW(m5, wm::MF_STRING, ID_ABOUT as usize, PCWSTR(s.as_ptr()));
            let s = wide(t("&Help"));
            let _ = wm::AppendMenuW(bar, wm::MF_POPUP, m5.0 as usize, PCWSTR(s.as_ptr()));
            bar
        }
    }

    fn toolbar_items() -> Vec<(i32, &'static str, u16)> {
        vec![
            (ID_ADD_CONNECTION, t("Connect"), phai_ui::icon::glyph::LINK),
            (ID_NEW_QUERY, t("SQL Query"), phai_ui::icon::glyph::CODE),
            (ID_NEW_TABLE, t("New Table"), phai_ui::icon::glyph::NEW),
            (ID_EDIT_ROWS, t("Edit Rows"), phai_ui::icon::glyph::RENAME),
            (ID_DATABASE_DIAGRAM, t("Diagram"), phai_ui::icon::glyph::TREE),
            (ID_REFRESH, t("Refresh"), phai_ui::icon::glyph::REFRESH),
        ]
    }

    fn build(hwnd: HWND) -> MainWindowUi {
        let font = win::font(hwnd, 0, false);
        let dpi = win::dpi(hwnd);
        #[allow(unused_mut)]
        let mut layout = Layout::new((1000, 620));
        let toolbar = win::toolbar(hwnd, ID_TOOLBAR, &Self::toolbar_items());
        win::toolbar_text_below(toolbar);
        layout.add(toolbar, Item { bounds: Rect::new(0, 0, 0, win::TOOLBAR_HEIGHT_TEXT), dock: Dock::Top, anchor: Anchor::default() });
        let status = controls::status_bar(hwnd, CONTROL_STATUS, font);
        win::set_css(status, "", "status");
        controls::status_parts(status, &[260]);
        controls::status_text(status, 0, t("Ready"));
        layout.add(status, Item { bounds: Rect::new(0, 0, 0, unscale(controls::status_height(status), dpi)), dock: Dock::Bottom, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let explorer_menu = hwnd;
        let db_table_menu = hwnd;
        let browse_menu = hwnd;
        let panes = phai_ui::split::split(hwnd, CONTROL_PANES, true, 280);
        win::set_css(panes, "", "panes");
        layout.add(panes, Item { bounds: Rect::new(0, 0, 1000, 560), dock: Dock::Fill, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let explorer_head = win::panel(hwnd, CONTROL_EXPLORER_HEAD, false);
        win::set_css(explorer_head, "", "explorer_head");
        let _ = win::set_own_style(explorer_head, "background: var(--pane-back, #fbeeee)");
        layout.add(explorer_head, Item { bounds: Rect::new(0, 0, 276, 32), dock: Dock::None, anchor: Anchor { left: true, top: true, right: true, bottom: false } });
        let explorer_title = win::label(hwnd, t("Explorer"), CONTROL_EXPLORER_TITLE, font);
        win::set_css(explorer_title, "pane-title", "explorer_title");
        layout.add(explorer_title, Item { bounds: Rect::new(10, 7, 256, 20), dock: Dock::None, anchor: Anchor { left: true, top: true, right: true, bottom: false } });
        let explorer_line = win::panel(hwnd, CONTROL_EXPLORER_LINE, false);
        win::set_css(explorer_line, "", "explorer_line");
        let _ = win::set_own_style(explorer_line, "background: var(--pane-line, #efc7cb)");
        layout.add(explorer_line, Item { bounds: Rect::new(0, 32, 276, 1), dock: Dock::None, anchor: Anchor { left: true, top: true, right: true, bottom: false } });
        let explorer = { let h = win::tree(hwnd, CONTROL_EXPLORER, font); win::tree_items(h, &[]); h };
        win::set_css(explorer, "", "explorer");
        phai_ui::props::icons(explorer, "DATABASE #d42a3c, MONITOR #d42a3c, DATABASE #d42a3c, TABLE #b4445a, SEARCH #8a5cb8, FIELD #8a7474, KEY #e08a00, FOLDER #c8963c, INDEX #3c78c8, TRIGGER #d4a017");
        layout.add(explorer, Item { bounds: Rect::new(0, 33, 276, 527), dock: Dock::None, anchor: Anchor { left: true, top: true, right: true, bottom: true } });
        let details_head = win::panel(hwnd, CONTROL_DETAILS_HEAD, false);
        win::set_css(details_head, "", "details_head");
        let _ = win::set_own_style(details_head, "background: var(--pane-back, #fbeeee)");
        layout.add(details_head, Item { bounds: Rect::new(284, 0, 716, 32), dock: Dock::None, anchor: Anchor { left: true, top: true, right: true, bottom: false } });
        let details_title = win::label(hwnd, t("Choose a table on the left"), CONTROL_DETAILS_TITLE, font);
        win::set_css(details_title, "pane-title", "details_title");
        layout.add(details_title, Item { bounds: Rect::new(294, 7, 400, 20), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let details_info = win::label(hwnd, t(""), CONTROL_DETAILS_INFO, font);
        win::set_css(details_info, "pane-info", "details_info");
        phai_ui::props::text_align(details_info, "right");
        layout.add(details_info, Item { bounds: Rect::new(700, 7, 290, 20), dock: Dock::None, anchor: Anchor { left: true, top: true, right: true, bottom: false } });
        let details_line = win::panel(hwnd, CONTROL_DETAILS_LINE, false);
        win::set_css(details_line, "", "details_line");
        let _ = win::set_own_style(details_line, "background: var(--pane-line, #efc7cb)");
        layout.add(details_line, Item { bounds: Rect::new(284, 32, 716, 1), dock: Dock::None, anchor: Anchor { left: true, top: true, right: true, bottom: false } });
        let detail_tabs = controls::tabs(hwnd, CONTROL_DETAIL_TABS, font, &[t("Browse"), t("Structure"), t("SQL"), t("Search"), t("Insert"), t("Export"), t("Import"), t("Operations")]);
        win::set_css(detail_tabs, "", "detail_tabs");
        layout.add(detail_tabs, Item { bounds: Rect::new(284, 36, 716, 30), dock: Dock::None, anchor: Anchor { left: true, top: true, right: true, bottom: false } });
        let filter = win::edit(hwnd, "", CONTROL_FILTER, font, false);
        win::set_css(filter, "", "filter");
        phai_ui::props::placeholder(filter, t("Filter rows on this page"));
        layout.add(filter, Item { bounds: Rect::new(284, 72, 716, 23), dock: Dock::None, anchor: Anchor { left: true, top: true, right: true, bottom: false } });
        let browse = phai_ui::grid::grid(hwnd, CONTROL_BROWSE, font, &[(t(""), 100)]);
        win::set_css(browse, "", "browse");
        phai_ui::props::read_only(browse, true);
        phai_ui::props::allow_add_rows(browse, false);
        phai_ui::props::allow_delete_rows(browse, false);
        phai_ui::props::alternate_row_color(browse, "var(--grid-alt, #fdf6f6)");
        phai_ui::props::header_back_color(browse, "var(--grid-header, #fbeeee)");
        phai_ui::props::page_size(browse, 25);
        layout.add(browse, Item { bounds: Rect::new(284, 102, 716, 458), dock: Dock::None, anchor: Anchor { left: true, top: true, right: true, bottom: true } });
        let s_add_column = win::button(hwnd, t("Add Column"), CONTROL_S_ADD_COLUMN, font, false);
        win::set_css(s_add_column, "", "s_add_column");
        win::show_on_page(s_add_column, false);
        layout.add(s_add_column, Item { bounds: Rect::new(284, 72, 110, 25), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let s_remove_column = win::button(hwnd, t("Remove Column"), CONTROL_S_REMOVE_COLUMN, font, false);
        win::set_css(s_remove_column, "", "s_remove_column");
        win::show_on_page(s_remove_column, false);
        layout.add(s_remove_column, Item { bounds: Rect::new(398, 72, 120, 25), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let s_up = win::button(hwnd, t("Move up"), CONTROL_S_UP, font, false);
        win::set_css(s_up, "", "s_up");
        win::show_on_page(s_up, false);
        layout.add(s_up, Item { bounds: Rect::new(522, 72, 80, 25), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let s_down = win::button(hwnd, t("Move down"), CONTROL_S_DOWN, font, false);
        win::set_css(s_down, "", "s_down");
        win::show_on_page(s_down, false);
        layout.add(s_down, Item { bounds: Rect::new(606, 72, 90, 25), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let s_execute = win::button(hwnd, t("Execute"), CONTROL_S_EXECUTE, font, false);
        win::set_css(s_execute, "primary", "s_execute");
        phai_ui::props::tooltip(s_execute, t("Runs the SQL shown above"));
        win::show_on_page(s_execute, false);
        layout.add(s_execute, Item { bounds: Rect::new(284, 533, 80, 25), dock: Dock::None, anchor: Anchor { left: true, top: false, right: false, bottom: true } });
        let s_cancel = win::button(hwnd, t("Cancel"), CONTROL_S_CANCEL, font, false);
        win::set_css(s_cancel, "", "s_cancel");
        phai_ui::props::tooltip(s_cancel, t("Throws the changes away: the table as the database has it"));
        win::show_on_page(s_cancel, false);
        layout.add(s_cancel, Item { bounds: Rect::new(368, 533, 72, 25), dock: Dock::None, anchor: Anchor { left: true, top: false, right: false, bottom: true } });
        let s_status = win::label(hwnd, t(""), CONTROL_S_STATUS, font);
        win::set_css(s_status, "muted", "s_status");
        win::show_on_page(s_status, false);
        layout.add(s_status, Item { bounds: Rect::new(450, 536, 550, 20), dock: Dock::None, anchor: Anchor { left: true, top: false, right: true, bottom: true } });
        let fields = phai_ui::grid::grid(hwnd, CONTROL_FIELDS, font, &[(t("Name"), 160), (t("Data type"), 130), (t("Allow nulls"), 90), (t("Primary key"), 90), (t("Auto number"), 100), (t("Default"), 140)]);
        win::set_css(fields, "", "fields");
        phai_ui::props::allow_add_rows(fields, false);
        phai_ui::props::allow_delete_rows(fields, false);
        phai_ui::props::alternate_row_color(fields, "var(--grid-alt, #fdf6f6)");
        phai_ui::props::header_back_color(fields, "var(--grid-header, #fbeeee)");
        phai_ui::props::allow_filter(fields, false);
        phai_ui::props::header_menu(fields, false);
        phai_ui::grid::set_column(fields, 0, phai_ui::grid::Column { allow_sort: false, ..phai_ui::grid::Column::new() });
        phai_ui::grid::set_column(fields, 1, phai_ui::grid::Column { editor: phai_ui::grid::Editor::Combo(vec![]), allow_sort: false, ..phai_ui::grid::Column::new() });
        phai_ui::grid::set_column(fields, 2, phai_ui::grid::Column { align: phai_ui::grid::Align::Center, editor: phai_ui::grid::Editor::Check, allow_sort: false, ..phai_ui::grid::Column::new() });
        phai_ui::grid::set_column(fields, 3, phai_ui::grid::Column { align: phai_ui::grid::Align::Center, editor: phai_ui::grid::Editor::Check, allow_sort: false, ..phai_ui::grid::Column::new() });
        phai_ui::grid::set_column(fields, 4, phai_ui::grid::Column { align: phai_ui::grid::Align::Center, editor: phai_ui::grid::Editor::Check, allow_sort: false, ..phai_ui::grid::Column::new() });
        phai_ui::grid::set_column(fields, 5, phai_ui::grid::Column { allow_sort: false, ..phai_ui::grid::Column::new() });
        win::show_on_page(fields, false);
        layout.add(fields, Item { bounds: Rect::new(284, 102, 716, 101), dock: Dock::None, anchor: Anchor { left: true, top: true, right: true, bottom: true } });
        let indexes_label = win::label(hwnd, t("Indexes"), CONTROL_INDEXES_LABEL, font);
        win::set_css(indexes_label, "", "indexes_label");
        let _ = win::set_own_style(indexes_label, "font-weight: bold");
        win::show_on_page(indexes_label, false);
        layout.add(indexes_label, Item { bounds: Rect::new(284, 217, 300, 20), dock: Dock::None, anchor: Anchor { left: true, top: false, right: false, bottom: true } });
        let s_add_index = win::button(hwnd, t("Add"), CONTROL_S_ADD_INDEX, font, false);
        win::set_css(s_add_index, "", "s_add_index");
        win::show_on_page(s_add_index, false);
        layout.add(s_add_index, Item { bounds: Rect::new(834, 214, 80, 25), dock: Dock::None, anchor: Anchor { left: false, top: false, right: true, bottom: true } });
        let s_remove_index = win::button(hwnd, t("Remove"), CONTROL_S_REMOVE_INDEX, font, false);
        win::set_css(s_remove_index, "", "s_remove_index");
        win::show_on_page(s_remove_index, false);
        layout.add(s_remove_index, Item { bounds: Rect::new(920, 214, 80, 25), dock: Dock::None, anchor: Anchor { left: false, top: false, right: true, bottom: true } });
        let indexes = phai_ui::grid::grid(hwnd, CONTROL_INDEXES, font, &[(t("Name"), 200), (t("Columns"), 380), (t("Unique"), 80)]);
        win::set_css(indexes, "", "indexes");
        phai_ui::props::allow_add_rows(indexes, false);
        phai_ui::props::allow_delete_rows(indexes, false);
        phai_ui::props::alternate_row_color(indexes, "var(--grid-alt, #fdf6f6)");
        phai_ui::props::header_back_color(indexes, "var(--grid-header, #fbeeee)");
        phai_ui::props::allow_filter(indexes, false);
        phai_ui::props::header_menu(indexes, false);
        phai_ui::grid::set_column(indexes, 0, phai_ui::grid::Column { allow_sort: false, ..phai_ui::grid::Column::new() });
        phai_ui::grid::set_column(indexes, 1, phai_ui::grid::Column { allow_sort: false, ..phai_ui::grid::Column::new() });
        phai_ui::grid::set_column(indexes, 2, phai_ui::grid::Column { align: phai_ui::grid::Align::Center, editor: phai_ui::grid::Editor::Check, allow_sort: false, ..phai_ui::grid::Column::new() });
        win::show_on_page(indexes, false);
        layout.add(indexes, Item { bounds: Rect::new(284, 245, 716, 74), dock: Dock::None, anchor: Anchor { left: true, top: false, right: true, bottom: true } });
        let fkeys_label = win::label(hwnd, t("Foreign keys"), CONTROL_FKEYS_LABEL, font);
        win::set_css(fkeys_label, "", "fkeys_label");
        let _ = win::set_own_style(fkeys_label, "font-weight: bold");
        win::show_on_page(fkeys_label, false);
        layout.add(fkeys_label, Item { bounds: Rect::new(284, 325, 300, 20), dock: Dock::None, anchor: Anchor { left: true, top: false, right: false, bottom: true } });
        let s_add_fkey = win::button(hwnd, t("Add"), CONTROL_S_ADD_FKEY, font, false);
        win::set_css(s_add_fkey, "", "s_add_fkey");
        win::show_on_page(s_add_fkey, false);
        layout.add(s_add_fkey, Item { bounds: Rect::new(834, 322, 80, 25), dock: Dock::None, anchor: Anchor { left: false, top: false, right: true, bottom: true } });
        let s_remove_fkey = win::button(hwnd, t("Remove"), CONTROL_S_REMOVE_FKEY, font, false);
        win::set_css(s_remove_fkey, "", "s_remove_fkey");
        win::show_on_page(s_remove_fkey, false);
        layout.add(s_remove_fkey, Item { bounds: Rect::new(920, 322, 80, 25), dock: Dock::None, anchor: Anchor { left: false, top: false, right: true, bottom: true } });
        let fkeys = phai_ui::grid::grid(hwnd, CONTROL_FKEYS, font, &[(t("Name"), 130), (t("Columns"), 120), (t("References table"), 140), (t("Referenced columns"), 130), (t("On delete"), 95), (t("On update"), 95)]);
        win::set_css(fkeys, "", "fkeys");
        phai_ui::props::allow_add_rows(fkeys, false);
        phai_ui::props::allow_delete_rows(fkeys, false);
        phai_ui::props::alternate_row_color(fkeys, "var(--grid-alt, #fdf6f6)");
        phai_ui::props::header_back_color(fkeys, "var(--grid-header, #fbeeee)");
        phai_ui::props::allow_filter(fkeys, false);
        phai_ui::props::header_menu(fkeys, false);
        phai_ui::grid::set_column(fkeys, 0, phai_ui::grid::Column { allow_sort: false, ..phai_ui::grid::Column::new() });
        phai_ui::grid::set_column(fkeys, 1, phai_ui::grid::Column { allow_sort: false, ..phai_ui::grid::Column::new() });
        phai_ui::grid::set_column(fkeys, 2, phai_ui::grid::Column { editor: phai_ui::grid::Editor::Combo(vec![]), allow_sort: false, ..phai_ui::grid::Column::new() });
        phai_ui::grid::set_column(fkeys, 3, phai_ui::grid::Column { allow_sort: false, ..phai_ui::grid::Column::new() });
        phai_ui::grid::set_column(fkeys, 4, phai_ui::grid::Column { editor: phai_ui::grid::Editor::Combo(vec!["NO ACTION".to_string(), "RESTRICT".to_string(), "CASCADE".to_string(), "SET NULL".to_string(), "SET DEFAULT".to_string()]), allow_sort: false, ..phai_ui::grid::Column::new() });
        phai_ui::grid::set_column(fkeys, 5, phai_ui::grid::Column { editor: phai_ui::grid::Editor::Combo(vec!["NO ACTION".to_string(), "RESTRICT".to_string(), "CASCADE".to_string(), "SET NULL".to_string(), "SET DEFAULT".to_string()]), allow_sort: false, ..phai_ui::grid::Column::new() });
        win::show_on_page(fkeys, false);
        layout.add(fkeys, Item { bounds: Rect::new(284, 353, 716, 74), dock: Dock::None, anchor: Anchor { left: true, top: false, right: true, bottom: true } });
        let s_sql_label = win::label(hwnd, t("The SQL it runs"), CONTROL_S_SQL_LABEL, font);
        win::set_css(s_sql_label, "", "s_sql_label");
        let _ = win::set_own_style(s_sql_label, "font-weight: bold");
        win::show_on_page(s_sql_label, false);
        layout.add(s_sql_label, Item { bounds: Rect::new(284, 433, 300, 20), dock: Dock::None, anchor: Anchor { left: true, top: false, right: false, bottom: true } });
        let s_sql = win::textarea_with(hwnd, "", CONTROL_S_SQL, font, true, "vertical");
        win::set_css(s_sql, "", "s_sql");
        let _ = win::set_own_style(s_sql, "font-family: Consolas");
        phai_ui::props::read_only(s_sql, true);
        win::show_on_page(s_sql, false);
        layout.add(s_sql, Item { bounds: Rect::new(284, 457, 716, 70), dock: Dock::None, anchor: Anchor { left: true, top: false, right: true, bottom: true } });
        let sql_title = win::label(hwnd, t("Run SQL query/queries on the table:"), CONTROL_SQL_TITLE, font);
        win::set_css(sql_title, "", "sql_title");
        let _ = win::set_own_style(sql_title, "font-weight: bold");
        win::show_on_page(sql_title, false);
        layout.add(sql_title, Item { bounds: Rect::new(284, 74, 540, 20), dock: Dock::None, anchor: Anchor { left: true, top: true, right: true, bottom: false } });
        let sql = { let e = phai_editor::view::create(hwnd, CONTROL_SQL, "", ""); phai_editor::view::set_language(e, phai_editor::syntax::Language::named("sql")); phai_editor::view::set_framed(e, true); e };
        win::set_css(sql, "", "sql");
        let _ = win::set_own_style(sql, "font-family: Consolas");
        win::show_on_page(sql, false);
        layout.add(sql, Item { bounds: Rect::new(284, 98, 540, 150), dock: Dock::None, anchor: Anchor { left: true, top: true, right: true, bottom: false } });
        let sql_fields_label = win::label(hwnd, t("Fields"), CONTROL_SQL_FIELDS_LABEL, font);
        win::set_css(sql_fields_label, "muted", "sql_fields_label");
        win::show_on_page(sql_fields_label, false);
        layout.add(sql_fields_label, Item { bounds: Rect::new(832, 78, 168, 18), dock: Dock::None, anchor: Anchor { left: false, top: true, right: true, bottom: false } });
        let sql_fields = phai_ui::extra::list_box(hwnd, CONTROL_SQL_FIELDS, font, &[], true, false);
        win::set_css(sql_fields, "", "sql_fields");
        phai_ui::props::tooltip(sql_fields, t("Double-click, or choose and <<: the field's name in at the caret"));
        win::show_on_page(sql_fields, false);
        layout.add(sql_fields, Item { bounds: Rect::new(832, 98, 168, 150), dock: Dock::None, anchor: Anchor { left: false, top: true, right: true, bottom: false } });
        let sql_put_fields = win::button(hwnd, t("<<"), CONTROL_SQL_PUT_FIELDS, font, false);
        win::set_css(sql_put_fields, "", "sql_put_fields");
        phai_ui::props::tooltip(sql_put_fields, t("The chosen fields in at the caret"));
        win::show_on_page(sql_put_fields, false);
        layout.add(sql_put_fields, Item { bounds: Rect::new(832, 254, 44, 25), dock: Dock::None, anchor: Anchor { left: false, top: true, right: true, bottom: false } });
        let sql_select_all = win::button(hwnd, t("SELECT *"), CONTROL_SQL_SELECT_ALL, font, false);
        win::set_css(sql_select_all, "", "sql_select_all");
        win::show_on_page(sql_select_all, false);
        layout.add(sql_select_all, Item { bounds: Rect::new(284, 254, 76, 25), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let sql_select = win::button(hwnd, t("SELECT"), CONTROL_SQL_SELECT, font, false);
        win::set_css(sql_select, "", "sql_select");
        win::show_on_page(sql_select, false);
        layout.add(sql_select, Item { bounds: Rect::new(362, 254, 68, 25), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let sql_insert = win::button(hwnd, t("INSERT"), CONTROL_SQL_INSERT, font, false);
        win::set_css(sql_insert, "", "sql_insert");
        win::show_on_page(sql_insert, false);
        layout.add(sql_insert, Item { bounds: Rect::new(432, 254, 68, 25), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let sql_update = win::button(hwnd, t("UPDATE"), CONTROL_SQL_UPDATE, font, false);
        win::set_css(sql_update, "", "sql_update");
        win::show_on_page(sql_update, false);
        layout.add(sql_update, Item { bounds: Rect::new(502, 254, 72, 25), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let sql_delete = win::button(hwnd, t("DELETE"), CONTROL_SQL_DELETE, font, false);
        win::set_css(sql_delete, "", "sql_delete");
        win::show_on_page(sql_delete, false);
        layout.add(sql_delete, Item { bounds: Rect::new(576, 254, 68, 25), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let sql_clear = win::button(hwnd, t("Clear"), CONTROL_SQL_CLEAR, font, false);
        win::set_css(sql_clear, "", "sql_clear");
        win::show_on_page(sql_clear, false);
        layout.add(sql_clear, Item { bounds: Rect::new(656, 254, 64, 25), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let sql_format = win::button(hwnd, t("Format"), CONTROL_SQL_FORMAT, font, false);
        win::set_css(sql_format, "", "sql_format");
        win::show_on_page(sql_format, false);
        layout.add(sql_format, Item { bounds: Rect::new(722, 254, 68, 25), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let run_sql = win::button(hwnd, t("Go"), CONTROL_RUN_SQL, font, false);
        win::set_css(run_sql, "primary", "run_sql");
        win::show_on_page(run_sql, false);
        layout.add(run_sql, Item { bounds: Rect::new(284, 290, 75, 25), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let sql_plan = win::button(hwnd, t("Plan"), CONTROL_SQL_PLAN, font, false);
        win::set_css(sql_plan, "", "sql_plan");
        phai_ui::props::tooltip(sql_plan, t("The plan the database chooses for the query, without running it (Ctrl+L)"));
        win::show_on_page(sql_plan, false);
        layout.add(sql_plan, Item { bounds: Rect::new(364, 290, 70, 25), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let sql_history = win::button(hwnd, t("History..."), CONTROL_SQL_HISTORY, font, false);
        win::set_css(sql_history, "", "sql_history");
        phai_ui::props::tooltip(sql_history, t("The queries run before: find one, use it again"));
        win::show_on_page(sql_history, false);
        layout.add(sql_history, Item { bounds: Rect::new(440, 290, 86, 25), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let sql_result = win::label(hwnd, t(""), CONTROL_SQL_RESULT, font);
        win::set_css(sql_result, "muted", "sql_result");
        win::show_on_page(sql_result, false);
        layout.add(sql_result, Item { bounds: Rect::new(534, 293, 176, 20), dock: Dock::None, anchor: Anchor { left: true, top: true, right: true, bottom: false } });
        let sql_sets = win::combo_with(hwnd, CONTROL_SQL_SETS, font, &[], false);
        win::set_css(sql_sets, "", "sql_sets");
        win::show_on_page(sql_sets, false);
        layout.add(sql_sets, Item { bounds: Rect::new(720, 290, 152, 25), dock: Dock::None, anchor: Anchor { left: false, top: true, right: true, bottom: false } });
        let sql_as_text = win::checkbox(hwnd, t("As text"), CONTROL_SQL_AS_TEXT, font, false);
        win::set_css(sql_as_text, "", "sql_as_text");
        win::show_on_page(sql_as_text, false);
        layout.add(sql_as_text, Item { bounds: Rect::new(880, 292, 120, 22), dock: Dock::None, anchor: Anchor { left: false, top: true, right: true, bottom: false } });
        let sql_results = phai_ui::grid::grid(hwnd, CONTROL_SQL_RESULTS, font, &[(t("Result"), 200)]);
        win::set_css(sql_results, "", "sql_results");
        phai_ui::props::read_only(sql_results, true);
        phai_ui::props::allow_add_rows(sql_results, false);
        phai_ui::props::allow_delete_rows(sql_results, false);
        phai_ui::props::alternate_row_color(sql_results, "var(--grid-alt, #fdf6f6)");
        phai_ui::props::header_back_color(sql_results, "var(--grid-header, #fbeeee)");
        win::show_on_page(sql_results, false);
        layout.add(sql_results, Item { bounds: Rect::new(284, 322, 716, 148), dock: Dock::None, anchor: Anchor { left: true, top: true, right: true, bottom: true } });
        let sql_text = win::textarea_with(hwnd, "", CONTROL_SQL_TEXT, font, false, "both");
        win::set_css(sql_text, "", "sql_text");
        let _ = win::set_own_style(sql_text, "font-family: Consolas");
        phai_ui::props::read_only(sql_text, true);
        win::set_held(sql_text, true);
        win::show_on_page(sql_text, false);
        layout.add(sql_text, Item { bounds: Rect::new(284, 322, 716, 148), dock: Dock::None, anchor: Anchor { left: true, top: true, right: true, bottom: true } });
        let sql_messages_label = win::label(hwnd, t("Messages"), CONTROL_SQL_MESSAGES_LABEL, font);
        win::set_css(sql_messages_label, "", "sql_messages_label");
        let _ = win::set_own_style(sql_messages_label, "font-weight: bold");
        win::show_on_page(sql_messages_label, false);
        layout.add(sql_messages_label, Item { bounds: Rect::new(284, 474, 200, 20), dock: Dock::None, anchor: Anchor { left: true, top: false, right: false, bottom: true } });
        let sql_messages = win::textarea_with(hwnd, "", CONTROL_SQL_MESSAGES, font, true, "vertical");
        win::set_css(sql_messages, "", "sql_messages");
        let _ = win::set_own_style(sql_messages, "font-family: Consolas");
        phai_ui::props::read_only(sql_messages, true);
        win::show_on_page(sql_messages, false);
        layout.add(sql_messages, Item { bounds: Rect::new(284, 496, 716, 64), dock: Dock::None, anchor: Anchor { left: true, top: false, right: true, bottom: true } });
        let search_intro = win::label(hwnd, t("Type a value beside a column, then Search: text finds rows containing it, a number rows equal to it. Operator offers > < BETWEEN IS NULL."), CONTROL_SEARCH_INTRO, font);
        win::set_css(search_intro, "muted", "search_intro");
        win::show_on_page(search_intro, false);
        layout.add(search_intro, Item { bounds: Rect::new(284, 74, 716, 20), dock: Dock::None, anchor: Anchor { left: true, top: true, right: true, bottom: false } });
        let search_form = phai_ui::grid::grid(hwnd, CONTROL_SEARCH_FORM, font, &[(t("Column"), 180), (t("Type"), 120), (t("Operator"), 130), (t("Value"), 260)]);
        win::set_css(search_form, "", "search_form");
        phai_ui::props::allow_add_rows(search_form, false);
        phai_ui::props::allow_delete_rows(search_form, false);
        phai_ui::props::editor_show_mode(search_form, "click");
        phai_ui::props::alternate_row_color(search_form, "var(--grid-alt, #fdf6f6)");
        phai_ui::props::header_back_color(search_form, "var(--grid-header, #fbeeee)");
        phai_ui::props::allow_filter(search_form, false);
        win::show_on_page(search_form, false);
        layout.add(search_form, Item { bounds: Rect::new(284, 98, 716, 180), dock: Dock::None, anchor: Anchor { left: true, top: true, right: true, bottom: false } });
        let run_search = win::button(hwnd, t("Search"), CONTROL_RUN_SEARCH, font, false);
        win::set_css(run_search, "primary", "run_search");
        win::show_on_page(run_search, false);
        layout.add(run_search, Item { bounds: Rect::new(284, 284, 75, 25), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let clear_search = win::button(hwnd, t("Clear"), CONTROL_CLEAR_SEARCH, font, false);
        win::set_css(clear_search, "", "clear_search");
        win::show_on_page(clear_search, false);
        layout.add(clear_search, Item { bounds: Rect::new(364, 284, 75, 25), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let search_result = win::label(hwnd, t(""), CONTROL_SEARCH_RESULT, font);
        win::set_css(search_result, "muted", "search_result");
        win::show_on_page(search_result, false);
        layout.add(search_result, Item { bounds: Rect::new(448, 287, 552, 20), dock: Dock::None, anchor: Anchor { left: true, top: true, right: true, bottom: false } });
        let search_results = phai_ui::grid::grid(hwnd, CONTROL_SEARCH_RESULTS, font, &[(t(""), 100)]);
        win::set_css(search_results, "", "search_results");
        phai_ui::props::read_only(search_results, true);
        phai_ui::props::allow_add_rows(search_results, false);
        phai_ui::props::allow_delete_rows(search_results, false);
        phai_ui::props::alternate_row_color(search_results, "var(--grid-alt, #fdf6f6)");
        phai_ui::props::header_back_color(search_results, "var(--grid-header, #fbeeee)");
        win::show_on_page(search_results, false);
        layout.add(search_results, Item { bounds: Rect::new(284, 316, 716, 244), dock: Dock::None, anchor: Anchor { left: true, top: true, right: true, bottom: true } });
        let insert_form = phai_ui::grid::grid(hwnd, CONTROL_INSERT_FORM, font, &[(t("Column"), 180), (t("Type"), 120), (t("Null"), 60), (t("Value"), 330)]);
        win::set_css(insert_form, "", "insert_form");
        phai_ui::props::allow_add_rows(insert_form, false);
        phai_ui::props::allow_delete_rows(insert_form, false);
        phai_ui::props::editor_show_mode(insert_form, "click");
        phai_ui::props::alternate_row_color(insert_form, "var(--grid-alt, #fdf6f6)");
        phai_ui::props::header_back_color(insert_form, "var(--grid-header, #fbeeee)");
        phai_ui::props::allow_filter(insert_form, false);
        win::show_on_page(insert_form, false);
        layout.add(insert_form, Item { bounds: Rect::new(284, 72, 716, 300), dock: Dock::None, anchor: Anchor { left: true, top: true, right: true, bottom: false } });
        let insert_row = win::button(hwnd, t("Go"), CONTROL_INSERT_ROW, font, false);
        win::set_css(insert_row, "primary", "insert_row");
        win::show_on_page(insert_row, false);
        layout.add(insert_row, Item { bounds: Rect::new(284, 378, 75, 25), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let insert_again = win::checkbox(hwnd, t("Then insert another row"), CONTROL_INSERT_AGAIN, font, false);
        win::set_css(insert_again, "", "insert_again");
        win::show_on_page(insert_again, false);
        layout.add(insert_again, Item { bounds: Rect::new(368, 380, 220, 23), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let insert_result = win::label(hwnd, t(""), CONTROL_INSERT_RESULT, font);
        win::set_css(insert_result, "muted", "insert_result");
        win::show_on_page(insert_result, false);
        layout.add(insert_result, Item { bounds: Rect::new(594, 381, 406, 20), dock: Dock::None, anchor: Anchor { left: true, top: true, right: true, bottom: false } });
        let export_intro = win::label(hwnd, t("Export the table - or, with a database chosen, the whole database."), CONTROL_EXPORT_INTRO, font);
        win::set_css(export_intro, "", "export_intro");
        win::show_on_page(export_intro, false);
        layout.add(export_intro, Item { bounds: Rect::new(284, 76, 716, 20), dock: Dock::None, anchor: Anchor { left: true, top: true, right: true, bottom: false } });
        let export_as_sql = win::radio(hwnd, t("SQL (makes it again: CREATE and INSERT)"), CONTROL_EXPORT_AS_SQL, font, 1, true);
        win::set_css(export_as_sql, "", "export_as_sql");
        win::show_on_page(export_as_sql, false);
        layout.add(export_as_sql, Item { bounds: Rect::new(284, 108, 300, 23), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let export_as_csv = win::radio(hwnd, t("CSV (the rows, for Excel)"), CONTROL_EXPORT_AS_CSV, font, 1, false);
        win::set_css(export_as_csv, "", "export_as_csv");
        win::show_on_page(export_as_csv, false);
        layout.add(export_as_csv, Item { bounds: Rect::new(284, 134, 300, 23), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let export_go = win::button(hwnd, t("Export"), CONTROL_EXPORT_GO, font, false);
        win::set_css(export_go, "primary", "export_go");
        win::show_on_page(export_go, false);
        layout.add(export_go, Item { bounds: Rect::new(284, 172, 75, 25), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let export_result = win::label(hwnd, t(""), CONTROL_EXPORT_RESULT, font);
        win::set_css(export_result, "muted", "export_result");
        win::show_on_page(export_result, false);
        layout.add(export_result, Item { bounds: Rect::new(368, 175, 632, 20), dock: Dock::None, anchor: Anchor { left: true, top: true, right: true, bottom: false } });
        let import_intro = win::label(hwnd, t("A CSV whose first line names the columns goes into this table; a SQL file runs on the database."), CONTROL_IMPORT_INTRO, font);
        win::set_css(import_intro, "", "import_intro");
        win::show_on_page(import_intro, false);
        layout.add(import_intro, Item { bounds: Rect::new(284, 76, 716, 20), dock: Dock::None, anchor: Anchor { left: true, top: true, right: true, bottom: false } });
        let import_csv = win::button(hwnd, t("Import a CSV..."), CONTROL_IMPORT_CSV, font, false);
        win::set_css(import_csv, "", "import_csv");
        win::show_on_page(import_csv, false);
        layout.add(import_csv, Item { bounds: Rect::new(284, 108, 150, 25), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let import_sql = win::button(hwnd, t("Run a SQL File..."), CONTROL_IMPORT_SQL, font, false);
        win::set_css(import_sql, "", "import_sql");
        win::show_on_page(import_sql, false);
        layout.add(import_sql, Item { bounds: Rect::new(440, 108, 150, 25), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let import_result = win::label(hwnd, t(""), CONTROL_IMPORT_RESULT, font);
        win::set_css(import_result, "muted", "import_result");
        win::show_on_page(import_result, false);
        layout.add(import_result, Item { bounds: Rect::new(284, 144, 716, 20), dock: Dock::None, anchor: Anchor { left: true, top: true, right: true, bottom: false } });
        let rename_label = win::label(hwnd, t("Rename table to"), CONTROL_RENAME_LABEL, font);
        win::set_css(rename_label, "", "rename_label");
        win::show_on_page(rename_label, false);
        layout.add(rename_label, Item { bounds: Rect::new(284, 78, 160, 20), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let rename_to = win::edit(hwnd, "", CONTROL_RENAME_TO, font, false);
        win::set_css(rename_to, "", "rename_to");
        win::show_on_page(rename_to, false);
        layout.add(rename_to, Item { bounds: Rect::new(452, 76, 240, 23), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let rename_go = win::button(hwnd, t("Rename"), CONTROL_RENAME_GO, font, false);
        win::set_css(rename_go, "", "rename_go");
        win::show_on_page(rename_go, false);
        layout.add(rename_go, Item { bounds: Rect::new(698, 75, 75, 25), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let copy_label = win::label(hwnd, t("Copy table to"), CONTROL_COPY_LABEL, font);
        win::set_css(copy_label, "", "copy_label");
        win::show_on_page(copy_label, false);
        layout.add(copy_label, Item { bounds: Rect::new(284, 112, 160, 20), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let copy_to = win::edit(hwnd, "", CONTROL_COPY_TO, font, false);
        win::set_css(copy_to, "", "copy_to");
        win::show_on_page(copy_to, false);
        layout.add(copy_to, Item { bounds: Rect::new(452, 110, 240, 23), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let copy_rows = win::checkbox(hwnd, t("With its rows"), CONTROL_COPY_ROWS, font, true);
        win::set_css(copy_rows, "", "copy_rows");
        win::show_on_page(copy_rows, false);
        layout.add(copy_rows, Item { bounds: Rect::new(698, 110, 140, 23), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let copy_go = win::button(hwnd, t("Copy"), CONTROL_COPY_GO, font, false);
        win::set_css(copy_go, "", "copy_go");
        win::show_on_page(copy_go, false);
        layout.add(copy_go, Item { bounds: Rect::new(844, 109, 75, 25), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let maintenance_label = win::label(hwnd, t("Maintenance"), CONTROL_MAINTENANCE_LABEL, font);
        win::set_css(maintenance_label, "", "maintenance_label");
        let _ = win::set_own_style(maintenance_label, "font-weight: bold");
        win::show_on_page(maintenance_label, false);
        layout.add(maintenance_label, Item { bounds: Rect::new(284, 154, 300, 20), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let check_db = win::button(hwnd, t("Check"), CONTROL_CHECK_DB, font, false);
        win::set_css(check_db, "", "check_db");
        phai_ui::props::tooltip(check_db, t("PRAGMA integrity_check"));
        win::show_on_page(check_db, false);
        layout.add(check_db, Item { bounds: Rect::new(284, 178, 130, 25), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let vacuum_db = win::button(hwnd, t("Optimize"), CONTROL_VACUUM_DB, font, false);
        win::set_css(vacuum_db, "", "vacuum_db");
        phai_ui::props::tooltip(vacuum_db, t("VACUUM: the file written again, without its free pages"));
        win::show_on_page(vacuum_db, false);
        layout.add(vacuum_db, Item { bounds: Rect::new(420, 178, 130, 25), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let empty_table = win::button(hwnd, t("Empty the Table..."), CONTROL_EMPTY_TABLE, font, false);
        win::set_css(empty_table, "", "empty_table");
        win::show_on_page(empty_table, false);
        layout.add(empty_table, Item { bounds: Rect::new(556, 178, 130, 25), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let drop_table_button = win::button(hwnd, t("Delete the Table..."), CONTROL_DROP_TABLE_BUTTON, font, false);
        win::set_css(drop_table_button, "", "drop_table_button");
        win::show_on_page(drop_table_button, false);
        layout.add(drop_table_button, Item { bounds: Rect::new(692, 178, 130, 25), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let operations_result = win::label(hwnd, t(""), CONTROL_OPERATIONS_RESULT, font);
        win::set_css(operations_result, "muted", "operations_result");
        win::show_on_page(operations_result, false);
        layout.add(operations_result, Item { bounds: Rect::new(284, 214, 716, 20), dock: Dock::None, anchor: Anchor { left: true, top: true, right: true, bottom: false } });
        let db_tabs = controls::tabs(hwnd, CONTROL_DB_TABS, font, &[t("Structure"), t("SQL"), t("Export"), t("Import"), t("Users"), t("Encryption"), t("Operations")]);
        win::set_css(db_tabs, "", "db_tabs");
        win::set_held(db_tabs, true);
        layout.add(db_tabs, Item { bounds: Rect::new(284, 36, 716, 30), dock: Dock::None, anchor: Anchor { left: true, top: true, right: true, bottom: false } });
        let db_new_table = win::button(hwnd, t("New Table..."), CONTROL_DB_NEW_TABLE, font, false);
        win::set_css(db_new_table, "primary", "db_new_table");
        layout.add(db_new_table, Item { bounds: Rect::new(284, 72, 110, 25), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let db_tables_hint = win::label(hwnd, t("Double-click a table to open it; right-click for more."), CONTROL_DB_TABLES_HINT, font);
        win::set_css(db_tables_hint, "muted", "db_tables_hint");
        layout.add(db_tables_hint, Item { bounds: Rect::new(404, 75, 596, 20), dock: Dock::None, anchor: Anchor { left: true, top: true, right: true, bottom: false } });
        let db_tables = phai_ui::grid::grid(hwnd, CONTROL_DB_TABLES, font, &[(t("Table"), 220), (t("Kind"), 80), (t("Rows"), 100), (t("Fields"), 70), (t("Indexes"), 70)]);
        win::set_css(db_tables, "", "db_tables");
        phai_ui::props::read_only(db_tables, true);
        phai_ui::props::allow_add_rows(db_tables, false);
        phai_ui::props::allow_delete_rows(db_tables, false);
        phai_ui::props::alternate_row_color(db_tables, "var(--grid-alt, #fdf6f6)");
        phai_ui::props::header_back_color(db_tables, "var(--grid-header, #fbeeee)");
        layout.add(db_tables, Item { bounds: Rect::new(284, 102, 716, 458), dock: Dock::None, anchor: Anchor { left: true, top: true, right: true, bottom: true } });
        let db_sql = { let e = phai_editor::view::create(hwnd, CONTROL_DB_SQL, "", ""); phai_editor::view::set_language(e, phai_editor::syntax::Language::named("sql")); phai_editor::view::set_framed(e, true); e };
        win::set_css(db_sql, "", "db_sql");
        let _ = win::set_own_style(db_sql, "font-family: Consolas");
        win::show_on_page(db_sql, false);
        layout.add(db_sql, Item { bounds: Rect::new(284, 72, 716, 140), dock: Dock::None, anchor: Anchor { left: true, top: true, right: true, bottom: false } });
        let db_run_sql = win::button(hwnd, t("Go"), CONTROL_DB_RUN_SQL, font, false);
        win::set_css(db_run_sql, "primary", "db_run_sql");
        win::show_on_page(db_run_sql, false);
        layout.add(db_run_sql, Item { bounds: Rect::new(284, 218, 75, 25), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let db_sql_plan = win::button(hwnd, t("Plan"), CONTROL_DB_SQL_PLAN, font, false);
        win::set_css(db_sql_plan, "", "db_sql_plan");
        phai_ui::props::tooltip(db_sql_plan, t("The plan the database chooses for the query, without running it (Ctrl+L)"));
        win::show_on_page(db_sql_plan, false);
        layout.add(db_sql_plan, Item { bounds: Rect::new(364, 218, 70, 25), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let db_sql_history = win::button(hwnd, t("History..."), CONTROL_DB_SQL_HISTORY, font, false);
        win::set_css(db_sql_history, "", "db_sql_history");
        phai_ui::props::tooltip(db_sql_history, t("The queries run before: find one, use it again"));
        win::show_on_page(db_sql_history, false);
        layout.add(db_sql_history, Item { bounds: Rect::new(440, 218, 86, 25), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let db_sql_result = win::label(hwnd, t(""), CONTROL_DB_SQL_RESULT, font);
        win::set_css(db_sql_result, "muted", "db_sql_result");
        win::show_on_page(db_sql_result, false);
        layout.add(db_sql_result, Item { bounds: Rect::new(534, 221, 176, 20), dock: Dock::None, anchor: Anchor { left: true, top: true, right: true, bottom: false } });
        let db_sql_sets = win::combo_with(hwnd, CONTROL_DB_SQL_SETS, font, &[], false);
        win::set_css(db_sql_sets, "", "db_sql_sets");
        win::show_on_page(db_sql_sets, false);
        layout.add(db_sql_sets, Item { bounds: Rect::new(720, 218, 152, 25), dock: Dock::None, anchor: Anchor { left: false, top: true, right: true, bottom: false } });
        let db_sql_as_text = win::checkbox(hwnd, t("As text"), CONTROL_DB_SQL_AS_TEXT, font, false);
        win::set_css(db_sql_as_text, "", "db_sql_as_text");
        win::show_on_page(db_sql_as_text, false);
        layout.add(db_sql_as_text, Item { bounds: Rect::new(880, 220, 120, 22), dock: Dock::None, anchor: Anchor { left: false, top: true, right: true, bottom: false } });
        let db_sql_results = phai_ui::grid::grid(hwnd, CONTROL_DB_SQL_RESULTS, font, &[(t("Result"), 200)]);
        win::set_css(db_sql_results, "", "db_sql_results");
        phai_ui::props::read_only(db_sql_results, true);
        phai_ui::props::allow_add_rows(db_sql_results, false);
        phai_ui::props::allow_delete_rows(db_sql_results, false);
        phai_ui::props::alternate_row_color(db_sql_results, "var(--grid-alt, #fdf6f6)");
        phai_ui::props::header_back_color(db_sql_results, "var(--grid-header, #fbeeee)");
        win::show_on_page(db_sql_results, false);
        layout.add(db_sql_results, Item { bounds: Rect::new(284, 250, 716, 220), dock: Dock::None, anchor: Anchor { left: true, top: true, right: true, bottom: true } });
        let db_sql_text = win::textarea_with(hwnd, "", CONTROL_DB_SQL_TEXT, font, false, "both");
        win::set_css(db_sql_text, "", "db_sql_text");
        let _ = win::set_own_style(db_sql_text, "font-family: Consolas");
        phai_ui::props::read_only(db_sql_text, true);
        win::set_held(db_sql_text, true);
        win::show_on_page(db_sql_text, false);
        layout.add(db_sql_text, Item { bounds: Rect::new(284, 250, 716, 220), dock: Dock::None, anchor: Anchor { left: true, top: true, right: true, bottom: true } });
        let db_sql_messages_label = win::label(hwnd, t("Messages"), CONTROL_DB_SQL_MESSAGES_LABEL, font);
        win::set_css(db_sql_messages_label, "", "db_sql_messages_label");
        let _ = win::set_own_style(db_sql_messages_label, "font-weight: bold");
        win::show_on_page(db_sql_messages_label, false);
        layout.add(db_sql_messages_label, Item { bounds: Rect::new(284, 474, 200, 20), dock: Dock::None, anchor: Anchor { left: true, top: false, right: false, bottom: true } });
        let db_sql_messages = win::textarea_with(hwnd, "", CONTROL_DB_SQL_MESSAGES, font, true, "vertical");
        win::set_css(db_sql_messages, "", "db_sql_messages");
        let _ = win::set_own_style(db_sql_messages, "font-family: Consolas");
        phai_ui::props::read_only(db_sql_messages, true);
        win::show_on_page(db_sql_messages, false);
        layout.add(db_sql_messages, Item { bounds: Rect::new(284, 496, 716, 64), dock: Dock::None, anchor: Anchor { left: true, top: false, right: true, bottom: true } });
        let db_export_intro = win::label(hwnd, t("The whole database as a SQL script that makes it again: its tables, rows, indexes, views and triggers."), CONTROL_DB_EXPORT_INTRO, font);
        win::set_css(db_export_intro, "", "db_export_intro");
        win::show_on_page(db_export_intro, false);
        layout.add(db_export_intro, Item { bounds: Rect::new(284, 76, 716, 20), dock: Dock::None, anchor: Anchor { left: true, top: true, right: true, bottom: false } });
        let db_export = win::button(hwnd, t("Export as SQL..."), CONTROL_DB_EXPORT, font, false);
        win::set_css(db_export, "primary", "db_export");
        win::show_on_page(db_export, false);
        layout.add(db_export, Item { bounds: Rect::new(284, 108, 150, 25), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let db_export_result = win::label(hwnd, t(""), CONTROL_DB_EXPORT_RESULT, font);
        win::set_css(db_export_result, "muted", "db_export_result");
        win::show_on_page(db_export_result, false);
        layout.add(db_export_result, Item { bounds: Rect::new(284, 144, 716, 20), dock: Dock::None, anchor: Anchor { left: true, top: true, right: true, bottom: false } });
        let db_import_intro = win::label(hwnd, t("A SQL file run on the database - one Export as SQL wrote, or another."), CONTROL_DB_IMPORT_INTRO, font);
        win::set_css(db_import_intro, "", "db_import_intro");
        win::show_on_page(db_import_intro, false);
        layout.add(db_import_intro, Item { bounds: Rect::new(284, 76, 716, 20), dock: Dock::None, anchor: Anchor { left: true, top: true, right: true, bottom: false } });
        let db_import = win::button(hwnd, t("Run a SQL File..."), CONTROL_DB_IMPORT, font, false);
        win::set_css(db_import, "primary", "db_import");
        win::show_on_page(db_import, false);
        layout.add(db_import, Item { bounds: Rect::new(284, 108, 150, 25), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let db_import_result = win::label(hwnd, t(""), CONTROL_DB_IMPORT_RESULT, font);
        win::set_css(db_import_result, "muted", "db_import_result");
        win::show_on_page(db_import_result, false);
        layout.add(db_import_result, Item { bounds: Rect::new(284, 144, 716, 20), dock: Dock::None, anchor: Anchor { left: true, top: true, right: true, bottom: false } });
        let users_note = win::label(hwnd, t(""), CONTROL_USERS_NOTE, font);
        win::set_css(users_note, "muted", "users_note");
        win::show_on_page(users_note, false);
        layout.add(users_note, Item { bounds: Rect::new(284, 76, 716, 20), dock: Dock::None, anchor: Anchor { left: true, top: true, right: true, bottom: false } });
        let add_user = win::button(hwnd, t("Add User..."), CONTROL_ADD_USER, font, false);
        win::set_css(add_user, "", "add_user");
        win::show_on_page(add_user, false);
        layout.add(add_user, Item { bounds: Rect::new(284, 102, 120, 25), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let edit_user = win::button(hwnd, t("Edit..."), CONTROL_EDIT_USER, font, false);
        win::set_css(edit_user, "", "edit_user");
        win::show_on_page(edit_user, false);
        layout.add(edit_user, Item { bounds: Rect::new(410, 102, 120, 25), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let drop_user = win::button(hwnd, t("Remove..."), CONTROL_DROP_USER, font, false);
        win::set_css(drop_user, "", "drop_user");
        win::show_on_page(drop_user, false);
        layout.add(drop_user, Item { bounds: Rect::new(536, 102, 120, 25), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let users = phai_ui::grid::grid(hwnd, CONTROL_USERS, font, &[(t("User"), 180), (t("Connects from"), 200), (t("Rights"), 320)]);
        win::set_css(users, "", "users");
        phai_ui::props::read_only(users, true);
        phai_ui::props::allow_add_rows(users, false);
        phai_ui::props::allow_delete_rows(users, false);
        phai_ui::props::alternate_row_color(users, "var(--grid-alt, #fdf6f6)");
        phai_ui::props::header_back_color(users, "var(--grid-header, #fbeeee)");
        win::show_on_page(users, false);
        layout.add(users, Item { bounds: Rect::new(284, 134, 716, 426), dock: Dock::None, anchor: Anchor { left: true, top: true, right: true, bottom: true } });
        let enc_state = win::label(hwnd, t(""), CONTROL_ENC_STATE, font);
        win::set_css(enc_state, "", "enc_state");
        let _ = win::set_own_style(enc_state, "font-weight: bold");
        win::show_on_page(enc_state, false);
        layout.add(enc_state, Item { bounds: Rect::new(284, 78, 716, 22), dock: Dock::None, anchor: Anchor { left: true, top: true, right: true, bottom: false } });
        let enc_note = win::label(hwnd, t("AES-256 as SQLCipher 4 encrypts: the file opens in SQLCipher with the same key. Without the key, nobody reads it - keep it safe."), CONTROL_ENC_NOTE, font);
        win::set_css(enc_note, "muted", "enc_note");
        win::show_on_page(enc_note, false);
        layout.add(enc_note, Item { bounds: Rect::new(284, 104, 716, 20), dock: Dock::None, anchor: Anchor { left: true, top: true, right: true, bottom: false } });
        let enc_key_label = win::label(hwnd, t("New key"), CONTROL_ENC_KEY_LABEL, font);
        win::set_css(enc_key_label, "", "enc_key_label");
        win::show_on_page(enc_key_label, false);
        layout.add(enc_key_label, Item { bounds: Rect::new(284, 142, 130, 20), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let enc_key = win::edit(hwnd, "", CONTROL_ENC_KEY, font, true);
        win::set_css(enc_key, "", "enc_key");
        win::show_on_page(enc_key, false);
        layout.add(enc_key, Item { bounds: Rect::new(420, 140, 300, 23), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let enc_again_label = win::label(hwnd, t("New key again"), CONTROL_ENC_AGAIN_LABEL, font);
        win::set_css(enc_again_label, "", "enc_again_label");
        win::show_on_page(enc_again_label, false);
        layout.add(enc_again_label, Item { bounds: Rect::new(284, 172, 130, 20), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let enc_again = win::edit(hwnd, "", CONTROL_ENC_AGAIN, font, true);
        win::set_css(enc_again, "", "enc_again");
        win::show_on_page(enc_again, false);
        layout.add(enc_again, Item { bounds: Rect::new(420, 170, 300, 23), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let enc_go = win::button(hwnd, t("Encrypt"), CONTROL_ENC_GO, font, false);
        win::set_css(enc_go, "primary", "enc_go");
        win::show_on_page(enc_go, false);
        layout.add(enc_go, Item { bounds: Rect::new(420, 202, 140, 25), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let enc_remove = win::button(hwnd, t("Remove Encryption..."), CONTROL_ENC_REMOVE, font, false);
        win::set_css(enc_remove, "", "enc_remove");
        win::show_on_page(enc_remove, false);
        layout.add(enc_remove, Item { bounds: Rect::new(566, 202, 154, 25), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let enc_slots = win::button(hwnd, t("Key Slots..."), CONTROL_ENC_SLOTS, font, false);
        win::set_css(enc_slots, "", "enc_slots");
        phai_ui::props::tooltip(enc_slots, t("A key for each person, a recovery key"));
        win::show_on_page(enc_slots, false);
        layout.add(enc_slots, Item { bounds: Rect::new(420, 236, 140, 25), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let enc_result = win::label(hwnd, t(""), CONTROL_ENC_RESULT, font);
        win::set_css(enc_result, "muted", "enc_result");
        win::show_on_page(enc_result, false);
        layout.add(enc_result, Item { bounds: Rect::new(284, 272, 716, 20), dock: Dock::None, anchor: Anchor { left: true, top: true, right: true, bottom: false } });
        let db_check = win::button(hwnd, t("Check"), CONTROL_DB_CHECK, font, false);
        win::set_css(db_check, "", "db_check");
        phai_ui::props::tooltip(db_check, t("PRAGMA integrity_check"));
        win::show_on_page(db_check, false);
        layout.add(db_check, Item { bounds: Rect::new(284, 76, 130, 25), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let db_vacuum = win::button(hwnd, t("Optimize"), CONTROL_DB_VACUUM, font, false);
        win::set_css(db_vacuum, "", "db_vacuum");
        phai_ui::props::tooltip(db_vacuum, t("VACUUM: the file written again, without its free pages"));
        win::show_on_page(db_vacuum, false);
        layout.add(db_vacuum, Item { bounds: Rect::new(420, 76, 130, 25), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let db_keys = win::button(hwnd, t("Key Slots..."), CONTROL_DB_KEYS, font, false);
        win::set_css(db_keys, "", "db_keys");
        win::show_on_page(db_keys, false);
        layout.add(db_keys, Item { bounds: Rect::new(556, 76, 130, 25), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let db_operations_result = win::label(hwnd, t(""), CONTROL_DB_OPERATIONS_RESULT, font);
        win::set_css(db_operations_result, "muted", "db_operations_result");
        win::show_on_page(db_operations_result, false);
        layout.add(db_operations_result, Item { bounds: Rect::new(284, 112, 716, 20), dock: Dock::None, anchor: Anchor { left: true, top: true, right: true, bottom: false } });
        let field_tabs = controls::tabs(hwnd, CONTROL_FIELD_TABS, font, &[t("Change"), t("Values")]);
        win::set_css(field_tabs, "", "field_tabs");
        win::set_held(field_tabs, true);
        layout.add(field_tabs, Item { bounds: Rect::new(284, 36, 716, 30), dock: Dock::None, anchor: Anchor { left: true, top: true, right: true, bottom: false } });
        let fc_name_label = win::label(hwnd, t("Name"), CONTROL_FC_NAME_LABEL, font);
        win::set_css(fc_name_label, "", "fc_name_label");
        layout.add(fc_name_label, Item { bounds: Rect::new(296, 84, 130, 20), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let fc_name = win::edit(hwnd, "", CONTROL_FC_NAME, font, false);
        win::set_css(fc_name, "", "fc_name");
        layout.add(fc_name, Item { bounds: Rect::new(434, 82, 300, 23), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let fc_type_label = win::label(hwnd, t("Type"), CONTROL_FC_TYPE_LABEL, font);
        win::set_css(fc_type_label, "", "fc_type_label");
        layout.add(fc_type_label, Item { bounds: Rect::new(296, 116, 130, 20), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let fc_type = win::combo_with(hwnd, CONTROL_FC_TYPE, font, &[], false);
        win::set_css(fc_type, "", "fc_type");
        layout.add(fc_type, Item { bounds: Rect::new(434, 114, 300, 23), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let fc_default_label = win::label(hwnd, t("Default"), CONTROL_FC_DEFAULT_LABEL, font);
        win::set_css(fc_default_label, "", "fc_default_label");
        layout.add(fc_default_label, Item { bounds: Rect::new(296, 148, 130, 20), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let fc_default = win::edit(hwnd, "", CONTROL_FC_DEFAULT, font, false);
        win::set_css(fc_default, "", "fc_default");
        phai_ui::props::placeholder(fc_default, t("None"));
        layout.add(fc_default, Item { bounds: Rect::new(434, 146, 300, 23), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let fc_null = win::checkbox(hwnd, t("Allow nulls (NULL)"), CONTROL_FC_NULL, font, false);
        win::set_css(fc_null, "", "fc_null");
        layout.add(fc_null, Item { bounds: Rect::new(434, 178, 300, 23), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let fc_pk = win::checkbox(hwnd, t("Primary key"), CONTROL_FC_PK, font, false);
        win::set_css(fc_pk, "", "fc_pk");
        layout.add(fc_pk, Item { bounds: Rect::new(434, 204, 300, 23), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let fc_auto = win::checkbox(hwnd, t("Auto number (AUTO_INCREMENT)"), CONTROL_FC_AUTO, font, false);
        win::set_css(fc_auto, "", "fc_auto");
        layout.add(fc_auto, Item { bounds: Rect::new(434, 230, 300, 23), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let fc_save = win::button(hwnd, t("Save"), CONTROL_FC_SAVE, font, false);
        win::set_css(fc_save, "primary", "fc_save");
        layout.add(fc_save, Item { bounds: Rect::new(434, 266, 90, 25), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let fc_drop = win::button(hwnd, t("Drop Column..."), CONTROL_FC_DROP, font, false);
        win::set_css(fc_drop, "", "fc_drop");
        layout.add(fc_drop, Item { bounds: Rect::new(530, 266, 120, 25), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let fc_result = win::label(hwnd, t(""), CONTROL_FC_RESULT, font);
        win::set_css(fc_result, "muted", "fc_result");
        layout.add(fc_result, Item { bounds: Rect::new(658, 269, 342, 20), dock: Dock::None, anchor: Anchor { left: true, top: true, right: true, bottom: false } });
        let fc_sql_label = win::label(hwnd, t("The SQL it runs"), CONTROL_FC_SQL_LABEL, font);
        win::set_css(fc_sql_label, "", "fc_sql_label");
        let _ = win::set_own_style(fc_sql_label, "font-weight: bold");
        layout.add(fc_sql_label, Item { bounds: Rect::new(296, 306, 300, 20), dock: Dock::None, anchor: Anchor { left: true, top: true, right: false, bottom: false } });
        let fc_sql = win::textarea_with(hwnd, "", CONTROL_FC_SQL, font, true, "vertical");
        win::set_css(fc_sql, "", "fc_sql");
        let _ = win::set_own_style(fc_sql, "font-family: Consolas");
        phai_ui::props::read_only(fc_sql, true);
        layout.add(fc_sql, Item { bounds: Rect::new(284, 330, 716, 230), dock: Dock::None, anchor: Anchor { left: true, top: true, right: true, bottom: true } });
        let fc_values = phai_ui::grid::grid(hwnd, CONTROL_FC_VALUES, font, &[(t("Value"), 360), (t("Rows"), 100)]);
        win::set_css(fc_values, "", "fc_values");
        phai_ui::props::read_only(fc_values, true);
        phai_ui::props::allow_add_rows(fc_values, false);
        phai_ui::props::allow_delete_rows(fc_values, false);
        phai_ui::props::alternate_row_color(fc_values, "var(--grid-alt, #fdf6f6)");
        phai_ui::props::header_back_color(fc_values, "var(--grid-header, #fbeeee)");
        phai_ui::props::page_size(fc_values, 25);
        win::show_on_page(fc_values, false);
        layout.add(fc_values, Item { bounds: Rect::new(284, 72, 716, 488), dock: Dock::None, anchor: Anchor { left: true, top: true, right: true, bottom: true } });
        phai_ui::events::hook(browse, hwnd, 2015, phai_ui::events::bit(phai_ui::events::PAGE_CHANGED), false);
        phai_ui::events::hook(sql_fields, hwnd, 2037, phai_ui::events::bit(phai_ui::events::DOUBLE_CLICK), false);
        phai_ui::events::hook(db_tables, hwnd, 2091, phai_ui::events::bit(phai_ui::events::DOUBLE_CLICK), false);
        phai_ui::events::hook(fc_values, hwnd, 2143, phai_ui::events::bit(phai_ui::events::PAGE_CHANGED), false);
        layout.add_split(panes, &[explorer_head, explorer_title, explorer_line, explorer], &[details_head, details_title, details_info, details_line, detail_tabs, filter, browse, s_add_column, s_remove_column, s_up, s_down, s_execute, s_cancel, s_status, fields, indexes_label, s_add_index, s_remove_index, indexes, fkeys_label, s_add_fkey, s_remove_fkey, fkeys, s_sql_label, s_sql, sql_title, sql, sql_fields_label, sql_fields, sql_put_fields, sql_select_all, sql_select, sql_insert, sql_update, sql_delete, sql_clear, sql_format, run_sql, sql_plan, sql_history, sql_result, sql_sets, sql_as_text, sql_results, sql_text, sql_messages_label, sql_messages, search_intro, search_form, run_search, clear_search, search_result, search_results, insert_form, insert_row, insert_again, insert_result, export_intro, export_as_sql, export_as_csv, export_go, export_result, import_intro, import_csv, import_sql, import_result, rename_label, rename_to, rename_go, copy_label, copy_to, copy_rows, copy_go, maintenance_label, check_db, vacuum_db, empty_table, drop_table_button, operations_result, db_tabs, db_new_table, db_tables_hint, db_tables, db_sql, db_run_sql, db_sql_plan, db_sql_history, db_sql_result, db_sql_sets, db_sql_as_text, db_sql_results, db_sql_text, db_sql_messages_label, db_sql_messages, db_export_intro, db_export, db_export_result, db_import_intro, db_import, db_import_result, users_note, add_user, edit_user, drop_user, users, enc_state, enc_note, enc_key_label, enc_key, enc_again_label, enc_again, enc_go, enc_remove, enc_slots, enc_result, db_check, db_vacuum, db_keys, db_operations_result, field_tabs, fc_name_label, fc_name, fc_type_label, fc_type, fc_default_label, fc_default, fc_null, fc_pk, fc_auto, fc_save, fc_drop, fc_result, fc_sql_label, fc_sql, fc_values]);
        MainWindowUi {
            hwnd,
            font,
            toolbar,
            status: phai_ui::ctl::StatusBar(status),
            explorer_menu: phai_ui::ctl::ContextMenu(explorer_menu),
            db_table_menu: phai_ui::ctl::ContextMenu(db_table_menu),
            browse_menu: phai_ui::ctl::ContextMenu(browse_menu),
            panes: phai_ui::ctl::SplitContainer(panes),
            explorer_head: phai_ui::ctl::Panel(explorer_head),
            explorer_title: phai_ui::ctl::Label(explorer_title),
            explorer_line: phai_ui::ctl::Panel(explorer_line),
            explorer: phai_ui::ctl::TreeView(explorer),
            details_head: phai_ui::ctl::Panel(details_head),
            details_title: phai_ui::ctl::Label(details_title),
            details_info: phai_ui::ctl::Label(details_info),
            details_line: phai_ui::ctl::Panel(details_line),
            detail_tabs: phai_ui::ctl::TabControl(detail_tabs),
            filter: phai_ui::ctl::TextBox(filter),
            browse: phai_ui::ctl::Grid(browse),
            s_add_column: phai_ui::ctl::Button(s_add_column),
            s_remove_column: phai_ui::ctl::Button(s_remove_column),
            s_up: phai_ui::ctl::Button(s_up),
            s_down: phai_ui::ctl::Button(s_down),
            s_execute: phai_ui::ctl::Button(s_execute),
            s_cancel: phai_ui::ctl::Button(s_cancel),
            s_status: phai_ui::ctl::Label(s_status),
            fields: phai_ui::ctl::Grid(fields),
            indexes_label: phai_ui::ctl::Label(indexes_label),
            s_add_index: phai_ui::ctl::Button(s_add_index),
            s_remove_index: phai_ui::ctl::Button(s_remove_index),
            indexes: phai_ui::ctl::Grid(indexes),
            fkeys_label: phai_ui::ctl::Label(fkeys_label),
            s_add_fkey: phai_ui::ctl::Button(s_add_fkey),
            s_remove_fkey: phai_ui::ctl::Button(s_remove_fkey),
            fkeys: phai_ui::ctl::Grid(fkeys),
            s_sql_label: phai_ui::ctl::Label(s_sql_label),
            s_sql: phai_ui::ctl::TextBox(s_sql),
            sql_title: phai_ui::ctl::Label(sql_title),
            sql: phai_ui::ctl::TextBox(sql),
            sql_fields_label: phai_ui::ctl::Label(sql_fields_label),
            sql_fields: phai_ui::ctl::ListBox(sql_fields),
            sql_put_fields: phai_ui::ctl::Button(sql_put_fields),
            sql_select_all: phai_ui::ctl::Button(sql_select_all),
            sql_select: phai_ui::ctl::Button(sql_select),
            sql_insert: phai_ui::ctl::Button(sql_insert),
            sql_update: phai_ui::ctl::Button(sql_update),
            sql_delete: phai_ui::ctl::Button(sql_delete),
            sql_clear: phai_ui::ctl::Button(sql_clear),
            sql_format: phai_ui::ctl::Button(sql_format),
            run_sql: phai_ui::ctl::Button(run_sql),
            sql_plan: phai_ui::ctl::Button(sql_plan),
            sql_history: phai_ui::ctl::Button(sql_history),
            sql_result: phai_ui::ctl::Label(sql_result),
            sql_sets: phai_ui::ctl::ComboBox(sql_sets),
            sql_as_text: phai_ui::ctl::CheckBox(sql_as_text),
            sql_results: phai_ui::ctl::Grid(sql_results),
            sql_text: phai_ui::ctl::TextBox(sql_text),
            sql_messages_label: phai_ui::ctl::Label(sql_messages_label),
            sql_messages: phai_ui::ctl::TextBox(sql_messages),
            search_intro: phai_ui::ctl::Label(search_intro),
            search_form: phai_ui::ctl::Grid(search_form),
            run_search: phai_ui::ctl::Button(run_search),
            clear_search: phai_ui::ctl::Button(clear_search),
            search_result: phai_ui::ctl::Label(search_result),
            search_results: phai_ui::ctl::Grid(search_results),
            insert_form: phai_ui::ctl::Grid(insert_form),
            insert_row: phai_ui::ctl::Button(insert_row),
            insert_again: phai_ui::ctl::CheckBox(insert_again),
            insert_result: phai_ui::ctl::Label(insert_result),
            export_intro: phai_ui::ctl::Label(export_intro),
            export_as_sql: phai_ui::ctl::RadioButton(export_as_sql),
            export_as_csv: phai_ui::ctl::RadioButton(export_as_csv),
            export_go: phai_ui::ctl::Button(export_go),
            export_result: phai_ui::ctl::Label(export_result),
            import_intro: phai_ui::ctl::Label(import_intro),
            import_csv: phai_ui::ctl::Button(import_csv),
            import_sql: phai_ui::ctl::Button(import_sql),
            import_result: phai_ui::ctl::Label(import_result),
            rename_label: phai_ui::ctl::Label(rename_label),
            rename_to: phai_ui::ctl::TextBox(rename_to),
            rename_go: phai_ui::ctl::Button(rename_go),
            copy_label: phai_ui::ctl::Label(copy_label),
            copy_to: phai_ui::ctl::TextBox(copy_to),
            copy_rows: phai_ui::ctl::CheckBox(copy_rows),
            copy_go: phai_ui::ctl::Button(copy_go),
            maintenance_label: phai_ui::ctl::Label(maintenance_label),
            check_db: phai_ui::ctl::Button(check_db),
            vacuum_db: phai_ui::ctl::Button(vacuum_db),
            empty_table: phai_ui::ctl::Button(empty_table),
            drop_table_button: phai_ui::ctl::Button(drop_table_button),
            operations_result: phai_ui::ctl::Label(operations_result),
            db_tabs: phai_ui::ctl::TabControl(db_tabs),
            db_new_table: phai_ui::ctl::Button(db_new_table),
            db_tables_hint: phai_ui::ctl::Label(db_tables_hint),
            db_tables: phai_ui::ctl::Grid(db_tables),
            db_sql: phai_ui::ctl::TextBox(db_sql),
            db_run_sql: phai_ui::ctl::Button(db_run_sql),
            db_sql_plan: phai_ui::ctl::Button(db_sql_plan),
            db_sql_history: phai_ui::ctl::Button(db_sql_history),
            db_sql_result: phai_ui::ctl::Label(db_sql_result),
            db_sql_sets: phai_ui::ctl::ComboBox(db_sql_sets),
            db_sql_as_text: phai_ui::ctl::CheckBox(db_sql_as_text),
            db_sql_results: phai_ui::ctl::Grid(db_sql_results),
            db_sql_text: phai_ui::ctl::TextBox(db_sql_text),
            db_sql_messages_label: phai_ui::ctl::Label(db_sql_messages_label),
            db_sql_messages: phai_ui::ctl::TextBox(db_sql_messages),
            db_export_intro: phai_ui::ctl::Label(db_export_intro),
            db_export: phai_ui::ctl::Button(db_export),
            db_export_result: phai_ui::ctl::Label(db_export_result),
            db_import_intro: phai_ui::ctl::Label(db_import_intro),
            db_import: phai_ui::ctl::Button(db_import),
            db_import_result: phai_ui::ctl::Label(db_import_result),
            users_note: phai_ui::ctl::Label(users_note),
            add_user: phai_ui::ctl::Button(add_user),
            edit_user: phai_ui::ctl::Button(edit_user),
            drop_user: phai_ui::ctl::Button(drop_user),
            users: phai_ui::ctl::Grid(users),
            enc_state: phai_ui::ctl::Label(enc_state),
            enc_note: phai_ui::ctl::Label(enc_note),
            enc_key_label: phai_ui::ctl::Label(enc_key_label),
            enc_key: phai_ui::ctl::TextBox(enc_key),
            enc_again_label: phai_ui::ctl::Label(enc_again_label),
            enc_again: phai_ui::ctl::TextBox(enc_again),
            enc_go: phai_ui::ctl::Button(enc_go),
            enc_remove: phai_ui::ctl::Button(enc_remove),
            enc_slots: phai_ui::ctl::Button(enc_slots),
            enc_result: phai_ui::ctl::Label(enc_result),
            db_check: phai_ui::ctl::Button(db_check),
            db_vacuum: phai_ui::ctl::Button(db_vacuum),
            db_keys: phai_ui::ctl::Button(db_keys),
            db_operations_result: phai_ui::ctl::Label(db_operations_result),
            field_tabs: phai_ui::ctl::TabControl(field_tabs),
            fc_name_label: phai_ui::ctl::Label(fc_name_label),
            fc_name: phai_ui::ctl::TextBox(fc_name),
            fc_type_label: phai_ui::ctl::Label(fc_type_label),
            fc_type: phai_ui::ctl::ComboBox(fc_type),
            fc_default_label: phai_ui::ctl::Label(fc_default_label),
            fc_default: phai_ui::ctl::TextBox(fc_default),
            fc_null: phai_ui::ctl::CheckBox(fc_null),
            fc_pk: phai_ui::ctl::CheckBox(fc_pk),
            fc_auto: phai_ui::ctl::CheckBox(fc_auto),
            fc_save: phai_ui::ctl::Button(fc_save),
            fc_drop: phai_ui::ctl::Button(fc_drop),
            fc_result: phai_ui::ctl::Label(fc_result),
            fc_sql_label: phai_ui::ctl::Label(fc_sql_label),
            fc_sql: phai_ui::ctl::TextBox(fc_sql),
            fc_values: phai_ui::ctl::Grid(fc_values),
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
        match item { "add_connection" => ID_ADD_CONNECTION, "remove_connection" => ID_REMOVE_CONNECTION, "key_slots" => ID_KEY_SLOTS, "new_query" => ID_NEW_QUERY, "run_sql_file" => ID_RUN_SQL_FILE, "export_sql" => ID_EXPORT_SQL, "back_up" => ID_BACK_UP, "restore_database" => ID_RESTORE_DATABASE, "exit" => ID_EXIT, "new_table" => ID_NEW_TABLE, "design_table" => ID_DESIGN_TABLE, "edit_rows" => ID_EDIT_ROWS, "select_rows" => ID_SELECT_ROWS, "display_plan" => ID_DISPLAY_PLAN, "drop_table" => ID_DROP_TABLE, "database_diagram" => ID_DATABASE_DIAGRAM, "refresh" => ID_REFRESH, "options" => ID_OPTIONS, "sql_lessons" => ID_SQL_LESSONS, "about" => ID_ABOUT, _ => 0 }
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

    /// Context menu item `item` (its name in the form) shown, or left out the next time its menu opens - Visible. A separator
    /// left at an end of the menu, or beside another, goes too.
    pub fn set_menu_item_visible(&self, item: &str, on: bool) {
        phai_ui::popup::set_visible(self.hwnd, item, on)
    }

    /// Whether context menu item `item` is visible: as the program set it, or as the form has it.
    pub fn menu_item_visible(&self, item: &str) -> bool {
        phai_ui::popup::visible(self.hwnd, item, !false)
    }

    /// Context menu item `item` (its name in the form) ticked or not - Checked.
    pub fn set_menu_item_checked(&self, item: &str, on: bool) {
        phai_ui::popup::set_checked(self.hwnd, item, on)
    }

    /// Whether context menu item `item` is checked: as the program set it, or as the form has it.
    pub fn menu_item_checked(&self, item: &str) -> bool {
        phai_ui::popup::checked(self.hwnd, item, false)
    }

    /// Context menu item `item` (its name in the form) usable or greyed - Enabled.
    pub fn set_menu_item_enabled(&self, item: &str, on: bool) {
        phai_ui::popup::set_enabled(self.hwnd, item, on)
    }

    /// Whether context menu item `item` is enabled: as the program set it, or as the form has it.
    pub fn menu_item_enabled(&self, item: &str) -> bool {
        phai_ui::popup::enabled(self.hwnd, item, !false)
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
        win::set_text(self.explorer_title, t("Explorer"));
        win::set_text(self.details_title, t("Choose a table on the left"));
        win::set_text(self.details_info, t(""));
        controls::tabs_relabel(self.detail_tabs.hwnd(), &[t("Browse"), t("Structure"), t("SQL"), t("Search"), t("Insert"), t("Export"), t("Import"), t("Operations")]);
        phai_ui::props::placeholder(self.filter.hwnd(), t("Filter rows on this page"));
        win::set_text(self.s_add_column, t("Add Column"));
        win::set_text(self.s_remove_column, t("Remove Column"));
        win::set_text(self.s_up, t("Move up"));
        win::set_text(self.s_down, t("Move down"));
        win::set_text(self.s_execute, t("Execute"));
        phai_ui::props::tooltip(self.s_execute.hwnd(), t("Runs the SQL shown above"));
        win::set_text(self.s_cancel, t("Cancel"));
        phai_ui::props::tooltip(self.s_cancel.hwnd(), t("Throws the changes away: the table as the database has it"));
        win::set_text(self.s_status, t(""));
        win::set_text(self.indexes_label, t("Indexes"));
        win::set_text(self.s_add_index, t("Add"));
        win::set_text(self.s_remove_index, t("Remove"));
        win::set_text(self.fkeys_label, t("Foreign keys"));
        win::set_text(self.s_add_fkey, t("Add"));
        win::set_text(self.s_remove_fkey, t("Remove"));
        win::set_text(self.s_sql_label, t("The SQL it runs"));
        win::set_text(self.sql_title, t("Run SQL query/queries on the table:"));
        win::set_text(self.sql_fields_label, t("Fields"));
        phai_ui::props::tooltip(self.sql_fields.hwnd(), t("Double-click, or choose and <<: the field's name in at the caret"));
        win::set_text(self.sql_put_fields, t("<<"));
        phai_ui::props::tooltip(self.sql_put_fields.hwnd(), t("The chosen fields in at the caret"));
        win::set_text(self.sql_select_all, t("SELECT *"));
        win::set_text(self.sql_select, t("SELECT"));
        win::set_text(self.sql_insert, t("INSERT"));
        win::set_text(self.sql_update, t("UPDATE"));
        win::set_text(self.sql_delete, t("DELETE"));
        win::set_text(self.sql_clear, t("Clear"));
        win::set_text(self.sql_format, t("Format"));
        win::set_text(self.run_sql, t("Go"));
        win::set_text(self.sql_plan, t("Plan"));
        phai_ui::props::tooltip(self.sql_plan.hwnd(), t("The plan the database chooses for the query, without running it (Ctrl+L)"));
        win::set_text(self.sql_history, t("History..."));
        phai_ui::props::tooltip(self.sql_history.hwnd(), t("The queries run before: find one, use it again"));
        win::set_text(self.sql_result, t(""));
        win::set_text(self.sql_as_text, t("As text"));
        win::set_text(self.sql_messages_label, t("Messages"));
        win::set_text(self.search_intro, t("Type a value beside a column, then Search: text finds rows containing it, a number rows equal to it. Operator offers > < BETWEEN IS NULL."));
        win::set_text(self.run_search, t("Search"));
        win::set_text(self.clear_search, t("Clear"));
        win::set_text(self.search_result, t(""));
        win::set_text(self.insert_row, t("Go"));
        win::set_text(self.insert_again, t("Then insert another row"));
        win::set_text(self.insert_result, t(""));
        win::set_text(self.export_intro, t("Export the table - or, with a database chosen, the whole database."));
        win::set_text(self.export_as_sql, t("SQL (makes it again: CREATE and INSERT)"));
        win::set_text(self.export_as_csv, t("CSV (the rows, for Excel)"));
        win::set_text(self.export_go, t("Export"));
        win::set_text(self.export_result, t(""));
        win::set_text(self.import_intro, t("A CSV whose first line names the columns goes into this table; a SQL file runs on the database."));
        win::set_text(self.import_csv, t("Import a CSV..."));
        win::set_text(self.import_sql, t("Run a SQL File..."));
        win::set_text(self.import_result, t(""));
        win::set_text(self.rename_label, t("Rename table to"));
        win::set_text(self.rename_go, t("Rename"));
        win::set_text(self.copy_label, t("Copy table to"));
        win::set_text(self.copy_rows, t("With its rows"));
        win::set_text(self.copy_go, t("Copy"));
        win::set_text(self.maintenance_label, t("Maintenance"));
        win::set_text(self.check_db, t("Check"));
        phai_ui::props::tooltip(self.check_db.hwnd(), t("PRAGMA integrity_check"));
        win::set_text(self.vacuum_db, t("Optimize"));
        phai_ui::props::tooltip(self.vacuum_db.hwnd(), t("VACUUM: the file written again, without its free pages"));
        win::set_text(self.empty_table, t("Empty the Table..."));
        win::set_text(self.drop_table_button, t("Delete the Table..."));
        win::set_text(self.operations_result, t(""));
        controls::tabs_relabel(self.db_tabs.hwnd(), &[t("Structure"), t("SQL"), t("Export"), t("Import"), t("Users"), t("Encryption"), t("Operations")]);
        win::set_text(self.db_new_table, t("New Table..."));
        win::set_text(self.db_tables_hint, t("Double-click a table to open it; right-click for more."));
        win::set_text(self.db_run_sql, t("Go"));
        win::set_text(self.db_sql_plan, t("Plan"));
        phai_ui::props::tooltip(self.db_sql_plan.hwnd(), t("The plan the database chooses for the query, without running it (Ctrl+L)"));
        win::set_text(self.db_sql_history, t("History..."));
        phai_ui::props::tooltip(self.db_sql_history.hwnd(), t("The queries run before: find one, use it again"));
        win::set_text(self.db_sql_result, t(""));
        win::set_text(self.db_sql_as_text, t("As text"));
        win::set_text(self.db_sql_messages_label, t("Messages"));
        win::set_text(self.db_export_intro, t("The whole database as a SQL script that makes it again: its tables, rows, indexes, views and triggers."));
        win::set_text(self.db_export, t("Export as SQL..."));
        win::set_text(self.db_export_result, t(""));
        win::set_text(self.db_import_intro, t("A SQL file run on the database - one Export as SQL wrote, or another."));
        win::set_text(self.db_import, t("Run a SQL File..."));
        win::set_text(self.db_import_result, t(""));
        win::set_text(self.users_note, t(""));
        win::set_text(self.add_user, t("Add User..."));
        win::set_text(self.edit_user, t("Edit..."));
        win::set_text(self.drop_user, t("Remove..."));
        win::set_text(self.enc_state, t(""));
        win::set_text(self.enc_note, t("AES-256 as SQLCipher 4 encrypts: the file opens in SQLCipher with the same key. Without the key, nobody reads it - keep it safe."));
        win::set_text(self.enc_key_label, t("New key"));
        win::set_text(self.enc_again_label, t("New key again"));
        win::set_text(self.enc_go, t("Encrypt"));
        win::set_text(self.enc_remove, t("Remove Encryption..."));
        win::set_text(self.enc_slots, t("Key Slots..."));
        phai_ui::props::tooltip(self.enc_slots.hwnd(), t("A key for each person, a recovery key"));
        win::set_text(self.enc_result, t(""));
        win::set_text(self.db_check, t("Check"));
        phai_ui::props::tooltip(self.db_check.hwnd(), t("PRAGMA integrity_check"));
        win::set_text(self.db_vacuum, t("Optimize"));
        phai_ui::props::tooltip(self.db_vacuum.hwnd(), t("VACUUM: the file written again, without its free pages"));
        win::set_text(self.db_keys, t("Key Slots..."));
        win::set_text(self.db_operations_result, t(""));
        controls::tabs_relabel(self.field_tabs.hwnd(), &[t("Change"), t("Values")]);
        win::set_text(self.fc_name_label, t("Name"));
        win::set_text(self.fc_type_label, t("Type"));
        win::set_text(self.fc_default_label, t("Default"));
        phai_ui::props::placeholder(self.fc_default.hwnd(), t("None"));
        win::set_text(self.fc_null, t("Allow nulls (NULL)"));
        win::set_text(self.fc_pk, t("Primary key"));
        win::set_text(self.fc_auto, t("Auto number (AUTO_INCREMENT)"));
        win::set_text(self.fc_save, t("Save"));
        win::set_text(self.fc_drop, t("Drop Column..."));
        win::set_text(self.fc_result, t(""));
        win::set_text(self.fc_sql_label, t("The SQL it runs"));
    }

    /// Shows the controls of detail_tabs's chosen page and hides its others.
    /// Drawn once when all have changed, so the page does not flicker.
    fn show_page(&self, page: usize) {
        win::without_flicker(self.hwnd, || {
            win::show_on_page(self.filter, page == 0);
            win::show_on_page(self.browse, page == 0);
            win::show_on_page(self.s_add_column, page == 1);
            win::show_on_page(self.s_remove_column, page == 1);
            win::show_on_page(self.s_up, page == 1);
            win::show_on_page(self.s_down, page == 1);
            win::show_on_page(self.s_execute, page == 1);
            win::show_on_page(self.s_cancel, page == 1);
            win::show_on_page(self.s_status, page == 1);
            win::show_on_page(self.fields, page == 1);
            win::show_on_page(self.indexes_label, page == 1);
            win::show_on_page(self.s_add_index, page == 1);
            win::show_on_page(self.s_remove_index, page == 1);
            win::show_on_page(self.indexes, page == 1);
            win::show_on_page(self.fkeys_label, page == 1);
            win::show_on_page(self.s_add_fkey, page == 1);
            win::show_on_page(self.s_remove_fkey, page == 1);
            win::show_on_page(self.fkeys, page == 1);
            win::show_on_page(self.s_sql_label, page == 1);
            win::show_on_page(self.s_sql, page == 1);
            win::show_on_page(self.sql_title, page == 2);
            win::show_on_page(self.sql, page == 2);
            win::show_on_page(self.sql_fields_label, page == 2);
            win::show_on_page(self.sql_fields, page == 2);
            win::show_on_page(self.sql_put_fields, page == 2);
            win::show_on_page(self.sql_select_all, page == 2);
            win::show_on_page(self.sql_select, page == 2);
            win::show_on_page(self.sql_insert, page == 2);
            win::show_on_page(self.sql_update, page == 2);
            win::show_on_page(self.sql_delete, page == 2);
            win::show_on_page(self.sql_clear, page == 2);
            win::show_on_page(self.sql_format, page == 2);
            win::show_on_page(self.run_sql, page == 2);
            win::show_on_page(self.sql_plan, page == 2);
            win::show_on_page(self.sql_history, page == 2);
            win::show_on_page(self.sql_result, page == 2);
            win::show_on_page(self.sql_sets, page == 2);
            win::show_on_page(self.sql_as_text, page == 2);
            win::show_on_page(self.sql_results, page == 2);
            win::show_on_page(self.sql_text, page == 2);
            win::show_on_page(self.sql_messages_label, page == 2);
            win::show_on_page(self.sql_messages, page == 2);
            win::show_on_page(self.search_intro, page == 3);
            win::show_on_page(self.search_form, page == 3);
            win::show_on_page(self.run_search, page == 3);
            win::show_on_page(self.clear_search, page == 3);
            win::show_on_page(self.search_result, page == 3);
            win::show_on_page(self.search_results, page == 3);
            win::show_on_page(self.insert_form, page == 4);
            win::show_on_page(self.insert_row, page == 4);
            win::show_on_page(self.insert_again, page == 4);
            win::show_on_page(self.insert_result, page == 4);
            win::show_on_page(self.export_intro, page == 5);
            win::show_on_page(self.export_as_sql, page == 5);
            win::show_on_page(self.export_as_csv, page == 5);
            win::show_on_page(self.export_go, page == 5);
            win::show_on_page(self.export_result, page == 5);
            win::show_on_page(self.import_intro, page == 6);
            win::show_on_page(self.import_csv, page == 6);
            win::show_on_page(self.import_sql, page == 6);
            win::show_on_page(self.import_result, page == 6);
            win::show_on_page(self.rename_label, page == 7);
            win::show_on_page(self.rename_to, page == 7);
            win::show_on_page(self.rename_go, page == 7);
            win::show_on_page(self.copy_label, page == 7);
            win::show_on_page(self.copy_to, page == 7);
            win::show_on_page(self.copy_rows, page == 7);
            win::show_on_page(self.copy_go, page == 7);
            win::show_on_page(self.maintenance_label, page == 7);
            win::show_on_page(self.check_db, page == 7);
            win::show_on_page(self.vacuum_db, page == 7);
            win::show_on_page(self.empty_table, page == 7);
            win::show_on_page(self.drop_table_button, page == 7);
            win::show_on_page(self.operations_result, page == 7);
        });
    }

    /// detail_tabs and its chosen page shown - or it and every page of it hidden.
    #[allow(dead_code)]
    pub fn show_tabs_detail_tabs(&self, on: bool) {
        win::without_flicker(self.hwnd, || {
            win::show(self.detail_tabs, on);
            let page = if on { self.detail_tabs.selected_index() } else { usize::MAX };
            win::show_on_page(self.filter, page == 0);
            win::show_on_page(self.browse, page == 0);
            win::show_on_page(self.s_add_column, page == 1);
            win::show_on_page(self.s_remove_column, page == 1);
            win::show_on_page(self.s_up, page == 1);
            win::show_on_page(self.s_down, page == 1);
            win::show_on_page(self.s_execute, page == 1);
            win::show_on_page(self.s_cancel, page == 1);
            win::show_on_page(self.s_status, page == 1);
            win::show_on_page(self.fields, page == 1);
            win::show_on_page(self.indexes_label, page == 1);
            win::show_on_page(self.s_add_index, page == 1);
            win::show_on_page(self.s_remove_index, page == 1);
            win::show_on_page(self.indexes, page == 1);
            win::show_on_page(self.fkeys_label, page == 1);
            win::show_on_page(self.s_add_fkey, page == 1);
            win::show_on_page(self.s_remove_fkey, page == 1);
            win::show_on_page(self.fkeys, page == 1);
            win::show_on_page(self.s_sql_label, page == 1);
            win::show_on_page(self.s_sql, page == 1);
            win::show_on_page(self.sql_title, page == 2);
            win::show_on_page(self.sql, page == 2);
            win::show_on_page(self.sql_fields_label, page == 2);
            win::show_on_page(self.sql_fields, page == 2);
            win::show_on_page(self.sql_put_fields, page == 2);
            win::show_on_page(self.sql_select_all, page == 2);
            win::show_on_page(self.sql_select, page == 2);
            win::show_on_page(self.sql_insert, page == 2);
            win::show_on_page(self.sql_update, page == 2);
            win::show_on_page(self.sql_delete, page == 2);
            win::show_on_page(self.sql_clear, page == 2);
            win::show_on_page(self.sql_format, page == 2);
            win::show_on_page(self.run_sql, page == 2);
            win::show_on_page(self.sql_plan, page == 2);
            win::show_on_page(self.sql_history, page == 2);
            win::show_on_page(self.sql_result, page == 2);
            win::show_on_page(self.sql_sets, page == 2);
            win::show_on_page(self.sql_as_text, page == 2);
            win::show_on_page(self.sql_results, page == 2);
            win::show_on_page(self.sql_text, page == 2);
            win::show_on_page(self.sql_messages_label, page == 2);
            win::show_on_page(self.sql_messages, page == 2);
            win::show_on_page(self.search_intro, page == 3);
            win::show_on_page(self.search_form, page == 3);
            win::show_on_page(self.run_search, page == 3);
            win::show_on_page(self.clear_search, page == 3);
            win::show_on_page(self.search_result, page == 3);
            win::show_on_page(self.search_results, page == 3);
            win::show_on_page(self.insert_form, page == 4);
            win::show_on_page(self.insert_row, page == 4);
            win::show_on_page(self.insert_again, page == 4);
            win::show_on_page(self.insert_result, page == 4);
            win::show_on_page(self.export_intro, page == 5);
            win::show_on_page(self.export_as_sql, page == 5);
            win::show_on_page(self.export_as_csv, page == 5);
            win::show_on_page(self.export_go, page == 5);
            win::show_on_page(self.export_result, page == 5);
            win::show_on_page(self.import_intro, page == 6);
            win::show_on_page(self.import_csv, page == 6);
            win::show_on_page(self.import_sql, page == 6);
            win::show_on_page(self.import_result, page == 6);
            win::show_on_page(self.rename_label, page == 7);
            win::show_on_page(self.rename_to, page == 7);
            win::show_on_page(self.rename_go, page == 7);
            win::show_on_page(self.copy_label, page == 7);
            win::show_on_page(self.copy_to, page == 7);
            win::show_on_page(self.copy_rows, page == 7);
            win::show_on_page(self.copy_go, page == 7);
            win::show_on_page(self.maintenance_label, page == 7);
            win::show_on_page(self.check_db, page == 7);
            win::show_on_page(self.vacuum_db, page == 7);
            win::show_on_page(self.empty_table, page == 7);
            win::show_on_page(self.drop_table_button, page == 7);
            win::show_on_page(self.operations_result, page == 7);
        });
    }
    /// Shows the controls of db_tabs's chosen page and hides its others.
    /// Drawn once when all have changed, so the page does not flicker.
    fn show_page_db_tabs(&self, page: usize) {
        win::without_flicker(self.hwnd, || {
            win::show_on_page(self.db_new_table, page == 0);
            win::show_on_page(self.db_tables_hint, page == 0);
            win::show_on_page(self.db_tables, page == 0);
            win::show_on_page(self.db_sql, page == 1);
            win::show_on_page(self.db_run_sql, page == 1);
            win::show_on_page(self.db_sql_plan, page == 1);
            win::show_on_page(self.db_sql_history, page == 1);
            win::show_on_page(self.db_sql_result, page == 1);
            win::show_on_page(self.db_sql_sets, page == 1);
            win::show_on_page(self.db_sql_as_text, page == 1);
            win::show_on_page(self.db_sql_results, page == 1);
            win::show_on_page(self.db_sql_text, page == 1);
            win::show_on_page(self.db_sql_messages_label, page == 1);
            win::show_on_page(self.db_sql_messages, page == 1);
            win::show_on_page(self.db_export_intro, page == 2);
            win::show_on_page(self.db_export, page == 2);
            win::show_on_page(self.db_export_result, page == 2);
            win::show_on_page(self.db_import_intro, page == 3);
            win::show_on_page(self.db_import, page == 3);
            win::show_on_page(self.db_import_result, page == 3);
            win::show_on_page(self.users_note, page == 4);
            win::show_on_page(self.add_user, page == 4);
            win::show_on_page(self.edit_user, page == 4);
            win::show_on_page(self.drop_user, page == 4);
            win::show_on_page(self.users, page == 4);
            win::show_on_page(self.enc_state, page == 5);
            win::show_on_page(self.enc_note, page == 5);
            win::show_on_page(self.enc_key_label, page == 5);
            win::show_on_page(self.enc_key, page == 5);
            win::show_on_page(self.enc_again_label, page == 5);
            win::show_on_page(self.enc_again, page == 5);
            win::show_on_page(self.enc_go, page == 5);
            win::show_on_page(self.enc_remove, page == 5);
            win::show_on_page(self.enc_slots, page == 5);
            win::show_on_page(self.enc_result, page == 5);
            win::show_on_page(self.db_check, page == 6);
            win::show_on_page(self.db_vacuum, page == 6);
            win::show_on_page(self.db_keys, page == 6);
            win::show_on_page(self.db_operations_result, page == 6);
        });
    }

    /// db_tabs and its chosen page shown - or it and every page of it hidden.
    #[allow(dead_code)]
    pub fn show_tabs_db_tabs(&self, on: bool) {
        win::without_flicker(self.hwnd, || {
            win::show(self.db_tabs, on);
            let page = if on { self.db_tabs.selected_index() } else { usize::MAX };
            win::show_on_page(self.db_new_table, page == 0);
            win::show_on_page(self.db_tables_hint, page == 0);
            win::show_on_page(self.db_tables, page == 0);
            win::show_on_page(self.db_sql, page == 1);
            win::show_on_page(self.db_run_sql, page == 1);
            win::show_on_page(self.db_sql_plan, page == 1);
            win::show_on_page(self.db_sql_history, page == 1);
            win::show_on_page(self.db_sql_result, page == 1);
            win::show_on_page(self.db_sql_sets, page == 1);
            win::show_on_page(self.db_sql_as_text, page == 1);
            win::show_on_page(self.db_sql_results, page == 1);
            win::show_on_page(self.db_sql_text, page == 1);
            win::show_on_page(self.db_sql_messages_label, page == 1);
            win::show_on_page(self.db_sql_messages, page == 1);
            win::show_on_page(self.db_export_intro, page == 2);
            win::show_on_page(self.db_export, page == 2);
            win::show_on_page(self.db_export_result, page == 2);
            win::show_on_page(self.db_import_intro, page == 3);
            win::show_on_page(self.db_import, page == 3);
            win::show_on_page(self.db_import_result, page == 3);
            win::show_on_page(self.users_note, page == 4);
            win::show_on_page(self.add_user, page == 4);
            win::show_on_page(self.edit_user, page == 4);
            win::show_on_page(self.drop_user, page == 4);
            win::show_on_page(self.users, page == 4);
            win::show_on_page(self.enc_state, page == 5);
            win::show_on_page(self.enc_note, page == 5);
            win::show_on_page(self.enc_key_label, page == 5);
            win::show_on_page(self.enc_key, page == 5);
            win::show_on_page(self.enc_again_label, page == 5);
            win::show_on_page(self.enc_again, page == 5);
            win::show_on_page(self.enc_go, page == 5);
            win::show_on_page(self.enc_remove, page == 5);
            win::show_on_page(self.enc_slots, page == 5);
            win::show_on_page(self.enc_result, page == 5);
            win::show_on_page(self.db_check, page == 6);
            win::show_on_page(self.db_vacuum, page == 6);
            win::show_on_page(self.db_keys, page == 6);
            win::show_on_page(self.db_operations_result, page == 6);
        });
    }
    /// Shows the controls of field_tabs's chosen page and hides its others.
    /// Drawn once when all have changed, so the page does not flicker.
    fn show_page_field_tabs(&self, page: usize) {
        win::without_flicker(self.hwnd, || {
            win::show_on_page(self.fc_name_label, page == 0);
            win::show_on_page(self.fc_name, page == 0);
            win::show_on_page(self.fc_type_label, page == 0);
            win::show_on_page(self.fc_type, page == 0);
            win::show_on_page(self.fc_default_label, page == 0);
            win::show_on_page(self.fc_default, page == 0);
            win::show_on_page(self.fc_null, page == 0);
            win::show_on_page(self.fc_pk, page == 0);
            win::show_on_page(self.fc_auto, page == 0);
            win::show_on_page(self.fc_save, page == 0);
            win::show_on_page(self.fc_drop, page == 0);
            win::show_on_page(self.fc_result, page == 0);
            win::show_on_page(self.fc_sql_label, page == 0);
            win::show_on_page(self.fc_sql, page == 0);
            win::show_on_page(self.fc_values, page == 1);
        });
    }

    /// field_tabs and its chosen page shown - or it and every page of it hidden.
    #[allow(dead_code)]
    pub fn show_tabs_field_tabs(&self, on: bool) {
        win::without_flicker(self.hwnd, || {
            win::show(self.field_tabs, on);
            let page = if on { self.field_tabs.selected_index() } else { usize::MAX };
            win::show_on_page(self.fc_name_label, page == 0);
            win::show_on_page(self.fc_name, page == 0);
            win::show_on_page(self.fc_type_label, page == 0);
            win::show_on_page(self.fc_type, page == 0);
            win::show_on_page(self.fc_default_label, page == 0);
            win::show_on_page(self.fc_default, page == 0);
            win::show_on_page(self.fc_null, page == 0);
            win::show_on_page(self.fc_pk, page == 0);
            win::show_on_page(self.fc_auto, page == 0);
            win::show_on_page(self.fc_save, page == 0);
            win::show_on_page(self.fc_drop, page == 0);
            win::show_on_page(self.fc_result, page == 0);
            win::show_on_page(self.fc_sql_label, page == 0);
            win::show_on_page(self.fc_sql, page == 0);
            win::show_on_page(self.fc_values, page == 1);
        });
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
                ID_BACK_UP => events.back_up(ui),
                ID_RESTORE_DATABASE => events.restore_database(ui),
                ID_EXIT => events.exit(ui),
                ID_NEW_TABLE => events.new_table(ui),
                ID_DESIGN_TABLE => events.design_table(ui),
                ID_EDIT_ROWS => events.edit_rows(ui),
                ID_SELECT_ROWS => events.select_rows(ui),
                ID_DISPLAY_PLAN => events.display_plan(ui),
                ID_DROP_TABLE => events.drop_table(ui),
                ID_DATABASE_DIAGRAM => events.database_diagram(ui),
                ID_REFRESH => events.refresh(ui),
                ID_OPTIONS => events.options(ui),
                ID_SQL_LESSONS => events.sql_lessons(ui),
                ID_ABOUT => events.about(ui),
                ID_BROWSE_TABLE => events.browse_table(ui),
                ID_SCRIPT_CREATE => events.script_create(ui),
                ID_SCRIPT_DROP => events.script_drop(ui),
                ID_SCRIPT_DROP_CREATE => events.script_drop_create(ui),
                ID_SCRIPT_SELECT => events.script_select(ui),
                ID_SCRIPT_INSERT => events.script_insert(ui),
                ID_SCRIPT_UPDATE => events.script_update(ui),
                ID_SCRIPT_DELETE => events.script_delete(ui),
                ID_SCRIPT_PART => events.script_part(ui),
                ID_DROP_PART => events.drop_part(ui),
                ID_DB_TABLE_BROWSE => events.db_table_browse(ui),
                ID_DB_TABLE_STRUCTURE => events.db_table_structure(ui),
                ID_DB_TABLE_SEARCH => events.db_table_search(ui),
                ID_DB_TABLE_INSERT => events.db_table_insert(ui),
                ID_DB_TABLE_EMPTY => events.db_table_empty(ui),
                ID_DB_TABLE_DROP => events.db_table_drop(ui),
                ID_EXPORT_PAGE_CSV => events.export_page_csv(ui),
                CONTROL_DETAIL_TABS => { ui.show_page(code as usize); events.detail_page_changed(ui); }
                CONTROL_FILTER if code == 0x0300 => events.filter_changed(ui), // EN_CHANGE, win::VALUE_CHANGED
                CONTROL_S_ADD_COLUMN if code == 0 => events.structure_add_column(ui),
                CONTROL_S_REMOVE_COLUMN if code == 0 => events.structure_remove_column(ui),
                CONTROL_S_UP if code == 0 => events.structure_up(ui),
                CONTROL_S_DOWN if code == 0 => events.structure_down(ui),
                CONTROL_S_EXECUTE if code == 0 => events.structure_execute_clicked(ui),
                CONTROL_S_CANCEL if code == 0 => events.structure_cancel_clicked(ui),
                CONTROL_FIELDS if code == 0x0300 => events.structure_changed(ui), // EN_CHANGE, win::VALUE_CHANGED
                CONTROL_S_ADD_INDEX if code == 0 => events.structure_add_index(ui),
                CONTROL_S_REMOVE_INDEX if code == 0 => events.structure_remove_index(ui),
                CONTROL_INDEXES if code == 0x0300 => events.structure_changed(ui), // EN_CHANGE, win::VALUE_CHANGED
                CONTROL_S_ADD_FKEY if code == 0 => events.structure_add_fkey(ui),
                CONTROL_S_REMOVE_FKEY if code == 0 => events.structure_remove_fkey(ui),
                CONTROL_FKEYS if code == 0x0300 => events.structure_changed(ui), // EN_CHANGE, win::VALUE_CHANGED
                CONTROL_SQL_PUT_FIELDS if code == 0 => events.sql_put_fields_clicked(ui),
                CONTROL_SQL_SELECT_ALL if code == 0 => events.sql_select_all_clicked(ui),
                CONTROL_SQL_SELECT if code == 0 => events.sql_select_clicked(ui),
                CONTROL_SQL_INSERT if code == 0 => events.sql_insert_clicked(ui),
                CONTROL_SQL_UPDATE if code == 0 => events.sql_update_clicked(ui),
                CONTROL_SQL_DELETE if code == 0 => events.sql_delete_clicked(ui),
                CONTROL_SQL_CLEAR if code == 0 => events.sql_clear_clicked(ui),
                CONTROL_SQL_FORMAT if code == 0 => events.sql_format_clicked(ui),
                CONTROL_RUN_SQL if code == 0 => events.run_sql_clicked(ui),
                CONTROL_SQL_PLAN if code == 0 => events.sql_plan_clicked(ui),
                CONTROL_SQL_HISTORY if code == 0 => events.sql_history_clicked(ui),
                CONTROL_SQL_SETS if code == 1 => events.sql_set_chosen(ui), // CBN_SELCHANGE
                CONTROL_SQL_AS_TEXT if code == 0 => events.sql_as_text_clicked(ui),
                CONTROL_SEARCH_FORM if code == 0x0300 => events.search_form_changed(ui), // EN_CHANGE, win::VALUE_CHANGED
                CONTROL_RUN_SEARCH if code == 0 => events.run_search_clicked(ui),
                CONTROL_CLEAR_SEARCH if code == 0 => events.clear_search_clicked(ui),
                CONTROL_INSERT_ROW if code == 0 => events.insert_row_clicked(ui),
                CONTROL_EXPORT_GO if code == 0 => events.export_clicked(ui),
                CONTROL_IMPORT_CSV if code == 0 => events.import_csv_clicked(ui),
                CONTROL_IMPORT_SQL if code == 0 => events.run_sql_file(ui),
                CONTROL_RENAME_GO if code == 0 => events.rename_clicked(ui),
                CONTROL_COPY_GO if code == 0 => events.copy_clicked(ui),
                CONTROL_CHECK_DB if code == 0 => events.check_clicked(ui),
                CONTROL_VACUUM_DB if code == 0 => events.vacuum_clicked(ui),
                CONTROL_EMPTY_TABLE if code == 0 => events.empty_clicked(ui),
                CONTROL_DROP_TABLE_BUTTON if code == 0 => events.drop_table(ui),
                CONTROL_DB_TABS => { ui.show_page_db_tabs(code as usize); events.db_page_changed(ui); }
                CONTROL_DB_NEW_TABLE if code == 0 => events.new_table(ui),
                CONTROL_DB_RUN_SQL if code == 0 => events.db_run_sql_clicked(ui),
                CONTROL_DB_SQL_PLAN if code == 0 => events.db_sql_plan_clicked(ui),
                CONTROL_DB_SQL_HISTORY if code == 0 => events.db_sql_history_clicked(ui),
                CONTROL_DB_SQL_SETS if code == 1 => events.db_sql_set_chosen(ui), // CBN_SELCHANGE
                CONTROL_DB_SQL_AS_TEXT if code == 0 => events.db_sql_as_text_clicked(ui),
                CONTROL_DB_EXPORT if code == 0 => events.export_sql(ui),
                CONTROL_DB_IMPORT if code == 0 => events.run_sql_file(ui),
                CONTROL_ADD_USER if code == 0 => events.add_user_clicked(ui),
                CONTROL_EDIT_USER if code == 0 => events.edit_user_clicked(ui),
                CONTROL_DROP_USER if code == 0 => events.drop_user_clicked(ui),
                CONTROL_ENC_GO if code == 0 => events.encrypt_clicked(ui),
                CONTROL_ENC_REMOVE if code == 0 => events.decrypt_clicked(ui),
                CONTROL_ENC_SLOTS if code == 0 => events.key_slots(ui),
                CONTROL_DB_CHECK if code == 0 => events.check_clicked(ui),
                CONTROL_DB_VACUUM if code == 0 => events.vacuum_clicked(ui),
                CONTROL_DB_KEYS if code == 0 => events.key_slots(ui),
                CONTROL_FIELD_TABS => { ui.show_page_field_tabs(code as usize); events.field_page_changed(ui); }
                CONTROL_FC_NAME if code == 0x0300 => events.field_form_changed(ui), // EN_CHANGE, win::VALUE_CHANGED
                CONTROL_FC_TYPE if code == 1 => events.field_form_changed(ui), // CBN_SELCHANGE
                CONTROL_FC_DEFAULT if code == 0x0300 => events.field_form_changed(ui), // EN_CHANGE, win::VALUE_CHANGED
                CONTROL_FC_NULL if code == 0 => events.field_form_changed(ui),
                CONTROL_FC_PK if code == 0 => events.field_form_changed(ui),
                CONTROL_FC_AUTO if code == 0 => events.field_form_changed(ui),
                CONTROL_FC_SAVE if code == 0 => events.field_save_clicked(ui),
                CONTROL_FC_DROP if code == 0 => events.field_drop_clicked(ui),
                _ => {}
            }
            LRESULT(0)
        }
        wm::WM_CONTEXTMENU => {
            let from = w.0 as isize;
            let (x, y) = (win::loword(l.0 as usize) as i16 as i32, win::hiword(l.0 as usize) as i16 as i32);
            if from == host.ui.explorer.hwnd().0 as isize {
                if (x, y) != (-1, -1) && host.ui.explorer.select_at(x, y).is_none() {
                    return LRESULT(0);
                }
                host.events.explorer_menu_opening(&host.ui);
                phai_ui::popup::show(hwnd, x, y, &vec![phai_ui::popup::Item { name: "browse_table", id: ID_BROWSE_TABLE, label: t("Browse"), ..Default::default() }, phai_ui::popup::Item { name: "edit_rows", id: ID_EDIT_ROWS, label: t("Edit Rows"), ..Default::default() }, phai_ui::popup::Item { name: "new_query", id: ID_NEW_QUERY, label: t("New Query"), ..Default::default() }, phai_ui::popup::Item::separator(), phai_ui::popup::Item { name: "design_table", id: ID_DESIGN_TABLE, label: t("Structure"), ..Default::default() }, phai_ui::popup::Item { name: "new_table", id: ID_NEW_TABLE, label: t("New Table..."), ..Default::default() }, phai_ui::popup::Item { name: "drop_table", id: ID_DROP_TABLE, label: t("Delete Table..."), ..Default::default() }, phai_ui::popup::Item::separator(), phai_ui::popup::Item { name: "script_table", label: t("Script Table as"), items: vec![phai_ui::popup::Item { name: "script_create", id: ID_SCRIPT_CREATE, label: t("CREATE To New Query"), ..Default::default() }, phai_ui::popup::Item { name: "script_drop", id: ID_SCRIPT_DROP, label: t("DROP To New Query"), ..Default::default() }, phai_ui::popup::Item { name: "script_drop_create", id: ID_SCRIPT_DROP_CREATE, label: t("DROP And CREATE To New Query"), ..Default::default() }, phai_ui::popup::Item::separator(), phai_ui::popup::Item { name: "script_select", id: ID_SCRIPT_SELECT, label: t("SELECT To New Query"), ..Default::default() }, phai_ui::popup::Item { name: "script_insert", id: ID_SCRIPT_INSERT, label: t("INSERT To New Query"), ..Default::default() }, phai_ui::popup::Item { name: "script_update", id: ID_SCRIPT_UPDATE, label: t("UPDATE To New Query"), ..Default::default() }, phai_ui::popup::Item { name: "script_delete", id: ID_SCRIPT_DELETE, label: t("DELETE To New Query"), ..Default::default() }], ..Default::default() }, phai_ui::popup::Item { name: "script_part", id: ID_SCRIPT_PART, label: t("Script as CREATE To New Query"), ..Default::default() }, phai_ui::popup::Item { name: "drop_part", id: ID_DROP_PART, label: t("Delete..."), ..Default::default() }, phai_ui::popup::Item::separator(), phai_ui::popup::Item { name: "database_diagram", id: ID_DATABASE_DIAGRAM, label: t("Database Diagram"), ..Default::default() }, phai_ui::popup::Item { name: "run_sql_file", id: ID_RUN_SQL_FILE, label: t("Run SQL File..."), ..Default::default() }, phai_ui::popup::Item { name: "export_sql", id: ID_EXPORT_SQL, label: t("Export as SQL..."), ..Default::default() }, phai_ui::popup::Item { name: "back_up", id: ID_BACK_UP, label: t("Back Up..."), ..Default::default() }, phai_ui::popup::Item { name: "restore_database", id: ID_RESTORE_DATABASE, label: t("Restore..."), ..Default::default() }, phai_ui::popup::Item { name: "key_slots", id: ID_KEY_SLOTS, label: t("Key Slots..."), ..Default::default() }, phai_ui::popup::Item::separator(), phai_ui::popup::Item { name: "refresh", id: ID_REFRESH, label: t("Refresh"), ..Default::default() }, phai_ui::popup::Item { name: "remove_connection", id: ID_REMOVE_CONNECTION, label: t("Remove Connection"), ..Default::default() }]);
                return LRESULT(0);
            }
            if from == host.ui.browse.hwnd().0 as isize {
                phai_ui::popup::show(hwnd, x, y, &vec![phai_ui::popup::Item { name: "edit_rows", id: ID_EDIT_ROWS, label: t("Edit Rows"), ..Default::default() }, phai_ui::popup::Item { name: "select_rows", id: ID_SELECT_ROWS, label: t("Open in a Query"), ..Default::default() }, phai_ui::popup::Item { name: "export_page_csv", id: ID_EXPORT_PAGE_CSV, label: t("Export This Page to CSV..."), ..Default::default() }, phai_ui::popup::Item::separator(), phai_ui::popup::Item { name: "refresh", id: ID_REFRESH, label: t("Refresh"), ..Default::default() }]);
                return LRESULT(0);
            }
            if from == host.ui.db_tables.hwnd().0 as isize {
                phai_ui::popup::show(hwnd, x, y, &vec![phai_ui::popup::Item { name: "db_table_browse", id: ID_DB_TABLE_BROWSE, label: t("Browse"), ..Default::default() }, phai_ui::popup::Item { name: "db_table_structure", id: ID_DB_TABLE_STRUCTURE, label: t("Structure"), ..Default::default() }, phai_ui::popup::Item { name: "db_table_search", id: ID_DB_TABLE_SEARCH, label: t("Search"), ..Default::default() }, phai_ui::popup::Item { name: "db_table_insert", id: ID_DB_TABLE_INSERT, label: t("Insert"), ..Default::default() }, phai_ui::popup::Item::separator(), phai_ui::popup::Item { name: "db_table_empty", id: ID_DB_TABLE_EMPTY, label: t("Empty the Table..."), ..Default::default() }, phai_ui::popup::Item { name: "db_table_drop", id: ID_DB_TABLE_DROP, label: t("Delete the Table..."), ..Default::default() }]);
                return LRESULT(0);
            }
            win::def(hwnd, msg, w, l)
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
        phai_ui::events::WM_EVENT => {
            let Host { ui, events, .. } = host;
            match phai_ui::events::decode(w) {
                (CONTROL_BROWSE, phai_ui::events::PAGE_CHANGED) => events.browse_page_changed(ui),
                (CONTROL_SQL_FIELDS, phai_ui::events::DOUBLE_CLICK) => events.sql_field_chosen(ui),
                (CONTROL_DB_TABLES, phai_ui::events::DOUBLE_CLICK) => events.open_db_table_clicked(ui),
                (CONTROL_FC_VALUES, phai_ui::events::PAGE_CHANGED) => events.values_page_changed(ui),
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
            phai_ui::popup::forget(hwnd);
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
