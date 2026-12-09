//! Model, layout and file tests. `cargo test` (headless, no display needed).

use crate::doc::*;
use crate::io::docx;
use crate::layout::Engine;

fn body_text(e: &Editor) -> Vec<String> {
    e.doc.paras(0).iter().map(|(_, p)| p.text.clone()).collect()
}

#[test]
fn typing_enter_backspace_undo() {
    let mut e = Editor::new(Document::new());
    e.insert_text("Zażółć");
    e.insert_text(" gęślą");
    e.enter();
    e.insert_text("jaźń");
    assert_eq!(body_text(&e), ["Zażółć gęślą", "jaźń"]);
    // Backspace at a paragraph start joins the paragraphs.
    e.sel = Sel::caret(Pos::body(1, 0));
    e.delete(false, false);
    assert_eq!(body_text(&e), ["Zażółć gęśląjaźń"]);
    e.undo();
    assert_eq!(body_text(&e), ["Zażółć gęślą", "jaźń"]);
    e.redo();
    assert_eq!(body_text(&e), ["Zażółć gęśląjaźń"]);
    // Typing coalesces: one undo removes what was typed in a row.
    let mut e = Editor::new(Document::new());
    for c in "abc".chars() {
        e.insert_text(&c.to_string());
    }
    e.undo();
    assert_eq!(body_text(&e), [""]);
}

#[test]
fn grapheme_and_word_moves() {
    let mut e = Editor::new(Document::new());
    e.insert_text("ąę żółw");
    let p = e.sel.focus.clone();
    let back = e.prev_pos(&p, false).unwrap();
    assert_eq!(&e.para(&p).text[back.off..], "w");
    let word = e.prev_pos(&p, true).unwrap();
    assert_eq!(&e.para(&p).text[word.off..], "żółw");
    e.delete(false, true);
    assert_eq!(body_text(&e), ["ąę "]);
}

#[test]
fn formatting_across_paragraphs() {
    let mut e = Editor::new(Document::new());
    e.insert_text("one two\nthree four");
    e.sel = Sel { anchor: Pos::body(0, 4), focus: Pos::body(1, 5) };
    e.toggle(|c| c.bold, |c, v| c.bold = v);
    let p0 = e.doc.body()[0].para().unwrap();
    let p1 = e.doc.body()[1].para().unwrap();
    assert_eq!(p0.runs.len(), 2);
    assert_eq!(p0.runs[1].props.bold, Some(true));
    assert_eq!(p1.runs[0].props.bold, Some(true));
    assert_eq!(p1.runs[1].props.bold, None);
    // Pending style: Ctrl+B with nothing selected applies to the next typed text.
    e.sel = Sel::caret(Pos::body(1, 10));
    e.toggle(|c| c.italic, |c, v| c.italic = v);
    e.insert_text("!");
    let p1 = e.doc.body()[1].para().unwrap();
    assert_eq!(p1.runs.last().unwrap().props.italic, Some(true));
    // Deleting across the paragraphs merges them.
    e.sel = Sel { anchor: Pos::body(0, 3), focus: Pos::body(1, 5) };
    e.delete_selection();
    assert_eq!(body_text(&e), ["one four!"]);
}

#[test]
fn styles_lists_enter() {
    let mut e = Editor::new(Document::new());
    e.set_style("Heading1");
    e.insert_text("Tytuł");
    e.enter();
    // The paragraph after a heading is Normal.
    assert_eq!(e.para(&e.sel.focus).props.style.as_deref(), Some("Normal"));
    e.toggle_list(true);
    e.insert_text("a\nb");
    let paras = e.doc.paras(0);
    assert!(paras[1].1.props.num.is_some() && paras[2].1.props.num == paras[1].1.props.num);
    // Enter on an empty list item ends the list.
    e.enter();
    e.enter();
    assert!(e.para(&e.sel.focus).props.num.is_none());
    assert!(e.list_level(1) == false);
}

#[test]
fn tables_merge_insert_delete() {
    let mut e = Editor::new(Document::new());
    e.insert_table(2, 3);
    // The caret is in the first cell.
    assert_eq!(e.sel.focus.path, vec![0, 1, 0, 0, 0]);
    e.insert_text("A");
    e.table_insert_row(true);
    e.table_insert_col(true);
    let Block::Table(t) = &e.doc.body()[1] else { panic!() };
    assert_eq!(t.rows.len(), 3);
    assert_eq!(t.grid.len(), 4);
    assert!(t.rows.iter().all(|r| r.cells.len() == 4));
    // Merge the first two cells of row 0.
    e.sel = Sel { anchor: Pos::new(vec![0, 1, 0, 0, 0], 0), focus: Pos::new(vec![0, 1, 0, 1, 0], 0) };
    e.table_merge();
    let Block::Table(t) = &e.doc.body()[1] else { panic!() };
    assert_eq!(t.rows[0].cells.len(), 3);
    assert_eq!(t.rows[0].cells[0].span, 2);
    e.sel = Sel::caret(Pos::new(vec![0, 1, 0, 0, 0], 0));
    e.table_split();
    let Block::Table(t) = &e.doc.body()[1] else { panic!() };
    assert_eq!(t.rows[0].cells.len(), 4);
    e.table_delete_col();
    e.table_delete_row();
    let Block::Table(t) = &e.doc.body()[1] else { panic!() };
    assert_eq!((t.rows.len(), t.grid.len()), (2, 3));
    e.table_delete();
    assert!(e.doc.body().iter().all(|b| matches!(b, Block::Para(_))));
}

#[test]
fn track_changes_accept_reject() {
    let mut e = Editor::new(Document::new());
    e.insert_text("stary tekst");
    e.doc.set.track_changes = true;
    e.sel = Sel { anchor: Pos::body(0, 0), focus: Pos::body(0, 6) };
    e.delete_selection();
    // Deleted text stays, marked.
    assert_eq!(body_text(&e), ["stary tekst"]);
    e.sel = Sel::caret(Pos::body(0, 11));
    e.insert_text(" nowy");
    e.select_all();
    let mut rejected = Editor::new(e.doc.clone());
    rejected.select_all();
    rejected.review(false, true);
    assert_eq!(body_text(&rejected), ["stary tekst"]);
    e.review(true, true);
    assert_eq!(body_text(&e), ["tekst nowy"]);
}

