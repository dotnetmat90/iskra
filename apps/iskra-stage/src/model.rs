//! The deck: pages (slides, layouts, masters) made of shapes, in EMU (914,400 per inch).
//!
//! Everything Stage does not model is kept: every shape holds its original XML element (`raw`)
//! and the writer patches the position and text into a copy of it. No UI in here, so the round
//! trip is tested headless.

use crate::xml::{El, Node};
use std::collections::BTreeMap;

pub type Emu = i64;
pub const IN: Emu = 914_400;
/// 16:9 as PowerPoint writes it (13.333 in × 7.5 in) and 4:3 (10 in × 7.5 in).
pub const WIDE: (Emu, Emu) = (12_192_000, 6_858_000);
pub const STANDARD: (Emu, Emu) = (9_144_000, 6_858_000);

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Xfrm {
    pub x: Emu,
    pub y: Emu,
    pub cx: Emu,
    pub cy: Emu,
    /// Rotation in 60,000ths of a degree.
    pub rot: i64,
    pub flip_h: bool,
    pub flip_v: bool,
}

impl Xfrm {
    pub fn new(x: Emu, y: Emu, cx: Emu, cy: Emu) -> Xfrm {
        Xfrm { x, y, cx, cy, ..Default::default() }
    }
    pub fn contains(&self, px: f64, py: f64) -> bool {
        px >= self.x as f64 && py >= self.y as f64 && px <= (self.x + self.cx) as f64 && py <= (self.y + self.cy) as f64
    }
}

/// A placeholder reference: `type` (default "obj") and `idx`.
#[derive(Clone, Debug, PartialEq)]
pub struct Ph {
    pub typ: String,
    pub idx: Option<u32>,
}

#[derive(Clone, Debug)]
pub enum Kind {
    /// A text box or placeholder without a preset outline.
    Text,
    /// `a:prstGeom`: rect, roundRect, ellipse, line, rightArrow drawn; others as their box.
    Prst(String),
    Cust,
    /// `media` is the part name of the image, when its relationship resolved.
    Pic { media: Option<String> },
    Table(Table),
    /// The values it holds, when it is a bar, line or pie chart (else drawn as a grey box).
    Chart(Option<Box<crate::chart::Chart>>),
    Group { kids: Vec<Shape> },
    Unknown,
}

#[derive(Clone, Debug)]
pub struct Shape {
    pub id: u32,
    pub name: String,
    pub xfrm: Option<Xfrm>,
    pub kind: Kind,
    pub ph: Option<Ph>,
    pub text: Option<TextBody>,
    /// The original element; the writer patches position and text into a copy.
    pub raw: El,
}

#[derive(Clone, Debug, Default)]
pub struct TextBody {
    /// `a:bodyPr`, kept as read.
    pub body: El,
    /// `a:lstStyle`, kept as read.
    pub lst: Option<El>,
    pub paras: Vec<Para>,
}

