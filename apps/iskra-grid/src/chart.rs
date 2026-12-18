//! Charts: bar (column and horizontal), line and pie. Read from and written to xlsx
//! (`xl/charts/chartN.xml`), drawn with the same rectangles the grid uses, so the live widget and
//! the screenshots show the same thing. Other chart types are kept as they are in the file and
//! shown as a placeholder.

use crate::format::{Locale, display, general};
use crate::model::{Pos, Range, Style, Workbook};
use crate::render::{Al, Prim, Rc, grid_line, mix};
use crate::style;
use cosmic::iced::Color;
use iskra_office_core::xml::{El, esc};

/// Series colours: the activity colours of DESIGN.md, then its muted app colours (never ember,
/// which is the one accent).
pub const SERIES: [u32; 7] = [0x8C6BFF, 0x3DC9A0, 0xE8A23D, 0x2B4A7A, 0x2F5D50, 0x5A2F55, 0x5D4A22];

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    /// `horizontal`: bars; `stacked`: one bar per category.
    Bar { horizontal: bool, stacked: bool },
    Line,
    Pie,
    /// The chart type's element name (`c:areaChart`, ...): kept, not drawn.
    Other(String),
}

/// One series as the file names it: the cells its name, categories and values come from.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Series {
    pub name_ref: Option<String>,
    pub cats_ref: Option<String>,
    pub vals_ref: Option<String>,
    /// What the file cached, for when a reference cannot be followed.
    pub cache: (String, Vec<String>, Vec<f64>),
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Data {
    pub cats: Vec<String>,
    pub series: Vec<(String, Vec<f64>)>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Chart {
    pub kind: Kind,
    pub title: Option<String>,
    pub series: Vec<Series>,
    /// Top-left cell and bottom-right cell (inclusive) of where it sits.
    pub from: Pos,
    pub to: Pos,
    /// The chart part in the package; empty for a chart made in Grid and not saved yet.
    pub part: String,
    /// What the series refer to now (refreshed when cells change).
    pub data: Data,
}

// ---- following references ----

/// `Sheet1!$A$2:$A$6` or `'My sheet'!B3` as (sheet index, range).
pub fn parse_ref(wb: &Workbook, r: &str) -> Option<(usize, Range)> {
    let (sheet, cells) = r.rsplit_once('!')?;
    let name = sheet.trim_matches('\'').replace("''", "'");
    let i = wb.sheets.iter().position(|s| s.name.eq_ignore_ascii_case(&name))?;
    Some((i, Range::parse(&cells.replace('$', ""))?))
}

fn cells_of(wb: &Workbook, r: &str) -> Option<Vec<crate::model::Value>> {
    let (si, range) = parse_ref(wb, r)?;
    let s = &wb.sheets[si];
    let mut out = vec![];
    for row in range.a.row..=range.b.row {
        for col in range.a.col..=range.b.col {
            out.push(s.value(Pos::new(row, col)).clone());
        }
    }
    Some(out)
}

fn shown(v: &crate::model::Value) -> String {
    display(v, &Style::default(), &Locale::EN)
}

impl Chart {
    /// Reads the values the series point at (falls back on the file's cache).
    pub fn refresh(&mut self, wb: &Workbook) {
        let mut d = Data::default();
        for (i, s) in self.series.iter().enumerate() {
            let name = s.name_ref.as_deref().and_then(|r| cells_of(wb, r)).and_then(|v| v.first().map(shown)).filter(|n| !n.is_empty()).unwrap_or_else(|| if s.cache.0.is_empty() { crate::i18n::trf("Series{}", &[&(i + 1).to_string()]) } else { s.cache.0.clone() });
            let vals: Vec<f64> = match s.vals_ref.as_deref().and_then(|r| cells_of(wb, r)) {
                Some(v) => v.iter().map(|x| if let crate::model::Value::Num(n) = x { *n } else { 0.0 }).collect(),
                None => s.cache.2.clone(),
            };
            if i == 0 {
                d.cats = match s.cats_ref.as_deref().and_then(|r| cells_of(wb, r)) {
                    Some(c) => c.iter().map(shown).collect(),
                    None => s.cache.1.clone(),
                };
            }
            d.series.push((name, vals));
        }
        let n = d.series.iter().map(|s| s.1.len()).max().unwrap_or(0);
        while d.cats.len() < n {
            d.cats.push((d.cats.len() + 1).to_string());
        }
        self.data = d;
    }
}

/// Refreshes every chart of the workbook.
pub fn refresh_all(wb: &mut Workbook) {
    for si in 0..wb.sheets.len() {
        let mut charts = std::mem::take(&mut wb.sheets[si].charts);
        for c in &mut charts {
            c.refresh(wb);
        }
        wb.sheets[si].charts = charts;
    }
}

/// A chart over the cells of `sel`: the first row names the series when it is text, the first
/// column holds the categories when it is text, every other column is a series.
pub fn from_selection(wb: &Workbook, sheet: usize, sel: Range, kind: Kind) -> Option<Chart> {
    let s = &wb.sheets[sheet];
    let text = |p: Pos| matches!(s.value(p), crate::model::Value::Text(_));
    let header = (sel.a.col..=sel.b.col).all(|c| text(Pos::new(sel.a.row, c)) || s.value(Pos::new(sel.a.row, c)).is_empty()) && sel.rows() > 1;
    let cats = sel.cols() > 1 && (sel.a.row + u32::from(header)..=sel.b.row).all(|r| text(Pos::new(r, sel.a.col)));
    let (r0, c0) = (sel.a.row + u32::from(header), sel.a.col + u32::from(cats));
    if r0 > sel.b.row || c0 > sel.b.col {
        return None;
    }
    let q = if s.name.contains([' ', '\'', '-']) { format!("'{}'", s.name.replace('\'', "''")) } else { s.name.clone() };
    let rng = |a: Pos, b: Pos| if a == b { format!("{q}!${}${}", crate::model::col_name(a.col), a.row + 1) } else { format!("{q}!${}${}:${}${}", crate::model::col_name(a.col), a.row + 1, crate::model::col_name(b.col), b.row + 1) };
    let mut series = vec![];
    for c in c0..=sel.b.col {
        series.push(Series {
            name_ref: header.then(|| rng(Pos::new(sel.a.row, c), Pos::new(sel.a.row, c))),
            cats_ref: cats.then(|| rng(Pos::new(r0, sel.a.col), Pos::new(sel.b.row, sel.a.col))),
            vals_ref: Some(rng(Pos::new(r0, c), Pos::new(sel.b.row, c))),
            cache: Default::default(),
        });
        if matches!(kind, Kind::Pie) {
            break;
        }
    }
    // To the right of the data, as big as a screenful.
    let from = Pos::new(sel.a.row, sel.b.col + 2);
    let mut c = Chart { kind, title: None, series, from, to: Pos::new(from.row + 14, from.col + 7), part: String::new(), data: Data::default() };
    c.refresh(wb);
    Some(c)
}

// ---- reading and writing chart parts ----

fn val<'a>(e: &'a El, path: &[&str]) -> Option<&'a El> {
    let mut cur = e;
    for p in path {
        cur = cur.child(p)?;
    }
    Some(cur)
}

