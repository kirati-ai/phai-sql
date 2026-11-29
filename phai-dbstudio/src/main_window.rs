//! MainWindow: the Server Explorer down the left - each connection, its databases (a file has
//! one), their tables and views - and on the right the columns of the table chosen. File > Add
//! Connection opens ConnectDialog; Table > New Table and Design Table open the Table Designer.
//! The window itself is in main_window_ui.rs, which Phai Studio writes from main_window.phf.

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
use phai_data::{Connection, Kind};
use phai_ui::ctl::Node;
use phai_ui::form::DialogResult;
use phai_ui::prelude::*;

/// What a node of the explorer stands for.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Item {
    /// The connection at this place in `connections`.
    Connection(usize),
    /// A database of a connection (a file's one is its connection's node).
    Database(usize, String),
    /// A table or view: its connection, database, name, and whether it is a view.
    Table(usize, String, String, bool),
    /// A message where a branch could not be read.
    Message(usize),
}

impl Item {
    fn connection(&self) -> usize {
        match self {
            Item::Connection(i) | Item::Database(i, _) | Item::Table(i, ..) | Item::Message(i) => *i,
        }
    }
}

#[derive(Default)]
pub struct MainWindow {
    connections: Vec<Connection>,
    /// How many at the front were named on the command line: this run's only, not remembered.
    temporary: usize,
    /// Each node and what it stands for.
    nodes: Vec<(isize, Item)>,
}

impl MainWindow {
    fn item(&self, n: Node) -> Option<&Item> {
        self.nodes.iter().find(|(h, _)| *h == n.0).map(|(_, i)| i)
    }

    fn chosen(&self, ui: &MainWindowUi) -> Option<Item> {
        ui.explorer.selected_node().and_then(|n| self.item(n)).cloned()
    }

