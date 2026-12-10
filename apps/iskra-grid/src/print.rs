//! Page setup and PDF export (T5.9). Printing itself waits for decision D3 (IPP or CUPS): the
//! PDF made here is what a print job will carry.
//!
//! Pages are A4. The print area (or the used cells) is cut into pages: with "fit to width" the
//! whole width goes on one page, scaled down when needed; otherwise columns continue on further
//! pages. Rows flow down, and the repeated header rows are drawn again at the top of each page.
//! Text is real text (fonts embedded and subset), so the PDF can be searched and copied.

use crate::format::{self, Locale};
use crate::model::{HAlign, Pos, Range, Sheet, Value, Workbook};
use cosmic_text::{Attrs, Buffer, Family, FontSystem, Metrics, Shaping};
use iskra_office_core::krilla::geom::{PathBuilder, Point, Size};
use iskra_office_core::krilla::page::PageSettings;
use iskra_office_core::krilla::paint::{Fill, FillRule};
use iskra_office_core::krilla::surface::Surface;
use iskra_office_core::krilla::{self, Document};
use iskra_office_core::pdf::{Fonts, PGlyph, color, rect};

#[derive(Clone, Debug, PartialEq)]
pub struct PageSetup {
    pub landscape: bool,
    pub fit_width: bool,
    /// What to print; the used cells when None.
    pub area: Option<Range>,
    /// How many rows from the top of the area repeat on every page.
    pub repeat_rows: u32,
}

impl Default for PageSetup {
    fn default() -> Self {
        PageSetup { landscape: false, fit_width: true, area: None, repeat_rows: 0 }
    }
}

const A4: (f32, f32) = (595.28, 841.89);
const MARGIN: f32 = 36.0;
const FOOTER: f32 = 18.0;
const INK: u32 = 0x2A2622;
/// Screen pixels (96 dpi) to points.
const PX: f32 = 0.75;

#[derive(Clone, Debug, PartialEq)]
pub struct Page {
    /// Columns and data rows (inclusive) this page holds.
    pub cols: (u32, u32),
    pub rows: (u32, u32),
}

#[derive(Clone, Debug)]
pub struct Plan {
    pub size: (f32, f32),
    pub scale: f32,
    pub area: Range,
    pub header_rows: u32,
    pub pages: Vec<Page>,
}

/// How a sheet is cut into pages; None for a sheet with nothing to print.
pub fn plan(s: &Sheet) -> Option<Plan> {
    let area = s.page.area.or_else(|| s.used().map(|u| Range::new(Pos::new(0, 0), u)))?;
    let size = if s.page.landscape { (A4.1, A4.0) } else { A4 };
    let (pw, ph) = (size.0 - 2.0 * MARGIN, size.1 - 2.0 * MARGIN - FOOTER);
    let width = |c: u32| s.cols.size(c) as f32 * PX;
    let height = |r: u32| s.rows.size(r) as f32 * PX;
    let total: f32 = (area.a.col..=area.b.col).map(width).sum();
    let scale = if s.page.fit_width && total > pw { pw / total } else { 1.0 };
    let mut col_groups = vec![];
    let (mut start, mut acc) = (area.a.col, 0.0);
    for c in area.a.col..=area.b.col {
        let w = width(c) * scale;
        if acc + w > pw + 0.01 && c > start {
            col_groups.push((start, c - 1));
            start = c;
            acc = 0.0;
        }
        acc += w;
    }
    col_groups.push((start, area.b.col));
    let header_rows = s.page.repeat_rows.min(area.rows() - 1);
    let head_h: f32 = (area.a.row..area.a.row + header_rows).map(|r| height(r) * scale).sum();
    let mut row_groups = vec![];
    let (mut start, mut acc) = (area.a.row + header_rows, 0.0);
    for r in area.a.row + header_rows..=area.b.row {
        let h = height(r) * scale;
        if acc + h > ph - head_h + 0.01 && r > start {
            row_groups.push((start, r - 1));
            start = r;
            acc = 0.0;
        }
        acc += h;
    }
    row_groups.push((start, area.b.row));
    let pages = col_groups.iter().flat_map(|cg| row_groups.iter().map(move |rg| Page { cols: *cg, rows: *rg })).collect();
    Some(Plan { size, scale, area, header_rows, pages })
}

