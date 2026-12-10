//! Command line helpers: a demo sheet of any size, a screenshot of the grid without a window
//! (the same drawing as the live widget), and a scroll benchmark.

use crate::format::Locale;
use crate::model::{Cell, HAlign, Pos, Range, Sheet, Style, StyleTable, Value, Workbook};
use crate::render::{self, Raster, View};

/// A sheet of `rows` × `cols` numbers under a styled header row (bold on a pale fill, centred).
pub fn demo(wb: &mut Workbook, sheet: usize, rows: u32, cols: u32) {
    let head = wb.styles.intern(Style { bold: true, fill: Some(0xE9E2D6), halign: HAlign::Center, ..Style::default() });
    let money = wb.styles.intern(Style { numfmt: "#,##0.00".into(), ..Style::default() });
    let s = &mut wb.sheets[sheet];
    s.load((0..cols).map(|c| (Pos::new(0, c), Cell { value: Value::text(format!("Col {}", c + 1)), style: head })));
    s.load((1..rows).flat_map(|r| {
        (0..cols).map(move |c| {
            let (value, style) = if c == 0 { (Value::text(format!("Item {r}")), 0) } else { (Value::Num(r as f64 * 0.5 + c as f64), if c == 2 { money } else { 0 }) };
            (Pos::new(r, c), Cell { value, style })
        })
    }));
}

/// `iskra-grid shot OUT.png [rows N] [row R] [size WxH] [freeze RxC] [filter] [cf] [chart bar|hbar|stack|line|pie]`: the demo sheet scrolled to row R.
pub fn shot(args: &[String]) -> Result<(), String> {
    let get = |k: &str| args.iter().position(|a| a == k).and_then(|i| args.get(i + 1));
    let rows: u32 = get("rows").and_then(|v| v.parse().ok()).unwrap_or(1_000_000);
    let row: u32 = get("row").and_then(|v| v.parse().ok()).unwrap_or(1);
    let (w, h) = get("size").and_then(|v| v.split_once('x')).and_then(|(a, b)| Some((a.parse().ok()?, b.parse().ok()?))).unwrap_or((1100u32, 640u32));
    let out = args.first().ok_or("usage: iskra-grid shot OUT.png [rows N] [row R] [size WxH] [freeze RxC] [filter] [cf] [chart bar|hbar|stack|line|pie]")?;
    let mut wb = Workbook::new();
    let t = std::time::Instant::now();
    demo(&mut wb, 0, rows, 10);
    eprintln!("{rows} rows built in {:?}", t.elapsed());
    // `freeze RxC`: that many rows and columns frozen. `filter`: an AutoFilter that keeps the items with a 5 in them.
    if let Some((r, c)) = get("freeze").and_then(|v| v.split_once('x')).and_then(|(a, b)| Some((a.parse().ok()?, b.parse().ok()?))) {
        wb.sheets[0].freeze = (r, c);
    }
    if args.iter().any(|a| a == "filter") {
        let loc = Locale::EN;
        let last = wb.sheets[0].used().unwrap_or_default();
        crate::data::set_filter(&mut wb, 0, Some(Range::new(Pos::new(0, 0), last)), &loc);
        crate::data::set_rule(&mut wb, 0, 0, Some(crate::data::Rule::Contains("5".into())), &loc);
    }
    // `cf`: a data bar on column B, a 3-colour scale on C, a "greater than" rule on D and a
    // "text contains" rule on A.
    if args.iter().any(|a| a == "cf") {
        use crate::cf::{Block, Cmp, Dxf, Kind, Operand, Rule, TextOp, Vo};
        let last = (rows.min(2000) - 1).to_string();
        let r = |c: &str| Range::parse(&format!("{c}2:{c}{last}")).unwrap();
        let hi = Dxf { fill: Some(0xF4C7C3), color: Some(0x9C0006), bold: true, ..Dxf::default() };
        wb.sheets[0].cf = vec![
            Block { ranges: vec![r("B")], rules: vec![Rule { prio: 1, kind: Kind::Bar { color: 0x638EC6, min: Vo::Min, max: Vo::Max } }] },
            Block { ranges: vec![r("C")], rules: vec![Rule { prio: 2, kind: Kind::Scale { stops: vec![(Vo::Min, 0xF8696B), (Vo::Percent(50.0), 0xFFEB84), (Vo::Max, 0x63BE7B)] } }] },
            Block { ranges: vec![r("D")], rules: vec![Rule { prio: 3, kind: Kind::Cell { cmp: Cmp::Greater, a: Operand::Num(6.0), b: None, fmt: hi } }] },
            Block { ranges: vec![r("A")], rules: vec![Rule { prio: 4, kind: Kind::Text { op: TextOp::Contains, text: "7".into(), fmt: Dxf { color: Some(0x1F6FEB), bold: true, ..Dxf::default() } } }] },
        ];
    }
    // `chart bar|hbar|stack|line|pie`: a chart of A1:C8 beside the data.
    if let Some(k) = args.iter().position(|a| a == "chart").and_then(|i| args.get(i + 1)) {
        use crate::chart::Kind;
        let kind = match k.as_str() {
            "hbar" => Kind::Bar { horizontal: true, stacked: false },
            "stack" => Kind::Bar { horizontal: false, stacked: true },
            "line" => Kind::Line,
            "pie" => Kind::Pie,
            _ => Kind::Bar { horizontal: false, stacked: false },
        };
        let mut c = crate::chart::from_selection(&wb, 0, Range::parse("A1:C8").unwrap(), kind).ok_or("no data for a chart")?;
        c.title = Some("Sales by item".into());
        c.from = Pos::new(1, 4);
        c.to = Pos::new(16, 10);
        wb.sheets[0].charts.push(c);
    }
    let s = &wb.sheets[0];
    let scroll = (0.0, s.rows.pos(row.saturating_sub(1)));
    let sel = Range::new(Pos::new(row.saturating_sub(1), 1), Pos::new(row + 1, 3));
    let loc = Locale::from_env();
    let mut raster = Raster::default();
    let view = View { sheet: s, styles: &wb.styles, loc: &loc, scroll, size: (w as f32, h as f32), sel, active: sel.a, edit: None };
    let layers = render::frame(&view, &mut |s, z, b, i| raster.width(s, z, b, i));
    let pm = raster.draw(&layers, w, h).ok_or("size")?;
    pm.save_png(out).map_err(|e| e.to_string())?;
    eprintln!("wrote {out}");
    Ok(())
}

