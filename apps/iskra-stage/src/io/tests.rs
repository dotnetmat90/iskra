//! Round trips on the public decks in `tests/data` (see tests/SOURCES.md).

use super::{pptx, write};
use crate::model::*;
use crate::xml::{self, El};
use std::collections::BTreeMap;
use std::path::PathBuf;

fn fixtures() -> Vec<PathBuf> {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/data");
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir).unwrap().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "pptx")).collect();
    v.sort();
    v
}

fn shapes_sig(shapes: &[Shape], out: &mut Vec<String>) {
    for s in shapes {
        let kind = match &s.kind {
            Kind::Text => "text".to_string(),
            Kind::Prst(p) => format!("prst:{p}"),
            Kind::Cust => "cust".into(),
            Kind::Pic { media } => format!("pic:{}", media.clone().unwrap_or_default()),
            Kind::Table(t) => format!("table:{}x{}", t.rows.len(), t.cols.len()),
            Kind::Chart(c) => format!("chart:{}", c.as_ref().map_or(0, |c| c.series.len())),
            Kind::Group { .. } => "group".into(),
            Kind::Unknown => format!("unknown:{}", s.raw.name),
        };
        let x = s.xfrm.map(|x| format!("{},{},{},{},{},{}{}", x.x, x.y, x.cx, x.cy, x.rot, x.flip_h as u8, x.flip_v as u8)).unwrap_or_else(|| "-".into());
        let text = s.text.as_ref().map(|t| t.plain()).unwrap_or_default();
        let cells = match &s.kind {
            Kind::Table(t) => t.rows.iter().flatten().map(|c| c.as_ref().map(|c| c.plain()).unwrap_or_default()).collect::<Vec<_>>().join("|"),
            _ => String::new(),
        };
        out.push(format!("{}#{} {kind} @{x} [{text}] {{{cells}}}", s.name, s.id));
        if let Kind::Group { kids } = &s.kind {
            shapes_sig(kids, out);
        }
    }
}

/// Everything the tests compare: the size, each slide's layout, shapes (kind, position, text),
/// picture count and notes.
fn sig(d: &Deck) -> Vec<String> {
    let mut v = vec![format!("size {}x{}", d.size.0, d.size.1), format!("slides {}", d.slides.len())];
    for (i, s) in d.slides.iter().enumerate() {
        v.push(format!("--- slide {i} layout={:?} readonly={} notes=[{}]", s.link.map(|l| d.layouts[l].part.clone()), s.readonly, s.notes.text));
        shapes_sig(&s.shapes, &mut v);
    }
    v
}

fn pics(shapes: &[Shape]) -> usize {
    shapes.iter().map(|s| matches!(s.kind, Kind::Pic { .. }) as usize + if let Kind::Group { kids } = &s.kind { pics(kids) } else { 0 }).sum()
}

fn tags(e: &El, m: &mut BTreeMap<String, usize>) {
    *m.entry(e.name.clone()).or_default() += 1;
    for c in e.els() {
        tags(c, m);
    }
}

fn zip_parts(bytes: &[u8]) -> Vec<(String, Vec<u8>)> {
    pptx::read_zip(bytes).unwrap()
}

#[test]
fn there_are_fifteen_decks() {
    assert!(fixtures().len() >= 15, "only {} decks", fixtures().len());
}

/// Unedited: the file is written back with every part byte for byte.
#[test]
fn unedited_deck_keeps_every_part() {
    for f in fixtures() {
        let bytes = std::fs::read(&f).unwrap();
        let d = pptx::open(&bytes).unwrap_or_else(|e| panic!("{}: {e}", f.display()));
        let out = write::save(&d).unwrap_or_else(|e| panic!("{}: {e}", f.display()));
        let (a, b) = (zip_parts(&bytes), zip_parts(&out));
        for (n, v) in &a {
            let w = b.iter().find(|(m, _)| m == n).unwrap_or_else(|| panic!("{}: part {n} lost", f.display()));
            // [Content_Types].xml may gain a Default for an image type; nothing else changes.
            if n != "[Content_Types].xml" {
                assert!(&w.1 == v, "{}: part {n} changed", f.display());
            }
        }
        assert_eq!(a.len(), b.len(), "{}: parts added", f.display());
    }
}

