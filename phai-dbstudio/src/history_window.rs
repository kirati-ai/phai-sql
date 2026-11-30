//! HistoryWindow: the queries run, the latest first - found by their words, shown whole, given back
//! to the SQL box they are wanted in (Use) or opened in a Query window. The window itself is in
//! history_window_ui.rs, which Phai Studio writes from history_window.phf.

use crate::history::{self, Entry};
use crate::history_window_ui::{HistoryWindowEvents, HistoryWindowUi};
use phai_ui::form::DialogResult;
use phai_ui::prelude::*;

/// What the person chose to do with a query.
#[derive(Clone, Debug, PartialEq)]
pub enum Chosen {
    /// Put back in the SQL box the window was opened from.
    Use(String),
    /// Opened in a new Query window.
    Query(String),
}

#[derive(Default)]
pub struct HistoryWindow {
    all: Vec<Entry>,
    /// The entries shown, by their place in `all` (the latest first).
    shown: Vec<usize>,
    /// What was chosen, read after the window closes.
    pub chosen: Option<Chosen>,
}

impl HistoryWindow {
    fn fill(&mut self, ui: &HistoryWindowUi) {
        self.shown = history::find(&self.all, &ui.find.text());
        let rows: Vec<Vec<String>> = self.shown.iter().map(|&i| {
            let e = &self.all[i];
            vec![e.when.clone(), e.place.clone(), format!("{:.2} s", e.seconds), e.result.clone(), history::first_line(&e.sql)]
        }).collect();
        ui.entries.fill(&rows);
        ui.count.set_text(&tf("{0} of {1} query(ies)", &[&self.shown.len(), &self.all.len()]));
        if !rows.is_empty() {
            ui.entries.select_row(0);
        }
        self.entry_chosen(ui);
    }

    /// The entry chosen in the list, by its place in `all`.
    fn chosen_entry(&self, ui: &HistoryWindowUi) -> Option<usize> {
        ui.entries.selected_row().and_then(|r| self.shown.get(r).copied())
    }
}

impl HistoryWindowEvents for HistoryWindow {
    fn loaded(&mut self, ui: &HistoryWindowUi) {
        self.all = history::load();
        self.fill(ui);
        ui.find.focus();
    }

    fn find_changed(&mut self, ui: &HistoryWindowUi) {
        self.fill(ui);
    }

    /// The query chosen, whole, under the list.
    fn entry_chosen(&mut self, ui: &HistoryWindowUi) {
        let sql = self.chosen_entry(ui).map(|i| self.all[i].sql.replace('\n', "\r\n")).unwrap_or_default();
        ui.preview.set_text(&sql);
        for b in [ui.use_query, ui.open_query, ui.delete] {
            b.set_enabled(!sql.is_empty());
        }
    }

    /// Use: the query (as it stands in the box below - it may have been changed there) back in
    /// the SQL box the window came from.
    fn use_clicked(&mut self, ui: &HistoryWindowUi) {
        let sql = ui.preview.text();
        if sql.trim().is_empty() {
            return;
        }
        self.chosen = Some(Chosen::Use(sql));
        phai_ui::form::close_with(ui.hwnd, DialogResult::Ok);
    }

    fn open_query_clicked(&mut self, ui: &HistoryWindowUi) {
        let sql = ui.preview.text();
        if sql.trim().is_empty() {
            return;
        }
        self.chosen = Some(Chosen::Query(sql));
        phai_ui::form::close_with(ui.hwnd, DialogResult::Ok);
    }

    fn delete_clicked(&mut self, ui: &HistoryWindowUi) {
        let Some(i) = self.chosen_entry(ui) else { return };
        self.all.remove(i);
        history::save(&self.all);
        self.fill(ui);
    }

    fn clear_all_clicked(&mut self, ui: &HistoryWindowUi) {
        if self.all.is_empty() || !ui.confirm(&tf("Forget all {0} queries run?", &[&self.all.len()])) {
            return;
        }
        self.all.clear();
        history::save(&self.all);
        self.fill(ui);
    }
}
