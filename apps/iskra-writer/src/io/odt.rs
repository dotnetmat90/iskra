//! OpenDocument text (.odt): read and write.
//!
//! Covered: paragraph and character formatting (direct and through named styles), headings,
//! lists, tables with merged cells, images, footnotes, page number fields, line and page breaks,
//! page size and margins, header and footer of the first section, document properties.

use super::xml::{self, El, Node, esc};
use crate::doc::*;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::sync::Arc;

// ---------- reading ----------

/// "2.5cm", "10mm", "1in", "12pt", "0.5pc" → points.
fn len(v: &str) -> Option<f32> {
    let v = v.trim();
    let i = v.find(|c: char| c.is_ascii_alphabetic() || c == '%').unwrap_or(v.len());
    let n: f32 = v[..i].parse().ok()?;
    Some(match &v[i..] {
        "cm" => n / 2.54 * 72.0,
        "mm" => n / 25.4 * 72.0,
        "in" | "inch" => n * 72.0,
        "pc" => n * 12.0,
        "px" => n * 0.75,
        _ => n,
    })
}

fn color(v: &str) -> Option<Color> {
    u32::from_str_radix(v.strip_prefix('#')?, 16).ok()
}

fn char_props(tp: &El, c: &mut CharProps) {
    if let Some(v) = tp.attr("font-weight") {
        c.bold = Some(v == "bold" || v.parse::<u32>().is_ok_and(|w| w >= 600));
    }
    if let Some(v) = tp.attr("font-style") {
        c.italic = Some(v == "italic" || v == "oblique");
    }
    if let Some(v) = tp.attr("text-underline-style") {
        c.underline = Some(v != "none");
    }
    if let Some(v) = tp.attr("text-line-through-style") {
        c.strike = Some(v != "none");
    }
    if let Some(v) = tp.attr("color").and_then(color) {
        c.color = Some(v);
    }
    if let Some(v) = tp.attr("background-color") {
        c.highlight = color(v);
    }
    if let Some(v) = tp.qattr("fo:font-size").and_then(len) {
        c.size = Some(v);
    }
    if let Some(v) = tp.qattr("style:font-name").or(tp.qattr("fo:font-family")) {
        c.font = Some(v.trim_matches(|c| c == '\'' || c == '"').into());
    }
    if let Some(v) = tp.attr("text-position") {
        c.valign = if v.starts_with("super") || v.starts_with('3') { Some(1) } else if v.starts_with("sub") || v.starts_with('-') { Some(-1) } else { None };
    }
    if tp.attr("text-transform") == Some("uppercase") {
        c.caps = Some(true);
    }
    if let (Some(l), Some(r)) = (tp.qattr("fo:language"), tp.qattr("fo:country")) {
        c.lang = Some(format!("{l}-{r}").into());
    }
}

fn para_props(pp: &El, p: &mut ParaProps) {
    if let Some(v) = pp.attr("text-align") {
        p.align = Some(match v {
            "center" => Align::Center,
            "end" | "right" => Align::Right,
            "justify" => Align::Justify,
            _ => Align::Left,
        });
    }
    let l = |n: &str| pp.qattr(n).and_then(len);
    if let Some(v) = l("fo:margin-left") {
        p.indent_left = Some(v);
    }
    if let Some(v) = l("fo:margin-right") {
        p.indent_right = Some(v);
    }
    if let Some(v) = l("fo:text-indent") {
        p.indent_first = Some(v);
    }
    if let Some(v) = l("fo:margin-top") {
        p.space_before = Some(v);
    }
    if let Some(v) = l("fo:margin-bottom") {
        p.space_after = Some(v);
    }
    if let Some(v) = pp.qattr("fo:line-height") {
        p.line = if let Some(pc) = v.strip_suffix('%') { pc.parse::<f32>().ok().map(|x| LineSpacing::Auto(x / 100.0)) } else { len(v).map(LineSpacing::Exact) };
    }
    if let Some(v) = pp.qattr("style:line-height-at-least").and_then(len) {
        p.line = Some(LineSpacing::AtLeast(v));
    }
    if pp.attr("keep-with-next") == Some("always") {
        p.keep_next = Some(true);
    }
    if pp.attr("break-before") == Some("page") {
        p.page_break_before = Some(true);
    }
    if let Some(c) = pp.attr("background-color").and_then(color) {
        p.shading = Some(c);
    }
}

#[derive(Clone, Default)]
struct OStyle {
    parent: Option<String>,
    para: ParaProps,
    chr: CharProps,
    display: String,
    family: String,
    /// A paragraph with this style starts a section on this master page.
    master: Option<String>,
    break_after: bool,
}

fn read_styles(root: &El, auto: bool, out: &mut HashMap<String, (OStyle, bool)>) {
    for sect in ["styles", "automatic-styles"] {
        let Some(s) = root.child(sect) else { continue };
        // The paragraph default style, under a name no real style has.
        for st in s.children("default-style").filter(|d| d.attr("family") == Some("paragraph")) {
            let mut o = OStyle::default();
            if let Some(pp) = st.child("paragraph-properties") {
                para_props(pp, &mut o.para);
            }
            if let Some(tp) = st.child("text-properties") {
                char_props(tp, &mut o.chr);
            }
            out.insert("\0default".into(), (o, false));
        }
        for st in s.children("style") {
            let Some(name) = st.attr("name") else { continue };
            let mut o = OStyle { parent: st.attr("parent-style-name").map(String::from), family: st.attr("family").unwrap_or("").into(), master: st.attr("master-page-name").filter(|m| !m.is_empty()).map(String::from), ..Default::default() };
            o.display = st.attr("display-name").unwrap_or(name).to_string();
            if let Some(pp) = st.child("paragraph-properties") {
                para_props(pp, &mut o.para);
                o.break_after = pp.attr("break-after") == Some("page");
            }
            if let Some(tp) = st.child("text-properties") {
                char_props(tp, &mut o.chr);
            }
            out.insert(name.to_string(), (o, auto || sect == "automatic-styles"));
        }
    }
}