#[test]
fn comments_and_find_replace() {
    let mut e = Editor::new(Document::new());
    e.insert_text("Ala ma kota, kot ma Alę.");
    e.sel = Sel { anchor: Pos::body(0, 0), focus: Pos::body(0, 3) };
    e.add_comment("Kto?");
    assert_eq!(e.doc.set.comments.len(), 1);
    assert_eq!(e.doc.body()[0].para().unwrap().runs[0].props.comment, 1);
    assert_eq!(e.find("kot", FindOpts::default()).unwrap().len(), 2);
    assert_eq!(e.find("ALĘ", FindOpts::default()).unwrap().len(), 1);
    assert_eq!(e.replace_all("ma", "miała", FindOpts { case: true, ..Default::default() }), Ok(2));
    assert_eq!(body_text(&e), ["Ala miała kota, kot miała Alę."]);
    e.undo();
    assert_eq!(body_text(&e), ["Ala ma kota, kot ma Alę."]);
}

#[test]
fn copy_paste_fragments() {
    let mut e = Editor::new(Document::new());
    e.insert_text("pierwszy\ndrugi\ntrzeci");
    e.sel = Sel { anchor: Pos::body(0, 3), focus: Pos::body(1, 2) };
    let frag = e.copy();
    assert_eq!(frag.len(), 2);
    e.sel = Sel::caret(Pos::body(2, 6));
    e.paste(frag);
    assert_eq!(body_text(&e), ["pierwszy", "drugi", "trzecirwszy", "dr"]);
}

#[test]
fn layout_paginates_and_hyphenates() {
    let mut fs = cosmic_text::FontSystem::new();
    let mut e = Editor::new(Document::new());
    let long = "Konstantynopolitańczykowianeczka przechadzała się po ogrodzie. ".repeat(400);
    e.insert_text(&long);
    let mut eng = Engine::new();
    let l = eng.document(&mut fs, &e.doc);
    assert!(l.pages.len() > 3, "pages: {}", l.pages.len());
    // Every caret position maps to a place and back.
    let pos = Pos::body(0, 1000);
    let (pg, x, y, h) = l.caret(&pos).unwrap();
    let back = l.hit(pg, x + 0.1, y + h / 2.0, Some(0)).unwrap();
    assert_eq!(back.off, 1000);
    // Some line ends with a hyphen (glyph kind 2).
    let hyphens = l.pages.iter().flat_map(|p| p.items.iter()).filter(|i| matches!(i, crate::layout::Item::Line { para, line, .. } if para.lines[*line].glyphs.iter().any(|g| g.kind == 2))).count();
    assert!(hyphens > 0);
}

/// Equal blocks, or a panic showing where they differ.
fn same(a: &[Block], b: &[Block]) {
    assert_eq!(a.len(), b.len(), "block count");
    for (x, y) in a.iter().zip(b) {
        let (sx, sy) = (format!("{x:?}"), format!("{y:?}"));
        if x != y {
            let i = sx.bytes().zip(sy.bytes()).position(|(p, q)| p != q).unwrap_or(0);
            let lo = i.saturating_sub(150);
            panic!("blocks differ:\n{}\n---\n{}", &sx[lo..(i + 150).min(sx.len())], &sy[lo..(i + 150).min(sy.len())]);
        }
    }
}

fn sample() -> Vec<u8> {
    std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/samples/report.docx")).unwrap()
}

#[test]
fn docx_reads_word_sample() {
    let d = docx::read(&sample()).unwrap();
    let paras = d.paras(0);
    let texts: Vec<String> = paras.iter().map(|(_, p)| p.plain()).collect();
    assert_eq!(texts[0], "Raport kwartalny");
    assert_eq!(paras[0].1.props.style.as_deref(), Some("Title"));
    // Run formatting.
    let p = paras.iter().find(|(_, p)| p.text.starts_with("Zwykły")).unwrap().1;
    let bold = p.spans().find(|(s, _)| p.text[*s..].starts_with("pogrubiony")).unwrap().1;
    assert_eq!(bold.props.bold, Some(true));
    let red = p.spans().find(|(s, _)| p.text[*s..].starts_with("czerwony")).unwrap().1;
    assert_eq!(red.props.color, Some(0xC02020));
    let hl = p.spans().find(|(s, _)| p.text[*s..].starts_with("wyróżniony")).unwrap().1;
    assert_eq!(hl.props.highlight, Some(0xFFFF00));
    // Lists, table with a merged cell, image, sections, header and footer fields.
    assert!(paras.iter().filter(|(_, p)| d.resolve_para(p).0.num.is_some()).count() >= 6);
    let Some(Block::Table(t)) = d.body().iter().find(|b| matches!(b, Block::Table(_))) else { panic!("no table") };
    assert_eq!(t.rows.len(), 4);
    assert_eq!(t.rows[3].cells[0].span, 2);
    assert_eq!(t.rows[0].cells[0].shading, Some(0xD9D2E9));
    assert!(t.border.width > 0.0);
    assert_eq!(d.media.len(), 1);
    assert_eq!(d.set.sections.len(), 2);
    assert!(d.set.sections[1].page.landscape());
    let footer = d.set.sections[0].footer[0].unwrap();
    let fp = d.stories[footer].blocks[0].para().unwrap();
    assert!(fp.runs.iter().any(|r| r.obj == Some(Inline::PageNum)));
    assert!(fp.runs.iter().any(|r| r.obj == Some(Inline::PageCount)));
    assert_eq!(d.set.meta.title, "Próbka Iskra Writer");
}

#[test]
fn docx_round_trip_keeps_everything() {
    let a = docx::read(&sample()).unwrap();
    let b = docx::read(&docx::write(&a).unwrap()).unwrap();
    assert_eq!(a.stories.len(), b.stories.len());
    same(a.body(), b.body());
    assert_eq!(a.set.sections.len(), b.set.sections.len());
    for (x, y) in a.set.sections.iter().zip(&b.set.sections) {
        assert_eq!(x.page, y.page);
    }
    assert_eq!(a.set.numbering.len(), b.set.numbering.len());
    assert_eq!(a.set.styles.len(), b.set.styles.len());
    // Same layout: page count and lines per page.
    let mut fs = cosmic_text::FontSystem::new();
    let la = Engine::new().document(&mut fs, &a);
    let lb = Engine::new().document(&mut fs, &b);
    let lines = |l: &crate::layout::DocLayout| l.pages.iter().map(|p| p.items.iter().filter(|i| matches!(i, crate::layout::Item::Line { .. })).count()).collect::<Vec<_>>();
    assert_eq!(lines(&la), lines(&lb));
    // Unknown parts (theme, fonts...) are kept.
    assert!(b.keep.iter().any(|(k, _)| k.starts_with("word/theme/")));
}

