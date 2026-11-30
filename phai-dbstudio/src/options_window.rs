//! OptionsWindow: Tools > Options, as SSMS's - the kinds of setting in a tree on the left
//! (Environment, Text Editor, Query Execution, Query Results, Object Explorer), each page's
//! settings on the right. OK keeps them (options.rs says where each one acts); Cancel leaves them
//! as they were; Reset All puts every page back as Phai Database Studio starts. The window itself
//! is in options_window_ui.rs, which Phai Studio writes from options_window.phf.

use crate::options::{Options, TextFormat, COLOR_ITEMS};
use crate::options_window_ui::{OptionsWindowEvents, OptionsWindowUi};
use phai_ui::ctl::Node;
use phai_ui::form::{close_with, DialogResult};
use phai_ui::prelude::*;

/// The tree: each kind and its pages, with the page of the tab control each one is.
const PAGES: [(&str, &[(&str, usize)]); 5] = [
    ("Environment", &[("General", 0), ("Fonts and Colors", 1)]),
    ("Text Editor", &[("SQL", 2)]),
    ("Query Execution", &[("General", 3)]),
    ("Query Results", &[("General", 4), ("Results to Grid", 5), ("Results to Text", 6)]),
    ("Object Explorer", &[("Commands", 7)]),
];

/// What Fonts and Colors shows the font of, as its Show settings for list has them.
const TEXT_EDITOR: usize = 0;
const GRID_RESULTS: usize = 1;
const TEXT_RESULTS: usize = 2;

#[derive(Default)]
pub struct OptionsWindow {
    /// The settings as OK left them; `None` when the window was cancelled.
    pub chosen: Option<Options>,
    /// The settings being changed: the fonts as they are chosen, the rest read at OK.
    work: Options,
    /// Each node of the tree: its page and its heading (`Query Results > Results to Text`).
    nodes: Vec<(Node, usize, String)>,
    /// The font Fonts and Colors shows now.
    font_for: usize,
    /// Filling the boxes: their changes are not choices.
    filling: bool,
    /// The colour item Fonts and Colors shows now (COLOR_ITEMS).
    color_item: usize,
}

impl OptionsWindow {
    pub fn new(o: Options) -> OptionsWindow {
        OptionsWindow { work: o, ..Default::default() }
    }

    /// The page `page` shown, with its heading.
    fn show(&mut self, ui: &OptionsWindowUi, page: usize, heading: &str) {
        ui.page_tabs.select_tab(page);
        ui.heading.set_text(heading);
    }

    /// The font and size of what Fonts and Colors shows now.
    fn font_of(&mut self, which: usize) -> (&mut String, &mut i32) {
        let o = &mut self.work;
        match which {
            GRID_RESULTS => (&mut o.grid_font, &mut o.grid_pt),
            TEXT_RESULTS => (&mut o.text_font, &mut o.text_pt),
            _ => (&mut o.editor_font, &mut o.editor_pt),
        }
    }

    /// Fonts and Colors for `which`: its font chosen in the list, its size, the sample in it.
    fn show_font(&mut self, ui: &OptionsWindowUi, which: usize) {
        self.font_for = which;
        let (face, pt) = self.font_of(which);
        let (face, pt) = (face.clone(), *pt);
        self.filling = true;
        ui.font_for.set_selected_index(Some(which));
        match ui.font_name.find_string_exact(&face) {
            Some(i) => ui.font_name.set_selected_index(Some(i)),
            // A font this computer does not have (settings from another one): named, not chosen.
            None => {
                let i = ui.font_name.items_add(&face);
                ui.font_name.set_selected_index(Some(i));
            }
        }
        ui.font_size.set_value(pt);
        self.filling = false;
        self.sample(ui);
    }

    fn sample(&mut self, ui: &OptionsWindowUi) {
        let (face, pt) = self.font_of(self.font_for);
        let _ = phai_ui::win::set_own_style(ui.sample.hwnd(), &format!("font-family: \"{}\"; font-size: {}pt", face.replace('"', ""), pt));
    }

    /// The colour item shown: its swatch and its value - the one chosen, else the theme's.
    fn show_color(&mut self, ui: &OptionsWindowUi) {
        let (_, var) = COLOR_ITEMS[self.color_item];
        let mut o = self.work.clone();
        o.theme = ui.theme.selected_index().unwrap_or(o.theme);
        let c = o.theme_color(var);
        let _ = phai_ui::win::set_own_style(ui.color_swatch.hwnd(), &format!("background: {c}"));
        let chosen = self.work.color(var).is_some();
        ui.color_value.set_text(&if chosen { c } else { format!("{c} ({})", t("Default")) });
        ui.default_color.set_enabled(chosen);
    }

    /// Every page's boxes as `o` has them.
    fn fill(&mut self, ui: &OptionsWindowUi, o: &Options) {
        self.work = o.clone();
        self.filling = true;
        ui.thai.set_checked(o.thai);
        ui.english.set_checked(!o.thai);
        ui.theme.set_selected_index(Some(o.theme));
        ui.line_numbers.set_checked(o.line_numbers);
        ui.braces.set_checked(o.braces);
        ui.tab_size.set_value(o.tab_size as i32);
        ui.spaces.set_checked(o.spaces);
        ui.keep_tabs.set_checked(!o.spaces);
        ui.result_rows.set_value(o.result_rows as i32);
        ui.timeout.set_value(o.timeout as i32);
        ui.destination.set_selected_index(Some(o.to_text as usize));
        ui.beep.set_checked(o.beep);
        ui.copy_headers.set_checked(o.copy_headers);
        ui.text_format.set_selected_index(TextFormat::ALL.iter().position(|f| *f == o.text_format));
        ui.text_headers.set_checked(o.text_headers);
        ui.text_width.set_value(o.text_width as i32);
        ui.select_top.set_value(o.select_top as i32);
        ui.edit_top.set_value(o.edit_top as i32);
        ui.browse_page.set_value(o.browse_page as i32);
        self.filling = false;
        self.show_font(ui, self.font_for);
        ui.color_items.set_selected_index(Some(self.color_item));
        self.show_color(ui);
    }