fn strings_of(e: &El) -> Vec<String> {
    // strCache / numCache: <c:pt idx="n"><c:v>text</c:v></c:pt>
    let mut pts: Vec<(usize, String)> = vec![];
    if let Some(cache) = e.child("strCache").or_else(|| e.child("numCache")) {
        for p in cache.children("pt") {
            if let (Some(i), Some(v)) = (p.attr("idx").and_then(|i| i.parse().ok()), p.child("v")) {
                pts.push((i, v.text()));
            }
        }
    }
    let n = pts.iter().map(|p| p.0 + 1).max().unwrap_or(0).min(100_000);
    let mut out = vec![String::new(); n];
    for (i, v) in pts {
        if i < n {
            out[i] = v;
        }
    }
    out
}

fn series_of(ser: &El) -> Series {
    let refd = |tag: &str| ser.child(tag).and_then(|t| t.child("strRef").or_else(|| t.child("numRef")));
    let f = |tag: &str| refd(tag).and_then(|r| r.child("f")).map(|f| f.text());
    let name = refd("tx").map(strings_of).and_then(|v| v.into_iter().next()).unwrap_or_default();
    let cats = refd("cat").map(strings_of).unwrap_or_default();
    let vals = refd("val").map(strings_of).unwrap_or_default().iter().map(|v| v.trim().parse().unwrap_or(0.0)).collect();
    Series { name_ref: f("tx"), cats_ref: f("cat"), vals_ref: f("val"), cache: (name, cats, vals) }
}

