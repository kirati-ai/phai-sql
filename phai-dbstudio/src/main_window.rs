//! MainWindow, laid out as phpMyAdmin lays out a database: the explorer down the left - each
//! connection, its databases (a file has one), their tables and views, with a right-click menu -
//! and on the right a strip with what is chosen and tabs:
//! - **Browse**: the rows, a page at a time (« ‹ › », rows per page), filtered on the page;
//! - **Structure**: the fields, then the indexes and foreign keys; Change Structure opens the
//!   Table Designer;
//! - **SQL**: a query on the database, run here;
//! - **Search**: query by example - an operator and a value a column, every value a parameter;
//! - **Insert**: a value a column, Go adds the row;
//! - **Export**: the table (or, a database chosen, the whole database) as SQL or CSV;
//! - **Import**: a CSV into the table, in one transaction, or a SQL file run;
//! - **Operations**: rename, copy, check, optimize, empty, delete.
//!
//! A database chosen shows the database's own tabs instead: Structure (its tables), SQL, Export,
//! Import, Users (a server's accounts, or a file's key slots), Encryption, Operations.
//! File > Add Connection opens ConnectDialog. The window itself is in main_window_ui.rs, which
//! Phai Studio writes from main_window.phf.

use crate::connect_dialog::ConnectDialog;
use crate::connect_dialog_ui::ConnectDialogUi;
use crate::key_slots_window::KeySlotsWindow;
use crate::key_slots_window_ui::KeySlotsWindowUi;
use crate::main_window_ui::{MainWindowEvents, MainWindowUi};
use crate::query_window::QueryWindow;
use crate::query_window_ui::{QueryWindowEvents, QueryWindowUi};
use crate::table_data::TableData;
use crate::table_data_ui::TableDataUi;
use crate::table_designer::TableDesigner;
use crate::table_designer_ui::TableDesignerUi;
use crate::user_dialog::UserDialog;
use crate::user_dialog_ui::UserDialogUi;
use phai_data::schema::TableDef;
use phai_data::{Connection, Kind};
use phai_ui::ctl::Node;
use phai_ui::form::DialogResult;
use phai_ui::grid::Editor;
use phai_ui::prelude::*;

/// The tabs, in the form's order.
const BROWSE: usize = 0;
const STRUCTURE: usize = 1;
const SQL_TAB: usize = 2;

/// The explorer's least width, design pixels: the bar can't be dragged further left.
const SIDEBAR_LEAST: i32 = 150;

/// What a node of the explorer stands for.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Item {
    /// The connection at this place in `connections`.
    Connection(usize),
    /// A database of a connection (a file's one is its connection's node).
    Database(usize, String),
    /// A table or view: its connection, database, name, and whether it is a view.
    Table(usize, String, String, bool),
    /// A field of a table: its connection, database, table, and whether the table is a view.
    Field(usize, String, String, bool),
    /// What is under a table below its fields, as SSMS's folders: its connection, database,
    /// table, whether the table is a view, and which part.
    Part(usize, String, String, bool, Part),
    /// A message where a branch could not be read.
    Message(usize),
}

/// A table's indexes and triggers in the explorer: their folders, and each by name.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Part {
    Indexes,
    Index(String),
    Triggers,
    Trigger(String),
}

impl Item {
    fn connection(&self) -> usize {
        match self {
            Item::Connection(i) | Item::Database(i, _) | Item::Table(i, ..) | Item::Field(i, ..) | Item::Part(i, ..) | Item::Message(i) => *i,
        }
    }
}

/// The table the right pane shows.
#[derive(Clone)]
struct Shown {
    i: usize,
    db: String,
    table: String,
    view: bool,
    def: TableDef,
}

#[derive(Default)]
pub struct MainWindow {
    connections: Vec<Connection>,
    /// How many at the front were named on the command line: this run's only, not remembered.
    temporary: usize,
    /// Each node and what it stands for.
    nodes: Vec<(isize, Item)>,
    /// The table on the right; `None` when a database (or nothing) is chosen.
    shown: Option<Shown>,
    /// The field the Change tab shows, by name (a field chosen in the explorer).
    field: Option<String>,
    /// The accounts the Users tab lists (a server's), in its order.
    accounts: Vec<crate::accounts::Account>,
    /// The key slots the Users tab lists (a file's), by name.
    slot_names: Vec<String>,
    /// The table's rows (Browse's grid pages them).
    total: usize,
    /// The Structure tab's grids being filled: their change events are not the person's.
    filling: bool,
    /// The field's distinct values (the Values grid pages them).
    values_total: usize,
    /// The SQL boxes' words by (connection, database), read once (`words_for`).
    words: Vec<((usize, String), crate::sql_words::Words)>,
    /// The last script's results on the table's SQL tab, and on the database's.
    sql_batch: phai_data::Batch,
    db_sql_batch: phai_data::Batch,
}

impl MainWindow {
    fn item(&self, n: Node) -> Option<&Item> {
        self.nodes.iter().find(|(h, _)| *h == n.0).map(|(_, i)| i)
    }

    fn chosen(&self, ui: &MainWindowUi) -> Option<Item> {
        ui.explorer.selected_node().and_then(|n| self.item(n)).cloned()
    }

    /// The table chosen - or the table of the field chosen: connection, database, name, view.
    fn chosen_table(&self, ui: &MainWindowUi) -> Option<(usize, String, String, bool)> {
        match self.chosen(ui)? {
            Item::Table(i, db, t, v) | Item::Field(i, db, t, v) | Item::Part(i, db, t, v, _) => Some((i, db, t, v)),
            _ => None,
        }
    }

    /// The explorer made again from `connections`, drawn once when it is all there; `select`
    /// chosen again when it is still there.
    fn fill(&mut self, ui: &MainWindowUi, select: Option<&Item>) {
        // Tables may have come or gone: the SQL boxes' words are read again when next wanted.
        self.words.clear();
        ui.explorer.suspend_layout();
        ui.explorer.nodes_clear();
        self.nodes.clear();
        for (i, s) in self.connections.iter().enumerate() {
            // The pictures, in the form's `icons` order: a file, a server, a database, a table, a
            // view, a field, a key, a folder, an index, a trigger.
            let top = ui.explorer.nodes_add_with_icon(&crate::source::label(s), if s.kind == Kind::Sqlite { 0 } else { 1 });
            self.nodes.push((top.0, Item::Connection(i)));
            let databases = match s.databases() {
                Ok(d) => d,
                Err(e) => {
                    let n = ui.explorer.nodes_add_under(top, &e);
                    self.nodes.push((n.0, Item::Message(i)));
                    continue;
                }
            };
            let file = s.kind == Kind::Sqlite;
            for db in databases {
                // A file's one database is not shown as a level of its own.
                let under = if file {
                    top
                } else {
                    let n = ui.explorer.nodes_add_under_with_icon(top, &db, 2);
                    self.nodes.push((n.0, Item::Database(i, db.clone())));
                    n
                };
                match s.tables(&db) {
                    Ok(tables) => {
                        for (name, view) in tables {
                            let label = if view { format!("{name} ({})", t("view")) } else { name.clone() };
                            let n = ui.explorer.nodes_add_under_with_icon(under, &label, if view { 4 } else { 3 });
                            // Its fields under it, a key for the primary key's (folded until opened).
                            if let Ok(d) = s.table_def(&db, &name) {
                                for col in &d.columns {
                                    let f = ui.explorer.nodes_add_under_with_icon(n, &format!("{}  {}", col.name, col.ty.to_lowercase()), if col.pk { 6 } else { 5 });
                                    self.nodes.push((f.0, Item::Field(i, db.clone(), name.clone(), view)));
                                }
                                // Then its indexes and its triggers, each in a folder, as SSMS has them.
                                let part = |p: Part| Item::Part(i, db.clone(), name.clone(), view, p);
                                if !d.indexes.is_empty() {
                                    let g = ui.explorer.nodes_add_under_with_icon(n, &tf("Indexes ({0})", &[&d.indexes.len()]), 7);
                                    self.nodes.push((g.0, part(Part::Indexes)));
                                    for ix in &d.indexes {
                                        let how = if ix.unique { format!("{}, {}", ix.columns.join(", "), t("unique")) } else { ix.columns.join(", ") };
                                        let x = ui.explorer.nodes_add_under_with_icon(g, &format!("{}  ({how})", ix.name), 8);
                                        self.nodes.push((x.0, part(Part::Index(ix.name.clone()))));
                                    }
                                }
                                if let Some(tr) = s.triggers(&db, &name).ok().filter(|tr| !tr.is_empty()) {
                                    let g = ui.explorer.nodes_add_under_with_icon(n, &tf("Triggers ({0})", &[&tr.len()]), 7);
                                    self.nodes.push((g.0, part(Part::Triggers)));
                                    for x in tr {
                                        let h = ui.explorer.nodes_add_under_with_icon(g, &x.name, 9);
                                        self.nodes.push((h.0, part(Part::Trigger(x.name))));
                                    }
                                }
                            }
                            self.nodes.push((n.0, Item::Table(i, db.clone(), name, view)));
                        }
                    }
                    Err(e) => {
                        let n = ui.explorer.nodes_add_under(under, &e);
                        self.nodes.push((n.0, Item::Message(i)));
                    }
                }
                if !file {
                    ui.explorer.expand(under);
                }
            }
            ui.explorer.expand(top);
        }
        ui.explorer.resume_layout();
        match select.and_then(|want| self.nodes.iter().find(|(_, it)| it == want)).map(|(h, _)| Node(*h)) {
            Some(n) => ui.explorer.select(n),
            None => self.show_chosen(ui),
        }
        ui.status.set_part_text(1, &tf("{0} connection(s)", &[&self.connections.len()]));
    }

    /// The connections remembered for the next run (those named on the command line left out).
    fn remember(&self, ui: &MainWindowUi) {
        if let Err(e) = crate::saved::save(&self.connections[self.temporary..]) {
            ui.alert(&tf("The connections could not be remembered: {0}", &[&e]));
        }
    }

    /// The connection and database the chosen node is in.
    fn place(&self, ui: &MainWindowUi) -> Option<(usize, String)> {
        let item = self.chosen(ui)?;
        let i = item.connection();
        let db = match item {
            Item::Database(_, db) | Item::Table(_, db, ..) | Item::Field(_, db, ..) | Item::Part(_, db, ..) => db,
            _ if self.connections[i].kind == Kind::Sqlite => "main".to_string(),
            _ if !self.connections[i].database.is_empty() => self.connections[i].database.clone(),
            _ => return None,
        };
        Some((i, db))
    }

    /// A Query window on connection `i`'s `db`, `sql` in it; a window of its own, so several can
    /// be open beside this one.
    fn query(&mut self, ui: &MainWindowUi, i: usize, db: &str, sql: &str) {
        QueryWindowUi::show(ui.hwnd, QueryWindow::new(self.connections[i].clone(), db, sql));
    }

    /// The Key Slots window for connection `i` (a file); its password follows what was done there.
    fn slots(&mut self, ui: &MainWindowUi, i: usize) {
        if self.connections[i].kind != Kind::Sqlite {
            ui.alert(t("Key slots are for a phai-sql file; a server keeps its own users"));
            return;
        }
        if let (_, Some(w)) = KeySlotsWindowUi::show_dialog_for(ui.hwnd, KeySlotsWindow::new(self.connections[i].clone())) {
            if let Some(pw) = w.new_password {
                self.connections[i].password = pw;
                if i >= self.temporary {
                    self.remember(ui);
                }
                self.fill(ui, Some(&Item::Connection(i)));
            }
        }
    }

    /// The rows of `table` in a window of its own.
    fn rows(&mut self, ui: &MainWindowUi, i: usize, db: &str, table: &str, view: bool) {
        match TableData::new(self.connections[i].clone(), db, table, view) {
            Ok(d) => {
                TableDataUi::show(ui.hwnd, d);
            }
            Err(e) => ui.alert(&e),
        }
    }

