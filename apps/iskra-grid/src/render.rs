//! Drawing the grid. `frame` turns the sheet, the scroll position and the selection into a flat
//! list of rectangles and texts (in layers), touching only the visible cells. Two backends draw
//! that list: the live widget (ui/grid.rs, iced) and `raster` here (tiny-skia + cosmic-text),
//! which makes the screenshots, the benchmarks and, later, the PDF pages.

use crate::format::{self, Locale};
use crate::model::{HAlign, MAX_COLS, MAX_ROWS, Pos, Range, Sheet, StyleTable, Value};
use crate::style;
use cosmic::iced::Color;

pub const HEADER_W: f32 = 52.0;
pub const HEADER_H: f32 = 26.0;
pub const FONT_PX: f32 = 13.0;

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Rc {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rc {
    pub fn new(x: f32, y: f32, w: f32, h: f32) -> Rc {
        Rc { x, y, w, h }
    }
    pub fn intersect(self, o: Rc) -> Option<Rc> {
        let (x0, y0) = (self.x.max(o.x), self.y.max(o.y));
        let (x1, y1) = ((self.x + self.w).min(o.x + o.w), (self.y + self.h).min(o.y + o.h));
        (x1 > x0 && y1 > y0).then(|| Rc::new(x0, y0, x1 - x0, y1 - y0))
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Al {
    Left,
    Center,
    Right,
}

#[derive(Clone, Debug)]
pub enum Prim {
    Rect { r: Rc, c: Color },
    /// `s` aligned inside `r`, clipped to `clip`, vertically centred.
    Text { r: Rc, clip: Rc, s: String, c: Color, bold: bool, italic: bool, size: f32, al: Al },
}

/// Prims drawn in order; quads are all below text within a layer in the live renderer, so the
/// order that matters is between layers.
#[derive(Clone, Debug)]
pub struct Layer {
    pub clip: Rc,
    pub prims: Vec<Prim>,
}

/// What the cell editor shows.
pub struct EditView<'a> {
    pub text: &'a str,
    /// The caret, in chars.
    pub caret: usize,
}

pub struct View<'a> {
    pub sheet: &'a Sheet,
    pub styles: &'a StyleTable,
    pub loc: &'a Locale,
    /// The scroll offset of the cell area, px.
    pub scroll: (f64, f64),
    /// The widget's size, px.
    pub size: (f32, f32),
    pub sel: Range,
    pub active: Pos,
    pub edit: Option<EditView<'a>>,
}

pub fn mix(a: Color, b: Color, t: f32) -> Color {
    Color::from_rgb(a.r + (b.r - a.r) * t, a.g + (b.g - a.g) * t, a.b + (b.b - a.b) * t)
}

fn rgb(c: u32) -> Color {
    Color::from_rgb((c >> 16) as f32 / 255., ((c >> 8) & 255) as f32 / 255., (c & 255) as f32 / 255.)
}

/// The grid lines: paper toward ink.
pub fn grid_line() -> Color {
    mix(style::PAPER, style::INK, 0.16)
}

fn frame_rects(p: &mut Vec<Prim>, r: Rc, w: f32, c: Color) {
    p.push(Prim::Rect { r: Rc::new(r.x, r.y, r.w, w), c });
    p.push(Prim::Rect { r: Rc::new(r.x, r.y + r.h - w, r.w, w), c });
    p.push(Prim::Rect { r: Rc::new(r.x, r.y + w, w, r.h - 2.0 * w), c });
    p.push(Prim::Rect { r: Rc::new(r.x + r.w - w, r.y + w, w, r.h - 2.0 * w), c });
}

/// How far the frozen rows and columns reach, px: (width of the frozen columns, height of the
/// frozen rows).
pub fn frozen_px(sheet: &Sheet) -> (f64, f64) {
    (sheet.cols.pos(sheet.freeze.1), sheet.rows.pos(sheet.freeze.0))
}

/// The rectangle of `r` in widget px given one scroll offset (not clipped).
fn rect_ps(sheet: &Sheet, scroll: (f64, f64), r: Range) -> Rc {
    let x0 = HEADER_W as f64 + sheet.cols.pos(r.a.col) - scroll.0;
    let x1 = HEADER_W as f64 + sheet.cols.pos(r.b.col + 1).min(sheet.cols.total()) - scroll.0;
    let y0 = HEADER_H as f64 + sheet.rows.pos(r.a.row) - scroll.1;
    let y1 = HEADER_H as f64 + sheet.rows.pos(r.b.row + 1).min(sheet.rows.total()) - scroll.1;
    Rc::new(x0 as f32, y0 as f32, (x1 - x0) as f32, (y1 - y0) as f32)
}

/// The rectangle of `r` in widget px (not clipped): a range that starts in the frozen rows or
/// columns does not scroll along that axis.
pub fn rect_of(sheet: &Sheet, scroll: (f64, f64), r: Range) -> Rc {
    let sx = if r.a.col < sheet.freeze.1 { 0.0 } else { scroll.0 };
    let sy = if r.a.row < sheet.freeze.0 { 0.0 } else { scroll.1 };
    rect_ps(sheet, (sx, sy), r)
}

/// The column under `x` px from the left edge of the cell area.
pub fn col_at(sheet: &Sheet, scroll_x: f64, x: f64) -> u32 {
    let fw = sheet.cols.pos(sheet.freeze.1);
    sheet.cols.at(if x < fw { x } else { x + scroll_x })
}

/// The row under `y` px from the top edge of the cell area.
pub fn row_at(sheet: &Sheet, scroll_y: f64, y: f64) -> u32 {
    let fh = sheet.rows.pos(sheet.freeze.0);
    sheet.rows.at(if y < fh { y } else { y + scroll_y })
}

/// The cell under a widget point, if it is in the cell area.
pub fn hit(sheet: &Sheet, scroll: (f64, f64), x: f32, y: f32) -> Option<Pos> {
    if x < HEADER_W || y < HEADER_H {
        return None;
    }
    Some(Pos::new(row_at(sheet, scroll.1, (y - HEADER_H) as f64), col_at(sheet, scroll.0, (x - HEADER_W) as f64)))
}

/// The cells of one pane: the part of the sheet inside `clip`, scrolled by `ps`.
fn pane(v: &View, clip: Rc, ps: (f64, f64), measure: &mut dyn FnMut(&str, f32, bool, bool) -> f32) -> Vec<Prim> {
    let s = v.sheet;
    let (c0, c1) = s.cols.visible(ps.0 + (clip.x - HEADER_W) as f64, clip.w as f64);
    let (r0, r1) = s.rows.visible(ps.1 + (clip.y - HEADER_H) as f64, clip.h as f64);
    let vis = Range::new(Pos::new(r0, c0), Pos::new(r1, c1));
    let colx = |c: u32| (HEADER_W as f64 + s.cols.pos(c) - ps.0) as f32;
    let rowy = |r: u32| (HEADER_H as f64 + s.rows.pos(r) - ps.1) as f32;
    let mut cells = vec![Prim::Rect { r: clip, c: style::PAPER }];

    // Fills first, then the grid, the selection tint, and the texts.
    let conditional = !s.cf.is_empty();
    for (p, cell) in s.range(vis) {
        let st = v.styles.get(cell.style);
        let eff = if conditional { s.cf_effect(p, &cell.value) } else { None };
        let (x, y, cw, ch) = (colx(p.col), rowy(p.row), s.cols.size(p.col) as f32, s.rows.size(p.row) as f32);
        if let Some(f) = eff.as_ref().and_then(|e| e.fill).or(st.fill) {
            cells.push(Prim::Rect { r: Rc::new(x, y, cw, ch), c: rgb(f) });
        }
        if let Some((frac, c)) = eff.and_then(|e| e.bar) {
            if cw > 6.0 && ch > 6.0 {
                cells.push(Prim::Rect { r: Rc::new(x + 2.0, y + 3.0, (cw - 4.0) * frac, ch - 6.0), c: Color { a: 0.7, ..rgb(c) } });
            }
        }
    }
    let line = grid_line();
    for c in c0..=(c1 + 1).min(MAX_COLS) {
        cells.push(Prim::Rect { r: Rc::new(colx(c) - 1.0, clip.y, 1.0, clip.h), c: line });
    }
    for r in r0..=(r1 + 1).min(MAX_ROWS) {
        cells.push(Prim::Rect { r: Rc::new(clip.x, rowy(r) - 1.0, clip.w, 1.0), c: line });
    }
    let sel = rect_ps(s, ps, v.sel);
    cells.push(Prim::Rect { r: sel, c: Color { a: 0.13, ..style::EMBER } });

    for (p, cell) in s.range(vis) {
        if cell.value.is_empty() {
            continue;
        }
        let st = v.styles.get(cell.style);
        let (x, y, cw, ch) = (colx(p.col), rowy(p.row), s.cols.size(p.col) as f32, s.rows.size(p.row) as f32);
        if cw <= 0.0 || ch <= 0.0 {
            continue;
        }
        let eff = if conditional { s.cf_effect(p, &cell.value) } else { None };
        let (bold, italic) = (st.bold || eff.as_ref().is_some_and(|e| e.bold), st.italic || eff.as_ref().is_some_and(|e| e.italic));
        let size = if st.size == 0 { FONT_PX } else { st.size as f32 / 10.0 * 96.0 / 72.0 };
        let mut text = format::display(&cell.value, st, v.loc);
        let al = match (st.halign, &cell.value) {
            (HAlign::Left, _) => Al::Left,
            (HAlign::Center, _) => Al::Center,
            (HAlign::Right, _) => Al::Right,
            (HAlign::General, Value::Num(_)) => Al::Right,
            (HAlign::General, Value::Text(_)) => Al::Left,
            (HAlign::General, _) => Al::Center,
        };
        // A number that does not fit is shown as ####, as in Excel. (An estimate: digits are
        // about 0.56 em wide.)
        if matches!(cell.value, Value::Num(_)) && text.chars().count() as f32 * size * 0.56 > cw - 6.0 {
            text = "#".repeat(((cw - 6.0) / (size * 0.56)).max(1.0) as usize);
        }
        // Left-aligned text spills over the empty cells to its right.
        let mut clip_w = cw;
        if al == Al::Left && matches!(cell.value, Value::Text(_)) {
            let mut c = p.col + 1;
            while c <= c1 && clip_w < clip.w && s.get(Pos::new(p.row, c)).is_none_or(|k| k.value.is_empty()) {
                clip_w += s.cols.size(c) as f32;
                c += 1;
            }
        }
        let r = Rc::new(x + 4.0, y, clip_w - 8.0, ch);
        let Some(cl) = Rc::new(x, y, clip_w, ch).intersect(clip) else { continue };
        let color = eff.as_ref().and_then(|e| e.color).or(st.color).map_or(style::INK, rgb);
        cells.push(Prim::Text { r, clip: cl, s: text.clone(), c: color, bold, italic, size, al });
        if st.underline || st.strike {
            let tw = measure(&text, size, bold, italic).min(r.w);
            let tx = match al {
                Al::Left => r.x,
                Al::Right => r.x + r.w - tw,
                Al::Center => r.x + (r.w - tw) / 2.0,
            };
            for (on, dy) in [(st.underline, size * 0.5 + 2.0), (st.strike, 0.0)] {
                if on {
                    if let Some(rr) = Rc::new(tx, y + ch / 2.0 + dy, tw, 1.0).intersect(clip) {
                        cells.push(Prim::Rect { r: rr, c: color });
                    }
                }
            }
        }
    }
    // The selection and the active cell, over the text.
    if let Some(r) = sel.intersect(clip) {
        frame_rects(&mut cells, r, 1.0, style::EMBER);
    }
    let act = rect_ps(s, ps, Range::one(v.active));
    if let Some(r) = act.intersect(clip) {
        frame_rects(&mut cells, Rc::new(r.x - 1.0, r.y - 1.0, r.w + 2.0, r.h + 2.0), 2.0, style::EMBER);
    }
    cells
}

pub fn frame(v: &View, measure: &mut dyn FnMut(&str, f32, bool, bool) -> f32) -> Vec<Layer> {
    let (w, h) = v.size;
    let s = v.sheet;
    let area = Rc::new(HEADER_W, HEADER_H, (w - HEADER_W).max(0.0), (h - HEADER_H).max(0.0));
    // Frozen rows and columns that would leave no room to scroll are not drawn frozen.
    let (mut fw, mut fh) = frozen_px(s);
    if fw as f32 > area.w - 80.0 {
        fw = 0.0;
    }
    if fh as f32 > area.h - 80.0 {
        fh = 0.0;
    }
    let (fwf, fhf) = (fw as f32, fh as f32);
    // (clip, scroll) of each pane: the scrolling one, then the frozen strips and the corner.
    let mut panes = vec![(Rc::new(area.x + fwf, area.y + fhf, area.w - fwf, area.h - fhf), v.scroll)];
    if fh > 0.0 {
        panes.push((Rc::new(area.x + fwf, area.y, area.w - fwf, fhf), (v.scroll.0, 0.0)));
    }
    if fw > 0.0 {
        panes.push((Rc::new(area.x, area.y + fhf, fwf, area.h - fhf), (0.0, v.scroll.1)));
    }
    if fw > 0.0 && fh > 0.0 {
        panes.push((Rc::new(area.x, area.y, fwf, fhf), (0.0, 0.0)));
    }
    let main = panes[0].0;
    let mut layers: Vec<Layer> = panes.into_iter().map(|(clip, ps)| Layer { clip, prims: pane(v, clip, ps, measure) }).collect();
    // Charts float over the cells, in a layer of their own so no cell text shows through (they
    // scroll with the main pane and are not drawn on a sheet with frozen panes).
    if s.freeze == (0, 0) {
        for ch in &s.charts {
            let (x, y) = ((HEADER_W as f64 + s.cols.pos(ch.from.col) - v.scroll.0) as f32, (HEADER_H as f64 + s.rows.pos(ch.from.row) - v.scroll.1) as f32);
            let (cw, chh) = ((s.cols.pos(ch.to.col) - s.cols.pos(ch.from.col)) as f32, (s.rows.pos(ch.to.row) - s.rows.pos(ch.from.row)) as f32);
            let r = Rc::new(x, y, cw, chh);
            if cw > 40.0 && chh > 40.0 && r.intersect(main).is_some() {
                layers.push(Layer { clip: main, prims: crate::chart::draw(ch, r, crate::i18n::tr("Chart not shown"), measure) });
            }
        }
    }

    // Headers, over the cells: the frozen band and the scrolling band of each axis.
    let mut head = vec![Prim::Rect { r: Rc::new(0.0, 0.0, w, HEADER_H), c: style::SURFACE_3 }, Prim::Rect { r: Rc::new(0.0, 0.0, HEADER_W, h), c: style::SURFACE_3 }];
    let label = |head: &mut Vec<Prim>, r: Rc, clip: Rc, s: String, on: bool| {
        if on {
            head.push(Prim::Rect { r, c: style::EMBER_SOFT });
        }
        head.push(Prim::Text { r, clip, s, c: if on { style::TINT_TEXT } else { style::TEXT_2 }, bold: on, italic: false, size: 12.0, al: Al::Center });
    };
    let col_bands: Vec<(f32, f32, f64)> = if fw > 0.0 { vec![(HEADER_W, fwf, 0.0), (HEADER_W + fwf, area.w - fwf, v.scroll.0)] } else { vec![(HEADER_W, area.w, v.scroll.0)] };
    for (x, bw, sc) in col_bands {
        let strip = Rc::new(x, 0.0, bw, HEADER_H);
        let (c0, c1) = s.cols.visible(sc + (x - HEADER_W) as f64, bw as f64);
        for c in c0..=c1 {
            let r = Rc::new((HEADER_W as f64 + s.cols.pos(c) - sc) as f32, 0.0, s.cols.size(c) as f32, HEADER_H);
            if r.w <= 0.0 {
                continue; // a hidden column has no header
            }
            let on = (v.sel.a.col..=v.sel.b.col).contains(&c);
            label(&mut head, r, strip, crate::model::col_name(c), on);
            head.push(Prim::Rect { r: Rc::new(r.x + r.w - 1.0, 0.0, 1.0, HEADER_H), c: style::LINE });
        }
    }
    let row_bands: Vec<(f32, f32, f64)> = if fh > 0.0 { vec![(HEADER_H, fhf, 0.0), (HEADER_H + fhf, area.h - fhf, v.scroll.1)] } else { vec![(HEADER_H, area.h, v.scroll.1)] };
    for (y, bh, sc) in row_bands {
        let strip = Rc::new(0.0, y, HEADER_W, bh);
        let (r0, r1) = s.rows.visible(sc + (y - HEADER_H) as f64, bh as f64);
        for r in r0..=r1 {
            let rc = Rc::new(0.0, (HEADER_H as f64 + s.rows.pos(r) - sc) as f32, HEADER_W, s.rows.size(r) as f32);
            if rc.h <= 0.0 {
                continue; // a hidden row (filtered out, say) has no header
            }
            let on = (v.sel.a.row..=v.sel.b.row).contains(&r);
            label(&mut head, rc, strip, (r + 1).to_string(), on);
            head.push(Prim::Rect { r: Rc::new(0.0, rc.y + rc.h - 1.0, HEADER_W, 1.0), c: style::LINE });
        }
    }
    head.push(Prim::Rect { r: Rc::new(0.0, HEADER_H - 1.0, w, 1.0), c: style::LINE_STRONG });
    head.push(Prim::Rect { r: Rc::new(HEADER_W - 1.0, 0.0, 1.0, h), c: style::LINE_STRONG });
    // Where the frozen part ends.
    if fw > 0.0 {
        head.push(Prim::Rect { r: Rc::new(HEADER_W + fwf - 1.0, 0.0, 2.0, h), c: style::LINE_STRONG });
    }
    if fh > 0.0 {
        head.push(Prim::Rect { r: Rc::new(0.0, HEADER_H + fhf - 1.0, w, 2.0), c: style::LINE_STRONG });
    }

    let whole = Rc::new(0.0, 0.0, w, h);
    layers.push(Layer { clip: whole, prims: head });

    // The editor: a paper box that grows to the right with the text.
    if let Some(e) = &v.edit {
        let cell = rect_of(s, v.scroll, Range::one(v.active));
        let size = FONT_PX;
        let tw = measure(e.text, size, false, false);
        let ew = cell.w.max(tw + 16.0).min((w - cell.x).max(cell.w));
        let box_ = Rc::new(cell.x, cell.y, ew, cell.h);
        let mut p = vec![Prim::Rect { r: box_, c: style::PAPER }];
        frame_rects(&mut p, box_, 2.0, style::EMBER);
        let before: String = e.text.chars().take(e.caret).collect();
        let cx = box_.x + 4.0 + measure(&before, size, false, false);
        p.push(Prim::Rect { r: Rc::new(cx, box_.y + 4.0, 1.0, box_.h - 8.0), c: style::INK });
        p.push(Prim::Text { r: Rc::new(box_.x + 4.0, box_.y, box_.w - 8.0, box_.h), clip: box_, s: e.text.to_string(), c: style::INK, bold: false, italic: false, size, al: Al::Left });
        layers.push(Layer { clip: whole, prims: p });
    }
    layers
}

/// Draws a frame to pixels: tiny-skia for the rectangles, cosmic-text and swash for the text.
pub struct Raster {
    pub fonts: cosmic_text::FontSystem,
    swash: cosmic_text::SwashCache,
}

impl Default for Raster {
    fn default() -> Self {
        Raster { fonts: cosmic_text::FontSystem::new(), swash: cosmic_text::SwashCache::new() }
    }
}

fn attrs<'a>(bold: bool, italic: bool) -> cosmic_text::Attrs<'a> {
    cosmic_text::Attrs::new()
        .family(cosmic_text::Family::Name("Inter"))
        .weight(if bold { cosmic_text::Weight::SEMIBOLD } else { cosmic_text::Weight::NORMAL })
        .style(if italic { cosmic_text::Style::Italic } else { cosmic_text::Style::Normal })
}

impl Raster {
    pub fn width(&mut self, s: &str, size: f32, bold: bool, italic: bool) -> f32 {
        let mut b = cosmic_text::Buffer::new(&mut self.fonts, cosmic_text::Metrics::new(size, size * 1.3));
        b.set_size(None, None);
        b.set_text(s, &attrs(bold, italic), cosmic_text::Shaping::Advanced, None);
        b.shape_until_scroll(&mut self.fonts, false);
        b.layout_runs().map(|r| r.line_w).fold(0.0, f32::max)
    }

    pub fn draw(&mut self, layers: &[Layer], w: u32, h: u32) -> Option<tiny_skia::Pixmap> {
        let mut pm = tiny_skia::Pixmap::new(w, h)?;
        pm.fill(tiny_skia::Color::from_rgba8(16, 18, 22, 255));
        for l in layers {
            // Quads first, then texts, as the live renderer does.
            for p in &l.prims {
                if let Prim::Rect { r, c } = p {
                    if let Some(r) = r.intersect(l.clip) {
                        fill(&mut pm, r, *c);
                    }
                }
            }
            for p in &l.prims {
                if let Prim::Text { r, clip, s, c, bold, italic, size, al } = p {
                    let Some(clip) = clip.intersect(l.clip) else { continue };
                    self.text(&mut pm, *r, clip, s, *c, *bold, *italic, *size, *al);
                }
            }
        }
        Some(pm)
    }

    #[allow(clippy::too_many_arguments)]
    fn text(&mut self, pm: &mut tiny_skia::Pixmap, r: Rc, clip: Rc, s: &str, c: Color, bold: bool, italic: bool, size: f32, al: Al) {
        let lh = (size * 1.3).ceil();
        let mut b = cosmic_text::Buffer::new(&mut self.fonts, cosmic_text::Metrics::new(size, lh));
        b.set_size(Some(r.w.max(1.0)), Some(lh));
        let align = match al {
            Al::Left => cosmic_text::Align::Left,
            Al::Center => cosmic_text::Align::Center,
            Al::Right => cosmic_text::Align::Right,
        };
        b.set_text(s, &attrs(bold, italic), cosmic_text::Shaping::Advanced, Some(align));
        let (ox, oy) = (r.x.round() as i32, (r.y + (r.h - lh) / 2.0).round() as i32);
        let (pw, ph) = (pm.width() as i32, pm.height() as i32);
        let col = cosmic_text::Color::rgba((c.r * 255.0) as u8, (c.g * 255.0) as u8, (c.b * 255.0) as u8, 255);
        let data = pm.data_mut();
        let (cx0, cy0, cx1, cy1) = (clip.x.floor() as i32, clip.y.floor() as i32, (clip.x + clip.w).ceil() as i32, (clip.y + clip.h).ceil() as i32);
        b.draw(&mut self.fonts, &mut self.swash, col, |x, y, gw, gh, gc| {
            let a = gc.a() as u32;
            if a == 0 {
                return;
            }
            for yy in y..y + gh as i32 {
                for xx in x..x + gw as i32 {
                    let (px, py) = (xx + ox, yy + oy);
                    if px < cx0.max(0) || py < cy0.max(0) || px >= cx1.min(pw) || py >= cy1.min(ph) {
                        continue;
                    }
                    let i = ((py * pw + px) * 4) as usize;
                    let d = &mut data[i..i + 4];
                    let inv = 255 - a;
                    d[0] = ((gc.r() as u32 * a + d[0] as u32 * inv) / 255) as u8;
                    d[1] = ((gc.g() as u32 * a + d[1] as u32 * inv) / 255) as u8;
                    d[2] = ((gc.b() as u32 * a + d[2] as u32 * inv) / 255) as u8;
                    d[3] = 255;
                }
            }
        });
    }
}

fn fill(pm: &mut tiny_skia::Pixmap, r: Rc, c: Color) {
    let Some(rect) = tiny_skia::Rect::from_xywh(r.x, r.y, r.w, r.h) else { return };
    let mut p = tiny_skia::Paint::default();
    p.set_color(tiny_skia::Color::from_rgba(c.r, c.g, c.b, c.a).unwrap_or(tiny_skia::Color::BLACK));
    pm.fill_rect(rect, &p, tiny_skia::Transform::identity(), None);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Cell, Style};

    fn view<'a>(s: &'a Sheet, st: &'a StyleTable, loc: &'a Locale, scroll: (f64, f64), sel: Range) -> View<'a> {
        View { sheet: s, styles: st, loc, scroll, size: (800.0, 400.0), sel, active: sel.a, edit: None }
    }

    fn texts(l: &[Layer]) -> Vec<String> {
        l.iter().flat_map(|l| &l.prims).filter_map(|p| if let Prim::Text { s, .. } = p { Some(s.clone()) } else { None }).collect()
    }

    #[test]
    fn only_the_visible_cells_are_drawn() {
        let mut s = Sheet::new("t");
        s.load((0..2000).flat_map(|r| (0..20).map(move |c| (Pos::new(r, c), Cell { value: Value::Num((r * 100 + c) as f64), style: 0 }))));
        let (st, loc) = (StyleTable::default(), Locale::EN);
        let top = frame(&view(&s, &st, &loc, (0.0, 0.0), Range::one(Pos::new(0, 0))), &mut |s, _, _, _| s.len() as f32 * 7.0);
        let t = texts(&top);
        assert!(t.contains(&"0".to_string()) && t.contains(&"A".to_string()) && t.contains(&"1".to_string()));
        assert!(!t.contains(&"100000".to_string()), "row 1000 is not visible");
        assert!(t.len() < 400, "{} texts", t.len());
        let far = frame(&view(&s, &st, &loc, (0.0, 1500.0 * ROW), Range::one(Pos::new(1500, 0))), &mut |s, _, _, _| s.len() as f32 * 7.0);
        let t = texts(&far);
        assert!(t.contains(&"150000".to_string()) && t.contains(&"1501".to_string()));
        assert!(!t.contains(&"0".to_string()) || t.iter().filter(|x| *x == "0").count() == 0);
    }

    const ROW: f64 = crate::model::ROW_H;

    #[test]
    fn text_spills_into_empty_neighbours_and_numbers_become_hashes() {
        let mut s = Sheet::new("t");
        s.load([
            (Pos::new(0, 0), Cell { value: Value::text("a long label"), style: 0 }),
            (Pos::new(1, 0), Cell { value: Value::text("blocked"), style: 0 }),
            (Pos::new(1, 1), Cell { value: Value::Num(1.0), style: 0 }),
            (Pos::new(2, 0), Cell { value: Value::Num(1234567.891234), style: 0 }),
        ]);
        let (st, loc) = (StyleTable::default(), Locale::EN);
        let f = frame(&view(&s, &st, &loc, (0.0, 0.0), Range::one(Pos::new(0, 0))), &mut |s, _, _, _| s.len() as f32 * 7.0);
        let clip_of = |name: &str| f[0].prims.iter().find_map(|p| match p { Prim::Text { s, clip, .. } if s == name => Some(*clip), _ => None }).unwrap();
        assert!(clip_of("a long label").w > 3.0 * 80.0 - 1.0, "spills over B, C, ...");
        assert_eq!(clip_of("blocked").w, 80.0, "B2 is filled");
        let hashes = texts(&f).into_iter().find(|t| t.starts_with('#')).unwrap();
        assert!(hashes.chars().all(|c| c == '#'));
    }

    #[test]
    fn style_decides_colour_weight_and_alignment() {
        let mut s = Sheet::new("t");
        let mut st = StyleTable::default();
        let id = st.intern(Style { bold: true, halign: HAlign::Center, fill: Some(0xFFE699), color: Some(0xC00000), ..Style::default() });
        s.load([(Pos::new(0, 0), Cell { value: Value::text("x"), style: id })]);
        let loc = Locale::EN;
        let f = frame(&view(&s, &st, &loc, (0.0, 0.0), Range::one(Pos::new(3, 3))), &mut |s, _, _, _| s.len() as f32 * 7.0);
        assert!(f[0].prims.iter().any(|p| matches!(p, Prim::Rect { c, .. } if (c.r - 1.0).abs() < 0.01 && (c.g - 0xE6 as f32 / 255.0).abs() < 0.01)));
        assert!(f[0].prims.iter().any(|p| matches!(p, Prim::Text { s, bold: true, al: Al::Center, .. } if s == "x")));
    }

    #[test]
    fn hit_testing_matches_drawing() {
        let mut s = Sheet::new("t");
        s.cols.set(1, Some(200.0));
        assert_eq!(hit(&s, (0.0, 0.0), 10.0, 10.0), None, "headers are not cells");
        assert_eq!(hit(&s, (0.0, 0.0), HEADER_W + 5.0, HEADER_H + 5.0), Some(Pos::new(0, 0)));
        assert_eq!(hit(&s, (0.0, 0.0), HEADER_W + 80.0 + 150.0, HEADER_H + 27.0), Some(Pos::new(1, 1)));
        let far = 999_990.0 * ROW;
        assert_eq!(hit(&s, (0.0, far), HEADER_W + 5.0, HEADER_H + 5.0), Some(Pos::new(999_990, 0)));
    }
}
