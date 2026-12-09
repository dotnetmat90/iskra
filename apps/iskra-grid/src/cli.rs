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

/// `iskra-grid shot OUT.png [rows N] [row R] [size WxH]`: the demo sheet scrolled to row R.
pub fn shot(args: &[String]) -> Result<(), String> {
    let get = |k: &str| args.iter().position(|a| a == k).and_then(|i| args.get(i + 1));
    let rows: u32 = get("rows").and_then(|v| v.parse().ok()).unwrap_or(1_000_000);
    let row: u32 = get("row").and_then(|v| v.parse().ok()).unwrap_or(1);
    let (w, h) = get("size").and_then(|v| v.split_once('x')).and_then(|(a, b)| Some((a.parse().ok()?, b.parse().ok()?))).unwrap_or((1100u32, 640u32));
    let out = args.first().ok_or("usage: iskra-grid shot OUT.png [rows N] [row R] [size WxH]")?;
    let mut wb = Workbook::new();
    let t = std::time::Instant::now();
    demo(&mut wb, 0, rows, 10);
    eprintln!("{rows} rows built in {:?}", t.elapsed());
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
