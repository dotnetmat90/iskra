//! Layout: paragraphs into lines (shaped by cosmic-text, broken by our own line breaker so we
//! get hyphenation, tab stops, justification and text wrapping around images), blocks into
//! boxes, boxes into pages. Screen, PDF and the agent API all use this one layout, so what is
//! printed is what was on screen. Units are points.

pub use iskra_office_core::fonts;
pub mod math;

use crate::doc::*;
use cosmic_text::{Attrs, AttrsList, CacheKeyFlags, Family, FontSystem, Metrics, ShapeGlyph, ShapeLine, Shaping, Style as FStyle, Weight};
use std::collections::HashMap;
use std::sync::Arc;

pub use cosmic_text::fontdb;

/// A positioned glyph; `x` from the column's left edge, `dy` from the baseline.
#[derive(Clone, Debug)]
pub struct G {
    pub font: fontdb::ID,
    pub weight: fontdb::Weight,
    pub flags: CacheKeyFlags,
    pub id: u16,
    pub size: f32,
    pub x: f32,
    pub dy: f32,
    pub adv: f32,
    pub color: u32,
    /// Bytes of the paragraph text it shows (both 0 for labels and hyphens).
    pub start: u32,
    pub end: u32,
    /// 0 text, 1 list label, 2 hyphen.
    pub kind: u8,
}

#[derive(Clone, Debug)]
pub struct Deco {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub color: u32,
    /// Drawn under the text (highlight) or over it (underline, strike).
    pub under: bool,
}

#[derive(Clone, Debug)]
pub struct Obj {
    pub x: f32,
    pub w: f32,
    pub h: f32,
    pub off: usize,
    pub media: Arc<str>,
}