/// `iskra-grid bench-scroll [rows N] [frames N]`: PageDown through the sheet, building and
/// drawing every frame, and report the time per frame. (The live window adds only the GPU.)
pub fn bench_scroll(args: &[String]) -> Result<(), String> {
    let get = |k: &str| args.iter().position(|a| a == k).and_then(|i| args.get(i + 1)).and_then(|v| v.parse::<u32>().ok());
    let (rows, frames) = (get("rows").unwrap_or(1_000_000), get("frames").unwrap_or(200));
    let mut wb = Workbook::new();
    demo(&mut wb, 0, rows, 10);
    let s: &Sheet = &wb.sheets[0];
    let styles: &StyleTable = &wb.styles;
    let loc = Locale::EN;
    let mut raster = Raster::default();
    let (w, h) = (1280u32, 720u32);
    let page = ((h as f64 - render::HEADER_H as f64) / s.rows.default).floor() as u32;
    // The last `frames` pages of the sheet: the deep end, where f32 positions would have failed.
    let base = rows.saturating_sub(page * frames);
    let (mut frame_ms, mut paint_ms) = (vec![], vec![]);
    for i in 0..frames {
        let row = (base + i * page).min(rows - page);
        let scroll = (0.0, s.rows.pos(row));
        let t = std::time::Instant::now();
        let view = View { sheet: s, styles, loc: &loc, scroll, size: (w as f32, h as f32), sel: Range::one(Pos::new(row, 0)), active: Pos::new(row, 0), edit: None };
        let layers = render::frame(&view, &mut |s, z, b, i| raster.width(s, z, b, i));
        let built = t.elapsed();
        let _ = raster.draw(&layers, w, h);
        frame_ms.push(built.as_secs_f64() * 1000.0);
        paint_ms.push(t.elapsed().as_secs_f64() * 1000.0);
    }
    frame_ms.sort_by(f64::total_cmp);
    paint_ms.sort_by(f64::total_cmp);
    let p = |v: &[f64], q: f64| v[((v.len() - 1) as f64 * q) as usize];
    println!("{rows} rows, {frames} PageDown frames of {w}x{h}: layout median {:.3} ms, p99 {:.3} ms; layout+software raster median {:.2} ms, p99 {:.2} ms ({:.0} fps worst)", p(&frame_ms, 0.5), p(&frame_ms, 0.99), p(&paint_ms, 0.5), p(&paint_ms, 0.99), 1000.0 / p(&paint_ms, 1.0));
    Ok(())
}