    /// The Table Designer for `table` (`None`: a new one) in connection `i`'s `db`, until it is
    /// closed; the explorer read again when something was saved.
    fn design(&mut self, ui: &MainWindowUi, i: usize, db: &str, table: Option<&str>) {
        let designer = match TableDesigner::new(self.connections[i].clone(), db, table) {
            Ok(d) => d,
            Err(e) => {
                ui.alert(&e);
                return;
            }
        };
        if let (_, Some(d)) = TableDesignerUi::show_dialog_for(ui.hwnd, designer) {
            if d.saved {
                let keep = self.chosen(ui);
                self.fill(ui, keep.as_ref());
            }
        }
    }

    /// The explorer read again, the same node chosen.
    fn reload(&mut self, ui: &MainWindowUi) {
        let keep = self.chosen(ui);
        self.fill(ui, keep.as_ref());
    }

    /// The chosen table scripted by `how` into a new Query window.
    fn script_into_query(&mut self, ui: &MainWindowUi, how: fn(&Connection, &str, &str, bool) -> Result<String, String>) {
        let Some((i, db, name, view)) = self.chosen_table(ui) else {
            ui.alert(t("Choose a table first"));
            return;
        };
        match how(&self.connections[i], &db, &name, view) {
            Ok(sql) => self.query(ui, i, &db, &sql),
            Err(e) => ui.alert(&tf("Error: {0}", &[&e])),
        }
    }

    /// The index or trigger chosen: its connection, database, table and part.
    fn chosen_part(&self, ui: &MainWindowUi) -> Option<(usize, String, String, Part)> {
        match self.chosen(ui)? {
            Item::Part(i, db, table, _, p @ (Part::Index(_) | Part::Trigger(_))) => Some((i, db, table, p)),
            _ => None,
        }
    }

    /// The statement that makes the index or trigger chosen.
    fn part_script(&self, i: usize, db: &str, table: &str, part: &Part) -> Result<String, String> {
        let c = &self.connections[i];
        match part {
            Part::Index(name) => c.index_script(db, table, name),
            Part::Trigger(name) => c.triggers(db, table)?.into_iter().find(|x| &x.name == name).map(|x| x.sql).ok_or_else(|| tf("{0} is not there any more", &[name])),
            Part::Indexes | Part::Triggers => Err(t("Choose an index or a trigger first").to_string()),
        }
    }

    // ------------------------------------------------------------ the right pane

    /// The right pane for what the explorer has chosen: a table's tabs, or a database's tables.
    fn show_chosen(&mut self, ui: &MainWindowUi) {
        let chosen = self.chosen(ui);
        // A field chosen, as phpMyAdmin's tree opens a column: the column's own tabs - its change
        // form, and the values it holds.
        if let Some(Item::Field(i, db, table, view)) = chosen.clone() {
            let text = ui.explorer.selected_text().unwrap_or_default();
            let name = text.split("  ").next().unwrap_or("").to_string();
            self.show_field(ui, i, db, table, view, &name);
            return;
        }
        self.clear_details(ui);
        match chosen {
            Some(Item::Table(i, db, table, view)) => self.show_table(ui, i, db, table, view),
            // An index's: the table's Structure, where its indexes are.
            Some(Item::Part(i, db, table, view, part)) => {
                self.show_table(ui, i, db, table, view);
                if matches!(part, Part::Indexes | Part::Index(_)) {
                    ui.detail_tabs.select_tab(STRUCTURE);
                }
            }
            Some(Item::Database(..) | Item::Connection(_)) => {
                if let Some((i, db)) = self.place(ui) {
                    self.show_database(ui, i, &db);
                }
            }
            _ => {}
        }
    }

    fn clear_details(&mut self, ui: &MainWindowUi) {
        self.shown = None;
        self.total = 0;
        ui.details_title.set_text(t("Choose a table on the left"));
        ui.details_info.set_text("");
        for g in [ui.browse, ui.fields, ui.indexes, ui.fkeys, ui.search_form, ui.search_results, ui.insert_form] {
            g.rows_clear();
        }
        ui.filter.set_text("");
        ui.browse.set_total(0);
        ui.db_tables.rows_clear();
        for l in [ui.sql_result, ui.search_result, ui.insert_result, ui.export_result, ui.import_result, ui.operations_result, ui.db_sql_result, ui.db_export_result, ui.db_import_result, ui.db_operations_result] {
            l.set_text("");
        }
        ui.rename_to.set_text("");
        ui.copy_to.set_text("");
    }

    /// A database chosen: its tables in Browse, how many rows each has.
    fn show_database(&mut self, ui: &MainWindowUi, i: usize, db: &str) {
        let c = self.connections[i].clone();
        let title = if c.kind == Kind::Sqlite { crate::source::label(&c) } else { db.to_string() };
        ui.details_title.set_text(&title);
        let tables = c.tables(db).unwrap_or_default();
        let rows: Vec<Vec<String>> = tables
            .iter()
            .map(|(name, view)| {
                let n = c.query(Some(db), &format!("SELECT count(*) FROM {}", c.table_ref(db, name))).ok().and_then(|g| g.rows.first().and_then(|r| r.first().cloned())).unwrap_or_default();
                let d = c.table_def(db, name).ok();
                let fields = d.as_ref().map(|d| d.columns.len().to_string()).unwrap_or_default();
                let indexes = d.as_ref().map(|d| d.indexes.len().to_string()).unwrap_or_default();
                vec![name.clone(), if *view { t("view") } else { t("table") }.to_string(), n, fields, indexes]
            })
            .collect();
        ui.db_tables.fill(&rows);
        ui.details_info.set_text(&tf("{0} table(s)", &[&tables.len()]));
        self.words_for(i, db).give(ui.db_sql.hwnd());
        self.show_users(ui, i);
        self.show_encryption(ui, i);
        ui.show_tabs_detail_tabs(false);
        ui.show_tabs_field_tabs(false);
        ui.show_tabs_db_tabs(true);
    }

    /// Users: a server's accounts - or, for a file, the people its key slots let in.
    fn show_users(&mut self, ui: &MainWindowUi, i: usize) {
        let c = self.connections[i].clone();
        ui.users.rows_clear();
        self.accounts.clear();
        self.slot_names.clear();
        match c.kind {
            Kind::Sqlite => {
                ui.users.set_columns(&[(t("Person"), 220), (t("Opens it with"), 200), (t("Added"), 140)]);
                ui.edit_user.set_enabled(false);
                match crate::slots::state(&c.host, &c.password) {
                    Ok(crate::slots::State::Slots(list)) => {
                        ui.users_note.set_text(t("A file has no server accounts: who can open it is who has a key slot."));
                        let rows: Vec<Vec<String>> = list.iter().map(|s| vec![s.name.clone(), crate::key_slots_window::kind_word(s.kind).to_string(), crate::key_slots_window::day(s.created)]).collect();
                        self.slot_names = list.into_iter().map(|s| s.name).collect();
                        ui.users.fill(&rows);
                        ui.add_user.set_enabled(true);
                        ui.drop_user.set_enabled(true);
                    }
                    _ => {
                        ui.users_note.set_text(t("A file has no server accounts. Give each person a key: Encryption > Key Slots."));
                        ui.add_user.set_enabled(false);
                        ui.drop_user.set_enabled(false);
                    }
                }
            }
            Kind::MySql => {
                ui.users.set_columns(&[(t("User"), 180), (t("Connects from"), 220), (t("Rights"), 360)]);
                ui.users_note.set_text(t("The server's accounts: where each may connect from, and what it may do (GRANT)."));
                for b in [ui.add_user, ui.edit_user, ui.drop_user] {
                    b.set_enabled(true);
                }
                match crate::accounts::list(&c) {
                    Ok(list) => {
                        let rows: Vec<Vec<String>> = list.iter().map(|a| vec![a.user.clone(), t(a.place_words()).to_string(), a.rights_words()]).collect();
                        ui.users.fill(&rows);
                        self.accounts = list;
                    }
                    Err(e) => ui.users_note.set_text(&tf("The accounts could not be read: {0}", &[&e])),
                }
            }
            Kind::Postgres => {
                ui.users_note.set_text(t("PostgreSQL keeps roles, not MySQL's accounts: manage them with SQL (CREATE ROLE, GRANT)."));
                for b in [ui.add_user, ui.edit_user, ui.drop_user] {
                    b.set_enabled(false);
                }
            }
        }
    }

    /// Encryption: how the file is locked now, and what can be done.
    fn show_encryption(&mut self, ui: &MainWindowUi, i: usize) {
        let c = &self.connections[i];
        ui.enc_key.set_text("");
        ui.enc_again.set_text("");
        let file = c.kind == Kind::Sqlite;
        for b in [ui.enc_key, ui.enc_again] {
            b.set_enabled(file);
        }
        if !file {
            ui.enc_state.set_text(t("Encryption is for a phai-sql file: a server keeps its own files."));
            for b in [ui.enc_go, ui.enc_remove, ui.enc_slots] {
                b.set_enabled(false);
            }
            return;
        }
        let state = crate::slots::state(&c.host, &c.password);
        let (says, go, remove, can_key) = match &state {
            Ok(crate::slots::State::Plain) => (t("Not encrypted: anyone with the file reads it.").to_string(), t("Encrypt"), false, true),
            Ok(crate::slots::State::Password) => (t("Encrypted with one key.").to_string(), t("Change Key"), true, true),
            Ok(crate::slots::State::Slots(list)) => (tf("Encrypted, {0} key slot(s): each person opens it with their own password.", &[&list.len()]), t("Change Key"), true, false),
            Err(e) => (e.clone(), t("Encrypt"), false, false),
        };
        ui.enc_state.set_text(&says);
        ui.enc_go.set_text(go);
        ui.enc_go.set_enabled(can_key);
        ui.enc_key.set_enabled(can_key);
        ui.enc_again.set_enabled(can_key);
        ui.enc_remove.set_enabled(remove);
        ui.enc_slots.set_enabled(true);
        if !can_key && state.is_ok() {
            ui.enc_result.set_text(t("Its key is changed in Key Slots (Re-key)."));
        }
    }

    /// Connection `i`'s password is now `pw` (the file's new key, or none): remembered, and the
    /// explorer read again.
    fn new_key(&mut self, ui: &MainWindowUi, i: usize, pw: String) {
        crate::engine::forget(&self.connections[i].host);
        self.connections[i].password = pw;
        if i >= self.temporary {
            self.remember(ui);
        }
        self.fill(ui, Some(&Item::Connection(i)));
    }

