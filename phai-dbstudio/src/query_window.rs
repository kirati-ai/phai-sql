//! QueryWindow: SQL typed or opened from a file, run against one database (F5), the rows of the
//! last statement that gives rows shown below, or how many rows the statements changed - as SQL
//! Server Management Studio's New Query. A file's statements run in phai-sql (engine.rs), each in
//! turn in one session, so BEGIN ... COMMIT across them holds. At most phai-data's MAX_ROWS rows are
//! kept of a result; the status bar says when more came. The window itself is in
//! query_window_ui.rs, which Phai Studio writes from query_window.phf.

use std::time::Instant;

use crate::query_window_ui::{QueryWindowEvents, QueryWindowUi};
use phai_data::{Connection, Grid, Kind};
use phai_ui::prelude::*;

#[derive(Default)]
pub struct QueryWindow {
    conn: Connection,
    database: String,
    /// The SQL the window opens with.
    initial: String,
    /// The SQL file it was opened from or saved to.
    file: Option<std::path::PathBuf>,
    /// The last script's results, a set at a time in the grid.
    batch: phai_data::Batch,
}

/// A column's width for its heading and values: room for the longest, within reason.
fn width(heading: &str, values: impl Iterator<Item = usize>) -> i32 {
    let longest = values.chain(std::iter::once(heading.chars().count())).max().unwrap_or(4);
    (longest as i32 * 8 + 18).clamp(60, 320)
}

/// What the status bar says of a result.
pub fn summary(g: &Grid) -> String {
    if g.columns.is_empty() {
        tf("{0} row(s) changed", &[&g.affected])
    } else if g.cut {
        tf("The first {0} rows (more came)", &[&g.rows.len()])
    } else {
        tf("{0} row(s)", &[&g.rows.len()])
    }
}

/// A result in `grid`: its columns made for it and its rows, or, for statements without rows, a
/// line saying how many rows they changed. The Query window's and the SQL tab's.
pub fn fill_result(grid: phai_ui::ctl::Grid, g: &Grid) {
    grid.suspend_layout();
    if g.columns.is_empty() {
        grid.set_columns(&[(t("Result"), 300)]);
        grid.rows_add(&[&summary(g)]);
    } else {
        let cols: Vec<(&str, i32)> = g.columns.iter().enumerate().map(|(i, c)| (c.as_str(), width(c, g.rows.iter().take(200).map(|r| r.get(i).map(|v| v.chars().count()).unwrap_or(0))))).collect();
        grid.set_columns(&cols);
        grid.fill(&g.rows);
    }
    grid.resume_layout();
}

impl QueryWindow {
    pub fn new(conn: Connection, database: &str, sql: &str) -> QueryWindow {
        QueryWindow { conn, database: database.to_string(), initial: sql.to_string(), file: None, batch: Default::default() }
    }

    fn place(&self) -> String {
        if self.conn.kind == Kind::Sqlite {
            crate::source::label(&self.conn)
        } else {
            format!("{} \u{00B7} {}", crate::source::label(&self.conn), self.database)
        }
    }

    fn say_title(&self, ui: &QueryWindowUi) {
        let file = self.file.as_ref().and_then(|f| f.file_name()).map(|n| format!("{} - ", n.to_string_lossy())).unwrap_or_default();
        ui.set_title(&format!("{file}{} - {}", t("Query"), self.place()));
    }

    fn area(&self, ui: &QueryWindowUi) -> crate::results::Area {
        crate::results::Area { grid: ui.results, text: ui.text, sets: ui.sets, as_text: ui.as_text, messages: ui.messages }
    }
}

impl QueryWindow {
    /// Tools > Options changed: its words in the language now, the results' fonts, its title.
    fn options_changed(&mut self, ui: &QueryWindowUi) {
        ui.relabel();
        phai_ui::win::retheme(ui.hwnd);
        crate::options::apply_to_results(&[ui.results], &[ui.text, ui.messages]);
        self.say_title(ui);
        ui.status.set_part_text(1, &self.place());
    }
}

impl QueryWindowEvents for QueryWindow {
    fn loaded(&mut self, ui: &QueryWindowUi) {
        ui.sql.set_text(&self.initial.replace("\r\n", "\n").replace('\n', "\r\n"));
        // The database's tables and columns offered as words are typed.
        crate::sql_words::Words::of(&self.conn, &self.database).give(ui.sql.hwnd());
        self.say_title(ui);
        ui.status.set_part_text(1, &self.place());
        // Tools > Options: the results' fonts, the grid's copy, results to text or to the grid.
        crate::options::apply_to_results(&[ui.results], &[ui.text, ui.messages]);
        ui.as_text.set_checked(crate::options::get().to_text);
        self.area(ui).mode();
        // Options changed while it is open: taken at once.
        let inv = ui.invoker();
        crate::options::on_change(move || QueryWindowUi::begin_invoke::<QueryWindow>(inv, |w, ui| w.options_changed(ui)));
    }