/// A clipped, aligned run of text in `(x, y, w, h)` points.
#[allow(clippy::too_many_arguments)]
fn text(surf: &mut Surface, fonts: &mut Fonts, fs: &mut FontSystem, s: &str, (x, y, w, h): (f32, f32, f32, f32), al: crate::render::Al, size: f32, bold: bool, italic: bool, c: u32, clip: bool) {
    if s.is_empty() || size < 0.5 {
        return;
    }
    let lh = size * 1.3;
    let attrs = Attrs::new()
        .family(Family::Name("Inter"))
        .weight(if bold { cosmic_text::Weight::SEMIBOLD } else { cosmic_text::Weight::NORMAL })
        .style(if italic { cosmic_text::Style::Italic } else { cosmic_text::Style::Normal });
    let mut b = Buffer::new(fs, Metrics::new(size, lh));
    b.set_size(None, None);
    b.set_text(s, &attrs, Shaping::Advanced, None);
    b.shape_until_scroll(fs, false);
    let Some(run) = b.layout_runs().next() else { return };
    let pad = size * 0.25;
    let x0 = match al {
        crate::render::Al::Left => x + pad,
        crate::render::Al::Center => x + (w - run.line_w) / 2.0,
        crate::render::Al::Right => x + w - run.line_w - pad,
    };
    let base = y + (h - lh) / 2.0 + run.line_y;
    if clip {
        let mut pb = PathBuilder::new();
        if let Some(r) = krilla::geom::Rect::from_xywh(x, y, w.max(0.01), h.max(0.01)) {
            pb.push_rect(r);
        }
        if let Some(p) = pb.finish() {
            surf.push_clip_path(&p, &FillRule::NonZero);
        }
    }
    surf.set_fill(Some(Fill { paint: color(c).into(), ..Default::default() }));
    let glyphs = run.glyphs;
    let mut i = 0;
    while i < glyphs.len() {
        let g0 = &glyphs[i];
        let mut j = i + 1;
        while j < glyphs.len() && glyphs[j].font_id == g0.font_id && glyphs[j].font_weight == g0.font_weight {
            j += 1;
        }
        let part = &glyphs[i..j];
        if let Some(font) = fonts.get(fs, g0.font_id, g0.font_weight) {
            let ts = part.iter().map(|g| g.start).min().unwrap_or(0);
            let te = part.iter().map(|g| g.end).max().unwrap_or(0);
            let pg: Vec<PGlyph> = part.iter().map(|g| PGlyph { id: g.glyph_id, adv: g.w, dy: 0.0, em: size, range: g.start - ts..(g.end - ts).max(g.start - ts + 1).min(te - ts) }).collect();
            if let Some(t) = s.get(ts..te) {
                surf.draw_glyphs(Point::from_xy(x0 + g0.x, base), &pg, font, t, size, false);
            }
        }
        i = j;
    }
    if clip {
        surf.pop();
    }
}