/// Our style id for an ODF style name.
fn style_id(name: &str) -> String {
    let n = name.replace("_20_", " ");
    match n.as_str() {
        "Heading 1" => "Heading1".into(),
        "Heading 2" => "Heading2".into(),
        "Heading 3" => "Heading3".into(),
        "Quotations" => "Quote".into(),
        "Footnote" => "FootnoteText".into(),
        "List Paragraph" => "ListParagraph".into(),
        _ => n.replace(' ', ""),
    }
}

struct Reader<'a> {
    styles: HashMap<String, (OStyle, bool)>,
    lists: HashMap<String, bool>,
    nums: HashMap<(String, bool), u32>,
    /// Body paragraphs that start a section: (block index, master page).
    starts: Vec<(usize, String)>,
    in_body: bool,
    doc: Document,
    zip: &'a mut zip::ZipArchive<std::io::Cursor<&'a [u8]>>,
}

impl Reader<'_> {
    /// Resolved (para, char, named style) of a style name: automatic styles fold into their
    /// named parent.
    fn style(&self, name: Option<&str>) -> (ParaProps, CharProps, Option<String>) {
        let Some(name) = name else { return Default::default() };
        match self.styles.get(name) {
            Some((o, true)) => {
                let (mut p, mut c, named) = self.style(o.parent.as_deref());
                p = o.para.over(&p);
                c = o.chr.over(&c);
                (p, c, named)
            }
            Some(_) => (ParaProps::default(), CharProps::default(), Some(name.to_string())),
            None => Default::default(),
        }
    }

    fn list_bullets(&self, name: &str) -> bool {
        self.lists.get(name).copied().unwrap_or(true)
    }

    fn media(&mut self, href: &str) -> Option<Arc<str>> {
        let mut f = self.zip.by_name(href).ok()?;
        let mut b = Vec::new();
        f.read_to_end(&mut b).ok()?;
        let name: Arc<str> = href.rsplit('/').next().unwrap_or(href).into();
        self.doc.media.insert(name.clone(), Arc::new(b));
        Some(name)
    }

    fn inline(&mut self, el: &El, c: &CharProps, p: &mut Para) {
        for k in &el.kids {
            match k {
                Node::Text(t) => {
                    // ODF collapses runs of white space; text:s carries the extra spaces.
                    let t: String = t.split(['\n', '\r']).collect::<Vec<_>>().join(" ");
                    let off = p.text.len();
                    p.insert(off, &t, c.clone());
                }
                Node::El(e) => match e.tag() {
                    "span" => {
                        let (_, sc, _) = self.style(e.attr("style-name"));
                        self.inline(e, &sc.over(c), p);
                    }
                    "a" => {
                        let mut lc = c.clone();
                        lc.link = e.attr("href").map(Into::into);
                        lc.style = Some("Hyperlink".into());
                        self.inline(e, &lc, p);
                    }
                    "s" => {
                        let n: usize = e.attr("c").and_then(|v| v.parse().ok()).unwrap_or(1);
                        let off = p.text.len();
                        p.insert(off, &" ".repeat(n.min(1000)), c.clone());
                    }
                    "tab" => {
                        let off = p.text.len();
                        p.insert(off, "\t", c.clone());
                    }
                    "line-break" => {
                        let off = p.text.len();
                        p.insert(off, &LINE_BREAK.to_string(), c.clone());
                    }
                    "page-number" => {
                        let off = p.text.len();
                        p.insert_obj(off, Inline::PageNum, c.clone());
                    }
                    "page-count" => {
                        let off = p.text.len();
                        p.insert_obj(off, Inline::PageCount, c.clone());
                    }
                    "note" => {
                        let mut blocks = Vec::new();
                        if let Some(body) = e.child("note-body") {
                            self.blocks(body, &mut blocks, 0);
                        }
                        if blocks.is_empty() {
                            blocks.push(Block::Para(Para::styled("FootnoteText", "")));
                        }
                        let kind = if e.attr("note-class") == Some("endnote") { StoryKind::Endnote } else { StoryKind::Footnote };
                        let s = self.doc.add_story(kind, blocks);
                        let off = p.text.len();
                        let mut nc = c.clone();
                        nc.style = Some("FootnoteReference".into());
                        p.insert_obj(off, Inline::Note(s), nc);
                    }
                    "frame" => {
                        let w = e.qattr("svg:width").and_then(len).unwrap_or(100.0);
                        let h = e.qattr("svg:height").and_then(len).unwrap_or(100.0);
                        if let Some(img) = e.child("image") {
                            if let Some(m) = img.attr("href").and_then(|h| self.media(h)) {
                                let descr = e.child("desc").map(|d| d.text()).filter(|d| !d.is_empty());
                                let off = p.text.len();
                                p.insert_obj(off, Inline::Image(ImageRef { media: m, w, h, float: None, descr }), c.clone());
                            }
                        } else if let Some(tb) = e.child("text-box") {
                            // Text box: its text inline.
                            for b in tb.els() {
                                self.inline(b, c, p);
                            }
                        }
                    }
                    "bookmark" | "bookmark-start" => {
                        if let Some(n) = e.attr("name") {
                            let off = p.text.len();
                            p.insert_obj(off, Inline::Bookmark(n.into()), c.clone());
                        }
                    }
                    "bookmark-ref" => {
                        if let Some(n) = e.attr("ref-name") {
                            let off = p.text.len();
                            p.insert_obj(off, Inline::Ref { name: n.into(), page: e.attr("reference-format") == Some("page") }, c.clone());
                        }
                    }
                    "bookmark-end" | "soft-page-break" | "annotation-end" | "reference-mark" | "sequence-decls" => {}
                    "annotation" => {}
                    _ => self.inline(e, c, p),
                },
            }
        }
    }

    fn para(&mut self, e: &El, level: Option<(u32, u8)>) -> Para {
        let (pp, cp, named) = self.style(e.attr("style-name"));
        let mut p = Para::default();
        p.props = pp.clone();
        p.props.style = named.as_deref().map(style_id).filter(|s| s != "Standard" && s != "Textbody").map(Into::into);
        if e.tag() == "h" {
            let lvl: u8 = e.attr("outline-level").and_then(|v| v.parse().ok()).unwrap_or(1);
            if p.props.style.is_none() {
                p.props.style = Some(format!("Heading{}", lvl.clamp(1, 3)).into());
            }
            p.props.outline = Some(lvl.saturating_sub(1).min(8));
        }
        p.props.num = level.or(p.props.num);
        self.inline(e, &cp, &mut p);
        if e.attr("style-name").and_then(|s| self.styles.get(s)).is_some_and(|(o, _)| o.break_after) {
            let off = p.text.len();
            p.insert(off, &PAGE_BREAK.to_string(), cp.clone());
        }
        p.normalize();
        p
    }

    fn list(&mut self, e: &El, out: &mut Vec<Block>, depth: u8, style: Option<String>) {
        let style = e.attr("style-name").map(String::from).or(style);
        let bullets = style.as_deref().is_none_or(|s| self.list_bullets(s));
        let key = (style.clone().unwrap_or_default(), bullets);
        let id = match self.nums.get(&key) {
            Some(i) => *i,
            None => {
                let i = self.doc.new_num(bullets);
                self.nums.insert(key, i);
                i
            }
        };
        for item in e.children("list-item").chain(e.children("list-header")) {
            for k in item.els() {
                match k.tag() {
                    "p" | "h" => out.push(Block::Para(self.para(k, Some((id, depth.min(8)))))),
                    "list" => self.list(k, out, depth + 1, style.clone()),
                    _ => {}
                }
            }
        }
    }

    fn table(&mut self, e: &El) -> Table {
        let mut grid = Vec::new();
        let mut cols = Vec::new();
        e.find_all("table-column", &mut cols);
        for c in cols {
            let n: usize = c.attr("number-columns-repeated").and_then(|v| v.parse().ok()).unwrap_or(1);
            let w = c.attr("style-name").and_then(|s| self.styles.get(s)).and_then(|_| None).unwrap_or(0.0f32);
            grid.extend(std::iter::repeat_n(w, n.min(64)));
        }
        let mut rows_el = Vec::new();
        e.find_all("table-row", &mut rows_el);
        let ncols = grid.len().max(rows_el.iter().map(|r| r.els().filter(|c| c.tag().ends_with("table-cell")).count()).max().unwrap_or(1));
        let width = self.doc.set.sections[0].page.content_width();
        let mut t = Table::new(0, ncols, width);
        // Rows still covered by a cell above, per column.
        let mut covered = vec![0usize; ncols];
        for r in rows_el {
            let header = false;
            let mut row = Row { cells: Vec::new(), height: None, header };
            let mut col = 0;
            // Covered cells after a cell spanning columns stand for its extra columns.
            let mut hskip = 0usize;
            for c in r.els() {
                let n: usize = c.attr("number-columns-repeated").and_then(|v| v.parse().ok()).unwrap_or(1).min(64);
                for _ in 0..n {
                    if col >= ncols {
                        break;
                    }
                    if c.tag() == "covered-table-cell" && hskip > 0 {
                        hskip -= 1;
                        continue;
                    }
                    if c.tag() == "covered-table-cell" {
                        if covered[col] > 0 {
                            covered[col] -= 1;
                            row.cells.push(Cell { vmerge: VMerge::Continue, blocks: vec![Block::Para(Para::default())], span: 1, ..Default::default() });
                        }
                        col += 1;
                        continue;
                    }
                    if c.tag() != "table-cell" {
                        continue;
                    }
                    let span: usize = c.attr("number-columns-spanned").and_then(|v| v.parse().ok()).unwrap_or(1).clamp(1, ncols - col);
                    let rspan: usize = c.attr("number-rows-spanned").and_then(|v| v.parse().ok()).unwrap_or(1).max(1);
                    let mut blocks = Vec::new();
                    self.blocks(c, &mut blocks, 0);
                    if blocks.is_empty() {
                        blocks.push(Block::Para(Para::default()));
                    }
                    let (pp, _, _) = self.style(c.attr("style-name"));
                    let mut cell = Cell { blocks, span: span as u16, shading: pp.shading, ..Default::default() };
                    if rspan > 1 {
                        cell.vmerge = VMerge::Restart;
                        for k in col..col + span {
                            covered[k] = rspan - 1;
                        }
                    }
                    row.cells.push(cell);
                    col += span;
                    hskip = span - 1;
                }
            }
            if row.cells.is_empty() {
                row.cells.push(Cell { blocks: vec![Block::Para(Para::default())], span: 1, ..Default::default() });
            }
            t.rows.push(row);
        }
        t
    }

    fn blocks(&mut self, parent: &El, out: &mut Vec<Block>, depth: u8) {
        for e in parent.els() {
            match e.tag() {
                "p" | "h" => {
                    if depth == 0 && self.in_body {
                        if let Some(m) = e.attr("style-name").and_then(|s| self.styles.get(s)).and_then(|(o, _)| o.master.clone()) {
                            self.starts.push((out.len(), m));
                        }
                    }
                    out.push(Block::Para(self.para(e, None)))
                }
                "list" => self.list(e, out, 0, None),
                "table" => out.push(Block::Table(self.table(e))),
                "section" | "index-body" | "table-of-content" | "alphabetical-index" | "illustration-index" | "bibliography" if depth < 8 => self.blocks(e, out, depth + 1),
                _ => {}
            }
        }
    }
}