    /// A table chosen: every tab filled for it.
    fn show_table(&mut self, ui: &MainWindowUi, i: usize, db: String, table: String, view: bool) {
        let c = self.connections[i].clone();
        let def = match c.table_def(&db, &table) {
            Ok(d) => d,
            Err(e) => {
                ui.status.set_part_text(0, &e);
                return;
            }
        };
        let kind = if view { t("view") } else { t("table") };
        ui.details_title.set_text(&format!("{table}  ({kind})"));
        ui.show_tabs_db_tabs(false);
        ui.show_tabs_field_tabs(false);
        ui.show_tabs_detail_tabs(true);
        self.field = None;
        // Structure: the design in grids edited in place, as the Table Designer's (a view's read
        // only: its fields come from its query).
        self.filling = true;
        for g in [ui.fields, ui.indexes, ui.fkeys] {
            g.set_read_only(view);
        }
        let tables: Vec<String> = c.tables(&db).unwrap_or_default().into_iter().filter(|(_, v)| !v).map(|(n, _)| n).collect();
        crate::design::set_editors(ui.fields, ui.fkeys, c.kind, &tables);
        crate::design::fill(ui.fields, ui.indexes, ui.fkeys, &def);
        self.filling = false;
        for b in [ui.s_add_column, ui.s_remove_column, ui.s_up, ui.s_down, ui.s_add_index, ui.s_remove_index, ui.s_add_fkey, ui.s_remove_fkey] {
            b.set_enabled(!view);
        }
        // SQL, as phpMyAdmin starts it: SELECT * of the table, its fields beside the box. A view
        // takes no INSERT, UPDATE or DELETE.
        ui.sql.set_text(&phai_data::sqltext::select_all(&c.table_ref(&db, &table)));
        // A file has one database (SQLite's "main"): the table alone names it.
        let named = if c.kind == Kind::Sqlite { table.clone() } else { format!("{db}.{table}") };
        ui.sql_title.set_text(&tf("Run SQL query/queries on {0} {1}:", &[&kind, &named]));
        self.words_for(i, &db).give(ui.sql.hwnd());
        ui.sql_fields.items_clear();
        for col in &def.columns {
            ui.sql_fields.items_add(&col.name);
        }
        for b in [ui.sql_insert, ui.sql_update, ui.sql_delete] {
            b.set_enabled(!view);
        }
        // Search and Insert: a row a column.
        ui.search_form.fill(&def.columns.iter().map(|col| vec![col.name.clone(), col.ty.clone(), String::new(), String::new()]).collect::<Vec<_>>());
        let mut op = ui.search_form.column(2);
        op.editor = Editor::Combo(std::iter::once(String::new()).chain(crate::search::OPERATORS.iter().map(|s| s.to_string())).collect());
        ui.search_form.set_column(2, op);
        for col in [0, 1] {
            let mut ro = ui.search_form.column(col);
            ro.read_only = true;
            ui.search_form.set_column(col, ro);
        }
        ui.insert_form.fill(&def.columns.iter().map(|col| vec![col.name.clone(), col.ty.clone(), "0".into(), String::new()]).collect::<Vec<_>>());
        let mut null = ui.insert_form.column(2);
        null.editor = Editor::Check;
        ui.insert_form.set_column(2, null);
        for col in [0, 1] {
            let mut ro = ui.insert_form.column(col);
            ro.read_only = true;
            ui.insert_form.set_column(col, ro);
        }
        ui.rename_to.set_text(&table);
        ui.copy_to.set_text(&format!("{table}_copy"));
        // Browse.
        self.total = c.query(Some(&db), &format!("SELECT count(*) FROM {}", c.table_ref(&db, &table))).ok().and_then(|g| g.rows.first().and_then(|r| r.first()).and_then(|n| n.parse().ok())).unwrap_or(0);
        ui.details_info.set_text(&tf("{0} row(s) \u{00B7} {1} field(s) \u{00B7} {2} index(es)", &[&self.total, &def.columns.len(), &def.indexes.len()]));
        let headings: Vec<(&str, i32)> = def.columns.iter().map(|col| (col.name.as_str(), 140)).collect();
        ui.browse.set_columns(&headings);
        // A view, as phpMyAdmin shows one: read, searched, exported - not inserted into, imported
        // into, emptied, copied or renamed; its SQL tab holds its definition to change it.
        for b in [ui.insert_row, ui.import_csv, ui.rename_go, ui.copy_go, ui.empty_table] {
            b.set_enabled(!view);
        }
        if view {
            ui.insert_result.set_text(t("A view: read only - its rows come from its query"));
            ui.import_result.set_text(t("A view: read only - its rows come from its query"));
            ui.operations_result.set_text(t("A view: change its query on the SQL tab, or delete it"));
            if c.kind == Kind::Sqlite {
                if let Ok(g) = c.execute(None, "SELECT sql FROM sqlite_schema WHERE type = 'view' AND name = ?1", &[Some(table.clone())]) {
                    if let Some(sql) = g.rows.first().and_then(|r| r.first()) {
                        let text = format!("-- {}\nDROP VIEW {};\n{};", t("Change the query, then Go: the view is made again"), c.table_ref(&db, &table), sql);
                        ui.sql.set_text(&text.replace('\n', "\r\n"));
                    }
                }
            } else if let Ok(sql) = c.create_sql(&db, &table) {
                ui.sql.set_text(&sql.replace("CREATE ", "CREATE OR REPLACE ").replace('\n', "\r\n"));
            }
        }
        self.shown = Some(Shown { i, db, table, view, def });
        self.structure_say(ui);
        ui.browse.set_total(self.total);
        ui.browse.move_to_page(0);
        self.show_page(ui);
    }

    /// A field's tabs: its table read when it is another one, then the field's change form filled
    /// and its values counted.
    fn show_field(&mut self, ui: &MainWindowUi, i: usize, db: String, table: String, view: bool, name: &str) {
        if !self.shown.as_ref().is_some_and(|s| s.i == i && s.db == db && s.table == table) {
            self.clear_details(ui);
            self.show_table(ui, i, db.clone(), table.clone(), view);
        }
        let Some(s) = self.shown.clone() else { return };
        let Some(col) = s.def.columns.iter().find(|c| c.name == name).cloned() else { return };
        self.field = Some(name.to_string());
        let c = &self.connections[i];
        ui.details_title.set_text(&format!("{table}.{name}  ({})", t("field")));
        // The form, as the column is now.
        ui.fc_name.set_text(&col.name);
        ui.fc_type.items_clear();
        let mut types: Vec<String> = phai_data::schema::types_for(c.kind).iter().map(|x| x.to_string()).collect();
        if !types.iter().any(|x| x.eq_ignore_ascii_case(&col.ty)) {
            types.insert(0, col.ty.clone());
        }
        for x in &types {
            ui.fc_type.items_add(x);
        }
        ui.fc_type.set_selected_index(types.iter().position(|x| x.eq_ignore_ascii_case(&col.ty)));
        ui.fc_default.set_text(&col.default);
        ui.fc_null.set_checked(col.nullable);
        ui.fc_pk.set_checked(col.pk);
        ui.fc_auto.set_checked(col.auto);
        for w in [ui.fc_name.hwnd(), ui.fc_type.hwnd(), ui.fc_default.hwnd(), ui.fc_null.hwnd(), ui.fc_pk.hwnd(), ui.fc_auto.hwnd(), ui.fc_drop.hwnd()] {
            win_enable(w, !view);
        }
        ui.fc_result.set_text(if view { t("A view's fields come from its query: change it on the view's SQL tab") } else { "" });
        // Its values, the most frequent first, a page at a time.
        let q = c.q(name);
        let sql = format!("SELECT count(*) FROM (SELECT 1 AS one FROM {} GROUP BY {q}) AS v", c.table_ref(&s.db, &s.table));
        self.values_total = c.query(Some(&s.db), &sql).ok().and_then(|g| g.rows.first().and_then(|r| r.first()).and_then(|n| n.parse().ok())).unwrap_or(0);
        ui.fc_values.set_total(self.values_total);
        ui.fc_values.move_to_page(0);
        self.show_values(ui);
        ui.show_tabs_detail_tabs(false);
        ui.show_tabs_db_tabs(false);
        ui.show_tabs_field_tabs(true);
        self.field_form_changed(ui);
    }

    /// The table's design as the Change form says the field should be.
    fn field_design(&self, ui: &MainWindowUi) -> Option<(Shown, TableDef)> {
        let s = self.shown.clone()?;
        let name = self.field.clone()?;
        let mut d = s.def.clone();
        let col = d.columns.iter_mut().find(|c| c.name == name)?;
        col.name = ui.fc_name.text().trim().to_string();
        col.ty = ui.fc_type.selected_item().unwrap_or_else(|| col.ty.clone());
        col.default = ui.fc_default.text().trim().to_string();
        col.nullable = ui.fc_null.checked();
        col.pk = ui.fc_pk.checked();
        col.auto = ui.fc_auto.checked();
        Some((s, d))
    }

    /// The explorer read again and field `name` of `table` chosen.
    fn select_field(&mut self, ui: &MainWindowUi, i: usize, db: &str, table: &str, name: &str) {
        self.shown = None;
        self.fill(ui, Some(&Item::Table(i, db.to_string(), table.to_string(), false)));
        let node = self.nodes.iter().find(|(h, it)| matches!(it, Item::Field(ci, cdb, ct, _) if *ci == i && cdb == db && ct == table) && ui.explorer.node_text(Node(*h)).split("  ").next() == Some(name)).map(|(h, _)| Node(*h));
        if let Some(n) = node {
            ui.explorer.select(n);
        }
    }

    /// The Values tab's page: each value of the field and how many rows hold it, the most
    /// frequent first.
    fn show_values(&mut self, ui: &MainWindowUi) {
        let (Some(s), Some(name)) = (self.shown.clone(), self.field.clone()) else { return };
        let c = &self.connections[s.i];
        let per = ui.fc_values.page_size().max(1);
        let q = c.q(&name);
        let sql = format!("SELECT {q}, count(*) FROM {} GROUP BY {q} ORDER BY count(*) DESC, {q} LIMIT {per} OFFSET {}", c.table_ref(&s.db, &s.table), ui.fc_values.page() * per);
        match c.query(Some(&s.db), &sql) {
            Ok(g) => ui.fc_values.fill(&g.rows),
            Err(e) => ui.fc_result.set_text(&e),
        }
        ui.fc_values.set_total(self.values_total);
    }

    /// The Structure tab's design as its grids say.
    fn structure_design(&self, ui: &MainWindowUi) -> Option<(Shown, TableDef)> {
        let s = self.shown.clone()?;
        let d = crate::design::read(ui.fields, ui.indexes, ui.fkeys, &s.table, Some(&s.def));
        Some((s, d))
    }

    /// What the Structure tab's edits would run: the SQL under the grids, the line beside
    /// Execute and Cancel (under it). Execute when there is something to run; Cancel when
    /// anything was changed (a mistake too: Cancel is the way out of it).
    fn structure_say(&self, ui: &MainWindowUi) {
        let Some((s, d)) = self.structure_design(ui) else { return };
        if s.view {
            ui.s_status.set_text(t("A view's fields come from its query: change it on the view's SQL tab"));
            ui.s_sql.set_text("");
            ui.s_execute.set_enabled(false);
            ui.s_cancel.set_enabled(false);
            return;
        }
        let script = crate::design::script(&self.connections[s.i], &s.db, Some(&s.def), &d);
        ui.s_status.set_text(&crate::design::script_summary(&script));
        ui.s_sql.set_text(&crate::design::script_text(&script));
        let unchanged = matches!(&script, Ok(x) if x.is_empty());
        ui.s_execute.set_enabled(script.is_ok() && !unchanged);
        ui.s_cancel.set_enabled(!unchanged);
    }

    /// Table `name` of database `db` on connection `i` chosen in the explorer, its tab `tab` shown.
    fn open_table_tab(&mut self, ui: &MainWindowUi, i: usize, db: &str, name: &str, tab: usize) -> bool {
        let Some(n) = self.nodes.iter().find(|(_, it)| matches!(it, Item::Table(ci, cdb, cname, _) if *ci == i && cdb == db && cname == name)).map(|(h, _)| Node(*h)) else { return false };
        ui.explorer.select(n);
        if !self.shown.as_ref().is_some_and(|s| s.i == i && s.db == db && s.table == name) || self.field.is_some() {
            self.show_chosen(ui);
        }
        ui.detail_tabs.select_tab(tab);
        true
    }

    /// The table chosen in the database's Structure tab: its connection, database and name.
    fn db_table_row(&self, ui: &MainWindowUi) -> Option<(usize, String, String)> {
        let row = ui.db_tables.selected_row()?;
        let name = ui.db_tables.cell(row, 0);
        let (i, db) = self.place(ui)?;
        Some((i, db, name))
    }

    fn db_table_tab(&mut self, ui: &MainWindowUi, tab: usize) -> bool {
        match self.db_table_row(ui) {
            Some((i, db, name)) => self.open_table_tab(ui, i, &db, &name, tab),
            None => false,
        }
    }

    /// Browse: the rows of the page now (LIMIT and OFFSET, which every kind of database here
    /// takes), the filter applied to them.
    fn show_page(&mut self, ui: &MainWindowUi) {
        let Some(s) = self.shown.clone() else { return };
        let c = &self.connections[s.i];
        let per = ui.browse.page_size().max(1);
        let sql = format!("SELECT * FROM {} LIMIT {per} OFFSET {}", c.table_ref(&s.db, &s.table), ui.browse.page() * per);
        match c.query(Some(&s.db), &sql) {
            Ok(g) => {
                ui.browse.suspend_layout();
                ui.browse.fill(&g.rows);
                ui.browse.find(&ui.filter.text());
                ui.browse.resume_layout();
            }
            Err(e) => ui.status.set_part_text(0, &e),
        }
        ui.browse.set_total(self.total);
    }

    /// The table shown, or a word to the label that it needs one.
    fn need_table(&self, say: phai_ui::ctl::Label) -> Option<Shown> {
        if self.shown.is_none() {
            say.set_text(t("Choose a table on the left first"));
        }
        self.shown.clone()
    }

