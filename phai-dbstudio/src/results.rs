//! A script's results as SSMS shows them: each statement its own result set (chosen in a list
//! when there are several), shown in a grid or as text, and Messages - what each statement did,
//! the error that stopped it, how long it took. The table's and the database's SQL tabs and the
//! Query window all show them this way.

use phai_data::{Batch, Grid};
use phai_ui::prelude::*;

/// What a result set did, in Messages' words: `(3 row(s))`, `(2 row(s) affected)`.
fn said(g: &Grid) -> String {
    if g.columns.is_empty() {
        tf("({0} row(s) affected)", &[&g.affected])
    } else if g.cut {
        tf("(the first {0} rows; more came)", &[&g.rows.len()])
    } else {
        tf("({0} row(s))", &[&g.rows.len()])
    }
}

/// Messages: a line for each statement, the error that stopped it, how long it all took.
pub fn messages(b: &Batch, seconds: f64) -> String {
    let mut lines: Vec<String> = b.sets.iter().map(said).collect();
    if let Some(e) = &b.error {
        lines.push(tf("Error: {0}", &[e]));
    }
    lines.push(String::new());
    lines.push(tf("Completed in {0} s", &[&format!("{seconds:.3}")]));
    lines.join("\r\n")
}

/// A result set as text, as SSMS's Results to Text and Tools > Options say: the headings (when
/// asked for) and a line of dashes, the rows - each value cut at the most characters a column
/// shows; in columns as wide as their widest value, or between commas, tabs or spaces - then how
/// many rows.
fn set_as_text(g: &Grid) -> String {
    set_as_text_with(g, &crate::options::get())
}

fn set_as_text_with(g: &Grid, o: &crate::options::Options) -> String {
    if g.columns.is_empty() {
        return said(g);
    }
    let n = g.columns.len();
    let most = o.text_width.max(1);
    let cell = |s: &str| -> String { s.replace(['\r', '\n'], " ").chars().take(most).collect() };
    let mut out = Vec::new();
    match o.text_format.separator() {
        Some(sep) => {
            let line = |cells: &[String]| (0..n).map(|i| cell(cells.get(i).map(String::as_str).unwrap_or(""))).collect::<Vec<_>>().join(sep);
            if o.text_headers {
                out.push(line(&g.columns));
            }
            out.extend(g.rows.iter().map(|r| line(r)));
        }
        None => {
            let mut widths: Vec<usize> = if o.text_headers { g.columns.iter().map(|c| cell(c).chars().count()).collect() } else { vec![0; n] };
            for row in &g.rows {
                for (i, v) in row.iter().enumerate().take(n) {
                    widths[i] = widths[i].max(cell(v).chars().count());
                }
            }
            let line = |cells: &[String]| -> String {
                let parts: Vec<String> = (0..n).map(|i| format!("{:<w$}", cell(cells.get(i).map(String::as_str).unwrap_or("")), w = widths[i])).collect();
                parts.join(" ").trim_end().to_string()
            };
            if o.text_headers {
                out.push(line(&g.columns));
                out.push(widths.iter().map(|w| "-".repeat(*w)).collect::<Vec<_>>().join(" "));
            }
            out.extend(g.rows.iter().map(|r| line(r)));
        }
    }
    out.push(String::new());
    out.push(said(g));
    out.join("\r\n")
}

/// Every result set as text, one after another, then the error if one stopped it.
pub fn as_text(b: &Batch) -> String {
    let mut parts: Vec<String> = b.sets.iter().map(set_as_text).collect();
    if let Some(e) = &b.error {
        parts.push(tf("Error: {0}", &[e]));
    }
    parts.join("\r\n\r\n")
}

/// A result set's line in the list: `Result 2: 3 row(s)`.
pub fn set_label(i: usize, g: &Grid) -> String {
    let what = if g.columns.is_empty() { tf("{0} row(s) affected", &[&g.affected]) } else { tf("{0} row(s)", &[&g.rows.len()]) };
    tf("Result {0}: {1}", &[&(i + 1), &what])
}

/// The result set shown first: the first with rows, else the last (what the script ended with).
pub fn first_shown(b: &Batch) -> usize {
    b.sets.iter().position(|g| !g.columns.is_empty()).unwrap_or(b.sets.len().saturating_sub(1))
}

/// The controls that show a script's results.
#[derive(Clone, Copy)]
pub struct Area {
    pub grid: phai_ui::ctl::Grid,
    pub text: phai_ui::ctl::TextBox,
    pub sets: phai_ui::ctl::ComboBox,
    pub as_text: phai_ui::ctl::CheckBox,
    pub messages: phai_ui::ctl::TextBox,
}

impl Area {
    /// `b` shown: the list of its sets (when there are several), the first worth seeing in the
    /// grid, all of them as text, Messages.
    pub fn show(&self, b: &Batch, seconds: f64) {
        self.sets.items_clear();
        for (i, g) in b.sets.iter().enumerate() {
            self.sets.items_add(&set_label(i, g));
        }
        self.sets.set_visible(b.sets.len() > 1);
        let first = first_shown(b);
        if !b.sets.is_empty() {
            self.sets.set_selected_index(Some(first));
        }
        self.show_set(b, first);
        self.text.set_text(&as_text(b));
        self.messages.set_text(&messages(b, seconds));
        self.mode();
    }