#[derive(Clone, Debug, Default)]
pub struct Para {
    pub ppr: Option<El>,
    pub runs: Vec<Run>,
    pub end: Option<El>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum RunKind {
    Text,
    Break,
    /// A field (slide number, date): kept as read.
    Field,
}

#[derive(Clone, Debug)]
pub struct Run {
    pub kind: RunKind,
    pub rpr: Option<El>,
    pub text: String,
    /// The whole element of a field.
    pub raw: Option<El>,
}

impl TextBody {
    pub fn plain(&self) -> String {
        self.paras.iter().map(|p| p.text()).collect::<Vec<_>>().join("\n")
    }
    pub fn empty() -> TextBody {
        TextBody { body: El { name: "a:bodyPr".into(), ..Default::default() }, lst: None, paras: vec![Para::default()] }
    }
    /// Replaces the text with `s` (paragraphs at `\n`), keeping the first run's formatting and
    /// each paragraph's properties as far as paragraphs still line up.
    pub fn set_plain(&mut self, s: &str) {
        let lines: Vec<&str> = s.split('\n').collect();
        let mut paras = Vec::with_capacity(lines.len());
        for (i, l) in lines.iter().enumerate() {
            let old = self.paras.get(i).or(self.paras.last());
            let rpr = old.and_then(|p| p.runs.iter().find(|r| r.kind == RunKind::Text).and_then(|r| r.rpr.clone()));
            let runs = if l.is_empty() { vec![] } else { vec![Run { kind: RunKind::Text, rpr, text: l.to_string(), raw: None }] };
            paras.push(Para { ppr: old.and_then(|p| p.ppr.clone()), runs, end: old.and_then(|p| p.end.clone()) });
        }
        self.paras = paras;
    }
}

impl Para {
    pub fn text(&self) -> String {
        self.runs.iter().map(|r| if r.kind == RunKind::Break { "\u{b}" } else { r.text.as_str() }).collect()
    }
    pub fn level(&self) -> usize {
        self.ppr.as_ref().and_then(|p| p.attr("lvl")).and_then(|v| v.parse().ok()).unwrap_or(0usize).min(8)
    }
}

#[derive(Clone, Debug, Default)]
pub struct Table {
    pub cols: Vec<Emu>,
    pub rows: Vec<Vec<Option<TextBody>>>,
    pub row_h: Vec<Emu>,
}

/// Relationships of a part, as read (`Id`, `Type` tail, `Target`, external).
#[derive(Clone, Debug, Default)]
pub struct Rel {
    pub id: String,
    /// The last part of the type URI ("slideLayout"); `full` is the whole URI as read.
    pub typ: String,
    pub full: String,
    pub target: String,
    pub external: bool,
}

/// A slide, a layout or a master.
#[derive(Clone, Debug)]
pub struct Page {
    pub part: String,
    pub root: El,
    pub shapes: Vec<Shape>,
    /// Slide: its layout; layout: its master; master: its theme (indices into the deck).
    pub link: Option<usize>,
    /// Slide only: `p:sldId` id and the relationship id in presentation.xml.rels.
    pub sld_id: u32,
    pub rid: String,
    pub notes: Notes,
    pub rels: Vec<Rel>,
    pub rels_dirty: bool,
    /// Edited since it was read: the writer reserialises it. Otherwise its bytes are kept.
    pub dirty: bool,
    pub orig: Option<Vec<u8>>,
    /// Could not be parsed: shown empty, never edited, kept as it is.
    pub readonly: bool,
    /// Bumped on every change, so thumbnails know when to redraw.
    pub rev: u64,
}

#[derive(Clone, Debug, Default)]
pub struct Notes {
    pub part: Option<String>,
    pub text: String,
    pub orig: String,
}

#[derive(Clone, Debug, Default)]
pub struct Theme {
    pub part: String,
    pub name: String,
    /// dk1 lt1 dk2 lt2 accent1..6 hlink folHlink, as RGB.
    pub colors: BTreeMap<String, u32>,
    pub major: String,
    pub minor: String,
}

#[derive(Clone, Debug, Default)]
pub struct MasterInfo {
    /// bg1 -> lt1, tx1 -> dk1 ...
    pub clr_map: BTreeMap<String, String>,
}

pub struct Deck {
    /// Chart parts added by `chart_shape` in this session; the writer drops the ones no shape uses.
    pub new_charts: Vec<String>,
    pub size: Emu2,
    pub slides: Vec<Page>,
    pub layouts: Vec<Page>,
    pub masters: Vec<Page>,
    pub master_info: Vec<MasterInfo>,
    pub themes: Vec<Theme>,
    /// `p:defaultTextStyle` of presentation.xml.
    pub default_text: Option<El>,
    /// Every part of the package as read, in order (media, rels, everything).
    pub parts: Vec<(String, Vec<u8>)>,
    /// The slide parts in order as read: the writer rebuilds `sldIdLst` when this differs.
    pub orig_slides: Vec<String>,
    pub orig_size: Emu2,
    pub history: History,
    /// Counts every change; `saved_version` is what it was when the deck was last saved.
    pub version: u64,
    pub saved_version: u64,
    pub(crate) next_id: u32,
}

pub type Emu2 = (Emu, Emu);

/// A new slide's XML: no shapes yet (they are written from the model).
const SLIDE_XML: &str = r#"<p:sld xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main"><p:cSld><p:spTree><p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="0" cy="0"/><a:chOff x="0" y="0"/><a:chExt cx="0" cy="0"/></a:xfrm></p:grpSpPr></p:spTree></p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:sld>"#;

#[derive(Clone, Debug)]
pub enum Op {
    SetXfrm { s: usize, i: usize, from: Option<Xfrm>, to: Option<Xfrm> },
    SetText { s: usize, i: usize, from: Option<TextBody>, to: Option<TextBody> },
    Insert { s: usize, i: usize, shape: Box<Shape> },
    Remove { s: usize, i: usize, shape: Box<Shape> },
    Z { s: usize, from: usize, to: usize },
    InsertSlide { i: usize, slide: Box<Page> },
    RemoveSlide { i: usize, slide: Box<Page> },
    MoveSlide { from: usize, to: usize },
    Notes { s: usize, from: String, to: String },
    Size { from: Emu2, to: Emu2 },
    /// A slide's transition and timing nodes (see `anim`).
    Extras { s: usize, from: Vec<crate::xml::Node>, to: Vec<crate::xml::Node> },
}

#[derive(Default)]
pub struct History {
    done: Vec<Op>,
    undone: Vec<Op>,
}

impl Deck {
    /// A deck of one titled slide, 16:9, with the Graphite theme (see `themes`).
    pub fn blank() -> Deck {
        Deck::new(0)
    }

