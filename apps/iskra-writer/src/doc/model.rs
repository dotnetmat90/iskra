//! The document model, shared by every Iskra Suite app that has rich text.
//!
//! A document is a set of *stories* (story 0 is the body; headers, footers, footnotes and
//! comments are stories too). A story is a list of blocks: paragraphs and tables, where table
//! cells hold blocks again. A paragraph is its text plus style runs over it, so the text of a
//! paragraph is one `String` and every edit is a byte range in it.
//!
//! Objects inside text (images, footnote marks, page-number fields) are one U+FFFC character with
//! a run that carries the object. A page break is U+000C, a line break U+2028, a tab U+0009.
//!
//! Every change goes through [`crate::doc::edit`] as an invertible operation (replace a range of
//! blocks in a container, or swap the document-wide settings), which is what undo and, later,
//! collaboration build on.

use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

pub const OBJ: char = '\u{FFFC}';
pub const PAGE_BREAK: char = '\u{000C}';
pub const LINE_BREAK: char = '\u{2028}';

static NEXT_REV: AtomicU64 = AtomicU64::new(1);
/// A fresh revision stamp: layout caches are keyed by it.
pub fn next_rev() -> u64 {
    NEXT_REV.fetch_add(1, Ordering::Relaxed)
}

pub type Color = u32; // 0xRRGGBB

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct CharProps {
    pub style: Option<Arc<str>>,
    pub font: Option<Arc<str>>,
    /// Points.
    pub size: Option<f32>,
    pub bold: Option<bool>,
    pub italic: Option<bool>,
    pub underline: Option<bool>,
    pub strike: Option<bool>,
    pub caps: Option<bool>,
    pub color: Option<Color>,
    pub highlight: Option<Color>,
    /// -1 subscript, 1 superscript.
    pub valign: Option<i8>,
    pub link: Option<Arc<str>>,
    /// Comment id (index into `Document::comments`, +1; 0 = none).
    #[serde(default)]
    pub comment: u32,
    /// Tracked change (index into `Document::revisions`, +1; 0 = none).
    #[serde(default)]
    pub rev: u32,
    /// Language tag, e.g. "pl-PL" (spell check, hyphenation).
    pub lang: Option<Arc<str>>,
}