    /// The Operations label of the tabs shown: the table's, or the database's.
    fn operations_label(&self, ui: &MainWindowUi) -> phai_ui::ctl::Label {
        if self.shown.is_some() { ui.operations_result } else { ui.db_operations_result }
    }

    /// The plan the database chooses for `sql` (not run) shown in the SQL tab's results; what
    /// is wrong in `said` when there is none (a statement that is not a query, a mistake).
    fn plan_into(&mut self, ui: &MainWindowUi, sql: String, db_tab: bool, said: phai_ui::ctl::Label) {
        let Some((i, db)) = self.place(ui) else {
            said.set_text(t("Choose a connection or a database first"));
            return;
        };
        if sql.trim().is_empty() {
            return;
        }
        let c = self.connections[i].clone();
        match phai_ui::dialogs::wait_for(Some(ui.hwnd), t("Plan"), t("Running..."), move |_| c.plan(Some(&db), &sql)) {
            Some(Ok(steps)) => {
                Self::sql_area(ui, db_tab).show_plan(&steps);
                said.set_text(&tf("Plan: {0} step(s)", &[&steps.len()]));
            }
            Some(Err(e)) => said.set_text(&tf("Error: {0}", &[&e])),
            None => said.set_text(t("Cancelled")),
        }
    }

    /// Where a query ran, as History says it: the file, or the server and its database.
    fn place_label(&self, i: usize, db: &str) -> String {
        let c = &self.connections[i];
        if c.kind == Kind::Sqlite { crate::source::label(c) } else { format!("{} \u{00B7} {db}", crate::source::label(c)) }
    }

    /// History: the queries run before; the one chosen back in `sql_box`, or in a Query window.
    fn history_into(&mut self, ui: &MainWindowUi, sql_box: phai_ui::ctl::TextBox) {
        let (_, w) = crate::history_window_ui::HistoryWindowUi::show_dialog_for(ui.hwnd, crate::history_window::HistoryWindow::default());
        match w.and_then(|w| w.chosen) {
            Some(crate::history_window::Chosen::Use(sql)) => {
                sql_box.set_text(&sql);
                sql_box.focus();
            }
            Some(crate::history_window::Chosen::Query(sql)) => match self.place(ui) {
                Some((i, db)) => self.query(ui, i, &db, &sql),
                None => ui.alert(t("Choose a connection or a database first")),
            },
            None => {}
        }
    }

    /// Tools > Options taken by this window: the results' fonts and the grids' copy, Select Top's
    /// number in its menu, Browse's page; with `destination`, results to text or to the grid.
    fn apply_options(&self, ui: &MainWindowUi, destination: bool) {
        let o = crate::options::get();
        crate::options::apply_to_results(&[ui.sql_results, ui.db_sql_results, ui.search_results, ui.browse], &[ui.sql_text, ui.db_sql_text, ui.sql_messages, ui.db_sql_messages]);
        ui.set_item_text("select_rows", &tf("Select Top {0} Rows", &[&o.select_top]));
        ui.browse.set_page_size(o.browse_page);
        if destination {
            for db_tab in [false, true] {
                let area = Self::sql_area(ui, db_tab);
                area.as_text.set_checked(o.to_text);
                area.mode();
            }
        }
    }

    /// The table's SQL tab's results, or the database's.
    fn sql_area(ui: &MainWindowUi, db_tab: bool) -> crate::results::Area {
        if db_tab {
            crate::results::Area { grid: ui.db_sql_results, text: ui.db_sql_text, sets: ui.db_sql_sets, as_text: ui.db_sql_as_text, messages: ui.db_sql_messages }
        } else {
            crate::results::Area { grid: ui.sql_results, text: ui.sql_text, sets: ui.sql_sets, as_text: ui.sql_as_text, messages: ui.sql_messages }
        }
    }

    /// A script run on connection `i`'s `db`, waiting with a Cancel: each statement's result
    /// (the database's SQL tab's, or the table's), Messages, what it did in `said`. True when it
    /// changed something (the explorer is read again then).
    fn run_sql_into(&mut self, ui: &MainWindowUi, sql: String, db_tab: bool, said: phai_ui::ctl::Label) -> bool {
        let Some((i, db)) = self.place(ui) else {
            said.set_text(t("Choose a connection or a database first"));
            return false;
        };
        if sql.trim().is_empty() {
            return false;
        }
        let c = self.connections[i].clone();
        let began = std::time::Instant::now();
        let (sql_run, db_name) = (sql.clone(), db.clone());
        match phai_ui::dialogs::wait_for(Some(ui.hwnd), t("SQL"), t("Running..."), move |_| c.query_sets(Some(&db), &sql)) {
            Some(b) => {
                let took = began.elapsed().as_secs_f64();
                crate::options::done_sound();
                Self::sql_area(ui, db_tab).show(&b, took);
                said.set_text(&crate::results::summary(&b, took));
                crate::history::add(crate::history::Entry { when: crate::history::now(), place: self.place_label(i, &db_name), seconds: took, result: crate::results::summary(&b, took), sql: sql_run });
                let changed = crate::results::changed(&b);
                if db_tab {
                    self.db_sql_batch = b;
                } else {
                    self.sql_batch = b;
                }
                changed
            }
            None => {
                said.set_text(t("Cancelled"));
                false
            }
        }
    }

    /// The words the SQL boxes offer for database `db` of connection `i` - read once, kept until
    /// the explorer is read again (a change, Refresh).
    fn words_for(&mut self, i: usize, db: &str) -> crate::sql_words::Words {
        if let Some((_, w)) = self.words.iter().find(|(k, _)| k.0 == i && k.1 == db) {
            return w.clone();
        }
        let w = crate::sql_words::Words::of(&self.connections[i], db);
        self.words.push(((i, db.to_string()), w.clone()));
        w
    }

    /// The SQL tab's table as a statement names it, and its fields quoted - all of them, or only
    /// the ones chosen in the list.
    fn sql_names(&self, ui: &MainWindowUi, chosen: bool) -> Option<(String, Vec<String>)> {
        let s = self.shown.as_ref()?;
        let c = &self.connections[s.i];
        let rows: Vec<usize> = if chosen { ui.sql_fields.selected_indices() } else { (0..ui.sql_fields.items_count()).collect() };
        Some((c.table_ref(&s.db, &s.table), rows.into_iter().map(|r| c.q(&ui.sql_fields.item(r))).collect()))
    }

    /// The SQL box given `sql` (its lines as a box keeps them), the caret at its end.
    fn sql_say(&self, ui: &MainWindowUi, sql: &str) {
        let text = sql.replace("\r\n", "\n").replace('\n', "\r\n");
        ui.sql.set_text(&text);
        ui.sql.focus();
        ui.sql.select(text.encode_utf16().count(), 0);
    }

    /// Every table of the connection's databases (or of `db`), for a user to be granted.
    fn grantable(&self, c: &Connection, db: &str) -> Vec<(String, String)> {
        let dbs = if c.database.is_empty() { c.databases().unwrap_or_else(|_| vec![db.to_string()]) } else { vec![db.to_string()] };
        dbs.into_iter().flat_map(|d| c.tables(&d).unwrap_or_default().into_iter().filter(|(_, v)| !v).map(move |(t, _)| (d.clone(), t))).collect()
    }

    /// UserDialog shown; its statements run, the Users tab read again.
    fn run_account(&mut self, ui: &MainWindowUi, i: usize, dialog: UserDialog) {
        let (DialogResult::Ok, Some(d)) = UserDialogUi::show_dialog_for(ui.hwnd, dialog) else { return };
        let c = &self.connections[i];
        let mut done = 0;
        for st in &d.statements {
            if let Err(e) = c.query(None, st) {
                ui.users_note.set_text(&tf("Error: {0} ({1})", &[&e, st]));
                self.show_users(ui, i);
                return;
            }
            done += 1;
        }
        self.show_users(ui, i);
        ui.users_note.set_text(&tf("Done: {0} statement(s)", &[&done]));
    }

    /// After a change to the table: its tabs and the explorer read again.
    fn table_changed(&mut self, ui: &MainWindowUi) {
        let keep = self.chosen(ui);
        self.fill(ui, keep.as_ref());
    }
}

impl MainWindowEvents for MainWindow {
    /// A file named on the command line opens at once: `phai-dbstudio shop.phdb`. Only a file
    /// that is there: a name mistyped is said, not made into a new, empty file.
    fn loaded(&mut self, ui: &MainWindowUi) {
        // The explorer as wide as it was left.
        if let Some(d) = crate::saved::setting("sidebar").and_then(|v| v.parse::<i32>().ok()) {
            ui.panes.set_splitter_distance(d.max(SIDEBAR_LEAST));
        }
        let args: Vec<String> = std::env::args().collect();
        let mut missing = Vec::new();
        let mut i = 1;
        while i < args.len() {
            let a = &args[i];
            i += 1;
            if ["--select", "--design", "--page", "--query", "--rows", "--selftest", "--selftest-out", "--tab"].contains(&a.as_str()) {
                i += 1; // its value
            } else if !a.starts_with("--") {
                if std::path::Path::new(a).is_file() {
                    self.connections.push(crate::source::file(a, None));
                } else {
                    missing.push(a.clone());
                }
            }
        }
        self.temporary = self.connections.len();
        self.connections.extend(crate::saved::load());
        self.apply_options(ui, true);
        self.fill(ui, None);
        if !missing.is_empty() {
            ui.status.set_part_text(0, &tf("No such file: {0}", &[&missing.join(", ")]));
        }
        // `--select <table>` (and `--tab N`): that table chosen, for a picture of it.
        if let Some(want) = args.iter().position(|a| a == "--select").and_then(|i| args.get(i + 1)) {
            // `--select .`: the first connection (a database's tabs).
            // `--select table.field`: that field.
            let field = want.split_once('.').filter(|_| want != ".");
            let found = if want == "." {
                self.nodes.iter().find(|(_, it)| matches!(it, Item::Connection(_)))
            } else if let Some((tb, fd)) = field {
                self.nodes.iter().find(|(h, it)| matches!(it, Item::Field(_, _, name, _) if name == tb) && ui.explorer.node_text(Node(*h)).split("  ").next() == Some(fd))
            } else {
                self.nodes.iter().find(|(_, it)| matches!(it, Item::Table(_, _, name, _) if name == want))
            };
            if let Some(n) = found.map(|(h, _)| Node(*h)) {
                ui.explorer.select(n);
                self.show_chosen(ui);
            }
        }
        if let Some(tab) = args.iter().position(|a| a == "--tab").and_then(|i| args.get(i + 1)).and_then(|n| n.parse().ok()) {
            if self.shown.is_some() {
                ui.detail_tabs.select_tab(tab);
            } else {
                ui.db_tabs.select_tab(tab);
            }
        }
        // `--query <sql>`: a Query window with it, run at once - for a picture of it.
        if let Some(sql) = args.iter().position(|a| a == "--query").and_then(|i| args.get(i + 1)).cloned() {
            if !self.connections.is_empty() {
                let w = QueryWindowUi::show(ui.hwnd, QueryWindow::new(self.connections[0].clone(), "main", &sql));
                QueryWindowUi::begin_invoke(phai_ui::invoke::Invoker::new(w), |me: &mut QueryWindow, ui| me.run(ui));
            }
        }
        // `--keys`: the Key Slots window of the first file, for a picture of it.
        if args.iter().any(|a| a == "--keys") && !self.connections.is_empty() {
            MainWindowUi::begin_invoke(ui.invoker(), |me: &mut MainWindow, ui| me.slots(ui, 0));
        }
        // `--rows <table>`: its rows, for a picture of them.
        if let Some(table) = args.iter().position(|a| a == "--rows").and_then(|i| args.get(i + 1)).cloned() {
            if !self.connections.is_empty() {
                self.rows(ui, 0, "main", &table, false);
            }
        }
        // `--design <table>` / `--new-table`: the Table Designer once the window is up.
        let want = args.iter().position(|a| a == "--design").and_then(|i| args.get(i + 1)).cloned();
        if !self.connections.is_empty() && (want.is_some() || args.iter().any(|a| a == "--new-table")) {
            MainWindowUi::begin_invoke(ui.invoker(), move |me: &mut MainWindow, ui| me.design(ui, 0, "main", want.as_deref()));
        }
    }