    /// Result set `i` in the grid; the error in it when there is none to show.
    pub fn show_set(&self, b: &Batch, i: usize) {
        self.grid.rows_clear();
        match b.sets.get(i) {
            Some(g) => crate::query_window::fill_result(self.grid, g),
            None => {
                if let Some(e) = &b.error {
                    self.grid.set_columns(&[(t("Error"), 600)]);
                    self.grid.rows_add(&[e]);
                }
            }
        }
    }

    /// The grid, or the text, as "As text" says.
    pub fn mode(&self) {
        let text = self.as_text.checked();
        self.text.set_visible(text);
        self.grid.set_visible(!text);
    }
}

/// A plan's steps as lines of a tree: each indented by its depth, `└─` before a step under
/// another.
pub fn plan_lines(steps: &[(usize, String)]) -> Vec<String> {
    steps.iter().map(|(d, s)| if *d == 0 { s.clone() } else { format!("{}\u{2514}\u{2500} {s}", "   ".repeat(d - 1)) }).collect()
}

impl Area {
    /// A query's plan (it was not run): its steps as a tree in the grid and as text, Messages
    /// saying so.
    pub fn show_plan(&self, steps: &[(usize, String)]) {
        let lines = plan_lines(steps);
        self.sets.items_clear();
        self.sets.set_visible(false);
        self.grid.suspend_layout();
        self.grid.set_columns(&[(t("Step"), 50), (t("Plan"), 760)]);
        self.grid.fill(&lines.iter().enumerate().map(|(i, l)| vec![(i + 1).to_string(), l.clone()]).collect::<Vec<_>>());
        self.grid.resume_layout();
        self.text.set_text(&lines.join("\r\n"));
        self.messages.set_text(t("The plan the database chose for the query; the query was not run."));
        self.mode();
    }
}

/// Whether a script changed something (the explorer is read again then): a statement without rows.
pub fn changed(b: &Batch) -> bool {
    b.sets.iter().any(|g| g.columns.is_empty())
}

/// The status line for a script: the shown set's summary, or the error; how long it took.
pub fn summary(b: &Batch, seconds: f64) -> String {
    match (&b.error, b.sets.get(first_shown(b))) {
        (Some(e), _) => tf("Error: {0}", &[e]),
        (None, Some(g)) => format!("{} \u{00B7} {seconds:.2} s", crate::query_window::summary(g)),
        (None, None) => format!("{seconds:.2} s"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grid(cols: &[&str], rows: &[&[&str]]) -> Grid {
        Grid { columns: cols.iter().map(|s| s.to_string()).collect(), rows: rows.iter().map(|r| r.iter().map(|s| s.to_string()).collect()).collect(), affected: 0, cut: false }
    }

    #[test]
    fn messages_say_what_each_statement_did() {
        let b = Batch { sets: vec![Grid { affected: 2, ..Default::default() }, grid(&["id"], &[&["1"], &["2"], &["3"]])], error: Some("no such table: x".into()) };
        let m = messages(&b, 0.0123);
        assert_eq!(m, "(2 row(s) affected)\r\n(3 row(s))\r\nError: no such table: x\r\n\r\nCompleted in 0.012 s");
        assert_eq!(first_shown(&b), 1, "the first with rows");
        assert!(changed(&b));
        assert_eq!(set_label(0, &b.sets[0]), "Result 1: 2 row(s) affected");
        assert_eq!(summary(&b, 1.0), "Error: no such table: x");
    }

    #[test]
    fn a_plan_as_a_tree() {
        let steps = vec![(0, "COMPOUND QUERY".to_string()), (1, "LEFT-MOST SUBQUERY".to_string()), (2, "SCAN t".to_string())];
        assert_eq!(plan_lines(&steps), vec!["COMPOUND QUERY", "\u{2514}\u{2500} LEFT-MOST SUBQUERY", "   \u{2514}\u{2500} SCAN t"]);
    }

    #[test]
    fn results_as_text_line_up() {
        let b = Batch { sets: vec![grid(&["id", "name"], &[&["1", "Anan"], &["12", "ไทย"]]), Grid { affected: 1, ..Default::default() }], error: None };
        assert_eq!(as_text(&b), "id name\r\n-- ----\r\n1  Anan\r\n12 ไทย\r\n\r\n(2 row(s))\r\n\r\n(1 row(s) affected)");
    }

    /// Tools > Options > Results to Text: the format, the headings, a column's most characters.
    #[test]
    fn results_as_text_as_options_say() {
        use crate::options::{Options, TextFormat};
        let g = grid(&["id", "name"], &[&["1", "Anan"], &["12", "ไทยมาก"]]);
        let with = |o: Options| set_as_text_with(&g, &o);
        assert_eq!(with(Options { text_format: TextFormat::Comma, ..Options::default() }), "id,name\r\n1,Anan\r\n12,ไทยมาก\r\n\r\n(2 row(s))");
        assert_eq!(with(Options { text_format: TextFormat::Tab, text_headers: false, ..Options::default() }), "1\tAnan\r\n12\tไทยมาก\r\n\r\n(2 row(s))");
        assert_eq!(with(Options { text_headers: false, text_width: 3, ..Options::default() }), "1  Ana\r\n12 ไทย\r\n\r\n(2 row(s))");
        assert_eq!(with(Options { text_width: 2, ..Options::default() }), "id na\r\n-- --\r\n1  An\r\n12 ไท\r\n\r\n(2 row(s))");
    }
}