fn read_part(z: &mut zip::ZipArchive<std::io::Cursor<&[u8]>>, name: &str) -> Option<El> {
    let mut f = z.by_name(name).ok()?;
    let mut b = Vec::new();
    f.read_to_end(&mut b).ok()?;
    xml::parse(&b).ok()
}

pub fn read(bytes: &[u8]) -> Result<Document, String> {
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(bytes)).map_err(|e| format!("not an .odt (zip): {e}"))?;
    let content = read_part(&mut z, "content.xml").ok_or("content.xml missing")?;
    let styles_xml = read_part(&mut z, "styles.xml");
    let meta = read_part(&mut z, "meta.xml");
    let mut styles = HashMap::new();
    if let Some(s) = &styles_xml {
        read_styles(s, false, &mut styles);
    }
    read_styles(&content, true, &mut styles);
    // List styles: bullets or numbers at the first level.
    let mut lists = HashMap::new();
    for root in styles_xml.iter().chain([&content]) {
        let mut ls = Vec::new();
        root.find_all("list-style", &mut ls);
        for l in ls {
            if let Some(n) = l.attr("name") {
                let first = l.els().next();
                lists.insert(n.to_string(), first.is_none_or(|f| f.tag() == "list-level-style-bullet"));
            }
        }
    }
    let mut doc = Document::new();
    // Document defaults and the default paragraph style ("Standard", our Normal).
    if let Some((o, _)) = styles.get("\0default") {
        doc.set.defaults_para = o.para.over(&doc.set.defaults_para);
        doc.set.defaults_char = o.chr.over(&doc.set.defaults_char);
    }
    if let (Some((o, _)), Some(n)) = (styles.get("Standard"), doc.set.styles.iter_mut().find(|s| &*s.id == "Normal")) {
        (n.para, n.chr) = (o.para.clone(), o.chr.clone());
    }
    // Named paragraph styles become ours (built-in ones keep their definitions).
    for (name, (o, auto)) in &styles {
        if *auto || o.family != "paragraph" {
            continue;
        }
        let id = style_id(name);
        if id == "Standard" || id == "Textbody" || doc.style(&id).is_some() {
            continue;
        }
        doc.set.styles.push(Style {
            id: id.as_str().into(),
            name: o.display.clone(),
            kind: StyleKind::Para,
            based_on: o.parent.as_deref().map(style_id).filter(|s| s != "Standard").map(Into::into),
            next: None,
            para: o.para.clone(),
            chr: o.chr.clone(),
            quick: false,
            raw: String::new(),
        });
    }
    // Page layouts by name; master pages.
    let mut layouts: HashMap<String, PageSetup> = HashMap::new();
    let mut masters: Vec<&El> = Vec::new();
    if let Some(s) = &styles_xml {
        let mut pls = Vec::new();
        s.find_all("page-layout", &mut pls);
        for pl in pls {
            let (Some(name), Some(pp)) = (pl.attr("name"), pl.child("page-layout-properties")) else { continue };
            let mut pg = PageSetup::default();
            let l = |n: &str| pp.qattr(n).and_then(len);
            if let (Some(w), Some(h)) = (l("fo:page-width"), l("fo:page-height")) {
                (pg.width, pg.height) = (w, h);
            }
            for (i, n) in ["fo:margin-top", "fo:margin-right", "fo:margin-bottom", "fo:margin-left"].iter().enumerate() {
                if let Some(v) = l(n) {
                    pg.margin[i] = v;
                }
            }
            layouts.insert(name.into(), pg);
        }
        s.find_all("master-page", &mut masters);
    }
    let mut r = Reader { styles, lists, nums: HashMap::new(), starts: Vec::new(), in_body: false, doc, zip: &mut z };
    // A section's page, header and footer from its master page.
    let section = |r: &mut Reader, name: Option<&str>| -> Section {
        let mut sec = Section::default();
        let Some(mp) = masters.iter().find(|m| name.is_none_or(|n| m.attr("name") == Some(n))) else { return sec };
        if let Some(pg) = mp.attr("page-layout-name").and_then(|l| layouts.get(l)) {
            sec.page = pg.clone();
        }
        for (tag, footer) in [("header", false), ("footer", true)] {
            if let Some(h) = mp.child(tag) {
                let mut blocks = Vec::new();
                r.blocks(h, &mut blocks, 0);
                if !blocks.is_empty() {
                    let id = r.doc.add_story(if footer { StoryKind::Footer } else { StoryKind::Header }, blocks);
                    if footer { sec.footer[0] = Some(id) } else { sec.header[0] = Some(id) }
                }
            }
        }
        sec
    };
    let text = content.child("body").and_then(|b| b.child("text")).ok_or("no office:text")?;
    let mut body = Vec::new();
    r.in_body = true;
    r.blocks(text, &mut body, 0);
    r.in_body = false;
    if body.is_empty() {
        body.push(Block::Para(Para::default()));
    }
    let starts = std::mem::take(&mut r.starts);
    let first = starts.first().filter(|s| s.0 == 0).map(|s| s.1.clone());
    let mut sections = vec![section(&mut r, Some(first.as_deref().unwrap_or("Standard")))];
    if sections[0].header[0].is_none() && sections[0].footer[0].is_none() && sections[0].page == PageSetup::default() {
        sections[0] = section(&mut r, None);
    }
    for (at, name) in starts.into_iter().filter(|s| s.0 > 0) {
        sections.last_mut().unwrap().end = at - 1;
        sections.push(section(&mut r, Some(&name)));
    }
    let mut doc = r.doc;
    doc.stories[0].blocks = body;
    sections.last_mut().unwrap().end = doc.stories[0].blocks.len() - 1;
    doc.set.sections = sections;
    if let Some(m) = meta.as_ref().and_then(|m| m.child("meta")) {
        doc.set.meta.title = m.child("title").map(|t| t.text()).unwrap_or_default();
        doc.set.meta.subject = m.child("subject").map(|t| t.text()).unwrap_or_default();
        doc.set.meta.author = m.child("initial-creator").or(m.child("creator")).map(|t| t.text()).unwrap_or_default();
        doc.set.meta.created = m.child("creation-date").map(|t| t.text()).unwrap_or_default();
    }
    Ok(doc)
}

