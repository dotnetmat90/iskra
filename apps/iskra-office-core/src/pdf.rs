//! PDF helpers on krilla that every app's exporter needs: embedded fonts (variable fonts pinned
//! to a weight), a glyph adapter for shaped runs, colours and filled rectangles.

use cosmic_text::FontSystem;
use krilla::color::rgb;
use krilla::geom::PathBuilder;
use krilla::paint::Fill;
use krilla::text::{Font, GlyphId};
use std::collections::HashMap;
use std::ops::Range;

pub struct PGlyph {
    pub id: u16,
    pub adv: f32,
    pub dy: f32,
    /// Font size the advances above are at (krilla scales by the size it passes).
    pub em: f32,
    pub range: Range<usize>,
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

pub fn color(c: u32) -> rgb::Color {
    rgb::Color::new((c >> 16) as u8, (c >> 8) as u8, c as u8)
}

fn is_variable(data: &[u8]) -> bool {
    let n = u16::from_be_bytes([*data.get(4).unwrap_or(&0), *data.get(5).unwrap_or(&0)]) as usize;
    (0..n).any(|i| data.get(12 + i * 16..16 + i * 16) == Some(b"fvar"))
}

#[derive(Default)]
pub struct Fonts {
    cache: HashMap<(cosmic_text::fontdb::ID, u16), Option<Font>>,
}

impl Fonts {
    pub fn get(&mut self, fs: &FontSystem, id: cosmic_text::fontdb::ID, weight: cosmic_text::fontdb::Weight) -> Option<Font> {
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

/// A filled rectangle.
pub fn rect(surface: &mut krilla::surface::Surface, x: f32, y: f32, w: f32, h: f32, c: u32) {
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