    /// The explorer made again from `connections`, drawn once when it is all there; `select`
    /// chosen again when it is still there.
    fn fill(&mut self, ui: &MainWindowUi, select: Option<&Item>) {
        ui.explorer.suspend_layout();
        ui.explorer.nodes_clear();
        ui.details.items_clear();
        self.nodes.clear();
        for (i, s) in self.connections.iter().enumerate() {
            let top = ui.explorer.nodes_add(&crate::source::label(s));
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
                    let n = ui.explorer.nodes_add_under(top, &db);
                    self.nodes.push((n.0, Item::Database(i, db.clone())));
                    n
                };
                match s.tables(&db) {
                    Ok(tables) => {
                        for (name, view) in tables {
                            let label = if view { format!("{name} ({})", t("view")) } else { name.clone() };
                            let n = ui.explorer.nodes_add_under(under, &label);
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
        if let Some(n) = select.and_then(|want| self.nodes.iter().find(|(_, it)| it == want)).map(|(h, _)| Node(*h)) {
            ui.explorer.select(n);
        }
        ui.status.set_part_text(0, &tf("{0} connection(s)", &[&self.connections.len()]));
    }

    /// The connections remembered for the next run (those named on the command line left out).
    fn remember(&self, ui: &MainWindowUi) {
        if let Err(e) = crate::saved::save(&self.connections[self.temporary..]) {
            ui.alert(&tf("The connections could not be remembered: {0}", &[&e]));
        }
    }

    /// The connection and database a new table goes in: the chosen node's.
    fn place(&self, ui: &MainWindowUi) -> Option<(usize, String)> {
        let item = self.chosen(ui)?;
        let i = item.connection();
        let db = match item {
            Item::Database(_, db) | Item::Table(_, db, ..) => db,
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
}

impl MainWindowEvents for MainWindow {
    /// A file named on the command line opens at once: `phai-dbstudio shop.phdb`. Only a file
    /// that is there: a name mistyped is said, not made into a new, empty file.
    fn loaded(&mut self, ui: &MainWindowUi) {
        let args: Vec<String> = std::env::args().collect();
        let mut missing = Vec::new();
        let mut i = 1;
        while i < args.len() {
            let a = &args[i];
            i += 1;
            if ["--select", "--design", "--page", "--query", "--rows", "--selftest", "--selftest-out"].contains(&a.as_str()) {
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
        self.fill(ui, None);
        if !missing.is_empty() {
            ui.status.set_part_text(0, &tf("No such file: {0}", &[&missing.join(", ")]));
        }
        // `--select <table>`: that table chosen, for a picture of it.
        if let Some(want) = args.iter().position(|a| a == "--select").and_then(|i| args.get(i + 1)) {
            if let Some(n) = self.nodes.iter().find(|(_, it)| matches!(it, Item::Table(_, _, name, _) if name == want)).map(|(h, _)| Node(*h)) {
                ui.explorer.select(n);
                self.explorer_selected(ui);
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
        // `--design <table>` / `--new-table`: the Table Designer once the window is up, for a
        // picture of it.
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

    /// A .sql file run against the chosen database, all of it - a script Export as SQL wrote,
    /// or one from elsewhere.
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
                let keep = self.chosen(ui);
                self.fill(ui, keep.as_ref());
                ui.status.set_part_text(0, &tf("{0}: {1}", &[&name, &crate::query_window::summary(&g)]));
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
            Some(Ok(p)) => ui.status.set_part_text(0, &tf("Saved {0}", &[&p.display()])),
            Some(Err(e)) => ui.alert(&tf("Error: {0}", &[&e])),
            None => {}
        }
    }

    fn exit(&mut self, ui: &MainWindowUi) {
        ui.close();
    }

    fn refresh(&mut self, ui: &MainWindowUi) {
        let keep = self.chosen(ui);
        self.fill(ui, keep.as_ref());
    }

    fn new_table(&mut self, ui: &MainWindowUi) {
        match self.place(ui) {
            Some((i, db)) => self.design(ui, i, &db, None),
            None => ui.alert(t("Choose a connection or a database first")),
        }
    }

    fn design_table(&mut self, ui: &MainWindowUi) {
        match self.chosen(ui) {
            Some(Item::Table(i, db, name, false)) => self.design(ui, i, &db, Some(&name)),
            Some(Item::Table(_, _, _, true)) => ui.alert(t("A view is not designed here: it is a query")),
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
        let Some(Item::Table(i, db, name, view)) = self.chosen(ui) else {
            ui.alert(t("Choose a table first"));
            return;
        };
        self.rows(ui, i, &db, &name, view);
    }

    fn select_rows(&mut self, ui: &MainWindowUi) {
        let Some(Item::Table(i, db, name, _)) = self.chosen(ui) else {
            ui.alert(t("Choose a table first"));
            return;
        };
        let c = &self.connections[i];
        let sql = format!("SELECT * FROM {} LIMIT 1000", c.table_ref(&db, &name));
        self.query(ui, i, &db, &sql);
    }

    fn drop_table(&mut self, ui: &MainWindowUi) {
        let Some(Item::Table(i, db, name, view)) = self.chosen(ui) else {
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

    /// A table chosen: its columns on the right.
    fn explorer_selected(&mut self, ui: &MainWindowUi) {
        ui.details.items_clear();
        let Some(Item::Table(i, db, table, _)) = self.chosen(ui) else { return };
        match self.connections[i].table_def(&db, &table) {
            Ok(d) => {
                ui.details.suspend_layout();
                for c in &d.columns {
                    ui.details.items_add(&[&c.name, &c.ty, if c.nullable { "YES" } else { "NO" }, if c.pk { "PRI" } else { "" }, &c.default]);
                }
                ui.details.resume_layout();
                ui.status.set_part_text(0, &tf("{0}: {1} column(s)", &[&table, &d.columns.len()]));
            }
            Err(e) => ui.status.set_part_text(0, &e),
        }
    }
}
