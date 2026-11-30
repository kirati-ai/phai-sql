//! TableData: a table's rows, edited in place - a cell changed, a row added (Add Row, or a
//! double-click under the last), a row deleted - and written back by Save in one transaction,
//! changed cells updated by the primary key, as SQL Server Management Studio's Edit Rows. Someone
//! else's change to the same rows since they were read stops the save (phai-data's Binding). A
//! file's table without a primary key is found by its rowid (a hidden column); a server's can only
//! take new rows. A view is read only. At most Edit Top <n> Rows' number of rows are shown (Tools >
//! Options > Object Explorer, 1000 as it starts). CSV in and out.
//! The window itself is in table_data_ui.rs, which Phai Studio writes from table_data.phf.

use crate::table_data_ui::{TableDataEvents, TableDataUi};
use phai_data::{Binding, Connection, Kind};
use phai_ui::grid::grid_tagged_rows;
use phai_ui::prelude::*;

#[derive(Default)]
pub struct TableData {
    binding: Option<Binding>,
    view: bool,
    /// The rowid is the hidden first column (a file's table without a primary key).
    rowid: bool,
    dirty: bool,
    filling: bool,
    /// Saved at least once.
    pub saved: bool,
}

impl TableData {
    /// The rows of `table` in `database`; `view` when it is one.
    pub fn new(conn: Connection, database: &str, table: &str, view: bool) -> Result<TableData, String> {
        let def = conn.table_def(database, table)?;
        let mut columns: Vec<String> = def.columns.iter().map(|c| c.name.clone()).collect();
        let mut keys: Vec<String> = def.columns.iter().filter(|c| c.pk).map(|c| c.name.clone()).collect();
        let rowid = !view && keys.is_empty() && conn.kind == Kind::Sqlite;
        if rowid {
            columns.insert(0, "rowid".into());
            keys = vec!["rowid".into()];
        }
        let cols: Vec<&str> = columns.iter().map(String::as_str).collect();
        let k: Vec<&str> = keys.iter().map(String::as_str).collect();
        Ok(TableData { binding: Some(Binding::new(conn, database, table, &cols, &k)), view, rowid, ..Default::default() })
    }

    fn b(&self) -> &Binding {
        self.binding.as_ref().expect("made by new")
    }

    fn say_title(&self, ui: &TableDataUi) {
        let b = self.b();
        let place = crate::source::label(&b.conn);
        ui.set_title(&format!("{}{} - {}", b.table, if self.dirty { " *" } else { "" }, place));
    }

    /// The rows read again; what was typed and not saved is gone.
    fn load(&mut self, ui: &TableDataUi) {
        let top = crate::options::get().edit_top;
        match self.b().load_top(top) {
            Ok(rows) => {
                self.filling = true;
                ui.rows.suspend_layout();
                ui.rows.fill(&rows);
                ui.rows.resume_layout();
                self.filling = false;
                self.dirty = false;
                let n = rows.len();
                let what = if n >= top { tf("The first {0} rows", &[&n]) } else { tf("{0} row(s)", &[&n]) };
                ui.status.set_part_text(0, &what);
            }
            Err(e) => ui.status.set_part_text(0, &e),
        }
        self.say_title(ui);
    }

    fn changed(&mut self, ui: &TableDataUi) {
        if self.filling {
            return;
        }
        if !self.dirty {
            self.dirty = true;
            self.say_title(ui);
        }
    }

    /// The grid's rows written back; true when they were (or nothing needed writing).
    fn save_rows(&mut self, ui: &TableDataUi) -> bool {
        if self.view {
            return true;
        }
        let rows = grid_tagged_rows(ui.rows.hwnd());
        match self.b().save(&rows) {
            Ok(0) => true,
            Ok(n) => {
                self.saved = true;
                self.load(ui);
                ui.status.set_part_text(0, &tf("Saved: {0} change(s)", &[&n]));
                true
            }
            Err(e) => {
                let first = e.lines().next().unwrap_or_default();
                let shown = if first == phai_data::SAVE_CONFLICT { e.replacen(first, t(phai_data::SAVE_CONFLICT), 1) } else { e };
                ui.alert(&tf("Not saved: {0}", &[&shown]));
                false
            }
        }
    }
}

