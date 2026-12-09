//! Pages to pixels (tiny-skia and swash, all Rust): the screen, thumbnails and the agent API's
//! page images.

use crate::layout::{G, Item, Page};
use cosmic_text::{CacheKey, FontSystem, SwashCache};
use std::collections::HashMap;
use std::sync::Arc;
use tiny_skia::{Paint, PathBuilder, Pixmap, PixmapPaint, Rect, Stroke, Transform};

pub struct Raster {
    pub swash: SwashCache,
    images: HashMap<Arc<str>, Option<Arc<Pixmap>>>,
    /// On screen: the paper colour and the ink that black (automatic) text is drawn in.
    /// None (exports): white paper, black text.
    pub paper: Option<(u32, u32)>,
}

impl Default for Raster {
    fn default() -> Self {
        Raster { swash: SwashCache::new(), images: HashMap::new(), paper: None }
    }
}

fn rgb(c: u32) -> tiny_skia::Color {
    tiny_skia::Color::from_rgba8((c >> 16) as u8, (c >> 8) as u8, c as u8, 255)
}

pub fn decode(bytes: &[u8]) -> Option<Pixmap> {
    let img = image::load_from_memory(bytes).ok()?.to_rgba8();
    let (w, h) = img.dimensions();
    let mut data = img.into_raw();
    for px in data.chunks_exact_mut(4) {
        let a = px[3] as u16;
        for c in &mut px[..3] {
            *c = ((*c as u16 * a + 127) / 255) as u8;
        }
    }
    Pixmap::from_vec(data, tiny_skia::IntSize::from_wh(w, h)?)
}

impl Raster {
    fn image(&mut self, media: &HashMap<Arc<str>, Arc<Vec<u8>>>, key: &Arc<str>) -> Option<Arc<Pixmap>> {
        self.images.entry(key.clone()).or_insert_with(|| media.get(key).and_then(|b| decode(b)).map(Arc::new)).clone()
    }

    pub fn glyphs(&mut self, fs: &mut FontSystem, pm: &mut Pixmap, glyphs: &[G], ox: f32, base: f32, scale: f32) {
        let w = pm.width() as i32;
        let h = pm.height() as i32;
        for g in glyphs {
            let px = (ox + g.x) * scale;
            let py = (base + g.dy) * scale;
            let (key, ix, iy) = CacheKey::new(g.font, g.id, g.size * scale, (px, py), g.weight, g.flags);
            let ink = match (g.color, self.paper) {
                (0, Some((_, ink))) => ink,
                (c, _) => c,
            };
            let color = cosmic_text::Color(0xFF000000 | ink);
            let data = pm.data_mut();
            self.swash.with_pixels(fs, key, color, |x, y, c| {
                let (x, y) = (ix + x, iy + y);
                if x < 0 || y < 0 || x >= w || y >= h {
                    return;
                }
                let a = c.a() as u32;
                if a == 0 {
                    return;
                }
                let i = ((y * w + x) * 4) as usize;
                let d = &mut data[i..i + 4];
                let inv = 255 - a;
                d[0] = ((c.r() as u32 * a + d[0] as u32 * inv) / 255) as u8;
                d[1] = ((c.g() as u32 * a + d[1] as u32 * inv) / 255) as u8;
                d[2] = ((c.b() as u32 * a + d[2] as u32 * inv) / 255) as u8;
                d[3] = (a + d[3] as u32 * inv / 255).min(255) as u8;
            });
        }
    }

