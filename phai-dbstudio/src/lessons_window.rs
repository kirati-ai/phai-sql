//! LessonsWindow: Help > SQL Lessons. On the left the guide's pages - the story of what SQL is,
//! where to start and the practice data, then the lessons; on the right the page itself, as a web
//! page (guide.rs, shown by WebView2), and under it a SQL box. A page's Try it button sends its
//! SQL here: it goes into the box and runs. Run runs the box on the practice data; Plan shows the
//! plan; Check My Answer compares the box with the lesson's answer, each on a fresh copy of the
//! practice data (lessons.rs); Show Answer puts one right answer in the box. The page reached is
//! remembered for next time. The window itself is in lessons_window_ui.rs, which Phai Studio
//! writes from lessons_window.phf.

use std::path::{Path, PathBuf};
use std::time::Instant;

use crate::lessons::{self, Lesson, Verdict, LESSONS};
use crate::lessons_window_ui::{LessonsWindowEvents, LessonsWindowUi};
use phai_ui::prelude::*;

/// The story's pages before the lessons: their files, and their titles in English and Thai.
const STORY: [(&str, &str, &str); 3] = [("index.html", "What SQL is", "SQL คืออะไร"), ("start.html", "Where to start", "เริ่มจากตรงไหน"), ("practice-data.html", "The practice shop", "ข้อมูลร้านค้าฝึกหัด")];

#[derive(Default)]
pub struct LessonsWindow {
    /// The page shown: the story's first, then the lessons.
    at: usize,
    practice: PathBuf,
    /// Where the guide's pages are.
    guide: PathBuf,
}

/// A file as an address WebView2 opens: `file:///C:/.../index.html`, spaces and the like escaped.
fn file_url(p: &Path) -> String {
    let s = p.to_string_lossy().replace('\\', "/");
    let mut out = String::from("file:///");
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"/:._-~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

impl LessonsWindow {
    fn pages() -> usize {
        STORY.len() + LESSONS.len()
    }

    /// The lesson page `i` is, or `None` for a page of the story.
    fn lesson(i: usize) -> Option<&'static Lesson> {
        i.checked_sub(STORY.len()).and_then(|k| LESSONS.get(k))
    }

    fn title(i: usize) -> &'static str {
        match Self::lesson(i) {
            Some(l) => l.title.now(),
            None => {
                let (_, en, th) = STORY[i];
                if phai_ui::text::is_thai() {
                    th
                } else {
                    en
                }
            }
        }
    }

    fn file(i: usize) -> String {
        match i.checked_sub(STORY.len()) {
            Some(k) => crate::guide::lesson_file(k),
            None => STORY[i].0.to_string(),
        }
    }

    /// The pages' titles in the list, in the language now, the page shown chosen.
    fn fill_list(&self, ui: &LessonsWindowUi) {
        ui.lessons.items_clear();
        for i in 0..Self::pages() {
            ui.lessons.items_add(Self::title(i));
        }
        ui.lessons.set_selected_index(Some(self.at));
    }

    /// The guide's pages made (again) in the language now.
    fn make_guide(&mut self, ui: &LessonsWindowUi) {
        let dir = crate::guide::folder();
        match phai_ui::dialogs::wait_for(Some(ui.hwnd), t("Please wait"), t("Making the lessons..."), move |_| crate::guide::build(&dir)) {
            Some(Ok(first)) => self.guide = first.parent().map(Path::to_path_buf).unwrap_or_default(),
            Some(Err(e)) => ui.alert(&tf("The lessons could not be made: {0}", &[&e])),
            None => {}
        }
    }

    /// Page `i` shown: the page itself, its example in the box, what can be done on it.
    fn show(&mut self, ui: &LessonsWindowUi, i: usize) {
        self.at = i.min(Self::pages() - 1);
        ui.lessons.set_selected_index(Some(self.at));
        ui.page.navigate(&file_url(&self.guide.join(Self::file(self.at))));
        let lesson = Self::lesson(self.at);
        ui.sql.set_text(lesson.map(|l| l.example).unwrap_or(""));
        for b in [ui.check_button, ui.answer_button, ui.example_button] {
            b.set_enabled(lesson.is_some());
        }
        self.say(ui, "", None);
        ui.results.rows_clear();
        ui.results.set_columns(&[(t("Result"), 200)]);
        ui.previous_button.set_enabled(self.at > 0);
        ui.next_button.set_enabled(self.at + 1 < Self::pages());
        let where_ = match self.at.checked_sub(STORY.len()) {
            Some(k) => tf("Lesson {0} of {1}", &[&(k + 1), &LESSONS.len()]),
            None => t("Start here").to_string(),
        };
        ui.status.set_part_text(0, &where_);
        crate::saved::set_setting("lesson", &self.at.to_string());
    }

    /// `words` under the buttons: green when right, the accent when not yet.
    fn say(&self, ui: &LessonsWindowUi, words: &str, right: Option<bool>) {
        let colour = match right {
            Some(true) => "color: #2e9b5f",
            Some(false) => "color: var(--accent)",
            None => "",
        };
        let _ = phai_ui::win::set_own_style(ui.said.hwnd(), colour);
        ui.said.set_text(words);
    }
}

