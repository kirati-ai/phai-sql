//! TableDesigner: a table's design, as Visual Studio's Table Designer has it - its columns (name,
//! data type, nulls, primary key, auto number, default), its indexes and its foreign keys, each a
//! grid edited in place, and on the SQL tab the script that makes the design so. Save runs it:
//! `CREATE TABLE` for a new table, `ALTER TABLE` for a changed one - and for a file, which SQLite
//! (and phai-sql, as SQLite) can only add and rename columns in, the table made anew with its rows
//! kept. phai-data writes the script (`design_script`); the file's statements run in phai-sql.
//! The window itself is in table_designer_ui.rs, which Phai Studio writes from
//! table_designer.phf.

use crate::design;
use crate::table_designer_ui::{TableDesignerEvents, TableDesignerUi};
use phai_data::schema::{ColDef, TableDef};
use phai_data::{Connection, Kind};
use phai_ui::ctl::Grid;
use phai_ui::prelude::*;

/// The tabs, in the form's order.
const SQL_PAGE: usize = 3;

#[derive(Default)]
pub struct TableDesigner {
    conn: Connection,
    database: String,
    /// The design as the database has it; `None` for a table not made yet.
    old: Option<TableDef>,
    /// The database's tables, for a foreign key to point at.
    tables: Vec<String>,
    /// Changed since it was read or saved.
    dirty: bool,
    /// Saved at least once - the explorer reads the database again.
    pub saved: bool,
    /// Filling the grids from a design: their change events are not the person's.
    filling: bool,
}

impl TableDesigner {
    /// The design of `table` in `database` (`None`: a new table).
    pub fn new(conn: Connection, database: &str, table: Option<&str>) -> Result<TableDesigner, String> {
        let old = match table {
            Some(t) => Some(conn.table_def(database, t)?),
            None => None,
        };
        let tables = conn.tables(database)?.into_iter().filter(|(_, view)| !view).map(|(n, _)| n).collect();
        Ok(TableDesigner { conn, database: database.to_string(), old, tables, ..Default::default() })
    }

    /// The grids filled from `d`, the person's edits none yet.
    fn show(&mut self, ui: &TableDesignerUi, d: &TableDef) {
        self.filling = true;
        ui.table_name.set_text(&d.name);
        design::fill(ui.columns, ui.indexes, ui.fkeys, d);
        self.filling = false;
        self.dirty = false;
        self.say(ui);
    }

    /// The design the grids say.
    fn design(&self, ui: &TableDesignerUi) -> TableDef {
        design::read(ui.columns, ui.indexes, ui.fkeys, &ui.table_name.text(), self.old.as_ref())
    }

    /// The script the design makes, or why there is none.
    fn script(&self, ui: &TableDesignerUi) -> Result<Vec<String>, String> {
        design::script(&self.conn, &self.database, self.old.as_ref(), &self.design(ui))
    }

    /// The title, the status bar and Save as the design now stands.
    fn say(&self, ui: &TableDesignerUi) {
        let name = ui.table_name.text();
        let shown = if name.trim().is_empty() { t("(new table)").to_string() } else { name };
        ui.set_title(&format!("{}{} - {}", shown, if self.dirty { " *" } else { "" }, t("Table Designer")));
        let script = self.script(ui);
        ui.status.set_part_text(0, &design::script_summary(&script));
        ui.save.set_enabled(script.is_ok_and(|s| !s.is_empty()));
    }

    /// The SQL tab's text.
    fn show_script(&self, ui: &TableDesignerUi) {
        ui.script.set_text(&design::script_text(&self.script(ui)));
    }

    fn changed(&mut self, ui: &TableDesignerUi) {
        if self.filling {
            return;
        }
        self.dirty = true;
        self.say(ui);
    }

    /// A row added at the bottom and chosen.
    fn add_row(&mut self, ui: &TableDesignerUi, grid: Grid, cells: &[&str]) {
        design::add_row(grid, cells);
        self.changed(ui);
    }

    fn remove_row(&mut self, ui: &TableDesignerUi, grid: Grid) {
        if design::remove_row(grid) {
            self.changed(ui);
        }
    }
}

