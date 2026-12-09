//! .docx (Office Open XML) in and out, on quick-xml and zip.
//!
//! What the model does not cover is kept: parts we do not write (theme, fonts, custom XML,
//! glossary, app properties...) go back as they came, styles and list definitions nobody changed
//! are written back as their original XML, and so are the section settings we do not model
//! (columns, page borders, line numbers, document grid) and the settings part.

use super::xml::{El, Node, esc, parse};
use crate::doc::*;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::sync::Arc;

const TW: f32 = 20.0; // twips per point
const EMU: f32 = 12700.0; // EMU per point

fn tw(v: Option<&str>) -> Option<f32> {
    v.and_then(|s| s.parse::<f32>().ok()).map(|v| v / TW)
}

fn hex(v: Option<&str>) -> Option<u32> {
    let v = v?;
    if v == "auto" || v.len() != 6 {
        return None;
    }
    u32::from_str_radix(v, 16).ok()
}

fn highlight(name: &str) -> Option<u32> {
    Some(match name {
        "yellow" => 0xFFFF00,
        "green" => 0x00FF00,
        "cyan" => 0x00FFFF,
        "magenta" => 0xFF00FF,
        "blue" => 0x0000FF,
        "red" => 0xFF0000,
        "darkBlue" => 0x000080,
        "darkCyan" => 0x008080,
        "darkGreen" => 0x008000,
        "darkMagenta" => 0x800080,
        "darkRed" => 0x800000,
        "darkYellow" => 0x808000,
        "darkGray" => 0x808080,
        "lightGray" => 0xC0C0C0,
        "black" => 0x000000,
        "white" => 0xFFFFFF,
        _ => return None,
    })
}

fn highlight_name(c: u32) -> Option<&'static str> {
    Some(match c {
        0xFFFF00 => "yellow",
        0x00FF00 => "green",
        0x00FFFF => "cyan",
        0xFF00FF => "magenta",
        0x0000FF => "blue",
        0xFF0000 => "red",
        0x000080 => "darkBlue",
        0x008080 => "darkCyan",
        0x008000 => "darkGreen",
        0x800080 => "darkMagenta",
        0x800000 => "darkRed",
        0x808000 => "darkYellow",
        0x808080 => "darkGray",
        0xC0C0C0 => "lightGray",
        0x000000 => "black",
        0xFFFFFF => "white",
        _ => return None,
    })
}

// ---------------------------------------------------------------- reading

struct Rd<'a> {
    files: &'a HashMap<String, Vec<u8>>,
    doc: Document,
    theme: (String, String), // major, minor latin fonts
    rev_ids: HashMap<(RevKind, String, String), u32>,
    hf: HashMap<String, usize>,
    comment_ids: HashMap<String, u32>,
    note_ids: HashMap<String, usize>,
    media_used: HashMap<String, Arc<str>>,
}

fn rels(files: &HashMap<String, Vec<u8>>, part: &str) -> HashMap<String, (String, String, bool)> {
    let (dir, name) = part.rsplit_once('/').unwrap_or(("", part));
    let path = if dir.is_empty() { format!("_rels/{name}.rels") } else { format!("{dir}/_rels/{name}.rels") };
    let mut m = HashMap::new();
    if let Some(b) = files.get(&path) {
        if let Ok(root) = parse(b) {
            for r in root.children("Relationship") {
                let target = r.attr("Target").unwrap_or("").to_string();
                let ext = r.attr("TargetMode") == Some("External");
                let full = if ext { target.clone() } else { resolve(dir, &target) };
                m.insert(r.attr("Id").unwrap_or("").to_string(), (r.attr("Type").unwrap_or("").rsplit('/').next().unwrap_or("").to_string(), full, ext));
            }
        }
    }
    m
}

fn resolve(dir: &str, target: &str) -> String {
    if let Some(t) = target.strip_prefix('/') {
        return t.to_string();
    }
    let mut parts: Vec<&str> = if dir.is_empty() { vec![] } else { dir.split('/').collect() };
    for seg in target.split('/') {
        match seg {
            ".." => {
                parts.pop();
            }
            "." | "" => {}
            s => parts.push(s),
        }
    }
    parts.join("/")
}

impl<'a> Rd<'a> {
    fn font(&self, rf: &El) -> Option<Arc<str>> {
        if let Some(f) = rf.attr("ascii").or_else(|| rf.attr("hAnsi")) {
            return Some(f.into());
        }
        let th = rf.attr("asciiTheme").or_else(|| rf.attr("hAnsiTheme"))?;
        let f = if th.starts_with("major") { &self.theme.0 } else { &self.theme.1 };
        (!f.is_empty()).then(|| f.as_str().into())
    }

    fn rpr(&self, r: Option<&El>) -> CharProps {
        let mut c = CharProps::default();
        let Some(r) = r else { return c };
        c.style = r.val("rStyle").map(Into::into);
        c.font = r.child("rFonts").and_then(|f| self.font(f));
        c.size = r.val("sz").and_then(|v| v.parse::<f32>().ok()).map(|v| v / 2.0);
        c.bold = r.flag("b");
        c.italic = r.flag("i");
        c.underline = r.child("u").map(|u| u.attr("val") != Some("none"));
        c.strike = r.flag("strike").or(r.flag("dstrike"));
        c.caps = r.flag("caps");
        c.color = r.child("color").and_then(|e| hex(e.attr("val")));
        c.highlight = r.val("highlight").and_then(highlight).or_else(|| r.child("shd").and_then(|s| hex(s.attr("fill"))));
        c.valign = r.val("vertAlign").and_then(|v| match v {
            "superscript" => Some(1),
            "subscript" => Some(-1),
            "baseline" => Some(0),
            _ => None,
        });
        c.lang = r.child("lang").and_then(|l| l.attr("val")).map(Into::into);
        if r.child("vanish").is_some() {
            // Hidden text: keep it out of view by making it tiny is wrong; we drop the flag.
        }
        c
    }

    fn ppr(&mut self, p: Option<&El>) -> ParaProps {
        let mut pp = ParaProps::default();
        let Some(p) = p else { return pp };
        pp.style = p.val("pStyle").map(Into::into);
        pp.align = p.val("jc").and_then(|v| match v {
            "left" | "start" => Some(Align::Left),
            "center" => Some(Align::Center),
            "right" | "end" => Some(Align::Right),
            "both" | "distribute" | "lowKashida" | "mediumKashida" | "highKashida" | "thaiDistribute" => Some(Align::Justify),
            _ => None,
        });
        if let Some(ind) = p.child("ind") {
            pp.indent_left = tw(ind.attr("left").or(ind.attr("start")));
            pp.indent_right = tw(ind.attr("right").or(ind.attr("end")));
            pp.indent_first = tw(ind.attr("firstLine")).or_else(|| tw(ind.attr("hanging")).map(|h| -h));
        }
        if let Some(sp) = p.child("spacing") {
            pp.space_before = if sp.attr("beforeAutospacing").is_some_and(|v| v == "1" || v == "true") { Some(14.0) } else { tw(sp.attr("before")) };
            pp.space_after = if sp.attr("afterAutospacing").is_some_and(|v| v == "1" || v == "true") { Some(14.0) } else { tw(sp.attr("after")) };
            if let Some(l) = sp.attr("line").and_then(|v| v.parse::<f32>().ok()) {
                pp.line = Some(match sp.attr("lineRule") {
                    Some("exact") => LineSpacing::Exact(l / TW),
                    Some("atLeast") => LineSpacing::AtLeast(l / TW),
                    _ => LineSpacing::Auto(l / 240.0),
                });
            }
        }
        pp.keep_next = p.flag("keepNext");
        pp.keep_lines = p.flag("keepLines");
        pp.page_break_before = p.flag("pageBreakBefore");
        if let Some(n) = p.child("numPr") {
            let id = n.val("numId").and_then(|v| v.parse().ok()).unwrap_or(0);
            let l = n.val("ilvl").and_then(|v| v.parse().ok()).unwrap_or(0);
            pp.num = Some((id, l));
        }
        if let Some(t) = p.child("tabs") {
            let mut v = Vec::new();
            for tab in t.children("tab") {
                let kind = match tab.attr("val") {
                    Some("clear") | Some("bar") => continue,
                    Some("center") => TabKind::Center,
                    Some("right") | Some("end") => TabKind::Right,
                    Some("decimal") => TabKind::Decimal,
                    _ => TabKind::Left,
                };
                if let Some(pos) = tw(tab.attr("pos")) {
                    v.push(TabStop { pos, kind, leader: matches!(tab.attr("leader"), Some("dot" | "hyphen" | "underscore" | "middleDot")) });
                }
            }
            v.sort_by(|a, b| a.pos.total_cmp(&b.pos));
            // ponytail: stops that only clear the style's ("clear") are dropped, not kept as an override.
            pp.tabs = (!v.is_empty()).then_some(v);
        }
        pp.shading = p.child("shd").and_then(|s| hex(s.attr("fill")));
        if let Some(b) = p.child("pBdr").and_then(|b| b.child("bottom").or(b.child("top"))) {
            if b.attr("val") != Some("none") && b.attr("val") != Some("nil") {
                pp.border = Some(Border { width: b.attr("sz").and_then(|v| v.parse::<f32>().ok()).unwrap_or(4.0) / 8.0, color: hex(b.attr("color")).unwrap_or(0) });
            }
        }
        pp.outline = p.val("outlineLvl").and_then(|v| v.parse().ok()).filter(|l: &u8| *l < 9);
        if p.child("rPr").is_some() {
            let m = self.rpr(p.child("rPr"));
            if m != CharProps::default() {
                pp.mark = Some(m);
            }
        }
        pp
    }

    fn section(&mut self, s: &El, end: usize, part: &str) -> Section {
        let mut sec = Section { end, ..Default::default() };
        let rl = rels(self.files, part);
        let mut raw = String::new();
        for e in s.els() {
            match e.tag() {
                "pgSz" => {
                    sec.page.width = tw(e.attr("w")).unwrap_or(595.3);
                    sec.page.height = tw(e.attr("h")).unwrap_or(841.9);
                }
                "pgMar" => {
                    let g = |k: &str, d: f32| tw(e.attr(k)).map(|v| v.abs()).unwrap_or(d);
                    sec.page.margin = [g("top", 72.0), g("right", 72.0), g("bottom", 72.0), g("left", 72.0)];
                    sec.page.header = g("header", 36.0);
                    sec.page.footer = g("footer", 36.0);
                }
                "headerReference" | "footerReference" => {
                    let i = match e.attr("type") {
                        Some("first") => 1,
                        Some("even") => 2,
                        _ => 0,
                    };
                    let kind = if e.tag() == "headerReference" { StoryKind::Header } else { StoryKind::Footer };
                    if let Some((_, target, _)) = e.attr("id").and_then(|id| rl.get(id)) {
                        let target = target.clone();
                        if let Some(&idx) = self.hf.get(&target) {
                            if kind == StoryKind::Header {
                                sec.header[i] = Some(idx);
                            } else {
                                sec.footer[i] = Some(idx);
                            }
                        } else if let Some(root) = self.files.get(&target).and_then(|b| parse(b).ok()) {
                            let blocks = self.blocks(&root, &target);
                            let idx = self.doc.add_story(kind, if blocks.is_empty() { vec![Block::Para(Para::default())] } else { blocks });
                            self.hf.insert(target.clone(), idx);
                            if kind == StoryKind::Header {
                                sec.header[i] = Some(idx);
                            } else {
                                sec.footer[i] = Some(idx);
                            }
                        }
                    }
                }
                "titlePg" => sec.title_page = e.attr("val") != Some("0") && e.attr("val") != Some("false"),
                "pgNumType" => sec.page_start = e.attr("start").and_then(|v| v.parse().ok()),
                "type" => sec.continuous = e.attr("val") == Some("continuous"),
                _ => e.write(&mut raw),
            }
        }
        if let Some(c) = s.child("cols") {
            sec.columns = c.attr("num").and_then(|v| v.parse().ok()).unwrap_or(1);
        }
        sec.raw = raw;
        sec
    }