// ---------- writing ----------

fn pt(v: f32) -> String {
    format!("{:.2}pt", v)
}

fn hex(c: Color) -> String {
    format!("#{:06x}", c & 0xFFFFFF)
}

fn char_attrs(c: &CharProps) -> String {
    let mut a = String::new();
    if let Some(b) = c.bold {
        a += &format!(" fo:font-weight=\"{}\" style:font-weight-complex=\"{0}\"", if b { "bold" } else { "normal" });
    }
    if let Some(i) = c.italic {
        a += &format!(" fo:font-style=\"{}\"", if i { "italic" } else { "normal" });
    }
    if let Some(u) = c.underline {
        a += if u { " style:text-underline-style=\"solid\" style:text-underline-width=\"auto\" style:text-underline-color=\"font-color\"" } else { " style:text-underline-style=\"none\"" };
    }
    if let Some(s) = c.strike {
        a += if s { " style:text-line-through-style=\"solid\"" } else { " style:text-line-through-style=\"none\"" };
    }
    if let Some(col) = c.color {
        a += &format!(" fo:color=\"{}\"", hex(col));
    }
    if let Some(h) = c.highlight {
        a += &format!(" fo:background-color=\"{}\"", hex(h));
    }
    if let Some(z) = c.size {
        a += &format!(" fo:font-size=\"{}\"", pt(z));
    }
    if let Some(f) = &c.font {
        a += &format!(" style:font-name=\"{0}\" fo:font-family=\"'{0}'\"", esc(f));
    }
    match c.valign {
        Some(1) => a += " style:text-position=\"super 58%\"",
        Some(-1) => a += " style:text-position=\"sub 58%\"",
        _ => {}
    }
    if c.caps == Some(true) {
        a += " fo:text-transform=\"uppercase\"";
    }
    if let Some(l) = &c.lang {
        let mut it = l.split(['-', '_']);
        if let (Some(lang), Some(country)) = (it.next(), it.next()) {
            a += &format!(" fo:language=\"{}\" fo:country=\"{}\"", esc(lang), esc(country));
        }
    }
    a
}

