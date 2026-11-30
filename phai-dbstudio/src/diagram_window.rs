//! DiagramWindow: a database's diagram (diagram.rs), as SSMS's Database Diagrams - its tables'
//! boxes and their foreign keys' lines. A box is dragged with the mouse, the view by dragging
//! where no box is or with the wheel (Shift: across); Arrange Tables lays them out again, Save as
//! Picture writes the whole diagram to a PNG. The window itself is in diagram_window_ui.rs, which
//! Phai Studio writes from diagram_window.phf.

use crate::diagram::Diagram;
use crate::diagram_window_ui::{DiagramWindowEvents, DiagramWindowUi};
use phai_ui::events::{MouseButton, MouseEventArgs};
use phai_ui::paint::PaintEventArgs;
use phai_ui::prelude::*;

/// A diagram larger than this is not saved as a picture whole.
const LARGEST_PICTURE: i32 = 16000;

/// What the mouse is dragging.
#[derive(Clone, Copy, Debug)]
enum Drag {
    /// Box `i`, from where the mouse went down and where the box was.
    Table { i: usize, from: (i32, i32), was: (i32, i32), moved: bool },
    /// The view, from where the mouse went down and where the view was.
    View { from: (i32, i32), was: (i32, i32) },
}

#[derive(Default)]
pub struct DiagramWindow {
    /// Where it is from, for the title: `shop.phdb`, `root@db1 (MySQL) · sales`.
    place: String,
    diagram: Diagram,
    /// The view's top left in the diagram.
    scroll: (i32, i32),
    drag: Option<Drag>,
    chosen: Option<usize>,
}

impl DiagramWindow {
    pub fn new(place: &str, diagram: Diagram) -> DiagramWindow {
        DiagramWindow { place: place.to_string(), diagram, ..Default::default() }
    }

    /// What the status bar says of the whole diagram.
    fn say_all(&self, ui: &DiagramWindowUi) {
        let mut s = tf("{0} table(s), {1} relationship(s)", &[&self.diagram.tables.len(), &self.diagram.links.len()]);
        if self.diagram.left_out > 0 {
            s = format!("{s} \u{00B7} {}", tf("{0} more left out", &[&self.diagram.left_out]));
        }
        ui.status.set_part_text(0, &s);
    }

    /// The view kept within the diagram.
    fn keep_in(&mut self, ui: &DiagramWindowUi) {
        let (w, h) = self.diagram.extent();
        let (vw, vh) = ui.canvas.client_size();
        self.scroll.0 = self.scroll.0.min(w - vw).max(0);
        self.scroll.1 = self.scroll.1.min(h - vh).max(0);
    }
}

impl DiagramWindowEvents for DiagramWindow {
    fn loaded(&mut self, ui: &DiagramWindowUi) {
        ui.set_title(&format!("{} - {}", t("Database Diagram"), self.place));
        // The boxes sized in the canvas's own font, then laid out.
        let d = &mut self.diagram;
        phai_ui::paint::picture(Some(ui.canvas.hwnd()), 1, 1, "#ffffff", |e| d.measure(|w, bold| if bold { e.text_size_bold(w) } else { e.text_size(w) }));
        self.diagram.arrange();
        self.say_all(ui);
        ui.status.set_part_text(1, t("Drag a table to move it, or the space around to look along"));
        // Options changed while it is open: its words and colours at once.
        let inv = ui.invoker();
        crate::options::on_change(move || {
            DiagramWindowUi::begin_invoke::<DiagramWindow>(inv, |w, ui| {
                ui.relabel();
                phai_ui::win::retheme(ui.hwnd);
                ui.set_title(&format!("{} - {}", t("Database Diagram"), w.place));
                w.say_all(ui);
                ui.status.set_part_text(1, t("Drag a table to move it, or the space around to look along"));
                ui.canvas.invalidate();
            })
        });
    }