    fn add_connection(&mut self, ui: &MainWindowUi) {
        if let (DialogResult::Ok, Some(ConnectDialog { chosen: Some(s) })) = ConnectDialogUi::show_dialog_for(ui.hwnd, ConnectDialog::default()) {
            self.connections.push(s);
            self.remember(ui);
            self.fill(ui, None);
        }
    }

    fn remove_connection(&mut self, ui: &MainWindowUi) {
        let Some(i) = self.chosen(ui).map(|it| it.connection()) else { return };
        if ui.confirm(&tf("Remove {0} from the list?", &[&crate::source::label(&self.connections[i])])) {
            self.connections.remove(i);
            if i < self.temporary {
                self.temporary -= 1;
            } else {
                self.remember(ui);
            }
            self.fill(ui, None);
        }
    }

    /// Who can open the chosen file: its key slots.
    fn key_slots(&mut self, ui: &MainWindowUi) {
        let Some(i) = self.chosen(ui).map(|it| it.connection()) else {
            ui.alert(t("Choose a file first"));
            return;
        };
        self.slots(ui, i);
    }

    /// A .sql file run against the chosen database, all of it.
    fn run_sql_file(&mut self, ui: &MainWindowUi) {
        let Some((i, db)) = self.place(ui) else {
            ui.alert(t("Choose a connection or a database first"));
            return;
        };
        let Some(p) = ui.open_file("SQL files|*.sql|All files|*.*") else { return };
        let script = match std::fs::read_to_string(&p) {
            Ok(s) => s,
            Err(e) => {
                ui.alert(&e.to_string());
                return;
            }
        };
        let name = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        if !ui.confirm(&tf("Run {0} against {1}?", &[&name, &crate::source::label(&self.connections[i])])) {
            return;
        }
        let c = self.connections[i].clone();
        match phai_ui::dialogs::wait_for(Some(ui.hwnd), t("Run SQL File"), t("Running..."), move |_| c.query(Some(&db), &script)) {
            Some(Ok(g)) => {
                let said = tf("{0}: {1}", &[&name, &crate::query_window::summary(&g)]);
                self.reload(ui);
                ui.import_result.set_text(&said);
                ui.db_import_result.set_text(&said);
                ui.status.set_part_text(0, &said);
            }
            Some(Err(e)) => ui.alert(&tf("Error: {0}", &[&e])),
            None => {}
        }
    }

    /// The chosen database as a SQL script that makes it again.
    fn export_sql(&mut self, ui: &MainWindowUi) {
        let Some((i, db)) = self.place(ui) else {
            ui.alert(t("Choose a connection or a database first"));
            return;
        };
        let c = self.connections[i].clone();
        let stem = if c.kind == Kind::Sqlite { std::path::Path::new(&c.host).file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default() } else { db.clone() };
        let Some(p) = ui.save_file("SQL files|*.sql", &format!("{stem}.sql")) else { return };
        match phai_ui::dialogs::wait_for(Some(ui.hwnd), t("Export as SQL"), t("Writing..."), move |_| crate::dump::dump(&c, &db).and_then(|s| std::fs::write(&p, s).map_err(|e| e.to_string()).map(|_| p))) {
            Some(Ok(p)) => {
                let said = tf("Saved {0}", &[&p.display()]);
                ui.export_result.set_text(&said);
                ui.db_export_result.set_text(&said);
                ui.status.set_part_text(0, &said);
            }
            Some(Err(e)) => ui.alert(&tf("Error: {0}", &[&e])),
            None => {}
        }
    }

    fn exit(&mut self, ui: &MainWindowUi) {
        ui.close();
    }

    fn refresh(&mut self, ui: &MainWindowUi) {
        self.reload(ui);
    }

    fn new_table(&mut self, ui: &MainWindowUi) {
        match self.place(ui) {
            Some((i, db)) => self.design(ui, i, &db, None),
            None => ui.alert(t("Choose a connection or a database first")),
        }
    }

    fn design_table(&mut self, ui: &MainWindowUi) {
        match self.chosen_table(ui) {
            Some((i, db, name, false)) => {
                self.open_table_tab(ui, i, &db, &name, STRUCTURE);
            }
            Some((_, _, _, true)) => ui.alert(t("A view is not designed here: it is a query")),
            _ => ui.alert(t("Choose a table first")),
        }
    }

    fn new_query(&mut self, ui: &MainWindowUi) {
        match self.place(ui) {
            Some((i, db)) => self.query(ui, i, &db, ""),
            None => ui.alert(t("Choose a connection or a database first")),
        }
    }

    fn edit_rows(&mut self, ui: &MainWindowUi) {
        let Some((i, db, name, view)) = self.chosen_table(ui) else {
            ui.alert(t("Choose a table first"));
            return;
        };
        self.rows(ui, i, &db, &name, view);
    }

    fn select_rows(&mut self, ui: &MainWindowUi) {
        let Some((i, db, name, _)) = self.chosen_table(ui) else {
            ui.alert(t("Choose a table first"));
            return;
        };
        let c = &self.connections[i];
        let sql = format!("SELECT * FROM {} LIMIT {}", c.table_ref(&db, &name), crate::options::get().select_top);
        self.query(ui, i, &db, &sql);
    }

    fn drop_table(&mut self, ui: &MainWindowUi) {
        let Some((i, db, name, view)) = self.chosen_table(ui) else {
            ui.alert(t("Choose a table first"));
            return;
        };
        let c = &self.connections[i];
        let what = if view { "VIEW" } else { "TABLE" };
        if !ui.confirm(&tf("Delete {0} and every row in it? This cannot be undone.", &[&name])) {
            return;
        }
        match c.query(Some(&db), &format!("DROP {what} {}", c.table_ref(&db, &name))) {
            Ok(_) => self.fill(ui, Some(&Item::Connection(i))),
            Err(e) => ui.alert(&e),
        }
    }

    fn browse_table(&mut self, ui: &MainWindowUi) {
        ui.detail_tabs.select_tab(BROWSE);
    }

    /// File > Back Up...: the chosen file copied as it is now into a backup (its key slots with
    /// it), and the copy checked (backup.rs).
    fn back_up(&mut self, ui: &MainWindowUi) {
        let Some((i, _)) = self.place(ui) else {
            ui.alert(t("Choose a connection or a database first"));
            return;
        };
        let c = self.connections[i].clone();
        if let Some(why) = crate::backup::refused(&c) {
            ui.alert(&why);
            return;
        }
        let Some(p) = ui.save_file("Backups|*.bak|All files|*.*", &crate::backup::backup_name(&c.host)) else { return };
        let to = p.clone();
        match phai_ui::dialogs::wait_for(Some(ui.hwnd), t("Back Up"), t("Backing up..."), move |_| crate::backup::back_up(&c, &to)) {
            Some(Ok(n)) => ui.status.set_part_text(0, &tf("Backed up to {0} ({1} table(s), checked)", &[&p.display(), &n])),
            Some(Err(e)) => ui.alert(&tf("Error: {0}", &[&e])),
            None => {}
        }
    }

    /// File > Restore...: the chosen file made again from a backup, once the person says so; the
    /// file as it was kept beside it.
    fn restore_database(&mut self, ui: &MainWindowUi) {
        let Some((i, _)) = self.place(ui) else {
            ui.alert(t("Choose a connection or a database first"));
            return;
        };
        let c = self.connections[i].clone();
        if let Some(why) = crate::backup::refused(&c) {
            ui.alert(&why);
            return;
        }
        let Some(from) = ui.open_file("Backups|*.bak|phai-sql files|*.phdb;*.db;*.sqlite|All files|*.*") else { return };
        let name = crate::source::label(&c);
        if !ui.confirm(&tf("Restore {0} from {1}? What is in it now is replaced; the file as it is now is kept beside it.", &[&name, &from.display()])) {
            return;
        }
        let shown = from.clone();
        match phai_ui::dialogs::wait_for(Some(ui.hwnd), t("Restore"), t("Restoring..."), move |_| crate::backup::restore(&c, &from)) {
            Some(Ok(kept)) => {
                self.fill(ui, Some(&Item::Connection(i)));
                let kept = kept.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                ui.status.set_part_text(0, &tf("Restored {0} from {1}; the file as it was is kept as {2}", &[&name, &shown.display(), &kept]));
            }
            Some(Err(e)) => ui.alert(&tf("Error: {0}", &[&e])),
            None => {}
        }
    }

    /// View > Database Diagram (Ctrl+G): the chosen database's tables and their foreign keys, in
    /// a window of its own.
    /// Tools > Options: the settings changed there kept and taken at once - the language
    /// (menus, tabs and the explorer in it again), fonts, the rest as options.rs says.
    fn options(&mut self, ui: &MainWindowUi) {
        let was = crate::options::get();
        let (_, w) = crate::options_window_ui::OptionsWindowUi::show_dialog_for(ui.hwnd, crate::options_window::OptionsWindow::new(was.clone()));
        let Some(o) = w.and_then(|w| w.chosen) else { return };
        crate::options::set(o.clone());
        // The menus made again in the new language or theme, the window repainted in it.
        if o.thai != was.thai || o.dark() != was.dark() || o.colors != was.colors {
            ui.relabel();
            phai_ui::win::retheme(ui.hwnd);
        }
        if o.thai != was.thai {
            let keep = self.chosen(ui);
            self.fill(ui, keep.as_ref());
        }
        self.apply_options(ui, o.to_text != was.to_text);
        ui.status.set_part_text(0, t("Options saved"));
    }

    /// Help > SQL Lessons (F1): SQL taught on a practice shop, in a window of its own.
    fn sql_lessons(&mut self, ui: &MainWindowUi) {
        crate::lessons_window_ui::LessonsWindowUi::show(ui.hwnd, crate::lessons_window::LessonsWindow::default());
    }

    /// Help > About, as PhaiDesk's: a Windows message box with the program, its version, what
    /// it is, who makes it.
    fn about(&mut self, ui: &MainWindowUi) {
        phai_ui::form::message_box(ui.hwnd, &about_text(), t("About Phai Database Studio"), phai_ui::form::MessageBoxButtons::Ok, phai_ui::form::MessageBoxIcon::Information);
    }

    fn database_diagram(&mut self, ui: &MainWindowUi) {
        let Some((i, db)) = self.place(ui) else {
            ui.alert(t("Choose a connection or a database first"));
            return;
        };
        let (c, read_db) = (self.connections[i].clone(), db.clone());
        match phai_ui::dialogs::wait_for(Some(ui.hwnd), t("Database Diagram"), t("Reading the tables..."), move |_| crate::diagram::Diagram::read(&c, &read_db)) {
            Some(Ok(d)) => {
                crate::diagram_window_ui::DiagramWindowUi::show(ui.hwnd, crate::diagram_window::DiagramWindow::new(&self.place_label(i, &db), d));
            }
            Some(Err(e)) => ui.alert(&tf("Error: {0}", &[&e])),
            None => {}
        }
    }

    // ------------------------------------------------------------ Script Table as

    /// What the explorer's menu offers for the node chosen: Script Table as for a table (or what
    /// is under one), Script as CREATE and Delete for an index or a trigger.
    fn explorer_menu_opening(&mut self, ui: &MainWindowUi) {
        let table = self.chosen_table(ui).is_some();
        let part = self.chosen_part(ui).is_some();
        ui.set_menu_item_visible("script_table", table);
        ui.set_menu_item_visible("script_part", part);
        ui.set_menu_item_visible("drop_part", part);
    }

    fn script_create(&mut self, ui: &MainWindowUi) {
        self.script_into_query(ui, |c, db, t, v| c.create_script(db, t, v));
    }

    fn script_drop(&mut self, ui: &MainWindowUi) {
        self.script_into_query(ui, |c, db, t, v| Ok(c.drop_script(db, t, v)));
    }

    fn script_drop_create(&mut self, ui: &MainWindowUi) {
        self.script_into_query(ui, |c, db, t, v| c.drop_create_script(db, t, v));
    }

    fn script_select(&mut self, ui: &MainWindowUi) {
        self.script_into_query(ui, |c, db, t, _| c.select_script(db, t));
    }