fn para_attrs(p: &ParaProps) -> String {
    let mut a = String::new();
    if let Some(al) = p.align {
        a += &format!(" fo:text-align=\"{}\"", match al {
            Align::Left => "start",
            Align::Center => "center",
            Align::Right => "end",
            Align::Justify => "justify",
        });
    }
    for (v, n) in [(p.indent_left, "fo:margin-left"), (p.indent_right, "fo:margin-right"), (p.indent_first, "fo:text-indent"), (p.space_before, "fo:margin-top"), (p.space_after, "fo:margin-bottom")] {
        if let Some(v) = v {
            a += &format!(" {n}=\"{}\"", pt(v));
        }
    }
    match p.line {
        Some(LineSpacing::Auto(x)) => a += &format!(" fo:line-height=\"{:.0}%\"", x * 100.0),
        Some(LineSpacing::Exact(x)) => a += &format!(" fo:line-height=\"{}\"", pt(x)),
        Some(LineSpacing::AtLeast(x)) => a += &format!(" style:line-height-at-least=\"{}\"", pt(x)),
        None => {}
    }
    if p.keep_next == Some(true) {
        a += " fo:keep-with-next=\"always\"";
    }
    if p.page_break_before == Some(true) {
        a += " fo:break-before=\"page\"";
    }
    if let Some(c) = p.shading {
        a += &format!(" fo:background-color=\"{}\"", hex(c));
    }
    a
}

fn style_xml(name: &str, family: &str, parent: Option<&str>, display: Option<&str>, pa: &str, ca: &str, extra: &str) -> String {
    let mut s = format!("<style:style style:name=\"{}\" style:family=\"{family}\"", esc(name));
    if let Some(d) = display {
        s += &format!(" style:display-name=\"{}\"", esc(d));
    }
    if let Some(p) = parent {
        s += &format!(" style:parent-style-name=\"{}\"", esc(p));
    }
    s += extra;
    s += ">";
    if !pa.is_empty() {
        s += &format!("<style:paragraph-properties{pa}/>");
    }
    if !ca.is_empty() {
        s += &format!("<style:text-properties{ca}/>");
    }
    s + "</style:style>"
}

struct Writer<'a> {
    doc: &'a Document,
    auto: Vec<String>,
    para_styles: HashMap<String, String>,
    text_styles: HashMap<String, String>,
    pictures: Vec<Arc<str>>,
    /// Name prefix of automatic styles: headers and footers keep theirs in styles.xml.
    prefix: &'static str,
    /// Master page for the next paragraph (it starts a section).
    master: Option<String>,
}