    /// Blocks of a part's body (document body, header, footer, note, comment).
    fn blocks(&mut self, root: &El, part: &str) -> Vec<Block> {
        let body = if root.tag() == "document" { root.child("body").unwrap_or(root) } else { root };
        let mut out = Vec::new();
        let rl = rels(self.files, part);
        self.block_list(body, part, &rl, &mut out, root.tag() == "document");
        out
    }

    fn block_list(&mut self, parent: &El, part: &str, rl: &HashMap<String, (String, String, bool)>, out: &mut Vec<Block>, top: bool) {
        for e in parent.els() {
            match e.tag() {
                "p" => {
                    let mut paras = self.para(e, part, rl);
                    let sect = e.child("pPr").and_then(|p| p.child("sectPr"));
                    out.append(&mut paras);
                    if let (Some(s), true) = (sect, top) {
                        let sec = self.section(s, out.len() - 1, part);
                        self.doc.set.sections.push(sec);
                    }
                }
                "tbl" => {
                    if let Some(t) = self.table(e, part, rl) {
                        out.push(Block::Table(t));
                    }
                }
                "sdt" => {
                    if let Some(c) = e.child("sdtContent") {
                        self.block_list(c, part, rl, out, top);
                    }
                }
                "customXml" | "ins" | "smartTag" => self.block_list(e, part, rl, out, top),
                "sectPr" if top => {
                    let sec = self.section(e, usize::MAX, part);
                    self.doc.set.sections.push(sec);
                }
                _ => {}
            }
        }
    }

    fn rev(&mut self, kind: RevKind, e: &El) -> u32 {
        let key = (kind, e.attr("author").unwrap_or("").to_string(), e.attr("date").unwrap_or("").to_string());
        if let Some(id) = self.rev_ids.get(&key) {
            return *id;
        }
        self.doc.set.revisions.push(Revision { kind, author: key.1.clone(), date: key.2.clone() });
        let id = self.doc.set.revisions.len() as u32;
        self.rev_ids.insert(key, id);
        id
    }

    fn media(&mut self, part: &str, rl: &HashMap<String, (String, String, bool)>, rid: &str) -> Option<Arc<str>> {
        let (_, target, ext) = rl.get(rid)?;
        if *ext {
            return None;
        }
        if let Some(k) = self.media_used.get(target) {
            return Some(k.clone());
        }
        let bytes = self.files.get(target)?;
        let name = target.rsplit('/').next().unwrap_or("image.png");
        let key: Arc<str> = format!("media/{name}").into();
        let key = if self.doc.media.contains_key(&key) { format!("media/{}_{name}", self.media_used.len()).into() } else { key };
        self.doc.media.insert(key.clone(), Arc::new(bytes.clone()));
        self.media_used.insert(target.clone(), key.clone());
        let _ = part;
        Some(key)
    }

    fn drawing(&mut self, d: &El, part: &str, rl: &HashMap<String, (String, String, bool)>) -> Option<ImageRef> {
        let holder = d.child("inline").or(d.child("anchor"))?;
        let blip = holder.find("blip")?;
        let rid = blip.attr("embed").or(blip.attr("link"))?;
        let media = self.media(part, rl, rid)?;
        let ext = holder.child("extent")?;
        let w = ext.attr("cx")?.parse::<f32>().ok()? / EMU;
        let h = ext.attr("cy")?.parse::<f32>().ok()? / EMU;
        let descr = holder.child("docPr").and_then(|p| p.attr("descr").or(p.attr("title"))).filter(|s| !s.is_empty()).map(String::from);
        let float = self.float_of(holder, w);
        Some(ImageRef { media, w, h, float, descr })
    }

    /// Where an anchored drawing floats, and how the text wraps around it. None: inline.
    fn float_of(&self, holder: &El, w: f32) -> Option<Float> {
        if holder.tag() == "anchor" {
            let wrap = if holder.child("wrapTopAndBottom").is_some() {
                Wrap::TopBottom
            } else if holder.child("wrapTight").or(holder.child("wrapThrough")).is_some() {
                Wrap::Tight
            } else if holder.child("wrapSquare").is_some() {
                Wrap::Square
            } else {
                Wrap::None
            };
            let off = |tag: &str| -> (f32, Option<String>, Option<String>) {
                let p = holder.child(tag);
                let rel = p.and_then(|p| p.attr("relativeFrom")).map(String::from);
                let o = p.and_then(|p| p.child("posOffset")).and_then(|o| o.text().trim().parse::<f32>().ok()).map(|v| v / EMU).unwrap_or(0.0);
                let al = p.and_then(|p| p.child("align")).map(|a| a.text());
                (o, rel, al)
            };
            let (mut x, xrel, xal) = off("positionH");
            let (mut y, yrel, _) = off("positionV");
            let page = self.doc.set.sections.last().map(|s| s.page).unwrap_or_default();
            if matches!(xrel.as_deref(), Some("page")) {
                x -= page.margin[3];
            }
            if let Some(al) = xal {
                let cw = page.content_width();
                x = match al.as_str() {
                    "right" | "outside" => cw - w,
                    "center" => (cw - w) / 2.0,
                    _ => 0.0,
                };
            }
            if !matches!(yrel.as_deref(), Some("paragraph" | "line")) {
                y = 0.0;
            }
            Some(Float { x, y, wrap })
        } else {
            None
        }
    }

    /// A rectangle, ellipse or text box (`wps:wsp`); its text becomes a story.
    fn shape(&mut self, d: &El, part: &str, rl: &HashMap<String, (String, String, bool)>) -> Option<ShapeRef> {
        let holder = d.child("inline").or(d.child("anchor"))?;
        let wsp = holder.find("wsp")?;
        let ext = holder.child("extent")?;
        let w = ext.attr("cx")?.parse::<f32>().ok()? / EMU;
        let h = ext.attr("cy")?.parse::<f32>().ok()? / EMU;
        let float = self.float_of(holder, w).unwrap_or(Float { x: 0.0, y: 0.0, wrap: Wrap::TopBottom });
        let sp = wsp.child("spPr");
        let prst: Arc<str> = sp.and_then(|s| s.child("prstGeom")).and_then(|g| g.attr("prst")).unwrap_or("rect").into();
        let rgb = |e: Option<&El>| e.and_then(|f| f.child("solidFill")).and_then(|f| f.child("srgbClr")).and_then(|c| hex(c.attr("val")));
        let fill = rgb(sp);
        let line = sp.and_then(|s| s.child("ln")).filter(|l| l.child("noFill").is_none()).map(|l| Border { width: l.attr("w").and_then(|v| v.parse::<f32>().ok()).unwrap_or(9525.0) / EMU, color: rgb(Some(l)).unwrap_or(0) });
        let story = wsp.child("txbx").and_then(|t| t.child("txbxContent")).map(|c| {
            let mut blocks = Vec::new();
            self.block_list(c, part, rl, &mut blocks, false);
            if blocks.is_empty() {
                blocks.push(Block::Para(Para::default()));
            }
            self.doc.add_story(StoryKind::TextBox, blocks)
        });
        let ins = |k: &str, d: f32| wsp.child("bodyPr").and_then(|b| b.attr(k)).and_then(|v| v.parse::<f32>().ok()).map(|v| v / EMU).unwrap_or(d);
        Some(ShapeRef { prst, w, h, float, fill, line, story, inset: [ins("lIns", 7.2), ins("tIns", 3.6)] })
    }

    /// One w:p (may become several paragraphs: never, but tables in text boxes add blocks).
    fn para(&mut self, e: &El, part: &str, rl: &HashMap<String, (String, String, bool)>) -> Vec<Block> {
        let mut p = Para { props: self.ppr(e.child("pPr")), ..Default::default() };
        let mut extra = Vec::new();
        let mut st = PState { comments: Vec::new(), field: 0, field_code: String::new(), field_obj: None };
        self.inline(e, part, rl, &mut p, &mut st, &CharProps::default(), &mut extra);
        p.normalize();
        let mut v = vec![Block::Para(p)];
        v.append(&mut extra);
        v
    }

    #[allow(clippy::too_many_arguments)]
    fn inline(&mut self, parent: &El, part: &str, rl: &HashMap<String, (String, String, bool)>, p: &mut Para, st: &mut PState, wrap: &CharProps, extra: &mut Vec<Block>) {
        for e in parent.els() {
            match e.tag() {
                "r" => self.run(e, part, rl, p, st, wrap, extra),
                "hyperlink" => {
                    let mut w = wrap.clone();
                    let url = e.attr("id").and_then(|id| rl.get(id)).map(|r| r.1.clone()).or_else(|| e.attr("anchor").map(|a| format!("#{a}")));
                    w.link = url.map(Into::into);
                    self.inline(e, part, rl, p, st, &w, extra);
                }
                "ins" => {
                    let mut w = wrap.clone();
                    w.rev = self.rev(RevKind::Insert, e);
                    self.inline(e, part, rl, p, st, &w, extra);
                }
                "del" => {
                    let mut w = wrap.clone();
                    w.rev = self.rev(RevKind::Delete, e);
                    self.inline(e, part, rl, p, st, &w, extra);
                }
                "smartTag" | "customXml" | "fldSimple" | "sdt" | "sdtContent" | "dir" | "bdo" | "moveTo" => {
                    if e.tag() == "fldSimple" {
                        let obj = field_obj(e.attr("instr").unwrap_or(""));
                        if let Some(o) = obj {
                            let mut c = wrap.clone();
                            if let Some(r) = e.child("r") {
                                c = self.rpr(r.child("rPr")).over(&c);
                            }
                            push_obj(p, o, self.with_comments(c, st));
                            continue;
                        }
                    }
                    let inner = if e.tag() == "sdt" { e.child("sdtContent") } else { Some(e) };
                    if let Some(i) = inner {
                        self.inline(i, part, rl, p, st, wrap, extra);
                    }
                }
                "oMath" | "oMathPara" => push_obj(p, Inline::Math(super::omml::equation(e)), wrap.clone()),
                "bookmarkStart" => {
                    if let Some(n) = e.attr("name").filter(|n| *n != "_GoBack") {
                        push_obj(p, Inline::Bookmark(n.into()), wrap.clone());
                    }
                }
                "commentRangeStart" => {
                    if let Some(id) = e.attr("id").and_then(|i| self.comment_ids.get(i)) {
                        st.comments.push(*id);
                    }
                }
                "commentRangeEnd" => {
                    if let Some(id) = e.attr("id").and_then(|i| self.comment_ids.get(i)) {
                        st.comments.retain(|c| c != id);
                    }
                }
                _ => {}
            }
        }
    }

    fn with_comments(&self, mut c: CharProps, st: &PState) -> CharProps {
        if let Some(id) = st.comments.last() {
            c.comment = *id;
        }
        c
    }

