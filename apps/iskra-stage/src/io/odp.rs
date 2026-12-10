//! odp (OpenDocument presentation), read only: `content.xml` and `styles.xml` into the same
//! model as pptx. Text frames, pictures, rectangles, ellipses and lines are mapped; the rest
//! of a slide is skipped. The deck shows on the built-in Light look (black text on white).

use super::pptx::read_zip;
use crate::model::*;
use crate::xml::{self, El, Node};
use std::collections::HashMap;

const CM: f64 = 360_000.0;

/// "2.5cm", "1in", "12pt", "10mm", "96px" in EMU.
fn len(s: &str) -> Option<Emu> {
    let s = s.trim();
    let i = s.find(|c: char| c.is_alphabetic() || c == '%')?;
    let v: f64 = s[..i].parse().ok()?;
    let k = match &s[i..] {
        "cm" => CM,
        "mm" => CM / 10.0,
        "in" => 914_400.0,
        "pt" => 12_700.0,
        "px" => 9_525.0,
        _ => return None,
    };
    Some((v * k).round() as Emu)
}

fn colour(s: &str) -> Option<u32> {
    u32::from_str_radix(s.strip_prefix('#')?, 16).ok()
}

#[derive(Default, Clone)]
struct Style {
    fill: Option<u32>,
    no_fill: bool,
    stroke: Option<u32>,
    stroke_w: Option<Emu>,
    size_pt: Option<f32>,
    bold: bool,
    italic: bool,
    color: Option<u32>,
    align: Option<String>,
}

fn read_styles(root: &El, out: &mut HashMap<String, Style>) {
    let mut all = Vec::new();
    root.find_all("style", &mut all);
    for s in all {
        let Some(name) = s.qattr("style:name") else { continue };
        let mut st = out.get(name).cloned().unwrap_or_default();
        if let Some(p) = s.child("graphic-properties") {
            match p.qattr("draw:fill") {
                Some("none") => st.no_fill = true,
                Some(_) => st.fill = p.qattr("draw:fill-color").and_then(colour).or(st.fill),
                None => {}
            }
            if p.qattr("draw:stroke") != Some("none") {
                st.stroke = p.qattr("svg:stroke-color").and_then(colour).or(st.stroke);
                st.stroke_w = p.qattr("svg:stroke-width").and_then(len).or(st.stroke_w);
            } else {
                st.stroke = None;
            }
        }
        if let Some(t) = s.child("text-properties") {
            st.size_pt = t.qattr("fo:font-size").and_then(|v| v.trim_end_matches("pt").parse().ok()).or(st.size_pt);
            st.bold |= t.qattr("fo:font-weight") == Some("bold");
            st.italic |= t.qattr("fo:font-style") == Some("italic");
            st.color = t.qattr("fo:color").and_then(colour).or(st.color);
        }
        if let Some(p) = s.child("paragraph-properties") {
            st.align = p.qattr("fo:text-align").map(String::from).or(st.align);
        }
        out.insert(name.to_string(), st);
    }
}

fn rpr(st: &Style, base: &Style) -> El {
    let mut e = El { name: "a:rPr".into(), attrs: vec![("lang".into(), "en-US".into())], kids: vec![] };
    let size = st.size_pt.or(base.size_pt);
    if let Some(s) = size {
        e.attrs.push(("sz".into(), format!("{}", (s * 100.0).round() as i64)));
    }
    if st.bold || base.bold {
        e.attrs.push(("b".into(), "1".into()));
    }
    if st.italic || base.italic {
        e.attrs.push(("i".into(), "1".into()));
    }
    if let Some(c) = st.color.or(base.color) {
        e.kids.push(Node::El(El { name: "a:solidFill".into(), attrs: vec![], kids: vec![Node::El(El { name: "a:srgbClr".into(), attrs: vec![("val".into(), format!("{c:06X}"))], kids: vec![] })] }));
    }
    e
}

