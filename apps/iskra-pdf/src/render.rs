//! PDF reading for Iskra (pure Rust, hayro): page rendering, text with positions, search,
//! outline. No UI here, so Iskra Writer can use it too (`iskra-pdf = { path = ... }`, crate
//! `iskra_pdf`).

use hayro::hayro_interpret::hayro_cmap::BfString;
use hayro::hayro_interpret::{
    BlendMode, ClipPath, Context, Device, DrawMode, DrawProps, Image, ImageDrawProps, InterpreterCache, InterpreterSettings,
    SoftMask, TransformExt, interpret_page,
};
use hayro::hayro_interpret::font::{Glyph as HGlyph, GlyphRun};
use hayro::hayro_syntax::Pdf;
use hayro::hayro_syntax::object::{Array, Dict, MaybeRef, Object, ObjectIdentifier};
use hayro::kurbo::{BezPath, Point, Rect};
use hayro::{PixmapSettings, RenderCache, RenderSettings};
use std::path::Path;
use std::sync::Arc;

pub struct Doc {
    pub pdf: Pdf,
    /// Page sizes in points (rotation applied).
    pub sizes: Vec<(f32, f32)>,
    pub title: Option<String>,
    pub outline: Vec<Entry>,
    /// Per page: PDF user space to the rendered page (points from the top-left corner).
    pub xforms: Vec<hayro::kurbo::Affine>,
}

impl std::fmt::Debug for Doc {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Doc({} pages)", self.sizes.len())
    }
}

#[derive(Clone, Debug)]
pub struct Entry {
    pub title: String,
    /// 0-based page, if the entry points into this document.
    pub page: Option<usize>,
    pub depth: usize,
}

/// A character on a page; `rect` is in points from the page's top-left corner.
#[derive(Clone, Debug)]
pub struct Char {
    pub text: String,
    pub rect: [f32; 4],
}

impl Doc {
    pub fn open(path: &Path) -> Result<Arc<Doc>, String> {
        Self::from_bytes(std::fs::read(path).map_err(|e| e.to_string())?)
    }

    pub fn from_bytes(data: Vec<u8>) -> Result<Arc<Doc>, String> {
        safe(|| Self::from_bytes_(data)).unwrap_or_else(|| Err("the PDF could not be read".into()))
    }

    fn from_bytes_(data: Vec<u8>) -> Result<Arc<Doc>, String> {
        let pdf = Pdf::new(data).map_err(|e| match e {
            hayro::hayro_syntax::LoadPdfError::Decryption(_) => "the PDF is encrypted with a password".to_string(),
            _ => "not a valid PDF".to_string(),
        })?;
        let sizes = pdf.pages().iter().map(|p| p.render_dimensions()).collect();
        let title = pdf.metadata().title.as_deref().map(text_string).filter(|t| !t.trim().is_empty());
        let outline = outline(&pdf);
        let xforms = pdf.pages().iter().map(|p| p.initial_transform(true).to_kurbo()).collect();
        Ok(Arc::new(Doc { pdf, sizes, title, outline, xforms }))
    }

    pub fn len(&self) -> usize {
        self.sizes.len()
    }

    /// The page as RGBA pixels at `scale` (1 = 72 dpi). Dark inverts the colors.
    pub fn render(&self, page: usize, scale: f32, dark: bool) -> Option<(u32, u32, Vec<u8>)> {
        safe(|| self.render_(page, scale, dark)).flatten()
    }

    fn render_(&self, page: usize, scale: f32, dark: bool) -> Option<(u32, u32, Vec<u8>)> {
        let p = self.pdf.pages().get(page)?;
        let cache = RenderCache::new();
        let px = hayro::render(
            p,
            &cache,
            &InterpreterSettings::default(),
            &RenderSettings::default(),
            &PixmapSettings { x_scale: scale, y_scale: scale, bg_color: hayro::vello_cpu::color::palette::css::WHITE },
        );
        let (w, h) = (px.width() as u32, px.height() as u32);
        // Opaque white background: premultiplied equals straight alpha.
        let mut rgba = px.data_as_u8_slice().to_vec();
        if dark {
            for c in rgba.chunks_exact_mut(4) {
                // ponytail: plain inversion (hues flip too); a hue-keeping invert if photos look wrong.
                c[0] = 255 - c[0];
                c[1] = 255 - c[1];
                c[2] = 255 - c[2];
            }
        }
        Some((w, h, rgba))
    }

