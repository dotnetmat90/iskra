//! A slide to pixels with tiny-skia and cosmic-text. The screen, the thumbnails, the presenter
//! view and the PDF all go through `Renderer::slide`, so what you see is what exports.

use crate::fonts::FontMap;
use crate::layout::*;
use crate::model::*;
use crate::xml::{El, Node};
use cosmic_text::{Align, Attrs, Buffer, Color as CColor, Family, FontSystem, Metrics, Shaping, Style, SwashCache, Weight};
use std::collections::HashMap;
use std::sync::Arc;
use tiny_skia::{FillRule, GradientStop, LinearGradient, Paint, Path, PathBuilder, Pixmap, PixmapPaint, Point, Rect, SpreadMode, Stroke, StrokeDash, Transform};

pub struct Renderer {
    pub fs: FontSystem,
    swash: SwashCache,
    fonts: FontMap,
    images: HashMap<String, Option<Arc<Pixmap>>>,
}

#[derive(Default, Clone)]
pub struct Opts {
    /// Editing: empty placeholders show their prompt and an outline.
    pub edit: bool,
    /// Top-level shape indices to outline with handles.
    pub selected: Vec<usize>,
    /// The text of this shape (top-level index) is being edited elsewhere: do not draw it.
    pub hide_text: Option<usize>,
    /// Shapes (top level, by id) not drawn yet: the ones a click animation has not shown.
    pub hidden: Vec<u32>,
}

/// Group children are in the group's own space: x' = off + (x - chOff) * ext / chExt.
#[derive(Clone, Copy)]
struct Map {
    ox: f64,
    oy: f64,
    cx: f64,
    cy: f64,
    sx: f64,
    sy: f64,
}

impl Map {
    const ID: Map = Map { ox: 0.0, oy: 0.0, cx: 0.0, cy: 0.0, sx: 1.0, sy: 1.0 };
    fn apply(&self, x: Xfrm) -> Xfrm {
        Xfrm { x: (self.ox + (x.x as f64 - self.cx) * self.sx).round() as Emu, y: (self.oy + (x.y as f64 - self.cy) * self.sy).round() as Emu, cx: (x.cx as f64 * self.sx).round() as Emu, cy: (x.cy as f64 * self.sy).round() as Emu, ..x }
    }
}

fn c(rgb: u32, a: u8) -> tiny_skia::Color {
    tiny_skia::Color::from_rgba8((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8, a)
}

fn paint(rgb: u32, a: u8) -> Paint<'static> {
    let mut p = Paint::default();
    p.set_color(c(rgb, a));
    p.anti_alias = true;
    p
}

enum Fill {
    None,
    Solid(u32, u8),
    Grad(Vec<(f32, u32, u8)>, f32),
}

pub fn decode(bytes: &[u8]) -> Option<Pixmap> {
    let img = image::load_from_memory(bytes).ok()?.to_rgba8();
    let (w, h) = img.dimensions();
    let mut data = img.into_raw();
    for px in data.chunks_exact_mut(4) {
        let a = px[3] as u16;
        for ch in &mut px[..3] {
            *ch = ((*ch as u16 * a + 127) / 255) as u8;
        }
    }
    Pixmap::from_vec(data, tiny_skia::IntSize::from_wh(w, h)?)
}

impl Default for Renderer {
    fn default() -> Self {
        Self::new()
    }
}

impl Renderer {
    pub fn new() -> Renderer {
        Renderer { fs: FontSystem::new(), swash: SwashCache::new(), fonts: FontMap::default(), images: HashMap::new() }
    }

    pub fn forget_images(&mut self) {
        self.images.clear();
    }

    fn image(&mut self, deck: &Deck, part: &str) -> Option<Arc<Pixmap>> {
        if let Some(i) = self.images.get(part) {
            return i.clone();
        }
        let img = deck.parts.iter().find(|(k, _)| k == part).and_then(|(_, b)| decode(b)).map(Arc::new);
        self.images.insert(part.to_string(), img.clone());
        img
    }

    /// Slide `si` at `w` pixels wide.
    pub fn slide(&mut self, deck: &Deck, si: usize, w: u32, o: &Opts) -> Pixmap {
        let k = w.max(1) as f32 / deck.size.0 as f32;
        let h = (deck.size.1 as f32 * k).round().max(1.0) as u32;
        let mut pm = Pixmap::new(w.max(1), h).unwrap();
        let Some(page) = deck.slides.get(si) else { return pm };
        let ctx = Ctx { deck, slide: page };
        pm.fill(c(0xFFFFFF, 255));
        self.background(&mut pm, &ctx, k);
        if !page.readonly {
            let hide = |p: &Page| p.root.attr("showMasterSp") == Some("0");
            let layout = ctx.layout();
            if !hide(page) {
                if let Some(l) = layout {
                    if !hide(l) {
                        if let Some(m) = ctx.master() {
                            self.shapes(&mut pm, &ctx, &m.shapes, k, Map::ID, si, o, false, true);
                        }
                    }
                    self.shapes(&mut pm, &ctx, &l.shapes, k, Map::ID, si, o, false, true);
                }
            }
            self.shapes(&mut pm, &ctx, &page.shapes, k, Map::ID, si, o, true, false);
        }
        if o.edit {
            for &i in &o.selected {
                if let Some(sh) = page.shapes.get(i) {
                    if let Some(x) = ctx.xfrm(sh) {
                        selection(&mut pm, x, k);
                    }
                }
            }
        }
        pm
    }