impl LessonsWindowEvents for LessonsWindow {
    fn loaded(&mut self, ui: &LessonsWindowUi) {
        crate::engine::install();
        match lessons::ensure() {
            Ok(p) => self.practice = p,
            Err(e) => {
                self.practice = lessons::practice_path();
                ui.alert(&tf("The practice data could not be made: {0}", &[&e]));
            }
        }
        self.make_guide(ui);
        ui.status.set_part_text(1, &tf("Practice data: {0}", &[&self.practice.display()]));
        crate::options::apply_to_results(&[ui.results], &[]);
        self.at = crate::saved::setting("lesson").and_then(|v| v.parse().ok()).unwrap_or(0).min(Self::pages() - 1);
        self.fill_list(ui);
        self.show(ui, self.at);
        // Options changed while it is open: its words, and the pages made again in the language now.
        let inv = ui.invoker();
        crate::options::on_change(move || {
            LessonsWindowUi::begin_invoke::<LessonsWindow>(inv, |w, ui| {
                ui.relabel();
                phai_ui::win::retheme(ui.hwnd);
                crate::options::apply_to_results(&[ui.results], &[]);
                w.make_guide(ui);
                w.fill_list(ui);
                let at = w.at;
                w.show(ui, at);
                ui.status.set_part_text(1, &tf("Practice data: {0}", &[&w.practice.display()]));
            })
        });
    }

    fn lesson_chosen(&mut self, ui: &LessonsWindowUi) {
        if let Some(i) = ui.lessons.selected_index() {
            if i != self.at {
                self.show(ui, i);
            }
        }
    }

    fn previous(&mut self, ui: &LessonsWindowUi) {
        if self.at > 0 {
            self.show(ui, self.at - 1);
        }
    }

    fn next(&mut self, ui: &LessonsWindowUi) {
        if self.at + 1 < Self::pages() {
            self.show(ui, self.at + 1);
        }
    }

    /// A page's Try it button: its SQL in the box, and run.
    fn page_message(&mut self, ui: &LessonsWindowUi) {
        let sql = ui.page.message();
        if sql.trim().is_empty() {
            return;
        }
        ui.sql.set_text(&sql.replace("\r\n", "\n").replace('\n', "\r\n"));
        self.run(ui);
    }

    /// The box run on the practice data: the last rows it gave in the grid, what it did said.
    fn run(&mut self, ui: &LessonsWindowUi) {
        let sql = ui.sql.text();
        if sql.trim().is_empty() {
            return;
        }
        let c = lessons::conn(&self.practice);
        let began = Instant::now();
        let Some(b) = phai_ui::dialogs::wait_for(Some(ui.hwnd), t("SQL"), t("Running..."), move |_| c.query_sets(None, &sql)) else { return };
        let took = began.elapsed().as_secs_f64();
        crate::options::done_sound();
        ui.results.rows_clear();
        match b.sets.iter().rev().find(|g| !g.columns.is_empty()) {
            Some(g) => crate::query_window::fill_result(ui.results, g),
            None => ui.results.set_columns(&[(t("Result"), 200)]),
        }
        let summary = crate::results::summary(&b, took);
        self.say(ui, &summary, b.error.as_ref().map(|_| false));
    }

