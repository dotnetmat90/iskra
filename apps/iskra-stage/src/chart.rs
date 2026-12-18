//! Charts and tables from a range copied in Grid: the clipboard's tab-separated text becomes a
//! table or a bar, line or pie chart. A chart is stored as a DrawingML chart part with its values
//! written in (no embedded workbook), and drawn here from those values.
//!
//! Debt: Grid keeps its chart code in the `iskra-grid` binary, tied to its workbook and widgets, so
//! this is a small copy of the same ideas (same series colours, the same "first row names the
//! series, first column holds the categories" rule), not a call into `iskra-office-core`.

use crate::xml::{El, esc, parse};

/// Series colours, as in Grid: the activity colours of DESIGN.md, then its muted app colours.
pub const SERIES: [u32; 7] = [0x8C6BFF, 0x3DC9A0, 0xE8A23D, 0x2B4A7A, 0x2F5D50, 0x5A2F55, 0x5D4A22];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CKind {
    Bar,
    Line,
    Pie,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Chart {
    pub kind: CKind,
    pub title: Option<String>,
    pub cats: Vec<String>,
    pub series: Vec<(String, Vec<f64>)>,
}

/// Cells of a pasted range: rows of text, split at tabs (what Grid copies), or at semicolons
/// when there are no tabs (a Polish CSV). A lone line of text is one cell.
pub fn rows(text: &str) -> Vec<Vec<String>> {
    let sep = if text.contains('\t') { '\t' } else { ';' };
    let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    let w = lines.iter().map(|l| l.split(sep).count()).max().unwrap_or(0);
    lines.iter().map(|l| (0..w).map(|i| l.split(sep).nth(i).unwrap_or("").trim().to_string()).collect()).collect()
}

fn num(s: &str) -> Option<f64> {
    let t: String = s.trim().trim_end_matches('%').replace(['\u{a0}', ' '], "").replace(',', ".");
    t.parse().ok()
}

/// A chart over the range: when the first row is all text it names the series, when the first
/// column is text it holds the categories, every other column is a series.
pub fn from_rows(r: &[Vec<String>], kind: CKind) -> Option<Chart> {
    let w = r.first()?.len();
    let header = r.len() > 1 && r[0].iter().all(|c| num(c).is_none());
    let body = &r[usize::from(header)..];
    let cats = w > 1 && body.iter().all(|row| num(&row[0]).is_none());
    let c0 = usize::from(cats);
    if body.is_empty() || c0 >= w || !body.iter().any(|row| row[c0..].iter().any(|v| num(v).is_some())) {
        return None;
    }
    let series: Vec<(String, Vec<f64>)> = (c0..w).map(|c| (if header { r[0][c].clone() } else { crate::i18n::trf("Series{}", &[&(c - c0 + 1).to_string()]) }, body.iter().map(|row| num(&row[c]).unwrap_or(0.0)).collect())).collect();
    let cats = if cats { body.iter().map(|row| row[0].clone()).collect() } else { (1..=body.len()).map(|i| i.to_string()).collect() };
    Some(Chart { kind, title: None, cats, series })
}

// ---- the chart part ----

fn ser_xml(i: usize, name: &str, cats: &[String], vals: &[f64], pie: bool) -> String {
    let pts = |items: Vec<String>| items.iter().enumerate().map(|(i, v)| format!("<c:pt idx=\"{i}\"><c:v>{v}</c:v></c:pt>")).collect::<String>();
    let col = SERIES[i % SERIES.len()];
    let sp = if pie { String::new() } else { format!("<c:spPr><a:solidFill><a:srgbClr val=\"{col:06X}\"/></a:solidFill><a:ln w=\"28575\"><a:solidFill><a:srgbClr val=\"{col:06X}\"/></a:solidFill></a:ln></c:spPr>") };
    format!(
        "<c:ser><c:idx val=\"{i}\"/><c:order val=\"{i}\"/><c:tx><c:v>{}</c:v></c:tx>{sp}<c:cat><c:strLit><c:ptCount val=\"{}\"/>{}</c:strLit></c:cat><c:val><c:numLit><c:ptCount val=\"{}\"/>{}</c:numLit></c:val></c:ser>",
        esc(name),
        cats.len(),
        pts(cats.iter().map(|c| esc(c)).collect()),
        vals.len(),
        pts(vals.iter().map(|v| v.to_string()).collect())
    )
}

/// The `chartN.xml` part for the chart.
pub fn write(c: &Chart) -> Vec<u8> {
    let sers: String = c.series.iter().enumerate().map(|(i, (n, v))| ser_xml(i, n, &c.cats, v, c.kind == CKind::Pie)).collect();
    let (body, axes) = match c.kind {
        CKind::Bar => (format!("<c:barChart><c:barDir val=\"col\"/><c:grouping val=\"clustered\"/><c:varyColors val=\"0\"/>{sers}<c:axId val=\"1\"/><c:axId val=\"2\"/></c:barChart>"), true),
        CKind::Line => (format!("<c:lineChart><c:grouping val=\"standard\"/><c:varyColors val=\"0\"/>{sers}<c:marker val=\"1\"/><c:axId val=\"1\"/><c:axId val=\"2\"/></c:lineChart>"), true),
        CKind::Pie => (format!("<c:pieChart><c:varyColors val=\"1\"/>{sers}<c:firstSliceAng val=\"0\"/></c:pieChart>"), false),
    };
    let axes = if axes { "<c:catAx><c:axId val=\"1\"/><c:scaling><c:orientation val=\"minMax\"/></c:scaling><c:delete val=\"0\"/><c:axPos val=\"b\"/><c:crossAx val=\"2\"/></c:catAx><c:valAx><c:axId val=\"2\"/><c:scaling><c:orientation val=\"minMax\"/></c:scaling><c:delete val=\"0\"/><c:axPos val=\"l\"/><c:crossAx val=\"1\"/></c:valAx>" } else { "" };
    let title = match &c.title {
        Some(t) => format!("<c:title><c:tx><c:rich><a:bodyPr/><a:p><a:r><a:t>{}</a:t></a:r></a:p></c:rich></c:tx><c:overlay val=\"0\"/></c:title><c:autoTitleDeleted val=\"0\"/>", esc(t)),
        None => "<c:autoTitleDeleted val=\"1\"/>".into(),
    };
    format!("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<c:chartSpace xmlns:c=\"http://schemas.openxmlformats.org/drawingml/2006/chart\" xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\"><c:chart>{title}<c:plotArea><c:layout/>{body}{axes}</c:plotArea><c:legend><c:legendPos val=\"b\"/><c:overlay val=\"0\"/></c:legend><c:plotVisOnly val=\"1\"/></c:chart></c:chartSpace>").into_bytes()
}

fn pts(e: Option<&El>) -> Vec<String> {
    let Some(e) = e else { return vec![] };
    let mut all = Vec::new();
    e.find_all("pt", &mut all);
    let mut v: Vec<(usize, String)> = all.iter().map(|p| (p.attr("idx").and_then(|i| i.parse().ok()).unwrap_or(0), p.child("v").map(|v| v.text()).unwrap_or_default())).collect();
    v.sort_by_key(|(i, _)| *i);
    v.into_iter().map(|(_, s)| s).collect()
}

/// A bar, line or pie chart part, from the values it holds. Other types, or series that only
/// point at cells without caching them, are not drawn (`None`).
pub fn read(bytes: &[u8]) -> Option<Chart> {
    let root = parse(bytes).ok()?;
    let plot = root.find("plotArea")?;
    let (kind, group) = plot.els().find_map(|e| match e.tag() {
        "barChart" => Some((CKind::Bar, e)),
        "lineChart" => Some((CKind::Line, e)),
        "pieChart" => Some((CKind::Pie, e)),
        _ => None,
    })?;
    let mut c = Chart { kind, title: root.child("chart").and_then(|c| c.child("title")).map(|t| t.text()).filter(|t| !t.is_empty()), cats: vec![], series: vec![] };
    for (i, s) in group.children("ser").enumerate() {
        let name = s.child("tx").map(|t| t.text()).filter(|n| !n.is_empty()).unwrap_or_else(|| crate::i18n::trf("Series{}", &[&(i + 1).to_string()]));
        let vals: Vec<f64> = pts(s.child("val")).iter().map(|v| v.parse().unwrap_or(0.0)).collect();
        if i == 0 {
            c.cats = pts(s.child("cat"));
        }
        c.series.push((name, vals));
    }
    let n = c.series.iter().map(|s| s.1.len()).max().unwrap_or(0);
    while c.cats.len() < n {
        c.cats.push((c.cats.len() + 1).to_string());
    }
    (!c.series.is_empty()).then_some(c)
}

/// The slide-side element: a `p:graphicFrame` pointing at the chart part by relationship id.
pub fn frame(id: u32, name: &str, rid: &str) -> El {
    let x = format!("<p:graphicFrame xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" xmlns:p=\"http://schemas.openxmlformats.org/presentationml/2006/main\"><p:nvGraphicFramePr><p:cNvPr id=\"{id}\" name=\"{}\"/><p:cNvGraphicFramePr/><p:nvPr/></p:nvGraphicFramePr><p:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"0\" cy=\"0\"/></p:xfrm><a:graphic><a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/chart\"><c:chart xmlns:c=\"http://schemas.openxmlformats.org/drawingml/2006/chart\" r:id=\"{rid}\"/></a:graphicData></a:graphic></p:graphicFrame>", esc(name));
    parse(x.as_bytes()).expect("a chart frame")
}

/// A table frame of the cells, `w` EMU wide with rows of `row_h`; the first row is the header.
pub fn table_frame(id: u32, name: &str, cells: &[Vec<String>], w: i64, row_h: i64) -> El {
    let (rows, cols) = (cells.len(), cells.first().map_or(1, |r| r.len()).max(1));
    let cw = w / cols as i64;
    let grid: String = (0..cols).map(|_| format!("<a:gridCol w=\"{cw}\"/>")).collect();
    let tr: String = cells
        .iter()
        .enumerate()
        .map(|(ri, row)| {
            let tcs: String = row
                .iter()
                .map(|t| {
                    let rpr = format!("<a:rPr lang=\"pl-PL\" sz=\"1600\"{}/>", if ri == 0 { " b=\"1\"" } else { "" });
                    let run = if t.is_empty() { String::new() } else { format!("<a:r>{rpr}<a:t>{}</a:t></a:r>", esc(t)) };
                    let fill = if ri == 0 { "<a:solidFill><a:schemeClr val=\"bg2\"/></a:solidFill>" } else { "" };
                    format!("<a:tc><a:txBody><a:bodyPr/><a:lstStyle/><a:p>{run}</a:p></a:txBody><a:tcPr anchor=\"ctr\">{fill}</a:tcPr></a:tc>")
                })
                .collect();
            format!("<a:tr h=\"{row_h}\">{tcs}</a:tr>")
        })
        .collect();
    let x = format!("<p:graphicFrame xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" xmlns:p=\"http://schemas.openxmlformats.org/presentationml/2006/main\"><p:nvGraphicFramePr><p:cNvPr id=\"{id}\" name=\"{}\"/><p:cNvGraphicFramePr><a:graphicFrameLocks noGrp=\"1\"/></p:cNvGraphicFramePr><p:nvPr/></p:nvGraphicFramePr><p:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"{w}\" cy=\"{}\"/></p:xfrm><a:graphic><a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/table\"><a:tbl><a:tblPr firstRow=\"1\" bandRow=\"1\"/><a:tblGrid>{grid}</a:tblGrid>{tr}</a:tbl></a:graphicData></a:graphic></p:graphicFrame>", esc(name), row_h * rows as i64);
    parse(x.as_bytes()).expect("a table frame")
}

// ---- drawing ----

/// What to draw, in pixels of the chart's own box (origin top-left).
#[derive(Clone, Debug, PartialEq)]
pub enum Prim {
    Rect { x: f32, y: f32, w: f32, h: f32, col: u32 },
    Line { pts: Vec<(f32, f32)>, col: u32, width: f32 },
    /// Angles in radians clockwise from twelve o'clock.
    Slice { cx: f32, cy: f32, r: f32, a0: f32, a1: f32, col: u32 },
    /// `align`: 0 left, 1 centre, 2 right of `x`; `y` is the middle of the line.
    Text { x: f32, y: f32, s: String, size: f32, align: u8, col: u32 },
}

fn nice_max(v: f64) -> f64 {
    if v <= 0.0 {
        return 1.0;
    }
    let p = 10f64.powf(v.log10().floor());
    [1.0, 2.0, 2.5, 5.0, 10.0].iter().map(|m| m * p).find(|m| *m >= v).unwrap_or(10.0 * p)
}

fn short(v: f64) -> String {
    if v.fract().abs() < 1e-9 { format!("{}", v as i64) } else { format!("{v:.1}") }
}

/// The chart as shapes and labels in a `w` x `h` box. `text` is the label colour; `k` scales
/// type from points to pixels.
pub fn layout(c: &Chart, w: f32, h: f32, k: f32, text: u32) -> Vec<Prim> {
    let mut out = Vec::new();
    let fs = 11.0 * k;
    let mut top = 6.0 * k;
    if let Some(t) = &c.title {
        out.push(Prim::Text { x: w / 2.0, y: top + 9.0 * k, s: t.clone(), size: 15.0 * k, align: 1, col: text });
        top += 24.0 * k;
    }
    // Legend: a row of colour keys under the chart, when there is more than one thing to name.
    let names: Vec<(String, u32)> = if c.kind == CKind::Pie { c.cats.iter().enumerate().map(|(i, n)| (n.clone(), SERIES[i % SERIES.len()])).collect() } else if c.series.len() > 1 { c.series.iter().enumerate().map(|(i, s)| (s.0.clone(), SERIES[i % SERIES.len()])).collect() } else { vec![] };
    let mut bottom = h - 6.0 * k;
    if !names.is_empty() {
        let y = bottom - 7.0 * k;
        let total: f32 = names.iter().map(|(n, _)| 22.0 * k + n.chars().count() as f32 * fs * 0.55).sum();
        let mut x = ((w - total) / 2.0).max(4.0 * k);
        for (n, col) in &names {
            out.push(Prim::Rect { x, y: y - 5.0 * k, w: 10.0 * k, h: 10.0 * k, col: *col });
            out.push(Prim::Text { x: x + 14.0 * k, y, s: n.clone(), size: fs, align: 0, col: text });
            x += 22.0 * k + n.chars().count() as f32 * fs * 0.55;
        }
        bottom -= 22.0 * k;
    }
    if c.kind == CKind::Pie {
        let vals: Vec<f64> = c.series.first().map(|s| s.1.iter().map(|v| v.max(0.0)).collect()).unwrap_or_default();
        let total: f64 = vals.iter().sum();
        let (cx, cy, r) = (w / 2.0, (top + bottom) / 2.0, ((bottom - top).min(w) / 2.0 - 4.0 * k).max(4.0));
        let mut a = 0.0f32;
        for (i, v) in vals.iter().enumerate() {
            let da = if total > 0.0 { (v / total) as f32 * std::f32::consts::TAU } else { 0.0 };
            if da > 0.0 {
                out.push(Prim::Slice { cx, cy, r, a0: a, a1: a + da, col: SERIES[i % SERIES.len()] });
            }
            a += da;
        }
        return out;
    }
    // Axes: values on the left, categories under the plot.
    let max = nice_max(c.series.iter().flat_map(|s| s.1.iter().copied()).fold(0.0, f64::max));
    let (left, right) = (34.0 * k, w - 8.0 * k);
    let plot_bottom = bottom - 16.0 * k;
    let (px, pw, ph) = (left, right - left, (plot_bottom - top - 4.0 * k).max(4.0));
    let line = 0x808080;
    for t in 0..=5 {
        let v = max * t as f64 / 5.0;
        let y = plot_bottom - ph * t as f32 / 5.0;
        out.push(Prim::Line { pts: vec![(px, y), (px + pw, y)], col: line, width: (if t == 0 { 1.5 } else { 0.75 }) * k });
        out.push(Prim::Text { x: px - 4.0 * k, y, s: short(v), size: fs, align: 2, col: text });
    }
    let n = c.cats.len().max(1);
    let slot = pw / n as f32;
    for (i, cat) in c.cats.iter().enumerate() {
        out.push(Prim::Text { x: px + slot * (i as f32 + 0.5), y: plot_bottom + 9.0 * k, s: cat.clone(), size: fs, align: 1, col: text });
    }
    let ns = c.series.len().max(1);
    for (si, (_, vals)) in c.series.iter().enumerate() {
        let col = SERIES[si % SERIES.len()];
        let y_of = |v: f64| plot_bottom - ph * (v.max(0.0) / max) as f32;
        match c.kind {
            CKind::Bar => {
                let bw = slot * 0.7 / ns as f32;
                for (i, v) in vals.iter().enumerate() {
                    let x = px + slot * i as f32 + slot * 0.15 + bw * si as f32;
                    let y = y_of(*v);
                    out.push(Prim::Rect { x, y, w: bw, h: plot_bottom - y, col });
                }
            }
            _ => {
                let pts: Vec<(f32, f32)> = vals.iter().enumerate().map(|(i, v)| (px + slot * (i as f32 + 0.5), y_of(*v))).collect();
                out.push(Prim::Line { pts: pts.clone(), col, width: 2.5 * k });
                for (x, y) in pts {
                    out.push(Prim::Rect { x: x - 3.0 * k, y: y - 3.0 * k, w: 6.0 * k, h: 6.0 * k, col });
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const GRID: &str = "Month\tSales\tCosts\nJan\t10\t4\nFeb\t25\t9\nMar\t18\t7\n";

    #[test]
    fn a_pasted_range_becomes_series_and_categories() {
        let c = from_rows(&rows(GRID), CKind::Bar).unwrap();
        assert_eq!(c.cats, ["Jan", "Feb", "Mar"]);
        assert_eq!(c.series, vec![("Sales".to_string(), vec![10.0, 25.0, 18.0]), ("Costs".to_string(), vec![4.0, 9.0, 7.0])]);
        // Numbers only: no header, 1..n for categories.
        let c = from_rows(&rows("3\t4\n5\t6"), CKind::Line).unwrap();
        assert_eq!((c.cats.len(), c.series.len(), c.series[0].0.as_str()), (2, 2, "Series1"));
        // Decimal commas, as Grid writes them in Polish.
        assert_eq!(from_rows(&rows("a\t1,5\nb\t2"), CKind::Pie).unwrap().series[0].1, [1.5, 2.0]);
        assert!(from_rows(&rows("only text"), CKind::Bar).is_none());
        assert_eq!(rows("a;b\n1;2"), vec![vec!["a", "b"], vec!["1", "2"]]);
    }

    #[test]
    fn the_chart_part_reads_back_what_was_written() {
        for kind in [CKind::Bar, CKind::Line, CKind::Pie] {
            let mut c = from_rows(&rows(GRID), kind).unwrap();
            c.title = Some("Q1 & more".into());
            let back = read(&write(&c)).unwrap();
            assert_eq!(back, c, "{kind:?}");
        }
    }

    #[test]
    fn layouts_draw_something_for_each_kind() {
        for kind in [CKind::Bar, CKind::Line, CKind::Pie] {
            let c = from_rows(&rows(GRID), kind).unwrap();
            let p = layout(&c, 600.0, 400.0, 1.0, 0);
            assert!(p.iter().any(|p| matches!(p, Prim::Rect { .. } | Prim::Slice { .. } | Prim::Line { .. })), "{kind:?}");
            assert!(p.iter().any(|p| matches!(p, Prim::Text { s, .. } if s == "Jan")), "{kind:?}");
        }
        // The tallest bar reaches the top gridline, 25 -> a scale to 25.
        let c = from_rows(&rows(GRID), CKind::Bar).unwrap();
        let p = layout(&c, 600.0, 400.0, 1.0, 0);
        assert!(p.iter().any(|p| matches!(p, Prim::Text { s, .. } if s == "25")));
    }
}