    /// Renders a page at `scale` pixels per point. `clip` limits drawing to a band of the page
    /// (in points, y0..y1) for tiles; None draws it all.
    pub fn page(&mut self, fs: &mut FontSystem, media: &HashMap<Arc<str>, Arc<Vec<u8>>>, page: &Page, scale: f32) -> Option<Pixmap> {
        let w = (page.setup.width * scale).ceil() as u32;
        let h = (page.setup.height * scale).ceil() as u32;
        let mut pm = Pixmap::new(w.max(1), h.max(1))?;
        pm.fill(self.paper.map_or(tiny_skia::Color::WHITE, |(c, _)| rgb(c)));
        let t = Transform::from_scale(scale, scale);
        // Backgrounds first, then images, text and rules.
        for it in &page.items {
            if let Item::Rect { x, y, w, h, color } = it {
                if let Some(r) = Rect::from_xywh(*x, *y, *w, *h) {
                    let mut p = Paint::default();
                    p.set_color(rgb(*color));
                    pm.fill_rect(r, &p, t, None);
                }
            }
            if let Item::Shape { x, y, w, h, ellipse, fill, line } = it {
                let mut pb = PathBuilder::new();
                match Rect::from_xywh(*x, *y, *w, *h) {
                    Some(r) if *ellipse => pb.push_oval(r),
                    Some(r) => pb.push_rect(r),
                    None => {}
                }
                if let Some(path) = pb.finish() {
                    if let Some(c) = fill {
                        let mut p = Paint::default();
                        p.set_color(rgb(*c));
                        p.anti_alias = true;
                        pm.fill_path(&path, &p, tiny_skia::FillRule::Winding, t, None);
                    }
                    if let Some(b) = line {
                        let mut p = Paint::default();
                        p.set_color(rgb(b.color));
                        p.anti_alias = true;
                        pm.stroke_path(&path, &p, &Stroke { width: b.width.max(0.75 / scale), ..Default::default() }, t, None);
                    }
                }
            }
            if let Item::Line { para, line, x, y, .. } = it {
                let l = &para.lines[*line];
                for d in l.decos.iter().filter(|d| d.under) {
                    if let Some(r) = Rect::from_xywh(x + d.x, y + l.base + d.y, d.w, d.h) {
                        let mut p = Paint::default();
                        p.set_color(rgb(d.color));
                        pm.fill_rect(r, &p, t, None);
                    }
                }
            }
        }
        for it in &page.items {
            match it {
                Item::Image { media: m, x, y, w, h, .. } => self.draw_image(&mut pm, media, m, *x, *y, *w, *h, scale),
                Item::Line { para, line, x, y, .. } => {
                    let l = &para.lines[*line];
                    for o in &l.objs {
                        self.draw_image(&mut pm, media, &o.media, x + o.x, y + l.base - o.h, o.w, o.h, scale);
                    }
                    self.glyphs(fs, &mut pm, &l.glyphs, *x, y + l.base, scale);
                    for d in l.decos.iter().filter(|d| !d.under) {
                        if let Some(r) = Rect::from_xywh(x + d.x, y + l.base + d.y, d.w, d.h.max(0.6 / scale)) {
                            let mut p = Paint::default();
                            p.set_color(rgb(d.color));
                            pm.fill_rect(r, &p, t, None);
                        }
                    }
                }
                Item::Glyphs { glyphs, x, y } => self.glyphs(fs, &mut pm, glyphs, *x, *y, scale),
                Item::Rule { x1, y1, x2, y2, w, color } => {
                    let mut pb = PathBuilder::new();
                    pb.move_to(*x1, *y1);
                    pb.line_to(*x2, *y2);
                    if let Some(path) = pb.finish() {
                        let mut p = Paint::default();
                        p.set_color(rgb(*color));
                        p.anti_alias = true;
                        let s = Stroke { width: w.max(0.75 / scale), ..Default::default() };
                        pm.stroke_path(&path, &p, &s, t, None);
                    }
                }
                Item::Rect { .. } | Item::Shape { .. } => {}
            }
        }
        Some(pm)
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_image(&mut self, pm: &mut Pixmap, media: &HashMap<Arc<str>, Arc<Vec<u8>>>, key: &Arc<str>, x: f32, y: f32, w: f32, h: f32, scale: f32) {
        match self.image(media, key) {
            Some(img) => {
                let sx = w * scale / img.width() as f32;
                let sy = h * scale / img.height() as f32;
                let paint = PixmapPaint { quality: tiny_skia::FilterQuality::Bicubic, ..Default::default() };
                pm.draw_pixmap(0, 0, img.as_ref().as_ref(), &paint, Transform::from_row(sx, 0.0, 0.0, sy, x * scale, y * scale), None);
            }
            None => {
                if let Some(r) = Rect::from_xywh(x, y, w, h) {
                    let mut p = Paint::default();
                    p.set_color(rgb(0xDDDDE4));
                    pm.fill_rect(r, &p, Transform::from_scale(scale, scale), None);
                }
            }
        }
    }

    pub fn forget_images(&mut self) {
        self.images.clear();
    }
}

/// RGBA bytes (not premultiplied) of a pixmap, for the UI and PNG.
pub fn rgba(pm: &Pixmap) -> Vec<u8> {
    let mut v = pm.data().to_vec();
    for px in v.chunks_exact_mut(4) {
        let a = px[3] as u32;
        if a > 0 && a < 255 {
            for c in &mut px[..3] {
                *c = ((*c as u32 * 255 + a / 2) / a).min(255) as u8;
            }
        }
    }
    v
}