fn title_of(chart: &El) -> Option<String> {
    let t = chart.child("title")?;
    let mut out = String::new();
    let mut runs = vec![];
    t.find_all("t", &mut runs);
    for r in runs {
        out.push_str(&r.text());
    }
    (!out.is_empty()).then_some(out)
}

/// A `chartSpace` as a chart placed at `from`..`to` (None for a part without a plot).
pub fn parse_part(root: &El, from: Pos, to: Pos, part: &str) -> Option<Chart> {
    let chart = root.child("chart")?;
    let plot = chart.child("plotArea")?;
    let ty = plot.els().find(|e| e.tag().ends_with("Chart"))?;
    let kind = match ty.tag() {
        "barChart" => Kind::Bar { horizontal: val(ty, &["barDir"]).and_then(|d| d.attr("val")) == Some("bar"), stacked: matches!(val(ty, &["grouping"]).and_then(|d| d.attr("val")), Some("stacked" | "percentStacked")) },
        "lineChart" => Kind::Line,
        "pieChart" => Kind::Pie,
        other => Kind::Other(other.to_string()),
    };
    Some(Chart { kind, title: title_of(chart), series: ty.children("ser").map(series_of).collect(), from, to, part: part.to_string(), data: Data::default() })
}

const NS_C: &str = "http://schemas.openxmlformats.org/drawingml/2006/chart";
const NS_A: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
const NS_R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

fn ref_el(tag: &str, kind: &str, f: &str) -> String {
    format!("<c:{tag}><c:{kind}><c:f>{}</c:f></c:{kind}></c:{tag}>", esc(f))
}

