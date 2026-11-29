//! MainWindow: the Server Explorer down the left - each connection, its databases (a file has
//! one), their tables and views - and on the right the columns of the table chosen. File > Add
//! Connection opens ConnectDialog. The window itself is in main_window_ui.rs, which Phai Studio
//! writes from main_window.phf.

use crate::connect_dialog::ConnectDialog;
use crate::connect_dialog_ui::ConnectDialogUi;
use crate::main_window_ui::{MainWindowEvents, MainWindowUi};
use crate::source::Source;
use phai_ui::ctl::Node;
use phai_ui::form::DialogResult;
use phai_ui::prelude::*;

/// What a node of the explorer stands for.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Item {
    /// The connection at this place in `connections`.
    Connection(usize),
    /// A table or view: its connection, database and name.
    Table(usize, String, String),
    /// Anything else (a database, a message).
    Other(usize),
}

#[derive(Default)]
pub struct MainWindow {
    connections: Vec<Source>,
    /// Each node and what it stands for.
    nodes: Vec<(isize, Item)>,
}

impl MainWindow {
    fn item(&self, n: Node) -> Option<&Item> {
        self.nodes.iter().find(|(h, _)| *h == n.0).map(|(_, i)| i)
    }

    /// The explorer made again from `connections`.
    fn fill(&mut self, ui: &MainWindowUi) {
        ui.explorer.nodes_clear();
        ui.details.items_clear();
        self.nodes.clear();
        for (i, s) in self.connections.iter().enumerate() {
            let top = ui.explorer.nodes_add(&s.label());
            self.nodes.push((top.0, Item::Connection(i)));
            let databases = match s.databases() {
                Ok(d) => d,
                Err(e) => {
                    let n = ui.explorer.nodes_add_under(top, &e);
                    self.nodes.push((n.0, Item::Other(i)));
                    continue;
                }
            };
            let one = databases.len() == 1 && matches!(s, Source::File { .. });
            for db in databases {
                // A file's one database is not shown as a level of its own.
                let under = if one {
                    top
                } else {
                    let n = ui.explorer.nodes_add_under(top, &db);
                    self.nodes.push((n.0, Item::Other(i)));
                    n
                };
                match s.tables(&db) {
                    Ok(tables) => {
                        for (name, view) in tables {
                            let label = if view { format!("{name} ({})", t("view")) } else { name.clone() };
                            let n = ui.explorer.nodes_add_under(under, &label);
                            self.nodes.push((n.0, Item::Table(i, db.clone(), name)));
                        }
                    }
                    Err(e) => {
                        let n = ui.explorer.nodes_add_under(under, &e);
                        self.nodes.push((n.0, Item::Other(i)));
                    }
                }
                if !one {
                    ui.explorer.expand(under);
                }
            }
            ui.explorer.expand(top);
        }
        ui.status.set_part_text(0, &tf("{0} connection(s)", &[&self.connections.len()]));
    }
}

impl MainWindowEvents for MainWindow {
    /// A file named on the command line opens at once: `phai-dbstudio shop.phdb`.
    fn loaded(&mut self, ui: &MainWindowUi) {
        for a in std::env::args().skip(1).filter(|a| !a.starts_with("--")) {
            self.connections.push(Source::File { path: a.into(), password: None });
        }
        self.fill(ui);
    }

    fn add_connection(&mut self, ui: &MainWindowUi) {
        if let (DialogResult::Ok, Some(ConnectDialog { chosen: Some(s) })) = ConnectDialogUi::show_dialog_for(ui.hwnd, ConnectDialog::default()) {
            self.connections.push(s);
            self.fill(ui);
        }
    }

    fn remove_connection(&mut self, ui: &MainWindowUi) {
        let Some(n) = ui.explorer.selected_node() else { return };
        let i = match self.item(n) {
            Some(Item::Connection(i) | Item::Table(i, _, _) | Item::Other(i)) => *i,
            None => return,
        };
        if ui.confirm(&tf("Remove {0} from the list?", &[&self.connections[i].label()])) {
            self.connections.remove(i);
            self.fill(ui);
        }
    }

    fn exit(&mut self, ui: &MainWindowUi) {
        ui.close();
    }

    fn refresh(&mut self, ui: &MainWindowUi) {
        self.fill(ui);
    }

    /// A table chosen: its columns on the right.
    fn explorer_selected(&mut self, ui: &MainWindowUi) {
        ui.details.items_clear();
        let Some(Item::Table(i, db, table)) = ui.explorer.selected_node().and_then(|n| self.item(n)).cloned() else { return };
        match self.connections[i].columns(&db, &table) {
            Ok(cols) => {
                for c in &cols {
                    ui.details.items_add(&[&c.name, &c.ty, if c.nullable { "YES" } else { "NO" }, &c.key, &c.default]);
                }
                ui.status.set_part_text(0, &tf("{0}: {1} column(s)", &[&table, &cols.len()]));
            }
            Err(e) => ui.status.set_part_text(0, &e),
        }
    }
}