    /// The plan the database chooses for the box, a step a line.
    fn plan(&mut self, ui: &LessonsWindowUi) {
        let sql = ui.sql.text();
        let c = lessons::conn(&self.practice);
        match phai_ui::dialogs::wait_for(Some(ui.hwnd), t("Plan"), t("Running..."), move |_| c.plan(Some("main"), &sql)) {
            Some(Ok(steps)) => {
                let lines = crate::results::plan_lines(&steps);
                ui.results.rows_clear();
                ui.results.set_columns(&[(t("Step"), 50), (t("Plan"), 640)]);
                ui.results.fill(&lines.iter().enumerate().map(|(i, l)| vec![(i + 1).to_string(), l.clone()]).collect::<Vec<_>>());
                self.say(ui, &tf("Plan: {0} step(s)", &[&steps.len()]), None);
            }
            Some(Err(e)) => self.say(ui, &tf("Error: {0}", &[&e]), Some(false)),
            None => {}
        }
    }

    /// The box checked against the lesson's answer, each on a fresh copy of the practice data.
    fn check(&mut self, ui: &LessonsWindowUi) {
        let Some(lesson) = Self::lesson(self.at) else { return };
        let sql = ui.sql.text();
        let Some(verdict) = phai_ui::dialogs::wait_for(Some(ui.hwnd), t("Check My Answer"), t("Running..."), move |_| lessons::check(lesson, &sql)) else { return };
        match verdict {
            Ok(Verdict::Correct) if self.at + 1 < Self::pages() => self.say(ui, t("Correct! Well done - go on to the next lesson when you are ready."), Some(true)),
            Ok(Verdict::Correct) => self.say(ui, t("Correct! That was the last lesson - well done."), Some(true)),
            Ok(Verdict::NotYet(why)) => self.say(ui, &tf("Not yet: {0}", &[&why]), Some(false)),
            Err(e) => self.say(ui, &tf("Error: {0}", &[&e]), Some(false)),
        }
    }

    fn show_example(&mut self, ui: &LessonsWindowUi) {
        if let Some(l) = Self::lesson(self.at) {
            ui.sql.set_text(l.example);
            ui.sql.focus();
        }
    }

    fn show_answer(&mut self, ui: &LessonsWindowUi) {
        if let Some(l) = Self::lesson(self.at) {
            ui.sql.set_text(l.answer);
            self.say(ui, t("One right answer - others can be right too. Press Run to see what it gives."), None);
        }
    }

    fn open_query(&mut self, ui: &LessonsWindowUi) {
        let q = crate::query_window::QueryWindow::new(lessons::conn(&self.practice), "main", &ui.sql.text());
        crate::query_window_ui::QueryWindowUi::show(ui.hwnd, q);
    }

    /// The practice data made again as it starts, once the person says so.
    fn reset(&mut self, ui: &LessonsWindowUi) {
        if !ui.confirm(t("Make the practice data again as it starts? What you changed with Run is gone.")) {
            return;
        }
        crate::engine::forget(&self.practice.to_string_lossy());
        match lessons::make(&self.practice) {
            Ok(()) => self.say(ui, t("The practice data is as it starts again."), Some(true)),
            Err(e) => self.say(ui, &tf("Error: {0}", &[&e]), Some(false)),
        }
    }

    fn close_window(&mut self, ui: &LessonsWindowUi) {
        ui.close();
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_file_as_an_address() {
        assert_eq!(super::file_url(std::path::Path::new(r"C:\Users\a b\Phai Database Studio\lessons\guide\index.html")), "file:///C:/Users/a%20b/Phai%20Database%20Studio/lessons/guide/index.html");
    }
}