fn draw_page(surf: &mut Surface, fonts: &mut Fonts, fs: &mut FontSystem, wb: &Workbook, loc: &Locale, s: &Sheet, plan: &Plan, page: &Page, footer: &str) {
    let k = PX * plan.scale;
    let colx = |c: u32| MARGIN + ((s.cols.pos(c) - s.cols.pos(page.cols.0)) as f32) * k;
    let head_h: f32 = (plan.area.a.row..plan.area.a.row + plan.header_rows).map(|r| s.rows.size(r) as f32 * k).sum();
    let head_end = plan.area.a.row + plan.header_rows;
    // The rows of this page: the repeated header rows, then the page's own.
    let rowy = |r: u32| {
        if r < head_end {
            MARGIN + ((s.rows.pos(r) - s.rows.pos(plan.area.a.row)) as f32) * k
        } else {
            MARGIN + head_h + ((s.rows.pos(r) - s.rows.pos(page.rows.0)) as f32) * k
        }
    };
    let cell = |p: Pos| (colx(p.col), rowy(p.row), s.cols.size(p.col) as f32 * k, s.rows.size(p.row) as f32 * k);
    let conditional = !s.cf.is_empty();
    let mut cells: Vec<(Pos, &crate::model::Cell)> = vec![];
    if plan.header_rows > 0 {
        cells.extend(s.range(Range::new(Pos::new(plan.area.a.row, page.cols.0), Pos::new(head_end - 1, page.cols.1))));
    }
    cells.extend(s.range(Range::new(Pos::new(page.rows.0, page.cols.0), Pos::new(page.rows.1, page.cols.1))));
    // Fills (and data bars), then borders, then text.
    for (p, c) in &cells {
        let st = wb.styles.get(c.style);
        let eff = if conditional { s.cf_effect(*p, &c.value) } else { None };
        let (x, y, w, h) = cell(*p);
        if w <= 0.0 || h <= 0.0 {
            continue;
        }
        if let Some(f) = eff.as_ref().and_then(|e| e.fill).or(st.fill) {
            rect(surf, x, y, w, h, f);
        }
        if let Some((frac, bc)) = eff.as_ref().and_then(|e| e.bar) {
            rect(surf, x + 1.0, y + 1.5, (w - 2.0) * frac, h - 3.0, bc);
        }
    }
    for (p, c) in &cells {
        let st = wb.styles.get(c.style);
        let (x, y, w, h) = cell(*p);
        for (side, b) in st.borders.iter().enumerate() {
            if b.style == 0 || w <= 0.0 || h <= 0.0 {
                continue;
            }
            let t = match b.style {
                1 | 4 | 5 => 0.5,
                2 => 1.0,
                _ => 1.5,
            };
            let col = if b.color == 0 { INK } else { b.color };
            match side {
                0 => rect(surf, x, y, t, h, col),
                1 => rect(surf, x, y, w, t, col),
                2 => rect(surf, x + w - t, y, t, h, col),
                _ => rect(surf, x, y + h - t, w, t, col),
            }
        }
    }
    for (p, c) in &cells {
        if c.value.is_empty() {
            continue;
        }
        let st = wb.styles.get(c.style);
        let eff = if conditional { s.cf_effect(*p, &c.value) } else { None };
        let (x, y, w, h) = cell(*p);
        if w <= 0.0 || h <= 0.0 {
            continue;
        }
        let px = if st.size == 0 { crate::render::FONT_PX } else { st.size as f32 / 10.0 * 96.0 / 72.0 };
        let mut t = format::display(&c.value, st, loc);
        if matches!(c.value, Value::Num(_)) && t.chars().count() as f32 * px * 0.56 > w / PX / plan.scale - 6.0 {
            t = "#".repeat(((w / PX / plan.scale - 6.0) / (px * 0.56)).max(1.0) as usize);
        }
        let al = match (st.halign, &c.value) {
            (HAlign::Left, _) => crate::render::Al::Left,
            (HAlign::Center, _) => crate::render::Al::Center,
            (HAlign::Right, _) => crate::render::Al::Right,
            (HAlign::General, Value::Num(_)) => crate::render::Al::Right,
            (HAlign::General, Value::Text(_)) => crate::render::Al::Left,
            (HAlign::General, _) => crate::render::Al::Center,
        };
        let bold = st.bold || eff.as_ref().is_some_and(|e| e.bold);
        let italic = st.italic || eff.as_ref().is_some_and(|e| e.italic);
        let col = eff.as_ref().and_then(|e| e.color).or(st.color).unwrap_or(INK);
        // Left-aligned text may run over the empty cells to its right; the clip is the page.
        let mut w_avail = w;
        if al == crate::render::Al::Left && matches!(c.value, Value::Text(_)) {
            let mut n = p.col + 1;
            while n <= page.cols.1 && s.value(Pos::new(p.row, n)).is_empty() {
                w_avail += s.cols.size(n) as f32 * k;
                n += 1;
            }
        }
        text(surf, fonts, fs, &t, (x, y, w_avail, h), al, px * k, bold, italic, col, true);
        if st.underline {
            rect(surf, x + 1.0, y + h - 2.0, w.min(w_avail) - 2.0, 0.5, col);
        }
    }
    let (pw, ph) = plan.size;
    text(surf, fonts, fs, footer, (MARGIN, ph - MARGIN + 2.0, pw - 2.0 * MARGIN, FOOTER - 4.0), crate::render::Al::Center, 8.0, false, false, 0x8A8F99, false);
}

