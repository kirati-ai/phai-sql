//! A database's diagram, as SSMS's Database Diagrams: each table a box - its name, then its
//! columns, a key beside the primary key's, a link beside a foreign key's - and a line from each
//! foreign key to the table it refers to, a bar at the table referred to (one) and a crow's foot
//! at the referring one (many). Laid out by how the tables refer to each other: a table that
//! refers to none at the left, each other one to the right of those it refers to, tables with no
//! foreign keys either way after them all. A box can be dragged, and laid out again.

use phai_data::schema::TableDef;
use phai_data::Connection;
use phai_ui::icon::glyph;
use phai_ui::paint::PaintEventArgs;

/// At most this many tables are drawn; the rest are said to be left out.
pub const MOST: usize = 300;

/// A box's header (the table's name) and each column's row, pixels.
pub const HEAD: i32 = 26;
pub const ROW: i32 = 20;
/// Inside a box, left and right.
const PAD: i32 = 8;
/// A glyph beside a column.
const ICON: i32 = 14;
/// Between the layers left to right, between boxes top to bottom, around it all.
const GAP_X: i32 = 80;
const GAP_Y: i32 = 30;
pub const MARGIN: i32 = 24;
/// A layer higher than this goes on in another column.
const TALLEST: i32 = 1400;

/// The diagram's colours, from the theme's `--diagram-*` (theme.css, theme-dark.css; the light
/// ones when a theme has none).
pub struct Palette {
    pub back: String,
    pub box_: String,
    pub shadow: String,
    pub head: String,
    pub edge: String,
    pub line: String,
    pub name: String,
    pub ty: String,
    pub key: String,
    pub chosen: String,
}

