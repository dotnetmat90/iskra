//! Pages to PDF with krilla: real text (fonts embedded and subset, copyable), vector rules,
//! images, an outline from the headings, and the document's title and author.

use crate::doc::Document;
use crate::layout::{DocLayout, G, Item};
use cosmic_text::FontSystem;
use krilla::color::rgb;
use krilla::geom::{PathBuilder, Point, Size, Transform};
use krilla::outline::{Outline, OutlineNode};
use krilla::destination::XyzDestination;
use krilla::paint::{Fill, Stroke};
use krilla::text::{Font, GlyphId};
use krilla::page::PageSettings;
use std::collections::HashMap;
use std::ops::Range;

struct PGlyph {
    id: u16,
    adv: f32,
    dy: f32,
    /// Font size the advances above are at (krilla scales by the size it passes).
    em: f32,
    range: Range<usize>,
}

impl krilla::text::Glyph for PGlyph {
    fn glyph_id(&self) -> GlyphId {
        GlyphId::new(self.id as u32)
    }
    fn text_range(&self) -> Range<usize> {
        self.range.clone()
    }
    fn x_advance(&self, size: f32) -> f32 {
        self.adv / self.em * size
    }
    fn x_offset(&self, _: f32) -> f32 {
        0.0
    }
    fn y_offset(&self, size: f32) -> f32 {
        self.dy / self.em * size
    }
    fn y_advance(&self, _: f32) -> f32 {
        0.0
    }
    fn location(&self) -> Option<krilla::surface::Location> {
        None
    }
}

fn color(c: u32) -> rgb::Color {
    rgb::Color::new((c >> 16) as u8, (c >> 8) as u8, c as u8)
}

fn is_variable(data: &[u8]) -> bool {
    let n = u16::from_be_bytes([*data.get(4).unwrap_or(&0), *data.get(5).unwrap_or(&0)]) as usize;
    (0..n).any(|i| data.get(12 + i * 16..16 + i * 16) == Some(b"fvar"))
}

struct Fonts {
    cache: HashMap<(cosmic_text::fontdb::ID, u16), Option<Font>>,
}

impl Fonts {
    fn get(&mut self, fs: &FontSystem, id: cosmic_text::fontdb::ID, weight: cosmic_text::fontdb::Weight) -> Option<Font> {
        self.cache.entry((id, weight.0)).or_insert_with(|| {
            let (data, index) = fs.db().with_face_data(id, |d, i| (d.to_vec(), i))?;
            if is_variable(&data) {
                Font::new_variable(data.into(), index, &[(krilla::text::Tag::new(b"wght"), weight.0 as f32)])
            } else {
                Font::new(data.into(), index)
            }
        }).clone()
    }
}

fn draw_run(surface: &mut krilla::surface::Surface, fonts: &mut Fonts, fs: &FontSystem, glyphs: &[G], text: &str, label: &str, ox: f32, base: f32) {
    let mut i = 0;
    while i < glyphs.len() {
        let g0 = &glyphs[i];
        let mut j = i + 1;
        while j < glyphs.len() && glyphs[j].font == g0.font && glyphs[j].size == g0.size && glyphs[j].color == g0.color && glyphs[j].weight == g0.weight && glyphs[j].kind == g0.kind {
            j += 1;
        }
        let run = &glyphs[i..j];
        let Some(font) = fonts.get(fs, g0.font, g0.weight) else {
            i = j;
            continue;
        };
        // The run's own text, so the PDF can be searched and copied.
        let mut s = String::new();
        let mut pg = Vec::with_capacity(run.len());
        for (k, g) in run.iter().enumerate() {
            let t: &str = match g.kind {
                1 => if k == 0 { label } else { "" },
                2 => "-",
                _ => text.get(g.start as usize..g.end as usize).unwrap_or(""),
            };
            let a = s.len();
            s.push_str(&t.replace('\u{FFFC}', ""));
            let next_x = run.get(k + 1).map(|n| n.x).unwrap_or(g.x + g.adv);
            let r = if s.len() > a { a..s.len() } else { a.saturating_sub(1)..a.max(1).min(s.len().max(1)) };
            pg.push(PGlyph { id: g.id, adv: next_x - g.x, dy: g.dy - g0.dy, em: g0.size, range: r });
        }
        if s.is_empty() {
            s.push(' ');
            for g in &mut pg {
                g.range = 0..1;
            }
        }
        surface.set_fill(Some(Fill { paint: color(g0.color).into(), ..Default::default() }));
        surface.draw_glyphs(Point::from_xy(ox + g0.x, base + g0.dy), &pg, font, &s, g0.size, false);
        i = j;
    }
}