    fn canvas_paint(&mut self, _ui: &DiagramWindowUi, e: &PaintEventArgs) {
        let p = crate::diagram::Palette::now();
        e.clear(&p.back);
        if self.diagram.tables.is_empty() {
            e.draw_text_centered(t("No tables"), &p.ty);
            return;
        }
        self.diagram.draw(e, -self.scroll.0, -self.scroll.1, self.chosen);
    }

    fn canvas_mouse_down(&mut self, ui: &DiagramWindowUi, e: &MouseEventArgs) {
        if e.button != MouseButton::Left {
            return;
        }
        let (x, y) = (e.x + self.scroll.0, e.y + self.scroll.1);
        self.chosen = self.diagram.at(x, y);
        self.drag = Some(match self.chosen {
            Some(i) => {
                self.diagram.raise(i);
                let t = &self.diagram.tables[i];
                ui.status.set_part_text(0, &tf("{0}: {1} column(s)", &[&t.name, &t.cols.len()]));
                Drag::Table { i, from: (e.x, e.y), was: (t.x, t.y), moved: false }
            }
            None => {
                self.say_all(ui);
                Drag::View { from: (e.x, e.y), was: self.scroll }
            }
        });
        ui.canvas.set_capture(true);
        ui.canvas.invalidate();
    }

    fn canvas_mouse_move(&mut self, ui: &DiagramWindowUi, e: &MouseEventArgs) {
        let Some(drag) = self.drag.as_mut() else { return };
        match drag {
            Drag::Table { i, from, was, moved } => {
                let t = &mut self.diagram.tables[*i];
                (t.x, t.y) = ((was.0 + e.x - from.0).max(0), (was.1 + e.y - from.1).max(0));
                *moved |= (t.x, t.y) != *was;
            }
            Drag::View { from, was } => {
                self.scroll = (was.0 - (e.x - from.0), was.1 - (e.y - from.1));
                self.keep_in(ui);
            }
        }
        ui.canvas.invalidate();
    }

    fn canvas_mouse_up(&mut self, ui: &DiagramWindowUi, _e: &MouseEventArgs) {
        if let Some(Drag::Table { i, moved: true, .. }) = self.drag {
            ui.status.set_part_text(0, &tf("{0} moved", &[&self.diagram.tables[i].name]));
        }
        self.drag = None;
        ui.canvas.set_capture(false);
    }

    /// The wheel: the view up and down, with Shift across.
    fn canvas_mouse_wheel(&mut self, ui: &DiagramWindowUi, e: &MouseEventArgs) {
        let step = -e.delta * 60 / 120;
        if e.shift {
            self.scroll.0 += step;
        } else {
            self.scroll.1 += step;
        }
        self.keep_in(ui);
        ui.canvas.invalidate();
    }

    fn arrange(&mut self, ui: &DiagramWindowUi) {
        self.diagram.arrange();
        self.scroll = (0, 0);
        self.chosen = None;
        self.say_all(ui);
        ui.canvas.invalidate();
    }

    /// The whole diagram as a PNG, as it is now (moved boxes where they were moved to).
    fn save_picture(&mut self, ui: &DiagramWindowUi) {
        let (w, h) = self.diagram.extent();
        if w > LARGEST_PICTURE || h > LARGEST_PICTURE {
            ui.alert(&tf("The diagram is too large for one picture ({0} x {1} pixels)", &[&w, &h]));
            return;
        }
        let Some(p) = ui.save_file("PNG pictures|*.png", "diagram.png") else { return };
        let d = &self.diagram;
        let px = phai_ui::paint::picture(Some(ui.canvas.hwnd()), w, h, &crate::diagram::Palette::now().back, |e| d.draw(e, 0, 0, None));
        match phai_ui::shot::save_png(&p, &px, w as u32, h as u32) {
            Ok(()) => ui.status.set_part_text(0, &tf("Saved {0}", &[&p.display()])),
            Err(e) => ui.alert(&e.to_string()),
        }
    }

    fn close_window(&mut self, ui: &DiagramWindowUi) {
        ui.close();
    }
}
