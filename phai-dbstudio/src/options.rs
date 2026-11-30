//! Tools > Options, as SSMS's: Phai Database Studio's settings, kept in `settings.txt` beside the
//! connections (`option.<name> = value`), applied as they are chosen. The window that shows them
//! is options_window.rs; this is what they are, what they start as, and where each one acts.
//!
//! - **Environment**: the language (English, Thai); the fonts of the SQL boxes, of the results'
//!   grids and of results as text (SSMS's Fonts and Colors: Text Editor, Grid Results, Text
//!   Results).
//! - **Text Editor > SQL**: line numbers, the matching bracket, a tab's width, spaces or tabs.
//! - **Query Execution**: how many rows a result keeps (SSMS's SET ROWCOUNT), how long a
//!   statement may run on a phai-sql file (the engine's time limit; a server's own settings stay
//!   its own).
//! - **Query Results**: results to the grid or to text first, a sound when a query is done; the
//!   grid's copy with its column headings; text's format, its headings, a column's widest.
//! - **Object Explorer > Commands**: Select Top <n> Rows, Edit Top <n> Rows, Browse's page.

use std::sync::RwLock;
use std::time::Duration;

/// How Results to Text writes its columns, as SSMS's Output format.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum TextFormat {
    /// Each column as wide as its widest value, a space between.
    #[default]
    Aligned,
    Comma,
    Tab,
    Space,
}

impl TextFormat {
    pub const ALL: [TextFormat; 4] = [TextFormat::Aligned, TextFormat::Comma, TextFormat::Tab, TextFormat::Space];

    fn word(self) -> &'static str {
        match self {
            TextFormat::Aligned => "aligned",
            TextFormat::Comma => "comma",
            TextFormat::Tab => "tab",
            TextFormat::Space => "space",
        }
    }

    fn of_word(w: &str) -> Option<TextFormat> {
        TextFormat::ALL.into_iter().find(|f| f.word() == w)
    }

    /// What is between two values on a line; `None` for aligned columns.
    pub fn separator(self) -> Option<&'static str> {
        match self {
            TextFormat::Aligned => None,
            TextFormat::Comma => Some(","),
            TextFormat::Tab => Some("\t"),
            TextFormat::Space => Some(" "),
        }
    }
}

/// Phai Database Studio's settings, as Tools > Options shows them.
#[derive(Clone, Debug, PartialEq)]
pub struct Options {
    // Environment > General
    pub thai: bool,
    // Environment > Fonts and Colors
    pub editor_font: String,
    pub editor_pt: i32,
    pub grid_font: String,
    pub grid_pt: i32,
    pub text_font: String,
    pub text_pt: i32,
    // Text Editor > SQL
    pub line_numbers: bool,
    /// The bracket by the caret and its match, boxed.
    pub braces: bool,
    pub tab_size: usize,
    /// Tab types spaces; off, a tab character.
    pub spaces: bool,
    // Query Execution > General
    /// Rows a result keeps at most (SET ROWCOUNT).
    pub result_rows: usize,
    /// Seconds a statement may run on a phai-sql file; 0, as long as it takes.
    pub timeout: u32,
    // Query Results > General
    /// Results to text first, not to the grid.
    pub to_text: bool,
    /// A sound when a query is done.
    pub beep: bool,
    // Query Results > Results to Grid
    /// Copying from a results grid takes the column headings too.
    pub copy_headers: bool,
    // Query Results > Results to Text
    pub text_format: TextFormat,
    pub text_headers: bool,
    /// The most characters of a value shown in a column.
    pub text_width: usize,
    // Object Explorer > Commands
    pub select_top: usize,
    pub edit_top: usize,
    /// Rows on a page of the Browse tab.
    pub browse_page: usize,
}

impl Default for Options {
    /// As Phai Database Studio was before it had Options: nothing looks different until one is
    /// changed.
    fn default() -> Options {
        let editor = phai_editor::prefs::Prefs::default();
        Options {
            thai: false,
            editor_font: editor.font,
            editor_pt: 10,
            grid_font: "Segoe UI".into(),
            grid_pt: 9,
            text_font: "Consolas".into(),
            text_pt: 9,
            line_numbers: editor.line_numbers,
            braces: editor.braces,
            tab_size: editor.tab_size,
            spaces: editor.spaces,
            result_rows: phai_data::MAX_ROWS,
            timeout: 0,
            to_text: false,
            beep: false,
            copy_headers: true,
            text_format: TextFormat::Aligned,
            text_headers: true,
            text_width: 60,
            select_top: 1000,
            edit_top: phai_data::MAX_ROWS,
            browse_page: 25,
        }
    }
}