fn rect(surface: &mut krilla::surface::Surface, x: f32, y: f32, w: f32, h: f32, c: u32) {
    let mut pb = PathBuilder::new();
    if let Some(r) = krilla::geom::Rect::from_xywh(x, y, w.max(0.01), h.max(0.01)) {
        pb.push_rect(r);
    }
    if let Some(p) = pb.finish() {
        surface.set_stroke(None);
        surface.set_fill(Some(Fill { paint: color(c).into(), ..Default::default() }));
        surface.draw_path(&p);
    }
}

/// A rectangle or ellipse with a fill and an outline.
fn shape(surface: &mut krilla::surface::Surface, (x, y, w, h): (f32, f32, f32, f32), ellipse: bool, fill: Option<u32>, line: Option<crate::doc::Border>) {
    let mut pb = PathBuilder::new();
    let Some(r) = krilla::geom::Rect::from_xywh(x, y, w.max(0.01), h.max(0.01)) else { return };
    if ellipse {
        // Four Bézier arcs (kappa 0.5523).
        let (cx, cy, rx, ry, k) = (x + w / 2.0, y + h / 2.0, w / 2.0, h / 2.0, 0.552_284_75);
        pb.move_to(cx + rx, cy);
        pb.cubic_to(cx + rx, cy + ry * k, cx + rx * k, cy + ry, cx, cy + ry);
        pb.cubic_to(cx - rx * k, cy + ry, cx - rx, cy + ry * k, cx - rx, cy);
        pb.cubic_to(cx - rx, cy - ry * k, cx - rx * k, cy - ry, cx, cy - ry);
        pb.cubic_to(cx + rx * k, cy - ry, cx + rx, cy - ry * k, cx + rx, cy);
        pb.close();
    } else {
        pb.push_rect(r);
    }
    let Some(path) = pb.finish() else { return };
    surface.set_fill(fill.map(|c| Fill { paint: color(c).into(), ..Default::default() }));
    surface.set_stroke(line.filter(|b| b.width > 0.0).map(|b| Stroke { paint: color(b.color).into(), width: b.width, ..Default::default() }));
    surface.draw_path(&path);
    surface.set_fill(None);
    surface.set_stroke(None);
}