    #[allow(clippy::too_many_arguments)]
    fn run(&mut self, r: &El, part: &str, rl: &HashMap<String, (String, String, bool)>, p: &mut Para, st: &mut PState, wrap: &CharProps, extra: &mut Vec<Block>) {
        let props = self.with_comments(self.rpr(r.child("rPr")).over(wrap), st);
        for e in r.els() {
            // Inside a complex field: only PAGE/NUMPAGES become objects; other fields show their
            // result.
            match e.tag() {
                "fldChar" => {
                    match e.attr("fldCharType") {
                        Some("begin") => {
                            st.field = 1;
                            st.field_code.clear();
                            st.field_obj = None;
                        }
                        Some("separate") => {
                            st.field_obj = field_obj(&st.field_code);
                            st.field = if st.field_obj.is_some() { 3 } else { 2 };
                        }
                        Some("end") => {
                            if st.field == 1 {
                                // No result part: decide from the code now.
                                if let Some(o) = field_obj(&st.field_code) {
                                    push_obj(p, o, props.clone());
                                }
                            }
                            if let Some(o) = st.field_obj.take() {
                                push_obj(p, o, props.clone());
                            }
                            st.field = 0;
                        }
                        _ => {}
                    }
                    continue;
                }
                "instrText" => {
                    st.field_code.push_str(&e.text());
                    continue;
                }
                _ => {}
            }
            if st.field == 1 || st.field == 3 {
                continue;
            }
            match e.tag() {
                "t" | "delText" => push_text(p, &e.text(), props.clone()),
                "tab" | "ptab" => push_text(p, "\t", props.clone()),
                "br" => {
                    let c = match e.attr("type") {
                        Some("page") => PAGE_BREAK,
                        _ => LINE_BREAK,
                    };
                    push_text(p, &c.to_string(), props.clone());
                }
                "cr" => push_text(p, &LINE_BREAK.to_string(), props.clone()),
                "noBreakHyphen" => push_text(p, "\u{2011}", props.clone()),
                "softHyphen" => push_text(p, "\u{00AD}", props.clone()),
                "sym" => {
                    if let Some(c) = e.attr("char").and_then(|c| u32::from_str_radix(c, 16).ok()).and_then(char::from_u32) {
                        let mut pr = props.clone();
                        if let Some(f) = e.attr("font") {
                            pr.font = Some(f.into());
                        }
                        let c = if ('\u{F000}'..='\u{F0FF}').contains(&c) { char::from_u32(c as u32 - 0xF000).unwrap_or(c) } else { c };
                        let c = match (e.attr("font"), c) {
                            (Some("Symbol"), '\u{B7}') => '•',
                            (Some("Wingdings"), '\u{FC}') => '✓',
                            (_, c) => c,
                        };
                        push_text(p, &c.to_string(), pr);
                    }
                }
                "drawing" => {
                    if let Some(img) = self.drawing(e, part, rl) {
                        push_obj(p, Inline::Image(img), props.clone());
                    } else if let Some(shape) = self.shape(e, part, rl) {
                        push_obj(p, Inline::Shape(shape), props.clone());
                    } else {
                        // Text boxes: keep their text as paragraphs after this one.
                        let mut boxes = Vec::new();
                        e.find_all("txbxContent", &mut boxes);
                        for b in boxes {
                            self.block_list(b, part, rl, extra, false);
                        }
                    }
                }
                "AlternateContent" => {
                    if let Some(ch) = e.child("Choice") {
                        let fake = El { name: "w:r".into(), attrs: vec![], kids: ch.kids.clone() };
                        self.run(&fake, part, rl, p, st, wrap, extra);
                    }
                }
                "pict" | "object" => {
                    if let Some(id) = e.find("imagedata").and_then(|i| i.attr("id")) {
                        if let Some(media) = self.media(part, rl, id) {
                            let style = e.find("shape").and_then(|s| s.attr("style")).unwrap_or("").to_string();
                            let dim = |k: &str| style.split(';').find_map(|kv| kv.trim().strip_prefix(k).and_then(|v| v.trim_start_matches(':').trim().strip_suffix("pt")).and_then(|v| v.parse::<f32>().ok()));
                            let (w, h) = (dim("width").unwrap_or(100.0), dim("height").unwrap_or(100.0));
                            push_obj(p, Inline::Image(ImageRef { media, w, h, float: None, descr: None }), props.clone());
                        }
                    }
                }
                "footnoteReference" => {
                    if let Some(s) = e.attr("id").and_then(|i| self.note_ids.get(i)) {
                        push_obj(p, Inline::Note(*s), props.clone());
                    }
                }
                "endnoteReference" => {
                    if let Some(s) = e.attr("id").and_then(|i| self.note_ids.get(&format!("e{i}"))) {
                        push_obj(p, Inline::Note(*s), props.clone());
                    }
                }
                _ => {}
            }
        }
    }

    fn table(&mut self, e: &El, part: &str, rl: &HashMap<String, (String, String, bool)>) -> Option<Table> {
        let pr = e.child("tblPr");
        let grid: Vec<f32> = e.child("tblGrid").map(|g| g.children("gridCol").filter_map(|c| tw(c.attr("w"))).collect()).unwrap_or_default();
        let style: Option<Arc<str>> = pr.and_then(|p| p.val("tblStyle")).map(Into::into);
        let border_of = |b: Option<&El>| -> Option<Border> {
            let b = b?;
            let side = b.child("insideH").or(b.child("top")).or(b.child("bottom")).or(b.child("left"))?;
            if matches!(side.attr("val"), Some("none" | "nil")) {
                return Some(Border { width: 0.0, color: 0 });
            }
            Some(Border { width: side.attr("sz").and_then(|v| v.parse::<f32>().ok()).unwrap_or(4.0) / 8.0, color: hex(side.attr("color")).unwrap_or(0) })
        };
        let style_border = style.as_ref().and_then(|s| self.doc.extra.get(&format!("docx.tblborder.{s}"))).and_then(|v| {
            let (w, c) = v.split_once(',')?;
            Some(Border { width: w.parse().ok()?, color: c.parse().ok()? })
        });
        let border = border_of(pr.and_then(|p| p.child("tblBorders"))).or(style_border).unwrap_or(Border { width: 0.0, color: 0 });
        let mut t = Table {
            grid,
            rows: Vec::new(),
            border,
            style,
            indent: pr.and_then(|p| p.child("tblInd")).and_then(|i| tw(i.attr("w"))).unwrap_or(0.0),
            align: match pr.and_then(|p| p.val("jc")) {
                Some("center") => Align::Center,
                Some("right" | "end") => Align::Right,
                _ => Align::Left,
            },
            pad: pr.and_then(|p| p.child("tblCellMar")).and_then(|m| m.child("left").or(m.child("start"))).and_then(|l| tw(l.attr("w"))).unwrap_or(5.4),
        };
        for tr in e.children("tr") {
            let trp = tr.child("trPr");
            let mut row = Row {
                cells: Vec::new(),
                height: trp.and_then(|p| p.child("trHeight")).and_then(|h| tw(h.attr("val"))),
                header: trp.is_some_and(|p| p.flag("tblHeader") == Some(true)),
            };
            let mut tcs: Vec<&El> = Vec::new();
            for c in tr.els() {
                match c.tag() {
                    "tc" => tcs.push(c),
                    "sdt" => {
                        if let Some(sc) = c.child("sdtContent") {
                            tcs.extend(sc.children("tc"));
                        }
                    }
                    _ => {}
                }
            }
            for tc in tcs {
                let cp = tc.child("tcPr");
                let mut blocks = Vec::new();
                self.block_list(tc, part, rl, &mut blocks, false);
                if blocks.is_empty() {
                    blocks.push(Block::Para(Para::default()));
                }
                let side = |name: &str| -> Option<Border> {
                    let b = cp?.child("tcBorders")?.child(name)?;
                    Some(if matches!(b.attr("val"), Some("none" | "nil")) { Border { width: 0.0, color: 0 } } else { Border { width: b.attr("sz").and_then(|v| v.parse::<f32>().ok()).unwrap_or(4.0) / 8.0, color: hex(b.attr("color")).unwrap_or(0) } })
                };
                row.cells.push(Cell {
                    blocks,
                    span: cp.and_then(|p| p.val("gridSpan")).and_then(|v| v.parse().ok()).unwrap_or(1),
                    vmerge: match cp.and_then(|p| p.child("vMerge")) {
                        Some(v) if v.attr("val") == Some("restart") => VMerge::Restart,
                        Some(_) => VMerge::Continue,
                        None => VMerge::None,
                    },
                    shading: cp.and_then(|p| p.child("shd")).and_then(|s| hex(s.attr("fill"))),
                    borders: [side("top"), side("right").or(side("end")), side("bottom"), side("left").or(side("start"))],
                    valign: match cp.and_then(|p| p.val("vAlign")) {
                        Some("center") => 1,
                        Some("bottom") => 2,
                        _ => 0,
                    },
                });
            }
            if !row.cells.is_empty() {
                t.rows.push(row);
            }
        }
        if t.rows.is_empty() {
            return None;
        }
        let cols = t.rows.iter().map(|r| r.cells.iter().map(|c| c.span as usize).sum::<usize>()).max().unwrap_or(1);
        if t.grid.len() < cols {
            let w = t.grid.iter().sum::<f32>().max(400.0);
            t.grid = vec![w / cols as f32; cols];
        }
        Some(t)
    }

    fn styles(&mut self) {
        let Some(root) = self.files.get("word/styles.xml").and_then(|b| parse(b).ok()) else { return };
        if let Some(dd) = root.child("docDefaults") {
            let rp = dd.child("rPrDefault").and_then(|r| r.child("rPr"));
            let pp = dd.child("pPrDefault").and_then(|p| p.child("pPr"));
            let mut c = self.rpr(rp);
            if c.font.is_none() {
                c.font = Some(if self.theme.1.is_empty() { "Times New Roman".into() } else { self.theme.1.as_str().into() });
            }
            if c.size.is_none() {
                c.size = Some(10.0);
            }
            self.doc.set.defaults_char = c;
            let mut p = self.ppr(pp);
            if p.line.is_none() {
                p.line = Some(LineSpacing::Auto(1.0));
            }
            self.doc.set.defaults_para = p;
            self.doc.extra.insert("docx.docDefaults".into(), dd.to_xml());
        } else {
            self.doc.set.defaults_char = CharProps { font: Some("Times New Roman".into()), size: Some(10.0), ..Default::default() };
            self.doc.set.defaults_para = ParaProps { line: Some(LineSpacing::Auto(1.0)), ..Default::default() };
        }
        if let Some(l) = root.child("latentStyles") {
            self.doc.extra.insert("docx.latentStyles".into(), l.to_xml());
        }
        let mut styles = Vec::new();
        for s in root.children("style") {
            let kind = match s.attr("type") {
                Some("character") => StyleKind::Char,
                Some("table") => StyleKind::Table,
                Some("numbering") => StyleKind::Numbering,
                _ => StyleKind::Para,
            };
            let id: Arc<str> = s.attr("styleId").unwrap_or("").into();
            if kind == StyleKind::Table {
                if let Some(b) = s.child("tblPr").and_then(|p| p.child("tblBorders")) {
                    if let Some(side) = b.child("insideH").or(b.child("top")) {
                        let w = if matches!(side.attr("val"), Some("none" | "nil")) { 0.0 } else { side.attr("sz").and_then(|v| v.parse::<f32>().ok()).unwrap_or(4.0) / 8.0 };
                        self.doc.extra.insert(format!("docx.tblborder.{id}"), format!("{w},{}", hex(side.attr("color")).unwrap_or(0)));
                    }
                }
            }
            let mut para = self.ppr(s.child("pPr"));
            let name = s.val("name").unwrap_or(&id).to_string();
            if para.outline.is_none() {
                let n = name.to_lowercase();
                if let Some(l) = n.strip_prefix("heading ").and_then(|l| l.parse::<u8>().ok()) {
                    para.outline = Some(l.saturating_sub(1));
                } else if n == "title" {
                    para.outline = None;
                }
            }
            styles.push(Style {
                id,
                name,
                kind,
                based_on: s.val("basedOn").map(Into::into),
                next: s.val("next").map(Into::into),
                para,
                chr: self.rpr(s.child("rPr")),
                quick: s.child("qFormat").is_some(),
                raw: s.to_xml(),
            });
        }
        // The default paragraph style is the one marked default (its id may not be "Normal").
        if let Some(def) = root.children("style").find(|s| s.attr("type") == Some("paragraph") && s.attr("default") == Some("1")) {
            let id = def.attr("styleId").unwrap_or("Normal").to_string();
            if id != "Normal" {
                self.doc.extra.insert("docx.normal".into(), id);
            }
        }
        // Keep our built-in styles the file does not have (headings for the style picker...).
        for b in default_styles() {
            if !styles.iter().any(|s| s.id == b.id || s.name.eq_ignore_ascii_case(&b.name)) {
                let mut b = b;
                b.quick = b.quick && matches!(&*b.id, "Normal" | "Heading1" | "Heading2" | "Heading3" | "Title");
                styles.push(b);
            }
        }
        self.doc.set.styles = styles;
    }