    /// A new deck in one of the Iskra themes (0 dark, 1 light, 2 paper), with a title slide.
    pub fn new(theme_i: usize) -> Deck {
        let theme = crate::themes::theme(theme_i);
        let master = crate::themes::master_page(theme_i);
        let layouts = crate::themes::layout_pages();
        let mut d = Deck {
            new_charts: vec![],
            size: WIDE,
            slides: vec![],
            layouts,
            masters: vec![master],
            master_info: vec![crate::themes::master_info(theme_i)],
            themes: vec![theme],
            default_text: None,
            parts: vec![],
            orig_slides: vec![],
            orig_size: WIDE,
            history: History::default(),
            version: 0,
            saved_version: 0,
            next_id: 100,
        };
        // The package a new deck is written as: the master lists its layouts and the theme.
        let rel = |id: String, typ: &str, target: String| Rel { id, typ: typ.into(), full: String::new(), target, external: false };
        for (i, l) in d.layouts.iter_mut().enumerate() {
            l.link = Some(0);
            l.rels = vec![rel("rId1".into(), "slideMaster", "../slideMasters/slideMaster1.xml".into())];
            l.rels_dirty = true;
            let _ = i;
        }
        let n = d.layouts.len();
        d.masters[0].link = Some(0);
        d.masters[0].rels = (1..=n).map(|i| rel(format!("rId{i}"), "slideLayout", format!("../slideLayouts/slideLayout{i}.xml"))).chain([rel(format!("rId{}", n + 1), "theme", "../theme/theme1.xml".into())]).collect();
        d.masters[0].rels_dirty = true;
        let s = d.new_slide(0);
        d.slides.push(s);
        d.history = History::default();
        d.version = 0;
        d
    }

    /// A chart on slide `s`, centred: its part and relationship are added to the deck now, and
    /// the frame comes back for `Op::Insert`. (Undo leaves the part in the package, unused.)
    pub fn chart_shape(&mut self, s: usize, chart: crate::chart::Chart) -> Shape {
        let id = self.fresh_id();
        let n = (1..).find(|n| !self.parts.iter().any(|(k, _)| *k == format!("ppt/charts/chart{n}.xml"))).unwrap();
        let part = format!("ppt/charts/chart{n}.xml");
        self.new_charts.push(part.clone());
        self.parts.push((part, crate::chart::write(&chart)));
        let page = &mut self.slides[s];
        let rid = (1..).map(|i| format!("rId{i}")).find(|r| !page.rels.iter().any(|x| x.id == *r)).unwrap();
        page.rels.push(Rel { id: rid.clone(), typ: "chart".into(), full: String::new(), target: format!("../charts/chart{n}.xml"), external: false });
        page.rels_dirty = true;
        let (w, h) = (self.size.0 * 3 / 4, self.size.1 * 3 / 4);
        let mut sh = crate::io::pptx::read_shape(&crate::chart::frame(id, &format!("Chart {id}"), &rid), &page.part, &[]);
        sh.kind = Kind::Chart(Some(Box::new(chart)));
        sh.xfrm = Some(Xfrm::new((self.size.0 - w) / 2, (self.size.1 - h) / 2, w, h));
        sh
    }