/// Every slide reserialised from the model: text, shape positions (to 1 EMU), picture count,
/// notes and layouts are the same after reading it again, and no XML element is lost.
#[test]
fn reserialised_deck_reads_back_the_same() {
    for f in fixtures() {
        let bytes = std::fs::read(&f).unwrap();
        let mut d = pptx::open(&bytes).unwrap();
        let before = sig(&d);
        let pics_before: usize = d.slides.iter().map(|s| pics(&s.shapes)).sum();
        for s in d.slides.iter_mut().chain(d.layouts.iter_mut()).chain(d.masters.iter_mut()) {
            if !s.readonly {
                s.dirty = true;
            }
        }
        let out = write::save(&d).unwrap_or_else(|e| panic!("{}: {e}", f.display()));
        let d2 = pptx::open(&out).unwrap_or_else(|e| panic!("{}: reading back: {e}", f.display()));
        assert_eq!(before, sig(&d2), "{}", f.display());
        assert_eq!(pics_before, d2.slides.iter().map(|s| pics(&s.shapes)).sum::<usize>(), "{}", f.display());
        // XML fidelity: the same elements in every slide.
        for s in &d.slides {
            if s.readonly {
                continue;
            }
            let orig = xml::parse(s.orig.as_ref().unwrap()).unwrap();
            let now = zip_parts(&out).into_iter().find(|(n, _)| *n == s.part).map(|(_, b)| xml::parse(&b).unwrap()).unwrap();
            let (mut a, mut b) = (BTreeMap::new(), BTreeMap::new());
            tags(&orig, &mut a);
            tags(&now, &mut b);
            assert_eq!(a, b, "{}: {} lost or gained elements", f.display(), s.part);
        }
    }
}

/// An edit changes only what was edited.
#[test]
fn edits_survive_and_the_rest_stays() {
    for f in fixtures() {
        let bytes = std::fs::read(&f).unwrap();
        let mut d = pptx::open(&bytes).unwrap();
        let Some((si, i)) = d.slides.iter().enumerate().find_map(|(si, s)| s.shapes.iter().position(|x| x.text.is_some() && x.xfrm.is_some() && !s.readonly && matches!(x.kind, Kind::Text | Kind::Prst(_))).map(|i| (si, i))) else { continue };
        let before = sig(&d);
        let x = d.slides[si].shapes[i].xfrm.unwrap();
        let moved = Xfrm { x: x.x + 12345, y: x.y + 1, ..x };
        assert!(d.apply(Op::SetXfrm { s: si, i, from: Some(x), to: Some(moved) }));
        let mut t = d.slides[si].shapes[i].text.clone().unwrap();
        t.set_plain("Zażółć gęślą jaźń & <b>");
        let old = d.slides[si].shapes[i].text.clone();
        assert!(d.apply(Op::SetText { s: si, i, from: old, to: Some(t) }));
        let out = write::save(&d).unwrap();
        let d2 = pptx::open(&out).unwrap();
        let n = &d2.slides[si].shapes[i];
        assert_eq!(n.xfrm, Some(moved), "{}", f.display());
        assert_eq!(n.text.as_ref().unwrap().plain(), "Zażółć gęślą jaźń & <b>", "{}", f.display());
        // Undo and save: back to the first signature.
        d.undo();
        d.undo();
        let d3 = pptx::open(&write::save(&d).unwrap()).unwrap();
        assert_eq!(before, sig(&d3), "{}", f.display());
        // Other slides are written untouched.
        for (k, s) in d.slides.iter().enumerate() {
            if k != si {
                let w = zip_parts(&out).into_iter().find(|(n, _)| *n == s.part).unwrap().1;
                assert!(Some(&w) == s.orig.as_ref(), "{}: slide {k} was rewritten", f.display());
            }
        }
    }
}

#[test]
fn a_new_deck_saves_and_opens() {
    let mut d = Deck::blank();
    let id = d.fresh_id();
    d.apply(Op::Insert { s: 0, i: d.slides[0].shapes.len(), shape: Box::new(text_box(id, IN, IN, 3 * IN, IN, "Hello")) });
    let s2 = d.new_slide(1);
    d.apply(Op::InsertSlide { i: 1, slide: Box::new(s2) });
    let out = write::save(&d).unwrap();
    let d2 = pptx::open(&out).unwrap();
    assert_eq!(d2.slides.len(), 2);
    assert_eq!(d2.layouts.len(), 6);
    assert_eq!(d2.themes[0].colors.get("accent1"), Some(&0xFF7A2F));
    assert_eq!(d2.size, WIDE);
    let hello = d2.slides[0].shapes.iter().find(|s| s.text.as_ref().is_some_and(|t| t.plain() == "Hello")).expect("the text box");
    assert_eq!(hello.xfrm, Some(Xfrm::new(IN, IN, 3 * IN, IN)));
    // Placeholders still inherit from the layout and master.
    let ctx = crate::layout::Ctx { deck: &d2, slide: &d2.slides[1] };
    let body = d2.slides[1].shapes.iter().find(|s| s.ph.is_some()).unwrap();
    assert!(ctx.xfrm(body).is_some());
}