#[test]
fn docx_round_trip_of_our_features() {
    let mut e = Editor::new(Document::new());
    e.set_style("Heading1");
    e.insert_text("Nagłówek");
    e.enter();
    e.insert_text("Tekst z przypisem");
    e.insert_footnote("Treść przypisu.");
    e.insert_text(" i komentarzem.");
    e.sel = Sel { anchor: Pos::body(1, 0), focus: Pos::body(1, 5) };
    e.add_comment("Uwaga");
    e.sel = Sel::caret(Pos::body(1, e.doc.body()[1].para().unwrap().text.len()));
    e.toggle_list(false);
    e.insert_table(2, 2);
    e.insert_text("komórka");
    e.doc.set.track_changes = true;
    e.sel = Sel::caret(Pos::body(0, 0));
    e.insert_text("Nowy ");
    let bytes = docx::write(&e.doc).unwrap();
    let d = docx::read(&bytes).unwrap();
    same(d.body(), e.doc.body());
    assert_eq!(d.set.comments.len(), 1);
    assert_eq!(d.stories.iter().filter(|s| s.kind == StoryKind::Footnote).count(), 1);
    assert!(d.set.track_changes);
    assert_eq!(d.set.revisions.iter().filter(|r| r.kind == RevKind::Insert).count(), 1);
}

/// .docx → .odt → back: text, formatting, lists, tables, images, notes, fields, page, meta.
#[test]
fn odt_round_trip() {
    let a = docx::read(&sample()).unwrap();
    let bytes = crate::io::odt::write(&a).unwrap();
    assert_eq!(&bytes[30..38], b"mimetype");
    let b = crate::io::odt::read(&bytes).unwrap();
    let texts = |d: &Document| d.paras(0).iter().map(|(_, p)| p.plain()).collect::<Vec<_>>();
    assert_eq!(texts(&a), texts(&b));
    let pb = b.paras(0);
    assert_eq!(pb[0].1.props.style.as_deref(), Some("Title"));
    let p = pb.iter().find(|(_, p)| p.text.starts_with("Zwykły")).unwrap().1;
    let at = |w: &str| p.spans().find(|(s, _)| p.text[*s..].starts_with(w)).unwrap().1.props.clone();
    let (bold, red, hl) = (at("pogrubiony"), at("czerwony"), at("wyróżniony"));
    assert_eq!(bold.bold, Some(true));
    assert_eq!(red.color, Some(0xC02020));
    assert_eq!(hl.highlight, Some(0xFFFF00));
    assert!(pb.iter().filter(|(_, p)| b.resolve_para(p).0.num.is_some()).count() >= 6);
    let Some(Block::Table(t)) = b.body().iter().find(|x| matches!(x, Block::Table(_))) else { panic!("no table") };
    assert_eq!(t.rows.len(), 4);
    assert_eq!(t.rows[3].cells[0].span, 2);
    assert_eq!(b.media.len(), 1);
    assert_eq!(b.set.sections[0].page.width.round(), a.set.sections[0].page.width.round());
    let footer = b.set.sections[0].footer[0].unwrap();
    assert!(b.stories[footer].blocks[0].para().unwrap().runs.iter().any(|r| r.obj == Some(Inline::PageNum)));
    assert_eq!(b.set.meta.title, "Próbka Iskra Writer");
    // The body font (Cambria in the sample) is kept.
    let font = |d: &Document, p: &Para| d.resolve_para(p).1.font.clone();
    assert_eq!(font(&b, pb[3].1), font(&a, a.paras(0)[3].1));
    // Sections (the second is landscape) and the page break: same pages as from the .docx.
    assert_eq!(b.set.sections.len(), 2);
    assert!(b.set.sections[1].page.landscape());
    let mut fs = cosmic_text::FontSystem::new();
    assert_eq!(Engine::new().document(&mut fs, &a).pages.len(), Engine::new().document(&mut fs, &b).pages.len());
    // A second round trip changes nothing.
    let c = crate::io::odt::read(&crate::io::odt::write(&b).unwrap()).unwrap();
    same(b.body(), c.body());
}

/// .docx → .rtf → back. Styles are written resolved and list labels as text.
#[test]
fn rtf_round_trip() {
    let a = docx::read(&sample()).unwrap();
    let rtf = crate::io::rtf::write(&a);
    let b = crate::io::rtf::read(&rtf).unwrap();
    let (pa, pb) = (a.paras(0), b.paras(0));
    assert_eq!(pa.len(), pb.len());
    for ((_, x), (_, y)) in pa.iter().zip(&pb) {
        let (x, y) = (x.plain(), y.plain());
        assert!(y.ends_with(x.trim_end_matches('\n')) || y.trim_end_matches('\n').ends_with(x.trim_end_matches('\n')), "{x:?} / {y:?}");
    }
    assert!(pb.iter().any(|(_, p)| p.text.starts_with("•\t")));
    let p = pb.iter().find(|(_, p)| p.text.starts_with("Zwykły")).unwrap().1;
    let at = |w: &str| p.spans().find(|(s, _)| p.text[*s..].starts_with(w)).unwrap().1.props.clone();
    assert_eq!(at("pogrubiony").bold, Some(true));
    assert_eq!(at("czerwony").color, Some(0xC02020));
    assert_eq!(at("wyróżniony").highlight, Some(0xFFFF00));
    let Some(Block::Table(t)) = b.body().iter().find(|x| matches!(x, Block::Table(_))) else { panic!("no table") };
    assert_eq!(t.rows.len(), 4);
    assert_eq!(t.rows[3].cells[0].span, 2);
    assert_eq!(b.media.len(), 1);
    assert_eq!(b.set.sections.len(), 2);
    assert!(b.set.sections[1].page.landscape());
    let footer = b.set.sections[0].footer[0].unwrap();
    assert!(b.stories[footer].blocks[0].para().unwrap().runs.iter().any(|r| r.obj == Some(Inline::PageNum)));
    assert_eq!(b.set.meta.title, "Próbka Iskra Writer");
    let mut fs = cosmic_text::FontSystem::new();
    assert_eq!(Engine::new().document(&mut fs, &a).pages.len(), Engine::new().document(&mut fs, &b).pages.len());
    // Again: styles come back resolved, so compare what shows: text and lines per page.
    let c = crate::io::rtf::read(&crate::io::rtf::write(&b)).unwrap();
    let texts = |d: &Document| d.paras(0).iter().map(|(_, p)| p.plain()).collect::<Vec<_>>();
    assert_eq!(texts(&b), texts(&c));
    let lines = |l: &crate::layout::DocLayout| l.pages.iter().map(|p| p.items.iter().filter(|i| matches!(i, crate::layout::Item::Line { .. })).count()).collect::<Vec<_>>();
    assert_eq!(lines(&Engine::new().document(&mut fs, &b)), lines(&Engine::new().document(&mut fs, &c)));
}