    /// A table of the cells, centred, as wide as most of the slide.
    pub fn table_shape(&mut self, cells: &[Vec<String>]) -> Shape {
        let id = self.fresh_id();
        let w = self.size.0 * 4 / 5;
        let row_h = (self.size.1 / 12).min(self.size.1 * 7 / 10 / cells.len().max(1) as i64);
        let mut sh = crate::io::pptx::read_shape(&crate::chart::table_frame(id, &format!("Table {id}"), cells, w, row_h), "", &[]);
        sh.xfrm = Some(Xfrm::new((self.size.0 - w) / 2, (self.size.1 - row_h * cells.len() as i64) / 2, w, row_h * cells.len() as i64));
        sh
    }

    pub fn fresh_id(&mut self) -> u32 {
        self.next_id += 1;
        self.next_id
    }

    /// Ids start above everything read.
    pub fn bump_ids(&mut self) {
        fn walk(v: &[Shape], m: &mut u32) {
            for s in v {
                *m = (*m).max(s.id);
                if let Kind::Group { kids } = &s.kind {
                    walk(kids, m);
                }
            }
        }
        let mut m = self.next_id;
        for p in self.slides.iter().chain(&self.layouts).chain(&self.masters) {
            walk(&p.shapes, &mut m);
        }
        self.next_id = m;
    }

    /// A new slide from layout `layout`, its placeholders empty. Not inserted.
    pub fn new_slide(&mut self, layout: usize) -> Page {
        let mut shapes = Vec::new();
        if let Some(l) = self.layouts.get(layout) {
            let phs: Vec<Shape> = l.shapes.iter().filter(|s| s.ph.as_ref().is_some_and(|p| !matches!(p.typ.as_str(), "dt" | "ftr" | "sldNum"))).cloned().collect();
            for p in phs {
                let id = self.fresh_id();
                shapes.push(placeholder_shape(id, &p));
            }
        }
        let n = self.next_slide_n();
        let sld_id = self.slides.iter().map(|s| s.sld_id).max().unwrap_or(255).max(255) + 1;
        let mut p = Page::new(&format!("ppt/slides/slide{n}.xml"), shapes);
        p.root = crate::xml::parse(SLIDE_XML.as_bytes()).expect("the slide template");
        if let Some(l) = self.layouts.get(layout) {
            let file = l.part.rsplit('/').next().unwrap_or("slideLayout1.xml");
            p.rels = vec![Rel { id: "rId1".into(), typ: "slideLayout".into(), full: String::new(), target: format!("../slideLayouts/{file}"), external: false }];
            p.rels_dirty = true;
        }
        p.link = Some(layout);
        p.sld_id = sld_id;
        p.rid = format!("rIdStage{n}");
        p.dirty = true;
        p
    }

    /// The number for a new slide part (`ppt/slides/slideN.xml`): above every slide and part there is.
    pub fn next_slide_n(&self) -> u32 {
        let num = |p: &str| p.strip_prefix("ppt/slides/slide")?.strip_suffix(".xml")?.parse::<u32>().ok();
        self.slides.iter().map(|s| s.part.as_str()).chain(self.parts.iter().map(|(k, _)| k.as_str())).filter_map(num).max().unwrap_or(0) + 1
    }

    pub fn slide_count(&self) -> usize {
        self.slides.len()
    }

    /// Applies an operation and remembers it for undo.
    pub fn apply(&mut self, op: Op) -> bool {
        if !self.can(&op) {
            return false;
        }
        let inv = self.run(op);
        self.history.done.push(inv);
        self.history.undone.clear();
        true
    }

    pub fn undo(&mut self) -> bool {
        match self.history.done.pop() {
            Some(op) => {
                let inv = self.run(op);
                self.history.undone.push(inv);
                true
            }
            None => false,
        }
    }

    pub fn redo(&mut self) -> bool {
        match self.history.undone.pop() {
            Some(op) => {
                let inv = self.run(op);
                self.history.done.push(inv);
                true
            }
            None => false,
        }
    }

    pub fn can_undo(&self) -> bool {
        !self.history.done.is_empty()
    }
    pub fn can_redo(&self) -> bool {
        !self.history.undone.is_empty()
    }
    /// True when something changed since the deck was read or last saved.
    pub fn modified(&self) -> bool {
        self.version != self.saved_version
    }
    pub fn mark_saved(&mut self) {
        self.saved_version = self.version;
    }

