//! TableDesigner: a table's design, as Visual Studio's Table Designer has it - its columns (name,
//! data type, nulls, primary key, auto number, default), its indexes and its foreign keys, each a
//! grid edited in place, and on the SQL tab the script that makes the design so. Save runs it:
//! `CREATE TABLE` for a new table, `ALTER TABLE` for a changed one - and for a file, which SQLite
//! (and phai-sql, as SQLite) can only add and rename columns in, the table made anew with its rows
//! kept. phai-data writes the script (`design_script`); the file's statements run in phai-sql.
//! The window itself is in table_designer_ui.rs, which Phai Studio writes from
//! table_designer.phf.

use crate::table_designer_ui::{TableDesignerEvents, TableDesignerUi};
use phai_data::schema::{types_for, ColDef, FkDef, IndexDef, TableDef};
use phai_data::{Connection, Kind};
use phai_ui::ctl::Grid;
use phai_ui::grid::{grid_tagged_rows, truthy, Editor};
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

fn yes(b: bool) -> &'static str {
    if b {
        "1"
    } else {
        "0"
    }
}

fn names(list: &str) -> Vec<String> {
    list.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect()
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
        let cols: Vec<Vec<String>> = d.columns.iter().map(|c| vec![c.name.clone(), c.ty.clone(), yes(c.nullable).into(), yes(c.pk).into(), yes(c.auto).into(), c.default.clone()]).collect();
        ui.columns.fill(&cols);
        let idx: Vec<Vec<String>> = d.indexes.iter().map(|i| vec![i.name.clone(), i.columns.join(", "), yes(i.unique).into()]).collect();
        ui.indexes.fill(&idx);
        let fks: Vec<Vec<String>> = d.fkeys.iter().map(|f| vec![f.name.clone(), f.columns.join(", "), f.ref_table.clone(), f.ref_columns.join(", "), f.on_delete.clone(), f.on_update.clone()]).collect();
        ui.fkeys.fill(&fks);
        self.filling = false;
        self.dirty = false;
        self.say(ui);
    }

    /// The design the grids say. A column keeps the name it had in the database (`was`) by its
    /// row's tag, wherever the row has moved.
    fn design(&self, ui: &TableDesignerUi) -> TableDef {
        let old_cols = self.old.as_ref().map(|o| o.columns.as_slice()).unwrap_or_default();
        let columns = grid_tagged_rows(ui.columns.hwnd())
            .into_iter()
            .filter(|(_, r)| !r[0].trim().is_empty())
            .map(|(tag, r)| ColDef {
                name: r[0].trim().to_string(),
                ty: r[1].trim().to_string(),
                nullable: truthy(&r[2]),
                pk: truthy(&r[3]),
                auto: truthy(&r[4]),
                default: r[5].trim().to_string(),
                was: tag.checked_sub(1).and_then(|i| old_cols.get(i)).map(|c| c.name.clone()),
            })
            .collect();
        let indexes = ui.indexes.rows().into_iter().filter(|r| !r[0].trim().is_empty()).map(|r| IndexDef { name: r[0].trim().to_string(), columns: names(&r[1]), unique: truthy(&r[2]) }).collect();
        let fkeys = ui
            .fkeys
            .rows()
            .into_iter()
            .filter(|r| !r[0].trim().is_empty())
            .map(|r| FkDef { name: r[0].trim().to_string(), columns: names(&r[1]), ref_table: r[2].trim().to_string(), ref_columns: names(&r[3]), on_delete: r[4].trim().to_string(), on_update: r[5].trim().to_string() })
            .collect();
        TableDef { name: ui.table_name.text().trim().to_string(), columns, indexes, fkeys, pk_name: self.old.as_ref().map(|o| o.pk_name.clone()).unwrap_or_default() }
    }

    /// What is wrong with a design before it can be saved.
    fn problem(d: &TableDef) -> Option<String> {
        if d.name.is_empty() {
            return Some(t("A table needs a name").to_string());
        }
        if d.columns.is_empty() {
            return Some(t("A table needs at least one column").to_string());
        }
        for (i, c) in d.columns.iter().enumerate() {
            if c.ty.is_empty() {
                return Some(tf("{0} has no data type", &[&c.name]));
            }
            if d.columns[..i].iter().any(|o| o.name.eq_ignore_ascii_case(&c.name)) {
                return Some(tf("Two columns are named {0}", &[&c.name]));
            }
        }
        let known = |n: &String| d.columns.iter().any(|c| c.name.eq_ignore_ascii_case(n));
        for i in &d.indexes {
            if let Some(n) = i.columns.iter().find(|n| !known(n)) {
                return Some(tf("Index {0} names {1}, which is not a column", &[&i.name, n]));
            }
            if i.columns.is_empty() {
                return Some(tf("Index {0} has no columns", &[&i.name]));
            }
        }
        for f in &d.fkeys {
            if let Some(n) = f.columns.iter().find(|n| !known(n)) {
                return Some(tf("Foreign key {0} names {1}, which is not a column", &[&f.name, n]));
            }
            if f.ref_table.is_empty() || f.columns.is_empty() || f.columns.len() != f.ref_columns.len() {
                return Some(tf("Foreign key {0} needs as many referenced columns as columns", &[&f.name]));
            }
        }
        None
    }

    /// The script the design makes, or why there is none.
    fn script(&self, ui: &TableDesignerUi) -> Result<Vec<String>, String> {
        let d = self.design(ui);
        if let Some(p) = Self::problem(&d) {
            return Err(p);
        }
        Ok(self.conn.design_script(&self.database, self.old.as_ref(), &d))
    }

    /// The title, the status bar and Save as the design now stands.
    fn say(&self, ui: &TableDesignerUi) {
        let name = ui.table_name.text();
        let shown = if name.trim().is_empty() { t("(new table)").to_string() } else { name };
        ui.set_title(&format!("{}{} - {}", shown, if self.dirty { " *" } else { "" }, t("Table Designer")));
        let (status, can) = match self.script(ui) {
            Err(e) => (e, false),
            Ok(s) if s.is_empty() => (t("No changes").to_string(), false),
            Ok(s) => (tf("{0} statement(s) to run", &[&s.len()]), true),
        };
        ui.status.set_part_text(0, &status);
        ui.save.set_enabled(can);
    }

    /// The SQL tab's text: each statement with its `;`, a blank line between.
    fn show_script(&self, ui: &TableDesignerUi) {
        let text = match self.script(ui) {
            Err(e) => format!("-- {e}"),
            Ok(s) if s.is_empty() => format!("-- {}", t("No changes")),
            Ok(s) => s.iter().map(|x| format!("{x};")).collect::<Vec<_>>().join("\n\n"),
        };
        ui.script.set_text(&text.replace("\r\n", "\n").replace('\n', "\r\n"));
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
        grid.rows_add(cells);
        grid.select_row(grid.rows_count() - 1);
        self.changed(ui);
    }

    fn remove_row(&mut self, ui: &TableDesignerUi, grid: Grid) {
        let Some(r) = grid.selected_row() else { return };
        grid.rows_remove_at(r);
        if grid.rows_count() > 0 {
            grid.select_row(r.min(grid.rows_count() - 1));
        }
        self.changed(ui);
    }

    /// A name not in the grid's first column yet: `column1`, `column2` ...
    fn fresh(grid: Grid, stem: &str) -> String {
        let taken: Vec<String> = grid.rows().into_iter().map(|r| r[0].to_lowercase()).collect();
        (1..).map(|n| format!("{stem}{n}")).find(|n| !taken.contains(n)).unwrap_or_default()
    }
}

