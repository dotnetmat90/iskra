//! PDF export: one page per slide, drawn by the same `Renderer` as the screen.
//!
//! ponytail: pages are 1920 px wide pictures, so the text is not selectable. Vector text (the
//! glyph runs of `render.rs` into krilla, as Writer's pdf.rs does) comes with the move into
//! iskra-office-core after ☑ G1; it is listed in ROADMAP §7.

use crate::model::Deck;
use crate::render::{Opts, Renderer};
use krilla::geom::{Size, Transform};
use krilla::page::PageSettings;

const PX: u32 = 1920;

pub fn export(r: &mut Renderer, deck: &Deck, title: &str) -> Result<Vec<u8>, String> {
    let mut pdf = krilla::Document::new();
    // Points: 12,700 EMU each.
    let (wpt, hpt) = (deck.size.0 as f32 / 12700.0, deck.size.1 as f32 / 12700.0);
    for i in 0..deck.slides.len() {
        let pm = r.slide(deck, i, PX, &Opts::default());
        let (w, h) = (pm.width(), pm.height());
        let rgba = crate::ui::rgba(&pm);
        let img = krilla::image::Image::from_rgba8(rgba, w, h);
        let mut page = pdf.start_page_with(PageSettings::new(Size::from_wh(wpt, hpt).ok_or("slide size")?));
        let mut surface = page.surface();
        surface.push_transform(&Transform::identity());
        surface.draw_image(img, Size::from_wh(wpt, hpt).ok_or("slide size")?);
        surface.pop();
        surface.finish();
        page.finish();
    }
    let mut meta = krilla::metadata::Metadata::new().creator("Iskra Stage".into()).producer("Iskra Stage (krilla)".into());
    if !title.is_empty() {
        meta = meta.title(title.to_string());
    }
    pdf.set_metadata(meta);
    pdf.finish().map_err(|e| format!("{e:?}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::*;

    #[test]
    fn exports_a_pdf_that_grows_with_the_slides() {
        let mut d = Deck::blank();
        let mut r = Renderer::new();
        let one = export(&mut r, &d, "Test").unwrap();
        assert!(one.starts_with(b"%PDF-"));
        assert!(one.trim_ascii_end().ends_with(b"%%EOF"));
        let s = d.new_slide(1);
        d.apply(Op::InsertSlide { i: 1, slide: Box::new(s) });
        let two = export(&mut r, &d, "Test").unwrap();
        assert!(two.len() > one.len());
    }
}