    fn can(&self, op: &Op) -> bool {
        let ro = |s: usize| self.slides.get(s).is_some_and(|p| !p.readonly);
        match op {
            Op::SetXfrm { s, i, .. } | Op::SetText { s, i, .. } => ro(*s) && self.slides[*s].shapes.get(*i).is_some(),
            Op::Insert { s, i, .. } => ro(*s) && *i <= self.slides[*s].shapes.len(),
            Op::Remove { s, i, .. } => ro(*s) && *i < self.slides[*s].shapes.len(),
            Op::Z { s, from, to } => ro(*s) && *from < self.slides[*s].shapes.len() && *to < self.slides[*s].shapes.len(),
            Op::InsertSlide { i, .. } => *i <= self.slides.len(),
            Op::RemoveSlide { i, .. } => *i < self.slides.len() && self.slides.len() > 1,
            Op::MoveSlide { from, to } => *from < self.slides.len() && *to < self.slides.len(),
            Op::Notes { s, .. } => ro(*s),
            Op::Size { .. } => true,
            Op::Extras { s, .. } => ro(*s),
        }
    }

    /// Does the operation and returns the one that undoes it.
    fn run(&mut self, op: Op) -> Op {
        self.version += 1;
        match op {
            Op::SetXfrm { s, i, from, to } => {
                self.slides[s].shapes[i].xfrm = to;
                self.slides[s].touch();
                Op::SetXfrm { s, i, from: to, to: from }
            }
            Op::SetText { s, i, from, to } => {
                self.slides[s].shapes[i].text = to.clone();
                self.slides[s].touch();
                Op::SetText { s, i, from: to, to: from }
            }
            Op::Insert { s, i, shape } => {
                self.slides[s].shapes.insert(i, *shape.clone());
                self.slides[s].touch();
                Op::Remove { s, i, shape }
            }
            Op::Remove { s, i, shape } => {
                self.slides[s].shapes.remove(i);
                self.slides[s].touch();
                Op::Insert { s, i, shape }
            }
            Op::Z { s, from, to } => {
                let sh = self.slides[s].shapes.remove(from);
                self.slides[s].shapes.insert(to, sh);
                self.slides[s].touch();
                Op::Z { s, from: to, to: from }
            }
            Op::InsertSlide { i, slide } => {
                self.slides.insert(i, *slide.clone());
                Op::RemoveSlide { i, slide }
            }
            Op::RemoveSlide { i, slide } => {
                self.slides.remove(i);
                Op::InsertSlide { i, slide }
            }
            Op::MoveSlide { from, to } => {
                let s = self.slides.remove(from);
                self.slides.insert(to, s);
                Op::MoveSlide { from: to, to: from }
            }
            Op::Notes { s, from, to } => {
                self.slides[s].notes.text = to.clone();
                self.slides[s].touch();
                Op::Notes { s, from: to, to: from }
            }
            Op::Extras { s, from, to } => {
                crate::anim::set_extras(&mut self.slides[s].root, to.clone());
                self.slides[s].touch();
                Op::Extras { s, from: to, to: from }
            }
            Op::Size { from, to } => {
                self.rescale(from, to);
                self.size = to;
                Op::Size { from: to, to: from }
            }
        }
    }