/// The room a floating object takes from text: (top, bottom, left, right), y and x in the
/// column from the paragraph's top / left edge. None: the text runs over or behind it.
fn exclusion(wrap: Wrap, x: f32, y: f32, w: f32, h: f32) -> Option<(f32, f32, f32, f32)> {
    match wrap {
        Wrap::Square => Some((y - 4.0, y + h + 6.0, x - 8.0, x + w + 8.0)),
        Wrap::Tight => Some((y - 1.0, y + h + 1.0, x - 3.0, x + w + 3.0)),
        Wrap::TopBottom => Some((y - 4.0, y + h + 6.0, -1e6, 1e6)),
        Wrap::None => None,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Brk {
    None,
    Line,
    Page,
}

#[derive(Clone, Debug)]
pub struct Line {
    pub start: usize,
    pub end: usize,
    /// Top, relative to the paragraph's first line.
    pub y: f32,
    pub h: f32,
    /// Baseline from the line's top.
    pub base: f32,
    pub glyphs: Vec<G>,
    pub decos: Vec<Deco>,
    pub objs: Vec<Obj>,
    /// Caret stops (byte offset, x), sorted by offset.
    pub stops: Vec<(u32, f32)>,
    pub brk: Brk,
    /// Text area of the line (for shading and selection to the line end).
    pub left: f32,
    pub right: f32,
}

#[derive(Clone, Debug)]
pub struct ParaLayout {
    pub lines: Vec<Line>,
    pub before: f32,
    pub after: f32,
    pub keep_next: bool,
    pub keep_lines: bool,
    pub break_before: bool,
    pub shading: Option<u32>,
    pub border: Option<Border>,
    /// Floating images: (x from column left, y from the paragraph top, image).
    pub floats: Vec<(f32, f32, ImageRef)>,
    /// Floating shapes and text boxes: (x from column left, y from the paragraph top, shape).
    pub shapes: Vec<(f32, f32, ShapeRef)>,
    pub notes: Vec<usize>,
    pub empty: bool,
    /// The paragraph's text and label (what the glyphs show, for PDF text and search).
    pub text: Arc<str>,
    pub label: String,
}

impl ParaLayout {
    pub fn height(&self) -> f32 {
        self.lines.last().map(|l| l.y + l.h).unwrap_or(0.0)
    }
}

impl Line {
    pub fn x_of(&self, off: usize) -> f32 {
        let mut best = self.stops.first().map(|s| s.1).unwrap_or(self.left);
        for &(o, x) in &self.stops {
            let o = o as usize;
            if o <= off {
                best = x;
            }
            if o == off {
                return x;
            }
        }
        best
    }
    pub fn off_at(&self, x: f32) -> usize {
        self.stops.iter().min_by(|a, b| (a.1 - x).abs().total_cmp(&(b.1 - x).abs())).map(|s| s.0 as usize).unwrap_or(self.start)
    }
}

/// Field values while laying out (page numbers in headers, note numbers).
#[derive(Clone, Copy, Default)]
pub struct Ctx {
    pub page: u32,
    pub pages: u32,
}

/// What a page shows. Positions are page coordinates (points from the top left).
#[derive(Clone, Debug)]
pub enum Item {
    Line { path: Arc<[usize]>, para: Arc<ParaLayout>, line: usize, x: f32, y: f32 },
    Rect { x: f32, y: f32, w: f32, h: f32, color: u32 },
    /// A straight line (borders).
    Rule { x1: f32, y1: f32, x2: f32, y2: f32, w: f32, color: u32 },
    Image { media: Arc<str>, x: f32, y: f32, w: f32, h: f32, path: Arc<[usize]>, off: usize },
    /// A rectangle or ellipse, with its fill and outline (a text box's text follows as lines).
    Shape { x: f32, y: f32, w: f32, h: f32, ellipse: bool, fill: Option<u32>, line: Option<Border> },
    /// List labels and other glyphs that belong to no text.
    Glyphs { glyphs: Arc<Vec<G>>, x: f32, y: f32 },
}

impl Item {
    fn shift(&mut self, dx: f32, dy: f32) {
        match self {
            Item::Line { x, y, .. } | Item::Rect { x, y, .. } | Item::Image { x, y, .. } | Item::Shape { x, y, .. } | Item::Glyphs { x, y, .. } => {
                *x += dx;
                *y += dy;
            }
            Item::Rule { x1, y1, x2, y2, .. } => {
                *x1 += dx;
                *x2 += dx;
                *y1 += dy;
                *y2 += dy;
            }
        }
    }
}

#[derive(Clone, Debug)]
pub struct Page {
    pub setup: PageSetup,
    pub items: Vec<Item>,
    pub number: u32,
    pub section: usize,
}

#[derive(Default)]
pub struct DocLayout {
    pub pages: Vec<Page>,
    /// Paragraph path → (page, item) of each of its lines.
    pub index: HashMap<Arc<[usize]>, Vec<(usize, usize)>>,
}

/// An unbreakable piece of a flow: a line, or a table row.
#[derive(Clone, Debug, Default)]
struct FBox {
    before: f32,
    h: f32,
    items: Vec<Item>,
    keep_next: bool,
    break_before: bool,
    page_after: bool,
    notes: Vec<usize>,
    /// Table header rows to repeat when this row starts a page.
    header: Option<Arc<(f32, Vec<Item>)>>,
}

/// Resolved run style, kept per run while shaping.
#[derive(Clone, Debug)]
struct RunStyle {
    family: String,
    size: f32,
    bold: bool,
    italic: bool,
    underline: bool,
    strike: bool,
    color: u32,
    highlight: Option<u32>,
    dy: f32,
    obj: Option<Inline>,
    lang: Option<hypher::Lang>,
}

pub struct Engine {
    pub fonts: fonts::FontMap,
    cache: HashMap<(u64, u32, u32, String), Arc<ParaLayout>>,
    settings: Option<Settings>,
    hyphens: HashMap<(String, u32, bool, bool), Option<(fontdb::ID, fontdb::Weight, u16, f32)>>,
    /// What cross-references show: "t:name" (text) and "p:name" (page) of bookmarks.
    pub(crate) refs: HashMap<String, String>,
    /// Show tracked changes and comments (false: the document as it would be with all
    /// changes accepted).
    markup: bool,
    /// A colour per author of changes and comments, in order of appearance.
    authors: HashMap<String, usize>,
}

impl Default for Engine {
    fn default() -> Self {
        Engine::new()
    }
}

fn lang_of(tag: Option<&str>) -> Option<hypher::Lang> {
    let t = tag?.as_bytes();
    if t.len() < 2 {
        return None;
    }
    hypher::Lang::from_iso([t[0].to_ascii_lowercase(), t[1].to_ascii_lowercase()])
}

pub const SELECT_BLUE: u32 = 0x3D7EFF;

impl Engine {
    pub fn new() -> Engine {
        Engine { fonts: fonts::FontMap::default(), cache: HashMap::new(), settings: None, hyphens: HashMap::new(), refs: HashMap::new(), markup: true, authors: HashMap::new() }
    }

    fn run_style(&mut self, fs: &FontSystem, doc: &Document, c: &CharProps, obj: Option<&Inline>) -> RunStyle {
        let fam = self.fonts.resolve(fs, c.font.as_deref().unwrap_or("Inter"));
        let mut size = c.size.unwrap_or(11.0).max(1.0);
        let mut dy = 0.0;
        if let Some(v) = c.valign.filter(|v| *v != 0) {
            dy = if v > 0 { -size * 0.33 } else { size * 0.12 };
            size *= 0.65;
        }
        let mut color = c.color.unwrap_or(0x000000);
        let mut underline = c.underline.unwrap_or(false);
        let mut strike = c.strike.unwrap_or(false);
        let mut highlight = c.highlight;
        if c.link.is_some() && c.color.is_none() {
            color = 0x2A5DB0;
            underline = true;
        }
        if let Some(cm) = doc.set.comments.get((c.comment as usize).wrapping_sub(1)).filter(|x| self.markup && !x.resolved && highlight.is_none()) {
            highlight = Some(self.author_color(&cm.author).1);
        }
        if let Some(r) = doc.set.revisions.get((c.rev as usize).wrapping_sub(1)).filter(|_| self.markup) {
            color = self.author_color(&r.author).0;
            match r.kind {
                RevKind::Insert => underline = true,
                RevKind::Delete => strike = true,
            }
        }
        RunStyle {
            family: fam,
            size,
            bold: c.bold.unwrap_or(false),
            italic: c.italic.unwrap_or(false),
            underline,
            strike,
            color,
            highlight,
            dy,
            obj: obj.cloned(),
            lang: lang_of(c.lang.as_deref()),
        }
    }

    pub fn markup(&self) -> bool {
        self.markup
    }

    pub fn set_markup(&mut self, on: bool) {
        if self.markup != on {
            self.markup = on;
            self.cache.clear();
        }
    }

    /// The colour for changes by an author, and a light one for their comments.
    fn author_color(&mut self, author: &str) -> (u32, u32) {
        const INK: [(u32, u32); 6] = [(0x1F6FD0, 0xD6E6FA), (0xB8327A, 0xF6D9E8), (0x2F855A, 0xD5EEDF), (0xC05621, 0xFBE3D3), (0x6B46C1, 0xE4DCF7), (0x00838F, 0xCFEDEF)];
        let n = self.authors.len();
        INK[*self.authors.entry(author.to_string()).or_insert(n) % INK.len()]
    }

    /// Drops cached paragraph layouts when styles or other settings changed.
    pub fn sync(&mut self, doc: &Document) {
        if self.settings.as_ref() != Some(&doc.set) {
            self.cache.clear();
            self.settings = Some(doc.set.clone());
        }
        if self.cache.len() > 20000 {
            self.cache.clear();
        }
    }

    /// Lays out a paragraph `width` wide. `label` is a list number or note mark. `excl` are
    /// areas taken by floating images, relative to the paragraph's top: (y0, y1, x0, x1).
    #[allow(clippy::too_many_arguments)]
    pub fn para(&mut self, fs: &mut FontSystem, doc: &Document, p: &Para, width: f32, label: &str, ctx: Ctx, notes: &HashMap<usize, u32>, excl: &[(f32, f32, f32, f32)]) -> Arc<ParaLayout> {
        let has_fields = p.runs.iter().any(|r| matches!(r.obj, Some(Inline::PageNum | Inline::PageCount | Inline::Note(_))));
        let key = (p.rev, width.to_bits(), if has_fields { ctx.page * 100000 + ctx.pages } else { 0 }, label.to_string());
        if excl.is_empty() && !p.runs.iter().any(|r| matches!(r.obj, Some(Inline::Note(_) | Inline::Ref { .. }))) {
            if let Some(l) = self.cache.get(&key) {
                return l.clone();
            }
        }
        let l = Arc::new(self.para_uncached(fs, doc, p, width, label, ctx, notes, excl));
        if excl.is_empty() {
            self.cache.insert(key, l.clone());
        }
        l
    }

    #[allow(clippy::too_many_arguments)]
    fn para_uncached(&mut self, fs: &mut FontSystem, doc: &Document, p: &Para, width: f32, label: &str, ctx: Ctx, notes: &HashMap<usize, u32>, excl: &[(f32, f32, f32, f32)]) -> ParaLayout {
        let (pp, base) = doc.resolve_para(p);
        let mark = base.clone();
        let mark = match &p.props.mark {
            Some(m) => doc.resolve_char(&mark, m),
            None => mark,
        };
        // Shaping text: fields replaced by their values; (shape start, shape end, para start, para end).
        let mut text = String::new();
        let mut subs: Vec<(usize, usize, usize, usize)> = Vec::new();
        let mut styles: Vec<RunStyle> = Vec::new();
        let mut spans: Vec<(std::ops::Range<usize>, usize)> = Vec::new();
        let mut floats = Vec::new();
        let mut shapes = Vec::new();
        let mut note_ids = Vec::new();
        for (start, r) in p.spans() {
            let c = doc.resolve_char(&base, &r.props);
            let st = self.run_style(fs, doc, &c, r.obj.as_ref());
            let s0 = text.len();
            let seg = &p.text[start..start + r.len];
            match &r.obj {
                Some(Inline::PageNum) => text.push_str(&ctx.page.max(1).to_string()),
                Some(Inline::PageCount) => text.push_str(&ctx.pages.max(1).to_string()),
                Some(Inline::Note(s)) => {
                    note_ids.push(*s);
                    text.push_str(&note_num(doc, *s, notes))
                }
                Some(Inline::Bookmark(_)) => text.push('\u{200B}'),
                Some(Inline::Ref { name, page }) => {
                    let v = self.refs.get(&format!("{}:{name}", if *page { "p" } else { "t" }));
                    text.push_str(v.map(|s| s.as_str()).filter(|s| !s.is_empty()).unwrap_or("?"))
                }
                Some(Inline::Image(img)) if img.float.is_some() => {
                    floats.push((start, img.clone()));
                    text.push('\u{200B}');
                }
                Some(Inline::Shape(sh)) => {
                    shapes.push(sh.clone());
                    text.push('\u{200B}');
                }
                // Final view: deleted text takes no room.
                _ if !self.markup && doc.set.revisions.get((r.props.rev as usize).wrapping_sub(1)).is_some_and(|v| v.kind == RevKind::Delete) => text.push('\u{200B}'),
                _ if c.caps == Some(true) && seg.to_uppercase().len() == seg.len() => text.push_str(&seg.to_uppercase()),
                _ => text.push_str(seg),
            }
            if text.len() - s0 != r.len || matches!(r.obj, Some(Inline::PageNum | Inline::PageCount | Inline::Note(_) | Inline::Ref { .. } | Inline::Bookmark(_))) {
                subs.push((s0, text.len(), start, start + r.len));
            }
            styles.push(st);
            spans.push((s0..text.len(), styles.len() - 1));
        }
        let empty = text.is_empty();
        if empty {
            let st = self.run_style(fs, doc, &mark, None);
            styles.push(st);
            text.push(' ');
            spans.push((0..1, styles.len() - 1));
        }
        let to_para = |off: usize| -> usize {
            if empty {
                return 0;
            }
            let mut delta: isize = 0;
            for &(s0, s1, p0, p1) in &subs {
                if off < s0 {
                    break;
                }
                if off < s1 {
                    return if off == s0 { p0 } else { p1 };
                }
                if off == s1 {
                    return p1;
                }
                delta += (p1 as isize - p0 as isize) - (s1 as isize - s0 as isize);
            }
            (off as isize + delta).max(0) as usize
        };
        fn attrs_of(st: &RunStyle, i: usize) -> Attrs<'_> {
            Attrs::new()
                .family(Family::Name(&st.family))
                .weight(if st.bold { Weight::BOLD } else { Weight::NORMAL })
                .style(if st.italic { FStyle::Italic } else { FStyle::Normal })
                .metrics(Metrics::new(st.size, st.size * 1.2))
                .metadata(i)
        }
        let mut list = AttrsList::new(&attrs_of(&styles[0], 0));
        for (range, i) in &spans {
            if !range.is_empty() {
                list.add_span(range.clone(), &attrs_of(&styles[*i], *i));
            }
        }
        let shaped = ShapeLine::new(fs, &text, &list, Shaping::Advanced, 4);
        let mut mboxes: HashMap<usize, Arc<math::B>> = HashMap::new();
        fn math_box(fs: &mut FontSystem, cache: &mut HashMap<usize, Arc<math::B>>, i: usize, st: &RunStyle, m: &MathRef) -> Arc<math::B> {
            cache.entry(i).or_insert_with(|| Arc::new(math::layout(fs, &m.tree, &st.family, st.size, st.color))).clone()
        }

        // Words, in logical order.
        struct W {
            blank: bool,
            glyphs: Vec<(ShapeGlyph, f32)>,
            brk: Brk,
            tab: bool,
        }
        let mut words: Vec<W> = Vec::new();
        for span in &shaped.spans {
            for w in &span.words {
                let mut glyphs = Vec::with_capacity(w.glyphs.len());
                let mut brk = Brk::None;
                let mut tab = false;
                for g in &w.glyphs {
                    let st = &styles[g.metadata];
                    let mut adv = g.width(st.size);
                    if let Some(Inline::Image(img)) = &st.obj {
                        adv = if img.float.is_some() { 0.0 } else { img.w };
                    }
                    if let Some(Inline::Math(m)) = &st.obj {
                        adv = math_box(fs, &mut mboxes, g.metadata, st, m).w;
                    }
                    let s = &text[g.start..g.end];
                    if s.contains(PAGE_BREAK) {
                        brk = Brk::Page;
                        adv = 0.0;
                    } else if s.contains(LINE_BREAK) {
                        brk = brk.max_with(Brk::Line);
                        adv = 0.0;
                    } else if s.contains('\t') {
                        tab = true;
                        adv = 0.0;
                    } else if s == "\u{200B}" {
                        adv = 0.0;
                    }
                    glyphs.push((g.clone(), adv));
                }
                if w.blank && (tab || brk != Brk::None) {
                    // Split blanks so each tab/break is its own word.
                    for (g, a) in glyphs {
                        let s = &text[g.start..g.end];
                        let b = if s.contains(PAGE_BREAK) { Brk::Page } else if s.contains(LINE_BREAK) { Brk::Line } else { Brk::None };
                        words.push(W { blank: true, tab: s.contains('\t'), brk: b, glyphs: vec![(g, a)] });
                    }
                } else {
                    words.push(W { blank: w.blank, glyphs, brk, tab });
                }
            }
        }

        let ind_l = pp.indent_left.unwrap_or(0.0);
        let ind_r = pp.indent_right.unwrap_or(0.0);
        let ind_f = pp.indent_first.unwrap_or(0.0);
        let align = pp.align.unwrap_or(Align::Left);
        let tabs = pp.tabs.clone().unwrap_or_default();
        let deftab = if doc.set.default_tab > 1.0 { doc.set.default_tab } else { 35.45 };

        // Label (list number / note mark), shaped with the paragraph mark's style.
        let mut label_glyphs = Vec::new();
        let mut label_w = 0.0;
        if !label.is_empty() {
            let mut lc = mark.clone();
            lc.underline = None;
            lc.strike = None;
            lc.highlight = None;
            lc.comment = 0;
            lc.rev = 0;
            if let Some((id, lvl)) = pp.num {
                if let Some(f) = doc.num_level(id, lvl).and_then(|l| l.font.clone()) {
                    if !matches!(&*f, "Symbol" | "Wingdings") {
                        lc.font = Some(f);
                    }
                }
            }
            let st = self.run_style(fs, doc, &lc, None);
            let a = attrs_of(&st, 0);
            let sl = ShapeLine::new(fs, label, &AttrsList::new(&a), Shaping::Advanced, 4);
            let mut x = 0.0;
            for g in sl.spans.iter().flat_map(|s| s.words.iter()).flat_map(|w| w.glyphs.iter()) {
                let adv = g.width(st.size);
                label_glyphs.push(G { font: g.font_id, weight: g.font_weight, flags: g.cache_key_flags, id: g.glyph_id, size: st.size, x: x + g.x_offset * st.size, dy: st.dy - g.y_offset * st.size, adv, color: st.color, start: 0, end: 0, kind: 1 });
                x += adv;
            }
            label_w = x;
        }

        let line_rule = pp.line.unwrap_or(LineSpacing::Auto(1.0));
        let mut lines: Vec<Line> = Vec::new();
        let mut wi = 0;
        let mut carry: Option<Vec<(ShapeGlyph, f32)>> = None;
        let mut y = 0.0f32;
        let mut first = true;
        let hyphenate = doc.set.hyphenate;
        // Floats anchored in this paragraph also push its own text aside.
        let own = floats.iter().filter_map(|(_, i)| i.float.and_then(|f| exclusion(f.wrap, f.x, f.y, i.w, i.h))).chain(shapes.iter().filter_map(|sh| exclusion(sh.float.wrap, sh.float.x, sh.float.y, sh.w, sh.h)));
        let excl: Vec<(f32, f32, f32, f32)> = excl.iter().copied().chain(own).collect();
        let excl = &excl[..];
        loop {
            // The free span at this y (floats cut it).
            let est_h = styles[0].size * 1.2;
            let mut lim_l = ind_l + if first { ind_f } else { 0.0 };
            let mut lim_r = width - ind_r;
            let mut text_l = lim_l;
            if first && !label.is_empty() {
                // The label hangs at the first-line position; text at the left indent or the
                // next tab stop after the label.
                let lx = lim_l;
                text_l = if lx + label_w + 2.0 <= ind_l { ind_l } else { next_tab(lx + label_w + 1.0, &tabs, deftab).0 };
                lim_l = text_l;
            }
            for &(y0, y1, x0, x1) in excl {
                if y < y1 && y + est_h > y0 {
                    if x0 - lim_l > lim_r - x1 {
                        lim_r = lim_r.min(x0);
                    } else {
                        lim_l = lim_l.max(x1);
                        text_l = text_l.max(x1);
                    }
                }
            }
            if lim_r - lim_l < 20.0 && !excl.is_empty() {
                // No room beside the image: go below it.
                let below = excl.iter().filter(|e| y < e.1 && y + est_h > e.0).map(|e| e.1).fold(y, f32::max);
                if below > y {
                    y = below;
                    continue;
                }
            }

            // Gather words for this line.
            let mut line_words: Vec<(bool, Vec<(ShapeGlyph, f32)>, bool)> = Vec::new(); // (blank, glyphs, tab)
            let mut x = text_l;
            let mut brk = Brk::None;
            let mut hyphen: Option<G> = None;
            let mut any = false;
            let mut tab_x: Vec<(usize, f32, f32, bool)> = Vec::new(); // word index, from x, to x, leader
            if let Some(c) = carry.take() {
                let w: f32 = c.iter().map(|g| g.1).sum();
                x += w;
                line_words.push((false, c, false));
                any = true;
            }
            while wi < words.len() {
                let w = &words[wi];
                if w.brk != Brk::None {
                    line_words.push((true, w.glyphs.clone(), false));
                    brk = w.brk;
                    wi += 1;
                    break;
                }
                if w.tab {
                    // Tab: jump to the next stop; right/center stops pull the following text.
                    let (stop, kind, leader) = next_tab(x, &tabs, deftab);
                    let seg: f32 = words[wi + 1..].iter().take_while(|w| !w.tab && w.brk == Brk::None).map(|w| w.glyphs.iter().map(|g| g.1).sum::<f32>()).sum();
                    let to = match kind {
                        TabKind::Right => (stop - seg).max(x),
                        TabKind::Center => (stop - seg / 2.0).max(x),
                        _ => stop,
                    };
                    if to > lim_r && any {
                        break;
                    }
                    tab_x.push((line_words.len(), x, to, leader));
                    line_words.push((true, w.glyphs.clone(), true));
                    x = to;
                    wi += 1;
                    continue;
                }
                let ww: f32 = w.glyphs.iter().map(|g| g.1).sum();
                if w.blank || x + ww <= lim_r + 0.01 {
                    line_words.push((w.blank, w.glyphs.clone(), false));
                    x += ww;
                    any |= !w.blank;
                    wi += 1;
                    continue;
                }
                // Does not fit: hyphenate, or break before it, or (alone) split it.
                let room = lim_r - x;
                if hyphenate && w.glyphs.len() > 4 {
                    if let Some((head, tail, h)) = self.hyphenate(fs, &text, &styles, &w.glyphs, room) {
                        line_words.push((false, head, false));
                        hyphen = Some(h);
                        carry = Some(tail);
                        wi += 1;
                        any = true;
                        break;
                    }
                }
                if !any {
                    // A word wider than the line: break it between glyphs.
                    let mut head = Vec::new();
                    let mut acc = 0.0;
                    for g in &w.glyphs {
                        if acc + g.1 > room && !head.is_empty() {
                            break;
                        }
                        acc += g.1;
                        head.push(g.clone());
                    }
                    let tail: Vec<_> = w.glyphs[head.len()..].to_vec();
                    line_words.push((false, head, false));
                    if !tail.is_empty() {
                        carry = Some(tail);
                    }
                    wi += 1;
                }
                break;
            }
            let last_line = wi >= words.len() && carry.is_none();

            // Width without trailing blanks.
            let mut content_w = text_l;
            {
                let mut xx = text_l;
                let mut ti = 0;
                for (i, (blank, gs, tab)) in line_words.iter().enumerate() {
                    if *tab {
                        xx = tab_x[ti].2;
                        ti += 1;
                        continue;
                    }
                    xx += gs.iter().map(|g| g.1).sum::<f32>();
                    if !*blank {
                        content_w = xx;
                    }
                    let _ = i;
                }
                if let Some(h) = &hyphen {
                    content_w += h.adv;
                }
            }
            let used = content_w - lim_l;
            let avail = lim_r - lim_l;
            let has_tabs = !tab_x.is_empty();
            let (shift, extra_per_gap) = match align {
                Align::Center if !has_tabs => ((avail - used) / 2.0, 0.0),
                Align::Right if !has_tabs => (avail - used, 0.0),
                Align::Justify if !last_line && brk == Brk::None && !has_tabs => {
                    let gaps = interior_gaps(&line_words);
                    (0.0, if gaps > 0 { ((avail - used) / gaps as f32).max(0.0) } else { 0.0 })
                }
                _ => (0.0, 0.0),
            };

            // Place glyphs.
            let mut glyphs = Vec::new();
            let mut objs = Vec::new();
            let mut stops = Vec::new();
            let mut decos = Vec::new();
            let mut asc: f32 = 0.0;
            let mut desc: f32 = 0.0;
            let mut xx = text_l + shift.max(0.0);
            let last_nonblank = line_words.iter().rposition(|w| !w.0).unwrap_or(0);
            let mut ti = 0;
            let mut seg_runs: Vec<(usize, f32, f32)> = Vec::new(); // style, x0, x1
            for (i, (blank, gs, tab)) in line_words.iter().enumerate() {
                if *tab {
                    let (_, from, to, leader) = tab_x[ti];
                    ti += 1;
                    let from = from + shift.max(0.0);
                    let to = to + shift.max(0.0);
                    if let Some((g, _)) = gs.first() {
                        stops.push((to_para(g.start), from));
                    }
                    if leader && to - from > 6.0 {
                        let st = &styles[gs.first().map(|g| g.0.metadata).unwrap_or(0)];
                        let mut dx = from + 3.0;
                        while dx + 1.0 < to - 3.0 {
                            decos.push(Deco { x: dx, y: -st.size * 0.08, w: st.size * 0.09, h: st.size * 0.09, color: st.color, under: false });
                            dx += st.size * 0.33;
                        }
                    }
                    xx = to;
                    continue;
                }
                for (g, adv) in gs {
                    let st = &styles[g.metadata];
                    let start = to_para(g.start);
                    stops.push((start, xx));
                    if let Some(Inline::Image(img)) = &st.obj {
                        if img.float.is_none() {
                            objs.push(Obj { x: xx, w: img.w, h: img.h, off: start, media: img.media.clone() });
                            asc = asc.max(img.h);
                        }
                    } else if let Some(Inline::Math(m)) = &st.obj {
                        let mb = math_box(fs, &mut mboxes, g.metadata, st, m);
                        for mg in &mb.glyphs {
                            glyphs.push(G { x: xx + mg.x, dy: st.dy + mg.dy, start: start as u32, end: to_para(g.end) as u32, ..mg.clone() });
                        }
                        for d in &mb.decos {
                            decos.push(Deco { x: xx + d.x, y: st.dy + d.y, ..d.clone() });
                        }
                        asc = asc.max(mb.asc - st.dy.min(0.0));
                        desc = desc.max(mb.desc + st.dy.max(0.0));
                    } else if !*blank && *adv > 0.0 {
                        glyphs.push(G { font: g.font_id, weight: g.font_weight, flags: g.cache_key_flags, id: g.glyph_id, size: st.size, x: xx + g.x_offset * st.size, dy: st.dy - g.y_offset * st.size, adv: *adv, color: st.color, start: start as u32, end: to_para(g.end) as u32, kind: 0 });
                    }
                    if st.obj.as_ref().is_none_or(|o| !matches!(o, Inline::Image(_))) {
                        asc = asc.max(g.ascent * st.size - st.dy.min(0.0));
                        desc = desc.max(g.descent.abs() * st.size + st.dy.max(0.0));
                    }
                    if i <= last_nonblank || !*blank {
                        match seg_runs.last_mut() {
                            Some(s) if s.0 == g.metadata && (s.2 - xx).abs() < 0.5 => s.2 = xx + adv,
                            _ => seg_runs.push((g.metadata, xx, xx + adv)),
                        }
                    }
                    xx += adv;
                }
                if *blank && i < last_nonblank {
                    xx += extra_per_gap;
                }
            }
            if let Some(mut h) = hyphen.take() {
                h.x = xx;
                xx += h.adv;
                glyphs.push(h);
            }
            if asc == 0.0 && desc == 0.0 {
                let st = &styles[spans.first().map(|s| s.1).unwrap_or(0)];
                asc = st.size * 0.95;
                desc = st.size * 0.25;
            }
            let natural = asc + desc;
            let (h, base) = match line_rule {
                LineSpacing::Auto(m) => {
                    let lh = natural * m.max(0.5);
                    (lh, asc + (lh - natural).max(0.0) * 0.0)
                }
                LineSpacing::Exact(v) => (v, asc + (v - natural) / 2.0),
                LineSpacing::AtLeast(v) => {
                    let lh = natural.max(v);
                    (lh, asc + (lh - natural))
                }
            };
            for (si, x0, x1) in seg_runs {
                let st = &styles[si];
                if let Some(hl) = st.highlight {
                    decos.push(Deco { x: x0, y: -asc, w: x1 - x0, h: natural, color: hl, under: true });
                }
                let t = (st.size * 0.06).max(0.5);
                if st.underline {
                    decos.push(Deco { x: x0, y: st.dy + st.size * 0.12, w: x1 - x0, h: t, color: st.color, under: false });
                }
                if st.strike {
                    decos.push(Deco { x: x0, y: st.dy - st.size * 0.28, w: x1 - x0, h: t, color: st.color, under: false });
                }
            }
            // Line range and the stop at its end.
            let start = stops.first().map(|s| s.0).unwrap_or(if let Some(l) = lines.last() { l.end } else { 0 });
            let end = if last_line { p.text.len() } else { line_words.last().and_then(|w| w.1.last()).map(|g| to_para(g.0.end)).unwrap_or(start) };
            let end_x = if brk != Brk::None { stops.last().map(|s| s.1).unwrap_or(xx) } else { xx };
            if brk == Brk::None || stops.is_empty() {
                stops.push((end, end_x));
            } else {
                // A forced break: the caret can sit before the break, not after it.
                let bo = end;
                if stops.last().map(|s| s.0) != Some(bo.saturating_sub(if brk == Brk::Page { 1 } else { 3 })) {
                    // keep stops as they are
                }
            }
            if empty {
                stops = vec![(0, text_l + shift.max(0.0))];
            }
            stops.sort_by_key(|s| s.0);
            stops.dedup_by_key(|s| s.0);
            if first && !label_glyphs.is_empty() {
                let lx = ind_l + ind_f;
                let mut lg = label_glyphs.clone();
                for g in &mut lg {
                    g.x += lx;
                }
                glyphs.splice(0..0, lg);
            }
            // Exact sizes: a long document keeps a million glyphs.
            let (mut glyphs, mut decos, mut objs, mut stops) = (glyphs, decos, objs, stops);
            glyphs.shrink_to_fit();
            decos.shrink_to_fit();
            objs.shrink_to_fit();
            let stops: Vec<(u32, f32)> = stops.into_iter().map(|(o, x)| (o as u32, x)).collect();
            lines.push(Line { start, end, y, h, base, glyphs, decos, objs, stops, brk, left: lim_l.min(text_l), right: lim_r });
            y += h;
            first = false;
            if last_line {
                break;
            }
        }
        let floats = floats.into_iter().map(|(_, img)| {
            let f = img.float.unwrap();
            (f.x, f.y, img)
        }).collect();
        ParaLayout {
            lines,
            before: pp.space_before.unwrap_or(0.0),
            after: pp.space_after.unwrap_or(0.0),
            keep_next: pp.keep_next.unwrap_or(false),
            keep_lines: pp.keep_lines.unwrap_or(false),
            break_before: pp.page_break_before.unwrap_or(false),
            shading: pp.shading,
            border: pp.border,
            floats,
            shapes: shapes.into_iter().map(|sh| (sh.float.x, sh.float.y, sh)).collect(),
            notes: note_ids,
            empty,
            text: p.text.as_str().into(),
            label: label.to_string(),
        }
    }

    /// Splits a word at the last hyphenation point that fits in `room` (with the hyphen).
    #[allow(clippy::type_complexity)]
    fn hyphenate(&mut self, fs: &mut FontSystem, text: &str, styles: &[RunStyle], glyphs: &[(ShapeGlyph, f32)], room: f32) -> Option<(Vec<(ShapeGlyph, f32)>, Vec<(ShapeGlyph, f32)>, G)> {
        let a = glyphs.first()?.0.start;
        let b = glyphs.last()?.0.end;
        let word = text.get(a..b)?;
        let st = &styles[glyphs[0].0.metadata];
        let lang = st.lang?;
        // Only letters (keep trailing punctuation on the second part).
        let core_end = word.char_indices().rev().find(|(_, c)| c.is_alphabetic()).map(|(i, c)| i + c.len_utf8())?;
        let core = &word[..core_end];
        if core.chars().count() < 5 || !core.chars().all(|c| c.is_alphabetic() || c == '-') {
            return None;
        }
        let (hid, hw, hgid, hadv) = self.hyphen_glyph(fs, st)?;
        let mut best = None;
        let mut off = 0;
        for syl in hypher::hyphenate(core, lang) {
            off += syl.len();
            if off >= core.len() {
                break;
            }
            let split = a + off;
            let head: f32 = glyphs.iter().filter(|g| g.0.end <= split).map(|g| g.1).sum();
            if glyphs.iter().any(|g| g.0.start < split && g.0.end > split) {
                continue;
            }
            if head + hadv <= room {
                best = Some(split);
            } else {
                break;
            }
        }
        let split = best?;
        let head: Vec<_> = glyphs.iter().filter(|g| g.0.end <= split).cloned().collect();
        let tail: Vec<_> = glyphs.iter().filter(|g| g.0.start >= split).cloned().collect();
        let h = G { font: hid, weight: hw, flags: CacheKeyFlags::empty(), id: hgid, size: st.size, x: 0.0, dy: st.dy, adv: hadv, color: st.color, start: 0, end: 0, kind: 2 };
        Some((head, tail, h))
    }

    fn hyphen_glyph(&mut self, fs: &mut FontSystem, st: &RunStyle) -> Option<(fontdb::ID, fontdb::Weight, u16, f32)> {
        let key = (st.family.clone(), st.size.to_bits(), st.bold, st.italic);
        if let Some(v) = self.hyphens.get(&key) {
            return *v;
        }
        let a = Attrs::new()
            .family(Family::Name(&st.family))
            .weight(if st.bold { Weight::BOLD } else { Weight::NORMAL })
            .style(if st.italic { FStyle::Italic } else { FStyle::Normal })
            .metrics(Metrics::new(st.size, st.size));
        let sl = ShapeLine::new(fs, "-", &AttrsList::new(&a), Shaping::Advanced, 4);
        let v = sl.spans.iter().flat_map(|s| s.words.iter()).flat_map(|w| w.glyphs.iter()).next().map(|g| (g.font_id, g.font_weight, g.glyph_id, g.width(st.size)));
        self.hyphens.insert(key, v);
        v
    }

    /// Numbers for list paragraphs and notes, in document order.
    pub fn labels(&self, doc: &Document) -> (HashMap<Vec<usize>, String>, HashMap<usize, u32>) {
        let mut labels = HashMap::new();
        let mut counters: HashMap<u32, [u32; 9]> = HashMap::new();
        let mut notes = HashMap::new();
        // Footnotes and endnotes are numbered separately.
        let (mut n, mut m) = (0, 0);
        for (path, p) in doc.paras(0) {
            for r in &p.runs {
                if let Some(Inline::Note(s)) = r.obj {
                    let c = if doc.stories.get(s).is_some_and(|x| x.kind == StoryKind::Endnote) { &mut m } else { &mut n };
                    *c += 1;
                    notes.insert(s, *c);
                }
            }
            let (pp, _) = doc.resolve_para(p);
            let Some((id, lvl)) = pp.num else { continue };
            let Some(def) = doc.set.numbering.iter().find(|d| d.id == id) else { continue };
            let c = counters.entry(def.abstract_id).or_insert([0; 9]);
            let lvl = (lvl as usize).min(8);
            if c[lvl] == 0 {
                c[lvl] = def.levels.get(lvl).map(|l| l.start).unwrap_or(1);
            } else {
                c[lvl] += 1;
            }
            for d in c.iter_mut().skip(lvl + 1) {
                *d = 0;
            }
            let Some(l) = def.levels.get(lvl) else { continue };
            let mut s = l.text.clone();
            if l.format == NumFormat::Bullet {
                s = bullet_char(&s, l.font.as_deref());
            } else {
                for k in 0..=lvl {
                    let v = if c[k] == 0 { def.levels.get(k).map(|l| l.start).unwrap_or(1) } else { c[k] };
                    let f = def.levels.get(k).map(|l| l.format).unwrap_or(NumFormat::Decimal);
                    s = s.replace(&format!("%{}", k + 1), &fmt_num(v, f));
                }
            }
            if l.format != NumFormat::None {
                labels.insert(path, s);
            }
        }
        (labels, notes)
    }

    /// Lays out blocks in a column `width` wide into boxes.
    #[allow(clippy::too_many_arguments)]
    fn flow(&mut self, fs: &mut FontSystem, doc: &Document, blocks: &[Block], prefix: &[usize], width: f32, ctx: Ctx, labels: &HashMap<Vec<usize>, String>, notes: &HashMap<usize, u32>) -> Vec<FBox> {
        let mut out: Vec<FBox> = Vec::new();
        let mut excl: Vec<(f32, f32, f32, f32)> = Vec::new(); // in flow y
        let mut fy = 0.0f32;
        for (bi, b) in blocks.iter().enumerate() {
            let mut path = prefix.to_vec();
            path.push(bi);
            match b {
                Block::Para(p) => {
                    let label = labels.get(&path).map(|s| s.as_str()).unwrap_or("");
                    let note_label;
                    let label = if label.is_empty() && prefix.len() == 1 && bi == 0 && doc.stories.get(prefix[0]).is_some_and(|s| matches!(s.kind, StoryKind::Footnote | StoryKind::Endnote)) {
                        note_label = format!("{} ", note_num(doc, prefix[0], notes));
                        note_label.as_str()
                    } else {
                        label
                    };
                    let before = if out.is_empty() && prefix.len() > 1 { 0.0 } else { doc.resolve_para(p).0.space_before.unwrap_or(0.0) };
                    let local: Vec<_> = excl.iter().filter(|e| e.1 > fy + before).map(|e| (e.0 - fy - before, e.1 - fy - before, e.2, e.3)).collect();
                    let pl = self.para(fs, doc, p, width, label, ctx, notes, &local);
                    let path: Arc<[usize]> = path.into();
                    let n = pl.lines.len();
                    // Floats anchored here exclude text for the following lines/paragraphs.
                    for (fx, fyy, img) in &pl.floats {
                        let f = img.float.unwrap();
                        let y0 = fy + before + fyy;
                        excl.extend(exclusion(f.wrap, *fx, y0, img.w, img.h));
                    }
                    for (fx, fyy, sh) in &pl.shapes {
                        let y0 = fy + before + fyy;
                        excl.extend(exclusion(sh.float.wrap, *fx, y0, sh.w, sh.h));
                    }
                    for (li, line) in pl.lines.iter().enumerate() {
                        let mut items = Vec::new();
                        if let Some(c) = pl.shading {
                            items.push(Item::Rect { x: 0.0, y: 0.0, w: width, h: line.h + if li + 1 == n { pl.after.min(4.0) } else { 0.0 }, color: c });
                        }
                        if li == 0 {
                            for (fx, fyy, img) in &pl.floats {
                                items.push(Item::Image { media: img.media.clone(), x: *fx, y: *fyy, w: img.w, h: img.h, path: path.clone(), off: 0 });
                            }
                        }
                        if li == 0 {
                            for (fx, fyy, sh) in &pl.shapes {
                                items.push(Item::Shape { x: *fx, y: *fyy, w: sh.w, h: sh.h, ellipse: sh.ellipse(), fill: sh.fill, line: sh.line });
                                // A text box: its story, laid out inside the shape.
                                let story = sh.story.filter(|&s| s != path[0] && doc.stories.get(s).is_some_and(|x| x.kind == StoryKind::TextBox));
                                if let Some(s) = story {
                                    let inner = self.flow(fs, doc, &doc.stories[s].blocks, &[s], (sh.w - 2.0 * sh.inset[0]).max(10.0), ctx, labels, notes);
                                    let mut cy = fyy + sh.inset[1];
                                    for b in inner {
                                        cy += b.before;
                                        for mut it in b.items {
                                            it.shift(fx + sh.inset[0], cy);
                                            items.push(it);
                                        }
                                        cy += b.h;
                                    }
                                }
                            }
                        }
                        items.push(Item::Line { path: path.clone(), para: pl.clone(), line: li, x: 0.0, y: 0.0 });
                        if let Some(bd) = pl.border.filter(|b| b.width > 0.0) {
                            if li + 1 == n {
                                items.push(Item::Rule { x1: 0.0, y1: line.h + 2.0, x2: width, y2: line.h + 2.0, w: bd.width, color: bd.color });
                            }
                        }
                        let notes_here: Vec<usize> = if li == 0 || true {
                            p.spans().filter(|(s, r)| matches!(r.obj, Some(Inline::Note(_))) && *s >= line.start && *s < line.end.max(line.start + 1)).filter_map(|(_, r)| if let Some(Inline::Note(s)) = r.obj { Some(s) } else { None }).collect()
                        } else {
                            vec![]
                        };
                        let widow = n >= 2 && (li == 0 || li + 2 == n) && n <= 60;
                        out.push(FBox {
                            before: if li == 0 { before } else { 0.0 },
                            h: line.h + if li + 1 == n { pl.after } else { 0.0 },
                            items,
                            keep_next: (pl.keep_lines && li + 1 < n) || (li + 1 == n && pl.keep_next) || widow,
                            break_before: li == 0 && pl.break_before,
                            page_after: line.brk == Brk::Page,
                            notes: notes_here,
                            header: None,
                        });
                        fy += line.h + if li == 0 { before } else { 0.0 } + if li + 1 == n { pl.after } else { 0.0 };
                    }
                }
                Block::Table(t) => {
                    let rows = self.table(fs, doc, t, &path, width, ctx, labels, notes);
                    for r in rows {
                        fy += r.h;
                        out.push(r);
                    }
                }
            }
        }
        out
    }

    #[allow(clippy::too_many_arguments)]
    fn table(&mut self, fs: &mut FontSystem, doc: &Document, t: &Table, path: &[usize], width: f32, ctx: Ctx, labels: &HashMap<Vec<usize>, String>, notes: &HashMap<usize, u32>) -> Vec<FBox> {
        let total: f32 = t.grid.iter().sum();
        let scale = if total > width * 1.02 && total > 0.0 { width / total } else { 1.0 };
        let grid: Vec<f32> = t.grid.iter().map(|g| g * scale).collect();
        let tw: f32 = grid.iter().sum();
        let x0 = match t.align {
            Align::Center => ((width - tw) / 2.0).max(0.0),
            Align::Right => (width - tw).max(0.0),
            _ => t.indent,
        };
        let mut colx = vec![x0];
        for g in &grid {
            colx.push(colx.last().unwrap() + g);
        }
        let pad = t.pad;
        let vpad = 2.0;
        // Lay out every cell's content.
        struct C {
            col: usize,
            span: usize,
            items: Vec<Item>,
            h: f32,
            vm: VMerge,
            rows: usize,
        }
        let mut cells: Vec<Vec<C>> = Vec::new();
        for (ri, row) in t.rows.iter().enumerate() {
            let mut rc = Vec::new();
            let mut col = 0;
            for (ci, cell) in row.cells.iter().enumerate() {
                let span = (cell.span as usize).max(1);
                let c1 = (col + span).min(grid.len());
                let cw = (colx[c1.max(col + 1).min(colx.len() - 1)] - colx[col.min(colx.len() - 1)] - 2.0 * pad).max(4.0);
                let mut items = Vec::new();
                let mut h = 0.0;
                if cell.vmerge != VMerge::Continue {
                    let mut cp = path.to_vec();
                    cp.extend([ri, ci]);
                    let boxes = self.flow(fs, doc, &cell.blocks, &cp, cw, ctx, labels, notes);
                    for b in boxes {
                        h += b.before;
                        for mut it in b.items {
                            it.shift(0.0, h);
                            items.push(it);
                        }
                        h += b.h;
                    }
                }
                rc.push(C { col, span, items, h, vm: cell.vmerge, rows: 1 });
                col += span;
            }
            cells.push(rc);
        }
        // Vertical merges: how many rows each restart spans.
        for ri in 0..cells.len() {
            for ci in 0..cells[ri].len() {
                if cells[ri][ci].vm == VMerge::Restart {
                    let col = cells[ri][ci].col;
                    let mut n = 1;
                    while ri + n < cells.len() && cells[ri + n].iter().any(|c| c.col == col && c.vm == VMerge::Continue) {
                        n += 1;
                    }
                    cells[ri][ci].rows = n;
                }
            }
        }
        let mut heights: Vec<f32> = t.rows.iter().zip(&cells).map(|(row, rc)| {
            let content = rc.iter().filter(|c| c.vm == VMerge::None || (c.vm == VMerge::Restart && c.rows == 1)).map(|c| c.h + 2.0 * vpad).fold(0.0, f32::max);
            content.max(row.height.unwrap_or(0.0)).max(8.0)
        }).collect();
        for ri in 0..cells.len() {
            for c in &cells[ri] {
                if c.vm == VMerge::Restart && c.rows > 1 {
                    let have: f32 = heights[ri..ri + c.rows].iter().sum();
                    let need = c.h + 2.0 * vpad;
                    if need > have {
                        heights[ri + c.rows - 1] += need - have;
                    }
                }
            }
        }
        let mut boxes = Vec::new();
        let mut header: Option<Arc<(f32, Vec<Item>)>> = None;
        let mut header_items: Vec<Item> = Vec::new();
        let mut header_h = 0.0;
        for (ri, rc) in cells.into_iter().enumerate() {
            let rh = heights[ri];
            let mut items = Vec::new();
            for (ci, c) in rc.into_iter().enumerate() {
                if c.vm == VMerge::Continue {
                    continue;
                }
                let h: f32 = heights[ri..(ri + c.rows).min(heights.len())].iter().sum();
                let cx = colx[c.col.min(colx.len() - 1)];
                let cx1 = colx[(c.col + c.span).min(colx.len() - 1)];
                let cell = &t.rows[ri].cells[ci];
                if let Some(s) = cell.shading {
                    items.push(Item::Rect { x: cx, y: 0.0, w: cx1 - cx, h, color: s });
                }
                let dy = match cell.valign {
                    1 => (h - c.h - 2.0 * vpad) / 2.0,
                    2 => h - c.h - 2.0 * vpad,
                    _ => 0.0,
                }
                .max(0.0);
                for mut it in c.items {
                    it.shift(cx + pad, vpad + dy);
                    items.push(it);
                }
                let side = |i: usize| cell.borders[i].unwrap_or(t.border);
                let (top, right, bottom, left) = (side(0), side(1), side(2), side(3));
                if top.width > 0.0 {
                    items.push(Item::Rule { x1: cx, y1: 0.0, x2: cx1, y2: 0.0, w: top.width, color: top.color });
                }
                if bottom.width > 0.0 {
                    items.push(Item::Rule { x1: cx, y1: h, x2: cx1, y2: h, w: bottom.width, color: bottom.color });
                }
                if left.width > 0.0 {
                    items.push(Item::Rule { x1: cx, y1: 0.0, x2: cx, y2: h, w: left.width, color: left.color });
                }
                if right.width > 0.0 {
                    items.push(Item::Rule { x1: cx1, y1: 0.0, x2: cx1, y2: h, w: right.width, color: right.color });
                }
            }
            let is_header = t.rows[ri].header && boxes.len() == ri;
            let in_merge = ri + 1 < t.rows.len() && t.rows[ri + 1].cells.iter().any(|c| c.vmerge == VMerge::Continue);
            if is_header {
                for it in &items {
                    let mut it = it.clone();
                    it.shift(0.0, header_h);
                    header_items.push(it);
                }
                header_h += rh;
            } else if header.is_none() && header_h > 0.0 {
                header = Some(Arc::new((header_h, std::mem::take(&mut header_items))));
            }
            boxes.push(FBox { before: 0.0, h: rh, items, keep_next: is_header || in_merge, header: if is_header { None } else { header.clone() }, ..Default::default() });
        }
        if let Some(Block::Para(_)) = None::<&Block> {}
        // A little space after a table, as Word's following paragraph usually has.
        boxes
    }

    /// Lays out the whole document into pages.
    /// Lays out the document; with cross-references, again until their page numbers settle.
    pub fn document(&mut self, fs: &mut FontSystem, doc: &Document) -> DocLayout {
        let mut marks = Vec::new();
        let mut has_refs = false;
        for (path, p) in doc.paras(0) {
            for r in &p.runs {
                match &r.obj {
                    Some(Inline::Bookmark(n)) => marks.push((n.clone(), path.clone(), p)),
                    Some(Inline::Ref { .. }) => has_refs = true,
                    _ => {}
                }
            }
        }
        if !has_refs {
            return self.document_once(fs, doc);
        }
        for (n, _, p) in &marks {
            let t: String = p.text.chars().filter(|c| !matches!(*c, OBJ | '\u{200B}' | PAGE_BREAK | LINE_BREAK)).collect();
            let t: String = t.trim().chars().take(80).collect();
            self.refs.insert(format!("t:{n}"), t);
        }
        let mut l = self.document_once(fs, doc);
        // ponytail: two more passes at most (a page number changing a line break is rare).
        for _ in 0..2 {
            let mut changed = false;
            for (n, path, _) in &marks {
                let v = l.page_of(path).map(|x| x.to_string()).unwrap_or_default();
                changed |= self.refs.insert(format!("p:{n}"), v.clone()) != Some(v);
            }
            if !changed {
                break;
            }
            l = self.document_once(fs, doc);
        }
        l
    }

    fn document_once(&mut self, fs: &mut FontSystem, doc: &Document) -> DocLayout {
        self.sync(doc);
        let (labels, notes) = self.labels(doc);
        let mut pages: Vec<Page> = Vec::new();
        let body = &doc.stories[0].blocks;
        let mut start = 0;
        let mut number = 0u32;
        for (si, sec) in doc.set.sections.iter().enumerate() {
            let end = if si + 1 == doc.set.sections.len() { body.len() } else { (sec.end + 1).min(body.len()) };
            if start >= end && si + 1 < doc.set.sections.len() {
                continue;
            }
            let s = sec.page;
            let width = s.content_width();
            let boxes = self.flow(fs, doc, &body[start.min(end)..end], &[0], width, Ctx::default(), &labels, &notes);
            // Box paths are relative to the slice: fix the block index.
            let boxes: Vec<FBox> = boxes.into_iter().map(|mut b| {
                for it in &mut b.items {
                    fix_path(it, start);
                }
                b
            }).collect();
            if let Some(ps) = sec.page_start {
                number = ps - 1;
            }
            let continuous = sec.continuous && !pages.is_empty();
            self.paginate(fs, doc, boxes, s, si, &mut pages, &mut number, continuous, &notes);
            start = end;
        }
        // Endnotes after the body, in the last section.
        let mut ends: Vec<(u32, usize)> = notes.iter().filter(|(s, _)| doc.stories.get(**s).is_some_and(|x| x.kind == StoryKind::Endnote)).map(|(s, n)| (*n, *s)).collect();
        if !ends.is_empty() {
            ends.sort();
            let last = doc.set.sections.len() - 1;
            let s = doc.set.sections[last].page;
            let mut boxes = Vec::new();
            for (_, st) in ends {
                boxes.extend(self.flow(fs, doc, &doc.stories[st].blocks, &[st], s.content_width(), Ctx::default(), &labels, &notes));
            }
            let continuous = !pages.is_empty();
            self.paginate(fs, doc, boxes, s, last, &mut pages, &mut number, continuous, &notes);
        }
        if pages.is_empty() {
            pages.push(Page { setup: doc.set.sections[0].page, items: Vec::new(), number: 1, section: 0 });
        }
        // Headers and footers, now that the page count is known.
        let count = pages.len() as u32;
        let mut first_of_section = HashMap::new();
        for (i, pg) in pages.iter().enumerate() {
            first_of_section.entry(pg.section).or_insert(i);
        }
        for i in 0..pages.len() {
            let sec = &doc.set.sections[pages[i].section];
            let first = first_of_section[&pages[i].section] == i;
            let pick = |v: &[Option<usize>; 3]| -> Option<usize> {
                if first && sec.title_page {
                    return v[1];
                }
                if doc.set.even_odd && pages[i].number % 2 == 0 {
                    return v[2].or(v[0]);
                }
                v[0]
            };
            let s = pages[i].setup;
            let ctx = Ctx { page: pages[i].number, pages: count };
            let width = s.content_width();
            for (story, top) in [(pick(&sec.header), true), (pick(&sec.footer), false)] {
                let Some(story) = story.filter(|&x| x < doc.stories.len()) else { continue };
                let boxes = self.flow(fs, doc, &doc.stories[story].blocks, &[story], width, ctx, &labels, &notes);
                let total: f32 = boxes.iter().map(|b| b.before + b.h).sum();
                let mut y = if top { s.header } else { s.height - s.footer - total };
                for b in boxes {
                    y += b.before;
                    for mut it in b.items {
                        it.shift(s.margin[3], y);
                        pages[i].items.push(it);
                    }
                    y += b.h;
                }
            }
        }
        let mut index: HashMap<Arc<[usize]>, Vec<(usize, usize)>> = HashMap::new();
        for (pi, pg) in pages.iter().enumerate() {
            for (ii, it) in pg.items.iter().enumerate() {
                if let Item::Line { path, .. } = it {
                    index.entry(path.clone()).or_default().push((pi, ii));
                }
            }
        }
        DocLayout { pages, index }
    }

    #[allow(clippy::too_many_arguments)]
    fn paginate(&mut self, fs: &mut FontSystem, doc: &Document, boxes: Vec<FBox>, s: PageSetup, section: usize, pages: &mut Vec<Page>, number: &mut u32, continuous: bool, notes: &HashMap<usize, u32>) {
        let top = s.margin[0];
        let bottom = s.height - s.margin[2];
        let width = s.content_width();
        let left = s.margin[3];
        let new_page = |pages: &mut Vec<Page>, number: &mut u32| {
            *number += 1;
            pages.push(Page { setup: s, items: Vec::new(), number: *number, section });
        };
        let mut y;
        if continuous {
            y = pages.last().map(|p| p.items.iter().filter_map(|i| if let Item::Line { y, para, line, .. } = i { Some(y + para.lines[*line].h) } else { None }).fold(top, f32::max)).unwrap_or(top);
        } else {
            new_page(pages, number);
            y = top;
        }
        let mut page_notes: Vec<(usize, Vec<FBox>, f32)> = Vec::new();
        let notes_h = |pn: &Vec<(usize, Vec<FBox>, f32)>| if pn.is_empty() { 0.0 } else { pn.iter().map(|n| n.2).sum::<f32>() + 12.0 };
        let mut at_top = !continuous;
        let mut i = 0;
        let flush_notes = |pages: &mut Vec<Page>, pn: &mut Vec<(usize, Vec<FBox>, f32)>| {
            if pn.is_empty() {
                return;
            }
            let total: f32 = pn.iter().map(|n| n.2).sum();
            let mut ny = bottom - total;
            let pg = pages.last_mut().unwrap();
            pg.items.push(Item::Rule { x1: left, y1: ny - 6.0, x2: left + width / 3.0, y2: ny - 6.0, w: 0.5, color: 0x000000 });
            for (_, bx, _) in pn.drain(..) {
                for b in bx {
                    ny += b.before;
                    for mut it in b.items {
                        it.shift(left, ny);
                        pg.items.push(it);
                    }
                    ny += b.h;
                }
            }
        };
        while i < boxes.len() {
            let b = &boxes[i];
            // Notes this box brings.
            let mut new_notes = Vec::new();
            for &n in &b.notes {
                if page_notes.iter().any(|x| x.0 == n) || doc.stories.get(n).is_none_or(|s| s.kind != StoryKind::Footnote) {
                    continue;
                }
                let nb = self.flow(fs, doc, &doc.stories[n].blocks, &[n], width, Ctx::default(), &HashMap::new(), notes);
                let h: f32 = nb.iter().map(|b| b.before + b.h).sum();
                new_notes.push((n, nb, h));
            }
            let extra_notes: f32 = new_notes.iter().map(|n| n.2).sum::<f32>() + if page_notes.is_empty() && !new_notes.is_empty() { 12.0 } else { 0.0 };
            let before = if at_top && !b.break_before { 0.0 } else { b.before };
            // Keep-with-next chains move to the next page together.
            let mut chain_h = before + b.h;
            if b.keep_next {
                let mut j = i;
                while j + 1 < boxes.len() && boxes[j].keep_next && j - i < 8 {
                    j += 1;
                    chain_h += boxes[j].before + boxes[j].h;
                }
            }
            let limit = bottom - notes_h(&page_notes) - extra_notes;
            let fits = y + before + b.h <= limit + 0.01;
            let chain_fits = y + chain_h <= limit + 0.01 || chain_h > bottom - top - 1.0;
            if (b.break_before && !at_top) || (!at_top && (!fits || !chain_fits)) {
                flush_notes(pages, &mut page_notes);
                new_page(pages, number);
                y = top;
                at_top = true;
                if let Some(h) = &b.header {
                    for it in &h.1 {
                        let mut it = it.clone();
                        it.shift(left, y);
                        pages.last_mut().unwrap().items.push(it);
                    }
                    y += h.0;
                }
                continue;
            }
            let before = if at_top && !b.break_before { 0.0 } else { b.before };
            y += before;
            let pg = pages.last_mut().unwrap();
            for it in &b.items {
                let mut it = it.clone();
                it.shift(left, y);
                pg.items.push(it);
            }
            y += b.h;
            page_notes.extend(new_notes);
            at_top = false;
            if b.page_after {
                flush_notes(pages, &mut page_notes);
                new_page(pages, number);
                y = top;
                at_top = true;
            }
            i += 1;
        }
        flush_notes(pages, &mut page_notes);
    }

    /// Lays out one story's blocks at a width without pages (comments, notes in the side panel).
    pub fn story(&mut self, fs: &mut FontSystem, doc: &Document, story: usize, width: f32) -> (Vec<Item>, f32) {
        let boxes = self.flow(fs, doc, &doc.stories[story].blocks, &[story], width, Ctx::default(), &HashMap::new(), &HashMap::new());
        let mut items = Vec::new();
        let mut y = 0.0;
        for b in boxes {
            y += b.before;
            for mut it in b.items {
                it.shift(0.0, y);
                items.push(it);
            }
            y += b.h;
        }
        (items, y)
    }
}

trait BrkMax {
    fn max_with(self, o: Brk) -> Brk;
}
impl BrkMax for Brk {
    fn max_with(self, o: Brk) -> Brk {
        if self == Brk::Page || o == Brk::Page {
            Brk::Page
        } else if self == Brk::Line || o == Brk::Line {
            Brk::Line
        } else {
            Brk::None
        }
    }
}

fn fix_path(it: &mut Item, start: usize) {
    if start == 0 {
        return;
    }
    if let Item::Line { path, .. } | Item::Image { path, .. } = it {
        let mut p = path.to_vec();
        if p.len() > 1 {
            p[1] += start;
        }
        *path = p.into();
    }
}

fn interior_gaps(words: &[(bool, Vec<(ShapeGlyph, f32)>, bool)]) -> usize {
    let last = words.iter().rposition(|w| !w.0).unwrap_or(0);
    let first = words.iter().position(|w| !w.0).unwrap_or(0);
    words[first..last.max(first)].iter().filter(|w| w.0 && !w.2).count()
}

fn next_tab(x: f32, tabs: &[TabStop], deftab: f32) -> (f32, TabKind, bool) {
    for t in tabs {
        if t.pos > x + 0.5 {
            return (t.pos, t.kind, t.leader);
        }
    }
    (((x / deftab).floor() + 1.0) * deftab, TabKind::Left, false)
}

fn bullet_char(text: &str, font: Option<&str>) -> String {
    // Symbol and Wingdings bullets are private-use characters: show a real bullet.
    let c = text.chars().next().unwrap_or('•');
    let sym = matches!(font, Some("Symbol" | "Wingdings"));
    let shown = match c {
        '\u{F0B7}' | '\u{B7}' => '•',
        '\u{F0A7}' | '\u{F0FC}' | '\u{F0D8}' => '▪',
        'o' if matches!(font, Some("Courier New")) => '◦',
        c if sym || ('\u{F000}'..='\u{F0FF}').contains(&c) => '•',
        c => c,
    };
    shown.to_string()
}

/// A note's number as shown: endnotes in lower-case roman, as Word does.
fn note_num(doc: &Document, story: usize, notes: &HashMap<usize, u32>) -> String {
    let n = notes.get(&story).copied().unwrap_or(0);
    if doc.stories.get(story).is_some_and(|s| s.kind == StoryKind::Endnote) { fmt_num(n, NumFormat::LowerRoman) } else { n.to_string() }
}

pub fn fmt_num(n: u32, f: NumFormat) -> String {
    match f {
        NumFormat::Decimal | NumFormat::Bullet | NumFormat::None => n.to_string(),
        NumFormat::LowerLetter | NumFormat::UpperLetter => {
            let mut s = String::new();
            let mut k = n.max(1);
            while k > 0 {
                k -= 1;
                s.insert(0, (b'a' + (k % 26) as u8) as char);
                k /= 26;
            }
            if f == NumFormat::UpperLetter { s.to_uppercase() } else { s }
        }
        NumFormat::LowerRoman | NumFormat::UpperRoman => {
            let mut s = String::new();
            let mut k = n;
            for (v, r) in [(1000, "m"), (900, "cm"), (500, "d"), (400, "cd"), (100, "c"), (90, "xc"), (50, "l"), (40, "xl"), (10, "x"), (9, "ix"), (5, "v"), (4, "iv"), (1, "i")] {
                while k >= v {
                    s.push_str(r);
                    k -= v;
                }
            }
            if f == NumFormat::UpperRoman { s.to_uppercase() } else { s }
        }
    }
}

impl DocLayout {
    /// Where the caret for `pos` is: (page, x, y top, height).
    pub fn caret(&self, pos: &Pos) -> Option<(usize, f32, f32, f32)> {
        let items = self.index.get(&pos.path[..])?;
        let mut best = None;
        for &(pi, ii) in items {
            if let Item::Line { para, line, x, y, .. } = &self.pages[pi].items[ii] {
                let l = &para.lines[*line];
                if pos.off >= l.start && (pos.off < l.end || *line + 1 == para.lines.len() || (pos.off == l.end && l.brk == Brk::None && best.is_none())) {
                    best = Some((pi, x + l.x_of(pos.off), *y, l.h));
                    if pos.off < l.end || *line + 1 == para.lines.len() {
                        break;
                    }
                }
            }
        }
        best.or_else(|| {
            let &(pi, ii) = items.last()?;
            if let Item::Line { para, line, x, y, .. } = &self.pages[pi].items[ii] {
                let l = &para.lines[*line];
                Some((pi, x + l.x_of(pos.off), *y, l.h))
            } else {
                None
            }
        })
    }

    /// The position nearest to a point on a page (only in `story` when given).
    pub fn hit(&self, page: usize, px: f32, py: f32, story: Option<usize>) -> Option<Pos> {
        let pg = self.pages.get(page)?;
        let mut best: Option<(f32, Pos)> = None;
        for it in &pg.items {
            if let Item::Line { path, para, line, x, y } = it {
                if story.is_some_and(|s| path[0] != s) {
                    continue;
                }
                let l = &para.lines[*line];
                let dy = if py < *y { y - py } else if py > y + l.h { py - y - l.h } else { 0.0 };
                let dx = if px < x + l.left { x + l.left - px } else if px > x + l.right { px - x - l.right } else { 0.0 };
                let d = dy * 4.0 + dx * 0.25;
                if best.as_ref().is_none_or(|b| d < b.0) {
                    let mut off = l.off_at(px - x);
                    if l.brk != Brk::None && off >= l.end && l.end > l.start {
                        off = l.stops.iter().rev().find(|s| (s.0 as usize) < l.end).map(|s| s.0 as usize).unwrap_or(l.start);
                    }
                    best = Some((d, Pos { path: path.to_vec(), off }));
                }
            }
        }
        best.map(|b| b.1)
    }

    /// Rectangles (page, x, y, w, h) covering the selection between `a` and `b` (ordered).
    pub fn selection_rects(&self, a: &Pos, b: &Pos) -> Vec<(usize, f32, f32, f32, f32)> {
        let mut out = Vec::new();
        for (pi, pg) in self.pages.iter().enumerate() {
            for it in &pg.items {
                if let Item::Line { path, para, line, x, y } = it {
                    let l = &para.lines[*line];
                    let p = &path[..];
                    if p < &a.path[..] || p > &b.path[..] || p[0] != a.path[0] {
                        continue;
                    }
                    let s = if p == &a.path[..] { a.off } else { 0 };
                    let e = if p == &b.path[..] { b.off } else { usize::MAX };
                    if e <= l.start && !(l.start == l.end && s <= l.start && e >= l.start) || s > l.end {
                        continue;
                    }
                    if s == e {
                        continue;
                    }
                    let x0 = if s <= l.start { l.stops.first().map(|s| s.1).unwrap_or(l.left) } else { l.x_of(s) };
                    let x1 = if e >= l.end { if e == usize::MAX || p != &b.path[..] { l.x_of(l.end) + 4.0 } else { l.x_of(l.end) } } else { l.x_of(e) };
                    if x1 > x0 {
                        out.push((pi, x + x0, *y, x1 - x0, l.h));
                    }
                }
            }
        }
        out
    }

    /// The page each body paragraph starts on (for the table of contents).
    pub fn page_of(&self, path: &[usize]) -> Option<u32> {
        self.index.get(path).and_then(|v| v.first()).map(|(p, _)| self.pages[*p].number)
    }

    /// The line above/below a position, at the same x (for arrow keys).
    pub fn vertical(&self, pos: &Pos, x: f32, down: bool) -> Option<Pos> {
        let (pi, _, y, h) = self.caret(pos)?;
        let story = pos.path[0];
        // Same page first, then the neighbouring page.
        let target_y = if down { y + h + 1.0 } else { y - 1.0 };
        let pg = &self.pages[pi];
        let mut best: Option<(f32, Pos)> = None;
        for it in &pg.items {
            if let Item::Line { path, para, line, x: lx, y: ly } = it {
                if path[0] != story {
                    continue;
                }
                let l = &para.lines[*line];
                let ok = if down { *ly >= y + h - 0.5 } else { ly + l.h <= y + 0.5 };
                if !ok {
                    continue;
                }
                let d = (ly + l.h / 2.0 - target_y).abs();
                if best.as_ref().is_none_or(|b| d < b.0) {
                    best = Some((d, Pos { path: path.to_vec(), off: l.off_at(x - lx) }));
                }
            }
        }
        if best.is_none() {
            let np = if down { pi + 1 } else { pi.checked_sub(1)? };
            let pg = self.pages.get(np)?;
            let yy = if down { 0.0 } else { pg.setup.height };
            return self.hit(np, x, yy, Some(story));
        }
        best.map(|b| b.1)
    }

    /// Line start/end for Home/End.
    pub fn line_edge(&self, pos: &Pos, end: bool) -> Option<Pos> {
        let items = self.index.get(&pos.path[..])?;
        for &(pi, ii) in items {
            if let Item::Line { para, line, .. } = &self.pages[pi].items[ii] {
                let l = &para.lines[*line];
                let last = *line + 1 == para.lines.len();
                if pos.off >= l.start && (pos.off < l.end || last) {
                    let off = if end {
                        if last { l.end } else { l.stops.iter().rev().find(|s| (s.0 as usize) < l.end).map(|s| s.0 as usize).unwrap_or(l.end) }
                    } else {
                        l.start
                    };
                    return Some(Pos { path: pos.path.clone(), off });
                }
            }
        }
        None
    }
}