    fn script_insert(&mut self, ui: &MainWindowUi) {
        self.script_into_query(ui, |c, db, t, _| c.insert_script(db, t));
    }

    fn script_update(&mut self, ui: &MainWindowUi) {
        self.script_into_query(ui, |c, db, t, _| c.update_script(db, t));
    }

    fn script_delete(&mut self, ui: &MainWindowUi) {
        self.script_into_query(ui, |c, db, t, _| Ok(c.delete_script(db, t)));
    }

    /// Script as CREATE: the index's or trigger's statement in a new Query window.
    fn script_part(&mut self, ui: &MainWindowUi) {
        let Some((i, db, table, part)) = self.chosen_part(ui) else { return };
        match self.part_script(i, &db, &table, &part) {
            Ok(sql) => self.query(ui, i, &db, &(sql + "\n")),
            Err(e) => ui.alert(&tf("Error: {0}", &[&e])),
        }
    }

    /// The index or trigger chosen dropped, once the person says so; its table chosen after.
    fn drop_part(&mut self, ui: &MainWindowUi) {
        let Some((i, db, table, part)) = self.chosen_part(ui) else { return };
        let c = self.connections[i].clone();
        let (sql, name) = match &part {
            Part::Index(n) => (c.drop_index_script(&db, &table, n), n.clone()),
            Part::Trigger(n) => (c.drop_trigger_script(&db, &table, n), n.clone()),
            Part::Indexes | Part::Triggers => return,
        };
        if !ui.confirm(&tf("Delete {0}? This cannot be undone.", &[&name])) {
            return;
        }
        let view = matches!(self.chosen(ui), Some(Item::Part(_, _, _, true, _)));
        match c.query(Some(&db), &sql) {
            Ok(_) => {
                self.fill(ui, Some(&Item::Table(i, db, table, view)));
                ui.status.set_part_text(0, &tf("{0} deleted", &[&name]));
            }
            Err(e) => ui.alert(&e),
        }
    }

    fn export_page_csv(&mut self, ui: &MainWindowUi) {
        let name = self.shown.as_ref().map(|s| s.table.clone()).unwrap_or_else(|| "rows".into());
        let Some(p) = ui.save_file("CSV files|*.csv", &format!("{name}.csv")) else { return };
        match ui.browse.export_csv(&p) {
            Ok(()) => ui.status.set_part_text(0, &tf("Saved {0}", &[&p.display()])),
            Err(e) => ui.alert(&e.to_string()),
        }
    }

    /// The bar between the explorer and the tabs dragged: never narrower than [`SIDEBAR_LEAST`],
    /// and remembered for the next run.
    fn panes_moved(&mut self, ui: &MainWindowUi) {
        let d = ui.panes.splitter_distance();
        if d < SIDEBAR_LEAST {
            ui.panes.set_splitter_distance(SIDEBAR_LEAST);
        }
        crate::saved::set_setting("sidebar", &ui.panes.splitter_distance().to_string());
    }

    fn explorer_selected(&mut self, ui: &MainWindowUi) {
        self.show_chosen(ui);
    }

    fn detail_page_changed(&mut self, ui: &MainWindowUi) {
        if ui.detail_tabs.selected_index() == SQL_TAB {
            ui.sql.focus();
        }
    }

    /// A page chosen on Browse's paging bar (the grid's own): that page read.
    fn browse_page_changed(&mut self, ui: &MainWindowUi) {
        self.show_page(ui);
    }

    fn filter_changed(&mut self, ui: &MainWindowUi) {
        ui.browse.find(&ui.filter.text());
    }

    /// SQL's statements to start from, as phpMyAdmin's buttons write them.
    fn sql_select_all_clicked(&mut self, ui: &MainWindowUi) {
        if let Some((table, _)) = self.sql_names(ui, false) {
            self.sql_say(ui, &phai_data::sqltext::select_all(&table));
        }
    }

    fn sql_select_clicked(&mut self, ui: &MainWindowUi) {
        if let Some((table, cols)) = self.sql_names(ui, false) {
            self.sql_say(ui, &phai_data::sqltext::select(&table, &cols));
        }
    }

    fn sql_insert_clicked(&mut self, ui: &MainWindowUi) {
        if let Some((table, cols)) = self.sql_names(ui, false) {
            self.sql_say(ui, &phai_data::sqltext::insert(&table, &cols));
        }
    }

    fn sql_update_clicked(&mut self, ui: &MainWindowUi) {
        if let Some((table, cols)) = self.sql_names(ui, false) {
            self.sql_say(ui, &phai_data::sqltext::update(&table, &cols));
        }
    }

    fn sql_delete_clicked(&mut self, ui: &MainWindowUi) {
        if let Some((table, _)) = self.sql_names(ui, false) {
            self.sql_say(ui, &phai_data::sqltext::delete(&table));
        }
    }

    fn sql_clear_clicked(&mut self, ui: &MainWindowUi) {
        self.sql_say(ui, "");
    }

    /// The query laid out a clause a line, keywords in capitals.
    fn sql_format_clicked(&mut self, ui: &MainWindowUi) {
        let sql = ui.sql.text();
        if !sql.trim().is_empty() {
            self.sql_say(ui, &phai_data::sqltext::format(&sql));
        }
    }

    /// << : the chosen fields in at the caret, commas between.
    fn sql_put_fields_clicked(&mut self, ui: &MainWindowUi) {
        let Some((_, cols)) = self.sql_names(ui, true) else { return };
        if cols.is_empty() {
            return;
        }
        ui.sql.focus();
        ui.sql.paste_text(&cols.join(", "));
    }

    /// A field double-clicked: its name in at the caret.
    fn sql_field_chosen(&mut self, ui: &MainWindowUi) {
        self.sql_put_fields_clicked(ui);
    }

    /// SQL: the query run on the database of what is chosen.
    fn run_sql_clicked(&mut self, ui: &MainWindowUi) {
        if self.run_sql_into(ui, ui.sql.text(), false, ui.sql_result) {
            // A change: what the other tabs show may be old now.
            let said = ui.sql_result.text();
            self.reload(ui);
            ui.detail_tabs.select_tab(SQL_TAB);
            ui.sql_result.set_text(&said);
        }
    }

    /// The database's SQL tab.
    fn db_run_sql_clicked(&mut self, ui: &MainWindowUi) {
        if self.run_sql_into(ui, ui.db_sql.text(), true, ui.db_sql_result) {
            let said = ui.db_sql_result.text();
            self.reload(ui);
            ui.db_sql_result.set_text(&said);
        }
    }

    /// Plan: the plan the database chooses for the query, without running it (SSMS's Display
    /// Estimated Execution Plan).
    fn sql_plan_clicked(&mut self, ui: &MainWindowUi) {
        self.plan_into(ui, ui.sql.text(), false, ui.sql_result);
    }

    fn db_sql_plan_clicked(&mut self, ui: &MainWindowUi) {
        self.plan_into(ui, ui.db_sql.text(), true, ui.db_sql_result);
    }

    fn sql_history_clicked(&mut self, ui: &MainWindowUi) {
        self.history_into(ui, ui.sql);
    }

    fn db_sql_history_clicked(&mut self, ui: &MainWindowUi) {
        self.history_into(ui, ui.db_sql);
    }

    /// Table > Display Plan (Ctrl+L): the plan of the SQL tab shown, the table's or the database's.
    fn display_plan(&mut self, ui: &MainWindowUi) {
        if ui.db_tabs.visible() && ui.db_tabs.selected_index() == 1 {
            self.db_sql_plan_clicked(ui);
        } else if ui.detail_tabs.visible() {
            ui.detail_tabs.select_tab(SQL_TAB);
            self.sql_plan_clicked(ui);
        }
    }

    /// Another result set chosen: it in the grid.
    fn sql_set_chosen(&mut self, ui: &MainWindowUi) {
        if let Some(i) = ui.sql_sets.selected_index() {
            Self::sql_area(ui, false).show_set(&self.sql_batch, i);
        }
    }

    fn db_sql_set_chosen(&mut self, ui: &MainWindowUi) {
        if let Some(i) = ui.db_sql_sets.selected_index() {
            Self::sql_area(ui, true).show_set(&self.db_sql_batch, i);
        }
    }

    /// As text, or the grid.
    fn sql_as_text_clicked(&mut self, ui: &MainWindowUi) {
        Self::sql_area(ui, false).mode();
    }

    fn db_sql_as_text_clicked(&mut self, ui: &MainWindowUi) {
        Self::sql_area(ui, true).mode();
    }

    fn db_page_changed(&mut self, _ui: &MainWindowUi) {}

    fn field_page_changed(&mut self, _ui: &MainWindowUi) {}

    /// The Change form edited: the SQL it would run, shown under it.
    fn field_form_changed(&mut self, ui: &MainWindowUi) {
        let Some((s, d)) = self.field_design(ui) else { return };
        let c = &self.connections[s.i];
        let script = if d.columns.iter().any(|x| x.name.is_empty()) { Vec::new() } else { c.design_script(&s.db, Some(&s.def), &d) };
        let text = if script.is_empty() { format!("-- {}", t("No changes")) } else { script.iter().map(|x| format!("{x};")).collect::<Vec<_>>().join("\n\n") };
        ui.fc_sql.set_text(&text.replace('\n', "\r\n"));
        ui.fc_save.set_enabled(!script.is_empty() && !s.view);
    }

    /// Save: the column changed - ALTER TABLE where the database can, the table made anew (its
    /// rows kept) where a file's can't.
    fn field_save_clicked(&mut self, ui: &MainWindowUi) {
        let Some((s, d)) = self.field_design(ui) else { return };
        let c = self.connections[s.i].clone();
        let script = c.design_script(&s.db, Some(&s.def), &d);
        if script.is_empty() {
            return;
        }
        if script.iter().any(|x| x.starts_with("CREATE TABLE \"_phai_new_")) && !ui.confirm(t("This change makes the table anew and copies its rows into it. Save?")) {
            return;
        }
        let new_name = ui.fc_name.text().trim().to_string();
        match c.query(Some(&s.db), &(script.join(";\n") + ";")) {
            Ok(_) => {
                self.select_field(ui, s.i, &s.db, &s.table, &new_name);
                ui.fc_result.set_text(&tf("Saved {0}", &[&new_name]));
            }
            Err(e) => ui.fc_result.set_text(&tf("Not saved: {0}", &[&e])),
        }
    }

    /// Drop Column: the column gone, with its rows' values and the indexes on it.
    fn field_drop_clicked(&mut self, ui: &MainWindowUi) {
        let (Some(s), Some(name)) = (self.shown.clone(), self.field.clone()) else { return };
        if s.def.columns.len() < 2 {
            ui.fc_result.set_text(t("A table keeps at least one column"));
            return;
        }
        if !ui.confirm(&tf("Drop the column {0} and every value in it? This cannot be undone.", &[&name])) {
            return;
        }
        let c = self.connections[s.i].clone();
        let mut d = s.def.clone();
        d.columns.retain(|x| x.name != name);
        d.indexes.retain(|ix| !ix.columns.iter().any(|x| x == &name));
        d.fkeys.retain(|f| !f.columns.iter().any(|x| x == &name));
        let script = c.design_script(&s.db, Some(&s.def), &d);
        match c.query(Some(&s.db), &(script.join(";\n") + ";")) {
            Ok(_) => {
                self.shown = None;
                self.fill(ui, Some(&Item::Table(s.i, s.db.clone(), s.table.clone(), s.view)));
                ui.status.set_part_text(0, &tf("Dropped {0}", &[&name]));
            }
            Err(e) => ui.fc_result.set_text(&tf("Not done: {0}", &[&e])),
        }
    }

    /// Add User: a server account (UserDialog) - or, for a file, a person's key slot.
    fn add_user_clicked(&mut self, ui: &MainWindowUi) {
        let Some((i, db)) = self.place(ui) else { return };
        let c = self.connections[i].clone();
        if c.kind == Kind::Sqlite {
            if let (DialogResult::Ok, Some(p)) = crate::person_dialog_ui::PersonDialogUi::show_dialog_for(ui.hwnd, crate::person_dialog::PersonDialog::new(t("A new person's slot: their name and password."), "")) {
                match crate::slots::add_person(&c.host, &c.password, &p.name, &p.password) {
                    Ok(()) => ui.users_note.set_text(&tf("{0} can open the file now", &[&p.name])),
                    Err(e) => ui.users_note.set_text(&tf("Not done: {0}", &[&e])),
                }
                self.show_users(ui, i);
            }
            return;
        }
        let tables = self.grantable(&c, &db);
        self.run_account(ui, i, UserDialog::new(None, tables));
    }