    /// Changing the slide size scales every position, as PowerPoint does ("ensure fit" is later).
    fn rescale(&mut self, from: Emu2, to: Emu2) {
        let (fx, fy) = (to.0 as f64 / from.0 as f64, to.1 as f64 / from.1 as f64);
        fn walk(v: &mut [Shape], fx: f64, fy: f64) {
            for s in v {
                if let Some(x) = &mut s.xfrm {
                    x.x = (x.x as f64 * fx).round() as Emu;
                    x.y = (x.y as f64 * fy).round() as Emu;
                    x.cx = (x.cx as f64 * fx).round() as Emu;
                    x.cy = (x.cy as f64 * fy).round() as Emu;
                }
                // Group children are in the group's own coordinate space: they scale with it.
            }
        }
        for p in self.slides.iter_mut().chain(&mut self.layouts).chain(&mut self.masters) {
            if !p.readonly {
                walk(&mut p.shapes, fx, fy);
                p.touch();
            }
        }
    }
}

impl Page {
    pub fn new(part: &str, shapes: Vec<Shape>) -> Page {
        Page {
            part: part.into(),
            root: El::default(),
            shapes,
            link: None,
            sld_id: 0,
            rid: String::new(),
            notes: Notes::default(),
            rels: vec![],
            rels_dirty: false,
            dirty: false,
            orig: None,
            readonly: false,
            rev: 1,
        }
    }
    pub fn touch(&mut self) {
        self.dirty = true;
        self.rev += 1;
    }
}

/// An empty placeholder shape on a slide, from the layout's one: it inherits position and style.
fn placeholder_shape(id: u32, layout: &Shape) -> Shape {
    let ph = layout.ph.clone().unwrap();
    let mut a = vec![("type".to_string(), ph.typ.clone())];
    if ph.typ == "obj" || ph.typ.is_empty() {
        a.clear();
    }
    if let Some(i) = ph.idx {
        a.push(("idx".into(), i.to_string()));
    }
    let el = |n: &str, attrs: Vec<(String, String)>, kids: Vec<El>| El { name: n.into(), attrs, kids: kids.into_iter().map(Node::El).collect() };
    let raw = el(
        "p:sp",
        vec![],
        vec![
            el("p:nvSpPr", vec![], vec![
                el("p:cNvPr", vec![("id".into(), id.to_string()), ("name".into(), format!("{} {id}", layout.name))], vec![]),
                el("p:cNvSpPr", vec![], vec![el("a:spLocks", vec![("noGrp".into(), "1".into())], vec![])]),
                el("p:nvPr", vec![], vec![el("p:ph", a, vec![])]),
            ]),
            el("p:spPr", vec![], vec![]),
        ],
    );
    Shape { id, name: format!("{} {id}", layout.name), xfrm: None, kind: Kind::Text, ph: Some(ph), text: Some(TextBody::empty()), raw }
}

/// A new text box, `p:sp` with `txBox="1"`.
pub fn text_box(id: u32, x: Emu, y: Emu, cx: Emu, cy: Emu, text: &str) -> Shape {
    let el = |n: &str, attrs: Vec<(&str, &str)>, kids: Vec<El>| El { name: n.into(), attrs: attrs.into_iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(), kids: kids.into_iter().map(Node::El).collect() };
    let id_s = id.to_string();
    let name = format!("TextBox {id}");
    let raw = el(
        "p:sp",
        vec![],
        vec![
            el("p:nvSpPr", vec![], vec![el("p:cNvPr", vec![("id", &id_s), ("name", &name)], vec![]), el("p:cNvSpPr", vec![("txBox", "1")], vec![]), el("p:nvPr", vec![], vec![])]),
            el("p:spPr", vec![], vec![el("a:prstGeom", vec![("prst", "rect")], vec![el("a:avLst", vec![], vec![])]), el("a:noFill", vec![], vec![])]),
        ],
    );
    let mut t = TextBody { body: el("a:bodyPr", vec![("wrap", "square"), ("rtlCol", "0")], vec![el("a:spAutoFit", vec![], vec![])]), lst: None, paras: vec![Para::default()] };
    t.set_plain(text);
    Shape { id, name, xfrm: Some(Xfrm::new(x, y, cx, cy)), kind: Kind::Text, ph: None, text: Some(t), raw }
}

/// A new preset shape ("rect", "roundRect", "ellipse", "line", "rightArrow") filled with accent 1.
pub fn preset(id: u32, prst: &str, x: Emu, y: Emu, cx: Emu, cy: Emu) -> Shape {
    let el = |n: &str, attrs: Vec<(&str, &str)>, kids: Vec<El>| El { name: n.into(), attrs: attrs.into_iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(), kids: kids.into_iter().map(Node::El).collect() };
    let id_s = id.to_string();
    let name = format!("Shape {id}");
    let line = prst == "line";
    let mut sp = vec![el("a:prstGeom", vec![("prst", prst)], vec![el("a:avLst", vec![], vec![])])];
    if !line {
        sp.push(el("a:solidFill", vec![], vec![el("a:schemeClr", vec![("val", "accent1")], vec![])]));
    }
    sp.push(el("a:ln", vec![("w", if line { "28575" } else { "12700" })], vec![el("a:solidFill", vec![], vec![el("a:schemeClr", vec![("val", if line { "accent1" } else { "bg1" })], vec![])])]));
    let (tag, nv) = if line { ("p:cxnSp", "p:nvCxnSpPr") } else { ("p:sp", "p:nvSpPr") };
    let cnv = if line { "p:cNvCxnSpPr" } else { "p:cNvSpPr" };
    let raw = el(tag, vec![], vec![el(nv, vec![], vec![el("p:cNvPr", vec![("id", &id_s), ("name", &name)], vec![]), el(cnv, vec![], vec![]), el("p:nvPr", vec![], vec![])]), el("p:spPr", vec![], sp)]);
    let text = if line { None } else { Some(TextBody::empty()) };
    Shape { id, name, xfrm: Some(Xfrm::new(x, y, cx, cy)), kind: Kind::Prst(prst.into()), ph: None, text, raw }
}

/// A picture of `cx × cy` showing the image part `media` through relationship `rid`.
pub fn picture(id: u32, rid: &str, media: &str, x: Emu, y: Emu, cx: Emu, cy: Emu) -> Shape {
    let el = |n: &str, attrs: Vec<(&str, &str)>, kids: Vec<El>| El { name: n.into(), attrs: attrs.into_iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(), kids: kids.into_iter().map(Node::El).collect() };
    let id_s = id.to_string();
    let name = format!("Picture {id}");
    let raw = el(
        "p:pic",
        vec![],
        vec![
            el("p:nvPicPr", vec![], vec![el("p:cNvPr", vec![("id", &id_s), ("name", &name)], vec![]), el("p:cNvPicPr", vec![], vec![el("a:picLocks", vec![("noChangeAspect", "1")], vec![])]), el("p:nvPr", vec![], vec![])]),
            el("p:blipFill", vec![], vec![el("a:blip", vec![("r:embed", rid)], vec![]), el("a:stretch", vec![], vec![el("a:fillRect", vec![], vec![])])]),
            el("p:spPr", vec![], vec![el("a:prstGeom", vec![("prst", "rect")], vec![el("a:avLst", vec![], vec![])])]),
        ],
    );
    Shape { id, name, xfrm: Some(Xfrm::new(x, y, cx, cy)), kind: Kind::Pic { media: Some(media.into()) }, ph: None, text: None, raw }
}

impl Shape {
    /// Index path helpers for the UI: the box to hit-test (explicit only; see `layout::resolved`).
    pub fn is_locked(&self) -> bool {
        matches!(self.kind, Kind::Unknown)
    }
}

impl Deck {
    /// Adds the image to the package and to slide `s`'s relationships, and returns a picture
    /// shape centred on the slide at up to 60% of its size (not inserted).
    pub fn add_picture(&mut self, s: usize, bytes: Vec<u8>, ext: &str) -> Result<Shape, String> {
        let (iw, ih) = image::load_from_memory(&bytes).map_err(|e| e.to_string())?.to_rgba8().dimensions();
        if iw == 0 || ih == 0 {
            return Err("empty picture".into());
        }
        let ext = ext.to_ascii_lowercase();
        let ext = if ext == "jpeg" { "jpg".to_string() } else { ext };
        let mut n = self.parts.iter().filter(|(k, _)| k.starts_with("ppt/media/")).count() + 1;
        let media = loop {
            let name = format!("ppt/media/image{n}.{ext}");
            if !self.parts.iter().any(|(k, _)| *k == name) {
                break name;
            }
            n += 1;
        };
        self.parts.push((media.clone(), bytes));
        let id = self.fresh_id();
        let page = self.slides.get_mut(s).ok_or("no such slide")?;
        let rid = format!("rId{}", page.rels.iter().filter_map(|r| r.id.strip_prefix("rId")?.parse::<u32>().ok()).max().unwrap_or(0) + 1);
        page.rels.push(Rel { id: rid.clone(), typ: "image".into(), full: String::new(), target: format!("../media/{}", media.rsplit('/').next().unwrap()), external: false });
        page.rels_dirty = true;
        let (sw, sh) = (self.size.0 as f64, self.size.1 as f64);
        let k = (sw * 0.6 / iw as f64).min(sh * 0.6 / ih as f64);
        let (cx, cy) = ((iw as f64 * k) as Emu, (ih as f64 * k) as Emu);
        Ok(picture(id, &rid, &media, (self.size.0 - cx) / 2, (self.size.1 - cy) / 2, cx, cy))
    }
}