    /// The page's characters in drawing order.
    pub fn chars(&self, page: usize) -> Vec<Char> {
        safe(|| self.chars_(page)).unwrap_or_default()
    }

    fn chars_(&self, page: usize) -> Vec<Char> {
        let Some(p) = self.pdf.pages().get(page) else { return vec![] };
        let (w, h) = p.render_dimensions();
        let cache = InterpreterCache::new();
        let mut ctx = Context::new(
            p.initial_transform(true).to_kurbo(),
            Rect::new(0., 0., w as f64, h as f64),
            &cache,
            p.xref(),
            InterpreterSettings::default(),
        );
        let mut dev = TextDevice(vec![]);
        interpret_page(p, &mut ctx, &mut dev);
        dev.0
    }

    /// The page as plain text (lines and spaces guessed from positions).
    pub fn text(&self, page: usize) -> String {
        join(&self.chars(page)).0
    }
}

/// A broken PDF must not take the app down: a panic in the parser or renderer becomes None.
fn safe<T>(f: impl FnOnce() -> T) -> Option<T> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).ok()
}

/// Text of the characters, and for every char of it the index of the Char it came from.
pub fn join(chars: &[Char]) -> (String, Vec<Option<usize>>) {
    let (mut s, mut map) = (String::new(), vec![]);
    let mut prev: Option<&Char> = None;
    for (i, c) in chars.iter().enumerate() {
        if let Some(p) = prev {
            let lh = (p.rect[3] - p.rect[1]).max(1.);
            if (c.rect[1] - p.rect[1]).abs() > lh * 0.5 {
                s.push('\n');
                map.push(None);
            } else if c.rect[0] - p.rect[2] > lh * 0.15 && !c.text.starts_with(' ') && !p.text.ends_with(' ') {
                s.push(' ');
                map.push(None);
            }
        }
        for ch in c.text.chars() {
            s.push(ch);
            map.push(Some(i));
        }
        prev = Some(c);
    }
    (s, map)
}

/// Where `query` (case ignored) occurs in the characters: one list of rects per hit, and a
/// little text around it.
pub fn find(chars: &[Char], query: &str) -> Vec<(Vec<[f32; 4]>, String)> {
    let (s, map) = join(chars);
    let hay: Vec<char> = s.chars().flat_map(char::to_lowercase).collect();
    let q: Vec<char> = query.chars().flat_map(char::to_lowercase).collect();
    // to_lowercase can change lengths (rare); then map indexes are off, so fall back to plain chars.
    let (hay, low) = if hay.len() == map.len() { (hay, true) } else { (s.chars().collect(), false) };
    let q = if low { q } else { query.chars().collect() };
    let orig: Vec<char> = s.chars().collect();
    let mut out = vec![];
    if q.is_empty() || q.len() > hay.len() {
        return out;
    }
    let mut i = 0;
    while i + q.len() <= hay.len() {
        if hay[i..i + q.len()] == q[..] {
            let mut rects: Vec<[f32; 4]> = vec![];
            let mut seen = None;
            for k in map[i..i + q.len()].iter().flatten() {
                if seen != Some(*k) {
                    rects.push(chars[*k].rect);
                    seen = Some(*k);
                }
            }
            let (a, b) = (i.saturating_sub(30), (i + q.len() + 30).min(orig.len()));
            out.push((rects, orig[a..b].iter().collect::<String>().replace('\n', " ")));
            i += q.len();
        } else {
            i += 1;
        }
    }
    out
}

/// Collects glyphs with their boxes, nothing is drawn.
struct TextDevice(Vec<Char>);