/// `iskra-grid convert IN OUT`: any supported format to any other, by extension.
pub fn convert(args: &[String]) -> Result<(), String> {
    let (i, o) = (args.first().ok_or("usage: iskra-grid convert IN OUT")?, args.get(1).ok_or("usage: iskra-grid convert IN OUT")?);
    let wb = crate::io::open(std::path::Path::new(i))?;
    crate::io::save(&wb, std::path::Path::new(o))
}

/// What a workbook holds that Grid does not model, counted in the zip: charts, images, pivot
/// tables, comments and the like (parts), and sheet-level features (elements in sheet XML).
fn features(bytes: &[u8]) -> std::collections::BTreeMap<String, usize> {
    use std::io::Read;
    let mut out = std::collections::BTreeMap::new();
    let Ok(mut z) = zip::ZipArchive::new(std::io::Cursor::new(bytes)) else { return out };
    const PARTS: [&str; 9] = ["xl/charts/chart", "xl/drawings/drawing", "xl/media/", "xl/pivotTables/", "xl/comments", "xl/tables/", "xl/embeddings/", "xl/vbaProject", "xl/externalLinks/"];
    const TAGS: [&str; 8] = ["<conditionalFormatting", "<dataValidation ", "<hyperlink ", "<autoFilter", "<pageSetup", "<sheetProtection", "<pane ", "<legacyDrawing"];
    for i in 0..z.len() {
        let Ok(mut f) = z.by_index(i) else { continue };
        let name = f.name().map(|n| n.to_string()).unwrap_or_default();
        for p in PARTS {
            if name.starts_with(p) && !name.ends_with(".rels") {
                *out.entry(p.trim_end_matches('/').to_string()).or_default() += 1;
            }
        }
        if name.starts_with("xl/worksheets/sheet") && name.ends_with(".xml") {
            let mut s = String::new();
            let _ = f.read_to_string(&mut s);
            for t in TAGS {
                let n = s.matches(t).count();
                if n > 0 {
                    *out.entry(t.trim_start_matches('<').trim().to_string()).or_default() += n;
                }
            }
        }
    }
    out
}

fn style_diff(a: &Style, b: &Style) -> String {
    let mut d = vec![];
    macro_rules! f {
        ($($n:ident),*) => { $( if a.$n != b.$n { d.push(format!("{} {:?}->{:?}", stringify!($n), a.$n, b.$n)); } )* };
    }
    f!(bold, italic, underline, strike, color, fill, halign, wrap, numfmt, font, size, borders);
    d.join(", ")
}