#[test]
fn size_change_and_slide_removal_are_written() {
    let mut d = Deck::blank();
    let s2 = d.new_slide(1);
    d.apply(Op::InsertSlide { i: 1, slide: Box::new(s2) });
    let d1 = pptx::open(&write::save(&d).unwrap()).unwrap();
    let mut d = d1;
    d.apply(Op::Size { from: WIDE, to: STANDARD });
    let p = d.slides[1].clone();
    d.apply(Op::RemoveSlide { i: 1, slide: Box::new(p) });
    let d2 = pptx::open(&write::save(&d).unwrap()).unwrap();
    assert_eq!(d2.size, STANDARD);
    assert_eq!(d2.slides.len(), 1);
    // The placeholder of layout 1 scaled with the slide.
    let l = &d2.layouts[0].shapes[0];
    assert_eq!(l.xfrm.unwrap().x, (1524000f64 * 0.75).round() as i64);
}

#[test]
fn notes_on_a_slide_without_a_notes_page_get_one() {
    // A new deck has no notes master: Save adds it, with the notes page.
    let mut d = Deck::blank();
    d.apply(Op::Notes { s: 0, from: String::new(), to: "Say hello".into() });
    let out = write::save(&d).unwrap();
    let parts = zip_parts(&out);
    for want in ["ppt/notesMasters/notesMaster1.xml", "ppt/notesSlides/notesSlide1.xml"] {
        assert!(parts.iter().any(|(k, _)| k == want), "{want} missing");
    }
    let ct = String::from_utf8(parts.iter().find(|(k, _)| k == "[Content_Types].xml").unwrap().1.clone()).unwrap();
    assert!(ct.contains("notesSlide+xml") && ct.contains("notesMaster+xml"));
    assert_eq!(pptx::open(&out).unwrap().slides[0].notes.text, "Say hello");

    // A public deck: the first slide with no notes page gets one; the other parts stay.
    for f in fixtures() {
        let bytes = std::fs::read(&f).unwrap();
        let mut d = pptx::open(&bytes).unwrap();
        let Some(i) = d.slides.iter().position(|s| s.notes.part.is_none() && !s.readonly) else { continue };
        let from = d.slides[i].notes.text.clone();
        d.apply(Op::Notes { s: i, from, to: "added by the test".into() });
        let d2 = pptx::open(&write::save(&d).unwrap()).unwrap();
        assert_eq!(d2.slides[i].notes.text, "added by the test", "{}", f.display());
        assert_eq!(d2.slides.len(), d.slides.len());
        return;
    }
    panic!("no fixture has a slide without notes");
}

#[test]
fn transitions_and_animations_survive_save_and_unknown_ones_are_kept() {
    use crate::anim::{self, Eff, TKind, Trans};
    let mut d = Deck::blank();
    let id = d.slides[0].shapes[0].id;
    let (from, to) = (anim::extras(&d.slides[0].root), anim::with_transition(&d.slides[0].root, Some(Trans { kind: TKind::Wipe, ms: 750 })));
    d.apply(Op::Extras { s: 0, from, to });
    let (from, to) = (anim::extras(&d.slides[0].root), anim::with_steps(&d.slides[0].root, &[vec![(id, Eff::Fade)]]));
    d.apply(Op::Extras { s: 0, from, to });
    let d2 = pptx::open(&write::save(&d).unwrap()).unwrap();
    assert_eq!(anim::read_transition(&d2.slides[0].root).map(|t| t.kind), Some(TKind::Wipe));
    assert_eq!(anim::read_steps(&d2.slides[0].root), vec![vec![(id, Eff::Fade)]]);
    // Undo takes both away again.
    d.undo();
    d.undo();
    let d3 = pptx::open(&write::save(&d).unwrap()).unwrap();
    assert!(anim::read_transition(&d3.slides[0].root).is_none() && anim::read_steps(&d3.slides[0].root).is_empty());

    // Public decks: whatever transition a slide has is still there after an unrelated edit.
    for f in fixtures() {
        let mut d = pptx::open(&std::fs::read(&f).unwrap()).unwrap();
        let before: Vec<usize> = d.slides.iter().map(|s| anim::extras(&s.root).len()).collect();
        let Some(i) = d.slides.iter().position(|s| !s.readonly) else { continue };
        let from = d.slides[i].notes.text.clone();
        d.apply(Op::Notes { s: i, from, to: "x".into() });
        d.slides[i].touch();
        let d2 = pptx::open(&write::save(&d).unwrap()).unwrap();
        let after: Vec<usize> = d2.slides.iter().map(|s| anim::extras(&s.root).len()).collect();
        assert_eq!(before, after, "{}", f.display());
    }
}