fn paragraphs(el: &El, styles: &HashMap<String, Style>, frame: &Style) -> Vec<Para> {
    let mut out = Vec::new();
    fn walk(e: &El, styles: &HashMap<String, Style>, frame: &Style, level: usize, out: &mut Vec<Para>) {
        for c in e.els() {
            match c.tag() {
                "p" | "h" => {
                    let pst = c.qattr("text:style-name").and_then(|n| styles.get(n)).cloned().unwrap_or_default();
                    let base = Style { size_pt: pst.size_pt.or(frame.size_pt), color: pst.color.or(frame.color), bold: pst.bold || frame.bold, italic: pst.italic || frame.italic, ..Default::default() };
                    let mut runs = Vec::new();
                    collect_runs(c, styles, &base, &mut runs);
                    let mut ppr = El { name: "a:pPr".into(), attrs: vec![], kids: vec![] };
                    if level > 0 {
                        ppr.attrs.push(("lvl".into(), (level - 1).to_string()));
                        ppr.attrs.push(("marL".into(), (level as i64 * 342_900).to_string()));
                        ppr.attrs.push(("indent".into(), "-228600".into()));
                        ppr.kids.push(Node::El(El { name: "a:buChar".into(), attrs: vec![("char".into(), "•".into())], kids: vec![] }));
                    }
                    match pst.align.as_deref() {
                        Some("center") => ppr.attrs.push(("algn".into(), "ctr".into())),
                        Some("end" | "right") => ppr.attrs.push(("algn".into(), "r".into())),
                        _ => {}
                    }
                    out.push(Para { ppr: Some(ppr), runs, end: None });
                }
                "list" | "list-item" => walk(c, styles, frame, level + (c.tag() == "list") as usize, out),
                _ => {}
            }
        }
    }
    walk(el, styles, frame, 0, &mut out);
    if out.is_empty() {
        out.push(Para::default());
    }
    out
}

fn collect_runs(e: &El, styles: &HashMap<String, Style>, base: &Style, runs: &mut Vec<Run>) {
    for n in &e.kids {
        match n {
            Node::Text(t) => runs.push(Run { kind: RunKind::Text, rpr: Some(rpr(&Style::default(), base)), text: t.clone(), raw: None }),
            Node::El(c) => match c.tag() {
                "span" => {
                    let st = c.qattr("text:style-name").and_then(|n| styles.get(n)).cloned().unwrap_or_default();
                    let b = Style { size_pt: st.size_pt.or(base.size_pt), color: st.color.or(base.color), bold: st.bold || base.bold, italic: st.italic || base.italic, ..Default::default() };
                    collect_runs(c, styles, &b, runs);
                }
                "line-break" => runs.push(Run { kind: RunKind::Break, rpr: None, text: String::new(), raw: None }),
                "s" => runs.push(Run { kind: RunKind::Text, rpr: Some(rpr(&Style::default(), base)), text: " ".repeat(c.qattr("text:c").and_then(|v| v.parse().ok()).unwrap_or(1)), raw: None }),
                "tab" => runs.push(Run { kind: RunKind::Text, rpr: Some(rpr(&Style::default(), base)), text: "\t".into(), raw: None }),
                _ => collect_runs(c, styles, base, runs),
            },
        }
    }
}