    fn background(&mut self, pm: &mut Pixmap, ctx: &Ctx, k: f32) {
        let pages = [Some(ctx.slide), ctx.layout(), ctx.master()];
        for p in pages.into_iter().flatten() {
            let Some(bg) = p.root.child("cSld").and_then(|c| c.child("bg")) else { continue };
            let f = if let Some(pr) = bg.child("bgPr") {
                fill_el(ctx, pr)
            } else if let Some(r) = bg.child("bgRef") {
                ctx.color_in(r).map(|(c, a)| Fill::Solid(c, a))
            } else {
                None
            };
            if let Some(f) = f {
                let r = Rect::from_xywh(0.0, 0.0, pm.width() as f32, pm.height() as f32).unwrap();
                fill_rect(pm, r, &f, Transform::identity());
                return;
            }
        }
        // No background anywhere: the theme's background colour.
        if let Some(bg) = ctx.scheme("bg1") {
            pm.fill(c(bg, 255));
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn shapes(&mut self, pm: &mut Pixmap, ctx: &Ctx, shapes: &[Shape], k: f32, map: Map, si: usize, o: &Opts, top: bool, skip_ph: bool) {
        for (i, sh) in shapes.iter().enumerate() {
            if skip_ph && sh.ph.is_some() {
                continue;
            }
            if sh.raw.child_attr_hidden() {
                continue;
            }
            if top && o.hidden.contains(&sh.id) {
                continue;
            }
            let hide_text = top && o.hide_text == Some(i);
            self.shape(pm, ctx, sh, k, map, si, o, hide_text);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn shape(&mut self, pm: &mut Pixmap, ctx: &Ctx, sh: &Shape, k: f32, map: Map, si: usize, o: &Opts, hide_text: bool) {
        let Some(x0) = ctx.xfrm(sh) else { return };
        let x = map.apply(x0);
        let (w, h) = (x.cx as f32 * k, x.cy as f32 * k);
        if w <= 0.0 && h <= 0.0 && !matches!(sh.kind, Kind::Prst(_)) {
            return;
        }
        let t = transform(x, k);
        match &sh.kind {
            Kind::Group { kids } => {
                let (co, ce) = sh.raw.child("grpSpPr").and_then(|g| g.child("xfrm")).map(|f| (f.child("chOff"), f.child("chExt"))).unwrap_or((None, None));
                let num = |e: Option<&El>, a: &str| e.and_then(|e| e.attr(a)).and_then(|v| v.parse::<f64>().ok());
                let (cx, cy) = (num(co, "x").unwrap_or(x.x as f64), num(co, "y").unwrap_or(x.y as f64));
                let (cw, ch) = (num(ce, "cx").filter(|v| *v > 0.0).unwrap_or(x.cx as f64), num(ce, "cy").filter(|v| *v > 0.0).unwrap_or(x.cy as f64));
                let m = Map { ox: x.x as f64, oy: x.y as f64, cx, cy, sx: x.cx as f64 / cw, sy: x.cy as f64 / ch };
                self.shapes(pm, ctx, kids, k, m, si, o, false, false);
            }
            Kind::Pic { media } => {
                let img = media.as_deref().and_then(|m| self.image(ctx.deck, m));
                match img {
                    Some(img) => draw_picture(pm, &img, sh, w, h, t),
                    None => {
                        if let Some(r) = Rect::from_xywh(0.0, 0.0, w.max(1.0), h.max(1.0)) {
                            pm.fill_rect(r, &paint(0x808080, 120), t, None);
                        }
                    }
                }
            }
            Kind::Table(tb) => self.table(pm, ctx, sh, tb, x, k, si, o),
            Kind::Chart(Some(ch)) => self.chart(pm, ctx, ch, w, h, t, k, si),
            Kind::Chart(None) | Kind::Unknown => {
                // Charts of other kinds are kept as they are; the box marks where they sit.
                if let Some(r) = Rect::from_xywh(0.0, 0.0, w.max(1.0), h.max(1.0)) {
                    let mut p = paint(0x808080, 90);
                    p.anti_alias = false;
                    pm.fill_rect(r, &p, t, None);
                }
            }
            Kind::Text | Kind::Prst(_) | Kind::Cust => {
                let path = geometry(&sh.kind, sh, w, h);
                if let Some(path) = &path {
                    match fill_of(ctx, sh) {
                        Fill::None => {}
                        f => fill_path(pm, path, &f, t, w, h),
                    }
                    if let Some((lc, la, lw, dash)) = line_of(ctx, sh) {
                        let mut s = Stroke { width: (lw * k).max(0.75), ..Default::default() };
                        if let Some(d) = dash {
                            s.dash = StrokeDash::new(d.iter().map(|v| (v * s.width).max(1.0)).collect(), 0.0);
                        }
                        pm.stroke_path(path, &paint(lc, la), &s, t, None);
                    }
                }
                if let Some(tb) = &sh.text {
                    let empty = tb.paras.iter().all(|p| p.runs.is_empty());
                    if !hide_text {
                        if empty && o.edit && sh.ph.is_some() {
                            if let Some(r) = Rect::from_xywh(0.5, 0.5, (w - 1.0).max(1.0), (h - 1.0).max(1.0)) {
                                let mut s = Stroke { width: 1.0, ..Default::default() };
                                s.dash = StrokeDash::new(vec![6.0, 4.0], 0.0);
                                let p = PathBuilder::from_rect(r);
                                pm.stroke_path(&p, &paint(0x8A8F99, 200), &s, t, None);
                            }
                            self.prompt(pm, ctx, sh, w, h, t, k);
                        } else if !empty {
                            self.text(pm, ctx, sh, tb, w, h, t, k, si);
                        }
                    }
                }
            }
        }
    }

    fn prompt(&mut self, pm: &mut Pixmap, ctx: &Ctx, sh: &Shape, w: f32, h: f32, t: Transform, k: f32) {
        let ph = sh.ph.as_ref().unwrap();
        let msg = match ph.typ.as_str() {
            "title" | "ctrTitle" => crate::i18n::tr("Click to add a title"),
            "subTitle" => crate::i18n::tr("Click to add a subtitle"),
            "dt" | "ftr" | "sldNum" => return,
            _ => crate::i18n::tr("Click to add text"),
        };
        let mut tb = TextBody::empty();
        tb.set_plain(msg);
        let mut fake = sh.clone();
        fake.text = Some(tb.clone());
        // Drawn in the placeholder's own style, in grey, one level 0 paragraph, no bullet.
        self.text_with(pm, ctx, &fake, &tb, w, h, t, k, 0, Some(0x8A8F99), true);
    }

    #[allow(clippy::too_many_arguments)]
    fn text(&mut self, pm: &mut Pixmap, ctx: &Ctx, sh: &Shape, tb: &TextBody, w: f32, h: f32, t: Transform, k: f32, si: usize) {
        self.text_with(pm, ctx, sh, tb, w, h, t, k, si, None, false);
    }

    #[allow(clippy::too_many_arguments)]
    fn text_with(&mut self, pm: &mut Pixmap, ctx: &Ctx, sh: &Shape, tb: &TextBody, w: f32, h: f32, t: Transform, k: f32, si: usize, force: Option<u32>, no_bullet: bool) {
        // Position and anchor come from the shape's body properties, then the placeholder chain.
        let chain = ctx.chain(sh);
        let bp = |name: &str| std::iter::once(&tb.body).chain(chain.iter().skip(1).filter_map(|s| s.text.as_ref().map(|t| &t.body))).find_map(|b| b.attr(name));
        let inset = |n: &str, d: f32| bp(n).and_then(|v| v.parse::<f32>().ok()).unwrap_or(d) * k;
        let (li, ti, ri, bi) = (inset("lIns", 91440.0), inset("tIns", 45720.0), inset("rIns", 91440.0), inset("bIns", 45720.0));
        let wrap = bp("wrap") != Some("none");
        let anchor = bp("anchor").unwrap_or("t");
        let scale = std::iter::once(&tb.body).chain(chain.iter().skip(1).filter_map(|s| s.text.as_ref().map(|t| &t.body))).find_map(|b| b.child("normAutofit")).and_then(|n| n.attr("fontScale")).and_then(|v| v.parse::<f32>().ok()).map(|v| v / 100_000.0).unwrap_or(1.0);
        let iw = (w - li - ri).max(1.0);
        let ih = (h - ti - bi).max(1.0);
        let pt = 12700.0 * k;

        struct LP {
            buf: Buffer,
            x: f32,
            y: f32,
            bullet: Option<(Buffer, f32)>,
        }
        let mut lps: Vec<LP> = Vec::new();
        let mut y = 0.0f32;
        let mut num: Vec<u32> = vec![0; 10];
        for (pi, p) in tb.paras.iter().enumerate() {
            let pp = ctx.para(sh, p);
            // Runs.
            let mut runs: Vec<(String, RunProps)> = Vec::new();
            for r in &p.runs {
                let mut rp = ctx.run(sh, p, r.rpr.as_ref());
                if let Some(f) = force {
                    rp.color = (f, 255);
                }
                rp.size *= scale;
                let text = match r.kind {
                    RunKind::Break => "\n".to_string(),
                    RunKind::Field if r.raw.as_ref().and_then(|e| e.attr("type")).is_some_and(|t| t.starts_with("slidenum")) => (si + 1).to_string(),
                    _ => r.text.clone(),
                };
                runs.push((text, rp));
            }
            let mut base = ctx.run(sh, p, p.end.as_ref().or(p.runs.first().and_then(|r| r.rpr.as_ref())));
            base.size *= scale;
            if let Some(f) = force {
                base.color = (f, 255);
            }
            let max_pt = runs.iter().map(|(_, r)| r.size).fold(0.0f32, f32::max).max(if runs.is_empty() { base.size } else { 0.0 });
            let line_h = match pp.ln_spc {
                Spacing::Pct(f) => max_pt * pt * 1.2 * f,
                Spacing::Pts(v) => v * pt,
            };
            let before = match pp.spc_bef {
                Spacing::Pts(v) => v * pt,
                Spacing::Pct(f) => f * max_pt * pt * 1.2,
            };
            let after = match pp.spc_aft {
                Spacing::Pts(v) => v * pt,
                Spacing::Pct(f) => f * max_pt * pt * 1.2,
            };
            let mar = pp.mar_l.max(0) as f32 * k;
            let width = if wrap { Some((iw - mar).max(1.0)) } else { None };
            let m = Metrics::new((max_pt * pt).max(1.0), line_h.max(1.0));
            let mut buf = Buffer::new_empty(m);
            buf.set_metrics_and_size(m, width, None);
            let fams: Vec<String> = runs.iter().map(|(_, r)| self.fonts.resolve(&self.fs, &r.font)).collect();
            let base_fam = self.fonts.resolve(&self.fs, &base.font);
            let align = match pp.algn.as_str() {
                "ctr" => Some(Align::Center),
                "r" => Some(Align::Right),
                "just" | "dist" => Some(Align::Justified),
                _ => Some(Align::Left),
            };
            let default = span_attrs(&base, &base_fam, pt, line_h);
            if runs.is_empty() {
                buf.set_rich_text([(" ", default.clone())], &default, Shaping::Advanced, align);
            } else {
                buf.set_rich_text(runs.iter().zip(&fams).map(|((t, r), f)| (t.as_str(), span_attrs(r, f, pt, line_h))), &default, Shaping::Advanced, align);
            }
            buf.shape_until_scroll(&mut self.fs, false);
            let hgt = buf.layout_runs().map(|r| r.line_top + r.line_height).fold(0.0f32, f32::max).max(line_h);
            if pi > 0 {
                y += before;
            }
            // Bullet in the hanging indent.
            let mut bullet = None;
            if let (Some(b), false) = (&pp.bullet, no_bullet) {
                if !p.runs.is_empty() {
                    let label = match b {
                        Bullet::Char(ch) => {
                            num[pp.lvl] = 0;
                            ch.clone()
                        }
                        Bullet::Auto(_) => {
                            num[pp.lvl] += 1;
                            format!("{}.", num[pp.lvl])
                        }
                    };
                    let bm = Metrics::new((max_pt * pt).max(1.0), line_h.max(1.0));
                    let mut bb = Buffer::new_empty(bm);
                    bb.set_metrics_and_size(bm, None, None);
                    let a = span_attrs(&runs[0].1, &fams[0], pt, line_h);
                    bb.set_rich_text([(label.as_str(), a.clone())], &a, Shaping::Advanced, Some(Align::Left));
                    bb.shape_until_scroll(&mut self.fs, false);
                    bullet = Some((bb, ((pp.mar_l + pp.indent).max(0)) as f32 * k));
                }
            } else {
                num[pp.lvl] = 0;
            }
            lps.push(LP { buf, x: mar, y, bullet });
            y += hgt + after;
        }
        let top = match anchor {
            "ctr" => ((ih - y) / 2.0).max(0.0).min(ih),
            "b" => (ih - y).max(0.0),
            _ => 0.0,
        };
        let rotated = !(t.sx == 1.0 && t.sy == 1.0 && t.kx == 0.0 && t.ky == 0.0);
        let (ox, oy) = (li, ti + top);
        let mut tmp = Pixmap::new(1, 1).unwrap();
        let (target, off): (&mut Pixmap, (f32, f32)) = if rotated {
            tmp = Pixmap::new(w.ceil().max(1.0) as u32, h.ceil().max(1.0) as u32).unwrap();
            (&mut tmp, (0.0, 0.0))
        } else {
            let (tx, ty) = (t.tx, t.ty);
            (pm, (tx, ty))
        };
        let swash = &mut self.swash;
        let fs = &mut self.fs;
        for lp in &mut lps {
            let bx = off.0 + ox + lp.x;
            let by = off.1 + oy + lp.y;
            lp.buf.draw(fs, swash, CColor::rgb(0, 0, 0), |gx, gy, gw, gh, col| blend(target, bx as i32 + gx, by as i32 + gy, gw, gh, col));
            if let Some((bb, bxo)) = &mut lp.bullet {
                let bxx = off.0 + ox + *bxo;
                bb.draw(fs, swash, CColor::rgb(0, 0, 0), |gx, gy, gw, gh, col| blend(target, bxx as i32 + gx, by as i32 + gy, gw, gh, col));
            }
        }
        if rotated {
            pm.draw_pixmap(0, 0, tmp.as_ref(), &PixmapPaint::default(), t, None);
        }
    }

    /// A chart: its shapes by `chart::layout`, its labels as small text runs.
    #[allow(clippy::too_many_arguments)]
    fn chart(&mut self, pm: &mut Pixmap, ctx: &Ctx, ch: &crate::chart::Chart, w: f32, h: f32, t: Transform, k: f32, si: usize) {
        use crate::chart::Prim;
        let ink = ctx.scheme("tx1").unwrap_or(0x808080);
        // The layout is drawn for a box 640 wide and scaled up to the real one.
        let kl = (w / 640.0).max(0.3);
        for p in crate::chart::layout(ch, w, h, kl, ink) {
            match p {
                Prim::Rect { x, y, w, h, col } => {
                    if let Some(r) = Rect::from_xywh(x, y, w.max(0.5), h.max(0.5)) {
                        pm.fill_rect(r, &paint(col, 255), t, None);
                    }
                }
                Prim::Line { pts, col, width } => {
                    let mut pb = PathBuilder::new();
                    for (i, (x, y)) in pts.iter().enumerate() {
                        if i == 0 { pb.move_to(*x, *y) } else { pb.line_to(*x, *y) }
                    }
                    if let Some(path) = pb.finish() {
                        pm.stroke_path(&path, &paint(col, 255), &Stroke { width, ..Default::default() }, t, None);
                    }
                }
                Prim::Slice { cx, cy, r, a0, a1, col } => {
                    let mut pb = PathBuilder::new();
                    pb.move_to(cx, cy);
                    let steps = (((a1 - a0) / 0.05).ceil() as i32).max(2);
                    for i in 0..=steps {
                        let a = a0 + (a1 - a0) * i as f32 / steps as f32;
                        pb.line_to(cx + r * a.sin(), cy - r * a.cos());
                    }
                    pb.close();
                    if let Some(path) = pb.finish() {
                        pm.fill_path(&path, &paint(col, 255), FillRule::Winding, t, None);
                    }
                }
                Prim::Text { x, y, s, size, align, col } => {
                    // A one-run text box 12 lines wide; `size` is in layout pixels, set as points.
                    let sz = (size / (12700.0 * k) * 100.0).round() as i64;
                    let rpr = El { name: "a:rPr".into(), attrs: vec![("sz".into(), sz.to_string())], kids: vec![Node::El(El { name: "a:solidFill".into(), attrs: vec![], kids: vec![Node::El(El { name: "a:srgbClr".into(), attrs: vec![("val".into(), format!("{col:06X}"))], kids: vec![] })] })] };
                    let body = TextBody { body: El { name: "a:bodyPr".into(), attrs: vec![("lIns".into(), "0".into()), ("rIns".into(), "0".into()), ("tIns".into(), "0".into()), ("bIns".into(), "0".into()), ("anchor".into(), "ctr".into())], kids: vec![] }, lst: None, paras: vec![Para { ppr: Some(El { name: "a:pPr".into(), attrs: vec![("algn".into(), ["l", "ctr", "r"][align as usize % 3].into())], kids: vec![] }), runs: vec![Run { kind: RunKind::Text, rpr: Some(rpr), text: s, raw: None }], end: None }] };
                    let bw = 200.0 * kl;
                    let x0 = match align { 0 => x, 1 => x - bw / 2.0, _ => x - bw };
                    let fake = Shape { id: 0, name: String::new(), xfrm: None, kind: Kind::Text, ph: None, text: None, raw: El::default() };
                    self.text(pm, ctx, &fake, &body, bw, size * 1.6, t.pre_translate(x0, y - size * 0.8), k, si);
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn table(&mut self, pm: &mut Pixmap, ctx: &Ctx, sh: &Shape, tb: &Table, x: Xfrm, k: f32, si: usize, o: &Opts) {
        let _ = o;
        let tbl = sh.raw.find("tbl");
        let trs: Vec<&El> = tbl.map(|t| t.children("tr").collect()).unwrap_or_default();
        let mut yy = x.y as f32 * k;
        for (ri, row) in tb.rows.iter().enumerate() {
            let rh = tb.row_h.get(ri).copied().unwrap_or(0) as f32 * k;
            let mut xx = x.x as f32 * k;
            let tcs: Vec<&El> = trs.get(ri).map(|r| r.children("tc").collect()).unwrap_or_default();
            for (ci, cell) in row.iter().enumerate() {
                let cw = tb.cols.get(ci).copied().unwrap_or(0) as f32 * k;
                if let Some(r) = Rect::from_xywh(xx, yy, cw, rh) {
                    if let Some(f) = tcs.get(ci).and_then(|tc| tc.child("tcPr")).and_then(|pr| fill_el(ctx, pr)) {
                        fill_rect(pm, r, &f, Transform::identity());
                    }
                    let grid = c(ctx.scheme("tx1").unwrap_or(0x808080), 80);
                    let mut p = Paint::default();
                    p.set_color(grid);
                    pm.stroke_path(&PathBuilder::from_rect(r), &p, &Stroke { width: 1.0, ..Default::default() }, Transform::identity(), None);
                    if let Some(tb) = cell {
                        if tb.paras.iter().any(|p| !p.runs.is_empty()) {
                            let mut fake = sh.clone();
                            fake.ph = None;
                            self.text(pm, ctx, &fake, tb, cw, rh, Transform::from_translate(xx, yy), k, si);
                        }
                    }
                }
                xx += cw;
            }
            yy += rh;
        }
    }
}

impl El {
    /// `<p:cNvPr hidden="1">`.
    pub fn child_attr_hidden(&self) -> bool {
        self.els().find(|c| c.tag().starts_with("nv")).and_then(|n| n.child("cNvPr")).is_some_and(|c| matches!(c.attr("hidden"), Some("1" | "true")))
    }
}

fn span_attrs<'a>(r: &RunProps, fam: &'a str, pt: f32, line_h: f32) -> Attrs<'a> {
    let mut a = Attrs::new().family(Family::Name(fam)).metrics(Metrics::new((r.size * pt).max(1.0), line_h.max(1.0))).color(CColor::rgba((r.color.0 >> 16) as u8, (r.color.0 >> 8) as u8, r.color.0 as u8, r.color.1));
    if r.bold {
        a = a.weight(Weight::BOLD);
    }
    if r.italic {
        a = a.style(Style::Italic);
    }
    a
}

fn blend(pm: &mut Pixmap, x: i32, y: i32, w: u32, h: u32, col: CColor) {
    let (pw, ph) = (pm.width() as i32, pm.height() as i32);
    let a = col.a() as u32;
    if a == 0 {
        return;
    }
    let data = pm.data_mut();
    for yy in y.max(0)..(y + h as i32).min(ph) {
        for xx in x.max(0)..(x + w as i32).min(pw) {
            let i = ((yy * pw + xx) * 4) as usize;
            let d = &mut data[i..i + 4];
            let inv = 255 - a;
            d[0] = ((col.r() as u32 * a + 127) / 255 + d[0] as u32 * inv / 255).min(255) as u8;
            d[1] = ((col.g() as u32 * a + 127) / 255 + d[1] as u32 * inv / 255).min(255) as u8;
            d[2] = ((col.b() as u32 * a + 127) / 255 + d[2] as u32 * inv / 255).min(255) as u8;
            d[3] = (a + d[3] as u32 * inv / 255).min(255) as u8;
        }
    }
}

/// From the shape's own box (0..w, 0..h) to the slide's pixels: rotate and flip about the centre.
fn transform(x: Xfrm, k: f32) -> Transform {
    let (w, h) = (x.cx as f32 * k, x.cy as f32 * k);
    let (cx, cy) = (x.x as f32 * k + w / 2.0, x.y as f32 * k + h / 2.0);
    let mut t = Transform::from_translate(cx, cy);
    if x.rot != 0 {
        t = t.pre_concat(Transform::from_rotate(x.rot as f32 / 60000.0));
    }
    t = t.pre_concat(Transform::from_scale(if x.flip_h { -1.0 } else { 1.0 }, if x.flip_v { -1.0 } else { 1.0 }));
    t.pre_concat(Transform::from_translate(-w / 2.0, -h / 2.0))
}

fn selection(pm: &mut Pixmap, x: Xfrm, k: f32) {
    let (px, py, pw, ph) = (x.x as f32 * k, x.y as f32 * k, (x.cx as f32 * k).max(2.0), (x.cy as f32 * k).max(2.0));
    let Some(r) = Rect::from_xywh(px, py, pw, ph) else { return };
    let ember = 0xFF7A2F;
    pm.stroke_path(&PathBuilder::from_rect(r), &paint(ember, 255), &Stroke { width: 2.0, ..Default::default() }, Transform::identity(), None);
    for (hx, hy) in handles(px, py, pw, ph) {
        if let Some(hr) = Rect::from_xywh(hx - 5.0, hy - 5.0, 10.0, 10.0) {
            pm.fill_rect(hr, &paint(0xFFFFFF, 255), Transform::identity(), None);
            pm.stroke_path(&PathBuilder::from_rect(hr), &paint(ember, 255), &Stroke { width: 2.0, ..Default::default() }, Transform::identity(), None);
        }
    }
}

/// The eight resize handles, clockwise from the top left.
pub fn handles(x: f32, y: f32, w: f32, h: f32) -> [(f32, f32); 8] {
    [(x, y), (x + w / 2.0, y), (x + w, y), (x + w, y + h / 2.0), (x + w, y + h), (x + w / 2.0, y + h), (x, y + h), (x, y + h / 2.0)]
}

fn fill_rect(pm: &mut Pixmap, r: Rect, f: &Fill, t: Transform) {
    let mut path = PathBuilder::new();
    path.push_rect(r);
    if let Some(p) = path.finish() {
        fill_path(pm, &p, f, t, r.width(), r.height());
    }
}

fn fill_path(pm: &mut Pixmap, path: &Path, f: &Fill, t: Transform, w: f32, h: f32) {
    match f {
        Fill::None => {}
        Fill::Solid(rgb, a) => pm.fill_path(path, &paint(*rgb, *a), FillRule::Winding, t, None),
        Fill::Grad(stops, deg) => {
            // A linear gradient across the box at the given angle (clockwise from "to the right").
            let (s, co) = deg.to_radians().sin_cos();
            let (cx, cy) = (path.bounds().x() + path.bounds().width() / 2.0, path.bounds().y() + path.bounds().height() / 2.0);
            let half = (w * co.abs() + h * s.abs()) / 2.0;
            let gs: Vec<GradientStop> = stops.iter().map(|(p, rgb, a)| GradientStop::new(*p, c(*rgb, *a))).collect();
            let shader = LinearGradient::new(Point::from_xy(cx - co * half, cy - s * half), Point::from_xy(cx + co * half, cy + s * half), gs, SpreadMode::Pad, Transform::identity());
            match shader {
                Some(sh) => {
                    let p = Paint { shader: sh, anti_alias: true, ..Default::default() };
                    pm.fill_path(path, &p, FillRule::Winding, t, None);
                }
                None => {
                    let (rgb, a) = stops.first().map(|s| (s.1, s.2)).unwrap_or((0x808080, 255));
                    pm.fill_path(path, &paint(rgb, a), FillRule::Winding, t, None);
                }
            }
        }
    }
}

/// A fill from a container with fill children (`spPr`, `bgPr`, `tcPr`).
fn fill_el(ctx: &Ctx, sp: &El) -> Option<Fill> {
    for e in sp.els() {
        match e.tag() {
            "noFill" => return Some(Fill::None),
            "solidFill" => return ctx.color_in(e).map(|(c, a)| Fill::Solid(c, a)),
            "gradFill" => {
                let stops: Vec<(f32, u32, u8)> = e.child("gsLst").map(|l| l.children("gs").filter_map(|g| ctx.color_in(g).map(|(c, a)| (g.attr("pos").and_then(|p| p.parse::<f32>().ok()).unwrap_or(0.0) / 100_000.0, c, a))).collect()).unwrap_or_default();
                if stops.len() < 2 {
                    return stops.first().map(|s| Fill::Solid(s.1, s.2));
                }
                let ang = e.child("lin").and_then(|l| l.attr("ang")).and_then(|a| a.parse::<f32>().ok()).unwrap_or(0.0) / 60000.0;
                return Some(Fill::Grad(stops, ang));
            }
            "pattFill" => return e.child("fgClr").and_then(|f| ctx.color_in(f)).map(|(c, a)| Fill::Solid(c, a)),
            "blipFill" => return Some(Fill::None),
            _ => {}
        }
    }
    None
}

fn fill_of(ctx: &Ctx, sh: &Shape) -> Fill {
    for s in ctx.chain(sh) {
        if let Some(f) = s.raw.child("spPr").and_then(|sp| fill_el(ctx, sp)) {
            return f;
        }
    }
    if let Some(r) = sh.raw.child("style").and_then(|s| s.child("fillRef")) {
        if r.attr("idx") != Some("0") {
            if let Some((c, a)) = ctx.color_in(r) {
                return Fill::Solid(c, a);
            }
        }
    }
    Fill::None
}

/// Colour, alpha, width in EMU and dash pattern (in line widths) of the outline.
fn line_of(ctx: &Ctx, sh: &Shape) -> Option<(u32, u8, f32, Option<Vec<f32>>)> {
    let mut width = None;
    let mut dash = None;
    for s in ctx.chain(sh) {
        let Some(ln) = s.raw.child("spPr").and_then(|sp| sp.child("ln")) else { continue };
        width = width.or(ln.attr("w").and_then(|w| w.parse::<f32>().ok()));
        if dash.is_none() {
            dash = ln.child("prstDash").and_then(|d| d.attr("val")).map(|v| match v {
                "dash" | "lgDash" | "sysDash" => vec![4.0, 3.0],
                "dot" | "sysDot" => vec![1.0, 2.0],
                "dashDot" | "lgDashDot" | "sysDashDot" => vec![4.0, 3.0, 1.0, 3.0],
                _ => vec![],
            });
        }
        if ln.child("noFill").is_some() {
            return None;
        }
        if let Some((c, a)) = ln.child("solidFill").and_then(|f| ctx.color_in(f)) {
            return Some((c, a, width.unwrap_or(12700.0), dash.filter(|d| !d.is_empty())));
        }
    }
    let r = sh.raw.child("style").and_then(|s| s.child("lnRef"))?;
    if r.attr("idx") == Some("0") {
        return None;
    }
    let (c, a) = ctx.color_in(r)?;
    Some((c, a, width.unwrap_or(9525.0), dash.filter(|d| !d.is_empty())))
}

/// The outline of a shape in its own box.
fn geometry(kind: &Kind, sh: &Shape, w: f32, h: f32) -> Option<Path> {
    let r = Rect::from_xywh(0.0, 0.0, w.max(0.01), h.max(0.01))?;
    let mut pb = PathBuilder::new();
    match kind {
        Kind::Prst(p) => match p.as_str() {
            "ellipse" => pb.push_oval(r),
            "roundRect" => {
                let adj = sh.raw.find("gd").and_then(|g| g.attr("fmla")).and_then(|f| f.strip_prefix("val ")).and_then(|v| v.parse::<f32>().ok()).unwrap_or(16667.0);
                let rad = w.min(h) * adj / 100_000.0;
                let (x1, y1) = (w, h);
                pb.move_to(rad, 0.0);
                pb.line_to(x1 - rad, 0.0);
                pb.quad_to(x1, 0.0, x1, rad);
                pb.line_to(x1, y1 - rad);
                pb.quad_to(x1, y1, x1 - rad, y1);
                pb.line_to(rad, y1);
                pb.quad_to(0.0, y1, 0.0, y1 - rad);
                pb.line_to(0.0, rad);
                pb.quad_to(0.0, 0.0, rad, 0.0);
                pb.close();
            }
            "line" | "straightConnector1" => {
                pb.move_to(0.0, 0.0);
                pb.line_to(w, h);
            }
            "rightArrow" => {
                let gds: Vec<f32> = sh.raw.els().find(|c| c.tag() == "spPr").and_then(|s| s.find("avLst")).map(|a| a.children("gd").filter_map(|g| g.attr("fmla")?.strip_prefix("val ")?.parse().ok()).collect()).unwrap_or_default();
                let a1 = gds.first().copied().unwrap_or(50000.0) / 100_000.0;
                let a2 = gds.get(1).copied().unwrap_or(50000.0) / 100_000.0;
                let head = (h * a2).min(w);
                let (t, b) = (h * (1.0 - a1) / 2.0, h * (1.0 + a1) / 2.0);
                pb.move_to(0.0, t);
                pb.line_to(w - head, t);
                pb.line_to(w - head, 0.0);
                pb.line_to(w, h / 2.0);
                pb.line_to(w - head, h);
                pb.line_to(w - head, b);
                pb.line_to(0.0, b);
                pb.close();
            }
            _ => pb.push_rect(r),
        },
        Kind::Cust => {
            let path = sh.raw.find("path");
            let (pw, ph) = path.map(|p| (p.attr("w").and_then(|v| v.parse::<f32>().ok()).filter(|v| *v > 0.0).unwrap_or(w), p.attr("h").and_then(|v| v.parse::<f32>().ok()).filter(|v| *v > 0.0).unwrap_or(h))).unwrap_or((w, h));
            let (sx, sy) = (w / pw, h / ph);
            let pt = |e: &El| -> Option<(f32, f32)> {
                let p = e.child("pt")?;
                Some((p.attr("x")?.parse::<f32>().ok()? * sx, p.attr("y")?.parse::<f32>().ok()? * sy))
            };
            let mut ok = false;
            if let Some(p) = path {
                for seg in p.els() {
                    match seg.tag() {
                        "moveTo" => {
                            if let Some((x, y)) = pt(seg) {
                                pb.move_to(x, y);
                                ok = true;
                            }
                        }
                        "lnTo" => {
                            if let Some((x, y)) = pt(seg) {
                                pb.line_to(x, y);
                            }
                        }
                        "cubicBezTo" => {
                            let v: Vec<(f32, f32)> = seg.children("pt").filter_map(|p| Some((p.attr("x")?.parse::<f32>().ok()? * sx, p.attr("y")?.parse::<f32>().ok()? * sy))).collect();
                            if v.len() == 3 {
                                pb.cubic_to(v[0].0, v[0].1, v[1].0, v[1].1, v[2].0, v[2].1);
                            }
                        }
                        "close" => pb.close(),
                        _ => {}
                    }
                }
            }
            if !ok {
                pb.push_rect(r);
            }
        }
        _ => pb.push_rect(r),
    }
    pb.finish()
}

fn draw_picture(pm: &mut Pixmap, img: &Pixmap, sh: &Shape, w: f32, h: f32, t: Transform) {
    // Crop: `a:srcRect` l/t/r/b in thousandths of a percent.
    let src = sh.raw.child("blipFill").and_then(|b| b.child("srcRect"));
    let f = |k: &str| src.and_then(|s| s.attr(k)).and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.0) / 100_000.0;
    let (l, tp, r, b) = (f("l"), f("t"), f("r"), f("b"));
    let (iw, ih) = (img.width() as f32, img.height() as f32);
    let vis_w = (iw * (1.0 - l - r)).max(1.0);
    let vis_h = (ih * (1.0 - tp - b)).max(1.0);
    let (sx, sy) = (w / vis_w, h / vis_h);
    let tt = t.pre_concat(Transform::from_scale(sx, sy)).pre_concat(Transform::from_translate(-iw * l, -ih * tp));
    let clip = Rect::from_xywh(0.0, 0.0, w, h).map(PathBuilder::from_rect);
    let mut mask = None;
    if let Some(c) = &clip {
        let mut m = tiny_skia::Mask::new(pm.width(), pm.height()).unwrap();
        m.fill_path(c, FillRule::Winding, true, t);
        mask = Some(m);
    }
    let paint = PixmapPaint { quality: tiny_skia::FilterQuality::Bilinear, ..Default::default() };
    pm.draw_pixmap(0, 0, img.as_ref(), &paint, tt, mask.as_ref());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blank_slide_renders_graphite_with_text() {
        let mut d = Deck::blank();
        let title = d.slides[0].shapes.iter().position(|s| s.ph.as_ref().is_some_and(|p| p.typ == "ctrTitle")).unwrap();
        d.slides[0].shapes[title].text.as_mut().unwrap().set_plain("Hello");
        let mut r = Renderer::new();
        let pm = r.slide(&d, 0, 640, &Opts::default());
        assert_eq!((pm.width(), pm.height()), (640, 360));
        let px = |x: usize, y: usize| &pm.data()[(y * 640 + x) * 4..][..3];
        // The corner is the Graphite background #101216.
        assert_eq!(px(2, 2), [0x10, 0x12, 0x16]);
        // Some pixel of the title area is light: the text was drawn.
        let lit = (0..640).any(|x| (100..180).any(|y| px(x, y)[0] > 0xC0));
        assert!(lit, "no text pixels found");
    }
}