#[test]
fn a_pasted_table_and_chart_survive_save_and_open() {
    use crate::chart::{self, CKind};
    let grid = "Month\tSales\tCosts\nJan\t10\t4\nFeb\t25\t9\nMar\t18\t7\n";
    let cells = chart::rows(grid);
    let mut d = Deck::blank();
    let t = d.table_shape(&cells);
    let n = d.slides[0].shapes.len();
    d.apply(Op::Insert { s: 0, i: n, shape: Box::new(t) });
    let mut ch = chart::from_rows(&cells, CKind::Bar).unwrap();
    ch.title = Some("Sales".into());
    let c = d.chart_shape(0, ch.clone());
    d.apply(Op::Insert { s: 0, i: n + 1, shape: Box::new(c) });
    let out = write::save(&d).unwrap();
    let parts = zip_parts(&out);
    assert!(parts.iter().any(|(k, _)| k == "ppt/charts/chart1.xml"));
    let ct = String::from_utf8(parts.iter().find(|(k, _)| k == "[Content_Types].xml").unwrap().1.clone()).unwrap();
    assert!(ct.contains("drawingml.chart+xml"));
    let d2 = pptx::open(&out).unwrap();
    let shapes = &d2.slides[0].shapes;
    match &shapes[n].kind {
        Kind::Table(t) => assert_eq!((t.rows.len(), t.cols.len(), t.rows[2][1].as_ref().unwrap().plain()), (4, 3, "25".to_string())),
        k => panic!("not a table: {k:?}"),
    }
    match &shapes[n + 1].kind {
        Kind::Chart(Some(c)) => assert_eq!(**c, ch),
        k => panic!("not a chart: {k:?}"),
    }
    // Saved again, unchanged, it still holds them.
    let d3 = pptx::open(&write::save(&d2).unwrap()).unwrap();
    assert!(matches!(d3.slides[0].shapes[n + 1].kind, Kind::Chart(Some(_))));
    // And they draw: the chart's bars are not the slide background.
    let mut r = crate::render::Renderer::new();
    let pm = r.slide(&d3, 0, 800, &crate::render::Opts::default());
    let mut colours = std::collections::HashSet::new();
    for px in pm.pixels() {
        colours.insert((px.red(), px.green(), px.blue()));
    }
    assert!(colours.len() > 20, "{} colours", colours.len());
    let _ = std::fs::write("/tmp/t66.png", pm.encode_png().unwrap());
}

#[test]
fn undoing_a_chart_insert_leaves_no_chart_part_in_the_file() {
    use crate::chart::{self, CKind};
    let ch = chart::from_rows(&chart::rows("a\tb\nx\t1\ny\t2"), CKind::Bar).unwrap();
    let mut d = Deck::blank();
    let n = d.slides[0].shapes.len();
    let c = d.chart_shape(0, ch.clone());
    d.apply(Op::Insert { s: 0, i: n, shape: Box::new(c) });
    assert!(zip_parts(&write::save(&d).unwrap()).iter().any(|(k, _)| k == "ppt/charts/chart1.xml"));
    d.undo();
    let parts = zip_parts(&write::save(&d).unwrap());
    assert!(!parts.iter().any(|(k, _)| k.contains("charts/")), "chart part left behind");
    let rels = String::from_utf8(parts.iter().find(|(k, _)| k.ends_with("slides/_rels/slide1.xml.rels")).unwrap().1.clone()).unwrap();
    assert!(!rels.contains("chart"), "{rels}");
    let ct = String::from_utf8(parts.iter().find(|(k, _)| k == "[Content_Types].xml").unwrap().1.clone()).unwrap();
    assert!(!ct.contains("drawingml.chart"));
    // Redo brings the chart back with its part, and the saved file opens with it.
    d.redo();
    let back = pptx::open(&write::save(&d).unwrap()).unwrap();
    assert!(matches!(&back.slides[0].shapes[n].kind, Kind::Chart(Some(c)) if **c == ch));
}