/// Differences between a workbook and the same one after a trip through a file.
fn differences(a: &Workbook, b: &Workbook) -> Vec<String> {
    let mut d = vec![];
    if a.sheets.iter().map(|s| &s.name).ne(b.sheets.iter().map(|s| &s.name)) {
        d.push("sheet names or order".into());
    }
    for (x, y) in a.sheets.iter().zip(&b.sheets) {
        if x.len() != y.len() {
            d.push(format!("{}: {} cells became {}", x.name, x.len(), y.len()));
        }
        if x.freeze != y.freeze {
            d.push(format!("{}: freeze {:?} -> {:?}", x.name, x.freeze, y.freeze));
        }
        let key = |s: &crate::model::Sheet| s.charts.iter().map(|c| (c.kind.clone(), c.title.clone(), c.series.clone(), c.from, c.to)).collect::<Vec<_>>();
        if key(x) != key(y) {
            d.push(format!("{}: charts", x.name));
        }
        if x.cf != y.cf {
            d.push(format!("{}: conditional formats", x.name));
        }
        if x.filter.as_ref().map(|f| (f.range, &f.rules)) != y.filter.as_ref().map(|f| (f.range, &f.rules)) {
            d.push(format!("{}: autofilter", x.name));
        }
        let mut bad = 0;
        for (p, c) in x.iter() {
            let same_value = match (&c.value, y.value(p)) {
                (Value::Num(m), Value::Num(n)) => (m - n).abs() <= 1e-12 * m.abs().max(1.0),
                (m, n) => m == n,
            };
            let same_formula = x.formula(p).map(|f| &f.src) == y.formula(p).map(|f| &f.src);
            let same_style = a.styles.get(c.style) == b.styles.get(y.get(p).map_or(0, |c| c.style));
            if !(same_value && same_formula && same_style) {
                bad += 1;
                if bad <= 2 {
                    d.push(format!("{}!{}: {}", x.name, p.a1(), if !same_value { format!("value {:?} -> {:?}", c.value, y.value(p)) } else if !same_formula { "formula".into() } else { format!("style {}", style_diff(a.styles.get(c.style), b.styles.get(y.get(p).map_or(0, |c| c.style)))) }));
                }
            }
        }
        if bad > 2 {
            d.push(format!("{}: {bad} cells differ", x.name));
        }
        let (cx, cy): (Vec<_>, Vec<_>) = (x.cols.overrides().collect(), y.cols.overrides().collect());
        if cx.len() != cy.len() || cx.iter().zip(&cy).any(|(p, q)| p.0 != q.0 || (p.1 - q.1).abs() > 1.0) {
            let first = cx.iter().zip(&cy).find(|(p, q)| p.0 != q.0 || (p.1 - q.1).abs() > 1.0);
            d.push(format!("{}: column widths {} -> {}, first difference {:?}", x.name, cx.len(), cy.len(), first));
        }
        let (rx, ry): (Vec<_>, Vec<_>) = (x.rows.overrides().collect(), y.rows.overrides().collect());
        if rx.len() != ry.len() || rx.iter().zip(&ry).any(|(p, q)| p.0 != q.0 || (p.1 - q.1).abs() > 1.0) {
            d.push(format!("{}: row heights", x.name));
        }
        if x.merges != y.merges {
            d.push(format!("{}: merged cells", x.name));
        }
    }
    if a.names != b.names {
        d.push("defined names".into());
    }
    d
}

/// `iskra-grid roundtrip FILE.xlsx...`: read, save, read again; reports what changed and which
/// parts of the file were dropped. The T5.4 gate counts the files with any loss.
pub fn roundtrip(files: &[String]) -> Result<(), String> {
    let mut lossy = 0;
    for f in files {
        let name = std::path::Path::new(f).file_name().map_or(f.clone(), |n| n.to_string_lossy().to_string());
        let r = (|| -> Result<(usize, Vec<String>), String> {
            let bytes = std::fs::read(f).map_err(|e| e.to_string())?;
            let fa = features(&bytes);
            let mut d: Vec<String> = vec![];
            let a = crate::io::xlsx::read(&bytes)?;
            let out = crate::io::xlsx::write_all_sheets(&a)?;
            let b = crate::io::xlsx::read(&out)?;
            d.extend(differences(&a, &b));
            let fb = features(&out);
            // Nothing changed, so no style may have been added or rewritten.
            let styles = |b: &[u8]| {
                let mut z = zip::ZipArchive::new(std::io::Cursor::new(b)).ok()?;
                let mut v = vec![];
                std::io::Read::read_to_end(&mut z.by_name("xl/styles.xml").ok()?, &mut v).ok()?;
                Some(v)
            };
            if styles(&bytes) != styles(&out) {
                d.push("styles.xml changed without a style edit".into());
            }
            for (k, n) in &fa {
                let m = fb.get(k).copied().unwrap_or(0);
                if m < *n {
                    d.push(format!("lost {k}: {n} -> {m}"));
                }
            }
            Ok((a.sheets.iter().map(|s| s.len()).sum(), d))
        })();
        match r {
            Ok((cells, d)) if d.is_empty() => println!("OK    {name}\t{cells} cells"),
            Ok((cells, d)) => {
                lossy += 1;
                println!("LOSS  {name}\t{cells} cells\t{}", d.join("; "));
            }
            Err(e) => {
                lossy += 1;
                println!("FAIL  {name}\t{e}");
            }
        }
    }
    println!("{lossy} of {} files lose or fail", files.len());
    Ok(())
}