impl Writer<'_> {
    fn text_style(&mut self, c: &CharProps) -> Option<String> {
        let mut c = c.clone();
        c.comment = 0;
        c.rev = 0;
        c.link = None;
        let style = c.style.take();
        let a = char_attrs(&c);
        if a.is_empty() && style.is_none() {
            return None;
        }
        let key = format!("{a}|{style:?}");
        if let Some(n) = self.text_styles.get(&key) {
            return Some(n.clone());
        }
        let n = format!("{}T{}", self.prefix, self.text_styles.len() + 1);
        self.auto.push(style_xml(&n, "text", style.as_deref(), None, "", &a, ""));
        self.text_styles.insert(key, n.clone());
        Some(n)
    }

    fn para_style(&mut self, p: &Para) -> String {
        let parent = p.props.style.as_deref().unwrap_or("Standard").to_string();
        let mut pp = p.props.clone();
        pp.style = None;
        pp.num = None;
        pp.outline = None;
        let mut pa = para_attrs(&pp);
        // ponytail: a page break anywhere in the paragraph becomes a break after it.
        if p.text.contains(PAGE_BREAK) {
            pa += " fo:break-after=\"page\"";
        }
        let ca = pp.mark.as_ref().map(char_attrs).unwrap_or_default();
        let extra = self.master.take().map(|m| format!(" style:master-page-name=\"{m}\"")).unwrap_or_default();
        let key = format!("{parent}|{pa}|{ca}|{extra}");
        if let Some(n) = self.para_styles.get(&key) {
            return n.clone();
        }
        let n = format!("{}P{}", self.prefix, self.para_styles.len() + 1);
        self.auto.push(style_xml(&n, "paragraph", Some(&parent), None, &pa, &ca, &extra));
        self.para_styles.insert(key, n.clone());
        n
    }

    fn text(out: &mut String, t: &str) {
        let mut spaces = 0;
        let flush = |out: &mut String, spaces: &mut usize| {
            if *spaces > 0 {
                out.push(' ');
                if *spaces > 1 {
                    out.push_str(&format!("<text:s text:c=\"{}\"/>", *spaces - 1));
                }
                *spaces = 0;
            }
        };
        for ch in t.chars() {
            match ch {
                ' ' => spaces += 1,
                _ => {
                    flush(out, &mut spaces);
                    match ch {
                        '\t' => out.push_str("<text:tab/>"),
                        LINE_BREAK => out.push_str("<text:line-break/>"),
                        OBJ | PAGE_BREAK => {}
                        c => out.push_str(&esc(c.encode_utf8(&mut [0; 4]))),
                    }
                }
            }
        }
        flush(out, &mut spaces);
    }

    fn inline(&mut self, p: &Para, out: &mut String) {
        for (start, r) in p.spans() {
            let deleted = r.props.rev != 0 && self.doc.set.revisions.get(r.props.rev as usize - 1).is_some_and(|v| v.kind == RevKind::Delete);
            if deleted {
                continue;
            }
            let mut piece = String::new();
            match &r.obj {
                Some(Inline::Image(img)) => {
                    if !self.pictures.contains(&img.media) {
                        self.pictures.push(img.media.clone());
                    }
                    piece += &format!(
                        "<draw:frame text:anchor-type=\"as-char\" svg:width=\"{}\" svg:height=\"{}\" draw:z-index=\"0\"><draw:image xlink:href=\"Pictures/{}\" xlink:type=\"simple\" xlink:show=\"embed\" xlink:actuate=\"onLoad\"/>{}</draw:frame>",
                        pt(img.w),
                        pt(img.h),
                        esc(&img.media),
                        img.descr.as_deref().map(|d| format!("<svg:desc>{}</svg:desc>", esc(d))).unwrap_or_default()
                    );
                }
                // ponytail: .odt has no text boxes here yet: their text stays, in the line.
                Some(Inline::Shape(sh)) => Self::text(&mut piece, &self.doc.shape_text(sh)),
                Some(Inline::Math(m)) => Self::text(&mut piece, &m.tree.linear()),
                Some(Inline::Note(s)) => {
                    let mut body = String::new();
                    let mut class = "footnote";
                    if let Some(st) = self.doc.stories.get(*s) {
                        self.blocks(&st.blocks, &mut body);
                        if st.kind == StoryKind::Endnote {
                            class = "endnote";
                        }
                    }
                    piece += &format!("<text:note text:note-class=\"{class}\"><text:note-citation/><text:note-body>{body}</text:note-body></text:note>");
                }
                Some(Inline::PageNum) => piece += "<text:page-number text:select-page=\"current\">1</text:page-number>",
                Some(Inline::PageCount) => piece += "<text:page-count>1</text:page-count>",
                Some(Inline::Bookmark(n)) => piece += &format!("<text:bookmark text:name=\"{}\"/>", esc(n)),
                Some(Inline::Ref { name, page }) => {
                    let (f, res) = if *page { ("page", "1".to_string()) } else { ("text", self.doc.bookmark_text(name)) };
                    piece += &format!("<text:bookmark-ref text:reference-format=\"{f}\" text:ref-name=\"{}\">{}</text:bookmark-ref>", esc(name), esc(&res));
                }
                None => Self::text(&mut piece, &p.text[start..start + r.len]),
            }
            if let Some(l) = &r.props.link {
                piece = format!("<text:a xlink:type=\"simple\" xlink:href=\"{}\">{piece}</text:a>", esc(l));
            }
            match self.text_style(&r.props) {
                Some(ts) if r.obj.is_none() || matches!(r.obj, Some(Inline::PageNum | Inline::PageCount | Inline::Ref { .. })) => out.push_str(&format!("<text:span text:style-name=\"{ts}\">{piece}</text:span>")),
                _ => out.push_str(&piece),
            }
        }
    }

    fn para(&mut self, p: &Para, out: &mut String) {
        let style = self.para_style(p);
        let (pp, _) = self.doc.resolve_para(p);
        let mut inner = String::new();
        self.inline(p, &mut inner);
        match pp.outline {
            Some(l) if p.props.style.as_deref().is_some_and(|s| s.starts_with("Heading")) || p.props.outline.is_some() => {
                out.push_str(&format!("<text:h text:style-name=\"{style}\" text:outline-level=\"{}\">{inner}</text:h>", l + 1))
            }
            _ => out.push_str(&format!("<text:p text:style-name=\"{style}\">{inner}</text:p>")),
        }
    }

    fn table(&mut self, t: &Table, out: &mut String) {
        let n = self.auto.len();
        let tname = format!("{}Tbl{n}", self.prefix);
        let total: f32 = t.grid.iter().sum();
        self.auto.push(format!("<style:style style:name=\"{tname}\" style:family=\"table\"><style:table-properties style:width=\"{}\" table:align=\"left\"/></style:style>", pt(total)));
        let border = format!("{} solid {}", pt(t.border.width.max(0.25)), hex(t.border.color));
        let cell_style = format!("{tname}c");
        self.auto.push(format!("<style:style style:name=\"{cell_style}\" style:family=\"table-cell\"><style:table-cell-properties fo:padding=\"{}\" fo:border=\"{border}\"/></style:style>", pt(t.pad.min(5.4))));
        out.push_str(&format!("<table:table table:name=\"Table{n}\" table:style-name=\"{tname}\">"));
        for (i, w) in t.grid.iter().enumerate() {
            let cname = format!("{tname}col{i}");
            self.auto.push(format!("<style:style style:name=\"{cname}\" style:family=\"table-column\"><style:table-column-properties style:column-width=\"{}\"/></style:style>", pt(*w)));
            out.push_str(&format!("<table:table-column table:style-name=\"{cname}\"/>"));
        }
        // Row spans: count Continue cells below each Restart.
        for (ri, r) in t.rows.iter().enumerate() {
            out.push_str("<table:table-row>");
            let mut col = 0usize;
            for c in &r.cells {
                let span = c.span.max(1) as usize;
                if c.vmerge == VMerge::Continue {
                    for _ in 0..span {
                        out.push_str("<table:covered-table-cell/>");
                    }
                    col += span;
                    continue;
                }
                let mut attrs = format!(" table:style-name=\"{cell_style}\" office:value-type=\"string\"");
                if span > 1 {
                    attrs += &format!(" table:number-columns-spanned=\"{span}\"");
                }
                if c.vmerge == VMerge::Restart {
                    let mut n = 1;
                    for below in &t.rows[ri + 1..] {
                        match t.cell_at_col_in(below, col) {
                            Some(b) if b.vmerge == VMerge::Continue => n += 1,
                            _ => break,
                        }
                    }
                    attrs += &format!(" table:number-rows-spanned=\"{n}\"");
                }
                let mut inner = String::new();
                self.blocks(&c.blocks, &mut inner);
                out.push_str(&format!("<table:table-cell{attrs}>{inner}</table:table-cell>"));
                for _ in 1..span {
                    out.push_str("<table:covered-table-cell/>");
                }
                col += span;
            }
            out.push_str("</table:table-row>");
        }
        out.push_str("</table:table>");
    }

    fn blocks(&mut self, blocks: &[Block], out: &mut String) {
        let mut i = 0;
        while i < blocks.len() {
            match &blocks[i] {
                Block::Table(t) => {
                    self.table(t, out);
                    i += 1;
                }
                Block::Para(p) if self.doc.resolve_para(p).0.num.is_some_and(|n| n.0 != 0) => {
                    // A run of list paragraphs with the same numbering: nested text:list.
                    let id = self.doc.resolve_para(p).0.num.unwrap().0;
                    let bullets = self.doc.num_level(id, 0).is_none_or(|l| l.format == NumFormat::Bullet);
                    let ls = if bullets { "LBullet" } else { "LNumber" };
                    out.push_str(&format!("<text:list text:style-name=\"{ls}\">"));
                    let mut depth = 0u8;
                    let mut first = true;
                    while let Some(Block::Para(q)) = blocks.get(i) {
                        let Some((_, lvl)) = self.doc.resolve_para(q).0.num.filter(|n| n.0 == id) else { break };
                        if first {
                            out.push_str("<text:list-item>");
                            for _ in 0..lvl {
                                out.push_str("<text:list><text:list-item>");
                            }
                            depth = lvl;
                            first = false;
                        } else if lvl > depth {
                            for _ in depth..lvl {
                                out.push_str("<text:list><text:list-item>");
                            }
                            depth = lvl;
                        } else {
                            for _ in lvl..depth {
                                out.push_str("</text:list-item></text:list>");
                            }
                            out.push_str("</text:list-item><text:list-item>");
                            depth = lvl;
                        }
                        self.para(q, out);
                        i += 1;
                    }
                    for _ in 0..depth {
                        out.push_str("</text:list-item></text:list>");
                    }
                    out.push_str("</text:list-item></text:list>");
                }
                Block::Para(p) => {
                    self.para(p, out);
                    i += 1;
                }
            }
        }
    }
}