    fn numbering(&mut self) {
        let Some(root) = self.files.get("word/numbering.xml").and_then(|b| parse(b).ok()) else { return };
        let mut abs: HashMap<String, (&El, Vec<NumLevel>)> = HashMap::new();
        for a in root.children("abstractNum") {
            let mut levels = Vec::new();
            for l in a.children("lvl") {
                let ind = l.child("pPr").and_then(|p| p.child("ind"));
                levels.push(NumLevel {
                    format: match l.val("numFmt") {
                        Some("bullet") => NumFormat::Bullet,
                        Some("lowerLetter") => NumFormat::LowerLetter,
                        Some("upperLetter") => NumFormat::UpperLetter,
                        Some("lowerRoman") => NumFormat::LowerRoman,
                        Some("upperRoman") => NumFormat::UpperRoman,
                        Some("none") => NumFormat::None,
                        _ => NumFormat::Decimal,
                    },
                    text: l.val("lvlText").unwrap_or("").to_string(),
                    start: l.val("start").and_then(|v| v.parse().ok()).unwrap_or(1),
                    indent: ind.and_then(|i| tw(i.attr("left").or(i.attr("start")))).unwrap_or(0.0),
                    hanging: ind.and_then(|i| tw(i.attr("hanging"))).unwrap_or(0.0),
                    font: l.child("rPr").and_then(|r| r.child("rFonts")).and_then(|f| f.attr("ascii").or(f.attr("hAnsi"))).map(Into::into),
                });
            }
            abs.insert(a.attr("abstractNumId").unwrap_or("").to_string(), (a, levels));
        }
        for n in root.children("num") {
            let Some(id) = n.attr("numId").and_then(|v| v.parse::<u32>().ok()) else { continue };
            let aid = n.val("abstractNumId").unwrap_or("");
            let Some((a, levels)) = abs.get(aid) else { continue };
            let mut levels = levels.clone();
            for o in n.children("lvlOverride") {
                if let (Some(l), Some(s)) = (o.attr("ilvl").and_then(|v| v.parse::<usize>().ok()), o.val("startOverride").and_then(|v| v.parse().ok())) {
                    if let Some(lv) = levels.get_mut(l) {
                        lv.start = s;
                    }
                }
            }
            // Lists with a start override restart counting: give them their own counter.
            let abstract_id = if n.child("lvlOverride").is_some() { 100000 + id } else { aid.parse().unwrap_or(id) };
            self.doc.set.numbering.push(NumDef { id, levels, abstract_id, raw: (a.to_xml(), n.to_xml()) });
        }
    }

    fn notes_and_comments(&mut self) {
        if let Some(root) = self.files.get("word/footnotes.xml").and_then(|b| parse(b).ok()) {
            for f in root.children("footnote") {
                if matches!(f.attr("type"), Some("separator" | "continuationSeparator" | "continuationNotice")) {
                    continue;
                }
                let blocks = self.blocks(f, "word/footnotes.xml");
                let idx = self.doc.add_story(StoryKind::Footnote, if blocks.is_empty() { vec![Block::Para(Para::default())] } else { blocks });
                self.note_ids.insert(f.attr("id").unwrap_or("").to_string(), idx);
            }
        }
        // Endnotes: their ids are keyed with an "e" (they repeat footnote ids).
        if let Some(root) = self.files.get("word/endnotes.xml").and_then(|b| parse(b).ok()) {
            for f in root.children("endnote") {
                if matches!(f.attr("type"), Some("separator" | "continuationSeparator" | "continuationNotice")) {
                    continue;
                }
                let blocks = self.blocks(f, "word/endnotes.xml");
                let idx = self.doc.add_story(StoryKind::Endnote, if blocks.is_empty() { vec![Block::Para(Para::default())] } else { blocks });
                self.note_ids.insert(format!("e{}", f.attr("id").unwrap_or("")), idx);
            }
        }
        // Replies and resolved state: commentsExtended.xml, by the id of each comment's last paragraph.
        let mut ex: HashMap<String, (Option<String>, bool)> = HashMap::new();
        if let Some(root) = self.files.get("word/commentsExtended.xml").and_then(|b| parse(b).ok()) {
            for c in root.children("commentEx") {
                if let Some(id) = c.attr("paraId") {
                    ex.insert(id.to_string(), (c.attr("paraIdParent").map(String::from), matches!(c.attr("done"), Some("1" | "true"))));
                }
            }
        }
        let mut para_ids: HashMap<String, u32> = HashMap::new();
        let mut parents: Vec<(u32, String)> = Vec::new();
        if let Some(root) = self.files.get("word/comments.xml").and_then(|b| parse(b).ok()) {
            for c in root.children("comment") {
                let pid = c.children("p").last().and_then(|p| p.attr("paraId")).map(String::from);
                let blocks = self.blocks(c, "word/comments.xml");
                let story = self.doc.add_story(StoryKind::Comment, if blocks.is_empty() { vec![Block::Para(Para::default())] } else { blocks });
                self.doc.set.comments.push(Comment {
                    author: c.attr("author").unwrap_or("").into(),
                    initials: c.attr("initials").unwrap_or("").into(),
                    date: c.attr("date").unwrap_or("").into(),
                    story,
                    resolved: false,
                    parent: 0,
                });
                let id = self.doc.set.comments.len() as u32;
                self.comment_ids.insert(c.attr("id").unwrap_or("").to_string(), id);
                if let Some((parent, done)) = pid.as_ref().and_then(|p| ex.get(p)) {
                    self.doc.set.comments[id as usize - 1].resolved = *done;
                    if let Some(pp) = parent {
                        parents.push((id, pp.clone()));
                    }
                }
                if let Some(p) = pid {
                    para_ids.insert(p, id);
                }
            }
        }
        for (id, pp) in parents {
            if let Some(&parent) = para_ids.get(&pp) {
                self.doc.set.comments[id as usize - 1].parent = parent;
            }
        }
    }
}

struct PState {
    comments: Vec<u32>,
    /// 0 none, 1 in the code, 2 showing the result, 3 skipping the result (it is an object).
    field: u8,
    field_code: String,
    field_obj: Option<Inline>,
}

fn push_text(p: &mut Para, t: &str, props: CharProps) {
    if t.is_empty() {
        return;
    }
    // Unicode separators that would end the paragraph for the shaper.
    let t = t.replace(['\n', '\r'], " ");
    p.text.push_str(&t);
    p.runs.push(Run { len: t.len(), props, obj: None });
}

fn push_obj(p: &mut Para, o: Inline, props: CharProps) {
    p.text.push(OBJ);
    p.runs.push(Run { len: OBJ.len_utf8(), props, obj: Some(o) });
}

pub fn unzip(bytes: &[u8]) -> Result<HashMap<String, Vec<u8>>, String> {
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(bytes)).map_err(|e| format!("not a .docx (zip): {e}"))?;
    let mut files = HashMap::new();
    for i in 0..z.len() {
        let mut f = z.by_index(i).map_err(|e| e.to_string())?;
        if f.is_dir() {
            continue;
        }
        let mut v = Vec::with_capacity(f.size() as usize);
        f.read_to_end(&mut v).map_err(|e| e.to_string())?;
        let name = f.name().map_err(|e| e.to_string())?.trim_start_matches('/').to_string();
        files.insert(name, v);
    }
    Ok(files)
}

/// Opens a .docx.
pub fn read(bytes: &[u8]) -> Result<Document, String> {
    let files = unzip(bytes)?;
    // The main part (usually word/document.xml).
    let main = rels(&files, "")
        .values()
        .find(|r| r.0 == "officeDocument")
        .map(|r| r.1.clone())
        .unwrap_or_else(|| "word/document.xml".into());
    let root = parse(files.get(&main).ok_or("no word/document.xml")?)?;
    let mut doc = Document::new();
    doc.set.styles.clear();
    doc.set.sections.clear();
    doc.set.default_tab = 36.0;
    doc.set.hyphenate = false;
    let mut theme = (String::new(), String::new());
    if let Some(t) = files.iter().find(|(k, _)| k.starts_with("word/theme/") && k.ends_with(".xml")).and_then(|(_, b)| parse(b).ok()) {
        let latin = |tag: &str| t.find(tag).and_then(|f| f.child("latin")).and_then(|l| l.attr("typeface")).unwrap_or("").to_string();
        theme = (latin("majorFont"), latin("minorFont"));
    }
    let mut rd = Rd { files: &files, doc, theme, rev_ids: HashMap::new(), comment_ids: HashMap::new(), note_ids: HashMap::new(), media_used: HashMap::new(), hf: HashMap::new() };
    rd.styles();
    rd.numbering();
    rd.notes_and_comments();
    if let Some(s) = files.get("word/settings.xml") {
        if let Ok(set) = parse(s) {
            rd.doc.set.default_tab = tw(set.val("defaultTabStop")).unwrap_or(36.0);
            rd.doc.set.hyphenate = set.flag("autoHyphenation").unwrap_or(false);
            rd.doc.set.even_odd = set.flag("evenAndOddHeaders").unwrap_or(false);
            rd.doc.set.track_changes = set.flag("trackRevisions").unwrap_or(false);
        }
        rd.doc.extra.insert("docx.settings".into(), String::from_utf8_lossy(s).into_owned());
    }
    let mut body = rd.blocks(&root, &main);
    if body.is_empty() {
        body.push(Block::Para(Para::default()));
    }
    // The default paragraph style may have another id (localized Word: "Normalny", "Standard").
    rd.doc.set.normal = rd.doc.extra.get("docx.normal").map(|n| n.as_str().into());
    rd.doc.stories[0].blocks = body;
    if rd.doc.set.sections.is_empty() {
        rd.doc.set.sections.push(Section::default());
    }
    // A section without its own header or footer continues the previous one's.
    for i in 1..rd.doc.set.sections.len() {
        let prev = rd.doc.set.sections[i - 1].clone();
        let s = &mut rd.doc.set.sections[i];
        for k in 0..3 {
            s.header[k] = s.header[k].or(prev.header[k]);
            s.footer[k] = s.footer[k].or(prev.footer[k]);
        }
    }
    // Document root attributes (namespaces, mc:Ignorable) for writing back.
    let attrs: String = root.attrs.iter().map(|(k, v)| format!(" {k}=\"{}\"", esc(v))).collect();
    rd.doc.extra.insert("docx.rootattrs".into(), attrs);
    if let Some(core) = files.get("docProps/core.xml").and_then(|b| parse(b).ok()) {
        let g = |t: &str| core.child(t).map(|e| e.text()).unwrap_or_default();
        rd.doc.set.meta = Meta { title: g("title"), author: g("creator"), subject: g("subject"), keywords: g("keywords"), created: g("created") };
    }
    // Parts we keep as they are.
    let regenerated = |k: &str| {
        k == main
            || k == "[Content_Types].xml"
            || k.starts_with("word/_rels/")
            || k.starts_with("word/media/")
            || k.starts_with("word/header")
            || k.starts_with("word/footer")
            || k.starts_with("word/comments")
            || k.starts_with("word/charts/")
            || k.starts_with("word/embeddings/")
            || k.starts_with("word/diagrams/")
            || k == "word/styles.xml"
            || k == "word/numbering.xml"
            || k == "word/footnotes.xml"
            || k == "word/endnotes.xml"
            || k == "word/settings.xml"
            || k == "word/people.xml"
            || k == "docProps/core.xml"
            || k == "_rels/.rels"
            || k.starts_with("word/glossary/")
    };
    let mut keep: Vec<(String, Vec<u8>)> = files.iter().filter(|(k, _)| !regenerated(k)).map(|(k, v)| (k.clone(), v.clone())).collect();
    keep.sort_by(|a, b| a.0.cmp(&b.0));
    let mut doc = rd.doc;
    doc.keep = keep;
    if let Some(ct) = files.get("[Content_Types].xml") {
        doc.extra.insert("docx.contenttypes".into(), String::from_utf8_lossy(ct).into_owned());
    }
    // Relationships of the main part to kept parts (theme, fontTable, webSettings, customXml...).
    let kept: Vec<String> = rels(&files, &main)
        .into_iter()
        .filter(|(_, (_, target, ext))| !ext && doc.keep.iter().any(|(k, _)| k == target))
        .map(|(id, (ty, target, _))| format!("{id}\u{1}{ty}\u{1}{}", target.strip_prefix("word/").unwrap_or(&format!("../{target}"))))
        .collect();
    doc.extra.insert("docx.keptrels".into(), kept.join("\u{2}"));
    Ok(doc)
}