    /// The SQL run, waiting with a Cancel; its result shown.
    fn run(&mut self, ui: &QueryWindowUi) {
        let sql = ui.sql.text();
        if sql.trim().is_empty() {
            return;
        }
        let (c, db) = (self.conn.clone(), self.database.clone());
        let began = Instant::now();
        let sql_run = sql.clone();
        let answer = phai_ui::dialogs::wait_for(Some(ui.hwnd), t("Query"), t("Running..."), move |_| c.query_sets(Some(&db).filter(|d| !d.is_empty()).map(|d| d.as_str()), &sql));
        let took = began.elapsed().as_secs_f64();
        match answer {
            Some(b) => {
                crate::options::done_sound();
                self.area(ui).show(&b, took);
                ui.status.set_part_text(0, &crate::results::summary(&b, took));
                crate::history::add(crate::history::Entry { when: crate::history::now(), place: self.place(), seconds: took, result: crate::results::summary(&b, took), sql: sql_run });
                self.batch = b;
            }
            None => ui.status.set_part_text(0, t("Cancelled")),
        }
    }

    /// History (Ctrl+H): the queries run before; the one chosen back in the box, or in another
    /// Query window on this connection.
    fn history(&mut self, ui: &QueryWindowUi) {
        let (_, w) = crate::history_window_ui::HistoryWindowUi::show_dialog_for(ui.hwnd, crate::history_window::HistoryWindow::default());
        match w.and_then(|w| w.chosen) {
            Some(crate::history_window::Chosen::Use(sql)) => {
                ui.sql.set_text(&sql);
                ui.sql.focus();
            }
            Some(crate::history_window::Chosen::Query(sql)) => {
                QueryWindowUi::show(ui.hwnd, QueryWindow::new(self.conn.clone(), &self.database, &sql));
            }
            None => {}
        }
    }

    /// Display Plan (Ctrl+L): the plan the database chooses for the query, without running it.
    fn plan(&mut self, ui: &QueryWindowUi) {
        let sql = ui.sql.text();
        if sql.trim().is_empty() {
            return;
        }
        let (c, db) = (self.conn.clone(), self.database.clone());
        match phai_ui::dialogs::wait_for(Some(ui.hwnd), t("Plan"), t("Running..."), move |_| c.plan(Some(&db).filter(|d| !d.is_empty()).map(|d| d.as_str()), &sql)) {
            Some(Ok(steps)) => {
                self.area(ui).show_plan(&steps);
                ui.status.set_part_text(0, &tf("Plan: {0} step(s)", &[&steps.len()]));
            }
            Some(Err(e)) => ui.status.set_part_text(0, &tf("Error: {0}", &[&e])),
            None => ui.status.set_part_text(0, t("Cancelled")),
        }
    }

    /// Another result set chosen: it in the grid.
    fn set_chosen(&mut self, ui: &QueryWindowUi) {
        if let Some(i) = ui.sets.selected_index() {
            self.area(ui).show_set(&self.batch, i);
        }
    }

    /// As text, or the grid.
    fn as_text_clicked(&mut self, ui: &QueryWindowUi) {
        self.area(ui).mode();
    }

    fn open_sql(&mut self, ui: &QueryWindowUi) {
        let Some(p) = ui.open_file("SQL files|*.sql|All files|*.*") else { return };
        match std::fs::read_to_string(&p) {
            Ok(text) => {
                ui.sql.set_text(&text.replace("\r\n", "\n").replace('\n', "\r\n"));
                self.file = Some(p);
                self.say_title(ui);
            }
            Err(e) => ui.alert(&e.to_string()),
        }
    }

    fn save_sql(&mut self, ui: &QueryWindowUi) {
        let name = self.file.as_ref().and_then(|f| f.file_name()).map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "query.sql".into());
        let Some(p) = ui.save_file("SQL files|*.sql|All files|*.*", &name) else { return };
        match std::fs::write(&p, ui.sql.text()) {
            Ok(()) => {
                self.file = Some(p);
                self.say_title(ui);
                ui.status.set_part_text(0, t("Saved"));
            }
            Err(e) => ui.alert(&e.to_string()),
        }
    }

    fn export_csv(&mut self, ui: &QueryWindowUi) {
        let Some(p) = ui.save_file("CSV files|*.csv", "result.csv") else { return };
        match ui.results.export_csv(&p) {
            Ok(()) => ui.status.set_part_text(0, &tf("Saved {0}", &[&p.display()])),
            Err(e) => ui.alert(&e.to_string()),
        }
    }

    fn close_window(&mut self, ui: &QueryWindowUi) {
        ui.close();
    }
}