/// Every sheet of the workbook as a PDF.
pub fn pdf(wb: &Workbook, loc: &Locale, fs: &mut FontSystem) -> Result<Vec<u8>, String> {
    let plans: Vec<(usize, Plan)> = wb.sheets.iter().enumerate().filter_map(|(i, s)| plan(s).map(|p| (i, p))).collect();
    let total: usize = plans.iter().map(|p| p.1.pages.len()).sum();
    if total == 0 {
        return Err("nothing to print".into());
    }
    let mut doc = Document::new();
    let mut fonts = Fonts::default();
    let mut n = 0;
    for (si, plan) in &plans {
        let s = &wb.sheets[*si];
        for page in &plan.pages {
            n += 1;
            let mut p = doc.start_page_with(PageSettings::new(Size::from_wh(plan.size.0, plan.size.1).ok_or("page size")?));
            let mut surf = p.surface();
            draw_page(&mut surf, &mut fonts, fs, wb, loc, s, plan, page, &format!("{} \u{2014} {n}/{total}", s.name));
            surf.finish();
            p.finish();
        }
    }
    doc.set_metadata(krilla::metadata::Metadata::new().creator("Iskra Grid".into()).producer("Iskra Grid (krilla)".into()));
    doc.finish().map_err(|e| format!("{e:?}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Cell;

    fn tall(rows: u32, cols: u32, col_px: f64) -> Sheet {
        let mut s = Sheet::new("S");
        s.load((0..rows).flat_map(|r| (0..cols).map(move |c| (Pos::new(r, c), Cell { value: if r == 0 { Value::text(format!("H{c}")) } else { Value::Num(r as f64) }, style: 0 }))));
        for c in 0..cols {
            s.cols.set(c, Some(col_px));
        }
        s
    }

    #[test]
    fn fit_to_width_scales_down_and_keeps_one_column_of_pages() {
        let mut s = tall(10, 12, 100.0); // 12 × 75 pt = 900 pt on a 523 pt page
        let p = plan(&s).unwrap();
        assert!(p.scale < 0.6 && p.pages.iter().all(|g| g.cols == (0, 11)));
        s.page.fit_width = false;
        let p = plan(&s).unwrap();
        assert_eq!(p.scale, 1.0);
        assert!(p.pages.len() > 1 && p.pages.iter().map(|g| g.cols.1 - g.cols.0 + 1).sum::<u32>() == 12);
    }

    #[test]
    fn landscape_swaps_the_page_and_the_area_limits_what_prints() {
        let mut s = tall(5, 3, 80.0);
        assert!(plan(&s).unwrap().size.0 < plan(&s).unwrap().size.1);
        s.page.landscape = true;
        assert!(plan(&s).unwrap().size.0 > plan(&s).unwrap().size.1);
        s.page.area = Range::parse("A2:B3");
        let p = plan(&s).unwrap();
        assert_eq!((p.pages.len(), p.pages[0].rows, p.pages[0].cols), (1, (1, 2), (0, 1)));
    }

    #[test]
    fn long_sheets_make_several_pages_and_repeat_the_header_row() {
        let mut s = tall(200, 3, 80.0);
        s.page.repeat_rows = 1;
        let p = plan(&s).unwrap();
        assert!(p.pages.len() >= 3 && p.header_rows == 1);
        // No row twice, none missed.
        let rows: u32 = p.pages.iter().map(|g| g.rows.1 - g.rows.0 + 1).sum();
        assert_eq!(rows, 199);
        let mut wb = Workbook::new();
        wb.sheets[0] = s;
        let mut fs = FontSystem::new();
        let bytes = pdf(&wb, &Locale::EN, &mut fs).unwrap();
        let doc = crate::pdfread::Doc::from_bytes(bytes).unwrap();
        assert_eq!(doc.len(), p.pages.len());
        for i in 0..doc.len() {
            assert!(doc.text(i).contains("H0"), "page {i} has no header row");
        }
        assert!(doc.text(doc.len() - 1).contains("199"));
    }
}