/// The least and most each number may be, as the Options window's boxes allow.
pub const POINTS: (i32, i32) = (6, 40);
pub const TAB_SIZE: (usize, usize) = (1, 16);
pub const ROWS: (usize, usize) = (1, 1_000_000);
pub const TIMEOUT: (u32, u32) = (0, 86_400);
pub const TEXT_WIDTH: (usize, usize) = (1, 8192);
pub const PAGE: (usize, usize) = (5, 1000);

impl Options {
    /// Every number within what it may be; a font named, else the one it starts as.
    pub fn clamped(mut self) -> Options {
        let d = Options::default();
        for (f, def) in [(&mut self.editor_font, d.editor_font), (&mut self.grid_font, d.grid_font), (&mut self.text_font, d.text_font)] {
            if f.trim().is_empty() {
                *f = def;
            }
        }
        for p in [&mut self.editor_pt, &mut self.grid_pt, &mut self.text_pt] {
            *p = (*p).clamp(POINTS.0, POINTS.1);
        }
        self.tab_size = self.tab_size.clamp(TAB_SIZE.0, TAB_SIZE.1);
        self.result_rows = self.result_rows.clamp(ROWS.0, ROWS.1);
        self.timeout = self.timeout.clamp(TIMEOUT.0, TIMEOUT.1);
        self.text_width = self.text_width.clamp(TEXT_WIDTH.0, TEXT_WIDTH.1);
        self.select_top = self.select_top.clamp(ROWS.0, ROWS.1);
        self.edit_top = self.edit_top.clamp(ROWS.0, ROWS.1);
        self.browse_page = self.browse_page.clamp(PAGE.0, PAGE.1);
        self
    }

    /// As `settings.txt` keeps them: a name and its value each.
    pub fn to_pairs(&self) -> Vec<(&'static str, String)> {
        let b = |v: bool| if v { "true" } else { "false" }.to_string();
        vec![
            ("thai", b(self.thai)),
            ("editor_font", self.editor_font.clone()),
            ("editor_pt", self.editor_pt.to_string()),
            ("grid_font", self.grid_font.clone()),
            ("grid_pt", self.grid_pt.to_string()),
            ("text_font", self.text_font.clone()),
            ("text_pt", self.text_pt.to_string()),
            ("line_numbers", b(self.line_numbers)),
            ("braces", b(self.braces)),
            ("tab_size", self.tab_size.to_string()),
            ("spaces", b(self.spaces)),
            ("result_rows", self.result_rows.to_string()),
            ("timeout", self.timeout.to_string()),
            ("to_text", b(self.to_text)),
            ("beep", b(self.beep)),
            ("copy_headers", b(self.copy_headers)),
            ("text_format", self.text_format.word().to_string()),
            ("text_headers", b(self.text_headers)),
            ("text_width", self.text_width.to_string()),
            ("select_top", self.select_top.to_string()),
            ("edit_top", self.edit_top.to_string()),
            ("browse_page", self.browse_page.to_string()),
        ]
    }

    /// From the names and values kept; what is missing or can't be read stays as it starts.
    pub fn from_pairs(get: impl Fn(&str) -> Option<String>) -> Options {
        let mut o = Options::default();
        let flag = |n: &str, v: &mut bool| {
            if let Some(s) = get(n) {
                *v = s == "true";
            }
        };
        flag("thai", &mut o.thai);
        flag("line_numbers", &mut o.line_numbers);
        flag("braces", &mut o.braces);
        flag("spaces", &mut o.spaces);
        flag("to_text", &mut o.to_text);
        flag("beep", &mut o.beep);
        flag("copy_headers", &mut o.copy_headers);
        flag("text_headers", &mut o.text_headers);
        for (n, v) in [("editor_font", &mut o.editor_font), ("grid_font", &mut o.grid_font), ("text_font", &mut o.text_font)] {
            if let Some(s) = get(n) {
                *v = s;
            }
        }
        for (n, v) in [("editor_pt", &mut o.editor_pt), ("grid_pt", &mut o.grid_pt), ("text_pt", &mut o.text_pt)] {
            if let Some(x) = get(n).and_then(|s| s.parse().ok()) {
                *v = x;
            }
        }
        for (n, v) in [("tab_size", &mut o.tab_size), ("result_rows", &mut o.result_rows), ("text_width", &mut o.text_width), ("select_top", &mut o.select_top), ("edit_top", &mut o.edit_top), ("browse_page", &mut o.browse_page)] {
            if let Some(x) = get(n).and_then(|s| s.parse().ok()) {
                *v = x;
            }
        }
        if let Some(x) = get("timeout").and_then(|s| s.parse().ok()) {
            o.timeout = x;
        }
        if let Some(f) = get("text_format").and_then(|s| TextFormat::of_word(&s)) {
            o.text_format = f;
        }
        o.clamped()
    }
}