trait CellAt {
    fn cell_at_col_in<'r>(&self, row: &'r Row, col: usize) -> Option<&'r Cell>;
}

impl CellAt for Table {
    fn cell_at_col_in<'r>(&self, row: &'r Row, col: usize) -> Option<&'r Cell> {
        let mut c = 0;
        for cell in &row.cells {
            if c == col {
                return Some(cell);
            }
            c += cell.span.max(1) as usize;
            if c > col {
                return None;
            }
        }
        None
    }
}

const NS: &str = r#"xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" xmlns:draw="urn:oasis:names:tc:opendocument:xmlns:drawing:1.0" xmlns:fo="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0" xmlns:xlink="http://www.w3.org/1999/xlink" xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:meta="urn:oasis:names:tc:opendocument:xmlns:meta:1.0" xmlns:svg="urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0" office:version="1.3""#;

fn list_styles() -> String {
    let mut s = String::from("<text:list-style style:name=\"LBullet\">");
    for l in 1..=9 {
        let b = ["•", "◦", "▪"][(l - 1) % 3];
        s += &format!("<text:list-level-style-bullet text:level=\"{l}\" text:bullet-char=\"{b}\"><style:list-level-properties text:list-level-position-and-space-mode=\"label-alignment\"><style:list-level-label-alignment text:label-followed-by=\"listtab\" text:list-tab-stop-position=\"{0}\" fo:text-indent=\"-18pt\" fo:margin-left=\"{0}\"/></style:list-level-properties></text:list-level-style-bullet>", pt(36.0 * l as f32));
    }
    s += "</text:list-style><text:list-style style:name=\"LNumber\">";
    for l in 1..=9 {
        let f = ["1", "a", "i"][(l - 1) % 3];
        s += &format!("<text:list-level-style-number text:level=\"{l}\" style:num-suffix=\".\" style:num-format=\"{f}\"><style:list-level-properties text:list-level-position-and-space-mode=\"label-alignment\"><style:list-level-label-alignment text:label-followed-by=\"listtab\" text:list-tab-stop-position=\"{0}\" fo:text-indent=\"-18pt\" fo:margin-left=\"{0}\"/></style:list-level-properties></text:list-level-style-number>", pt(36.0 * l as f32));
    }
    s + "</text:list-style>"
}