/// A new chart part for a chart made in Grid.
pub fn part_xml(c: &Chart) -> String {
    let mut s = format!("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<c:chartSpace xmlns:c=\"{NS_C}\" xmlns:a=\"{NS_A}\" xmlns:r=\"{NS_R}\"><c:chart>");
    match &c.title {
        Some(t) => s.push_str(&format!("<c:title><c:tx><c:rich><a:bodyPr/><a:p><a:r><a:t>{}</a:t></a:r></a:p></c:rich></c:tx><c:overlay val=\"0\"/></c:title><c:autoTitleDeleted val=\"0\"/>", esc(t))),
        None => s.push_str("<c:autoTitleDeleted val=\"1\"/>"),
    }
    s.push_str("<c:plotArea><c:layout/>");
    let sers: String = c
        .series
        .iter()
        .enumerate()
        .map(|(i, x)| {
            let mut o = format!("<c:ser><c:idx val=\"{i}\"/><c:order val=\"{i}\"/>");
            if let Some(n) = &x.name_ref {
                o.push_str(&ref_el("tx", "strRef", n));
            }
            if !matches!(c.kind, Kind::Pie) {
                o.push_str(&format!("<c:spPr><a:solidFill><a:srgbClr val=\"{:06X}\"/></a:solidFill></c:spPr>", SERIES[i % SERIES.len()]));
            }
            if matches!(c.kind, Kind::Line) {
                o.push_str(&format!("<c:marker><c:symbol val=\"none\"/></c:marker>"));
            }
            if let Some(r) = &x.cats_ref {
                o.push_str(&ref_el("cat", "strRef", r));
            }
            if let Some(r) = &x.vals_ref {
                o.push_str(&ref_el("val", "numRef", r));
            }
            o.push_str("</c:ser>");
            o
        })
        .collect();
    let axes = "<c:axId val=\"111111\"/><c:axId val=\"222222\"/>";
    match &c.kind {
        Kind::Bar { horizontal, stacked } => s.push_str(&format!("<c:barChart><c:barDir val=\"{}\"/><c:grouping val=\"{}\"/><c:varyColors val=\"0\"/>{sers}{}{axes}</c:barChart>", if *horizontal { "bar" } else { "col" }, if *stacked { "stacked" } else { "clustered" }, if *stacked { "<c:overlap val=\"100\"/>" } else { "" })),
        Kind::Line => s.push_str(&format!("<c:lineChart><c:grouping val=\"standard\"/><c:varyColors val=\"0\"/>{sers}<c:marker val=\"1\"/>{axes}</c:lineChart>")),
        Kind::Pie => s.push_str(&format!("<c:pieChart><c:varyColors val=\"1\"/>{sers}<c:firstSliceAng val=\"0\"/></c:pieChart>")),
        Kind::Other(_) => {}
    }
    if !matches!(c.kind, Kind::Pie | Kind::Other(_)) {
        let horizontal = matches!(c.kind, Kind::Bar { horizontal: true, .. });
        let (cat_pos, val_pos) = if horizontal { ("l", "b") } else { ("b", "l") };
        s.push_str(&format!("<c:catAx><c:axId val=\"111111\"/><c:scaling><c:orientation val=\"minMax\"/></c:scaling><c:delete val=\"0\"/><c:axPos val=\"{cat_pos}\"/><c:crossAx val=\"222222\"/></c:catAx><c:valAx><c:axId val=\"222222\"/><c:scaling><c:orientation val=\"minMax\"/></c:scaling><c:delete val=\"0\"/><c:axPos val=\"{val_pos}\"/><c:majorGridlines/><c:crossAx val=\"111111\"/></c:valAx>"));
    }
    s.push_str("</c:plotArea><c:legend><c:legendPos val=\"b\"/></c:legend><c:plotVisOnly val=\"1\"/></c:chart></c:chartSpace>");
    s
}

// ---- drawing ----

fn rect(p: &mut Vec<Prim>, x: f32, y: f32, w: f32, h: f32, c: Color) {
    if w > 0.0 && h > 0.0 {
        p.push(Prim::Rect { r: Rc::new(x, y, w, h), c });
    }
}

fn rgb(c: u32) -> Color {
    Color::from_rgb((c >> 16) as f32 / 255., ((c >> 8) & 255) as f32 / 255., (c & 255) as f32 / 255.)
}

#[allow(clippy::too_many_arguments)]
fn text(p: &mut Vec<Prim>, r: Rc, clip: Rc, s: &str, c: Color, bold: bool, size: f32, al: Al) {
    p.push(Prim::Text { r, clip, s: s.to_string(), c, bold, italic: false, size, al });
}

/// A line of width 2 as runs of rectangles: along the longer axis, one rectangle per stretch
/// that stays on the same pixel row (or column).
fn line(p: &mut Vec<Prim>, a: (f32, f32), b: (f32, f32), c: Color) {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    if dx.abs() >= dy.abs() {
        let (a, b) = if a.0 <= b.0 { (a, b) } else { (b, a) };
        let slope = if b.0 > a.0 { (b.1 - a.1) / (b.0 - a.0) } else { 0.0 };
        let (x0, x1) = (a.0.round() as i32, b.0.round() as i32);
        let mut run = (x0, (a.1).round() as i32);
        for x in x0..=x1 {
            let y = (a.1 + slope * (x as f32 - a.0)).round() as i32;
            if y != run.1 {
                rect(p, run.0 as f32, run.1 as f32 - 1.0, (x - run.0) as f32, 2.0, c);
                run = (x, y);
            }
        }
        rect(p, run.0 as f32, run.1 as f32 - 1.0, (x1 + 1 - run.0) as f32, 2.0, c);
    } else {
        let (a, b) = if a.1 <= b.1 { (a, b) } else { (b, a) };
        let slope = (b.0 - a.0) / (b.1 - a.1);
        let (y0, y1) = (a.1.round() as i32, b.1.round() as i32);
        let mut run = (y0, a.0.round() as i32);
        for y in y0..=y1 {
            let x = (a.0 + slope * (y as f32 - a.1)).round() as i32;
            if x != run.1 {
                rect(p, run.1 as f32 - 1.0, run.0 as f32, 2.0, (y - run.0) as f32, c);
                run = (y, x);
            }
        }
        rect(p, run.1 as f32 - 1.0, run.0 as f32, 2.0, (y1 + 1 - run.0) as f32, c);
    }
}