static CURRENT: RwLock<Option<Options>> = RwLock::new(None);

/// The settings now.
pub fn get() -> Options {
    CURRENT.read().ok().and_then(|o| o.clone()).unwrap_or_default()
}

/// The settings kept read at start (`--thai` on the command line still shows Thai for that run),
/// and what acts through the libraries set: the language, the code editor, the rows a result keeps.
pub fn load() {
    let mut o = Options::from_pairs(|n| crate::saved::setting(&format!("option.{n}")));
    if std::env::args().any(|a| a == "--thai") {
        o.thai = true;
    }
    put(o);
}

/// New settings: kept for next time, and set where the libraries hold them. Each window then
/// takes the rest (fonts, the grids' copy) through its own `apply_options`.
pub fn set(o: Options) {
    let o = o.clamped();
    crate::saved::set_settings(&o.to_pairs().into_iter().map(|(n, v)| (format!("option.{n}"), v)).collect::<Vec<_>>());
    put(o);
}

fn put(o: Options) {
    phai_ui::text::set_thai(o.thai);
    let was = phai_editor::prefs::get();
    phai_editor::prefs::set(phai_editor::prefs::Prefs { tab_size: o.tab_size, spaces: o.spaces, line_numbers: o.line_numbers, braces: o.braces, font: o.editor_font.clone(), ..was });
    phai_editor::view::set_font_size(o.editor_pt);
    phai_data::set_result_rows(o.result_rows);
    if let Ok(mut w) = CURRENT.write() {
        *w = Some(o);
    }
}

/// How long a statement may run on a phai-sql file; `None`, as long as it takes.
pub fn time_limit() -> Option<Duration> {
    let s = get().timeout;
    (s > 0).then(|| Duration::from_secs(s as u64))
}

/// The grid's font and the text's on the controls that show results; the grid's copy with its
/// headings or not.
pub fn apply_to_results(grids: &[phai_ui::ctl::Grid], texts: &[phai_ui::ctl::TextBox]) {
    let o = get();
    for g in grids {
        let f = phai_ui::win::font_face(g.hwnd(), &o.grid_font, o.grid_pt);
        phai_ui::win::set_font(g.hwnd(), f);
        phai_ui::props::copy_headers(g.hwnd(), o.copy_headers);
    }
    for t in texts {
        let _ = phai_ui::win::set_own_style(t.hwnd(), &format!("font-family: \"{}\"; font-size: {}pt", o.text_font.replace('"', ""), o.text_pt));
    }
}

/// A query is done: the sound, when Options asks for it.
pub fn done_sound() {
    if get().beep {
        unsafe {
            let _ = windows::Win32::System::Diagnostics::Debug::MessageBeep(windows::Win32::UI::WindowsAndMessaging::MB_OK);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What is kept comes back as it was; what can't be read, or is out of bounds, comes back as
    /// it starts or within bounds.
    #[test]
    fn kept_and_read_back() {
        let o = Options { thai: true, editor_font: "Consolas".into(), editor_pt: 12, grid_pt: 11, line_numbers: false, tab_size: 2, spaces: false, result_rows: 5000, timeout: 30, to_text: true, beep: true, copy_headers: false, text_format: TextFormat::Tab, text_headers: false, text_width: 256, select_top: 200, edit_top: 100, browse_page: 50, ..Options::default() };
        let pairs = o.to_pairs();
        let back = Options::from_pairs(|n| pairs.iter().find(|(k, _)| *k == n).map(|(_, v)| v.clone()));
        assert_eq!(back, o);
        let odd = Options::from_pairs(|n| match n {
            "editor_pt" => Some("99".into()),
            "tab_size" => Some("x".into()),
            "result_rows" => Some("0".into()),
            "text_format" => Some("pipes".into()),
            "grid_font" => Some("  ".into()),
            _ => None,
        });
        assert_eq!((odd.editor_pt, odd.tab_size, odd.result_rows, odd.text_format, odd.grid_font.as_str()), (POINTS.1, Options::default().tab_size, 1, TextFormat::Aligned, "Segoe UI"));
        assert_eq!(Options::from_pairs(|_| None), Options::default());
    }
}