impl<'a> Device<'a> for TextDevice {
    fn draw_path(&mut self, _: &BezPath, _: DrawProps<'a>, _: &DrawMode) {}
    fn push_clip_path(&mut self, _: &ClipPath) {}
    fn push_transparency_group(&mut self, _: f32, _: Option<SoftMask<'a>>, _: BlendMode) {}
    fn draw_image(&mut self, _: Image<'a, '_>, _: ImageDrawProps<'a>) {}
    fn pop_clip(&mut self) {}
    fn pop_transparency_group(&mut self) {}
    fn draw_glyph_run(&mut self, run: &GlyphRun<'_, 'a>, props: DrawProps<'a>, _: &DrawMode) {
        let g = run.glyphs();
        for (i, glyph) in g.iter().enumerate() {
            let t = props.transform * glyph.transform();
            // Glyph space: 1000 units per em, baseline at y=0.
            let o = t * Point::new(0., 0.);
            let up = t * Point::new(0., 1000.) - o;
            let em = up.hypot().max(1.);
            // Right edge from the advance width (glyph units); else the next glyph, else half an em.
            let adv = match &**glyph {
                HGlyph::Outline(o) => o.advance_width(),
                HGlyph::Type3(t) => t.advance_width(),
            };
            let right = match adv.filter(|a| *a > 0. && *a < 3000.) {
                Some(a) => (t * Point::new(a as f64, 0.)).x,
                None => match g.get(i + 1).map(|n| (props.transform * n.transform()) * Point::new(0., 0.)) {
                    Some(n) if (n.y - o.y).abs() < em * 0.5 && n.x > o.x && n.x - o.x < em * 2. => n.x,
                    _ => o.x + em * 0.5,
                },
            };
            let text = match glyph.as_unicode() {
                Some(BfString::Char(c)) => c.to_string(),
                Some(BfString::String(s)) => s,
                None => continue,
            };
            self.0.push(Char { text, rect: [o.x as f32, (o.y - em * 0.8) as f32, right as f32, (o.y + em * 0.2) as f32] });
        }
    }
}

/// PDF text strings are PDFDocEncoding (~Latin-1) or UTF-16BE with a BOM.
pub fn text_string(b: &[u8]) -> String {
    if let Some(u) = b.strip_prefix(&[0xfe, 0xff]) {
        let w: Vec<u16> = u.chunks_exact(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect();
        return String::from_utf16_lossy(&w);
    }
    if let Some(u) = b.strip_prefix(&[0xef, 0xbb, 0xbf]) {
        return String::from_utf8_lossy(u).into_owned();
    }
    b.iter().map(|&c| c as char).collect()
}

fn outline(pdf: &Pdf) -> Vec<Entry> {
    let xref = pdf.xref();
    let pages: Vec<Option<ObjectIdentifier>> = pdf.pages().iter().map(|p| p.raw().obj_id()).collect();
    let Some(root) = xref.get::<Dict>(xref.root_id()) else { return vec![] };
    let Some(first) = root.get::<Dict>("Outlines").and_then(|o| o.get::<Dict>("First")) else { return vec![] };
    let dests = root.get::<Dict>("Dests");
    let mut out = vec![];
    // (item, depth); siblings via /Next, children via /First. Capped against loops.
    let mut stack = vec![(first, 0)];
    while let Some((d, depth)) = stack.pop() {
        if out.len() > 5000 {
            break;
        }
        let title = d.get::<hayro::hayro_syntax::object::String>("Title").map(|s| text_string(s.as_bytes())).unwrap_or_default();
        let dest = d.get::<Object>("Dest").or_else(|| d.get::<Dict>("A").and_then(|a| a.get::<Object>("D")));
        let page = dest.and_then(|o| dest_page(o, dests.as_ref())).and_then(|id| pages.iter().position(|p| *p == Some(id)));
        out.push(Entry { title, page, depth });
        if let Some(n) = d.get::<Dict>("Next") {
            stack.push((n, depth));
        }
        if let Some(c) = d.get::<Dict>("First") {
            stack.push((c, depth + 1));
        }
    }
    out
}

/// The page object a destination points to: [page /XYZ ...], or a name in /Dests.
fn dest_page(o: Object<'_>, dests: Option<&Dict<'_>>) -> Option<ObjectIdentifier> {
    let arr: Array = match o {
        Object::Array(a) => a,
        Object::Name(n) => match dests?.get::<Object>(n.as_ref())? {
            Object::Array(a) => a,
            Object::Dict(d) => d.get::<Array>("D")?,
            _ => return None,
        },
        Object::Dict(d) => d.get::<Array>("D")?,
        _ => return None,
    };
    match arr.raw_iter().next()? {
        MaybeRef::Ref(r) => Some(r.into()),
        MaybeRef::NotRef(_) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c(t: &str, x: f32, y: f32) -> Char {
        Char { text: t.into(), rect: [x, y - 8., x + 5., y + 2.] }
    }

    #[test]
    fn joins_and_finds() {
        let v = vec![c("a", 0., 10.), c("b", 5., 10.), c("C", 20., 10.), c("d", 0., 30.)];
        assert_eq!(join(&v).0, "ab C\nd");
        let hits = find(&v, "b c");
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].0.len(), 2);
        assert!(find(&v, "x").is_empty());
        assert_eq!(text_string(&[0xfe, 0xff, 0, b'H', 0, b'i']), "Hi");
    }
}