/// A step of 1, 2 or 5 times a power of ten, so that the axis has about five ticks.
fn nice_step(span: f64) -> f64 {
    let raw = (span / 5.0).max(f64::MIN_POSITIVE);
    let mag = 10f64.powf(raw.log10().floor());
    let f = raw / mag;
    mag * if f <= 1.0 { 1.0 } else if f <= 2.0 { 2.0 } else if f <= 5.0 { 5.0 } else { 10.0 }
}

/// Draws `c` inside `r`. `placeholder` is the text for a chart type that is not drawn.
pub fn draw(c: &Chart, r: Rc, placeholder: &str, measure: &mut dyn FnMut(&str, f32, bool, bool) -> f32) -> Vec<Prim> {
    let mut p = vec![Prim::Rect { r, c: style::PAPER }];
    let ink = style::INK;
    let quiet = mix(style::PAPER, style::INK, 0.62);
    let grid = grid_line();
    // Border.
    for (x, y, w, h) in [(r.x, r.y, r.w, 1.0), (r.x, r.y + r.h - 1.0, r.w, 1.0), (r.x, r.y, 1.0, r.h), (r.x + r.w - 1.0, r.y, 1.0, r.h)] {
        rect(&mut p, x, y, w, h, mix(style::PAPER, style::INK, 0.3));
    }
    if let Kind::Other(_) = c.kind {
        text(&mut p, r, r, placeholder, quiet, false, 13.0, Al::Center);
        return p;
    }
    let mut top = r.y + 8.0;
    if let Some(t) = &c.title {
        text(&mut p, Rc::new(r.x + 8.0, top, r.w - 16.0, 24.0), r, t, ink, true, 14.0, Al::Center);
        top += 28.0;
    }
    let d = &c.data;
    let n = d.cats.len().max(1);
    // The legend: under the plot (a pie lists its slices at the right instead).
    let pie = matches!(c.kind, Kind::Pie);
    let entries: Vec<String> = if pie { d.cats.clone() } else if d.series.len() > 1 { d.series.iter().map(|s| s.0.clone()).collect() } else { vec![] };
    let mut bottom = r.y + r.h - 8.0;
    let mut legend_right = 0.0;
    if !entries.is_empty() {
        if pie {
            legend_right = entries.iter().map(|e| measure(e, 12.0, false, false)).fold(0.0, f32::max) + 40.0;
            for (i, e) in entries.iter().enumerate() {
                let y = top + 4.0 + i as f32 * 20.0;
                if y + 16.0 > bottom {
                    break;
                }
                rect(&mut p, r.x + r.w - legend_right - 4.0, y + 3.0, 10.0, 10.0, rgb(SERIES[i % SERIES.len()]));
                text(&mut p, Rc::new(r.x + r.w - legend_right + 12.0, y, legend_right - 16.0, 16.0), r, e, ink, false, 12.0, Al::Left);
            }
        } else {
            let widths: Vec<f32> = entries.iter().map(|e| measure(e, 12.0, false, false) + 28.0).collect();
            let mut x = r.x + (r.w - widths.iter().sum::<f32>()).max(8.0) / 2.0;
            for (i, e) in entries.iter().enumerate() {
                rect(&mut p, x, bottom - 12.0, 10.0, 10.0, rgb(SERIES[i % SERIES.len()]));
                text(&mut p, Rc::new(x + 16.0, bottom - 16.0, widths[i] - 16.0, 16.0), r, e, ink, false, 12.0, Al::Left);
                x += widths[i];
            }
            bottom -= 24.0;
        }
    }
    if pie {
        let vals: Vec<f64> = d.series.first().map(|s| s.1.iter().map(|v| v.max(0.0)).collect()).unwrap_or_default();
        let total: f64 = vals.iter().sum();
        let (cx, cy) = (r.x + (r.w - legend_right) / 2.0, (top + bottom) / 2.0);
        let rad = ((r.w - legend_right).min(bottom - top) / 2.0 - 8.0).max(8.0);
        if total > 0.0 {
            let mut edges = vec![];
            let mut acc = 0.0;
            for v in &vals {
                acc += v / total;
                edges.push(acc);
            }
            let slice_at = |dx: f32, dy: f32| {
                // Clockwise from the top.
                let a = (dx.atan2(-dy) as f64 / std::f64::consts::TAU).rem_euclid(1.0);
                edges.iter().position(|e| a < *e).unwrap_or(edges.len() - 1)
            };
            let mut y = (cy - rad).floor();
            while y < cy + rad {
                let dy = y + 0.5 - cy;
                let hw = (rad * rad - dy * dy).max(0.0).sqrt();
                let mut x = (cx - hw).ceil();
                let mut run: Option<(usize, f32)> = None;
                while x <= (cx + hw).floor() {
                    let s = slice_at(x + 0.5 - cx, dy);
                    match run {
                        Some((rs, _)) if rs == s => {}
                        Some((rs, start)) => {
                            rect(&mut p, start, y, x - start, 1.0, rgb(SERIES[rs % SERIES.len()]));
                            run = Some((s, x));
                        }
                        None => run = Some((s, x)),
                    }
                    x += 1.0;
                }
                if let Some((rs, start)) = run {
                    rect(&mut p, start, y, x - start, 1.0, rgb(SERIES[rs % SERIES.len()]));
                }
                y += 1.0;
            }
        }
        return p;
    }
    // Axes: values between `lo` and `hi`, categories along the other side.
    let stacked = matches!(c.kind, Kind::Bar { stacked: true, .. });
    let horizontal = matches!(c.kind, Kind::Bar { horizontal: true, .. });
    let sums = |i: usize| -> (f64, f64) {
        let (mut neg, mut pos) = (0.0, 0.0);
        for s in &d.series {
            let v = s.1.get(i).copied().unwrap_or(0.0);
            if v < 0.0 { neg += v } else { pos += v }
        }
        (neg, pos)
    };
    let (mut lo, mut hi) = (0.0f64, 0.0f64);
    for i in 0..n {
        if stacked {
            let (a, b) = sums(i);
            lo = lo.min(a);
            hi = hi.max(b);
        } else {
            for s in &d.series {
                let v = s.1.get(i).copied().unwrap_or(0.0);
                lo = lo.min(v);
                hi = hi.max(v);
            }
        }
    }
    if hi <= lo {
        hi = lo + 1.0;
    }
    let step = nice_step(hi - lo);
    let (lo, hi) = ((lo / step).floor() * step, (hi / step).ceil() * step);
    let label_w = if horizontal { 60.0 } else { (0..=((hi - lo) / step).round() as i32).map(|k| measure(&general(lo + k as f64 * step, 8), 11.0, false, false)).fold(0.0, f32::max) + 10.0 };
    let (px0, py0) = (r.x + 8.0 + label_w, top + 4.0);
    let (px1, py1) = (r.x + r.w - 12.0, bottom - if horizontal { 18.0 } else { 22.0 });
    if px1 - px0 < 20.0 || py1 - py0 < 20.0 {
        return p;
    }
    let (pw, ph) = (px1 - px0, py1 - py0);
    let along = |v: f64| ((v - lo) / (hi - lo)) as f32;
    // Gridlines and value labels.
    let ticks = ((hi - lo) / step).round() as i32;
    for k in 0..=ticks {
        let v = lo + k as f64 * step;
        let lab = general(v, 8);
        if horizontal {
            let x = px0 + along(v) * pw;
            rect(&mut p, x, py0, 1.0, ph, grid);
            text(&mut p, Rc::new(x - 30.0, py1 + 2.0, 60.0, 14.0), r, &lab, quiet, false, 11.0, Al::Center);
        } else {
            let y = py1 - along(v) * ph;
            rect(&mut p, px0, y, pw, 1.0, grid);
            text(&mut p, Rc::new(r.x + 4.0, y - 8.0, label_w - 8.0, 16.0), r, &lab, quiet, false, 11.0, Al::Right);
        }
    }
    // The zero line.
    if horizontal {
        rect(&mut p, px0 + along(0.0) * pw, py0, 1.0, ph, quiet);
    } else {
        rect(&mut p, px0, py1 - along(0.0) * ph, pw, 1.0, quiet);
    }
    let slot = if horizontal { ph } else { pw } / n as f32;
    let nser = d.series.len().max(1);
    let cat_pos = |i: usize| i as f32 * slot;
    for (i, cat) in d.cats.iter().enumerate().take(n) {
        // Skip labels that would touch (a long axis shows every few).
        let every = ((measure(cat, 11.0, false, false) + 6.0) / slot.max(1.0)).ceil().max(1.0) as usize;
        if horizontal {
            text(&mut p, Rc::new(r.x + 4.0, py0 + cat_pos(i), label_w + 4.0, slot), r, cat, quiet, false, 11.0, Al::Right);
        } else if i % every == 0 {
            text(&mut p, Rc::new(px0 + cat_pos(i) - 20.0, py1 + 4.0, slot + 40.0, 16.0), r, cat, quiet, false, 11.0, Al::Center);
        }
    }
    match &c.kind {
        Kind::Bar { .. } => {
            let gap = slot * 0.2;
            for i in 0..n {
                let (mut neg, mut pos) = (0.0f64, 0.0f64);
                for (k, s) in d.series.iter().enumerate() {
                    let v = s.1.get(i).copied().unwrap_or(0.0);
                    let col = rgb(SERIES[k % SERIES.len()]);
                    let (a, b) = if stacked {
                        let base = if v < 0.0 { &mut neg } else { &mut pos };
                        let a = *base;
                        *base += v;
                        (a, *base)
                    } else {
                        (0.0, v)
                    };
                    let (u0, u1) = (along(a.min(b)), along(a.max(b)));
                    let (off, thick) = if stacked { (gap / 2.0, slot - gap) } else { (gap / 2.0 + (slot - gap) / nser as f32 * k as f32, (slot - gap) / nser as f32) };
                    if horizontal {
                        rect(&mut p, px0 + u0 * pw, py0 + cat_pos(i) + off, (u1 - u0) * pw, thick, col);
                    } else {
                        rect(&mut p, px0 + cat_pos(i) + off, py1 - u1 * ph, thick, (u1 - u0) * ph, col);
                    }
                }
            }
        }
        Kind::Line => {
            for (k, s) in d.series.iter().enumerate() {
                let col = rgb(SERIES[k % SERIES.len()]);
                let pts: Vec<(f32, f32)> = s.1.iter().enumerate().map(|(i, v)| (px0 + cat_pos(i) + slot / 2.0, py1 - along(*v) * ph)).collect();
                for w in pts.windows(2) {
                    line(&mut p, w[0], w[1], col);
                }
                for q in &pts {
                    rect(&mut p, q.0 - 3.0, q.1 - 3.0, 6.0, 6.0, col);
                }
            }
        }
        _ => {}
    }
    // The plot's left and bottom edges.
    rect(&mut p, px0, py0, 1.0, ph, quiet);
    p
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Cell, Value};

    fn wb() -> Workbook {
        let mut wb = Workbook::new();
        let rows = [("Q1", 10.0, 4.0), ("Q2", 14.0, 9.0), ("Q3", 8.0, 12.0)];
        let mut cells = vec![(Pos::new(0, 1), Cell { value: Value::text("Sales"), style: 0 }), (Pos::new(0, 2), Cell { value: Value::text("Costs"), style: 0 })];
        for (i, (q, a, b)) in rows.iter().enumerate() {
            let r = i as u32 + 1;
            cells.push((Pos::new(r, 0), Cell { value: Value::text(*q), style: 0 }));
            cells.push((Pos::new(r, 1), Cell { value: Value::Num(*a), style: 0 }));
            cells.push((Pos::new(r, 2), Cell { value: Value::Num(*b), style: 0 }));
        }
        wb.sheets[0].load(cells);
        wb
    }

    #[test]
    fn a_selection_becomes_a_chart_with_names_categories_and_series() {
        let wb = wb();
        let c = from_selection(&wb, 0, Range::parse("A1:C4").unwrap(), Kind::Bar { horizontal: false, stacked: false }).unwrap();
        assert_eq!(c.series.len(), 2);
        assert_eq!(c.series[0].name_ref.as_deref(), Some("Sheet1!$B$1"));
        assert_eq!(c.series[1].vals_ref.as_deref(), Some("Sheet1!$C$2:$C$4"));
        assert_eq!(c.data.cats, ["Q1", "Q2", "Q3"]);
        assert_eq!(c.data.series[0], ("Sales".to_string(), vec![10.0, 14.0, 8.0]));
        let pie = from_selection(&wb, 0, Range::parse("A1:C4").unwrap(), Kind::Pie).unwrap();
        assert_eq!(pie.series.len(), 1);
    }

    #[test]
    fn the_part_we_write_is_the_part_we_read() {
        let wb = wb();
        for kind in [Kind::Bar { horizontal: false, stacked: false }, Kind::Bar { horizontal: true, stacked: true }, Kind::Line, Kind::Pie] {
            let mut c = from_selection(&wb, 0, Range::parse("A1:C4").unwrap(), kind.clone()).unwrap();
            c.title = Some("Q & A".into());
            let root = iskra_office_core::xml::parse(part_xml(&c).as_bytes()).unwrap();
            let mut back = parse_part(&root, c.from, c.to, "x").unwrap();
            back.part.clear();
            back.refresh(&wb);
            assert_eq!(back.kind, c.kind);
            assert_eq!(back.title.as_deref(), Some("Q & A"));
            assert_eq!(back.series, c.series);
            assert_eq!(back.data, c.data);
        }
    }

    #[test]
    fn every_kind_draws_something_inside_its_box() {
        let wb = wb();
        let boxr = Rc::new(100.0, 50.0, 420.0, 300.0);
        for kind in [Kind::Bar { horizontal: false, stacked: false }, Kind::Bar { horizontal: true, stacked: false }, Kind::Line, Kind::Pie] {
            let c = from_selection(&wb, 0, Range::parse("A1:C4").unwrap(), kind).unwrap();
            let prims = draw(&c, boxr, "n/a", &mut |s, _, _, _| s.len() as f32 * 6.0);
            assert!(prims.len() > 10);
            for q in &prims {
                if let Prim::Rect { r, .. } = q {
                    assert!(r.x >= boxr.x - 1.0 && r.y >= boxr.y - 1.0 && r.x + r.w <= boxr.x + boxr.w + 1.0 && r.y + r.h <= boxr.y + boxr.h + 1.0, "{r:?} outside");
                }
            }
        }
        let other = Chart { kind: Kind::Other("areaChart".into()), ..from_selection(&wb, 0, Range::parse("A1:C4").unwrap(), Kind::Line).unwrap() };
        let prims = draw(&other, boxr, "Chart not shown", &mut |s, _, _, _| s.len() as f32 * 6.0);
        assert!(prims.iter().any(|p| matches!(p, Prim::Text { s, .. } if s == "Chart not shown")));
    }

    #[test]
    fn ticks_are_round() {
        assert_eq!(nice_step(14.0), 5.0);
        assert_eq!(nice_step(1.0), 0.2);
        assert_eq!(nice_step(1000.0), 200.0);
    }
}