pub fn write(doc: &Document) -> Result<Vec<u8>, String> {
    let mut w = Writer { doc, auto: Vec::new(), para_styles: HashMap::new(), text_styles: HashMap::new(), pictures: Vec::new(), prefix: "", master: None };
    let blocks = &doc.stories[0].blocks;
    let mut body = String::new();
    // Each section: its body blocks, a page layout and a master page.
    let mut start = 0;
    let mut used = Vec::new();
    for (i, sec) in doc.set.sections.iter().enumerate() {
        let end = sec.end.min(blocks.len().saturating_sub(1));
        if start > end && i > 0 {
            continue;
        }
        if i > 0 {
            w.master = Some(format!("S{i}"));
        }
        w.blocks(&blocks[start..=end], &mut body);
        start = end + 1;
        used.push(i);
    }
    if start < blocks.len() {
        w.blocks(&blocks[start..], &mut body);
    }
    let content_auto = std::mem::take(&mut w.auto);
    (w.prefix, w.para_styles, w.text_styles) = ("H", HashMap::new(), HashMap::new());
    let mut layouts = String::new();
    let mut masters = String::new();
    for i in used {
        let sec = &doc.set.sections[i];
        let mut hf = String::new();
        for (story, tag) in [(sec.header[0], "header"), (sec.footer[0], "footer")] {
            if let Some(s) = story.and_then(|s| doc.stories.get(s)) {
                let mut inner = String::new();
                w.blocks(&s.blocks, &mut inner);
                hf += &format!("<style:{tag}>{inner}</style:{tag}>");
            }
        }
        let pg = &sec.page;
        layouts += &format!(
            "<style:page-layout style:name=\"pm{i}\"><style:page-layout-properties fo:page-width=\"{}\" fo:page-height=\"{}\" style:print-orientation=\"{}\" fo:margin-top=\"{}\" fo:margin-right=\"{}\" fo:margin-bottom=\"{}\" fo:margin-left=\"{}\"/></style:page-layout>",
            pt(pg.width),
            pt(pg.height),
            if pg.landscape() { "landscape" } else { "portrait" },
            pt(pg.margin[0]),
            pt(pg.margin[1]),
            pt(pg.margin[2]),
            pt(pg.margin[3]),
        );
        let name = if i == 0 { "Standard".to_string() } else { format!("S{i}") };
        masters += &format!("<style:master-page style:name=\"{name}\" style:page-layout-name=\"pm{i}\">{hf}</style:master-page>");
    }
    let content = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?><office:document-content {NS}><office:automatic-styles>{}{}</office:automatic-styles><office:body><office:text>{body}</office:text></office:body></office:document-content>",
        content_auto.join(""),
        list_styles()
    );
    // Named styles.
    let mut named = String::new();
    let dp = para_attrs(&doc.set.defaults_para);
    let dc = char_attrs(&doc.set.defaults_char);
    named += &format!("<style:default-style style:family=\"paragraph\"><style:paragraph-properties{dp}/><style:text-properties{dc}/></style:default-style>");
    let normal = doc.style(doc.set.normal.as_deref().unwrap_or("Normal"));
    let (np, nc) = normal.map(|n| (para_attrs(&n.para), char_attrs(&n.chr))).unwrap_or_default();
    named += &style_xml("Standard", "paragraph", None, Some("Default Paragraph Style"), &np, &nc, " style:class=\"text\"");
    for s in &doc.set.styles {
        let fam = if s.kind == StyleKind::Char { "text" } else { "paragraph" };
        if fam == "paragraph" && s.id.as_ref() == doc.set.normal.as_deref().unwrap_or("Normal") {
            continue;
        }
        let parent = s.based_on.as_deref().filter(|b| Some(*b) != doc.set.normal.as_deref() && *b != "Normal").or(if fam == "paragraph" { Some("Standard") } else { None });
        let extra = match s.para.outline {
            Some(l) if fam == "paragraph" => format!(" style:default-outline-level=\"{}\"", l + 1),
            _ => String::new(),
        };
        named += &style_xml(&s.id, fam, parent, Some(&s.name), &if fam == "paragraph" { para_attrs(&s.para) } else { String::new() }, &char_attrs(&s.chr), &extra);
    }
    let styles = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?><office:document-styles {NS}><office:styles>{named}</office:styles><office:automatic-styles>{layouts}{}{}</office:automatic-styles><office:master-styles>{masters}</office:master-styles></office:document-styles>",
        w.auto.join(""),
        list_styles()
    );
    let m = &doc.set.meta;
    let meta = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?><office:document-meta {NS}><office:meta><meta:generator>Iskra Writer</meta:generator><dc:title>{}</dc:title><dc:subject>{}</dc:subject><meta:initial-creator>{}</meta:initial-creator><meta:keyword>{}</meta:keyword></office:meta></office:document-meta>",
        esc(&m.title),
        esc(&m.subject),
        esc(&m.author),
        esc(&m.keywords)
    );
    let mut manifest = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?><manifest:manifest xmlns:manifest=\"urn:oasis:names:tc:opendocument:xmlns:manifest:1.0\" manifest:version=\"1.3\"><manifest:file-entry manifest:full-path=\"/\" manifest:media-type=\"application/vnd.oasis.opendocument.text\"/>");
    for f in ["content.xml", "styles.xml", "meta.xml"] {
        manifest += &format!("<manifest:file-entry manifest:full-path=\"{f}\" manifest:media-type=\"text/xml\"/>");
    }
    for p in &w.pictures {
        let mt = match p.rsplit('.').next().map(|e| e.to_ascii_lowercase()).as_deref() {
            Some("jpg" | "jpeg") => "image/jpeg",
            Some("gif") => "image/gif",
            Some("bmp") => "image/bmp",
            _ => "image/png",
        };
        manifest += &format!("<manifest:file-entry manifest:full-path=\"Pictures/{}\" manifest:media-type=\"{mt}\"/>", esc(p));
    }
    manifest += "</manifest:manifest>";

    let mut buf = std::io::Cursor::new(Vec::new());
    {
        let mut z = zip::ZipWriter::new(&mut buf);
        let stored = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
        let deflate = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        let e = |e: zip::result::ZipError| e.to_string();
        // The mimetype comes first and uncompressed (how ODF files are recognised).
        z.start_file("mimetype", stored).map_err(e)?;
        z.write_all(b"application/vnd.oasis.opendocument.text").map_err(|e| e.to_string())?;
        for (name, data) in [("content.xml", content.as_bytes()), ("styles.xml", styles.as_bytes()), ("meta.xml", meta.as_bytes()), ("META-INF/manifest.xml", manifest.as_bytes())] {
            z.start_file(name, deflate).map_err(e)?;
            z.write_all(data).map_err(|e| e.to_string())?;
        }
        for p in &w.pictures {
            if let Some(b) = doc.media.get(p) {
                z.start_file(format!("Pictures/{p}"), stored).map_err(e)?;
                z.write_all(b).map_err(|e| e.to_string())?;
            }
        }
        z.finish().map_err(e)?;
    }
    Ok(buf.into_inner())
}