impl TableDesignerEvents for TableDesigner {
    fn loaded(&mut self, ui: &TableDesignerUi) {
        // Data types in the database's own words; foreign keys point at its tables.
        let mut c = ui.columns.column(1);
        c.editor = Editor::Combo(types_for(self.conn.kind).iter().map(|s| s.to_string()).collect());
        ui.columns.set_column(1, c);
        let mut c = ui.fkeys.column(2);
        c.editor = Editor::Combo(self.tables.clone());
        ui.fkeys.set_column(2, c);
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
        let name = Self::fresh(ui.columns, "column");
        let ty = types_for(self.conn.kind).iter().find(|t| t.to_lowercase().contains("char") || t.eq_ignore_ascii_case("TEXT")).copied().unwrap_or("TEXT");
        self.add_row(ui, ui.columns, &[&name, ty, "1", "0", "0", ""]);
    }

    fn remove_column_clicked(&mut self, ui: &TableDesignerUi) {
        self.remove_row(ui, ui.columns);
    }

    fn column_up_clicked(&mut self, ui: &TableDesignerUi) {
        if let Some(r) = ui.columns.selected_row().filter(|r| *r > 0) {
            ui.columns.rows_swap(r, r - 1);
            ui.columns.select_row(r - 1);
            self.changed(ui);
        }
    }