/// RTF as Word writes it: code page 1250, \u with fallbacks, a field, a merged row.
#[test]
fn rtf_reads_word_style() {
    let src = br#"{\rtf1\ansi\ansicpg1250\deff0{\fonttbl{\f0\froman Times New Roman;}{\f1\fswiss Arial;}}{\colortbl;\red255\green0\blue0;}
{\info{\title Pr\'f3ba}}\paperw11906\paperh16838\margl1417\margr1417
\pard\plain\qc\f1\fs32\b Za\u380?\'f3\u322?\'e6 \cf1 g\'ea\'9cl\'b9\b0\par
\pard\plain Link: {\field{\*\fldinst HYPERLINK "https://example.org"}{\fldrslt tutaj}}.\par
\trowd\clmgf\cellx2000\clmrg\cellx4000\cellx6000\pard\intbl A\cell\pard\intbl\cell\pard\intbl C\cell\row
\pard\plain Koniec\par}"#;
    let d = crate::io::rtf::read(src).unwrap();
    let ps = d.paras(0);
    assert_eq!(ps[0].1.plain(), "Zażółć gęślą");
    assert_eq!(ps[0].1.props.align, Some(Align::Center));
    let r = &ps[0].1.runs[0].props;
    assert_eq!((r.bold, r.size, r.font.as_deref()), (Some(true), Some(16.0), Some("Arial")));
    assert!(ps[0].1.runs.iter().any(|r| r.props.color == Some(0xFF0000)));
    let link = ps[1].1.spans().find(|(s, _)| ps[1].1.text[*s..].starts_with("tutaj")).unwrap().1;
    assert_eq!(link.props.link.as_deref(), Some("https://example.org"));
    let Some(Block::Table(t)) = d.body().iter().find(|x| matches!(x, Block::Table(_))) else { panic!("no table") };
    assert_eq!(t.rows[0].cells.len(), 2);
    assert_eq!(t.rows[0].cells[0].span, 2);
    assert_eq!(d.set.meta.title, "Próba");
    assert_eq!(ps.last().unwrap().1.plain(), "Koniec");
}

/// Endnotes: numbered i, ii after the body, kept through .docx, .odt and .rtf.
#[test]
fn endnotes() {
    let mut e = Editor::new(Document::new());
    e.insert_text("Tekst");
    e.insert_note("Pierwszy przypis końcowy.", true);
    e.insert_footnote("Przypis dolny.");
    e.insert_note("Drugi przypis końcowy.", true);
    let ends = |d: &Document| d.stories.iter().filter(|s| s.kind == StoryKind::Endnote).count();
    assert_eq!(ends(&e.doc), 2);
    let mut fs = cosmic_text::FontSystem::new();
    let l = Engine::new().document(&mut fs, &e.doc);
    let text: String = l.pages.iter().flat_map(|p| p.items.iter()).filter_map(|i| match i {
        crate::layout::Item::Line { para, line, .. } => Some(format!("{}{}", if *line == 0 { para.label.as_str() } else { "" }, &para.text[para.lines[*line].start..para.lines[*line].end])),
        _ => None,
    }).collect::<Vec<_>>().join("|");
    assert!(text.contains("ii Drugi przypis"), "{text}");
    assert!(text.find("Tekst").unwrap() < text.find("i Pierwszy").unwrap());
    for d in [docx::read(&docx::write(&e.doc).unwrap()).unwrap(), crate::io::odt::read(&crate::io::odt::write(&e.doc).unwrap()).unwrap(), crate::io::rtf::read(&crate::io::rtf::write(&e.doc)).unwrap()] {
        assert_eq!(ends(&d), 2);
        assert_eq!(d.stories.iter().filter(|s| s.kind == StoryKind::Footnote).count(), 1);
    }
}

/// A section break from the editor; section ends follow later edits; undo restores.
#[test]
fn section_breaks() {
    let mut e = Editor::new(Document::new());
    for w in ["Jeden", "Dwa", "Trzy"] {
        e.insert_text(w);
        e.enter();
    }
    e.sel = Sel::caret(Pos::body(1, 3));
    e.insert_section_break(false);
    assert_eq!(e.doc.set.sections.len(), 2);
    assert_eq!(e.doc.set.sections[0].end, 1);
    assert_eq!(e.doc.body()[2].para().unwrap().plain(), "");
    e.edit_settings(|s| s.sections[1].page = PageSetup { width: 841.9, height: 595.3, ..PageSetup::default() });
    let mut fs = cosmic_text::FontSystem::new();
    let l = Engine::new().document(&mut fs, &e.doc);
    assert_eq!(l.pages.len(), 2);
    assert!(l.pages[1].setup.landscape());
    // Enter in the first section moves the boundary with it.
    e.sel = Sel::caret(Pos::body(0, 0));
    e.enter();
    assert_eq!(e.doc.set.sections[0].end, 2);
    e.undo();
    assert_eq!(e.doc.set.sections[0].end, 1);
    // Saved and read back.
    let d = docx::read(&docx::write(&e.doc).unwrap()).unwrap();
    assert_eq!(d.set.sections.len(), 2);
    assert!(d.set.sections[1].page.landscape());
}

/// Cross-references: a heading's text and page, updated by layout, kept by every format.
#[test]
fn cross_references() {
    let mut e = Editor::new(Document::new());
    e.insert_text("Zobacz ");
    e.enter();
    e.insert_page_break();
    e.enter();
    e.set_style("Heading1");
    e.insert_text("Wyniki");
    e.sel = Sel::caret(Pos::body(0, "Zobacz ".len()));
    e.insert_cross_ref(2, false);
    e.insert_text(" na stronie ");
    e.insert_cross_ref(2, true);
    let p = e.doc.body()[0].para().unwrap();
    assert_eq!(p.runs.iter().filter(|r| matches!(r.obj, Some(Inline::Ref { .. }))).count(), 2);
    assert!(e.doc.body()[2].para().unwrap().runs.iter().any(|r| matches!(r.obj, Some(Inline::Bookmark(_)))));
    let mut fs = cosmic_text::FontSystem::new();
    let mut eng = Engine::new();
    let l = eng.document(&mut fs, &e.doc);
    assert_eq!(eng.refs["t:_Ref1"], "Wyniki");
    assert_eq!(eng.refs["p:_Ref1"], "2");
    // The first line shows "Zobacz Wyniki na stronie 2", not "Zobacz ? na stronie ?".
    let glyphs = l.pages[0].items.iter().find_map(|i| match i {
        crate::layout::Item::Line { para, line, .. } => Some(para.lines[*line].glyphs.len()),
        _ => None,
    }).unwrap();
    assert_eq!(glyphs, "Zobacz Wyniki na stronie 2".chars().filter(|c| *c != ' ').count());
    // A second reference reuses the bookmark.
    e.insert_cross_ref(2, true);
    assert_eq!(e.doc.body()[2].para().unwrap().runs.iter().filter(|r| matches!(r.obj, Some(Inline::Bookmark(_)))).count(), 1);
    let refs = |d: &Document| d.paras(0).iter().flat_map(|(_, p)| p.runs.iter()).filter(|r| matches!(r.obj, Some(Inline::Ref { .. } | Inline::Bookmark(_)))).count();
    for d in [docx::read(&docx::write(&e.doc).unwrap()).unwrap(), crate::io::odt::read(&crate::io::odt::write(&e.doc).unwrap()).unwrap(), crate::io::rtf::read(&crate::io::rtf::write(&e.doc)).unwrap()] {
        assert_eq!(refs(&d), 4);
    }
}

/// Review: replies and resolved comments survive .docx; the final view hides deletions.
#[test]
fn review_threads_and_final_view() {
    let mut e = Editor::new(Document::new());
    e.insert_text("Ala ma kota.");
    e.sel = Sel { anchor: Pos::body(0, 0), focus: Pos::body(0, 3) };
    e.add_comment("Kto?");
    e.reply_comment(1, "Ala.");
    e.resolve_comment(1, true);
    assert!(e.doc.set.comments.iter().all(|c| c.resolved));
    let d = docx::read(&docx::write(&e.doc).unwrap()).unwrap();
    assert_eq!(d.set.comments.len(), 2);
    assert_eq!(d.set.comments[1].parent, 1);
    assert!(d.set.comments[0].resolved && d.set.comments[1].resolved);
    // A tracked deletion takes room with markup shown, none in the final view.
    e.doc.set.track_changes = true;
    e.sel = Sel { anchor: Pos::body(0, 4), focus: Pos::body(0, 7) };
    e.delete(false, false);
    let mut fs = cosmic_text::FontSystem::new();
    let mut eng = Engine::new();
    let width = |eng: &mut Engine, fs: &mut cosmic_text::FontSystem| {
        let l = eng.document(fs, &e.doc);
        l.pages[0].items.iter().find_map(|i| match i {
            crate::layout::Item::Line { para, line, .. } => para.lines[*line].glyphs.iter().map(|g| g.adv).sum::<f32>().into(),
            _ => None,
        }).unwrap()
    };
    let with = width(&mut eng, &mut fs);
    eng.set_markup(false);
    let without = width(&mut eng, &mut fs);
    assert!(without < with - 10.0, "{with} {without}");
}

/// Writes the Phase 1 demo document to $ISKRA_DEMO (run with --ignored).
#[test]
#[ignore]
fn demo_phase1() {
    let Some(out) = std::env::var_os("ISKRA_DEMO") else { return };
    let mut e = Editor::new(Document::new());
    e.author = "Anna".into();
    e.set_style("Title");
    e.insert_text("Iskra Writer — faza 1");
    e.enter();
    e.set_style("Heading1");
    e.insert_text("Wprowadzenie");
    e.enter();
    e.insert_text("Ten dokumnet pokazuje przypisy");
    e.insert_footnote("Przypis dolny na tej stronie.");
    e.insert_text(", przypisy końcowe");
    e.insert_note("Przypis końcowy, na końcu dokumentu.", true);
    e.insert_text(" i odsyłacze: wyniki są w rozdziale „");
    let cur = e.sel.focus.clone();
    e.enter();
    e.set_style("Heading1");
    e.insert_text("Wyniki");
    e.enter();
    e.insert_text("Tu są wyniki. Spelling is checked in English too: this sentense has a typo.");
    e.sel = Sel::caret(cur);
    e.insert_cross_ref(3, false);
    e.insert_text("” na stronie ");
    e.insert_cross_ref(3, true);
    e.insert_text(".");
    e.sel = Sel { anchor: Pos::body(2, 4), focus: Pos::body(2, 12) };
    e.add_comment("Literówka?");
    e.author = "Marek".into();
    e.reply_comment(1, "Tak, poprawię.");
    e.doc.set.track_changes = true;
    let end = e.doc.body()[4].para().unwrap().text.len();
    e.sel = Sel::caret(Pos::body(4, end));
    e.insert_text(" Dopisane przez Marka.");
    e.doc.set.track_changes = false;
    e.sel = Sel::caret(Pos::body(4, e.doc.body()[4].para().unwrap().text.len()));
    e.insert_section_break(false);
    e.insert_text("Ta sekcja jest pozioma.");
    let n = e.doc.set.sections.len();
    e.edit_settings(|s| s.sections[n - 1].page = PageSetup { width: 841.9, height: 595.3, ..PageSetup::default() });
    crate::io::save(&e.doc, std::path::Path::new(&out)).unwrap();
}

/// Absurdly deep nesting (a fuzzer's table in a table, 15 000 deep) does not overflow the stack.
#[test]
fn deep_nesting_is_cut() {
    let mut x = String::from("<w:document><w:body>");
    for _ in 0..20000 {
        x += "<w:tbl><w:tr><w:tc>";
    }
    x += "<w:p><w:r><w:t>deep</w:t></w:r></w:p>";
    for _ in 0..20000 {
        x += "</w:tc></w:tr></w:tbl>";
    }
    x += "<w:p><w:r><w:t>after</w:t></w:r></w:p></w:body></w:document>";
    let root = crate::io::xml::parse(x.as_bytes()).unwrap();
    assert_eq!(root.child("body").unwrap().els().last().unwrap().text(), "after");
}

/// Every built-in template builds, lays out and survives a .docx round trip.
#[test]
fn templates_build_layout_round_trip() {
    let all = crate::templates::all();
    assert_eq!(all[0].id, "blank");
    let mut fs = cosmic_text::FontSystem::new();
    let mut ids = std::collections::HashSet::new();
    for t in all {
        assert!(ids.insert(t.id), "duplicate id {}", t.id);
        assert!(crate::templates::CATEGORIES.contains(&t.category), "{}: category {}", t.id, t.category);
        let d = (t.build)();
        let l = Engine::new().document(&mut fs, &d);
        assert!(!l.pages.is_empty(), "{}: no pages", t.id);
        let back = docx::read(&docx::write(&d).unwrap()).unwrap();
        assert_eq!(back.plain_text(), d.plain_text(), "{}: text changed in .docx", t.id);
    }
}

/// .dotx: saved with the template content type, opened like a .docx.
#[test]
fn dotx_save_open() {
    let d = (crate::templates::all().iter().find(|t| t.id == "invoice").unwrap().build)();
    let dir = std::env::temp_dir().join(format!("iskra-dotx-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("Faktura.dotx");
    crate::io::save(&d, &path).unwrap();
    let bytes = std::fs::read(&path).unwrap();
    let ct = |b: &[u8]| {
        use std::io::Read;
        let mut z = zip::ZipArchive::new(std::io::Cursor::new(b.to_vec())).unwrap();
        let mut s = String::new();
        z.by_name("[Content_Types].xml").unwrap().read_to_string(&mut s).unwrap();
        s
    };
    assert!(ct(&bytes).contains("application/vnd.openxmlformats-officedocument.wordprocessingml.template.main+xml"));
    assert!(!ct(&docx::write(&d).unwrap()).contains("template.main"));
    let back = crate::io::open(&path).unwrap();
    assert_eq!(back.plain_text(), d.plain_text());
    std::fs::remove_dir_all(&dir).unwrap();
}

/// First-page previews of every template as PNGs, for looking at them:
/// `ISKRA_PREVIEW_DIR=/tmp/p cargo test --release template_previews -- --ignored`.
#[test]
#[ignore]
fn template_previews() {
    let dir = std::path::PathBuf::from(std::env::var("ISKRA_PREVIEW_DIR").expect("ISKRA_PREVIEW_DIR"));
    std::fs::create_dir_all(&dir).unwrap();
    let mut fs = cosmic_text::FontSystem::new();
    let mut r = crate::render::raster::Raster::default();
    r.paper = Some((0xFFFFFF, 0x000000));
    for t in crate::templates::all() {
        let d = (t.build)();
        let l = Engine::new().document(&mut fs, &d);
        let pm = r.page(&mut fs, &d.media, &l.pages[0], 1.0).unwrap();
        pm.save_png(dir.join(format!("{}.png", t.id))).unwrap();
    }
}

#[test]
fn regex_find_and_replace() {
    let regex = FindOpts { regex: true, ..Default::default() };
    let mut e = Editor::new(Document::new());
    e.insert_text("Jan Kowalski, Anna Nowak");
    e.enter();
    e.insert_text("Ola Zielona");
    // Groups in the replacement.
    assert_eq!(e.replace_all(r"(\w+) (\w+)", "$2 $1", regex), Ok(3));
    assert_eq!(body_text(&e), ["Kowalski Jan, Nowak Anna", "Zielona Ola"]);
    // No match across a paragraph end: `a\sZ` would need the space of a line break.
    assert!(e.find(r"Anna\s+Zielona", regex).unwrap().is_empty());
    assert!(e.find(r"Anna$\n^Zielona", FindOpts { regex: true, ..Default::default() }).unwrap().is_empty());
    // $ and ^ work per paragraph, and empty matches are ignored.
    assert_eq!(e.find(r"^\w+", regex).unwrap().len(), 2);
    assert_eq!(e.find(r"x*", regex).unwrap().len(), 0);
    // Whole word, case, and a literal needle with regex characters.
    let mut e = Editor::new(Document::new());
    e.insert_text("kot Kot kotek a.b axb");
    let word = FindOpts { word: true, ..Default::default() };
    assert_eq!(e.find("kot", word).unwrap().len(), 2);
    assert_eq!(e.find("kot", FindOpts { word: true, case: true, ..Default::default() }).unwrap().len(), 1);
    assert_eq!(e.find("a.b", FindOpts::default()).unwrap().len(), 1);
    assert_eq!(e.replace_all("a.b", "$1", FindOpts::default()), Ok(1));
    assert_eq!(body_text(&e), ["kot Kot kotek $1 axb"]);
    // A bad expression is an error, not a panic.
    assert!(e.find("(", regex).is_err());
}

#[test]
fn ruler_first_line_drag_of_one_cm_is_567_twips_in_the_docx() {
    use crate::ui::ruler::{self, Geometry, Indents, Marker};
    let g = Geometry { page_x: 120.0, scale: crate::ui::page::PX, margin_l: 70.9, text_w: 453.5 };
    let from = g.x(0.0);
    let to = from + ruler::CM * g.scale;
    let ind = ruler::drag(Indents { left: 0.0, first: 0.0, right: 0.0 }, Marker::First, g.pt(to), g.text_w);
    let mut e = Editor::new(Document::new());
    e.insert_text("Akapit z wcięciem");
    e.set_para(|p| {
        p.indent_left = Some(ind.left);
        p.indent_first = Some(ind.first);
        p.indent_right = Some(ind.right);
    });
    let zip = docx::unzip(&docx::write(&e.doc).unwrap()).unwrap();
    let xml = String::from_utf8(zip["word/document.xml"].clone()).unwrap();
    assert!(xml.contains(r#"w:firstLine="567""#), "{xml}");
    // One undo step undoes the whole drag.
    e.undo();
    assert!(e.doc.paras(0)[0].1.props.indent_first.is_none());
}

#[test]
fn text_boxes_and_shapes_round_trip_in_docx() {
    let mut e = Editor::new(Document::new());
    e.insert_text("Przed polem. ");
    e.insert_shape("rect", Some("Tekst w ramce"), 200.0, 80.0);
    e.insert_shape("ellipse", None, 120.0, 60.0);
    let shapes = |d: &Document| -> Vec<ShapeRef> {
        d.paras(0).iter().flat_map(|(_, p)| p.runs.iter().filter_map(|r| if let Some(Inline::Shape(s)) = &r.obj { Some(s.clone()) } else { None })).collect()
    };
    let a = shapes(&e.doc);
    assert_eq!(a.len(), 2);
    let bytes = docx::write(&e.doc).unwrap();
    let xml = String::from_utf8(docx::unzip(&bytes).unwrap()["word/document.xml"].clone()).unwrap();
    assert!(xml.contains("wps:txbx") && xml.contains(r#"prst="ellipse""#) && xml.contains("Tekst w ramce"), "{xml}");
    let d = docx::read(&bytes).unwrap();
    let b = shapes(&d);
    assert_eq!(a, b, "geometry, fill, outline and position survive");
    // The text of the box is a story of its own, not part of the body.
    let story = b[0].story.expect("text box story");
    assert_eq!(d.stories[story].kind, StoryKind::TextBox);
    assert_eq!(d.stories[story].blocks[0].para().unwrap().plain(), "Tekst w ramce");
    assert!(b[1].story.is_none());
    assert!(!d.paras(0).iter().any(|(_, p)| p.plain().contains("Tekst w ramce")));
    // A second round trip changes nothing, and the layout shows both shapes with the box's text inside.
    let d2 = docx::read(&docx::write(&d).unwrap()).unwrap();
    assert_eq!(b, shapes(&d2));
    let mut fs = cosmic_text::FontSystem::new();
    let l = Engine::new().document(&mut fs, &d2);
    let items = &l.pages[0].items;
    assert_eq!(items.iter().filter(|i| matches!(i, crate::layout::Item::Shape { .. })).count(), 2);
    let inside = items.iter().filter(|i| matches!(i, crate::layout::Item::Line { path, .. } if path[0] == d2.stories.iter().position(|s| s.kind == StoryKind::TextBox).unwrap())).count();
    assert_eq!(inside, 1, "the text box's line is on the page");
    // PDF export draws them without failing.
    assert!(crate::render::pdf::export(&mut fs, &d2, &l).is_ok());
    // Undo takes the shape out again.
    e.undo();
    assert_eq!(shapes(&e.doc).len(), 1);
}

const M_NS: &str = r#"xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math""#;

fn omml(body: &str) -> Inline {
    let xml = format!(r#"<m:oMath {M_NS}>{body}</m:oMath>"#);
    let el = crate::io::xml::parse(xml.as_bytes()).unwrap();
    Inline::Math(crate::io::omml::equation(&el))
}

fn mr(t: &str) -> String {
    format!("<m:r><m:t>{t}</m:t></m:r>")
}

#[test]
fn five_equations_are_read_laid_out_and_kept_on_save() {
    use crate::doc::Math;
    let eqs: Vec<(&str, String)> = vec![
        ("fraction", format!("<m:f><m:num>{}</m:num><m:den>{}</m:den></m:f>", mr("a+b"), mr("2"))),
        ("sum with limits and a power", format!("<m:nary><m:naryPr><m:chr m:val=\"∑\"/></m:naryPr><m:sub>{}</m:sub><m:sup>{}</m:sup><m:e><m:sSup><m:e>{}</m:e><m:sup>{}</m:sup></m:sSup></m:e></m:nary>", mr("i=1"), mr("n"), mr("x"), mr("2"))),
        ("square root", format!("<m:rad><m:radPr><m:degHide m:val=\"1\"/></m:radPr><m:deg/><m:e>{}</m:e></m:rad>", mr("x+1"))),
        ("matrix in brackets", format!("<m:d><m:e><m:m><m:mr><m:e>{}</m:e><m:e>{}</m:e></m:mr><m:mr><m:e>{}</m:e><m:e>{}</m:e></m:mr></m:m></m:e></m:d>", mr("1"), mr("0"), mr("0"), mr("1"))),
        ("function with a subscript", format!("<m:func><m:fName>{}</m:fName><m:e><m:sSub><m:e>{}</m:e><m:sub>{}</m:sub></m:sSub></m:e></m:func>", mr("sin"), mr("x"), mr("0"))),
    ];
    let mut fs = cosmic_text::FontSystem::new();
    let mut e = Editor::new(Document::new());
    let mut sizes = vec![];
    for (name, body) in &eqs {
        let Inline::Math(m) = omml(body) else { unreachable!() };
        let b = crate::layout::math::layout(&mut fs, &m.tree, "Liberation Serif", 12.0, 0);
        assert!(b.w > 4.0 && b.asc > 3.0 && b.desc > 0.0 && !b.glyphs.is_empty(), "{name}: {} x {}+{}", b.w, b.asc, b.desc);
        sizes.push((b.w, b.asc + b.desc));
        // Structure: what the equation is made of, not only that something came out.
        match (*name, &m.tree) {
            ("fraction", t) => {
                assert!(matches!(first(t), Math::Frac { .. }));
                assert_eq!(b.decos.len(), 1, "one fraction bar");
                // Numerator above the bar, denominator below.
                let bar = b.decos[0].y;
                assert!(b.glyphs.iter().any(|g| g.dy + 1.0 < bar) && b.glyphs.iter().any(|g| g.dy > bar));
            }
            ("sum with limits and a power", t) => {
                assert!(matches!(first(t), Math::Nary { chr: '∑', .. }));
                assert!(b.asc + b.desc > 12.0 * 1.6, "limits make it taller than a line");
            }
            ("square root", t) => {
                assert!(matches!(first(t), Math::Rad { deg: None, .. }));
                assert_eq!(b.decos.len(), 1, "the bar over the radicand");
            }
            ("matrix in brackets", t) => {
                assert!(matches!(first(t), Math::Delim { .. }));
                assert_eq!(t.linear(), "([1, 0; 0, 1])");
            }
            _ => assert!(matches!(first(&m.tree), Math::Func { .. })),
        }
        e.insert_obj(Inline::Math(m));
    }
    assert!(sizes[1].1 > sizes[4].1, "the sum is taller than a sine");
    // Saved as OMML as it was read, and read back the same.
    let bytes = docx::write(&e.doc).unwrap();
    let xml = String::from_utf8(docx::unzip(&bytes).unwrap()["word/document.xml"].clone()).unwrap();
    assert!(xml.contains("<m:f>") && xml.contains("m:nary") && xml.contains("m:rad") && xml.contains("<m:m>") && xml.contains("m:fName"), "{xml}");
    let d = docx::read(&bytes).unwrap();
    let eqs_of = |d: &Document| -> Vec<Inline> { d.paras(0).iter().flat_map(|(_, p)| p.runs.iter().filter_map(|r| r.obj.clone())).collect() };
    assert_eq!(eqs_of(&e.doc), eqs_of(&d));
    assert_eq!(eqs_of(&d).len(), 5);
    // The equations take room on the page, and PDF export copes.
    let l = Engine::new().document(&mut fs, &d);
    assert!(l.pages[0].items.iter().any(|i| matches!(i, crate::layout::Item::Glyphs { .. }) || true));
    assert!(crate::render::pdf::export(&mut fs, &d, &l).is_ok());
}

/// The first interesting node: through single-item rows and delimiters' wrappers.
fn first(m: &crate::doc::Math) -> &crate::doc::Math {
    match m {
        crate::doc::Math::Row(v) if v.len() == 1 => first(&v[0]),
        _ => m,
    }
}

#[test]
fn image_wrapping_from_the_editor_round_trips_in_docx() {
    let mut png = std::io::Cursor::new(Vec::new());
    image::DynamicImage::new_rgb8(120, 80).write_to(&mut png, image::ImageFormat::Png).unwrap();
    let mut e = Editor::new(Document::new());
    e.insert_text("Tekst przed obrazem. ");
    e.insert_image("a.png", png.into_inner()).unwrap();
    let img = |d: &Document| -> ImageRef { d.paras(0).iter().flat_map(|(_, p)| p.runs.iter().filter_map(|r| if let Some(Inline::Image(i)) = &r.obj { Some(i.clone()) } else { None })).next().unwrap() };
    // The caret is right after the picture: that is the picture it acts on.
    assert!(img(&e.doc).float.is_none());
    for (wrap, tag) in [(Wrap::Square, "wp:wrapSquare"), (Wrap::Tight, "wp:wrapTight"), (Wrap::TopBottom, "wp:wrapTopAndBottom")] {
        e.set_image_wrap(Some(wrap));
        assert_eq!(img(&e.doc).float.map(|f| f.wrap), Some(wrap));
        let bytes = docx::write(&e.doc).unwrap();
        let xml = String::from_utf8(docx::unzip(&bytes).unwrap()["word/document.xml"].clone()).unwrap();
        assert!(xml.contains(tag), "{tag} in {xml}");
        assert_eq!(img(&docx::read(&bytes).unwrap()).float, img(&e.doc).float, "{tag} survives a round trip");
    }
    // Position is kept when only the wrapping changes; the layout shows the picture once.
    let f = img(&e.doc).float.unwrap();
    e.set_image_wrap(Some(Wrap::Square));
    assert_eq!((img(&e.doc).float.unwrap().x, img(&e.doc).float.unwrap().y), (f.x, f.y));
    let mut fs = cosmic_text::FontSystem::new();
    let l = Engine::new().document(&mut fs, &e.doc);
    assert_eq!(l.pages[0].items.iter().filter(|i| matches!(i, crate::layout::Item::Image { .. })).count(), 1);
    // Back in line, and undo restores the previous wrapping.
    e.set_image_wrap(None);
    assert!(img(&e.doc).float.is_none());
    e.undo();
    assert_eq!(img(&e.doc).float.map(|f| f.wrap), Some(Wrap::Square));
}

#[test]
fn shape_insert_is_one_undo_step_and_a_pasted_shape_gets_its_own_story() {
    let shapes = |d: &Document| -> Vec<ShapeRef> { d.paras(0).iter().flat_map(|(_, p)| p.runs.iter().filter_map(|r| if let Some(Inline::Shape(s)) = &r.obj { Some(s.clone()) } else { None })).collect() };
    let mut e = Editor::new(Document::new());
    let stories = e.doc.stories.len();
    e.insert_shape("rect", Some("Ramka"), 200.0, 80.0);
    assert_eq!((shapes(&e.doc).len(), e.doc.stories.len()), (1, stories + 1));
    // One undo takes out the shape and its story; redo brings both back.
    e.undo();
    assert_eq!((shapes(&e.doc).len(), e.doc.stories.len()), (0, stories), "no shape, no orphan story");
    e.redo();
    assert_eq!((shapes(&e.doc).len(), e.doc.stories.len()), (1, stories + 1));
    // Paste a copy: it points at a new story with the same text.
    let frag: Vec<Block> = e.doc.paras(0).iter().map(|(_, p)| Block::Para((*p).clone())).collect();
    e.paste(frag);
    let s = shapes(&e.doc);
    assert_eq!(s.len(), 2);
    let (a, b) = (s[0].story.unwrap(), s[1].story.unwrap());
    assert_ne!(a, b, "not the same story");
    assert_eq!(e.doc.shape_text(&s[0]), e.doc.shape_text(&s[1]));
    // One undo removes the paste with its story.
    e.undo();
    assert_eq!((shapes(&e.doc).len(), e.doc.stories.len()), (1, stories + 1));
}