    fn edit_user_clicked(&mut self, ui: &MainWindowUi) {
        let Some((i, db)) = self.place(ui) else { return };
        let Some(a) = ui.users.selected_row().and_then(|r| self.accounts.get(r)).cloned() else {
            ui.users_note.set_text(t("Choose a user first"));
            return;
        };
        let c = self.connections[i].clone();
        let tables = self.grantable(&c, &db);
        self.run_account(ui, i, UserDialog::new(Some(a), tables));
    }

    fn drop_user_clicked(&mut self, ui: &MainWindowUi) {
        let Some((i, _)) = self.place(ui) else { return };
        let Some(r) = ui.users.selected_row() else {
            ui.users_note.set_text(t("Choose a user first"));
            return;
        };
        let c = self.connections[i].clone();
        if c.kind == Kind::Sqlite {
            let Some(name) = self.slot_names.get(r).cloned() else { return };
            if name == "recovery key" || !ui.confirm(&tf("Remove {0}'s slot? Re-key the file afterwards, so a key they may have kept opens nothing.", &[&name])) {
                return;
            }
            match crate::slots::remove(&c.host, &c.password, &name) {
                Ok(()) => ui.users_note.set_text(&tf("{0} can no longer open the file", &[&name])),
                Err(e) => ui.users_note.set_text(&tf("Not done: {0}", &[&e])),
            }
            self.show_users(ui, i);
            return;
        }
        let Some(a) = self.accounts.get(r).cloned() else { return };
        if !ui.confirm(&tf("Remove the account {0}? It can no longer connect.", &[&a.name()])) {
            return;
        }
        match c.query(None, &format!("DROP USER {}", a.name())) {
            Ok(_) => ui.users_note.set_text(&tf("Removed {0}", &[&a.name()])),
            Err(e) => ui.users_note.set_text(&tf("Error: {0}", &[&e])),
        }
        self.show_users(ui, i);
    }

    /// Encrypt (or Change Key): the file under the key typed twice.
    fn encrypt_clicked(&mut self, ui: &MainWindowUi) {
        let Some((i, _)) = self.place(ui) else { return };
        let (key, again) = (ui.enc_key.text(), ui.enc_again.text());
        if key.chars().count() < crate::person_dialog::SHORTEST {
            ui.enc_result.set_text(&tf("A key needs at least {0} characters", &[&crate::person_dialog::SHORTEST]));
            return;
        }
        if key != again {
            ui.enc_result.set_text(t("The two keys are not the same"));
            return;
        }
        let c = self.connections[i].clone();
        let path = std::path::PathBuf::from(&c.host);
        let old = c.password.clone();
        let new_key = key.clone();
        let work = move |_| -> Result<(), String> {
            if old.is_empty() {
                phai_sql::Database::encrypt_file(&path, &phai_sql::Key::Password(new_key)).map_err(|e| e.to_string())
            } else {
                phai_sql::Database::rekey_file(&path, &phai_sql::Key::Password(old), &phai_sql::Key::Password(new_key)).map_err(|e| e.to_string())
            }
        };
        match phai_ui::dialogs::wait_for(Some(ui.hwnd), t("Encryption"), t("Encrypting the file..."), work) {
            Some(Ok(())) => {
                self.new_key(ui, i, key);
                ui.db_tabs.select_tab(5);
                ui.enc_result.set_text(t("Done: the file opens only with the new key now. Keep it safe: without it nobody can read the file."));
            }
            Some(Err(e)) => ui.enc_result.set_text(&tf("Not done: {0}", &[&e])),
            None => {}
        }
    }

    /// Remove Encryption: the file written plain again (its key slots gone with it).
    fn decrypt_clicked(&mut self, ui: &MainWindowUi) {
        let Some((i, _)) = self.place(ui) else { return };
        let c = self.connections[i].clone();
        let slots = crate::engine::has_slots(&c.host);
        let ask = if slots { t("Remove the encryption? The file is written plain again - anyone with it reads it - and its key slots are removed.") } else { t("Remove the encryption? The file is written plain again: anyone with it reads it.") };
        if !ui.confirm(ask) {
            return;
        }
        let key = match crate::engine::key_for(&c.host, &c.password) {
            Ok(Some(k)) => k,
            Ok(None) => return,
            Err(e) => {
                ui.enc_result.set_text(&tf("Not done: {0}", &[&e]));
                return;
            }
        };
        let path = std::path::PathBuf::from(&c.host);
        let work = move |_| -> Result<(), String> {
            phai_sql::Database::decrypt_file(&path, &key).map_err(|e| e.to_string())?;
            if slots {
                std::fs::remove_file(phai_sql::KeySlots::path_for(&path)).map_err(|e| e.to_string())?;
            }
            Ok(())
        };
        match phai_ui::dialogs::wait_for(Some(ui.hwnd), t("Encryption"), t("Writing..."), work) {
            Some(Ok(())) => {
                self.new_key(ui, i, String::new());
                ui.db_tabs.select_tab(5);
                ui.enc_result.set_text(t("Done: the file is plain again."));
            }
            Some(Err(e)) => ui.enc_result.set_text(&tf("Not done: {0}", &[&e])),
            None => {}
        }
    }

    /// A table double-clicked in the database's Structure tab: opened on its Browse tab.
    fn open_db_table_clicked(&mut self, ui: &MainWindowUi) {
        self.db_table_tab(ui, BROWSE);
    }

    fn db_table_browse(&mut self, ui: &MainWindowUi) {
        self.db_table_tab(ui, BROWSE);
    }

    fn db_table_structure(&mut self, ui: &MainWindowUi) {
        self.db_table_tab(ui, STRUCTURE);
    }

    fn db_table_search(&mut self, ui: &MainWindowUi) {
        self.db_table_tab(ui, 3);
    }

    fn db_table_insert(&mut self, ui: &MainWindowUi) {
        self.db_table_tab(ui, 4);
    }

    fn db_table_empty(&mut self, ui: &MainWindowUi) {
        if self.db_table_tab(ui, 7) {
            self.empty_clicked(ui);
        }
    }

    fn db_table_drop(&mut self, ui: &MainWindowUi) {
        if self.db_table_tab(ui, 7) {
            self.drop_table(ui);
        }
    }

    fn structure_changed(&mut self, ui: &MainWindowUi) {
        if !self.filling {
            self.structure_say(ui);
        }
    }

    fn structure_add_column(&mut self, ui: &MainWindowUi) {
        let Some(s) = self.shown.clone().filter(|s| !s.view) else { return };
        let name = crate::design::fresh(ui.fields, "column");
        let ty = crate::design::text_type(self.connections[s.i].kind);
        crate::design::add_row(ui.fields, &[&name, ty, "1", "0", "0", ""]);
        self.structure_say(ui);
    }

    fn structure_remove_column(&mut self, ui: &MainWindowUi) {
        if crate::design::remove_row(ui.fields) {
            self.structure_say(ui);
        }
    }

    fn structure_up(&mut self, ui: &MainWindowUi) {
        if crate::design::move_row(ui.fields, -1) {
            self.structure_say(ui);
        }
    }

    fn structure_down(&mut self, ui: &MainWindowUi) {
        if crate::design::move_row(ui.fields, 1) {
            self.structure_say(ui);
        }
    }

    fn structure_add_index(&mut self, ui: &MainWindowUi) {
        let Some(s) = self.shown.clone().filter(|s| !s.view) else { return };
        let first = ui.fields.rows().into_iter().map(|r| r[0].clone()).find(|n| !n.is_empty()).unwrap_or_default();
        let name = crate::design::fresh(ui.indexes, &format!("ix_{}_", s.table));
        crate::design::add_row(ui.indexes, &[&name, &first, "0"]);
        self.structure_say(ui);
    }

    fn structure_remove_index(&mut self, ui: &MainWindowUi) {
        if crate::design::remove_row(ui.indexes) {
            self.structure_say(ui);
        }
    }

    fn structure_add_fkey(&mut self, ui: &MainWindowUi) {
        let Some(s) = self.shown.clone().filter(|s| !s.view) else { return };
        let target = self.connections[s.i].tables(&s.db).unwrap_or_default().into_iter().find(|(n, v)| !v && *n != s.table).map(|(n, _)| n).unwrap_or_default();
        let name = crate::design::fresh(ui.fkeys, &format!("fk_{}_", s.table));
        crate::design::add_row(ui.fkeys, &[&name, "", &target, "id", "NO ACTION", "NO ACTION"]);
        self.structure_say(ui);
    }

    fn structure_remove_fkey(&mut self, ui: &MainWindowUi) {
        if crate::design::remove_row(ui.fkeys) {
            self.structure_say(ui);
        }
    }

    /// Cancel: the Structure tab's edits thrown away - the design as the database has it, back in
    /// the grids.
    fn structure_cancel_clicked(&mut self, ui: &MainWindowUi) {
        let Some(s) = self.shown.clone() else { return };
        self.filling = true;
        crate::design::fill(ui.fields, ui.indexes, ui.fkeys, &s.def);
        self.filling = false;
        self.structure_say(ui);
        ui.s_status.set_text(t("Changes thrown away"));
    }

    /// Execute: the Structure tab's edits run - ALTER TABLE where it can, the table made anew (its
    /// rows kept, asked first) where a file's can't - and the table read back.
    fn structure_execute_clicked(&mut self, ui: &MainWindowUi) {
        let Some((s, d)) = self.structure_design(ui) else { return };
        let c = self.connections[s.i].clone();
        let script = match crate::design::script(&c, &s.db, Some(&s.def), &d) {
            Ok(x) if x.is_empty() => return,
            Ok(x) => x,
            Err(e) => {
                ui.s_status.set_text(&e);
                return;
            }
        };
        if crate::design::rebuilds(&script) && !ui.confirm(t("This change makes the table anew and copies its rows into it. Save?")) {
            return;
        }
        let (db, sql) = (s.db.clone(), script.join(";\n") + ";");
        match phai_ui::dialogs::wait_for(Some(ui.hwnd), t("Structure"), t("Saving..."), move |_| c.query(Some(&db), &sql)) {
            Some(Ok(_)) => {
                self.shown = None;
                self.fill(ui, Some(&Item::Table(s.i, s.db.clone(), s.table.clone(), false)));
                ui.detail_tabs.select_tab(STRUCTURE);
                ui.s_status.set_text(&tf("Saved {0}", &[&s.table]));
            }
            Some(Err(e)) => ui.s_status.set_text(&tf("Not saved: {0}", &[&e])),
            None => {}
        }
    }

    /// A page chosen on the Values grid's paging bar: that page read.
    fn values_page_changed(&mut self, ui: &MainWindowUi) {
        self.show_values(ui);
    }

    /// A value typed beside a column with no operator: the operator it means put in, so the row
    /// counts (see search::default_operator).
    fn search_form_changed(&mut self, ui: &MainWindowUi) {
        for (r, row) in ui.search_form.rows().iter().enumerate() {
            if row[2].trim().is_empty() && !row[3].trim().is_empty() {
                ui.search_form.set_cell(r, 2, crate::search::default_operator(&row[1]));
            }
        }
    }

    /// Search: the rows that match every condition given, at most 1000.
    fn run_search_clicked(&mut self, ui: &MainWindowUi) {
        let Some(s) = self.need_table(ui.search_result) else { return };
        self.search_form_changed(ui);
        let rows = ui.search_form.rows();
        let conds: Vec<crate::search::Condition> = rows.iter().map(|r| crate::search::Condition { column: &r[0], operator: &r[2], value: &r[3] }).collect();
        let c = &self.connections[s.i];
        let (sql, params) = match crate::search::sql(c, &s.db, &s.table, &conds, phai_data::MAX_ROWS) {
            Ok(x) => x,
            Err(e) => {
                ui.search_result.set_text(&e);
                return;
            }
        };
        match c.execute(Some(&s.db), &sql, &params) {
            Ok(g) => {
                crate::query_window::fill_result(ui.search_results, &g);
                ui.search_result.set_text(&crate::query_window::summary(&g));
            }
            Err(e) => ui.search_result.set_text(&tf("Error: {0}", &[&e])),
        }
    }