    fn column_down_clicked(&mut self, ui: &TableDesignerUi) {
        if let Some(r) = ui.columns.selected_row().filter(|r| r + 1 < ui.columns.rows_count()) {
            ui.columns.rows_swap(r, r + 1);
            ui.columns.select_row(r + 1);
            self.changed(ui);
        }
    }

    fn add_index_clicked(&mut self, ui: &TableDesignerUi) {
        let table = ui.table_name.text();
        let first = ui.columns.rows().into_iter().map(|r| r[0].clone()).find(|n| !n.is_empty()).unwrap_or_default();
        let name = Self::fresh(ui.indexes, &format!("ix_{}_", table.trim()));
        self.add_row(ui, ui.indexes, &[&name, &first, "0"]);
    }

    fn remove_index_clicked(&mut self, ui: &TableDesignerUi) {
        self.remove_row(ui, ui.indexes);
    }

    fn add_fkey_clicked(&mut self, ui: &TableDesignerUi) {
        let table = ui.table_name.text();
        let name = Self::fresh(ui.fkeys, &format!("fk_{}_", table.trim()));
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
        let rebuild = script.iter().any(|s| s.starts_with("CREATE TABLE \"_phai_new_"));
        if rebuild && !ui.confirm(t("This change makes the table anew and copies its rows into it. Save?")) {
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

#[cfg(test)]
mod tests {
    use super::*;

    fn col(name: &str, ty: &str) -> ColDef {
        ColDef { name: name.into(), ty: ty.into(), nullable: true, ..Default::default() }
    }

    /// What Save refuses, and says why, before anything reaches the database.
    #[test]
    fn a_design_with_a_mistake_is_not_saved() {
        let mut d = TableDef { name: "t".into(), columns: vec![col("a", "TEXT"), col("b", "INTEGER")], ..Default::default() };
        assert_eq!(TableDesigner::problem(&d), None);
        d.columns.push(col("A", "TEXT"));
        assert_eq!(TableDesigner::problem(&d).as_deref(), Some("Two columns are named A"));
        d.columns.pop();
        d.columns[1].ty.clear();
        assert_eq!(TableDesigner::problem(&d).as_deref(), Some("b has no data type"));
        d.columns[1].ty = "INTEGER".into();
        d.indexes = vec![IndexDef { name: "ix".into(), columns: vec!["c".into()], unique: false }];
        assert_eq!(TableDesigner::problem(&d).as_deref(), Some("Index ix names c, which is not a column"));
        d.indexes.clear();
        d.fkeys = vec![FkDef { name: "fk".into(), columns: vec!["a".into(), "b".into()], ref_table: "p".into(), ref_columns: vec!["id".into()], ..Default::default() }];
        assert_eq!(TableDesigner::problem(&d).as_deref(), Some("Foreign key fk needs as many referenced columns as columns"));
        d.name.clear();
        assert_eq!(TableDesigner::problem(&d).as_deref(), Some("A table needs a name"));
    }

    #[test]
    fn names_are_split_at_commas() {
        assert_eq!(names(" a, b ,,c "), ["a", "b", "c"]);
        assert!(names("").is_empty());
    }
}