impl TableDesignerEvents for TableDesigner {
    fn loaded(&mut self, ui: &TableDesignerUi) {
        // Data types in the database's own words; foreign keys point at its tables.
        design::set_editors(ui.columns, ui.fkeys, self.conn.kind, &self.tables);
        let place = if self.conn.kind == Kind::Sqlite { crate::source::label(&self.conn) } else { format!("{} \u{00B7} {}", crate::source::label(&self.conn), self.database) };
        ui.where_label.set_text(&place);
        if self.conn.kind == Kind::Sqlite {
            ui.hint.set_text(t("A file's table can only add and rename columns; any other change makes the table anew, its rows kept."));
        }
        let d = self.old.clone().unwrap_or_else(|| {
            // A new table starts with a key that numbers itself, as Visual Studio's does.
            let ty = if self.conn.kind == Kind::Postgres { "integer" } else if self.conn.kind == Kind::MySql { "INT" } else { "INTEGER" };
            TableDef { columns: vec![ColDef { name: "id".into(), ty: ty.into(), pk: true, auto: true, ..Default::default() }], ..Default::default() }
        });
        self.show(ui, &d);
        if self.old.is_none() {
            self.dirty = true;
            self.say(ui);
        }
        // `--page N`: that tab chosen, for a picture of it.
        let args: Vec<String> = std::env::args().collect();
        if let Some(n) = args.iter().position(|a| a == "--page").and_then(|i| args.get(i + 1)).and_then(|n| n.parse().ok()) {
            ui.pages.select_tab(n);
            self.page_changed(ui);
        }
    }

    fn design_changed(&mut self, ui: &TableDesignerUi) {
        self.changed(ui);
    }

    fn page_changed(&mut self, ui: &TableDesignerUi) {
        if ui.pages.selected_index() == SQL_PAGE {
            self.show_script(ui);
        }
    }

    fn add_column_clicked(&mut self, ui: &TableDesignerUi) {
        let name = design::fresh(ui.columns, "column");
        let ty = design::text_type(self.conn.kind);
        self.add_row(ui, ui.columns, &[&name, ty, "1", "0", "0", ""]);
    }

    fn remove_column_clicked(&mut self, ui: &TableDesignerUi) {
        self.remove_row(ui, ui.columns);
    }

    fn column_up_clicked(&mut self, ui: &TableDesignerUi) {
        if design::move_row(ui.columns, -1) {
            self.changed(ui);
        }
    }

    fn column_down_clicked(&mut self, ui: &TableDesignerUi) {
        if design::move_row(ui.columns, 1) {
            self.changed(ui);
        }
    }

    fn add_index_clicked(&mut self, ui: &TableDesignerUi) {
        let table = ui.table_name.text();
        let first = ui.columns.rows().into_iter().map(|r| r[0].clone()).find(|n| !n.is_empty()).unwrap_or_default();
        let name = design::fresh(ui.indexes, &format!("ix_{}_", table.trim()));
        self.add_row(ui, ui.indexes, &[&name, &first, "0"]);
    }

    fn remove_index_clicked(&mut self, ui: &TableDesignerUi) {
        self.remove_row(ui, ui.indexes);
    }

    fn add_fkey_clicked(&mut self, ui: &TableDesignerUi) {
        let table = ui.table_name.text();
        let name = design::fresh(ui.fkeys, &format!("fk_{}_", table.trim()));
        let target = self.tables.first().cloned().unwrap_or_default();
        self.add_row(ui, ui.fkeys, &[&name, "", &target, "id", "NO ACTION", "NO ACTION"]);
    }

    fn remove_fkey_clicked(&mut self, ui: &TableDesignerUi) {
        self.remove_row(ui, ui.fkeys);
    }

    /// The script run, waiting with a Cancel; done, the design read back from the database.
    fn save_clicked(&mut self, ui: &TableDesignerUi) {
        let script = match self.script(ui) {
            Ok(s) if s.is_empty() => return,
            Ok(s) => s,
            Err(e) => {
                ui.alert(&e);
                return;
            }
        };
        if design::rebuilds(&script) && !ui.confirm(t("This change makes the table anew and copies its rows into it. Save?")) {
            return;
        }
        let (c, db) = (self.conn.clone(), self.database.clone());
        let sql = script.join(";\n") + ";";
        match phai_ui::dialogs::wait_for(Some(ui.hwnd), t("Table Designer"), t("Saving..."), move |_| c.query(Some(&db), &sql)) {
            Some(Ok(_)) => {
                let name = ui.table_name.text().trim().to_string();
                match self.conn.table_def(&self.database, &name) {
                    Ok(d) => {
                        self.old = Some(d.clone());
                        self.show(ui, &d);
                    }
                    Err(e) => ui.alert(&e),
                }
                self.saved = true;
                ui.status.set_part_text(0, &tf("Saved {0}", &[&name]));
                if ui.pages.selected_index() == SQL_PAGE {
                    self.show_script(ui);
                }
            }
            Some(Err(e)) => ui.alert(&tf("Not saved: {0}", &[&e])),
            None => {}
        }
    }

    fn close_clicked(&mut self, ui: &TableDesignerUi) {
        if self.dirty && self.old.is_some() && !ui.confirm(t("Close without saving the changes?")) {
            return;
        }
        ui.close();
    }
}