fn sp_raw(id: u32, name: &str, prst: &str, st: &Style) -> El {
    let e = |n: &str, a: Vec<(&str, String)>, k: Vec<El>| El { name: n.into(), attrs: a.into_iter().map(|(k, v)| (k.to_string(), v)).collect(), kids: k.into_iter().map(Node::El).collect() };
    let clr = |c: u32| e("a:solidFill", vec![], vec![e("a:srgbClr", vec![("val", format!("{c:06X}"))], vec![])]);
    let mut sp = vec![e("a:prstGeom", vec![("prst", prst.into())], vec![e("a:avLst", vec![], vec![])])];
    match (st.fill, st.no_fill) {
        (Some(c), false) => sp.push(clr(c)),
        _ => sp.push(e("a:noFill", vec![], vec![])),
    }
    match st.stroke {
        Some(c) => sp.push(e("a:ln", vec![("w", st.stroke_w.unwrap_or(12700).to_string())], vec![clr(c)])),
        None => sp.push(e("a:ln", vec![], vec![e("a:noFill", vec![], vec![])])),
    }
    e("p:sp", vec![], vec![e("p:nvSpPr", vec![], vec![e("p:cNvPr", vec![("id", id.to_string()), ("name", name.into())], vec![]), e("p:cNvSpPr", vec![], vec![]), e("p:nvPr", vec![], vec![])]), e("p:spPr", vec![], sp)])
}