impl CharProps {
    /// `self` over `base`: what is set here wins.
    pub fn over(&self, base: &CharProps) -> CharProps {
        CharProps {
            style: self.style.clone().or_else(|| base.style.clone()),
            font: self.font.clone().or_else(|| base.font.clone()),
            size: self.size.or(base.size),
            bold: self.bold.or(base.bold),
            italic: self.italic.or(base.italic),
            underline: self.underline.or(base.underline),
            strike: self.strike.or(base.strike),
            caps: self.caps.or(base.caps),
            color: self.color.or(base.color),
            highlight: self.highlight.or(base.highlight),
            valign: self.valign.or(base.valign),
            link: self.link.clone().or_else(|| base.link.clone()),
            comment: if self.comment != 0 { self.comment } else { base.comment },
            rev: if self.rev != 0 { self.rev } else { base.rev },
            lang: self.lang.clone().or_else(|| base.lang.clone()),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Align {
    #[default]
    Left,
    Center,
    Right,
    Justify,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum LineSpacing {
    /// Multiple of single spacing.
    Auto(f32),
    /// Points.
    Exact(f32),
    AtLeast(f32),
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct TabStop {
    pub pos: f32,
    pub kind: TabKind,
    pub leader: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TabKind {
    Left,
    Center,
    Right,
    Decimal,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ParaProps {
    pub style: Option<Arc<str>>,
    pub align: Option<Align>,
    /// Points.
    pub indent_left: Option<f32>,
    pub indent_right: Option<f32>,
    /// Positive: first-line indent; negative: hanging.
    pub indent_first: Option<f32>,
    pub space_before: Option<f32>,
    pub space_after: Option<f32>,
    pub line: Option<LineSpacing>,
    pub keep_next: Option<bool>,
    pub keep_lines: Option<bool>,
    pub page_break_before: Option<bool>,
    /// (numbering id, level); id 0 turns numbering off.
    pub num: Option<(u32, u8)>,
    pub tabs: Option<Vec<TabStop>>,
    pub shading: Option<Color>,
    pub border: Option<Border>,
    /// Outline level 0..8 (headings), from the style usually.
    pub outline: Option<u8>,
    /// Properties of the paragraph mark (empty paragraphs take their size from it).
    pub mark: Option<CharProps>,
}

impl ParaProps {
    pub fn over(&self, base: &ParaProps) -> ParaProps {
        ParaProps {
            style: self.style.clone().or_else(|| base.style.clone()),
            align: self.align.or(base.align),
            indent_left: self.indent_left.or(base.indent_left),
            indent_right: self.indent_right.or(base.indent_right),
            indent_first: self.indent_first.or(base.indent_first),
            space_before: self.space_before.or(base.space_before),
            space_after: self.space_after.or(base.space_after),
            line: self.line.or(base.line),
            keep_next: self.keep_next.or(base.keep_next),
            keep_lines: self.keep_lines.or(base.keep_lines),
            page_break_before: self.page_break_before.or(base.page_break_before),
            num: self.num.or(base.num),
            tabs: self.tabs.clone().or_else(|| base.tabs.clone()),
            shading: self.shading.or(base.shading),
            border: self.border.or(base.border),
            outline: self.outline.or(base.outline),
            mark: match (&self.mark, &base.mark) {
                (Some(a), Some(b)) => Some(a.over(b)),
                (a, b) => a.clone().or_else(|| b.clone()),
            },
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Border {
    /// Points; 0 = none.
    pub width: f32,
    pub color: Color,
}

/// An object in the text (the run is one U+FFFC).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Inline {
    Image(ImageRef),
    /// A text box, rectangle or ellipse floating on the page.
    Shape(ShapeRef),
    /// An equation (Office Math, OMML) in the line, or on a line of its own.
    Math(MathRef),
    /// A footnote reference: the note's story.
    Note(usize),
    /// Page number / page count fields.
    PageNum,
    PageCount,
    /// A named place (Word bookmark): shows nothing.
    Bookmark(Arc<str>),
    /// Cross-reference to a bookmark: its paragraph's text, or with `page` its page number.
    Ref { name: Arc<str>, page: bool },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ImageRef {
    /// Key into `Document::media`.
    pub media: Arc<str>,
    /// Points.
    pub w: f32,
    pub h: f32,
    /// None: inline in the line. Some: floats with text wrapping around it.
    pub float: Option<Float>,
    pub descr: Option<String>,
}

/// An equation. The OMML it was read from is kept as it was and written back, so nothing a
/// layout does not understand is lost; `tree` is what the layout draws.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MathRef {
    pub tree: Math,
    /// `m:oMathPara`: an equation on its own line, centred.
    pub display: bool,
    /// The `m:oMath` or `m:oMathPara` element as XML.
    pub raw: Arc<str>,
}

/// The parts of an equation that the layout knows (src/layout/math.rs).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Math {
    /// Text of an `m:r`; `plain`: upright (numbers, function names), else letters are italic.
    Run { text: String, plain: bool },
    Row(Vec<Math>),
    Frac { num: Box<Math>, den: Box<Math>, bar: bool },
    Sup { base: Box<Math>, sup: Box<Math> },
    Sub { base: Box<Math>, sub: Box<Math> },
    SubSup { base: Box<Math>, sub: Box<Math>, sup: Box<Math> },
    /// A root; `deg` is the index (cube root).
    Rad { deg: Option<Box<Math>>, e: Box<Math> },
    /// Sum, product, integral…: `chr` with limits (`above`: over and under it, else at its side).
    Nary { chr: char, sub: Option<Box<Math>>, sup: Option<Box<Math>>, e: Box<Math> },
    /// Brackets around items, separated by `sep`.
    Delim { open: Option<char>, close: Option<char>, sep: char, items: Vec<Math> },
    Matrix { rows: Vec<Vec<Math>> },
    /// A function name (sin, lim) and its argument.
    Func { name: Box<Math>, e: Box<Math> },
    /// A mark above: `chr` (hat, arrow…), or a bar.
    Acc { chr: char, e: Box<Math> },
    Bar { e: Box<Math>, top: bool },
}

impl Math {
    /// The equation as a line of text (for formats without equations and for searching).
    pub fn linear(&self) -> String {
        let l = |m: &Math| m.linear();
        match self {
            Math::Run { text, .. } => text.clone(),
            Math::Row(v) => v.iter().map(l).collect(),
            Math::Frac { num, den, .. } => format!("({})/({})", l(num), l(den)),
            Math::Sup { base, sup } => format!("{}^({})", l(base), l(sup)),
            Math::Sub { base, sub } => format!("{}_({})", l(base), l(sub)),
            Math::SubSup { base, sub, sup } => format!("{}_({})^({})", l(base), l(sub), l(sup)),
            Math::Rad { deg: Some(d), e } => format!("root({})(({}))", l(d), l(e)),
            Math::Rad { deg: None, e } => format!("√({})", l(e)),
            Math::Nary { chr, sub, sup, e } => format!("{chr}{}{} {}", sub.as_ref().map(|s| format!("_({})", l(s))).unwrap_or_default(), sup.as_ref().map(|s| format!("^({})", l(s))).unwrap_or_default(), l(e)),
            Math::Delim { open, close, sep, items } => format!("{}{}{}", open.unwrap_or(' '), items.iter().map(l).collect::<Vec<_>>().join(&sep.to_string()), close.unwrap_or(' ')).trim().to_string(),
            Math::Matrix { rows } => format!("[{}]", rows.iter().map(|r| r.iter().map(l).collect::<Vec<_>>().join(", ")).collect::<Vec<_>>().join("; ")),
            Math::Func { name, e } => format!("{} {}", l(name), l(e)),
            Math::Acc { e, .. } | Math::Bar { e, .. } => l(e),
        }
    }
}

/// A DrawingML shape (`wps:wsp`): a rectangle, an ellipse or a text box. Always floats.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ShapeRef {
    /// The preset geometry's name ("rect", "ellipse", ...). Unknown ones are drawn as rectangles.
    pub prst: Arc<str>,
    /// Points.
    pub w: f32,
    pub h: f32,
    pub float: Float,
    pub fill: Option<Color>,
    pub line: Option<Border>,
    /// The text: a story of kind TextBox. Story numbers change when a file is saved and read
    /// again, so equality ignores it.
    pub story: Option<usize>,
    /// Left and top inset of the text, points.
    pub inset: [f32; 2],
}

impl PartialEq for ShapeRef {
    fn eq(&self, o: &Self) -> bool {
        // Positions are saved in whole EMU (1/12700 pt): equal within a hundredth of a point.
        let near = |a: f32, b: f32| (a - b).abs() < 0.01;
        self.prst == o.prst
            && near(self.w, o.w)
            && near(self.h, o.h)
            && near(self.float.x, o.float.x)
            && near(self.float.y, o.float.y)
            && self.float.wrap == o.float.wrap
            && self.fill == o.fill
            && self.line.map(|b| (b.color, (b.width * 100.0).round())) == o.line.map(|b| (b.color, (b.width * 100.0).round()))
            && near(self.inset[0], o.inset[0])
            && near(self.inset[1], o.inset[1])
    }
}

impl ShapeRef {
    pub fn ellipse(&self) -> bool {
        &*self.prst == "ellipse"
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Float {
    /// Offset from the paragraph's left edge (content area) and top, points.
    pub x: f32,
    pub y: f32,
    /// Square wrapping (text on the free side) or top-and-bottom.
    pub wrap: Wrap,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Wrap {
    Square,
    /// Text hugs the picture: laid out like Square (a rectangle), kept as tight in the file.
    Tight,
    TopBottom,
    /// Behind or in front of the text, no wrapping.
    None,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Run {
    /// Bytes of the paragraph text.
    pub len: usize,
    pub props: CharProps,
    pub obj: Option<Inline>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Para {
    pub text: String,
    pub runs: Vec<Run>,
    pub props: ParaProps,
    /// Changes on every edit (layout cache key).
    #[serde(skip, default = "next_rev")]
    pub rev: u64,
}

impl PartialEq for Para {
    fn eq(&self, o: &Self) -> bool {
        self.text == o.text && self.runs == o.runs && self.props == o.props
    }
}

impl Default for Para {
    fn default() -> Self {
        Para { text: String::new(), runs: Vec::new(), props: ParaProps::default(), rev: next_rev() }
    }
}

impl Para {
    pub fn new(text: &str) -> Para {
        let mut p = Para::default();
        p.text.push_str(text);
        if !text.is_empty() {
            p.runs.push(Run { len: text.len(), props: CharProps::default(), obj: None });
        }
        p
    }
    pub fn styled(style: &str, text: &str) -> Para {
        let mut p = Para::new(text);
        p.props.style = Some(style.into());
        p
    }
    /// Run index and the run's start byte, for byte `off` (the run that contains it, or the
    /// last one when `off` is the end).
    pub fn run_at(&self, off: usize) -> Option<(usize, usize)> {
        let mut start = 0;
        for (i, r) in self.runs.iter().enumerate() {
            if off < start + r.len {
                return Some((i, start));
            }
            start += r.len;
        }
        self.runs.len().checked_sub(1).map(|i| (i, start - self.runs[i].len))
    }
    /// The style a character typed at `off` takes: the run before the caret.
    pub fn props_at(&self, off: usize) -> CharProps {
        let mut start = 0;
        let mut last = None;
        for r in &self.runs {
            if start >= off && last.is_some() {
                break;
            }
            if r.obj.is_none() {
                last = Some(&r.props);
            }
            start += r.len;
        }
        last.cloned().or_else(|| self.props.mark.clone()).unwrap_or_default()
    }
    /// Iterates (start, &run).
    pub fn spans(&self) -> impl Iterator<Item = (usize, &Run)> {
        let mut start = 0;
        self.runs.iter().map(move |r| {
            let s = start;
            start += r.len;
            (s, r)
        })
    }
    /// Merges neighbouring runs with the same props and drops empty ones.
    pub fn normalize(&mut self) {
        let mut out: Vec<Run> = Vec::with_capacity(self.runs.len());
        for r in self.runs.drain(..) {
            if r.len == 0 {
                continue;
            }
            if let Some(l) = out.last_mut() {
                if l.obj.is_none() && r.obj.is_none() && l.props == r.props {
                    l.len += r.len;
                    continue;
                }
            }
            out.push(r);
        }
        self.runs = out;
        debug_assert_eq!(self.runs.iter().map(|r| r.len).sum::<usize>(), self.text.len());
        self.rev = next_rev();
    }
    /// Splits a run boundary at `off` so ranges can be styled exactly.
    pub fn split_at(&mut self, off: usize) {
        let mut start = 0;
        for i in 0..self.runs.len() {
            let len = self.runs[i].len;
            if off > start && off < start + len {
                let mut tail = self.runs[i].clone();
                tail.len = start + len - off;
                self.runs[i].len = off - start;
                self.runs.insert(i + 1, tail);
                return;
            }
            start += len;
        }
    }
    pub fn insert(&mut self, off: usize, text: &str, props: CharProps) {
        if text.is_empty() {
            return;
        }
        self.split_at(off);
        let mut start = 0;
        let mut idx = self.runs.len();
        for (i, r) in self.runs.iter().enumerate() {
            if start == off {
                idx = i;
                break;
            }
            start += r.len;
        }
        self.text.insert_str(off, text);
        self.runs.insert(idx, Run { len: text.len(), props, obj: None });
        self.normalize();
    }
    /// An object gets a run of its own (`insert` would merge it into equal neighbours).
    pub fn insert_obj(&mut self, off: usize, obj: Inline, props: CharProps) {
        self.split_at(off);
        let mut start = 0;
        let idx = self.runs.iter().position(|r| {
            let at = start == off;
            start += r.len;
            at
        });
        self.text.insert(off, OBJ);
        self.runs.insert(idx.unwrap_or(self.runs.len()), Run { len: OBJ.len_utf8(), props, obj: Some(obj) });
        self.normalize();
    }
    pub fn delete(&mut self, a: usize, b: usize) {
        if a >= b {
            return;
        }
        self.split_at(a);
        self.split_at(b);
        let mut start = 0;
        self.runs.retain(|r| {
            let s = start;
            start += r.len;
            !(s >= a && s + r.len <= b)
        });
        self.text.replace_range(a..b, "");
        self.normalize();
    }
    /// Copy of bytes a..b as a paragraph with the same props.
    pub fn slice(&self, a: usize, b: usize) -> Para {
        let mut p = Para { props: self.props.clone(), ..Default::default() };
        p.text = self.text[a..b].to_string();
        for (s, r) in self.spans() {
            let (lo, hi) = (s.max(a), (s + r.len).min(b));
            if lo < hi {
                p.runs.push(Run { len: hi - lo, props: r.props.clone(), obj: r.obj.clone() });
            }
        }
        p.normalize();
        p
    }
    pub fn append(&mut self, other: &Para) {
        self.text.push_str(&other.text);
        self.runs.extend(other.runs.iter().cloned());
        self.normalize();
    }
    pub fn apply_char(&mut self, a: usize, b: usize, f: &dyn Fn(&mut CharProps)) {
        if a >= b {
            return;
        }
        self.split_at(a);
        self.split_at(b);
        for (s, r) in self.runs.iter_mut().scan(0, |st, r| {
            let s = *st;
            *st += r.len;
            Some((s, r))
        }) {
            if s >= a && s + r.len <= b {
                f(&mut r.props);
            }
        }
        self.normalize();
    }
    /// Text without objects (for search, word count, AI).
    pub fn plain(&self) -> String {
        self.text.chars().map(|c| match c {
            OBJ => ' ',
            LINE_BREAK | PAGE_BREAK => '\n',
            c => c,
        }).collect()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum VMerge {
    #[default]
    None,
    Restart,
    Continue,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Cell {
    pub blocks: Vec<Block>,
    /// Columns of the grid this cell spans.
    pub span: u16,
    pub vmerge: VMerge,
    pub shading: Option<Color>,
    /// Top, right, bottom, left; None = the table's.
    pub borders: [Option<Border>; 4],
    pub valign: u8, // 0 top 1 center 2 bottom
}

impl Default for Cell {
    fn default() -> Self {
        Cell { blocks: vec![Block::Para(Para::default())], span: 1, vmerge: VMerge::None, shading: None, borders: [None; 4], valign: 0 }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Row {
    pub cells: Vec<Cell>,
    /// Minimum height, points.
    pub height: Option<f32>,
    pub header: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Table {
    /// Column widths, points.
    pub grid: Vec<f32>,
    pub rows: Vec<Row>,
    pub border: Border,
    pub style: Option<Arc<str>>,
    pub indent: f32,
    pub align: Align,
    /// Cell padding, points (left/right).
    pub pad: f32,
}

impl Table {
    pub fn new(rows: usize, cols: usize, width: f32) -> Table {
        Table {
            grid: vec![(width / cols as f32 * 20.0).round() / 20.0; cols],
            rows: (0..rows).map(|_| Row { cells: (0..cols).map(|_| Cell::default()).collect(), ..Default::default() }).collect(),
            border: Border { width: 0.5, color: 0 },
            style: None,
            indent: 0.0,
            align: Align::Left,
            pad: 5.4,
        }
    }
    /// The grid column a cell starts in.
    pub fn col_of(&self, row: usize, cell: usize) -> usize {
        self.rows[row].cells[..cell].iter().map(|c| c.span as usize).sum()
    }
    pub fn cell_at_col(&self, row: usize, col: usize) -> Option<usize> {
        let mut c = 0;
        for (i, cell) in self.rows[row].cells.iter().enumerate() {
            if col >= c && col < c + cell.span as usize {
                return Some(i);
            }
            c += cell.span as usize;
        }
        None
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Block {
    Para(Para),
    Table(Table),
}

impl Block {
    pub fn para(&self) -> Option<&Para> {
        match self {
            Block::Para(p) => Some(p),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum StoryKind {
    Body,
    Header,
    Footer,
    Footnote,
    Comment,
    Endnote,
    /// The text of a text box (`Inline::Shape`).
    TextBox,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Story {
    pub kind: StoryKind,
    pub blocks: Vec<Block>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct PageSetup {
    /// Points.
    pub width: f32,
    pub height: f32,
    pub margin: [f32; 4], // top right bottom left
    pub header: f32,
    pub footer: f32,
}

impl Default for PageSetup {
    fn default() -> Self {
        // A4, 2.5 cm margins.
        PageSetup { width: 595.3, height: 841.9, margin: [70.9, 70.9, 70.9, 70.9], header: 35.4, footer: 35.4 }
    }
}

impl PageSetup {
    pub fn landscape(&self) -> bool {
        self.width > self.height
    }
    pub fn content_width(&self) -> f32 {
        self.width - self.margin[1] - self.margin[3]
    }
}

/// A section: page setup and headers/footers, for the body paragraphs up to and including `end`
/// (index of the top-level block; the last section runs to the end).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Section {
    pub end: usize,
    pub page: PageSetup,
    /// Story indices: default, first page, even pages.
    pub header: [Option<usize>; 3],
    pub footer: [Option<usize>; 3],
    pub title_page: bool,
    pub columns: u8,
    pub page_start: Option<u32>,
    /// Starts on the same page (docx "continuous").
    #[serde(default)]
    pub continuous: bool,
    /// Kept docx sectPr children we do not model.
    #[serde(default)]
    pub raw: String,
}

impl Default for Section {
    fn default() -> Self {
        Section { end: usize::MAX, page: PageSetup::default(), header: [None; 3], footer: [None; 3], title_page: false, columns: 1, page_start: None, continuous: false, raw: String::new() }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum StyleKind {
    Para,
    Char,
    Table,
    Numbering,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Style {
    pub id: Arc<str>,
    pub name: String,
    pub kind: StyleKind,
    pub based_on: Option<Arc<str>>,
    pub next: Option<Arc<str>>,
    pub para: ParaProps,
    pub chr: CharProps,
    /// Shown in the style picker.
    pub quick: bool,
    /// The style as it was in the opened file (written back unchanged while `raw` is set;
    /// whoever changes the style clears it).
    #[serde(default)]
    pub raw: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum NumFormat {
    Bullet,
    Decimal,
    LowerLetter,
    UpperLetter,
    LowerRoman,
    UpperRoman,
    None,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NumLevel {
    pub format: NumFormat,
    /// e.g. "%1." or "•".
    pub text: String,
    pub start: u32,
    pub indent: f32,
    pub hanging: f32,
    pub font: Option<Arc<str>>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NumDef {
    /// The w:num id this is known by in paragraphs.
    pub id: u32,
    pub levels: Vec<NumLevel>,
    /// Kept docx abstractNum id, for writing back.
    pub abstract_id: u32,
    /// The abstractNum and num XML as in the opened file.
    #[serde(default)]
    pub raw: (String, String),
}

impl NumDef {
    pub fn bullets(id: u32) -> NumDef {
        let chars = ["•", "◦", "▪"];
        NumDef {
            id,
            abstract_id: id,
            raw: Default::default(),
            levels: (0..9).map(|l| NumLevel { format: NumFormat::Bullet, text: chars[l % 3].into(), start: 1, indent: 36.0 * (l + 1) as f32, hanging: 18.0, font: None }).collect(),
        }
    }
    pub fn numbers(id: u32) -> NumDef {
        let f = [NumFormat::Decimal, NumFormat::LowerLetter, NumFormat::LowerRoman];
        NumDef {
            id,
            abstract_id: id,
            raw: Default::default(),
            levels: (0..9).map(|l| NumLevel { format: f[l % 3], text: format!("%{}.", l + 1), start: 1, indent: 36.0 * (l + 1) as f32, hanging: 18.0, font: None }).collect(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Comment {
    pub author: String,
    pub initials: String,
    pub date: String,
    /// The comment's text: a story.
    pub story: usize,
    pub resolved: bool,
    /// A reply: the comment it answers (id, 1-based); 0 for a comment of its own.
    #[serde(default)]
    pub parent: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum RevKind {
    Insert,
    Delete,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Revision {
    pub kind: RevKind,
    pub author: String,
    pub date: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Meta {
    pub title: String,
    pub author: String,
    pub subject: String,
    pub keywords: String,
    pub created: String,
}

/// Everything except the stories: changed as one unit (one undo step).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Settings {
    pub styles: Vec<Style>,
    pub defaults_para: ParaProps,
    pub defaults_char: CharProps,
    pub numbering: Vec<NumDef>,
    pub sections: Vec<Section>,
    pub comments: Vec<Comment>,
    pub revisions: Vec<Revision>,
    pub meta: Meta,
    /// Record changes as tracked revisions.
    pub track_changes: bool,
    pub default_tab: f32,
    /// Automatic hyphenation.
    #[serde(default)]
    pub hyphenate: bool,
    /// Different headers on even pages.
    #[serde(default)]
    pub even_odd: bool,
    /// Id of the default paragraph style when it is not "Normal".
    #[serde(default)]
    pub normal: Option<Arc<str>>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Document {
    pub stories: Vec<Story>,
    pub set: Settings,
    /// Images by name (bytes as in the file).
    #[serde(skip)]
    pub media: std::collections::HashMap<Arc<str>, Arc<Vec<u8>>>,
    /// Parts of the original .docx we do not model, written back as they were.
    #[serde(skip)]
    pub keep: Vec<(String, Vec<u8>)>,
    /// Format-specific bits kept from the opened file (e.g. "docx.settings").
    #[serde(skip)]
    pub extra: std::collections::HashMap<String, String>,
}

impl Default for Document {
    fn default() -> Self {
        Document::new()
    }
}

pub fn quick_style(id: &str, name: &str, f: impl FnOnce(&mut Style)) -> Style {
    let mut s = Style { id: id.into(), name: name.into(), kind: StyleKind::Para, based_on: Some("Normal".into()), next: None, para: ParaProps::default(), chr: CharProps::default(), quick: true, raw: String::new() };
    f(&mut s);
    s
}

/// The built-in styles of a new document (ids as Word's, so files interoperate).
pub fn default_styles() -> Vec<Style> {
    let h = |id: &str, name: &str, size: f32, lvl: u8, color: Color| {
        quick_style(id, name, |s| {
            s.next = Some("Normal".into());
            s.para.space_before = Some(if lvl == 0 { 18.0 } else { 12.0 });
            s.para.space_after = Some(6.0);
            s.para.keep_next = Some(true);
            s.para.outline = Some(lvl);
            s.chr.size = Some(size);
            s.chr.bold = Some(true);
            s.chr.color = Some(color);
        })
    };
    vec![
        Style { id: "Normal".into(), name: "Normal".into(), kind: StyleKind::Para, based_on: None, next: None, para: ParaProps::default(), chr: CharProps::default(), quick: true, raw: String::new() },
        quick_style("Title", "Title", |s| {
            s.chr.size = Some(26.0);
            s.chr.color = Some(0x2E1A47);
            s.para.space_after = Some(12.0);
            s.next = Some("Normal".into());
        }),
        quick_style("Subtitle", "Subtitle", |s| {
            s.chr.size = Some(14.0);
            s.chr.color = Some(0x5A5A6E);
            s.next = Some("Normal".into());
        }),
        h("Heading1", "heading 1", 18.0, 0, 0x4B2E83),
        h("Heading2", "heading 2", 14.0, 1, 0x4B2E83),
        h("Heading3", "heading 3", 12.0, 2, 0x3C3C50),
        quick_style("Quote", "Quote", |s| {
            s.chr.italic = Some(true);
            s.chr.color = Some(0x505064);
            s.para.indent_left = Some(36.0);
            s.para.indent_right = Some(36.0);
        }),
        quick_style("ListParagraph", "List Paragraph", |s| {
            s.quick = false;
            s.para.indent_left = Some(36.0);
        }),
        quick_style("FootnoteText", "footnote text", |s| {
            s.quick = false;
            s.chr.size = Some(9.0);
            s.para.space_after = Some(0.0);
            s.para.line = Some(LineSpacing::Auto(1.0));
        }),
        quick_style("Header", "header", |s| s.quick = false),
        quick_style("Footer", "footer", |s| s.quick = false),
        quick_style("TOC1", "toc 1", |s| {
            s.quick = false;
            s.para.space_after = Some(3.0);
        }),
        quick_style("TOC2", "toc 2", |s| {
            s.quick = false;
            s.para.indent_left = Some(12.0);
            s.para.space_after = Some(3.0);
        }),
        quick_style("TOC3", "toc 3", |s| {
            s.quick = false;
            s.para.indent_left = Some(24.0);
            s.para.space_after = Some(3.0);
        }),
        quick_style("TOCHeading", "TOC Heading", |s| {
            s.quick = false;
            s.chr.size = Some(16.0);
            s.chr.bold = Some(true);
            s.chr.color = Some(0x4B2E83);
            s.para.space_after = Some(12.0);
        }),
        Style { id: "FootnoteReference".into(), name: "footnote reference".into(), kind: StyleKind::Char, based_on: None, next: None, para: ParaProps::default(), chr: CharProps { valign: Some(1), ..Default::default() }, quick: false, raw: String::new() },
        Style { id: "Hyperlink".into(), name: "Hyperlink".into(), kind: StyleKind::Char, based_on: None, next: None, para: ParaProps::default(), chr: CharProps { color: Some(0x2A5DB0), underline: Some(true), ..Default::default() }, quick: false, raw: String::new() },
    ]
}

impl Document {
    pub fn new() -> Document {
        Document {
            stories: vec![Story { kind: StoryKind::Body, blocks: vec![Block::Para(Para::default())] }],
            set: Settings {
                styles: default_styles(),
                defaults_para: ParaProps {
                    space_after: Some(8.0),
                    line: Some(LineSpacing::Auto(1.15)),
                    align: Some(Align::Left),
                    ..Default::default()
                },
                defaults_char: CharProps { font: Some("Inter".into()), size: Some(11.0), lang: Some("pl-PL".into()), ..Default::default() },
                sections: vec![Section::default()],
                default_tab: 35.45,
                hyphenate: true,
                ..Default::default()
            },
            media: Default::default(),
            keep: Vec::new(),
            extra: Default::default(),
        }
    }

    pub fn body(&self) -> &[Block] {
        &self.stories[0].blocks
    }

    pub fn style(&self, id: &str) -> Option<&Style> {
        self.set.styles.iter().find(|s| &*s.id == id)
    }

    /// The paragraph style chain resolved (defaults ← based-on chain ← style).
    pub fn para_style(&self, id: Option<&str>) -> (ParaProps, CharProps) {
        let mut chain = Vec::new();
        let mut cur = id.or(Some(self.set.normal.as_deref().unwrap_or("Normal")));
        while let Some(i) = cur {
            if chain.len() > 16 {
                break;
            }
            match self.style(i) {
                Some(s) => {
                    chain.push(s);
                    cur = s.based_on.as_deref();
                }
                None => break,
            }
        }
        let mut pp = self.set.defaults_para.clone();
        let mut cp = self.set.defaults_char.clone();
        for s in chain.iter().rev() {
            pp = s.para.over(&pp);
            cp = s.chr.over(&cp);
        }
        (pp, cp)
    }

    /// Effective paragraph and base character props of a paragraph.
    pub fn resolve_para(&self, p: &Para) -> (ParaProps, CharProps) {
        let (sp, sc) = self.para_style(p.props.style.as_deref());
        let mut pp = p.props.over(&sp);
        // Numbering indents come from the list level unless the paragraph sets its own.
        if let Some((id, lvl)) = pp.num {
            if let Some(l) = self.num_level(id, lvl) {
                if p.props.indent_left.is_none() {
                    pp.indent_left = Some(l.indent);
                }
                if p.props.indent_first.is_none() {
                    pp.indent_first = Some(-l.hanging);
                }
            }
        }
        (pp, sc)
    }

    /// Effective character props of a run in a paragraph whose base is `base`.
    pub fn resolve_char(&self, base: &CharProps, run: &CharProps) -> CharProps {
        let mut c = base.clone();
        if let Some(sid) = &run.style {
            let mut chain = Vec::new();
            let mut cur = Some(&**sid);
            while let Some(i) = cur {
                if chain.len() > 16 {
                    break;
                }
                match self.style(i) {
                    Some(s) => {
                        chain.push(s);
                        cur = s.based_on.as_deref();
                    }
                    None => break,
                }
            }
            for s in chain.iter().rev() {
                c = s.chr.over(&c);
            }
        }
        run.over(&c)
    }

    pub fn num_level(&self, id: u32, lvl: u8) -> Option<&NumLevel> {
        if id == 0 {
            return None;
        }
        self.set.numbering.iter().find(|n| n.id == id).and_then(|n| n.levels.get(lvl as usize))
    }

    /// The text of the paragraph holding a bookmark (what a text cross-reference shows).
    pub fn bookmark_text(&self, name: &str) -> String {
        for (_, p) in self.paras(0) {
            if p.runs.iter().any(|r| matches!(&r.obj, Some(Inline::Bookmark(n)) if &**n == name)) {
                let t: String = p.text.chars().filter(|c| !matches!(*c, OBJ | PAGE_BREAK | LINE_BREAK)).collect();
                return t.trim().chars().take(80).collect();
            }
        }
        String::new()
    }

    pub fn section_of(&self, block: usize) -> &Section {
        self.set.sections.iter().find(|s| block <= s.end).unwrap_or_else(|| self.set.sections.last().unwrap())
    }

    /// The plain text of a text box, paragraphs joined by spaces (formats without text boxes).
    pub fn shape_text(&self, sh: &ShapeRef) -> String {
        sh.story.map(|s| self.paras(s).iter().map(|(_, p)| p.plain()).filter(|t| !t.is_empty()).collect::<Vec<_>>().join(" ")).unwrap_or_default()
    }

    pub fn add_story(&mut self, kind: StoryKind, blocks: Vec<Block>) -> usize {
        self.stories.push(Story { kind, blocks });
        self.stories.len() - 1
    }

    /// All paragraphs of a story in order, depth first through tables.
    pub fn paras(&self, story: usize) -> Vec<(Vec<usize>, &Para)> {
        let mut out = Vec::new();
        fn walk<'a>(blocks: &'a [Block], path: &mut Vec<usize>, out: &mut Vec<(Vec<usize>, &'a Para)>) {
            for (i, b) in blocks.iter().enumerate() {
                path.push(i);
                match b {
                    Block::Para(p) => out.push((path.clone(), p)),
                    Block::Table(t) => {
                        for (r, row) in t.rows.iter().enumerate() {
                            for (c, cell) in row.cells.iter().enumerate() {
                                path.push(r);
                                path.push(c);
                                walk(&cell.blocks, path, out);
                                path.pop();
                                path.pop();
                            }
                        }
                    }
                }
                path.pop();
            }
        }
        let mut path = vec![story];
        walk(&self.stories[story].blocks, &mut path, &mut out);
        out
    }

    /// Plain text of the body, paragraphs separated by newlines.
    pub fn plain_text(&self) -> String {
        self.paras(0).iter().map(|(_, p)| p.plain()).collect::<Vec<_>>().join("\n")
    }

    pub fn word_count(&self) -> (usize, usize) {
        let t = self.plain_text();
        (t.split_whitespace().count(), t.chars().filter(|c| !c.is_whitespace()).count())
    }

    /// Next free numbering id.
    pub fn new_num(&mut self, bullets: bool) -> u32 {
        let id = self.set.numbering.iter().map(|n| n.id.max(n.abstract_id)).max().unwrap_or(0) + 1;
        self.set.numbering.push(if bullets { NumDef::bullets(id) } else { NumDef::numbers(id) });
        id
    }
}