/// `iskra-grid pdf IN OUT.pdf`: every sheet of a workbook as a PDF (A4, fit to width).
pub fn pdf(args: &[String]) -> Result<(), String> {
    let (Some(i), Some(o)) = (args.first(), args.get(1)) else { return Err("usage: iskra-grid pdf IN OUT.pdf".into()) };
    let wb = crate::io::open(std::path::Path::new(i))?;
    let mut fs = cosmic_text::FontSystem::new();
    let bytes = crate::print::pdf(&wb, &Locale::from_env(), &mut fs)?;
    iskra_office_core::files::write_atomic(std::path::Path::new(o), &bytes)?;
    eprintln!("wrote {o}");
    Ok(())
}

/// `iskra-grid template ID OUT`: a new workbook from a template, as a file (or a PDF of it).
pub fn template(args: &[String]) -> Result<(), String> {
    let (Some(id), Some(o)) = (args.first(), args.get(1)) else { return Err("usage: iskra-grid template budget|invoice|timesheet|gradebook OUT".into()) };
    let wb = crate::templates::build(id).ok_or("no such template")?;
    if o.ends_with(".pdf") {
        let mut fs = cosmic_text::FontSystem::new();
        let bytes = crate::print::pdf(&wb, &Locale::from_env(), &mut fs)?;
        iskra_office_core::files::write_atomic(std::path::Path::new(o), &bytes)?;
    } else {
        crate::io::save(&wb, std::path::Path::new(o))?;
    }
    eprintln!("wrote {o}");
    Ok(())
}

/// `iskra-grid open-bench FILE [runs N]`: how long opening a file takes (read, parse, recalculate
/// every formula), with the CPU it ran on.
pub fn open_bench(args: &[String]) -> Result<(), String> {
    let f = args.first().ok_or("usage: iskra-grid open-bench FILE [runs N]")?;
    let runs: usize = args.iter().position(|a| a == "runs").and_then(|i| args.get(i + 1)).and_then(|v| v.parse().ok()).unwrap_or(3);
    let cpu = std::fs::read_to_string("/proc/cpuinfo").unwrap_or_default();
    let model = cpu.lines().find(|l| l.starts_with("model name") || l.starts_with("Model") || l.starts_with("Hardware")).and_then(|l| l.split_once(':')).map_or("unknown".to_string(), |(_, v)| v.trim().to_string());
    let cores = cpu.lines().filter(|l| l.starts_with("processor")).count();
    let size = std::fs::metadata(f).map(|m| m.len()).unwrap_or(0);
    let mut times = vec![];
    for _ in 0..runs {
        let t = std::time::Instant::now();
        let wb = crate::io::open(std::path::Path::new(f))?;
        times.push(t.elapsed());
        eprintln!("{} cells, {} sheet(s)", wb.sheets.iter().map(|s| s.len()).sum::<usize>(), wb.sheets.len());
    }
    eprintln!("{f}: {} KB; open in {:?} (best of {runs}); cpu: {model} ({cores} threads)", size / 1024, times.iter().min().unwrap());
    Ok(())
}