pub fn open(bytes: &[u8]) -> Result<Deck, String> {
    let parts = read_zip(bytes)?;
    let get = |n: &str| parts.iter().find(|(k, _)| k == n).map(|(_, v)| v);
    if get("mimetype").is_some_and(|m| !m.starts_with(b"application/vnd.oasis.opendocument.presentation")) {
        return Err("not an OpenDocument presentation".into());
    }
    let content = xml::parse(get("content.xml").ok_or("content.xml is missing")?)?;
    let mut styles: HashMap<String, Style> = HashMap::new();
    let mut page_size = None;
    if let Some(s) = get("styles.xml").and_then(|b| xml::parse(b).ok()) {
        read_styles(&s, &mut styles);
        page_size = s.find("page-layout-properties").and_then(|p| Some((p.qattr("fo:page-width").and_then(len)?, p.qattr("fo:page-height").and_then(len)?)));
    }
    read_styles(&content, &mut styles);

    let mut deck = Deck::blank();
    // The built-in Light look: black text on white.
    let th = &mut deck.themes[0];
    th.name = "Light".into();
    th.colors.insert("dk1".into(), 0x000000);
    th.colors.insert("lt1".into(), 0xFFFFFF);
    for k in ["bg1", "tx1"] {
        deck.master_info[0].clr_map.insert(k.into(), if k == "bg1" { "lt1" } else { "dk1" }.into());
    }
    if let Some(sz) = page_size {
        deck.size = sz;
        deck.orig_size = sz;
        // The built-in layouts are laid out for 16:9; scale them to this page.
        let (fx, fy) = (sz.0 as f64 / WIDE.0 as f64, sz.1 as f64 / WIDE.1 as f64);
        for l in deck.layouts.iter_mut().chain(&mut deck.masters) {
            for s in &mut l.shapes {
                if let Some(x) = &mut s.xfrm {
                    *x = Xfrm { x: (x.x as f64 * fx) as Emu, y: (x.y as f64 * fy) as Emu, cx: (x.cx as f64 * fx) as Emu, cy: (x.cy as f64 * fy) as Emu, ..*x };
                }
            }
        }
    }
    deck.slides.clear();
    let blank_layout = deck.layouts.len() - 1;
    let mut pages = Vec::new();
    content.find_all("page", &mut pages);
    for (n, pg) in pages.into_iter().filter(|p| p.name == "draw:page").enumerate() {
        let mut slide = deck.new_slide(blank_layout);
        slide.part = format!("ppt/slides/slide{}.xml", n + 1);
        slide.sld_id = 256 + n as u32;
        slide.rid = format!("rIdStage{}", n + 1);
        slide.shapes.clear();
        let mut shapes = Vec::new();
        let mut notes = String::new();
        let mut rels = Vec::new();
        frames(pg, &styles, &mut deck, &mut shapes, &mut rels, &get);
        slide.rels.extend(rels);
        slide.rels_dirty = true;
        if let Some(nt) = pg.child("notes") {
            let mut v = Vec::new();
            nt.find_all("p", &mut v);
            notes = v.iter().map(|p| p.text()).collect::<Vec<_>>().join("\n");
        }
        slide.shapes = shapes;
        slide.notes = Notes { part: None, orig: notes.clone(), text: notes };
        // A page background colour.
        if let Some(c) = pg.qattr("draw:style-name").and_then(|s| styles.get(s)).and_then(|s| s.fill) {
            let bg = format!(r#"<p:bg xmlns:p="x" xmlns:a="y"><p:bgPr><a:solidFill><a:srgbClr val="{c:06X}"/></a:solidFill></p:bgPr></p:bg>"#);
            if let (Ok(bg), Some(Node::El(csld))) = (xml::parse(bg.as_bytes()), slide.root.kids.iter_mut().find(|n| matches!(n, Node::El(e) if e.tag() == "cSld"))) {
                csld.kids.insert(0, Node::El(bg));
            }
        }
        slide.dirty = true;
        deck.slides.push(slide);
    }
    if deck.slides.is_empty() {
        return Err("the presentation has no slides".into());
    }
    // The package is a new deck's: the pictures taken from the odp stay in `parts`.
    deck.history = Default::default();
    deck.version = 0;
    deck.saved_version = 0;
    deck.bump_ids();
    Ok(deck)
}

fn frames<'a>(pg: &El, styles: &HashMap<String, Style>, deck: &mut Deck, out: &mut Vec<Shape>, rels: &mut Vec<Rel>, get: &impl Fn(&str) -> Option<&'a Vec<u8>>) {
    for c in pg.els() {
        let (x, y) = (c.qattr("svg:x").and_then(len).unwrap_or(0), c.qattr("svg:y").and_then(len).unwrap_or(0));
        let (w, h) = (c.qattr("svg:width").and_then(len).unwrap_or(0), c.qattr("svg:height").and_then(len).unwrap_or(0));
        let st = c.qattr("draw:style-name").and_then(|n| styles.get(n)).cloned().unwrap_or_default();
        let id = deck.fresh_id();
        let name = c.qattr("draw:name").unwrap_or("Shape").to_string();
        match c.name.as_str() {
            "draw:frame" => {
                if c.qattr("presentation:class") == Some("notes") {
                    continue;
                }
                if let Some(img) = c.child("image") {
                    let href = img.qattr("xlink:href").unwrap_or("");
                    if let Some(b) = get(href) {
                        let ext = href.rsplit('.').next().unwrap_or("png");
                        let mut ext = ext.to_ascii_lowercase();
                        if ext == "jpeg" {
                            ext = "jpg".into();
                        }
                        let media = format!("ppt/media/image{}.{ext}", deck.parts.len() + 1);
                        deck.parts.push((media.clone(), b.clone()));
                        let rid = format!("rIdOdp{}", rels.len() + 1);
                        rels.push(Rel { id: rid.clone(), typ: "image".into(), full: String::new(), target: format!("../media/{}", media.rsplit('/').next().unwrap()), external: false });
                        out.push(picture(id, &rid, &media, x, y, w, h));
                    }
                } else if let Some(tb) = c.child("text-box") {
                    let mut s = text_box(id, x, y, w, h, "");
                    let mut t = s.text.take().unwrap();
                    t.paras = paragraphs(tb, styles, &st);
                    s.text = Some(t);
                    s.name = name;
                    out.push(s);
                }
            }
            "draw:rect" | "draw:custom-shape" | "draw:ellipse" | "draw:circle" | "draw:line" | "draw:connector" => {
                let prst = match c.name.as_str() {
                    "draw:ellipse" | "draw:circle" => "ellipse",
                    "draw:line" | "draw:connector" => "line",
                    "draw:custom-shape" => match c.child("enhanced-geometry").and_then(|g| g.qattr("draw:type")) {
                        Some("ellipse") => "ellipse",
                        Some("round-rectangular-callout" | "round-rectangle") => "roundRect",
                        Some("right-arrow") => "rightArrow",
                        _ => "rect",
                    },
                    _ => "rect",
                };
                let (x, y, w, h) = if prst == "line" {
                    let (x1, y1) = (c.qattr("svg:x1").and_then(len).unwrap_or(0), c.qattr("svg:y1").and_then(len).unwrap_or(0));
                    let (x2, y2) = (c.qattr("svg:x2").and_then(len).unwrap_or(0), c.qattr("svg:y2").and_then(len).unwrap_or(0));
                    (x1.min(x2), y1.min(y2), (x2 - x1).abs(), (y2 - y1).abs())
                } else {
                    (x, y, w, h)
                };
                let mut st2 = st.clone();
                if prst == "line" {
                    st2.stroke = st2.stroke.or(Some(0));
                }
                let raw = sp_raw(id, &name, prst, &st2);
                let mut t = TextBody::empty();
                t.paras = paragraphs(c, styles, &st);
                let has_text = t.paras.iter().any(|p| !p.runs.is_empty());
                out.push(Shape { id, name, xfrm: Some(Xfrm::new(x, y, w, h)), kind: Kind::Prst(prst.into()), ph: None, text: has_text.then_some(t), raw });
            }
            "draw:g" => frames(c, styles, deck, out, rels, get),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn odp() -> Vec<u8> {
        use std::io::Write;
        let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        let o = zip::write::SimpleFileOptions::default();
        z.start_file("mimetype", o).unwrap();
        z.write_all(b"application/vnd.oasis.opendocument.presentation").unwrap();
        z.start_file("content.xml", o).unwrap();
        z.write_all(
            r##"<?xml version="1.0"?><office:document-content xmlns:office="o" xmlns:draw="d" xmlns:text="t" xmlns:svg="s" xmlns:fo="f" xmlns:style="st" xmlns:presentation="p"><office:automatic-styles><style:style style:name="gr1" style:family="graphic"><style:graphic-properties draw:fill="solid" draw:fill-color="#ff0000"/></style:style></office:automatic-styles><office:body><office:presentation><draw:page draw:name="one"><draw:frame svg:x="2cm" svg:y="1cm" svg:width="10cm" svg:height="3cm"><draw:text-box><text:p>Hello <text:span>world</text:span></text:p></draw:text-box></draw:frame><draw:custom-shape draw:style-name="gr1" svg:x="1cm" svg:y="5cm" svg:width="4cm" svg:height="2cm"><draw:enhanced-geometry draw:type="ellipse"/></draw:custom-shape><presentation:notes><text:p>speaker</text:p></presentation:notes></draw:page><draw:page draw:name="two"/></office:presentation></office:body></office:document-content>"##.as_bytes(),
        )
        .unwrap();
        z.finish().unwrap().into_inner()
    }

    #[test]
    fn reads_text_shapes_and_notes() {
        let d = open(&odp()).unwrap();
        assert_eq!(d.slides.len(), 2);
        let s = &d.slides[0];
        assert_eq!(s.shapes.len(), 2);
        assert_eq!(s.shapes[0].text.as_ref().unwrap().plain(), "Hello world");
        assert_eq!(s.shapes[0].xfrm, Some(Xfrm::new(720_000, 360_000, 3_600_000, 1_080_000)));
        assert!(matches!(&s.shapes[1].kind, Kind::Prst(p) if p == "ellipse"));
        assert_eq!(s.notes.text, "speaker");
        let mut r = crate::render::Renderer::new();
        let pm = r.slide(&d, 0, 400, &crate::render::Opts::default());
        // The ellipse is red somewhere.
        assert!(pm.data().chunks_exact(4).any(|p| p[0] > 200 && p[1] < 60));
    }

    #[test]
    fn lengths() {
        assert_eq!(len("2.54cm"), Some(914_400));
        assert_eq!(len("1in"), Some(914_400));
        assert_eq!(len("72pt"), Some(914_400));
    }
}