    /// The settings as the boxes say (the fonts as they were chosen).
    fn read(&self, ui: &OptionsWindowUi) -> Options {
        let n = |v: i32| v.max(0) as usize;
        Options {
            thai: ui.thai.checked(),
            theme: ui.theme.selected_index().unwrap_or(crate::options::THEME_LIGHT),
            line_numbers: ui.line_numbers.checked(),
            braces: ui.braces.checked(),
            tab_size: n(ui.tab_size.value()),
            spaces: ui.spaces.checked(),
            result_rows: n(ui.result_rows.value()),
            timeout: ui.timeout.value().max(0) as u32,
            to_text: ui.destination.selected_index() == Some(1),
            beep: ui.beep.checked(),
            copy_headers: ui.copy_headers.checked(),
            text_format: ui.text_format.selected_index().and_then(|i| TextFormat::ALL.get(i).copied()).unwrap_or_default(),
            text_headers: ui.text_headers.checked(),
            text_width: n(ui.text_width.value()),
            select_top: n(ui.select_top.value()),
            edit_top: n(ui.edit_top.value()),
            browse_page: n(ui.browse_page.value()),
            ..self.work.clone()
        }
        .clamped()
    }
}

impl OptionsWindowEvents for OptionsWindow {
    fn loaded(&mut self, ui: &OptionsWindowUi) {
        for f in phai_ui::win::font_names() {
            ui.font_name.items_add(&f);
        }
        for (kind, pages) in PAGES {
            let top = ui.pages.nodes_add(t(kind));
            let first = pages[0].1;
            self.nodes.push((top, first, format!("{} > {}", t(kind), t(pages[0].0))));
            for (name, page) in pages.iter() {
                let n = ui.pages.nodes_add_under(top, t(name));
                self.nodes.push((n, *page, format!("{} > {}", t(kind), t(name))));
            }
        }
        ui.pages.expand_all();
        let o = self.work.clone();
        self.fill(ui, &o);
        let (n, page, heading) = self.nodes[1].clone();
        ui.pages.select(n);
        self.show(ui, page, &heading);
    }

    /// A node chosen: its page; a kind's node shows its first page.
    fn page_chosen(&mut self, ui: &OptionsWindowUi) {
        let Some(n) = ui.pages.selected_node() else { return };
        if let Some((_, page, heading)) = self.nodes.iter().find(|(x, _, _)| *x == n).cloned() {
            self.show(ui, page, &heading);
        }
    }

    fn font_for_changed(&mut self, ui: &OptionsWindowUi) {
        if self.filling {
            return;
        }
        let which = ui.font_for.selected_index().unwrap_or(TEXT_EDITOR);
        self.show_font(ui, which);
    }

    /// The font or its size changed: kept for what Fonts and Colors shows now, and the sample in it.
    fn font_changed(&mut self, ui: &OptionsWindowUi) {
        if self.filling {
            return;
        }
        let face = ui.font_name.selected_item().unwrap_or_default();
        let pt = ui.font_size.value().clamp(crate::options::POINTS.0, crate::options::POINTS.1);
        let (f, p) = self.font_of(self.font_for);
        if !face.is_empty() {
            *f = face;
        }
        *p = pt;
        self.sample(ui);
    }

    /// Light or dark chosen: the colours shown are that theme's.
    fn theme_changed(&mut self, ui: &OptionsWindowUi) {
        if !self.filling {
            self.show_color(ui);
        }
    }

    fn color_item_chosen(&mut self, ui: &OptionsWindowUi) {
        if let Some(i) = ui.color_items.selected_index() {
            self.color_item = i.min(COLOR_ITEMS.len() - 1);
            self.show_color(ui);
        }
    }

    /// Windows' colour box, starting at the item's colour now; the colour chosen kept for it.
    fn choose_color_clicked(&mut self, ui: &OptionsWindowUi) {
        let (_, var) = COLOR_ITEMS[self.color_item];
        let mut o = self.work.clone();
        o.theme = ui.theme.selected_index().unwrap_or(o.theme);
        let Some(c) = phai_ui::ctl::ColorDialog::new(ui.hwnd).show_dialog(&o.theme_color(var)) else { return };
        self.work.colors.retain(|(v, _)| v != var);
        self.work.colors.push((var.to_string(), c));
        self.show_color(ui);
    }

    /// The item back to the theme's own colour.
    fn default_color_clicked(&mut self, ui: &OptionsWindowUi) {
        let (_, var) = COLOR_ITEMS[self.color_item];
        self.work.colors.retain(|(v, _)| v != var);
        self.show_color(ui);
    }

    fn reset_clicked(&mut self, ui: &OptionsWindowUi) {
        self.fill(ui, &Options::default());
    }

    fn ok_clicked(&mut self, ui: &OptionsWindowUi) {
        self.chosen = Some(self.read(ui));
        close_with(ui.hwnd, DialogResult::Ok);
    }

    fn cancel_clicked(&mut self, ui: &OptionsWindowUi) {
        close_with(ui.hwnd, DialogResult::Cancel);
    }
}