impl TableDataEvents for TableData {
    fn loaded(&mut self, ui: &TableDataUi) {
        // Tools > Options: the grid's font, its copy with the headings - now and when it changes.
        crate::options::apply_to_results(&[ui.rows], &[]);
        let inv = ui.invoker();
        crate::options::on_change(move || {
            TableDataUi::begin_invoke::<TableData>(inv, |w, ui| {
                ui.relabel();
                phai_ui::win::retheme(ui.hwnd);
                crate::options::apply_to_results(&[ui.rows], &[]);
                w.say_title(ui);
            })
        });
        let headings: Vec<(&str, i32)> = self.b().columns.iter().map(|c| (c.as_str(), 140)).collect();
        ui.rows.set_columns(&headings);
        if self.rowid {
            let mut c = ui.rows.column(0);
            c.visible = false;
            ui.rows.set_column(0, c);
        }
        if self.view {
            ui.rows.set_read_only(true);
            ui.status.set_part_text(1, t("A view: read only"));
        } else if self.b().keys.is_empty() {
            ui.status.set_part_text(1, t("No primary key: rows can only be added"));
        } else {
            ui.status.set_part_text(1, &crate::source::label(&self.b().conn));
        }
        self.load(ui);
    }

    fn rows_changed(&mut self, ui: &TableDataUi) {
        self.changed(ui);
    }

    fn save(&mut self, ui: &TableDataUi) {
        self.save_rows(ui);
    }

    fn reload(&mut self, ui: &TableDataUi) {
        if self.dirty && !ui.confirm(t("Read the rows again? What was changed and not saved is lost.")) {
            return;
        }
        self.load(ui);
    }

    fn add_row(&mut self, ui: &TableDataUi) {
        if self.view {
            return;
        }
        let empty: Vec<&str> = self.b().columns.iter().map(|_| "").collect();
        ui.rows.rows_add(&empty);
        ui.rows.select_row(ui.rows.rows_count() - 1);
        self.changed(ui);
    }

    fn delete_row(&mut self, ui: &TableDataUi) {
        if self.view {
            return;
        }
        let mut chosen = ui.rows.selected_rows();
        if chosen.is_empty() {
            return;
        }
        chosen.sort_unstable();
        for r in chosen.into_iter().rev() {
            ui.rows.rows_remove_at(r);
        }
        self.changed(ui);
        ui.status.set_part_text(0, t("Deleted from the grid: Save writes it to the table"));
    }

    /// A CSV whose first line names the columns: its rows added as new rows, for Save to write.
    fn import_csv(&mut self, ui: &TableDataUi) {
        if self.view {
            return;
        }
        let Some(p) = ui.open_file("CSV files|*.csv|All files|*.*") else { return };
        let text = match std::fs::read_to_string(&p) {
            Ok(t) => t,
            Err(e) => {
                ui.alert(&e.to_string());
                return;
            }
        };
        let rows = crate::csv::parse(&text);
        let Some((head, body)) = rows.split_first() else { return };
        let columns = self.b().columns.clone();
        // Each CSV column's place in the grid; one not in the table is a mistake said at once.
        let mut places = Vec::new();
        for h in head {
            match columns.iter().position(|c| c.eq_ignore_ascii_case(h.trim())) {
                Some(i) => places.push(i),
                None => {
                    ui.alert(&tf("{0} is not a column of the table", &[h]));
                    return;
                }
            }
        }
        ui.rows.suspend_layout();
        for r in body {
            let mut cells = vec![String::new(); columns.len()];
            for (v, &i) in r.iter().zip(&places) {
                cells[i] = v.clone();
            }
            let refs: Vec<&str> = cells.iter().map(String::as_str).collect();
            ui.rows.rows_add(&refs);
        }
        ui.rows.resume_layout();
        self.changed(ui);
        ui.status.set_part_text(0, &tf("{0} row(s) added from the CSV: Save writes them", &[&body.len()]));
    }

    fn export_csv(&mut self, ui: &TableDataUi) {
        let Some(p) = ui.save_file("CSV files|*.csv", &format!("{}.csv", self.b().table)) else { return };
        match ui.rows.export_csv(&p) {
            Ok(()) => ui.status.set_part_text(0, &tf("Saved {0}", &[&p.display()])),
            Err(e) => ui.alert(&e.to_string()),
        }
    }

    fn close_window(&mut self, ui: &TableDataUi) {
        ui.close();
    }

    /// Closing with changes not saved: save them, leave them, or stay.
    fn closing(&mut self, ui: &TableDataUi, e: &ClosingEventArgs) {
        if !self.dirty || self.view {
            return;
        }
        match message_box(ui.hwnd, t("Save the changes to the rows?"), &self.b().table, MessageBoxButtons::YesNoCancel, MessageBoxIcon::Question) {
            DialogResult::Yes => {
                if !self.save_rows(ui) {
                    e.cancel();
                }
            }
            DialogResult::No => {}
            _ => e.cancel(),
        }
    }
}