// ---------------------------------------------------------------- writing

const NS: &str = r#" xmlns:wpc="http://schemas.microsoft.com/office/word/2010/wordprocessingCanvas" xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006" xmlns:o="urn:schemas-microsoft-com:office:office" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math" xmlns:v="urn:schemas-microsoft-com:vml" xmlns:wp14="http://schemas.microsoft.com/office/word/2010/wordprocessingDrawing" xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" xmlns:w10="urn:schemas-microsoft-com:office:word" xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:w14="http://schemas.microsoft.com/office/word/2010/wordml" xmlns:w15="http://schemas.microsoft.com/office/word/2012/wordml" xmlns:wpg="http://schemas.microsoft.com/office/word/2010/wordprocessingGroup" xmlns:wps="http://schemas.microsoft.com/office/word/2010/wordprocessingShape" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture" mc:Ignorable="w14 w15 wp14""#;

fn n(v: f32) -> String {
    format!("{}", (v * TW).round() as i64)
}

fn hexc(c: u32) -> String {
    format!("{c:06X}")
}

/// Relationships of one part being written (images, links, headers).
#[derive(Default)]
struct PartRels {
    items: Vec<(String, String, String, bool)>, // id, type, target, external
}

impl PartRels {
    fn add(&mut self, ty: &str, target: &str, ext: bool) -> String {
        if let Some(r) = self.items.iter().find(|r| r.1 == ty && r.2 == target) {
            return r.0.clone();
        }
        let id = format!("rIdIw{}", self.items.len() + 1);
        self.items.push((id.clone(), ty.into(), target.into(), ext));
        id
    }
    fn xml(&self, extra: &str) -> String {
        let mut s = String::from(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">"#);
        s.push_str(extra);
        for (id, ty, target, ext) in &self.items {
            let ns = if ty == "comments" || ty == "footnotes" || ty == "endnotes" || ty == "styles" || ty == "numbering" || ty == "settings" || ty == "header" || ty == "footer" || ty == "image" || ty == "hyperlink" || ty == "theme" || ty == "fontTable" || ty == "webSettings" {
                "http://schemas.openxmlformats.org/officeDocument/2006/relationships/"
            } else {
                ""
            };
            s.push_str(&format!(r#"<Relationship Id="{id}" Type="{ns}{ty}" Target="{}"{}/>"#, esc(target), if *ext { r#" TargetMode="External""# } else { "" }));
        }
        s.push_str("</Relationships>");
        s
    }
}

struct Wr<'a> {
    doc: &'a Document,
    media_out: HashMap<Arc<str>, String>, // media key -> word/media/name
    note_ids: HashMap<usize, usize>,
    /// Writing endnotes.xml: note marks are endnoteRef.
    endnotes: bool,
    draw_id: u32,
    rev_id: u32,
}

fn rpr_xml(c: &CharProps) -> String {
    let mut s = String::new();
    if let Some(v) = &c.style {
        s += &format!(r#"<w:rStyle w:val="{}"/>"#, esc(v));
    }
    if let Some(f) = &c.font {
        let f = esc(f);
        s += &format!(r#"<w:rFonts w:ascii="{f}" w:hAnsi="{f}" w:eastAsia="{f}" w:cs="{f}"/>"#);
    }
    let flag = |s: &mut String, t: &str, v: Option<bool>| {
        if let Some(v) = v {
            *s += &if v { format!("<w:{t}/>") } else { format!(r#"<w:{t} w:val="0"/>"#) };
        }
    };
    flag(&mut s, "b", c.bold);
    flag(&mut s, "i", c.italic);
    flag(&mut s, "caps", c.caps);
    flag(&mut s, "strike", c.strike);
    if let Some(col) = c.color {
        s += &format!(r#"<w:color w:val="{}"/>"#, hexc(col));
    }
    if let Some(sz) = c.size {
        let h = (sz * 2.0).round() as i32;
        s += &format!(r#"<w:sz w:val="{h}"/><w:szCs w:val="{h}"/>"#);
    }
    if let Some(h) = c.highlight {
        match highlight_name(h) {
            Some(name) => s += &format!(r#"<w:highlight w:val="{name}"/>"#),
            None => s += &format!(r#"<w:shd w:val="clear" w:color="auto" w:fill="{}"/>"#, hexc(h)),
        }
    }
    if let Some(u) = c.underline {
        s += &format!(r#"<w:u w:val="{}"/>"#, if u { "single" } else { "none" });
    }
    if let Some(v) = c.valign {
        s += &format!(r#"<w:vertAlign w:val="{}"/>"#, match v {
            1 => "superscript",
            -1 => "subscript",
            _ => "baseline",
        });
    }
    if let Some(l) = &c.lang {
        s += &format!(r#"<w:lang w:val="{}"/>"#, esc(l));
    }
    if s.is_empty() { s } else { format!("<w:rPr>{s}</w:rPr>") }
}

fn ppr_inner(p: &ParaProps) -> String {
    let mut s = String::new();
    if let Some(v) = &p.style {
        s += &format!(r#"<w:pStyle w:val="{}"/>"#, esc(v));
    }
    let flag = |s: &mut String, t: &str, v: Option<bool>| {
        if let Some(v) = v {
            *s += &if v { format!("<w:{t}/>") } else { format!(r#"<w:{t} w:val="0"/>"#) };
        }
    };
    flag(&mut s, "keepNext", p.keep_next);
    flag(&mut s, "keepLines", p.keep_lines);
    flag(&mut s, "pageBreakBefore", p.page_break_before);
    if let Some((id, l)) = p.num {
        s += &format!(r#"<w:numPr><w:ilvl w:val="{l}"/><w:numId w:val="{id}"/></w:numPr>"#);
    }
    if let Some(b) = p.border {
        s += &format!(r#"<w:pBdr><w:bottom w:val="single" w:sz="{}" w:space="1" w:color="{}"/></w:pBdr>"#, (b.width * 8.0).round() as i32, hexc(b.color));
    }
    if let Some(c) = p.shading {
        s += &format!(r#"<w:shd w:val="clear" w:color="auto" w:fill="{}"/>"#, hexc(c));
    }
    if let Some(tabs) = &p.tabs {
        if !tabs.is_empty() {
            s += "<w:tabs>";
            for t in tabs {
                let k = match t.kind {
                    TabKind::Left => "left",
                    TabKind::Center => "center",
                    TabKind::Right => "right",
                    TabKind::Decimal => "decimal",
                };
                s += &format!(r#"<w:tab w:val="{k}"{} w:pos="{}"/>"#, if t.leader { r#" w:leader="dot""# } else { "" }, n(t.pos));
            }
            s += "</w:tabs>";
        }
    }
    if p.space_before.is_some() || p.space_after.is_some() || p.line.is_some() {
        s += "<w:spacing";
        if let Some(v) = p.space_before {
            s += &format!(r#" w:before="{}""#, n(v));
        }
        if let Some(v) = p.space_after {
            s += &format!(r#" w:after="{}""#, n(v));
        }
        match p.line {
            Some(LineSpacing::Auto(m)) => s += &format!(r#" w:line="{}" w:lineRule="auto""#, (m * 240.0).round() as i32),
            Some(LineSpacing::Exact(v)) => s += &format!(r#" w:line="{}" w:lineRule="exact""#, n(v)),
            Some(LineSpacing::AtLeast(v)) => s += &format!(r#" w:line="{}" w:lineRule="atLeast""#, n(v)),
            None => {}
        }
        s += "/>";
    }
    if p.indent_left.is_some() || p.indent_right.is_some() || p.indent_first.is_some() {
        s += "<w:ind";
        if let Some(v) = p.indent_left {
            s += &format!(r#" w:left="{}""#, n(v));
        }
        if let Some(v) = p.indent_right {
            s += &format!(r#" w:right="{}""#, n(v));
        }
        match p.indent_first {
            Some(v) if v >= 0.0 => s += &format!(r#" w:firstLine="{}""#, n(v)),
            Some(v) => s += &format!(r#" w:hanging="{}""#, n(-v)),
            None => {}
        }
        s += "/>";
    }
    if let Some(a) = p.align {
        s += &format!(r#"<w:jc w:val="{}"/>"#, match a {
            Align::Left => "left",
            Align::Center => "center",
            Align::Right => "right",
            Align::Justify => "both",
        });
    }
    if let Some(l) = p.outline {
        s += &format!(r#"<w:outlineLvl w:val="{l}"/>"#);
    }
    s
}

/// `w:drawing` around a DrawingML graphic: inline, or anchored with the float's offset and wrapping.
fn drawing_xml(float: Option<Float>, cx: i64, cy: i64, id: u32, graphic: &str) -> String {
    match float {
        None => format!(r#"<w:drawing><wp:inline distT="0" distB="0" distL="0" distR="0"><wp:extent cx="{cx}" cy="{cy}"/><wp:effectExtent l="0" t="0" r="0" b="0"/>{graphic}</wp:inline></w:drawing>"#),
        Some(f) => {
            let wrap = match f.wrap {
                Wrap::Square => r#"<wp:wrapSquare wrapText="bothSides"/>"#,
                Wrap::Tight => r#"<wp:wrapTight wrapText="bothSides"><wp:wrapPolygon edited="0"><wp:start x="0" y="0"/><wp:lineTo x="0" y="21600"/><wp:lineTo x="21600" y="21600"/><wp:lineTo x="21600" y="0"/><wp:lineTo x="0" y="0"/></wp:wrapPolygon></wp:wrapTight>"#,
                Wrap::TopBottom => "<wp:wrapTopAndBottom/>",
                Wrap::None => "<wp:wrapNone/>",
            };
            format!(
                r#"<w:drawing><wp:anchor distT="0" distB="0" distL="114300" distR="114300" simplePos="0" relativeHeight="{id}" behindDoc="0" locked="0" layoutInCell="1" allowOverlap="1"><wp:simplePos x="0" y="0"/><wp:positionH relativeFrom="column"><wp:posOffset>{}</wp:posOffset></wp:positionH><wp:positionV relativeFrom="paragraph"><wp:posOffset>{}</wp:posOffset></wp:positionV><wp:extent cx="{cx}" cy="{cy}"/><wp:effectExtent l="0" t="0" r="0" b="0"/>{wrap}{graphic}</wp:anchor></w:drawing>"#,
                (f.x * EMU).round() as i64,
                (f.y * EMU).round() as i64
            )
        }
    }
}

impl<'a> Wr<'a> {
    fn image(&mut self, img: &ImageRef, rels: &mut PartRels) -> String {
        let target = self.media_out.entry(img.media.clone()).or_insert_with(|| {
            let name = img.media.rsplit('/').next().unwrap_or("image.png").to_string();
            format!("media/{name}")
        });
        let rid = rels.add("image", &target.clone(), false);
        self.draw_id += 1;
        let id = self.draw_id;
        let (cx, cy) = ((img.w * EMU).round() as i64, (img.h * EMU).round() as i64);
        let descr = esc(img.descr.as_deref().unwrap_or(""));
        let graphic = format!(
            r#"<wp:docPr id="{id}" name="Picture {id}" descr="{descr}"/><wp:cNvGraphicFramePr><a:graphicFrameLocks noChangeAspect="1"/></wp:cNvGraphicFramePr><a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/picture"><pic:pic><pic:nvPicPr><pic:cNvPr id="{id}" name="Picture {id}"/><pic:cNvPicPr/></pic:nvPicPr><pic:blipFill><a:blip r:embed="{rid}"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill><pic:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="{cx}" cy="{cy}"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></pic:spPr></pic:pic></a:graphicData></a:graphic>"#
        );
        drawing_xml(img.float, cx, cy, id, &graphic)
    }

    /// A rectangle, ellipse or text box: `wps:wsp` in a drawing, its text in `wps:txbx`.
    fn shape(&mut self, sh: &ShapeRef, rels: &mut PartRels) -> String {
        self.draw_id += 1;
        let id = self.draw_id;
        let (cx, cy) = ((sh.w * EMU).round() as i64, (sh.h * EMU).round() as i64);
        let doc = self.doc;
        let text = sh.story.and_then(|s| doc.stories.get(s)).filter(|s| s.kind == StoryKind::TextBox).map(|st| self.blocks(&st.blocks, rels, &[], false));
        let fill = sh.fill.map(|c| format!(r#"<a:solidFill><a:srgbClr val="{c:06X}"/></a:solidFill>"#)).unwrap_or_else(|| "<a:noFill/>".into());
        let ln = match sh.line {
            Some(b) => format!(r#"<a:ln w="{}"><a:solidFill><a:srgbClr val="{:06X}"/></a:solidFill></a:ln>"#, (b.width * EMU).round() as i64, b.color),
            None => "<a:ln><a:noFill/></a:ln>".into(),
        };
        let (li, ti) = ((sh.inset[0] * EMU).round() as i64, (sh.inset[1] * EMU).round() as i64);
        let txbx = text.as_ref().map(|t| format!("<wps:txbx><w:txbxContent>{t}</w:txbxContent></wps:txbx>")).unwrap_or_default();
        let graphic = format!(
            r#"<wp:docPr id="{id}" name="Shape {id}"/><wp:cNvGraphicFramePr/><a:graphic><a:graphicData uri="http://schemas.microsoft.com/office/word/2010/wordprocessingShape"><wps:wsp><wps:cNvSpPr{}/><wps:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="{cx}" cy="{cy}"/></a:xfrm><a:prstGeom prst="{}"><a:avLst/></a:prstGeom>{fill}{ln}</wps:spPr>{txbx}<wps:bodyPr rot="0" vert="horz" wrap="square" lIns="{li}" tIns="{ti}" rIns="{li}" bIns="{ti}" anchor="t"><a:noAutofit/></wps:bodyPr></wps:wsp></a:graphicData></a:graphic>"#,
            if text.is_some() { r#" txBox="1""# } else { "" },
            esc(&sh.prst)
        );
        drawing_xml(Some(sh.float), cx, cy, id, &graphic)
    }

    /// The end of comment `c`'s range and its reference, then its replies' (Word threads them
    /// through commentsExtended.xml).
    fn comment_end(&self, c: u32) -> String {
        let mut s = format!(r#"<w:commentRangeEnd w:id="{0}"/><w:r><w:rPr><w:rStyle w:val="CommentReference"/></w:rPr><w:commentReference w:id="{0}"/></w:r>"#, c - 1);
        for (i, r) in self.doc.set.comments.iter().enumerate().filter(|(_, r)| r.parent == c) {
            let _ = r;
            s += &format!(r#"<w:commentRangeStart w:id="{i}"/><w:commentRangeEnd w:id="{i}"/><w:r><w:rPr><w:rStyle w:val="CommentReference"/></w:rPr><w:commentReference w:id="{i}"/></w:r>"#);
        }
        s
    }

    fn para(&mut self, p: &Para, rels: &mut PartRels, sect: Option<String>, note_mark: bool) -> String {
        let mut s = String::from("<w:p>");
        let mut pp = ppr_inner(&p.props);
        if let Some(m) = &p.props.mark {
            pp += &rpr_xml(m);
        }
        if let Some(sx) = sect {
            pp += &sx;
        }
        if !pp.is_empty() {
            s += &format!("<w:pPr>{pp}</w:pPr>");
        }
        if note_mark {
            s += r#"<w:r><w:rPr><w:rStyle w:val="FootnoteReference"/></w:rPr><w:footnoteRef/></w:r><w:r><w:t xml:space="preserve"> </w:t></w:r>"#;
            if self.endnotes {
                s = s.replace("w:footnoteRef/", "w:endnoteRef/");
            }
        }
        let mut open_comments: Vec<u32> = Vec::new();
        let mut cur_link: Option<Arc<str>> = None;
        let mut cur_rev: u32 = 0;
        for (start, r) in p.spans() {
            // Comment ranges.
            if r.props.comment != 0 && !open_comments.contains(&r.props.comment) {
                s += &format!(r#"<w:commentRangeStart w:id="{}"/>"#, r.props.comment - 1);
                open_comments.push(r.props.comment);
            }
            let ended: Vec<u32> = open_comments.iter().copied().filter(|c| *c != r.props.comment).collect();
            // Revision and link wrappers change.
            if r.props.rev != cur_rev || r.props.link != cur_link {
                if cur_link.is_some() {
                    s += "</w:hyperlink>";
                }
                if cur_rev != 0 {
                    s += if self.doc.set.revisions[cur_rev as usize - 1].kind == RevKind::Insert { "</w:ins>" } else { "</w:del>" };
                }
                for c in &ended {
                    s += &self.comment_end(*c);
                }
                open_comments.retain(|c| !ended.contains(c));
                cur_rev = r.props.rev;
                cur_link = r.props.link.clone();
                if cur_rev != 0 {
                    let rv = &self.doc.set.revisions[cur_rev as usize - 1];
                    self.rev_id += 1;
                    s += &format!(r#"<w:{} w:id="{}" w:author="{}" w:date="{}">"#, if rv.kind == RevKind::Insert { "ins" } else { "del" }, self.rev_id, esc(&rv.author), esc(&rv.date));
                }
                if let Some(l) = &cur_link {
                    if let Some(a) = l.strip_prefix('#') {
                        s += &format!(r#"<w:hyperlink w:anchor="{}">"#, esc(a));
                    } else {
                        let id = rels.add("hyperlink", l, true);
                        s += &format!(r#"<w:hyperlink r:id="{id}">"#);
                    }
                }
            } else {
                for c in &ended {
                    s += &self.comment_end(*c);
                }
                open_comments.retain(|c| !ended.contains(c));
            }
            let mut props = r.props.clone();
            props.link = None;
            props.comment = 0;
            props.rev = 0;
            let rp = rpr_xml(&props);
            let deleted = cur_rev != 0 && self.doc.set.revisions[cur_rev as usize - 1].kind == RevKind::Delete;
            match &r.obj {
                Some(Inline::Image(img)) => s += &format!("<w:r>{rp}{}</w:r>", self.image(img, rels)),
                Some(Inline::Shape(sh)) => s += &format!("<w:r>{rp}{}</w:r>", self.shape(sh, rels)),
                // The equation as it was read (OMML sits in the paragraph, not in a run).
                Some(Inline::Math(m)) => s += &m.raw,
                Some(Inline::PageNum) => s += &format!(r#"<w:fldSimple w:instr=" PAGE "><w:r>{rp}<w:t>1</w:t></w:r></w:fldSimple>"#),
                Some(Inline::PageCount) => s += &format!(r#"<w:fldSimple w:instr=" NUMPAGES "><w:r>{rp}<w:t>1</w:t></w:r></w:fldSimple>"#),
                Some(Inline::Bookmark(n)) => {
                    self.draw_id += 1;
                    s += &format!(r#"<w:bookmarkStart w:id="{0}" w:name="{1}"/><w:bookmarkEnd w:id="{0}"/>"#, self.draw_id, esc(n));
                }
                // ponytail: the result is the text, or "1" for pages (Word and LibreOffice update fields).
                Some(Inline::Ref { name, page }) => {
                    let (code, res) = if *page { ("PAGEREF", "1".to_string()) } else { ("REF", self.doc.bookmark_text(name)) };
                    s += &format!(r#"<w:fldSimple w:instr=" {code} {} \h "><w:r>{rp}<w:t xml:space="preserve">{}</w:t></w:r></w:fldSimple>"#, esc(name), esc(&res));
                }
                Some(Inline::Note(story)) => {
                    let id = self.note_ids.get(story).copied().unwrap_or(1);
                    let tag = if self.doc.stories.get(*story).is_some_and(|x| x.kind == StoryKind::Endnote) { "endnoteReference" } else { "footnoteReference" };
                    s += &format!(r#"<w:r>{rp}<w:{tag} w:id="{id}"/></w:r>"#);
                }
                None => {
                    s += &format!("<w:r>{rp}");
                    let text = &p.text[start..start + r.len];
                    let mut buf = String::new();
                    let tt = if deleted { "w:delText" } else { "w:t" };
                    let flush = |s: &mut String, buf: &mut String| {
                        if !buf.is_empty() {
                            *s += &format!(r#"<{tt} xml:space="preserve">{}</{tt}>"#, esc(buf));
                            buf.clear();
                        }
                    };
                    for c in text.chars() {
                        match c {
                            '\t' => {
                                flush(&mut s, &mut buf);
                                s += "<w:tab/>";
                            }
                            LINE_BREAK => {
                                flush(&mut s, &mut buf);
                                s += "<w:br/>";
                            }
                            PAGE_BREAK => {
                                flush(&mut s, &mut buf);
                                s += r#"<w:br w:type="page"/>"#;
                            }
                            '\u{00AD}' => {
                                flush(&mut s, &mut buf);
                                s += "<w:softHyphen/>";
                            }
                            '\u{2011}' => {
                                flush(&mut s, &mut buf);
                                s += "<w:noBreakHyphen/>";
                            }
                            OBJ => {}
                            c => buf.push(c),
                        }
                    }
                    flush(&mut s, &mut buf);
                    s += "</w:r>";
                }
            }
        }
        if cur_link.is_some() {
            s += "</w:hyperlink>";
        }
        if cur_rev != 0 {
            s += if self.doc.set.revisions[cur_rev as usize - 1].kind == RevKind::Insert { "</w:ins>" } else { "</w:del>" };
        }
        for c in open_comments {
            s += &self.comment_end(c);
        }
        s += "</w:p>";
        s
    }

    fn table(&mut self, t: &Table, rels: &mut PartRels) -> String {
        let mut s = String::from("<w:tbl><w:tblPr>");
        if let Some(st) = &t.style {
            s += &format!(r#"<w:tblStyle w:val="{}"/>"#, esc(st));
        }
        s += &format!(r#"<w:tblW w:w="{}" w:type="dxa"/>"#, n(t.grid.iter().sum()));
        match t.align {
            Align::Center => s += r#"<w:jc w:val="center"/>"#,
            Align::Right => s += r#"<w:jc w:val="right"/>"#,
            _ => {}
        }
        if t.indent != 0.0 {
            s += &format!(r#"<w:tblInd w:w="{}" w:type="dxa"/>"#, n(t.indent));
        }
        let b = |name: &str, bd: Border| {
            if bd.width <= 0.0 {
                format!(r#"<w:{name} w:val="nil"/>"#)
            } else {
                format!(r#"<w:{name} w:val="single" w:sz="{}" w:space="0" w:color="{}"/>"#, (bd.width * 8.0).round() as i32, hexc(bd.color))
            }
        };
        s += "<w:tblBorders>";
        for side in ["top", "left", "bottom", "right", "insideH", "insideV"] {
            s += &b(side, t.border);
        }
        s += "</w:tblBorders>";
        s += &format!(r#"<w:tblLayout w:type="fixed"/><w:tblCellMar><w:left w:w="{0}" w:type="dxa"/><w:right w:w="{0}" w:type="dxa"/></w:tblCellMar><w:tblLook w:val="04A0" w:firstRow="1" w:lastRow="0" w:firstColumn="1" w:lastColumn="0" w:noHBand="0" w:noVBand="1"/></w:tblPr><w:tblGrid>"#, n(t.pad));
        for g in &t.grid {
            s += &format!(r#"<w:gridCol w:w="{}"/>"#, n(*g));
        }
        s += "</w:tblGrid>";
        for row in &t.rows {
            s += "<w:tr>";
            if row.height.is_some() || row.header {
                s += "<w:trPr>";
                if let Some(h) = row.height {
                    s += &format!(r#"<w:trHeight w:val="{}"/>"#, n(h));
                }
                if row.header {
                    s += "<w:tblHeader/>";
                }
                s += "</w:trPr>";
            }
            let mut col = 0;
            for c in &row.cells {
                let w: f32 = t.grid[col.min(t.grid.len())..(col + c.span as usize).min(t.grid.len())].iter().sum();
                col += c.span as usize;
                s += &format!(r#"<w:tc><w:tcPr><w:tcW w:w="{}" w:type="dxa"/>"#, n(w));
                if c.span > 1 {
                    s += &format!(r#"<w:gridSpan w:val="{}"/>"#, c.span);
                }
                match c.vmerge {
                    VMerge::Restart => s += r#"<w:vMerge w:val="restart"/>"#,
                    VMerge::Continue => s += "<w:vMerge/>",
                    VMerge::None => {}
                }
                if c.borders.iter().any(|b| b.is_some()) {
                    s += "<w:tcBorders>";
                    for (i, side) in ["top", "right", "bottom", "left"].iter().enumerate() {
                        if let Some(bd) = c.borders[i] {
                            s += &b(side, bd);
                        }
                    }
                    s += "</w:tcBorders>";
                }
                if let Some(sh) = c.shading {
                    s += &format!(r#"<w:shd w:val="clear" w:color="auto" w:fill="{}"/>"#, hexc(sh));
                }
                match c.valign {
                    1 => s += r#"<w:vAlign w:val="center"/>"#,
                    2 => s += r#"<w:vAlign w:val="bottom"/>"#,
                    _ => {}
                }
                s += "</w:tcPr>";
                let inner = self.blocks(&c.blocks, rels, &[], false);
                s += &inner;
                // A cell must end with a paragraph.
                if !matches!(c.blocks.last(), Some(Block::Para(_))) {
                    s += "<w:p/>";
                }
                s += "</w:tc>";
            }
            s += "</w:tr>";
        }
        s += "</w:tbl>";
        s
    }

    /// `sections`: (block index → sectPr XML) for paragraphs that end a section.
    fn blocks(&mut self, blocks: &[Block], rels: &mut PartRels, sections: &[(usize, String)], note: bool) -> String {
        let mut s = String::new();
        for (i, b) in blocks.iter().enumerate() {
            match b {
                Block::Para(p) => {
                    let sect = sections.iter().find(|x| x.0 == i).map(|x| x.1.clone());
                    s += &self.para(p, rels, sect, note && i == 0);
                }
                Block::Table(t) => {
                    s += &self.table(t, rels);
                    if let Some((_, sx)) = sections.iter().find(|x| x.0 == i) {
                        s += &format!("<w:p><w:pPr>{sx}</w:pPr></w:p>");
                    }
                }
            }
        }
        s
    }

    fn sect_pr(&self, sec: &Section, refs: &str) -> String {
        let p = &sec.page;
        let mut s = String::from("<w:sectPr>");
        s += refs;
        if sec.continuous {
            s += r#"<w:type w:val="continuous"/>"#;
        }
        s += &format!(r#"<w:pgSz w:w="{}" w:h="{}"{}/>"#, n(p.width), n(p.height), if p.landscape() { r#" w:orient="landscape""# } else { "" });
        s += &format!(r#"<w:pgMar w:top="{}" w:right="{}" w:bottom="{}" w:left="{}" w:header="{}" w:footer="{}" w:gutter="0"/>"#, n(p.margin[0]), n(p.margin[1]), n(p.margin[2]), n(p.margin[3]), n(p.header), n(p.footer));
        if let Some(st) = sec.page_start {
            s += &format!(r#"<w:pgNumType w:start="{st}"/>"#);
        }
        if sec.raw.is_empty() {
            s += r#"<w:cols w:space="708"/>"#;
        } else {
            s += &sec.raw;
        }
        if sec.title_page {
            s += "<w:titlePg/>";
        }
        s += "</w:sectPr>";
        s
    }
}

fn style_xml(s: &Style) -> String {
    if !s.raw.is_empty() {
        return s.raw.clone();
    }
    let ty = match s.kind {
        StyleKind::Para => "paragraph",
        StyleKind::Char => "character",
        StyleKind::Table => "table",
        StyleKind::Numbering => "numbering",
    };
    let mut x = format!(r#"<w:style w:type="{ty}"{} w:styleId="{}"><w:name w:val="{}"/>"#, if &*s.id == "Normal" { r#" w:default="1""# } else { "" }, esc(&s.id), esc(&s.name));
    if let Some(b) = &s.based_on {
        x += &format!(r#"<w:basedOn w:val="{}"/>"#, esc(b));
    }
    if let Some(nx) = &s.next {
        x += &format!(r#"<w:next w:val="{}"/>"#, esc(nx));
    }
    if s.quick {
        x += "<w:qFormat/>";
    }
    let pp = ppr_inner(&s.para);
    if !pp.is_empty() {
        x += &format!("<w:pPr>{pp}</w:pPr>");
    }
    x += &rpr_xml(&s.chr);
    x += "</w:style>";
    x
}

fn numbering_xml(doc: &Document) -> String {
    let mut s = format!(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:numbering{NS}>"#);
    let mut done = std::collections::HashSet::new();
    for d in &doc.set.numbering {
        let aid = if d.abstract_id >= 100000 { d.id + 50000 } else { d.abstract_id };
        if !d.raw.0.is_empty() {
            if done.insert(d.raw.0.clone()) {
                s += &d.raw.0;
            }
            continue;
        }
        if !done.insert(format!("gen{aid}")) {
            continue;
        }
        s += &format!(r#"<w:abstractNum w:abstractNumId="{aid}"><w:multiLevelType w:val="hybridMultilevel"/>"#);
        for (i, l) in d.levels.iter().enumerate() {
            let fmt = match l.format {
                NumFormat::Bullet => "bullet",
                NumFormat::Decimal => "decimal",
                NumFormat::LowerLetter => "lowerLetter",
                NumFormat::UpperLetter => "upperLetter",
                NumFormat::LowerRoman => "lowerRoman",
                NumFormat::UpperRoman => "upperRoman",
                NumFormat::None => "none",
            };
            s += &format!(r#"<w:lvl w:ilvl="{i}"><w:start w:val="{}"/><w:numFmt w:val="{fmt}"/><w:lvlText w:val="{}"/><w:lvlJc w:val="left"/><w:pPr><w:ind w:left="{}" w:hanging="{}"/></w:pPr>"#, l.start, esc(&l.text), n(l.indent), n(l.hanging));
            if let Some(f) = &l.font {
                s += &format!(r#"<w:rPr><w:rFonts w:ascii="{0}" w:hAnsi="{0}" w:hint="default"/></w:rPr>"#, esc(f));
            }
            s += "</w:lvl>";
        }
        s += "</w:abstractNum>";
    }
    for d in &doc.set.numbering {
        if !d.raw.1.is_empty() {
            s += &d.raw.1;
        } else {
            let aid = if d.abstract_id >= 100000 { d.id + 50000 } else { d.abstract_id };
            s += &format!(r#"<w:num w:numId="{}"><w:abstractNumId w:val="{aid}"/></w:num>"#, d.id);
        }
    }
    s += "</w:numbering>";
    s
}

fn settings_xml(doc: &Document) -> String {
    let flag = |s: &mut String, tag: &str, on: bool| {
        // Drop the element, then add it back if on.
        let short = format!("<w:{tag}/>");
        while let Some(i) = s.find(&format!("<w:{tag}")) {
            let end = s[i..].find("/>").map(|e| i + e + 2).unwrap_or(i + short.len());
            s.replace_range(i..end, "");
        }
        if on {
            if let Some(i) = s.find("<w:defaultTabStop").or_else(|| s.find("</w:settings>")) {
                s.insert_str(i, &short);
            }
        }
    };
    let mut s = doc.extra.get("docx.settings").cloned().unwrap_or_else(|| {
        format!(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:settings{NS}><w:defaultTabStop w:val="{}"/><w:characterSpacingControl w:val="doNotCompress"/><w:compat><w:compatSetting w:name="compatibilityMode" w:uri="http://schemas.microsoft.com/office/word" w:val="15"/></w:compat></w:settings>"#, n(doc.set.default_tab))
    });
    flag(&mut s, "trackRevisions", doc.set.track_changes);
    flag(&mut s, "autoHyphenation", doc.set.hyphenate);
    flag(&mut s, "evenAndOddHeaders", doc.set.even_odd);
    s
}

/// Saves as .docx.
pub fn write(doc: &Document) -> Result<Vec<u8>, String> {
    write_as(doc, false)
}

/// Saves as .docx, or as a Word template (.dotx) with `template`: the same package with the
/// template main content type.
pub fn write_as(doc: &Document, template: bool) -> Result<Vec<u8>, String> {
    let mut w = Wr { doc, media_out: HashMap::new(), note_ids: HashMap::new(), endnotes: false, draw_id: 0, rev_id: 0 };
    let mut files: Vec<(String, Vec<u8>)> = Vec::new();
    let mut doc_rels = PartRels::default();
    let mut ct_over: Vec<(String, String)> = Vec::new();
    const CT: &str = "application/vnd.openxmlformats-officedocument.wordprocessingml.";

    // Footnotes and endnotes first (references need their ids).
    for (kind, tag) in [(StoryKind::Footnote, "footnote"), (StoryKind::Endnote, "endnote")] {
        let note_stories: Vec<usize> = doc.stories.iter().enumerate().filter(|(_, s)| s.kind == kind).map(|(i, _)| i).collect();
        if note_stories.is_empty() {
            continue;
        }
        for (k, s) in note_stories.iter().enumerate() {
            w.note_ids.insert(*s, k + 1);
        }
        w.endnotes = kind == StoryKind::Endnote;
        let mut rels = PartRels::default();
        let mut x = format!(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:{tag}s{NS}><w:{tag} w:type="separator" w:id="-1"><w:p><w:r><w:separator/></w:r></w:p></w:{tag}><w:{tag} w:type="continuationSeparator" w:id="0"><w:p><w:r><w:continuationSeparator/></w:r></w:p></w:{tag}>"#);
        for (k, s) in note_stories.iter().enumerate() {
            x += &format!(r#"<w:{tag} w:id="{}">"#, k + 1);
            x += &w.blocks(&doc.stories[*s].blocks, &mut rels, &[], true);
            x += &format!("</w:{tag}>");
        }
        x += &format!("</w:{tag}s>");
        w.endnotes = false;
        files.push((format!("word/{tag}s.xml"), x.into_bytes()));
        if !rels.items.is_empty() {
            files.push((format!("word/_rels/{tag}s.xml.rels"), rels.xml("").into_bytes()));
        }
        doc_rels.add(&format!("{tag}s"), &format!("{tag}s.xml"), false);
        ct_over.push((format!("/word/{tag}s.xml"), format!("{CT}{tag}s+xml")));
    }

    // Comments.
    if !doc.set.comments.is_empty() {
        let mut rels = PartRels::default();
        let mut x = format!(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:comments{NS}>"#);
        for (i, c) in doc.set.comments.iter().enumerate() {
            x += &format!(r#"<w:comment w:id="{i}" w:author="{}" w:date="{}" w:initials="{}">"#, esc(&c.author), esc(&c.date), esc(&c.initials));
            if let Some(st) = doc.stories.get(c.story) {
                let mut body = w.blocks(&st.blocks, &mut rels, &[], false);
                // The last paragraph's id ties the comment to commentsExtended.xml.
                if let Some(at) = body.rfind("<w:p>").or_else(|| body.rfind("<w:p ")) {
                    body.insert_str(at + 4, &format!(r#" w14:paraId="{:08X}""#, 0x10000000 + i));
                }
                x += &body;
            }
            x += "</w:comment>";
        }
        x += "</w:comments>";
        files.push(("word/comments.xml".into(), x.into_bytes()));
        let mut ex = format!(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w15:commentsEx{NS}>"#);
        for (i, c) in doc.set.comments.iter().enumerate() {
            let parent = if c.parent != 0 { format!(r#" w15:paraIdParent="{:08X}""#, 0x10000000 + c.parent as usize - 1) } else { String::new() };
            ex += &format!(r#"<w15:commentEx w15:paraId="{:08X}"{parent} w15:done="{}"/>"#, 0x10000000 + i, c.resolved as u8);
        }
        ex += "</w15:commentsEx>";
        files.push(("word/commentsExtended.xml".into(), ex.into_bytes()));
        doc_rels.add("http://schemas.microsoft.com/office/2011/relationships/commentsExtended", "commentsExtended.xml", false);
        ct_over.push(("/word/commentsExtended.xml".into(), format!("{CT}commentsExtended+xml")));
        doc_rels.add("comments", "comments.xml", false);
        ct_over.push(("/word/comments.xml".into(), format!("{CT}comments+xml")));
    }

    // Headers and footers, per section.
    let mut hf_parts: HashMap<usize, String> = HashMap::new();
    let mut sect_refs: Vec<String> = Vec::new();
    for sec in &doc.set.sections {
        let mut refs = String::new();
        for (list, tag, kind) in [(&sec.header, "header", "headerReference"), (&sec.footer, "footer", "footerReference")] {
            for (i, st) in list.iter().enumerate() {
                let Some(st) = *st else { continue };
                if st >= doc.stories.len() {
                    continue;
                }
                let part = match hf_parts.get(&st) {
                    Some(p) => p.clone(),
                    None => {
                        let name = format!("{tag}{}.xml", hf_parts.len() + 1);
                        let mut rels = PartRels::default();
                        let body = w.blocks(&doc.stories[st].blocks, &mut rels, &[], false);
                        let root = if tag == "header" { "w:hdr" } else { "w:ftr" };
                        files.push((format!("word/{name}"), format!(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><{root}{NS}>{body}</{root}>"#).into_bytes()));
                        if !rels.items.is_empty() {
                            files.push((format!("word/_rels/{name}.rels"), rels.xml("").into_bytes()));
                        }
                        ct_over.push((format!("/word/{name}"), format!("{CT}{tag}+xml")));
                        hf_parts.insert(st, name.clone());
                        name
                    }
                };
                let rid = doc_rels.add(tag, &part, false);
                let ty = ["default", "first", "even"][i];
                refs += &format!(r#"<w:{kind} w:type="{ty}" r:id="{rid}"/>"#);
            }
        }
        sect_refs.push(refs);
    }

    // Body.
    let nsec = doc.set.sections.len();
    let body_blocks = &doc.stories[0].blocks;
    let mut sections: Vec<(usize, String)> = Vec::new();
    for (i, sec) in doc.set.sections.iter().enumerate().take(nsec.saturating_sub(1)) {
        sections.push((sec.end.min(body_blocks.len().saturating_sub(1)), w.sect_pr(sec, &sect_refs[i])));
    }
    let body = w.blocks(body_blocks, &mut doc_rels, &sections, false);
    let last = w.sect_pr(doc.set.sections.last().ok_or("no section")?, sect_refs.last().map(|s| s.as_str()).unwrap_or(""));
    // The original root's declarations, plus ours that it lacks.
    let mut root_attrs = doc.extra.get("docx.rootattrs").cloned().unwrap_or_default();
    for decl in NS.split(' ').filter(|d| d.starts_with("xmlns:")) {
        let key = decl.split('=').next().unwrap_or("");
        if !root_attrs.contains(&format!("{key}=")) {
            root_attrs.push(' ');
            root_attrs.push_str(decl);
        }
    }
    if !root_attrs.contains("mc:Ignorable") {
        root_attrs.push_str(r#" mc:Ignorable="w14 w15 wp14""#);
    }
    let document = format!(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:document{root_attrs}><w:body>{body}{last}</w:body></w:document>"#);
    files.push(("word/document.xml".into(), document.into_bytes()));

    // Styles.
    let mut st = format!(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:styles{NS}>"#);
    match doc.extra.get("docx.docDefaults") {
        Some(dd) => st += dd,
        None => {
            let mut c = doc.set.defaults_char.clone();
            c.style = None;
            st += &format!("<w:docDefaults><w:rPrDefault>{}</w:rPrDefault><w:pPrDefault><w:pPr>{}</w:pPr></w:pPrDefault></w:docDefaults>", rpr_xml(&c), ppr_inner(&doc.set.defaults_para));
        }
    }
    if let Some(l) = doc.extra.get("docx.latentStyles") {
        st += l;
    }
    for s in &doc.set.styles {
        st += &style_xml(s);
    }
    st += "</w:styles>";
    files.push(("word/styles.xml".into(), st.into_bytes()));
    doc_rels.add("styles", "styles.xml", false);
    ct_over.push(("/word/styles.xml".into(), format!("{CT}styles+xml")));

    if !doc.set.numbering.is_empty() {
        files.push(("word/numbering.xml".into(), numbering_xml(doc).into_bytes()));
        doc_rels.add("numbering", "numbering.xml", false);
        ct_over.push(("/word/numbering.xml".into(), format!("{CT}numbering+xml")));
    }
    files.push(("word/settings.xml".into(), settings_xml(doc).into_bytes()));
    doc_rels.add("settings", "settings.xml", false);
    ct_over.push(("/word/settings.xml".into(), format!("{CT}settings+xml")));

    // Media.
    for (key, target) in &w.media_out {
        if let Some(b) = doc.media.get(key) {
            files.push((format!("word/{target}"), b.as_ref().clone()));
        }
    }

    // Kept relationships of the main part.
    let mut kept_rels = String::new();
    if let Some(k) = doc.extra.get("docx.keptrels") {
        for item in k.split('\u{2}').filter(|s| !s.is_empty()) {
            let v: Vec<&str> = item.split('\u{1}').collect();
            if v.len() == 3 && !["styles", "numbering", "settings", "footnotes", "endnotes", "comments"].contains(&v[1]) {
                let ns = if v[1].contains("://") { "" } else if matches!(v[1], "customXml") { "http://schemas.openxmlformats.org/officeDocument/2006/relationships/" } else { "http://schemas.openxmlformats.org/officeDocument/2006/relationships/" };
                kept_rels += &format!(r#"<Relationship Id="{}" Type="{ns}{}" Target="{}"/>"#, esc(v[0]), esc(v[1]), esc(v[2]));
            }
        }
    }
    files.push(("word/_rels/document.xml.rels".into(), doc_rels.xml(&kept_rels).into_bytes()));

    // Core properties.
    let m = &doc.set.meta;
    let now = crate::doc::edit::now_iso();
    let created = if m.created.is_empty() { now.clone() } else { m.created.clone() };
    files.push((
        "docProps/core.xml".into(),
        format!(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><cp:coreProperties xmlns:cp="http://schemas.openxmlformats.org/package/2006/metadata/core-properties" xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:dcterms="http://purl.org/dc/terms/" xmlns:dcmitype="http://purl.org/dc/dcmitype/" xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance"><dc:title>{}</dc:title><dc:subject>{}</dc:subject><dc:creator>{}</dc:creator><cp:keywords>{}</cp:keywords><dcterms:created xsi:type="dcterms:W3CDTF">{created}</dcterms:created><dcterms:modified xsi:type="dcterms:W3CDTF">{now}</dcterms:modified></cp:coreProperties>"#,
            esc(&m.title),
            esc(&m.subject),
            esc(&m.author),
            esc(&m.keywords)
        )
        .into_bytes(),
    ));
    let has_app = doc.keep.iter().any(|(k, _)| k == "docProps/app.xml");
    files.push((
        "_rels/.rels".into(),
        format!(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties" Target="docProps/core.xml"/>{}</Relationships>"#,
            if has_app { r#"<Relationship Id="rId3" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/extended-properties" Target="docProps/app.xml"/>"# } else { "" }
        )
        .into_bytes(),
    ));

    // Content types: ours, plus the kept parts' from the original file.
    let mut old: HashMap<String, String> = HashMap::new();
    if let Some(ct) = doc.extra.get("docx.contenttypes").and_then(|c| parse(c.as_bytes()).ok()) {
        for o in ct.children("Override") {
            old.insert(o.attr("PartName").unwrap_or("").to_string(), o.attr("ContentType").unwrap_or("").to_string());
        }
    }
    let mut ct = String::from(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Default Extension="png" ContentType="image/png"/><Default Extension="jpeg" ContentType="image/jpeg"/><Default Extension="jpg" ContentType="image/jpeg"/><Default Extension="gif" ContentType="image/gif"/><Default Extension="bmp" ContentType="image/bmp"/><Default Extension="tif" ContentType="image/tiff"/><Default Extension="tiff" ContentType="image/tiff"/><Default Extension="emf" ContentType="image/x-emf"/><Default Extension="wmf" ContentType="image/x-wmf"/><Default Extension="svg" ContentType="image/svg+xml"/><Default Extension="webp" ContentType="image/webp"/>"#);
    ct += &format!(r#"<Override PartName="/word/document.xml" ContentType="{CT}{}.main+xml"/>"#, if template { "template" } else { "document" });
    ct += r#"<Override PartName="/docProps/core.xml" ContentType="application/vnd.openxmlformats-package.core-properties+xml"/>"#;
    for (p, t) in &ct_over {
        ct += &format!(r#"<Override PartName="{p}" ContentType="{t}"/>"#);
    }
    for (k, _) in &doc.keep {
        let pn = format!("/{k}");
        if let Some(t) = old.get(&pn) {
            ct += &format!(r#"<Override PartName="{}" ContentType="{}"/>"#, esc(&pn), esc(t));
        } else if k == "docProps/app.xml" {
            ct += r#"<Override PartName="/docProps/app.xml" ContentType="application/vnd.openxmlformats-officedocument.extended-properties+xml"/>"#;
        }
    }
    ct += "</Types>";
    files.insert(0, ("[Content_Types].xml".into(), ct.into_bytes()));
    for (k, v) in &doc.keep {
        if !files.iter().any(|f| &f.0 == k) {
            files.push((k.clone(), v.clone()));
        }
    }

    let mut buf = std::io::Cursor::new(Vec::new());
    {
        let mut z = zip::ZipWriter::new(&mut buf);
        let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        for (name, data) in files {
            z.start_file(name, opts).map_err(|e| e.to_string())?;
            z.write_all(&data).map_err(|e| e.to_string())?;
        }
        z.finish().map_err(|e| e.to_string())?;
    }
    Ok(buf.into_inner())
}

#[allow(dead_code)]
fn unused(_: &Node) {}

/// PAGE, NUMPAGES, REF and PAGEREF fields become objects; other fields show their result.
fn field_obj(code: &str) -> Option<Inline> {
    let mut it = code.split_whitespace();
    let word = it.next()?.to_uppercase();
    match word.as_str() {
        "PAGE" => Some(Inline::PageNum),
        "NUMPAGES" | "SECTIONPAGES" => Some(Inline::PageCount),
        "REF" | "PAGEREF" => it.next().map(|n| Inline::Ref { name: n.into(), page: word == "PAGEREF" }),
        _ => None,
    }
}