impl Palette {
    pub fn now() -> Palette {
        let th = phai_ui::theme::current();
        let c = |name: &str, light: &str| th.var_color(name).map(|c| c.hex()).unwrap_or_else(|| light.to_string());
        Palette {
            back: c("--diagram-back", "#ffffff"),
            box_: c("--diagram-box", "#ffffff"),
            shadow: c("--diagram-shadow", "#ecdfe0"),
            head: c("--diagram-head", "#fbeeee"),
            edge: c("--diagram-edge", "#d9a0a6"),
            line: c("--diagram-line", "#b4445a"),
            name: c("--diagram-name", "#4a1c22"),
            ty: c("--diagram-type", "#8a7474"),
            key: c("--diagram-key", "#e08a00"),
            chosen: c("--accent", "#d42a3c"),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Col {
    pub name: String,
    pub ty: String,
    pub pk: bool,
    pub fk: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Table {
    pub name: String,
    pub cols: Vec<Col>,
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Table {
    fn has(&self, x: i32, y: i32) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }

    /// The middle of column `c`'s row, top to bottom.
    fn row_y(&self, c: usize) -> i32 {
        self.y + HEAD + c as i32 * ROW + ROW / 2
    }
}

/// A foreign key: from a table's column to the column it refers to.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Link {
    pub from: usize,
    pub from_col: usize,
    pub to: usize,
    pub to_col: usize,
}

#[derive(Clone, Debug, Default)]
pub struct Diagram {
    pub tables: Vec<Table>,
    pub links: Vec<Link>,
    /// The order the boxes are drawn in, the last on top: the one dragged comes up.
    pub order: Vec<usize>,
    /// Tables there were past [`MOST`].
    pub left_out: usize,
}

impl Diagram {
    /// The tables of `db` on `c` and their foreign keys (views have none, and are not drawn).
    pub fn read(c: &Connection, db: &str) -> Result<Diagram, String> {
        let names: Vec<String> = c.tables(db)?.into_iter().filter(|(_, view)| !view).map(|(n, _)| n).collect();
        let mut defs = Vec::new();
        for n in names.iter().take(MOST) {
            defs.push(c.table_def(db, n)?);
        }
        let mut d = Diagram::of(&defs);
        d.left_out = names.len().saturating_sub(MOST);
        Ok(d)
    }

    /// The boxes and lines of these designs, not yet measured or placed.
    pub fn of(defs: &[TableDef]) -> Diagram {
        let mut tables: Vec<Table> = defs.iter().map(|d| Table { name: d.name.clone(), cols: d.columns.iter().map(|c| Col { name: c.name.clone(), ty: c.ty.to_lowercase(), pk: c.pk, fk: false }).collect(), ..Default::default() }).collect();
        // PostgreSQL names a table outside `public` as schema.table, and may name one in it so.
        let find = |name: &str| defs.iter().position(|d| d.name == name).or_else(|| name.strip_prefix("public.").and_then(|n| defs.iter().position(|d| d.name == n)));
        let mut links = Vec::new();
        for (from, d) in defs.iter().enumerate() {
            for f in &d.fkeys {
                let Some(to) = find(&f.ref_table) else { continue };
                let col_of = |t: &Table, name: Option<&String>| name.and_then(|n| t.cols.iter().position(|c| &c.name == n));
                let Some(from_col) = col_of(&tables[from], f.columns.first()) else { continue };
                let to_col = col_of(&tables[to], f.ref_columns.first()).or_else(|| tables[to].cols.iter().position(|c| c.pk)).unwrap_or(0);
                for c in &f.columns {
                    if let Some(k) = tables[from].cols.iter().position(|x| &x.name == c) {
                        tables[from].cols[k].fk = true;
                    }
                }
                links.push(Link { from, from_col, to, to_col });
            }
        }
        let order = (0..tables.len()).collect();
        Diagram { tables, links, order, left_out: 0 }
    }

    /// Each box sized for its words; `size(words, bold)` is how wide and high they are.
    pub fn measure(&mut self, size: impl Fn(&str, bool) -> (i32, i32)) {
        for t in &mut self.tables {
            let head = size(&t.name, true).0 + 2 * PAD;
            let rows = t.cols.iter().map(|c| PAD + ICON + 6 + size(&c.name, false).0 + 18 + size(&c.ty, false).0 + PAD).max().unwrap_or(0);
            t.w = head.max(rows).max(140);
            t.h = HEAD + t.cols.len().max(1) as i32 * ROW + 4;
        }
    }

    /// The layer of each table: 0 for one that refers to no other, else one past the highest of
    /// those it refers to (a loop of references counted once).
    fn layers(&self) -> Vec<usize> {
        fn layer(d: &Diagram, i: usize, seen: &mut Vec<bool>, memo: &mut Vec<Option<usize>>) -> usize {
            if let Some(l) = memo[i] {
                return l;
            }
            if seen[i] {
                return 0;
            }
            seen[i] = true;
            let l = d.links.iter().filter(|k| k.from == i && k.to != i).map(|k| layer(d, k.to, seen, memo) + 1).max().unwrap_or(0);
            seen[i] = false;
            memo[i] = Some(l);
            l
        }
        let n = self.tables.len();
        let (mut seen, mut memo) = (vec![false; n], vec![None; n]);
        (0..n).map(|i| layer(self, i, &mut seen, &mut memo)).collect()
    }

    /// The boxes placed again: by layer left to right, in a layer below each other near the
    /// tables they refer to; the tables no foreign key touches at the right.
    pub fn arrange(&mut self) {
        let n = self.tables.len();
        let layers = self.layers();
        let alone: Vec<bool> = (0..n).map(|i| !self.links.iter().any(|k| (k.from == i || k.to == i) && k.from != k.to)).collect();
        let last = layers.iter().zip(&alone).filter(|(_, a)| !**a).map(|(l, _)| *l).max().map(|l| l + 1).unwrap_or(0);
        let layer_of = |i: usize| if alone[i] { last } else { layers[i] };
        // The place of each table in its column, top to bottom, to put a table near those it refers to.
        let mut rank = vec![0f64; n];
        let mut x = MARGIN;
        for l in 0..=last {
            let mut these: Vec<usize> = (0..n).filter(|&i| layer_of(i) == l).collect();
            if these.is_empty() {
                continue;
            }
            let near = |i: usize| {
                let r: Vec<f64> = self.links.iter().filter(|k| k.from == i && k.to != i).map(|k| rank[k.to]).collect();
                if r.is_empty() { f64::MAX } else { r.iter().sum::<f64>() / r.len() as f64 }
            };
            these.sort_by(|&a, &b| near(a).partial_cmp(&near(b)).unwrap_or(std::cmp::Ordering::Equal).then_with(|| self.tables[a].name.cmp(&self.tables[b].name)));
            let (mut y, mut widest) = (MARGIN, 0);
            for (k, &i) in these.iter().enumerate() {
                if y > MARGIN && y + self.tables[i].h > MARGIN + TALLEST {
                    x += widest + GAP_X;
                    y = MARGIN;
                    widest = 0;
                }
                let t = &mut self.tables[i];
                (t.x, t.y) = (x, y);
                y += t.h + GAP_Y;
                widest = widest.max(t.w);
                rank[i] = k as f64;
            }
            x += widest + GAP_X;
        }
        self.order = (0..n).collect();
    }

    /// The box at `x, y` (the diagram's own pixels), the one on top.
    pub fn at(&self, x: i32, y: i32) -> Option<usize> {
        self.order.iter().rev().copied().find(|&i| self.tables[i].has(x, y))
    }

    /// Box `i` over the others.
    pub fn raise(&mut self, i: usize) {
        self.order.retain(|&k| k != i);
        self.order.push(i);
    }

    /// How wide and high the whole diagram is, its margin around it.
    pub fn extent(&self) -> (i32, i32) {
        let w = self.tables.iter().map(|t| t.x + t.w).max().unwrap_or(0) + MARGIN;
        let h = self.tables.iter().map(|t| t.y + t.h).max().unwrap_or(0) + MARGIN;
        (w, h)
    }

    /// A foreign key's line: the points it goes through, from the referring column's row to the
    /// row it refers to - out of the nearer sides, across the gap between, or round the right
    /// when the boxes are one above the other.
    pub fn route(&self, k: &Link) -> Vec<(i32, i32)> {
        let (a, b) = (&self.tables[k.from], &self.tables[k.to]);
        let (ay, by) = (a.row_y(k.from_col), b.row_y(k.to_col));
        if k.from == k.to {
            let out = a.x + a.w + 20;
            return vec![(a.x + a.w, ay), (out, ay), (out, by), (a.x + a.w, by)];
        }
        // Lines leaving one table across one gap are spread apart, not one over another.
        let spread = |left: bool| {
            let same: Vec<&Link> = self.links.iter().filter(|o| o.from == k.from && o.to != o.from && (self.tables[o.to].x < a.x) == left).collect();
            let at = same.iter().position(|o| *o == k).unwrap_or(0) as i32;
            (at * 2 - (same.len() as i32 - 1)) * 5
        };
        if b.x + b.w + 24 <= a.x {
            let mid = (a.x + b.x + b.w) / 2 + spread(true);
            vec![(a.x, ay), (mid, ay), (mid, by), (b.x + b.w, by)]
        } else if a.x + a.w + 24 <= b.x {
            let mid = (a.x + a.w + b.x) / 2 + spread(false);
            vec![(a.x + a.w, ay), (mid, ay), (mid, by), (b.x, by)]
        } else {
            let out = (a.x + a.w).max(b.x + b.w) + 20;
            vec![(a.x + a.w, ay), (out, ay), (out, by), (b.x + b.w, by)]
        }
    }

    /// The diagram drawn, `dx, dy` added to every place (the view scrolled), box `chosen` edged
    /// in the program's red.
    pub fn draw(&self, e: &PaintEventArgs, dx: i32, dy: i32, chosen: Option<usize>) {
        let p = Palette::now();
        let (line, edge, name, ty) = (p.line.as_str(), p.edge.as_str(), p.name.as_str(), p.ty.as_str());
        for k in &self.links {
            let p: Vec<(i32, i32)> = self.route(k).into_iter().map(|(x, y)| (x + dx, y + dy)).collect();
            for w in p.windows(2) {
                e.draw_line(w[0].0, w[0].1, w[1].0, w[1].1, line);
            }
            // Many at the referring end: a crow's foot; one at the other: a bar across.
            let ((x0, y0), (x1, _)) = (p[0], p[1]);
            let s = if x1 >= x0 { 1 } else { -1 };
            e.draw_line(x0, y0 - 5, x0 + 9 * s, y0, line);
            e.draw_line(x0, y0 + 5, x0 + 9 * s, y0, line);
            let ((xn, yn), (xm, _)) = (p[p.len() - 1], p[p.len() - 2]);
            let s = if xm >= xn { 1 } else { -1 };
            e.draw_line(xn + 7 * s, yn - 5, xn + 7 * s, yn + 6, line);
        }
        for &i in &self.order {
            let t = &self.tables[i];
            let (x, y) = (t.x + dx, t.y + dy);
            if x > e.width || y > e.height || x + t.w < 0 || y + t.h < 0 {
                continue;
            }
            e.fill_rect(x + 3, y + 3, t.w, t.h, &p.shadow);
            e.fill_rect(x, y, t.w, t.h, &p.box_);
            e.fill_rect(x, y, t.w, HEAD, &p.head);
            e.fill_rect(x, y + HEAD - 1, t.w, 1, edge);
            e.draw_text_bold(&t.name, x + PAD, y + (HEAD - e.text_size_bold(&t.name).1) / 2, name);
            for (r, c) in t.cols.iter().enumerate() {
                let ry = y + HEAD + r as i32 * ROW;
                let th = e.text_size(&c.name).1;
                if c.pk {
                    e.draw_glyph(glyph::KEY, x + PAD, ry + (ROW - ICON) / 2, ICON, &p.key);
                } else if c.fk {
                    e.draw_glyph(glyph::LINK, x + PAD, ry + (ROW - ICON) / 2, ICON, line);
                }
                e.draw_text(&c.name, x + PAD + ICON + 6, ry + (ROW - th) / 2, name);
                let tw = e.text_size(&c.ty).0;
                e.draw_text(&c.ty, x + t.w - PAD - tw, ry + (ROW - th) / 2, ty);
            }
            if chosen == Some(i) {
                e.draw_rect(x, y, t.w, t.h, &p.chosen);
                e.draw_rect(x + 1, y + 1, t.w - 2, t.h - 2, &p.chosen);
            } else {
                e.draw_rect(x, y, t.w, t.h, edge);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use phai_data::schema::{ColDef, FkDef};

    fn table(name: &str, cols: &[&str], fks: &[(&str, &str, &str)]) -> TableDef {
        TableDef {
            name: name.into(),
            columns: cols.iter().enumerate().map(|(i, c)| ColDef { name: c.to_string(), ty: "INTEGER".into(), pk: i == 0, ..Default::default() }).collect(),
            fkeys: fks.iter().map(|(c, t, r)| FkDef { name: format!("fk_{c}"), columns: vec![c.to_string()], ref_table: t.to_string(), ref_columns: vec![r.to_string()], ..Default::default() }).collect(),
            ..Default::default()
        }
    }

    /// A shop: orders refer to customers, items to orders and to products, a category to itself,
    /// a log to nothing.
    fn shop() -> Diagram {
        let defs = vec![
            table("item", &["id", "order_id", "product_id"], &[("order_id", "orders", "id"), ("product_id", "product", "id")]),
            table("orders", &["id", "customer_id"], &[("customer_id", "customer", "id")]),
            table("customer", &["id", "name"], &[]),
            table("product", &["id", "category_id"], &[("category_id", "category", "id")]),
            table("category", &["id", "parent_id"], &[("parent_id", "category", "id")]),
            table("log", &["id", "what"], &[]),
        ];
        let mut d = Diagram::of(&defs);
        d.measure(|t, bold| ((t.chars().count() as i32) * if bold { 8 } else { 7 }, 16));
        d.arrange();
        d
    }

    fn pos(d: &Diagram, name: &str) -> (i32, i32) {
        let t = d.tables.iter().find(|t| t.name == name).unwrap();
        (t.x, t.y)
    }

    #[test]
    fn tables_left_of_those_that_refer_to_them() {
        let d = shop();
        assert_eq!(d.links.len(), 5, "category to itself too");
        let i = d.tables.iter().position(|t| t.name == "item").unwrap();
        assert!(d.tables[i].cols[1].fk && d.tables[i].cols[2].fk && d.tables[i].cols[0].pk && !d.tables[i].cols[0].fk);
        let x = |n: &str| pos(&d, n).0;
        assert!(x("customer") < x("orders") && x("orders") < x("item"), "a column of boxes a layer");
        assert!(x("category") < x("product") && x("product") < x("item"));
        assert_eq!(x("customer"), x("category"), "both refer to no other table (category only to itself)");
        assert!(x("log") > x("item"), "a table no key touches at the right");
        assert_eq!(pos(&d, "category"), (MARGIN, MARGIN), "the first box at the top left");
        // No two boxes overlap.
        for (a, ta) in d.tables.iter().enumerate() {
            for tb in &d.tables[a + 1..] {
                let apart = ta.x + ta.w <= tb.x || tb.x + tb.w <= ta.x || ta.y + ta.h <= tb.y || tb.y + tb.h <= ta.y;
                assert!(apart, "{} and {} overlap", ta.name, tb.name);
            }
        }
        let (w, h) = d.extent();
        assert!(w > x("log") && h > MARGIN + HEAD);
    }

    #[test]
    fn a_box_found_dragged_over_and_lines_routed() {
        let mut d = shop();
        let c = d.tables.iter().position(|t| t.name == "customer").unwrap();
        let o = d.tables.iter().position(|t| t.name == "orders").unwrap();
        let (cx, cy) = pos(&d, "customer");
        assert_eq!(d.at(cx + 5, cy + 5), Some(c));
        assert_eq!(d.at(cx - 5, cy), None, "outside every box");
        // orders refers to customer, at its left: out of orders' left side into customer's right.
        let k = d.links.iter().find(|k| k.from == o).unwrap().clone();
        let r = d.route(&k);
        assert_eq!(r.first().unwrap().0, d.tables[o].x);
        assert_eq!(r.last().unwrap().0, d.tables[c].x + d.tables[c].w);
        assert_eq!(r.last().unwrap().1, d.tables[c].row_y(0), "to customer's id");
        assert_eq!(r.first().unwrap().1, d.tables[o].row_y(1), "from orders' customer_id");
        // customer dragged onto orders: on top, found first there.
        (d.tables[c].x, d.tables[c].y) = (d.tables[o].x, d.tables[o].y);
        d.raise(c);
        assert_eq!(d.at(d.tables[o].x + 3, d.tables[o].y + 3), Some(c));
        // Now one above the other: the line goes round their right.
        let r = d.route(&k);
        assert!(r[1].0 > d.tables[o].x + d.tables[o].w, "{r:?}");
        // A key to itself loops on the right.
        let cat = d.tables.iter().position(|t| t.name == "category").unwrap();
        let own = d.links.iter().find(|k| k.from == cat && k.to == cat).unwrap();
        assert!(d.route(own)[1].0 > d.tables[cat].x + d.tables[cat].w);
    }

    /// Drawn in memory: the boxes' edges where they are, the white between them.
    #[test]
    fn drawn_where_the_boxes_are() {
        let mut d = shop();
        // Measured with the real font, as the window does, then drawn.
        phai_ui::paint::picture(None, 1, 1, "#ffffff", |e| d.measure(|t, bold| if bold { e.text_size_bold(t) } else { e.text_size(t) }));
        d.arrange();
        let (w, h) = d.extent();
        let px = phai_ui::paint::picture(None, w, h, "#ffffff", |e| d.draw(e, 0, 0, Some(1)));
        // PHAI_SHOT=<file.png>: the picture kept, to look at.
        if let Some(p) = std::env::var_os("PHAI_SHOT") {
            phai_ui::shot::save_png(std::path::Path::new(&p), &px, w as u32, h as u32).unwrap();
        }
        let (w, h) = (w as usize, h as usize);
        let at = |x: i32, y: i32| px[(y as usize * w + x as usize) * 4..(y as usize * w + x as usize) * 4 + 3].to_vec();
        let t = &d.tables[d.order[0]];
        assert!(d.tables.iter().all(|t| t.x + t.w < w as i32 && t.y + t.h < h as i32), "every box inside the extent");
        assert_eq!(at(t.x, t.y + HEAD + 2), [0xd9, 0xa0, 0xa6], "the box's edge");
        assert_eq!(at(t.x + 2, t.y + 2), [0xfb, 0xee, 0xee], "its header");
        assert_eq!(at(2, 2), [255, 255, 255], "the margin");
    }
}