pub fn export(fs: &mut FontSystem, doc: &Document, layout: &DocLayout) -> Result<Vec<u8>, String> {
    let mut pdf = krilla::Document::new();
    let mut fonts = Fonts { cache: HashMap::new() };
    let mut images: HashMap<std::sync::Arc<str>, Option<krilla::image::Image>> = HashMap::new();
    for page in &layout.pages {
        let mut p = pdf.start_page_with(PageSettings::new(Size::from_wh(page.setup.width, page.setup.height).ok_or("page size")?));
        let mut surface = p.surface();
        for it in &page.items {
            match it {
                Item::Rect { x, y, w, h, color } => rect(&mut surface, *x, *y, *w, *h, *color),
                Item::Shape { x, y, w, h, ellipse, fill, line } => shape(&mut surface, (*x, *y, *w, *h), *ellipse, *fill, *line),
                Item::Line { para, line, x, y, .. } => {
                    let l = &para.lines[*line];
                    for d in l.decos.iter().filter(|d| d.under) {
                        rect(&mut surface, x + d.x, y + l.base + d.y, d.w, d.h, d.color);
                    }
                }
                _ => {}
            }
        }
        for it in &page.items {
            let mut img = |surface: &mut krilla::surface::Surface, key: &std::sync::Arc<str>, x: f32, y: f32, w: f32, h: f32| {
                let im = images.entry(key.clone()).or_insert_with(|| {
                    let bytes = doc.media.get(key)?;
                    let data: krilla::Data = bytes.clone().into();
                    let low = key.to_lowercase();
                    if low.ends_with(".png") {
                        krilla::image::Image::from_png(data, true).ok()
                    } else if low.ends_with(".jpg") || low.ends_with(".jpeg") {
                        krilla::image::Image::from_jpeg(data, true).ok()
                    } else if low.ends_with(".gif") {
                        krilla::image::Image::from_gif(data, true).ok()
                    } else {
                        None
                    }
                    .or_else(|| {
                        let i = image::load_from_memory(bytes).ok()?.to_rgba8();
                        let (w, h) = i.dimensions();
                        Some(krilla::image::Image::from_rgba8(i.into_raw(), w, h))
                    })
                });
                if let (Some(im), Some(sz)) = (im.clone(), Size::from_wh(w, h)) {
                    surface.push_transform(&Transform::from_translate(x, y));
                    surface.draw_image(im, sz);
                    surface.pop();
                }
            };
            match it {
                Item::Image { media, x, y, w, h, .. } => img(&mut surface, media, *x, *y, *w, *h),
                Item::Line { para, line, x, y, .. } => {
                    let l = &para.lines[*line];
                    for o in &l.objs {
                        img(&mut surface, &o.media, x + o.x, y + l.base - o.h, o.w, o.h);
                    }
                    draw_run(&mut surface, &mut fonts, fs, &l.glyphs, &para.text, &para.label, *x, y + l.base);
                    for d in l.decos.iter().filter(|d| !d.under) {
                        rect(&mut surface, x + d.x, y + l.base + d.y, d.w, d.h, d.color);
                    }
                }
                Item::Glyphs { glyphs, x, y } => draw_run(&mut surface, &mut fonts, fs, glyphs, "", "", *x, *y),
                Item::Rule { x1, y1, x2, y2, w, color: c } => {
                    let mut pb = PathBuilder::new();
                    pb.move_to(*x1, *y1);
                    pb.line_to(*x2, *y2);
                    if let Some(path) = pb.finish() {
                        surface.set_fill(None);
                        surface.set_stroke(Some(Stroke { paint: color(*c).into(), width: *w, ..Default::default() }));
                        surface.draw_path(&path);
                        surface.set_stroke(None);
                    }
                }
                Item::Rect { .. } | Item::Shape { .. } => {}
            }
        }
        surface.finish();
        p.finish();
    }
    // Bookmarks from the headings.
    let mut outline = Outline::new();
    let mut any = false;
    for (path, p) in doc.paras(0) {
        let (pp, _) = doc.resolve_para(p);
        if pp.outline.is_some_and(|l| l < 3) && path.len() == 2 && !p.text.trim().is_empty() {
            if let Some((pi, _, y, _)) = layout.caret(&crate::doc::Pos { path: path.clone(), off: 0 }) {
                outline.push_child(OutlineNode::new(p.plain().trim().to_string(), XyzDestination::new(pi, Point::from_xy(0.0, y))));
                any = true;
            }
        }
    }
    if any {
        pdf.set_outline(outline);
    }
    let m = &doc.set.meta;
    let mut meta = krilla::metadata::Metadata::new().creator("Iskra Writer".into()).producer("Iskra Writer (krilla)".into());
    if !m.title.is_empty() {
        meta = meta.title(m.title.clone());
    }
    if !m.author.is_empty() {
        meta = meta.authors(vec![m.author.clone()]);
    }
    pdf.set_metadata(meta);
    pdf.finish().map_err(|e| format!("{e:?}"))
}