    fn clear_search_clicked(&mut self, ui: &MainWindowUi) {
        for r in 0..ui.search_form.rows_count() {
            ui.search_form.set_cell(r, 2, "");
            ui.search_form.set_cell(r, 3, "");
        }
        ui.search_results.rows_clear();
        ui.search_result.set_text("");
    }

    /// Insert: the row the form says; a value left empty takes the column's default, Null ticked
    /// gives NULL.
    fn insert_row_clicked(&mut self, ui: &MainWindowUi) {
        let Some(s) = self.need_table(ui.insert_result) else { return };
        if s.view {
            ui.insert_result.set_text(t("A view: read only"));
            return;
        }
        let values: Vec<(String, Option<String>)> = ui
            .insert_form
            .rows()
            .into_iter()
            .filter_map(|r| {
                if phai_ui::grid::truthy(&r[2]) {
                    Some((r[0].clone(), None))
                } else if r[3].is_empty() {
                    None
                } else {
                    Some((r[0].clone(), Some(r[3].clone())))
                }
            })
            .collect();
        if values.is_empty() {
            ui.insert_result.set_text(t("Type a value first"));
            return;
        }
        let c = self.connections[s.i].clone();
        match c.insert_row(&s.db, &s.table, &values) {
            Ok(_) => {
                self.total += 1;
                ui.details_info.set_text(&tf("{0} row(s) \u{00B7} {1} field(s) \u{00B7} {2} index(es)", &[&self.total, &s.def.columns.len(), &s.def.indexes.len()]));
                ui.insert_result.set_text(t("1 row inserted"));
                if ui.insert_again.checked() {
                    for r in 0..ui.insert_form.rows_count() {
                        ui.insert_form.set_cell(r, 3, "");
                        ui.insert_form.set_cell(r, 2, "0");
                    }
                } else {
                    ui.browse.set_total(self.total);
                    ui.browse.move_to_page(usize::MAX);
                    self.show_page(ui);
                    ui.detail_tabs.select_tab(BROWSE);
                }
            }
            Err(e) => ui.insert_result.set_text(&tf("Error: {0}", &[&e])),
        }
    }

    /// Export: the table (or the database) as SQL or CSV, to a file chosen.
    fn export_clicked(&mut self, ui: &MainWindowUi) {
        let csv = ui.export_as_csv.checked();
        let Some(s) = self.shown.clone() else {
            if csv {
                ui.export_result.set_text(t("CSV is a table's: choose a table on the left"));
            } else {
                self.export_sql(ui);
            }
            return;
        };
        let c = self.connections[s.i].clone();
        let (filter, ext) = if csv { ("CSV files|*.csv", "csv") } else { ("SQL files|*.sql", "sql") };
        let Some(p) = ui.save_file(filter, &format!("{}.{ext}", s.table)) else { return };
        let work = move |_| -> Result<std::path::PathBuf, String> {
            let text = if csv {
                let g = c.query_all(Some(&s.db), &format!("SELECT * FROM {}", c.table_ref(&s.db, &s.table)))?;
                crate::csv::write(&g.columns, &g.rows)
            } else {
                crate::dump::dump_table(&c, &s.db, &s.table)?
            };
            std::fs::write(&p, text).map_err(|e| e.to_string())?;
            Ok(p)
        };
        match phai_ui::dialogs::wait_for(Some(ui.hwnd), t("Export"), t("Writing..."), work) {
            Some(Ok(p)) => ui.export_result.set_text(&tf("Saved {0}", &[&p.display()])),
            Some(Err(e)) => ui.export_result.set_text(&tf("Error: {0}", &[&e])),
            None => {}
        }
    }

    /// Import: a CSV whose first line names the columns, every row added in one transaction -
    /// all of them, or none when one fails.
    fn import_csv_clicked(&mut self, ui: &MainWindowUi) {
        let Some(s) = self.need_table(ui.import_result) else { return };
        let Some(p) = ui.open_file("CSV files|*.csv|All files|*.*") else { return };
        let text = match std::fs::read_to_string(&p) {
            Ok(t) => t,
            Err(e) => {
                ui.import_result.set_text(&e.to_string());
                return;
            }
        };
        let rows = crate::csv::parse(&text);
        let Some((head, body)) = rows.split_first() else { return };
        let mut columns = Vec::new();
        for h in head {
            match s.def.columns.iter().find(|c| c.name.eq_ignore_ascii_case(h.trim())) {
                Some(c) => columns.push(c.name.clone()),
                None => {
                    ui.import_result.set_text(&tf("{0} is not a column of the table", &[h]));
                    return;
                }
            }
        }
        let c = self.connections[s.i].clone();
        let body = body.to_vec();
        let (db, table) = (s.db.clone(), s.table.clone());
        let work = move |_| {
            c.transaction(&db, |tx| {
                for r in &body {
                    let values: Vec<(String, Option<String>)> = columns.iter().zip(r).filter(|(_, v)| !v.is_empty()).map(|(c, v)| (c.clone(), (v != "NULL").then(|| v.clone()))).collect();
                    if !values.is_empty() {
                        tx.insert_row(&table, &values)?;
                    }
                }
                Ok(body.len())
            })
        };
        match phai_ui::dialogs::wait_for(Some(ui.hwnd), t("Import"), t("Importing..."), work) {
            Some(Ok(n)) => {
                self.table_changed(ui);
                ui.detail_tabs.select_tab(6);
                ui.import_result.set_text(&tf("{0} row(s) imported", &[&n]));
            }
            Some(Err(e)) => ui.import_result.set_text(&tf("Nothing imported: {0}", &[&e])),
            None => {}
        }
    }

    fn rename_clicked(&mut self, ui: &MainWindowUi) {
        let Some(s) = self.need_table(ui.operations_result) else { return };
        let to = ui.rename_to.text().trim().to_string();
        if to.is_empty() || to == s.table {
            return;
        }
        let c = &self.connections[s.i];
        let sql = if c.kind == Kind::MySql { format!("RENAME TABLE {} TO {}", c.table_ref(&s.db, &s.table), c.table_ref(&s.db, &to)) } else { format!("ALTER TABLE {} RENAME TO {}", c.table_ref(&s.db, &s.table), c.q(&to)) };
        match c.query(Some(&s.db), &sql) {
            Ok(_) => {
                let i = s.i;
                self.fill(ui, Some(&Item::Table(i, s.db.clone(), to.clone(), s.view)));
                ui.detail_tabs.select_tab(7);
                ui.operations_result.set_text(&tf("Renamed to {0}", &[&to]));
            }
            Err(e) => ui.operations_result.set_text(&tf("Error: {0}", &[&e])),
        }
    }

    /// Copy: a new table with the same design (its keys, defaults, indexes - each index named for
    /// the new table), and its rows when asked.
    fn copy_clicked(&mut self, ui: &MainWindowUi) {
        let Some(s) = self.need_table(ui.operations_result) else { return };
        let to = ui.copy_to.text().trim().to_string();
        if to.is_empty() || to == s.table {
            return;
        }
        let c = self.connections[s.i].clone();
        let mut def = s.def.clone();
        def.name = to.clone();
        for ix in def.indexes.iter_mut() {
            ix.name = format!("{}_{}", to, ix.name);
        }
        for f in def.fkeys.iter_mut() {
            f.name = format!("{}_{}", to, f.name);
        }
        let mut script = c.design_script(&s.db, None, &def);
        if ui.copy_rows.checked() {
            let cols: Vec<String> = s.def.columns.iter().map(|x| c.q(&x.name)).collect();
            script.push(format!("INSERT INTO {} ({}) SELECT {} FROM {}", c.table_ref(&s.db, &to), cols.join(", "), cols.join(", "), c.table_ref(&s.db, &s.table)));
        }
        match c.query(Some(&s.db), &(script.join(";\n") + ";")) {
            Ok(_) => {
                self.reload(ui);
                ui.detail_tabs.select_tab(7);
                ui.operations_result.set_text(&tf("Copied to {0}", &[&to]));
            }
            Err(e) => ui.operations_result.set_text(&tf("Error: {0}", &[&e])),
        }
    }

    /// Check: a file's PRAGMA integrity_check; a MySQL table's CHECK TABLE.
    fn check_clicked(&mut self, ui: &MainWindowUi) {
        let Some((i, db)) = self.place(ui) else { return };
        let c = &self.connections[i];
        let sql = match (c.kind, &self.shown) {
            (Kind::Sqlite, _) => "PRAGMA integrity_check".to_string(),
            (Kind::MySql, Some(s)) => format!("CHECK TABLE {}", c.table_ref(&db, &s.table)),
            _ => {
                self.operations_label(ui).set_text(t("Check is for a file, or a MySQL table"));
                return;
            }
        };
        match c.query(Some(&db), &sql) {
            Ok(g) => self.operations_label(ui).set_text(&g.rows.iter().map(|r| r.last().cloned().unwrap_or_default()).collect::<Vec<_>>().join("; ")),
            Err(e) => self.operations_label(ui).set_text(&tf("Error: {0}", &[&e])),
        }
    }

    /// Optimize: a file written again without its free pages (VACUUM); a server's own.
    fn vacuum_clicked(&mut self, ui: &MainWindowUi) {
        let Some((i, db)) = self.place(ui) else { return };
        let c = self.connections[i].clone();
        let sql = match (c.kind, &self.shown) {
            (Kind::MySql, Some(s)) => format!("OPTIMIZE TABLE {}", c.table_ref(&db, &s.table)),
            (Kind::MySql, None) => {
                self.operations_label(ui).set_text(t("Choose a table on the left first"));
                return;
            }
            _ => "VACUUM".to_string(),
        };
        let before = std::fs::metadata(&c.host).map(|m| m.len()).ok();
        match phai_ui::dialogs::wait_for(Some(ui.hwnd), t("Optimize"), t("Working..."), move |_| c.query(Some(&db), &sql)) {
            Some(Ok(_)) => {
                let after = std::fs::metadata(&self.connections[i].host).map(|m| m.len()).ok();
                let said = match (before, after) {
                    (Some(b), Some(a)) => tf("Done: the file was {0} KB, now {1} KB", &[&(b / 1024), &(a / 1024)]),
                    _ => t("Done").to_string(),
                };
                self.operations_label(ui).set_text(&said);
            }
            Some(Err(e)) => self.operations_label(ui).set_text(&tf("Error: {0}", &[&e])),
            None => {}
        }
    }

    /// Empty: every row deleted, the table kept.
    fn empty_clicked(&mut self, ui: &MainWindowUi) {
        let Some(s) = self.need_table(ui.operations_result) else { return };
        if s.view || !ui.confirm(&tf("Delete every row of {0}? The table stays; this cannot be undone.", &[&s.table])) {
            return;
        }
        let c = &self.connections[s.i];
        match c.query(Some(&s.db), &format!("DELETE FROM {}", c.table_ref(&s.db, &s.table))) {
            Ok(g) => {
                self.table_changed(ui);
                ui.detail_tabs.select_tab(7);
                ui.operations_result.set_text(&tf("{0} row(s) deleted", &[&g.affected]));
            }
            Err(e) => ui.operations_result.set_text(&tf("Error: {0}", &[&e])),
        }
    }
}

/// A control greyed or not, whatever its kind.
fn win_enable(h: windows::Win32::Foundation::HWND, on: bool) {
    phai_ui::win::enable(h, on);
}

/// What Help > About says, in the language the program shows.
pub fn about_text() -> String {
    format!(
        "Phai Database Studio {}\n{}\n\n{}\n\nMonrak Net\nhttps://phai-sql.monrak.net\n\n\u{a9} 2026 Monrak Net\n{}",
        env!("CARGO_PKG_VERSION"),
        t("Design and look into phai-sql files and MySQL / PostgreSQL servers."),
        t("Its files are SQLite 3 files, read and written by phai-sql - encrypted as SQLCipher 4 does when they have a password."),
        t("Made with Phai Studio."),
    )
}
