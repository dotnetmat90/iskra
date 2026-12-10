//! .xlsx as a package we read and write ourselves, the way Writer does .docx.
//!
//! - Every part Grid does not model is copied byte for byte (the zip entry is copied raw).
//! - A sheet that was not edited is copied back untouched; an edited sheet is streamed through
//!   once: `sheetData` (and `cols` and `mergeCells` when they changed) are regenerated from the
//!   model and every other child of `<worksheet>` passes through verbatim, in order.
//! - `styles.xml` is read into the model's styles; styles Grid adds are appended, nothing is
//!   rewritten.
//! - Sheets are parsed as a stream, shared strings are bounded, nothing builds a DOM of a sheet.

use super::{FileCell, fill};
use crate::cf::{self, Dxf};
use crate::chart::{self, Chart};
use crate::data::{AutoFilter, Rule};
use crate::formula::lexer::Tok;
use crate::formula::parser::cell_ref;
use crate::model::{Border, ErrKind, HAlign, Pos, Range, Sheet, Style, Value, Workbook, col_name};
use iskra_office_core::quick_xml::events::{BytesRef, BytesStart, Event};
use iskra_office_core::quick_xml::{Reader, Writer};
use iskra_office_core::xml::{self, El, Node, esc};
use iskra_office_core::zip::{CompressionMethod, ZipArchive, ZipWriter, write::SimpleFileOptions};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::io::{BufRead, BufReader, Cursor, Read, Write};
use std::sync::Arc;

/// Largest XML part parsed as a tree (workbook, styles, relationships): real ones are KBs.
const MAX_TREE_PART: u64 = 64 << 20;
/// Shared strings are kept in memory: refuse more characters than this.
const MAX_STRING_CHARS: usize = 128 << 20;
const NS_MAIN: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const NS_REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const REL_SHEET: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet";
const CT_SHEET: &str = "application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml";

// ---- units ----

/// Excel's column width is in characters of the default font; a character is about 7 px.
fn col_px(w: f64) -> f64 {
    (w * 7.0 + 5.0).round()
}
fn px_col(px: f64) -> f64 {
    // Never 0: a width of 0 is read back as "no width".
    (((px - 5.0) / 7.0 * 100.0).round() / 100.0).max(0.01)
}
/// Row heights are in points.
fn row_px(pt: f64) -> f64 {
    (pt * 4.0 / 3.0).round()
}
fn px_row(px: f64) -> f64 {
    (px * 3.0 / 4.0 * 100.0).round() / 100.0
}

// ---- what a save needs to remember about the file we read ----

struct SheetInfo {
    name: String,
    part: String,
    /// Hash of what the model held for this sheet right after reading: a different hash at save
    /// time means the sheet was edited.
    hash: u64,
    cols: Vec<(u32, f64)>,
    /// Per column: the `<col>` attributes Grid does not model (style, outline level, ...).
    col_attrs: BTreeMap<u32, Vec<(String, String)>>,
    merges: Vec<Range>,
    freeze: (u32, u32),
    filter: Option<AutoFilter>,
    cf_key: String,
    /// The drawing part the sheet points at, when it has one.
    drawing: Option<String>,
    /// Per row: the attributes we do not model (outline level, ...), kept on rewrite.
    row_attrs: BTreeMap<u32, Vec<(String, String)>>,
}

pub struct Pack {
    bytes: Vec<u8>,
    workbook: String,
    workbook_rels: String,
    styles_part: Option<String>,
    /// The shared strings part, and the first index of each text in it.
    sst_part: Option<String>,
    sst: HashMap<Arc<String>, u32>,
    sst_len: u32,
    sheets: Vec<SheetInfo>,
    /// The `cellXfs` entries as read (with `xf` unset), to tell a style that changed.
    xfs: Vec<Style>,
    dxfs: Vec<Dxf>,
    /// The first `cellXfs` index of each distinct style content.
    by_style: HashMap<Style, u32>,
    names: HashMap<String, String>,
}

/// The package behind a workbook we opened.
#[derive(Clone)]
pub struct Carrier(Arc<Pack>);

impl std::fmt::Debug for Carrier {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("Carrier")
    }
}

/// What of an AutoFilter is saved in a file (not the rows it hid).
fn filter_key(f: &Option<AutoFilter>) -> String {
    f.as_ref().map(|f| format!("{:?}{:?}", f.range, f.rules)).unwrap_or_default()
}

fn hash_sheet(s: &Sheet) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for (p, c) in s.iter() {
        p.key().hash(&mut h);
        match &c.value {
            Value::Empty => 0u8.hash(&mut h),
            Value::Num(n) => (1u8, n.to_bits()).hash(&mut h),
            Value::Text(t) => (2u8, Arc::as_ptr(t) as usize, t.len()).hash(&mut h),
            Value::Bool(b) => (3u8, b).hash(&mut h),
            Value::Err(e) => (4u8, e.as_str()).hash(&mut h),
        }
        c.style.hash(&mut h);
        if let Some(f) = s.formula(p) {
            f.src.hash(&mut h);
        }
    }
    for (i, w) in s.cols.overrides() {
        (i, w.to_bits()).hash(&mut h);
    }
    for (i, w) in s.rows.overrides() {
        (i, w.to_bits()).hash(&mut h);
    }
    for m in &s.merges {
        (m.a.key(), m.b.key()).hash(&mut h);
    }
    s.freeze.hash(&mut h);
    format!("{:?}", s.cf).hash(&mut h);
    s.charts.iter().filter(|c| c.part.is_empty()).count().hash(&mut h);
    filter_key(&s.filter).hash(&mut h);
    h.finish()
}

// ---- zip and xml plumbing ----

type Archive<'a> = ZipArchive<Cursor<&'a [u8]>>;

fn names(z: &Archive) -> Vec<String> {
    z.file_names().filter_map(|n| n.ok()).map(|n| n.into_owned()).collect()
}

fn open_zip(bytes: &[u8]) -> Result<Archive<'_>, String> {
    ZipArchive::new(Cursor::new(bytes)).map_err(|e| format!("not an .xlsx: {e}"))
}

fn read_part(z: &mut Archive, name: &str, cap: u64) -> Result<Vec<u8>, String> {
    let f = z.by_name(name).map_err(|e| format!("{name}: {e}"))?;
    let mut v = Vec::new();
    f.take(cap + 1).read_to_end(&mut v).map_err(|e| e.to_string())?;
    if v.len() as u64 > cap {
        return Err(format!("{name} is too large"));
    }
    Ok(v)
}

fn part_tree(z: &mut Archive, name: &str) -> Result<El, String> {
    xml::parse(&read_part(z, name, MAX_TREE_PART)?).map_err(|e| format!("{name}: {e}"))
}

fn local(name: &str) -> &[u8] {
    name.rsplit(':').next().unwrap_or(name).as_bytes()
}

fn attrs(e: &BytesStart) -> Vec<(String, String)> {
    e.attributes()
        .flatten()
        .map(|a| {
            (
                a.key.into_inner().to_string(),
                a.normalized_value(iskra_office_core::quick_xml::XmlVersion::Implicit1_0).map(|v| v.into_owned()).unwrap_or_default(),
            )
        })
        .collect()
}

fn attr<'a>(a: &'a [(String, String)], k: &str) -> Option<&'a str> {
    a.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str())
}

/// "xl" + "worksheets/sheet1.xml" → "xl/worksheets/sheet1.xml"; "/xl/x.xml" and "../x" resolve.
fn resolve(dir: &str, target: &str) -> String {
    let mut parts: Vec<&str> = if target.starts_with('/') { vec![] } else { dir.split('/').filter(|s| !s.is_empty()).collect() };
    for p in target.split('/') {
        match p {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            p => parts.push(p),
        }
    }
    parts.join("/")
}

fn dir_of(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(d, _)| d)
}

fn rels_of(part: &str) -> String {
    match part.rsplit_once('/') {
        Some((d, f)) => format!("{d}/_rels/{f}.rels"),
        None => format!("_rels/{part}.rels"),
    }
}

fn child_mut<'a>(e: &'a mut El, tag: &str) -> Option<&'a mut El> {
    e.kids.iter_mut().find_map(|n| match n {
        Node::El(c) if c.tag() == tag => Some(c),
        _ => None,
    })
}

fn el(name: &str, attrs: &[(&str, &str)], kids: Vec<El>) -> El {
    El { name: name.into(), attrs: attrs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(), kids: kids.into_iter().map(Node::El).collect() }
}

// ---- styles ----

const BUILTIN: &[(u32, &str)] = &[
    (1, "0"),
    (2, "0.00"),
    (3, "#,##0"),
    (4, "#,##0.00"),
    (9, "0%"),
    (10, "0.00%"),
    (11, "0.00E+00"),
    (12, "# ?/?"),
    (13, "# ??/??"),
    (14, "m/d/yyyy"),
    (15, "d-mmm-yy"),
    (16, "d-mmm"),
    (17, "mmm-yy"),
    (18, "h:mm AM/PM"),
    (19, "h:mm:ss AM/PM"),
    (20, "h:mm"),
    (21, "h:mm:ss"),
    (22, "m/d/yyyy h:mm"),
    (37, "#,##0 ;(#,##0)"),
    (38, "#,##0 ;[Red](#,##0)"),
    (39, "#,##0.00;(#,##0.00)"),
    (40, "#,##0.00;[Red](#,##0.00)"),
    (45, "mm:ss"),
    (46, "[h]:mm:ss"),
    (47, "mmss.0"),
    (48, "##0.0E+0"),
    (49, "@"),
];

fn rgb(c: Option<&El>) -> Option<u32> {
    let v = c?.attr("rgb")?;
    // Theme and indexed colours are not modelled; black is what automatic reads as.
    u32::from_str_radix(v.get(v.len().saturating_sub(6)..)?, 16).ok().filter(|&v| v != 0)
}

fn on(e: Option<&El>) -> bool {
    e.is_some_and(|e| !matches!(e.attr("val"), Some("0" | "false" | "none")))
}

fn border_style(s: &str) -> u8 {
    match s {
        "thin" | "hair" => 1,
        "medium" => 2,
        "thick" => 3,
        "dashed" | "mediumDashed" | "dashDot" | "dashDotDot" | "mediumDashDot" | "mediumDashDotDot" | "slantDashDot" => 4,
        "dotted" => 5,
        "double" => 6,
        _ => 0,
    }
}
const BORDER_NAMES: [&str; 7] = ["", "thin", "medium", "thick", "dashed", "dotted", "double"];
const SIDES: [&str; 4] = ["left", "top", "right", "bottom"];

/// The workbook's default font (the first of `fonts`): a style in this font has none of its own.
fn default_font(root: &El) -> (String, u16) {
    let f = root.child("fonts").and_then(|f| f.child("font"));
    let name = f.and_then(|f| f.child("name")).and_then(|n| n.attr("val")).unwrap_or("Calibri").to_string();
    let size = f.and_then(|f| f.child("sz")).and_then(|n| n.attr("val")?.parse::<f64>().ok()).map_or(110, |z| (z * 10.0).round() as u16);
    (name, size)
}

/// `cellXfs` as model styles; the index in the result is the xf index.
fn parse_styles(root: &El) -> Vec<Style> {
    let formats: HashMap<u32, &str> = root.child("numFmts").map(|n| n.children("numFmt").filter_map(|f| Some((f.attr("numFmtId")?.parse().ok()?, f.attr("formatCode")?))).collect()).unwrap_or_default();
    fn list<'a>(root: &'a El, tag: &str, item: &'a str) -> Vec<&'a El> {
        root.child(tag).map(|n| n.children(item).collect()).unwrap_or_default()
    }
    let (fonts, fills, borders) = (list(root, "fonts", "font"), list(root, "fills", "fill"), list(root, "borders", "border"));
    let (dname, dsize) = default_font(root);
    let mut out = vec![];
    for xf in list(root, "cellXfs", "xf") {
        let mut s = Style::default();
        if let Some(f) = xf.attr("fontId").and_then(|i| i.parse::<usize>().ok()).and_then(|i| fonts.get(i)) {
            s.bold = on(f.child("b"));
            s.italic = on(f.child("i"));
            s.underline = on(f.child("u"));
            s.strike = on(f.child("strike"));
            s.color = rgb(f.child("color"));
            let name = f.child("name").and_then(|n| n.attr("val"));
            let size = f.child("sz").and_then(|n| n.attr("val")?.parse::<f64>().ok()).map_or(0, |z| (z * 10.0).round() as u16);
            s.font = name.filter(|n| *n != dname).map(Into::into);
            s.size = if size == dsize { 0 } else { size };
        }
        if let Some(p) = xf.attr("fillId").and_then(|i| i.parse::<usize>().ok()).and_then(|i| fills.get(i)).and_then(|f| f.child("patternFill")) {
            if p.attr("patternType") == Some("solid") {
                s.fill = rgb(p.child("fgColor"));
            }
        }
        if let Some(b) = xf.attr("borderId").and_then(|i| i.parse::<usize>().ok()).and_then(|i| borders.get(i)) {
            for (i, side) in SIDES.into_iter().enumerate() {
                if let Some(e) = b.child(side) {
                    s.borders[i] = Border { style: border_style(e.attr("style").unwrap_or("")), color: rgb(e.child("color")).unwrap_or(0) };
                }
            }
        }
        if let Some(a) = xf.child("alignment") {
            s.halign = match a.attr("horizontal") {
                Some("left") => HAlign::Left,
                Some("center" | "centerContinuous") => HAlign::Center,
                Some("right") => HAlign::Right,
                _ => HAlign::General,
            };
            s.wrap = matches!(a.attr("wrapText"), Some("1" | "true"));
        }
        let id: u32 = xf.attr("numFmtId").and_then(|i| i.parse().ok()).unwrap_or(0);
        s.numfmt = formats.get(&id).copied().or_else(|| BUILTIN.iter().find(|(i, _)| *i == id).map(|(_, c)| *c)).filter(|c| !c.eq_ignore_ascii_case("general")).unwrap_or("").into();
        // Entry 0 that is plain is the default style; any other entry is kept as it is.
        if !(out.is_empty() && s == Style::default()) {
            s.xf = Some(out.len() as u32);
        }
        out.push(s);
    }
    if out.is_empty() {
        out.push(Style::default());
    }
    out
}

const SKELETON_STYLES: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><styleSheet xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\"><fonts count=\"1\"><font><sz val=\"11\"/><name val=\"Calibri\"/></font></fonts><fills count=\"2\"><fill><patternFill patternType=\"none\"/></fill><fill><patternFill patternType=\"gray125\"/></fill></fills><borders count=\"1\"><border><left/><right/><top/><bottom/><diagonal/></border></borders><cellStyleXfs count=\"1\"><xf numFmtId=\"0\" fontId=\"0\" fillId=\"0\" borderId=\"0\"/></cellStyleXfs><cellXfs count=\"1\"><xf numFmtId=\"0\" fontId=\"0\" fillId=\"0\" borderId=\"0\" xfId=\"0\"/></cellXfs><cellStyles count=\"1\"><cellStyle name=\"Normal\" xfId=\"0\" builtinId=\"0\"/></cellStyles></styleSheet>";

/// Hands out `cellXfs` indices; styles that are not in the file yet are appended to it.
struct StyleWriter<'a> {
    root: El,
    pack: &'a Pack,
    added: HashMap<Style, u32>,
    pieces: HashMap<String, u32>,
    default_font: (String, u16),
    dirty: bool,
    /// Texts the file does not have yet, in the order they were met.
    new_text: Vec<Arc<String>>,
    new_ids: HashMap<Arc<String>, u32>,
    text_ids: HashMap<usize, u32>,
    /// The `<drawing r:id>` a sheet being written gets (it had no drawing and now has charts).
    drawing_rid: Option<String>,
}

impl<'a> StyleWriter<'a> {
    fn new(root: El, pack: &'a Pack) -> Self {
        let default_font = default_font(&root);
        StyleWriter { root, pack, added: HashMap::new(), pieces: HashMap::new(), default_font, dirty: false, new_text: vec![], new_ids: HashMap::new(), text_ids: HashMap::new(), drawing_rid: None }
    }

    /// Appends `x` to the section `tag` (made if missing) and returns its index; identical
    /// pieces share one.
    fn push(&mut self, tag: &str, x: El) -> u32 {
        let key = format!("{tag}:{}", x.to_xml());
        if let Some(&i) = self.pieces.get(&key) {
            return i;
        }
        if self.root.child(tag).is_none() {
            let at = match tag {
                "numFmts" => 0,
                "dxfs" => self.root.kids.iter().position(|n| matches!(n, Node::El(e) if matches!(e.tag(), "tableStyles" | "colors" | "extLst"))).unwrap_or(self.root.kids.len()),
                _ => self.root.kids.len().min(3),
            };
            self.root.kids.insert(at, Node::El(el(tag, &[("count", "0")], vec![])));
        }
        let sec = child_mut(&mut self.root, tag).unwrap();
        let i = sec.els().count() as u32;
        sec.kids.push(Node::El(x));
        let n = (i + 1).to_string();
        match sec.attrs.iter_mut().find(|(k, _)| k == "count") {
            Some(a) => a.1 = n,
            None => sec.attrs.push(("count".into(), n)),
        }
        self.pieces.insert(key, i);
        self.dirty = true;
        i
    }

    /// The `dxfs` entry for a conditional format, added when the file has none like it.
    fn dxf_id(&mut self, d: &Dxf) -> u32 {
        match self.pack.dxfs.iter().position(|x| x == d) {
            Some(i) => i as u32,
            None => self.push("dxfs", cf::dxf_el(d)),
        }
    }

    /// The shared-strings index of a text; a text the file lacks is appended.
    fn text_id(&mut self, t: &Arc<String>) -> u32 {
        let key = Arc::as_ptr(t) as usize;
        if let Some(&i) = self.text_ids.get(&key) {
            return i;
        }
        let i = match self.pack.sst.get(t).or_else(|| self.new_ids.get(t)) {
            Some(&i) => i,
            None => {
                self.new_text.push(t.clone());
                let i = self.pack.sst_len + self.new_text.len() as u32 - 1;
                self.new_ids.insert(t.clone(), i);
                i
            }
        };
        self.text_ids.insert(key, i);
        i
    }

    fn color(c: u32) -> El {
        el("color", &[("rgb", &format!("FF{c:06X}"))], vec![])
    }

    fn xf_for(&mut self, orig: &Style) -> u32 {
        let n = &Style { xf: None, ..orig.clone() };
        // Unchanged since it was read: the file's own entry, theme colours and all.
        if let Some(i) = orig.xf.filter(|&i| self.pack.xfs.get(i as usize) == Some(n)) {
            return i;
        }
        if let Some(i) = self.pack.by_style.get(n).or_else(|| self.added.get(n)) {
            return *i;
        }
        let mut f = vec![];
        for (on, tag) in [(n.bold, "b"), (n.italic, "i"), (n.strike, "strike"), (n.underline, "u")] {
            if on {
                f.push(el(tag, &[], vec![]));
            }
        }
        let size = if n.size == 0 { self.default_font.1 } else { n.size };
        f.push(el("sz", &[("val", &(size as f64 / 10.0).to_string())], vec![]));
        f.push(match n.color {
            Some(c) => Self::color(c),
            None => el("color", &[("theme", "1")], vec![]),
        });
        f.push(el("name", &[("val", n.font.as_deref().unwrap_or(&self.default_font.0))], vec![]));
        let font = self.push("fonts", el("font", &[], f));
        let fill = match n.fill {
            Some(c) => self.push("fills", el("fill", &[], vec![el("patternFill", &[("patternType", "solid")], vec![el("fgColor", &[("rgb", &format!("FF{c:06X}"))], vec![]), el("bgColor", &[("indexed", "64")], vec![])])])),
            None => 0,
        };
        let border = if n.borders.iter().any(|b| b.style != 0) {
            let mut sides: Vec<El> = [0, 2, 1, 3]
                .into_iter()
                .map(|i| {
                    let b = n.borders[i];
                    if b.style == 0 {
                        el(SIDES[i], &[], vec![])
                    } else {
                        let c = if b.color != 0 { Self::color(b.color) } else { el("color", &[("auto", "1")], vec![]) };
                        el(SIDES[i], &[("style", BORDER_NAMES[b.style as usize % 7])], vec![c])
                    }
                })
                .collect();
            sides.push(el("diagonal", &[], vec![]));
            self.push("borders", el("border", &[], sides))
        } else {
            0
        };
        let numfmt = if n.numfmt.is_empty() {
            0
        } else if let Some((i, _)) = BUILTIN.iter().find(|(_, c)| *c == &*n.numfmt) {
            *i
        } else {
            let next = self.root.child("numFmts").and_then(|e| e.children("numFmt").filter_map(|f| f.attr("numFmtId")?.parse::<u32>().ok()).max()).map_or(164, |m| m.max(163) + 1);
            let before = self.root.child("numFmts").map_or(0, |e| e.els().count());
            let idx = self.push("numFmts", el("numFmt", &[("numFmtId", &next.to_string()), ("formatCode", &n.numfmt)], vec![]));
            if self.root.child("numFmts").map_or(0, |e| e.els().count()) == before {
                // The same code was added earlier: its id is the one that element carries.
                self.root.child("numFmts").and_then(|e| e.els().nth(idx as usize)).and_then(|e| e.attr("numFmtId")?.parse().ok()).unwrap_or(next)
            } else {
                next
            }
        };
        let mut a = vec![];
        if n.halign != HAlign::General {
            a.push(("horizontal", match n.halign { HAlign::Left => "left", HAlign::Center => "center", _ => "right" }));
        }
        if n.wrap {
            a.push(("wrapText", "1"));
        }
        let kids = if a.is_empty() { vec![] } else { vec![el("alignment", &a, vec![])] };
        let (nf, fo, fi, bo) = (numfmt.to_string(), font.to_string(), fill.to_string(), border.to_string());
        let mut at = vec![("numFmtId", nf.as_str()), ("fontId", &fo), ("fillId", &fi), ("borderId", &bo), ("xfId", "0"), ("applyNumberFormat", "1"), ("applyFont", "1"), ("applyFill", "1"), ("applyBorder", "1")];
        if !a.is_empty() {
            at.push(("applyAlignment", "1"));
        }
        let xf = self.push("cellXfs", el("xf", &at, kids));
        self.added.insert(n.clone(), xf);
        xf
    }
}

// ---- formulas: a shared formula is stored once, in its first cell ----

/// The formula `src`, copied `dr` rows and `dc` columns away: relative references move.
pub(crate) fn shift_formula(src: &str, dr: i64, dc: i64) -> String {
    let Ok(toks) = crate::formula::lexer::lex(src) else { return src.to_string() };
    let mut out = String::new();
    for (i, t) in toks.iter().enumerate() {
        match t {
            Tok::Word(w) if !matches!(toks.get(i + 1), Some(Tok::LParen)) => match cell_ref(w) {
                Some((p, ac, ar)) => {
                    let (c, r) = (p.col as i64 + if ac { 0 } else { dc }, p.row as i64 + if ar { 0 } else { dr });
                    if c < 0 || r < 0 || c >= crate::model::MAX_COLS as i64 || r >= crate::model::MAX_ROWS as i64 {
                        out.push_str("#REF!");
                    } else {
                        out.push_str(&format!("{}{}{}{}", if ac { "$" } else { "" }, col_name(c as u32), if ar { "$" } else { "" }, r + 1));
                    }
                }
                None => out.push_str(w),
            },
            Tok::Word(w) => out.push_str(w),
            Tok::Num(n) => out.push_str(&crate::numfmt::num_to_text(*n)),
            Tok::Str(s) => out.push_str(&format!("\"{}\"", s.replace('"', "\"\""))),
            Tok::Quoted(w) => out.push_str(&format!("'{}'", w.replace('\'', "''"))),
            Tok::Err(e) => out.push_str(e.as_str()),
            Tok::Op(o) => out.push_str(o),
            Tok::Pct => out.push('%'),
            Tok::LParen => out.push('('),
            Tok::RParen => out.push(')'),
            Tok::LBrace => out.push('{'),
            Tok::RBrace => out.push('}'),
            Tok::Comma => out.push(','),
            Tok::Semi => out.push(';'),
            Tok::Colon => out.push(':'),
            Tok::Bang => out.push('!'),
        }
    }
    out
}

// ---- reading ----

fn ref_text(r: &BytesRef) -> String {
    match r.resolve_char_ref() {
        Ok(Some(c)) => c.to_string(),
        _ => match &**r {
            "amp" => "&".into(),
            "lt" => "<".into(),
            "gt" => ">".into(),
            "quot" => "\"".into(),
            "apos" => "'".into(),
            _ => String::new(),
        },
    }
}

/// The text of every `<si>`, in order (runs joined, phonetic text left out).
fn parse_shared_strings(r: impl BufRead) -> Result<Vec<Arc<String>>, String> {
    let mut rd = Reader::from_reader(r);
    let (mut buf, mut out) = (Vec::new(), Vec::new());
    let (mut cur, mut in_t, mut phonetic, mut total) = (String::new(), false, 0usize, 0usize);
    loop {
        match rd.read_event_into(&mut buf).map_err(|e| format!("sharedStrings: {e}"))? {
            Event::Start(e) => match local(e.name().into_inner()) {
                b"si" => cur.clear(),
                b"rPh" => phonetic += 1,
                b"t" if phonetic == 0 => in_t = true,
                _ => {}
            },
            Event::Empty(e) if local(e.name().into_inner()) == b"si" => out.push(Arc::new(String::new())),
            Event::End(e) => match local(e.name().into_inner()) {
                b"si" => {
                    total += cur.len();
                    if total > MAX_STRING_CHARS {
                        return Err("the shared strings are too large".into());
                    }
                    out.push(Arc::new(std::mem::take(&mut cur)));
                }
                b"rPh" => phonetic = phonetic.saturating_sub(1),
                b"t" => in_t = false,
                _ => {}
            },
            Event::Text(t) if in_t => cur.push_str(&t.to_string()),
            Event::CData(t) if in_t => cur.push_str(&t),
            Event::GeneralRef(g) if in_t => cur.push_str(&ref_text(&g)),
            Event::Eof => break,
            _ => {}
        }
        buf.clear();
        if total + cur.len() > MAX_STRING_CHARS {
            return Err("the shared strings are too large".into());
        }
    }
    Ok(out)
}

#[derive(Default)]
struct Parsed {
    cells: Vec<FileCell>,
    cols: Vec<(u32, f64)>,
    col_attrs: BTreeMap<u32, Vec<(String, String)>>,
    merges: Vec<Range>,
    rows: BTreeMap<u32, Vec<(String, String)>>,
    freeze: (u32, u32),
    filter: Option<AutoFilter>,
    cf: Vec<cf::Block>,
}

fn value_of(t: &str, v: &str, is: &str, shared: &[Arc<String>]) -> Value {
    match t {
        "s" => v.trim().parse::<usize>().ok().and_then(|i| shared.get(i)).map_or(Value::Empty, |s| Value::Text(s.clone())),
        "str" | "d" => Value::text(v),
        "inlineStr" => Value::text(is),
        "b" => Value::Bool(v.trim() == "1" || v.trim().eq_ignore_ascii_case("true")),
        "e" => Value::Err(ErrKind::parse(v.trim()).unwrap_or(ErrKind::Value)),
        _ => match v.trim().parse::<f64>() {
            Ok(n) if n.is_finite() => Value::Num(n),
            _ => Value::Empty,
        },
    }
}

#[derive(PartialEq, Clone, Copy)]
enum Field {
    None,
    V,
    F,
    T,
}

fn parse_sheet(r: impl BufRead, shared: &[Arc<String>], styles: &[Style], dxfs: &[Dxf]) -> Result<Parsed, String> {
    let mut rd = Reader::from_reader(r);
    let (mut buf, mut out) = (Vec::new(), Parsed::default());
    let mut field = Field::None;
    // The cell being read: position, type, style; then its <v>, <f> and inline text.
    let mut cell: Option<(Pos, String, usize)> = None;
    let (mut v, mut f, mut is) = (String::new(), String::new(), String::new());
    let (mut f_type, mut f_si, mut f_has) = (String::new(), None::<u32>, false);
    let (mut in_is, mut phonetic) = (false, 0usize);
    let mut masters: HashMap<u32, (Pos, String)> = HashMap::new();
    let (mut row, mut next_col) = (0u32, 0u32);
    macro_rules! finish {
        () => {{
            if let Some((pos, t, s)) = cell.take() {
                let mut formula = None;
                if f_has {
                    if !f.trim().is_empty() {
                        if f_type == "shared" {
                            if let Some(si) = f_si {
                                masters.insert(si, (pos, f.trim().to_string()));
                            }
                        }
                        formula = Some(f.trim().trim_start_matches('=').to_string());
                    } else if f_type == "shared" {
                        if let Some((mp, mf)) = f_si.and_then(|si| masters.get(&si)) {
                            formula = Some(shift_formula(mf, pos.row as i64 - mp.row as i64, pos.col as i64 - mp.col as i64));
                        }
                    }
                }
                let style = styles.get(s).cloned().unwrap_or_default();
                out.cells.push(FileCell { pos, value: value_of(&t, &v, &is, shared), formula, style });
            }
            v.clear();
            f.clear();
            is.clear();
        }};
    }
    loop {
        let ev = rd.read_event_into(&mut buf).map_err(|e| format!("sheet: {e}"))?;
        match &ev {
            Event::Start(e) | Event::Empty(e) => {
                let empty = matches!(ev, Event::Empty(_));
                let a = attrs(e);
                match local(e.name().into_inner()) {
                    b"row" => {
                        row = attr(&a, "r").and_then(|r| r.parse::<u32>().ok()).map_or(row + 1, |r| r.max(1));
                        next_col = 0;
                        out.rows.insert(row - 1, a.into_iter().filter(|(k, _)| !matches!(k.as_str(), "r" | "spans")).collect());
                    }
                    b"c" => {
                        let p = attr(&a, "r").and_then(Pos::parse).unwrap_or(Pos::new(row.max(1) - 1, next_col));
                        next_col = p.col + 1;
                        cell = Some((p, attr(&a, "t").unwrap_or("n").to_string(), attr(&a, "s").and_then(|s| s.parse().ok()).unwrap_or(0)));
                        (f_type, f_si, f_has) = (String::new(), None, false);
                        if empty {
                            finish!();
                        }
                    }
                    b"f" if cell.is_some() => {
                        f_has = true;
                        f_type = attr(&a, "t").unwrap_or("").to_string();
                        f_si = attr(&a, "si").and_then(|s| s.parse().ok());
                        f.clear();
                        if !empty {
                            field = Field::F;
                        }
                    }
                    b"v" if cell.is_some() && !empty => field = Field::V,
                    b"is" if cell.is_some() => in_is = !empty,
                    b"rPh" => phonetic += usize::from(!empty),
                    b"t" if in_is && phonetic == 0 && !empty => field = Field::T,
                    b"col" => {
                        let n = |k: &str| attr(&a, k).and_then(|v| v.parse::<u32>().ok());
                        if let (Some(min), Some(max)) = (n("min"), n("max")) {
                            let hidden = matches!(attr(&a, "hidden"), Some("1" | "true"));
                            let w = attr(&a, "width").and_then(|w| w.parse::<f64>().ok()).filter(|w| *w > 0.0);
                            let px = if hidden { Some(0.0) } else { w.map(col_px).filter(|px| (px - 64.0).abs() >= 0.5) };
                            // What the model does not hold stays with the column.
                            let kept: Vec<(String, String)> = a.iter().filter(|(k, _)| !matches!(k.as_str(), "min" | "max" | "hidden") && !(px.is_some() && matches!(k.as_str(), "width" | "customWidth"))).cloned().collect();
                            // A hostile file can claim 16k columns per element: that is all of them.
                            for c in min.max(1)..=max.min(crate::model::MAX_COLS) {
                                if let Some(px) = px {
                                    out.cols.push((c - 1, px));
                                }
                                if !kept.is_empty() {
                                    out.col_attrs.insert(c - 1, kept.clone());
                                }
                            }
                        }
                    }
                    b"conditionalFormatting" => {
                        let el = capture(&mut rd, &ev)?;
                        out.cf.extend(cf::parse_block(&el, dxfs));
                    }
                    b"autoFilter" => {
                        let el = capture(&mut rd, &ev)?;
                        out.filter = parse_filter(&el);
                    }
                    b"mergeCell" => out.merges.extend(attr(&a, "ref").and_then(Range::parse)),
                    b"pane" if attr(&a, "state").is_some_and(|s| s.starts_with("frozen")) => {
                        let n = |k: &str| attr(&a, k).and_then(|v| v.parse::<f64>().ok()).map_or(0, |v| v as u32);
                        out.freeze = (n("ySplit"), n("xSplit"));
                    }
                    _ => {}
                }
            }
            Event::End(e) => match local(e.name().into_inner()) {
                b"c" => finish!(),
                b"f" | b"v" | b"t" => field = Field::None,
                b"is" => in_is = false,
                b"rPh" => phonetic = phonetic.saturating_sub(1),
                _ => {}
            },
            Event::Text(t) => {
                let t = t.to_string();
                match field {
                    Field::V => v.push_str(&t),
                    Field::F => f.push_str(&t),
                    Field::T => is.push_str(&t),
                    Field::None => {}
                }
            }
            Event::CData(t) => match field {
                Field::V => v.push_str(t),
                Field::F => f.push_str(t),
                Field::T => is.push_str(t),
                Field::None => {}
            },
            Event::GeneralRef(g) => {
                let s = ref_text(g);
                match field {
                    Field::V => v.push_str(&s),
                    Field::F => f.push_str(&s),
                    Field::T => is.push_str(&s),
                    Field::None => {}
                }
            }
            Event::Eof => break,
            _ => {}
        }
        buf.clear();
    }
    out.cols.sort_by_key(|c| c.0);
    out.cols.dedup_by_key(|c| c.0);
    Ok(out)
}

/// An element and everything inside it, as a tree (for the few parts we edit as trees).
fn capture<R: BufRead>(rd: &mut Reader<R>, first: &Event) -> Result<El, String> {
    let mut w = Writer::new(Vec::new());
    w.write_event(first.clone()).map_err(|e| e.to_string())?;
    if matches!(first, Event::Start(_)) {
        let (mut depth, mut buf) = (1usize, Vec::new());
        while depth > 0 {
            let ev = rd.read_event_into(&mut buf).map_err(|e| e.to_string())?;
            match &ev {
                Event::Start(_) => depth += 1,
                Event::End(_) => depth -= 1,
                Event::Eof => break,
                _ => {}
            }
            w.write_event(ev).map_err(|e| e.to_string())?;
            buf.clear();
        }
    }
    xml::parse(&w.into_inner())
}

fn parse_filter(el: &El) -> Option<AutoFilter> {
    let range = Range::parse(el.attr("ref")?)?;
    let mut f = AutoFilter::new(range);
    for fc in el.children("filterColumn") {
        let Some(col) = fc.attr("colId").and_then(|c| c.parse::<u32>().ok()).map(|c| range.a.col + c) else { continue };
        let rule = if let Some(x) = fc.child("filters").filter(|x| x.attr("blank").is_none() && x.child("dateGroupItem").is_none()) {
            Rule::Values(x.children("filter").filter_map(|v| v.attr("val").map(String::from)).collect())
        } else if let Some(c) = fc.child("customFilters").filter(|c| c.children("customFilter").count() == 1) {
            let cf = c.child("customFilter").unwrap();
            let val = cf.attr("val").unwrap_or("");
            match cf.attr("operator").unwrap_or("equal") {
                "greaterThan" => val.parse().map_or(Rule::Other(fc.to_xml()), Rule::Greater),
                "lessThan" => val.parse().map_or(Rule::Other(fc.to_xml()), Rule::Less),
                "equal" if val.len() > 2 && val.starts_with('*') && val.ends_with('*') => Rule::Contains(val[1..val.len() - 1].to_string()),
                _ => Rule::Other(fc.to_xml()),
            }
        } else {
            Rule::Other(fc.to_xml())
        };
        f.rules.insert(col, rule);
    }
    Some(f)
}

fn filter_el(f: &AutoFilter) -> El {
    let range = format!("{}:{}", f.range.a.a1(), f.range.b.a1());
    let mut root = el("autoFilter", &[("ref", &range)], vec![]);
    for (col, rule) in &f.rules {
        let id = (col - f.range.a.col).to_string();
        let custom = |op: &str, val: &str| el("filterColumn", &[("colId", &id)], vec![el("customFilters", &[], vec![el("customFilter", &[("operator", op), ("val", val)], vec![])])]);
        let fc = match rule {
            Rule::Values(v) => el("filterColumn", &[("colId", &id)], vec![el("filters", &[], v.iter().map(|x| el("filter", &[("val", x)], vec![])).collect())]),
            Rule::Contains(t) => custom("equal", &format!("*{t}*")),
            Rule::Greater(n) => custom("greaterThan", &n.to_string()),
            Rule::Less(n) => custom("lessThan", &n.to_string()),
            Rule::Other(x) => match xml::parse(x.as_bytes()) {
                Ok(e) => e,
                Err(_) => continue,
            },
        };
        root.kids.push(Node::El(fc));
    }
    root
}

/// Sets the frozen pane of a `<sheetViews>` element (and drops selections of the old panes).
fn set_pane(views: &mut El, freeze: (u32, u32)) {
    let Some(view) = child_mut(views, "sheetView") else { return };
    // A split that is not frozen is not modelled: leave it as it is unless a freeze replaces it.
    let split = view.child("pane").is_some_and(|p| !p.attr("state").is_some_and(|s| s.starts_with("frozen")));
    if split && freeze == (0, 0) {
        return;
    }
    view.kids.retain(|n| !matches!(n, Node::El(e) if e.tag() == "pane" || (e.tag() == "selection" && e.attr("pane").is_some())));
    if freeze != (0, 0) {
        let (rows, cols) = (freeze.0.to_string(), freeze.1.to_string());
        let top_left = Pos::new(freeze.0, freeze.1).a1();
        let mut at: Vec<(&str, &str)> = vec![];
        if freeze.1 > 0 {
            at.push(("xSplit", &cols));
        }
        if freeze.0 > 0 {
            at.push(("ySplit", &rows));
        }
        at.push(("topLeftCell", &top_left));
        at.push(("activePane", match (freeze.0 > 0, freeze.1 > 0) { (true, true) => "bottomRight", (true, false) => "bottomLeft", _ => "topRight" }));
        at.push(("state", "frozen"));
        view.kids.insert(0, Node::El(el("pane", &at, vec![])));
    }
}

/// Explicit row heights out of the row attributes read.
fn row_heights(rows: &BTreeMap<u32, Vec<(String, String)>>) -> Vec<(u32, f64)> {
    rows.iter()
        .filter_map(|(r, a)| {
            if matches!(attr(a, "hidden"), Some("1" | "true")) {
                return Some((*r, 0.0));
            }
            let custom = matches!(attr(a, "customHeight"), Some("1" | "true"));
            let h = attr(a, "ht").and_then(|h| h.parse::<f64>().ok())?;
            (custom && (h - 15.0).abs() > 0.01).then(|| (*r, row_px(h)))
        })
        .collect()
}

/// The charts a sheet's drawing places, and the drawing's part name. Anchors of other kinds
/// (pictures, shapes, one-cell charts) stay in the file untouched and are not shown.
fn read_charts(z: &mut Archive, sheet_part: &str) -> (Option<String>, Vec<Chart>) {
    let Ok(rels) = part_tree(z, &rels_of(sheet_part)) else { return (None, vec![]) };
    let Some(drawing) = rels.children("Relationship").find(|r| r.attr("Type").is_some_and(|t| t.ends_with("/drawing"))).and_then(|r| r.attr("Target")).map(|t| resolve(dir_of(sheet_part), t)) else { return (None, vec![]) };
    let Ok(dx) = part_tree(z, &drawing) else { return (Some(drawing), vec![]) };
    let drels = part_tree(z, &rels_of(&drawing)).ok();
    let mut out = vec![];
    for a in dx.children("twoCellAnchor").take(200) {
        let pt = |t: &str| {
            let f = a.child(t)?;
            Some(Pos::new(f.child("row")?.text().trim().parse().ok()?, f.child("col")?.text().trim().parse().ok()?))
        };
        let (Some(from), Some(to)) = (pt("from"), pt("to")) else { continue };
        let Some(id) = a.find("chart").and_then(|c| c.attr("id")) else { continue };
        let Some(target) = drels.as_ref().and_then(|r| r.children("Relationship").find(|x| x.attr("Id") == Some(id))).and_then(|x| x.attr("Target")).map(|t| resolve(dir_of(&drawing), t)) else { continue };
        let Ok(cx) = part_tree(z, &target) else { continue };
        if let Some(c) = chart::parse_part(&cx, from, to, &target) {
            out.push(c);
        }
    }
    (Some(drawing), out)
}

fn load(bytes: Vec<u8>) -> Result<(Pack, Workbook), String> {
    let mut z = open_zip(&bytes)?;
    let root_rels = part_tree(&mut z, "_rels/.rels").ok();
    let workbook = root_rels
        .as_ref()
        .and_then(|r| r.children("Relationship").find(|x| x.attr("Type").is_some_and(|t| t.ends_with("/officeDocument"))).and_then(|x| x.attr("Target")).map(|t| resolve("", t)))
        .unwrap_or_else(|| "xl/workbook.xml".into());
    let wbx = part_tree(&mut z, &workbook)?;
    let workbook_rels = rels_of(&workbook);
    let rels = part_tree(&mut z, &workbook_rels).unwrap_or_else(|_| el("Relationships", &[], vec![]));
    let dir = dir_of(&workbook).to_string();
    let target_of = |id: &str| rels.children("Relationship").find(|r| r.attr("Id") == Some(id)).and_then(|r| r.attr("Target")).map(|t| resolve(&dir, t));
    let by_type = |ty: &str| rels.children("Relationship").find(|r| r.attr("Type").is_some_and(|t| t.ends_with(ty))).and_then(|r| r.attr("Target")).map(|t| resolve(&dir, t));

    let sst_part = by_type("/sharedStrings").filter(|p| names(&z).contains(p));
    let shared = match &sst_part {
        Some(p) => {
            let f = z.by_name(p).map_err(|e| format!("{p}: {e}"))?;
            parse_shared_strings(BufReader::new(f))?
        }
        None => vec![],
    };
    let mut sst: HashMap<Arc<String>, u32> = HashMap::new();
    for (i, t) in shared.iter().enumerate() {
        sst.entry(t.clone()).or_insert(i as u32);
    }
    let styles_part = by_type("/styles").filter(|p| names(&z).contains(p));
    let (styles, dxfs) = match &styles_part {
        Some(p) => {
            let root = part_tree(&mut z, p)?;
            (parse_styles(&root), cf::parse_dxfs(&root))
        }
        None => (vec![Style::default()], vec![]),
    };
    let xfs: Vec<Style> = styles.iter().map(|s| Style { xf: None, ..s.clone() }).collect();
    let mut by_style: HashMap<Style, u32> = HashMap::new();
    for (i, s) in xfs.iter().enumerate() {
        by_style.entry(s.clone()).or_insert(i as u32);
    }

    let mut wb = Workbook::new();
    wb.sheets.clear();
    let mut infos = vec![];
    for s in wbx.child("sheets").into_iter().flat_map(|s| s.children("sheet")) {
        let (Some(name), Some(id)) = (s.attr("name"), s.attr("id")) else { continue };
        let Some(part) = target_of(id) else { continue };
        if !names(&z).contains(&part) {
            continue;
        }
        let f = z.by_name(&part).map_err(|e| format!("{part}: {e}"))?;
        let parsed = parse_sheet(BufReader::new(f), &shared, &styles, &dxfs).map_err(|e| format!("{name}: {e}"))?;
        let mut sheet = Sheet::new(name);
        fill(&mut wb, &mut sheet, parsed.cells);
        for (c, px) in &parsed.cols {
            sheet.cols.set(*c, Some(*px));
        }
        for (r, px) in row_heights(&parsed.rows) {
            sheet.rows.set(r, Some(px));
        }
        sheet.merges = parsed.merges.clone();
        sheet.freeze = parsed.freeze;
        sheet.filter = parsed.filter.clone();
        sheet.cf = parsed.cf;
        let (drawing, charts) = read_charts(&mut z, &part);
        sheet.charts = charts;
        infos.push(SheetInfo { drawing, name: name.to_string(), part, hash: hash_sheet(&sheet), cols: parsed.cols, col_attrs: parsed.col_attrs, merges: parsed.merges, freeze: parsed.freeze, filter: parsed.filter, cf_key: format!("{:?}", sheet.cf), row_attrs: parsed.rows });
        wb.sheets.push(sheet);
    }
    let mut names = HashMap::new();
    for n in wbx.child("definedNames").into_iter().flat_map(|d| d.children("definedName")) {
        if let Some(name) = n.attr("name").filter(|x| n.attr("localSheetId").is_none() && !x.starts_with("_xlnm")) {
            names.insert(name.to_uppercase(), n.text());
        }
    }
    wb.names = names.clone();
    if wb.sheets.is_empty() && !infos.is_empty() {
        wb.sheets.push(Sheet::new("Sheet1"));
    }
    chart::refresh_all(&mut wb);
    Ok((Pack { bytes, workbook, workbook_rels, styles_part, xfs, dxfs, sst_part, sst, sst_len: shared.len() as u32, sheets: infos, by_style, names }, wb))
}

/// Opens an .xlsx or .xlsm; a damaged file is an error, never a panic.
pub fn read(bytes: &[u8]) -> Result<Workbook, String> {
    let (pack, mut wb) = std::panic::catch_unwind(|| load(bytes.to_vec())).unwrap_or_else(|_| Err("the file could not be read (internal error)".into()))?;
    if wb.sheets.is_empty() {
        return Err("the file has no sheets".into());
    }
    wb.carrier = Some(Carrier(Arc::new(pack)));
    Ok(wb)
}

// ---- writing ----

fn value_xml(v: &Value, formula: bool) -> (&'static str, String) {
    match v {
        Value::Num(n) => ("", format!("<v>{n}</v>")),
        Value::Bool(b) => (" t=\"b\"", format!("<v>{}</v>", u8::from(*b))),
        Value::Err(e) => (" t=\"e\"", format!("<v>{}</v>", if *e == ErrKind::Circ { "#VALUE!" } else { e.as_str() })),
        Value::Text(t) if formula => (" t=\"str\"", format!("<v>{}</v>", esc(t))),
        Value::Text(_) => ("", String::new()),
        Value::Empty => ("", String::new()),
    }
}

fn sheet_data(s: &Sheet, wb: &Workbook, info: Option<&SheetInfo>, sw: &mut StyleWriter) -> String {
    let mut out = String::from("<sheetData>");
    let mut all: std::collections::BTreeSet<u32> = s.iter().map(|(p, _)| p.row).collect();
    all.extend(s.rows.overrides().map(|(r, _)| r));
    let mut cells = s.iter().peekable();
    for r in all {
        out.push_str(&format!("<row r=\"{}\"", r + 1));
        for (k, v) in info.and_then(|i| i.row_attrs.get(&r)).into_iter().flatten() {
            if !matches!(k.as_str(), "ht" | "customHeight" | "hidden") {
                out.push_str(&format!(" {k}=\"{}\"", esc(v)));
            }
        }
        match s.rows.custom(r) {
            Some(h) if h == 0.0 => out.push_str(" hidden=\"1\""),
            Some(h) => out.push_str(&format!(" ht=\"{}\" customHeight=\"1\"", px_row(h))),
            None => {}
        }
        out.push('>');
        while cells.peek().is_some_and(|(p, _)| p.row <= r) {
            let (p, c) = cells.next().unwrap();
            let f = s.formula(p);
            let (t, v) = match (&c.value, f.is_some()) {
                (Value::Text(x), false) => (" t=\"s\"", format!("<v>{}</v>", sw.text_id(x))),
                (v, formula) => value_xml(v, formula),
            };
            let xf = if c.style == 0 { 0 } else { sw.xf_for(wb.styles.get(c.style)) };
            out.push_str(&format!("<c r=\"{}\"", p.a1()));
            if xf != 0 {
                out.push_str(&format!(" s=\"{xf}\""));
            }
            out.push_str(t);
            let f = f.map(|f| format!("<f>{}</f>", esc(&f.src))).unwrap_or_default();
            if f.is_empty() && v.is_empty() {
                out.push_str("/>");
            } else {
                out.push_str(&format!(">{f}{v}</c>"));
            }
        }
        out.push_str("</row>");
    }
    out.push_str("</sheetData>");
    out
}

fn cols_xml(s: &Sheet, kept: Option<&BTreeMap<u32, Vec<(String, String)>>>) -> String {
    let widths: BTreeMap<u32, f64> = s.cols.overrides().collect();
    let mut idx: Vec<u32> = widths.keys().copied().collect();
    if let Some(k) = kept {
        idx.extend(k.keys().copied());
    }
    idx.sort_unstable();
    idx.dedup();
    if idx.is_empty() {
        return String::new();
    }
    let mut out = String::from("<cols>");
    for i in idx {
        out.push_str(&format!("<col min=\"{0}\" max=\"{0}\"", i + 1));
        let mut kept_attrs = kept.and_then(|k| k.get(&i)).cloned().unwrap_or_default();
        match widths.get(&i) {
            Some(&w) if w == 0.0 => {
                kept_attrs.retain(|(k, _)| !matches!(k.as_str(), "width" | "customWidth"));
                out.push_str(" width=\"8.43\" hidden=\"1\" customWidth=\"1\"");
            }
            Some(&w) => {
                kept_attrs.retain(|(k, _)| !matches!(k.as_str(), "width" | "customWidth"));
                out.push_str(&format!(" width=\"{}\" customWidth=\"1\"", px_col(w)));
            }
            None => {}
        }
        for (k, v) in kept_attrs {
            out.push_str(&format!(" {k}=\"{}\"", esc(&v)));
        }
        out.push_str("/>");
    }
    out.push_str("</cols>");
    out
}

fn merges_xml(s: &Sheet) -> String {
    if s.merges.is_empty() {
        return String::new();
    }
    let mut out = format!("<mergeCells count=\"{}\">", s.merges.len());
    for m in &s.merges {
        out.push_str(&format!("<mergeCell ref=\"{}:{}\"/>", m.a.a1(), m.b.a1()));
    }
    out.push_str("</mergeCells>");
    out
}

/// The children of `<worksheet>` the schema puts after `<mergeCells>`.
const AFTER_MERGE: [&[u8]; 20] = [
    b"phoneticPr", b"conditionalFormatting", b"dataValidations", b"hyperlinks", b"printOptions", b"pageMargins", b"pageSetup", b"headerFooter", b"rowBreaks", b"colBreaks", b"customProperties", b"cellWatches", b"ignoredErrors", b"smartTags", b"drawing", b"legacyDrawing", b"legacyDrawingHF", b"picture", b"tableParts", b"extLst",
];

/// The children of `<worksheet>` the schema puts after `<conditionalFormatting>`.
const AFTER_CF: [&[u8]; 16] = [
    b"dataValidations", b"hyperlinks", b"printOptions", b"pageMargins", b"pageSetup", b"headerFooter", b"rowBreaks", b"colBreaks", b"customProperties", b"cellWatches", b"ignoredErrors", b"smartTags", b"drawing", b"legacyDrawing", b"legacyDrawingHF", b"tableParts",
];

/// The children of `<worksheet>` the schema puts after `<drawing>`.
const AFTER_DRAWING: [&[u8]; 8] = [b"legacyDrawing", b"legacyDrawingHF", b"picture", b"oleObjects", b"controls", b"webPublishItems", b"tableParts", b"extLst"];

/// `orig` (a sheet's XML) with sheetData regenerated from the model, and cols and mergeCells
/// when they changed; everything else passes through event by event.
fn regen(orig: &[u8], s: &Sheet, wb: &Workbook, info: Option<&SheetInfo>, sw: &mut StyleWriter, force: bool) -> Result<Vec<u8>, String> {
    let cols_changed = force || info.is_none_or(|i| i.cols != s.cols.overrides().collect::<Vec<_>>());
    let merges_changed = force || info.is_none_or(|i| i.merges != s.merges);
    let freeze_changed = force || info.is_none_or(|i| i.freeze != s.freeze);
    let filter_changed = force || info.is_none_or(|i| filter_key(&i.filter) != filter_key(&s.filter));
    let cf_changed = force || info.is_none_or(|i| i.cf_key != format!("{:?}", s.cf));
    let mut cf_pending = cf_changed;
    let drawing_xml = sw.drawing_rid.as_ref().map(|r| format!("<drawing xmlns:r=\"{NS_REL}\" r:id=\"{r}\"/>"));
    let mut drawing_pending = drawing_xml.is_some();
    let (mut views_pending, mut filter_pending) = (freeze_changed, filter_changed);
    let cf_xml = |s: &Sheet, sw: &mut StyleWriter| s.cf.iter().filter(|b| !b.ranges.is_empty()).map(|b| cf::block_el(b, &mut |d| sw.dxf_id(d)).to_xml()).collect::<String>();
    let filter_xml = |s: &Sheet| s.filter.as_ref().map(|f| filter_el(f).to_xml()).unwrap_or_default();
    let mut rd = Reader::from_reader(orig);
    let mut w = Writer::new(Vec::new());
    let mut buf = Vec::new();
    let (mut depth, mut skip_to) = (0usize, None::<usize>);
    let (mut cols_done, mut merges_done) = (!cols_changed, !merges_changed);
    let raw = |w: &mut Writer<Vec<u8>>, x: &str| w.get_mut().extend_from_slice(x.as_bytes());
    loop {
        let ev = rd.read_event_into(&mut buf).map_err(|e| format!("sheet: {e}"))?;
        if let Some(d) = skip_to {
            match ev {
                Event::Start(_) => depth += 1,
                Event::End(_) => {
                    depth -= 1;
                    if depth == d {
                        skip_to = None;
                    }
                }
                Event::Eof => break,
                _ => {}
            }
            buf.clear();
            continue;
        }
        match &ev {
            Event::Start(e) | Event::Empty(e) if depth == 1 => {
                let is_start = matches!(ev, Event::Start(_));
                let name = local(e.name().into_inner()).to_vec();
                let mut replace = false;
                // Parts that go before this one in the schema, when they are still to be written.
                if views_pending && matches!(name.as_slice(), b"sheetFormatPr" | b"cols" | b"sheetData") {
                    let mut v = el("sheetViews", &[], vec![el("sheetView", &[("workbookViewId", "0")], vec![])]);
                    set_pane(&mut v, s.freeze);
                    raw(&mut w, &v.to_xml());
                    views_pending = false;
                }
                if filter_pending && (matches!(name.as_slice(), b"sortState" | b"dataConsolidate" | b"customSheetViews" | b"mergeCells") || AFTER_MERGE.contains(&name.as_slice())) {
                    raw(&mut w, &filter_xml(s));
                    filter_pending = false;
                }
                if cf_changed {
                    let is_cf = name.as_slice() == b"conditionalFormatting";
                    if is_cf || (cf_pending && AFTER_CF.contains(&name.as_slice())) {
                        // Merged cells come before conditional formats in the schema.
                        if !merges_done {
                            raw(&mut w, &merges_xml(s));
                            merges_done = true;
                        }
                        if cf_pending {
                            raw(&mut w, &cf_xml(s, sw));
                            cf_pending = false;
                        }
                        replace = is_cf;
                    }
                }
                match name.as_slice() {
                    b"sheetViews" if freeze_changed => {
                        let mut v = capture(&mut rd, &ev)?;
                        set_pane(&mut v, s.freeze);
                        raw(&mut w, &v.to_xml());
                        views_pending = false;
                        buf.clear();
                        continue;
                    }
                    b"autoFilter" if filter_changed => {
                        raw(&mut w, &filter_xml(s));
                        filter_pending = false;
                        replace = true;
                    }
                    b"sheetData" => {
                        if !cols_done {
                            raw(&mut w, &cols_xml(s, info.map(|i| &i.col_attrs)));
                            cols_done = true;
                        }
                        raw(&mut w, &sheet_data(s, wb, info, sw));
                        replace = true;
                    }
                    b"cols" if !cols_done => {
                        raw(&mut w, &cols_xml(s, info.map(|i| &i.col_attrs)));
                        cols_done = true;
                        replace = true;
                    }
                    b"cols" => {}
                    b"mergeCells" if !merges_done => {
                        raw(&mut w, &merges_xml(s));
                        merges_done = true;
                        replace = true;
                    }
                    b"dimension" => {
                        raw(&mut w, &format!("<dimension ref=\"{}\"/>", s.used().map_or("A1".to_string(), |u| format!("A1:{}", u.a1()))));
                        replace = true;
                    }
                    n if AFTER_MERGE.contains(&n) && !merges_done => {
                        raw(&mut w, &merges_xml(s));
                        merges_done = true;
                    }
                    _ => {}
                }
                if drawing_pending && AFTER_DRAWING.contains(&name.as_slice()) {
                    raw(&mut w, drawing_xml.as_deref().unwrap_or_default());
                    drawing_pending = false;
                }
                if replace {
                    if is_start {
                        skip_to = Some(1);
                        depth += 1;
                    }
                } else {
                    w.write_event(ev.clone()).map_err(|e| e.to_string())?;
                    if is_start {
                        depth += 1;
                    }
                }
            }
            Event::Start(_) => {
                w.write_event(ev.clone()).map_err(|e| e.to_string())?;
                depth += 1;
            }
            Event::End(_) => {
                depth = depth.saturating_sub(1);
                if depth == 0 && filter_pending {
                    raw(&mut w, &filter_xml(s));
                    filter_pending = false;
                }
                if depth == 0 && !merges_done {
                    raw(&mut w, &merges_xml(s));
                    merges_done = true;
                }
                if depth == 0 && cf_pending {
                    raw(&mut w, &cf_xml(s, sw));
                    cf_pending = false;
                }
                if depth == 0 && drawing_pending {
                    raw(&mut w, drawing_xml.as_deref().unwrap_or_default());
                    drawing_pending = false;
                }
                w.write_event(ev.clone()).map_err(|e| e.to_string())?;
            }
            Event::Eof => break,
            _ => w.write_event(ev.clone()).map_err(|e| e.to_string())?,
        }
        buf.clear();
    }
    Ok(w.into_inner())
}

fn with_decl(root: &El) -> Vec<u8> {
    format!("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n{}", root.to_xml()).into_bytes()
}

/// A package with no sheets: where a new workbook starts.
fn skeleton() -> Result<Vec<u8>, String> {
    let d = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>";
    let parts: [(&str, String); 5] = [
        ("[Content_Types].xml", format!("{d}<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/><Override PartName=\"/xl/workbook.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml\"/><Override PartName=\"/xl/styles.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml\"/></Types>")),
        ("_rels/.rels", format!("{d}<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"xl/workbook.xml\"/></Relationships>")),
        ("xl/workbook.xml", format!("{d}<workbook xmlns=\"{NS_MAIN}\" xmlns:r=\"{NS_REL}\"><sheets/></workbook>")),
        ("xl/_rels/workbook.xml.rels", format!("{d}<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles\" Target=\"styles.xml\"/></Relationships>")),
        ("xl/styles.xml", SKELETON_STYLES.into()),
    ];
    let mut zw = ZipWriter::new(Cursor::new(Vec::new()));
    for (n, data) in parts {
        zw.start_file(n, SimpleFileOptions::default().compression_method(CompressionMethod::Deflated)).map_err(|e| e.to_string())?;
        zw.write_all(data.as_bytes()).map_err(|e| e.to_string())?;
    }
    Ok(zw.finish().map_err(|e| e.to_string())?.into_inner())
}

pub fn write(wb: &Workbook) -> Result<Vec<u8>, String> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| save(wb, false))).unwrap_or_else(|_| Err("the workbook could not be saved (internal error)".into()))
}

/// Like [`write`], with every sheet rewritten from the model (the round-trip check uses it so
/// that the model, not a byte copy, is what gets tested).
pub fn write_all_sheets(wb: &Workbook) -> Result<Vec<u8>, String> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| save(wb, true))).unwrap_or_else(|_| Err("the workbook could not be saved (internal error)".into()))
}

const CT_CHART: &str = "application/vnd.openxmlformats-officedocument.drawingml.chart+xml";
const CT_DRAWING: &str = "application/vnd.openxmlformats-officedocument.drawing+xml";
const REL_BASE: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

/// Writes the charts made in Grid (those with no part yet): chart parts, and either anchors
/// added to the sheet's drawing or a new drawing. Returns the relationship id the sheet needs
/// for a new `<drawing>` element. Charts already in the file are not touched.
fn add_charts(z: &mut Archive, s: &Sheet, part: &str, drawing: Option<&str>, existing: &HashSet<String>, replaced: &mut HashMap<String, Vec<u8>>, ctypes: &mut El) -> Result<Option<String>, String> {
    let fresh: Vec<&Chart> = s.charts.iter().filter(|c| c.part.is_empty()).collect();
    if fresh.is_empty() {
        return Ok(None);
    }
    fn free(existing: &HashSet<String>, replaced: &HashMap<String, Vec<u8>>, dir: &str, stem: &str) -> String {
        (1..).map(|n| format!("{dir}/{stem}{n}.xml")).find(|p| !existing.contains(p) && !replaced.contains_key(p)).unwrap()
    }
    let rels_el = || el("Relationships", &[("xmlns", "http://schemas.openxmlformats.org/package/2006/relationships")], vec![]);
    let (dpart, new_drawing) = match drawing {
        Some(d) => (d.to_string(), false),
        None => (free(existing, replaced, "xl/drawings", "drawing"), true),
    };
    let mut drels = if new_drawing { rels_el() } else { part_tree(z, &rels_of(&dpart)).unwrap_or_else(|_| rels_el()) };
    let mut anchors = String::new();
    for (i, c) in fresh.iter().enumerate() {
        let cpart = free(existing, replaced, "xl/charts", "chart");
        replaced.insert(cpart.clone(), chart::part_xml(c).into_bytes());
        ctypes.kids.push(Node::El(el("Override", &[("PartName", &format!("/{cpart}")), ("ContentType", CT_CHART)], vec![])));
        let rid = format!("rIdIskraChart{}", drels.kids.len() + 1);
        drels.kids.push(Node::El(el("Relationship", &[("Id", &rid), ("Type", &format!("{REL_BASE}/chart")), ("Target", &format!("/{cpart}"))], vec![])));
        let pt = |tag: &str, p: Pos| format!("<xdr:{tag}><xdr:col>{}</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>{}</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:{tag}>", p.col, p.row);
        anchors.push_str(&format!(
            "<xdr:twoCellAnchor xmlns:xdr=\"http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing\" xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" xmlns:r=\"{NS_REL}\">{}{}<xdr:graphicFrame macro=\"\"><xdr:nvGraphicFramePr><xdr:cNvPr id=\"{}\" name=\"Chart {}\"/><xdr:cNvGraphicFramePr/></xdr:nvGraphicFramePr><xdr:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"0\" cy=\"0\"/></xdr:xfrm><a:graphic><a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/chart\"><c:chart xmlns:c=\"http://schemas.openxmlformats.org/drawingml/2006/chart\" r:id=\"{rid}\"/></a:graphicData></a:graphic></xdr:graphicFrame><xdr:clientData/></xdr:twoCellAnchor>",
            pt("from", c.from), pt("to", c.to), 1000 + i, i + 1
        ));
    }
    replaced.insert(rels_of(&dpart), with_decl(&drels));
    if new_drawing {
        let d = format!("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<xdr:wsDr xmlns:xdr=\"http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing\">{anchors}</xdr:wsDr>");
        replaced.insert(dpart.clone(), d.into_bytes());
        ctypes.kids.push(Node::El(el("Override", &[("PartName", &format!("/{dpart}")), ("ContentType", CT_DRAWING)], vec![])));
        let mut srels = part_tree(z, &rels_of(part)).unwrap_or_else(|_| rels_el());
        srels.kids.push(Node::El(el("Relationship", &[("Id", "rIdIskraDrawing"), ("Type", &format!("{REL_BASE}/drawing")), ("Target", &format!("/{dpart}"))], vec![])));
        replaced.insert(rels_of(part), with_decl(&srels));
        Ok(Some("rIdIskraDrawing".into()))
    } else {
        let mut raw = read_part(z, &dpart, u64::MAX / 2)?;
        let end = raw.windows(5).rposition(|w| w == b"wsDr>").ok_or("drawing: no end tag")?;
        let at = raw[..end].iter().rposition(|b| *b == b'<').ok_or("drawing: no end tag")?;
        raw.splice(at..at, anchors.into_bytes());
        replaced.insert(dpart, raw);
        Ok(None)
    }
}

fn save(wb: &Workbook, force: bool) -> Result<Vec<u8>, String> {
    let empty;
    let pack: &Pack = match &wb.carrier {
        Some(c) => &c.0,
        None => {
            empty = load(skeleton()?)?.0;
            &empty
        }
    };
    let mut z = open_zip(&pack.bytes)?;
    let mut replaced: HashMap<String, Vec<u8>> = HashMap::new();
    let mut removed: HashSet<String> = HashSet::new();
    let mut added: Vec<(String, Vec<u8>)> = vec![];

    let styles_root = match &pack.styles_part {
        Some(p) => part_tree(&mut z, p)?,
        None => xml::parse(SKELETON_STYLES.as_bytes())?,
    };
    let mut sw = StyleWriter::new(styles_root, pack);
    let mut wbx = part_tree(&mut z, &pack.workbook)?;
    let mut rels = part_tree(&mut z, &pack.workbook_rels).unwrap_or_else(|_| el("Relationships", &[("xmlns", "http://schemas.openxmlformats.org/package/2006/relationships")], vec![]));
    let mut ctypes = part_tree(&mut z, "[Content_Types].xml")?;
    let dir = dir_of(&pack.workbook).to_string();

    let old_elems: HashMap<String, El> = wbx.child("sheets").map(|s| s.children("sheet").filter_map(|e| Some((e.attr("name")?.to_string(), e.clone()))).collect()).unwrap_or_default();
    let mut max_id = old_elems.values().filter_map(|e| e.attr("sheetId")?.parse::<u32>().ok()).max().unwrap_or(0);
    let mut kids = vec![];
    let mut structure_changed = pack.sheets.len() != wb.sheets.len();
    let mut any_edit = false;
    let existing: HashSet<String> = names(&z).into_iter().collect();
    let skeleton_sheet = format!("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><worksheet xmlns=\"{NS_MAIN}\" xmlns:r=\"{NS_REL}\"><sheetData/></worksheet>");
    for (i, s) in wb.sheets.iter().enumerate() {
        match pack.sheets.iter().find(|x| x.name == s.name) {
            Some(info) => {
                if pack.sheets.get(i).is_none_or(|x| x.name != s.name) {
                    structure_changed = true;
                }
                if force || hash_sheet(s) != info.hash {
                    any_edit = true;
                    let orig = read_part(&mut z, &info.part, u64::MAX / 2)?;
                    sw.drawing_rid = add_charts(&mut z, s, &info.part, info.drawing.as_deref(), &existing, &mut replaced, &mut ctypes)?;
                    replaced.insert(info.part.clone(), regen(&orig, s, wb, Some(info), &mut sw, force)?);
                    sw.drawing_rid = None;
                }
                if let Some(e) = old_elems.get(&s.name) {
                    kids.push(Node::El(e.clone()));
                }
            }
            None => {
                structure_changed = true;
                any_edit = true;
                let mut n = 1;
                while existing.contains(&format!("xl/worksheets/sheet{n}.xml")) || added.iter().any(|(p, _)| *p == format!("xl/worksheets/sheet{n}.xml")) {
                    n += 1;
                }
                let part = format!("xl/worksheets/sheet{n}.xml");
                sw.drawing_rid = add_charts(&mut z, s, &part, None, &existing, &mut replaced, &mut ctypes)?;
                added.push((part.clone(), regen(skeleton_sheet.as_bytes(), s, wb, None, &mut sw, force)?));
                sw.drawing_rid = None;
                max_id += 1;
                let rid = format!("rIdSheet{max_id}");
                let target = part.strip_prefix(&format!("{dir}/")).unwrap_or(&part).to_string();
                rels.kids.push(Node::El(el("Relationship", &[("Id", &rid), ("Type", REL_SHEET), ("Target", &target)], vec![])));
                ctypes.kids.push(Node::El(el("Override", &[("PartName", &format!("/{part}")), ("ContentType", CT_SHEET)], vec![])));
                kids.push(Node::El(el("sheet", &[("name", &s.name), ("sheetId", &max_id.to_string()), ("r:id", &rid)], vec![])));
            }
        }
    }
    // Sheets deleted in Grid: their part, its relationships and the entries pointing at them go.
    for info in pack.sheets.iter().filter(|x| !wb.sheets.iter().any(|s| s.name == x.name)) {
        removed.insert(info.part.clone());
        removed.insert(rels_of(&info.part));
        rels.kids.retain(|n| !matches!(n, Node::El(r) if r.attr("Target").map(|t| resolve(&dir, t)).as_deref() == Some(info.part.as_str())));
        ctypes.kids.retain(|n| !matches!(n, Node::El(o) if o.attr("PartName") == Some(format!("/{}", info.part).as_str())));
    }
    if any_edit || structure_changed {
        // The calculation chain would list formulas that moved or went.
        removed.insert("xl/calcChain.xml".into());
        rels.kids.retain(|n| !matches!(n, Node::El(r) if r.attr("Type").is_some_and(|t| t.ends_with("/calcChain"))));
        ctypes.kids.retain(|n| !matches!(n, Node::El(o) if o.attr("PartName") == Some("/xl/calcChain.xml")));
    }
    let mut wb_changed = structure_changed;
    if structure_changed {
        if let Some(s) = child_mut(&mut wbx, "sheets") {
            s.kids = kids;
        }
    }
    if wb.names != pack.names {
        wb_changed = true;
        if child_mut(&mut wbx, "definedNames").is_none() {
            let at = wbx.kids.iter().position(|n| matches!(n, Node::El(e) if e.tag() == "sheets")).map_or(wbx.kids.len(), |i| i + 1);
            wbx.kids.insert(at, Node::El(el("definedNames", &[], vec![])));
        }
        let dn = child_mut(&mut wbx, "definedNames").unwrap();
        dn.kids.retain(|n| match n {
            Node::El(e) => e.attr("localSheetId").is_some() || e.attr("name").is_some_and(|x| x.starts_with("_xlnm") || wb.names.get(&x.to_uppercase()).is_some_and(|v| *v == e.text())),
            _ => false,
        });
        let kept: HashSet<String> = dn.els().filter_map(|e| Some(e.attr("name")?.to_uppercase())).collect();
        let mut add: Vec<(&String, &String)> = wb.names.iter().filter(|(n, _)| !kept.contains(*n)).collect();
        add.sort();
        for (n, v) in add {
            let mut d = el("definedName", &[("name", n)], vec![]);
            d.kids.push(Node::Text(v.clone()));
            dn.kids.push(Node::El(d));
        }
        if dn.kids.is_empty() {
            wbx.kids.retain(|n| !matches!(n, Node::El(e) if e.tag() == "definedNames"));
        }
    }
    if wb_changed {
        replaced.insert(pack.workbook.clone(), with_decl(&wbx));
    }
    if structure_changed || any_edit {
        replaced.insert(pack.workbook_rels.clone(), with_decl(&rels));
        replaced.insert("[Content_Types].xml".into(), with_decl(&ctypes));
    }
    if !sw.new_text.is_empty() {
        let part = pack.sst_part.clone().unwrap_or_else(|| "xl/sharedStrings.xml".into());
        let mut raw = if pack.sst_part.is_some() { read_part(&mut z, &part, u64::MAX / 2)? } else { format!("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><sst xmlns=\"{NS_MAIN}\"></sst>").into_bytes() };
        let at = raw.windows(6).rposition(|w| w == b"</sst>").ok_or("sharedStrings: no </sst>")?;
        let mut add = String::new();
        for t in &sw.new_text {
            add.push_str(&format!("<si><t xml:space=\"preserve\">{}</t></si>", esc(t)));
        }
        raw.splice(at..at, add.into_bytes());
        replaced.insert(part.clone(), raw);
        if pack.sst_part.is_none() {
            let target = part.strip_prefix(&format!("{dir}/")).unwrap_or(&part).to_string();
            rels.kids.push(Node::El(el("Relationship", &[("Id", "rIdSst"), ("Type", "http://schemas.openxmlformats.org/officeDocument/2006/relationships/sharedStrings"), ("Target", &target)], vec![])));
            ctypes.kids.push(Node::El(el("Override", &[("PartName", &format!("/{part}")), ("ContentType", "application/vnd.openxmlformats-officedocument.spreadsheetml.sharedStrings+xml")], vec![])));
            replaced.insert(pack.workbook_rels.clone(), with_decl(&rels));
            replaced.insert("[Content_Types].xml".into(), with_decl(&ctypes));
        }
    }
    if sw.dirty {
        replaced.insert(pack.styles_part.clone().unwrap_or_else(|| "xl/styles.xml".into()), with_decl(&sw.root));
    }

    let mut zw = ZipWriter::new(Cursor::new(Vec::new()));
    let deflated = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    for i in 0..z.len() {
        let f = z.by_index_raw(i).map_err(|e| e.to_string())?;
        let name = f.name().map(|n| n.into_owned()).unwrap_or_default();
        if removed.contains(&name) {
            continue;
        }
        match replaced.remove(&name) {
            Some(data) => {
                drop(f);
                zw.start_file(&name, deflated).map_err(|e| e.to_string())?;
                zw.write_all(&data).map_err(|e| e.to_string())?;
            }
            None => zw.raw_copy_file(f).map_err(|e| e.to_string())?,
        }
    }
    // Parts that were not in the package: the styles of a file without any, new sheets.
    let mut rest: Vec<(String, Vec<u8>)> = replaced.into_iter().collect();
    rest.sort();
    for (name, data) in rest.into_iter().chain(added) {
        zw.start_file(&name, deflated).map_err(|e| e.to_string())?;
        zw.write_all(&data).map_err(|e| e.to_string())?;
    }
    Ok(zw.finish().map_err(|e| e.to_string())?.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Cell, Formula};

    fn sample() -> Workbook {
        let mut wb = Workbook::new();
        let bold = wb.styles.intern(Style { bold: true, fill: Some(0xE9E2D6), numfmt: "#,##0.00".into(), ..Style::default() });
        let s = &mut wb.sheets[0];
        s.load([
            (Pos::new(0, 0), Cell { value: Value::text("Name & <co>"), style: bold }),
            (Pos::new(0, 1), Cell { value: Value::Num(1234.5), style: bold }),
            (Pos::new(1, 0), Cell { value: Value::Bool(true), style: 0 }),
            (Pos::new(1, 1), Cell { value: Value::Err(ErrKind::Div0), style: 0 }),
            (Pos::new(2, 0), Cell { value: Value::Num(3.0), style: 0 }),
        ]);
        s.load_formula(Pos::new(2, 0), Formula::new("1+2".into()));
        s.cols.set(1, Some(120.0));
        s.rows.set(0, Some(40.0));
        s.merges.push(Range::parse("D1:E2").unwrap());
        wb.names.insert("RATE".into(), "Sheet1!$B$1".into());
        wb
    }

    #[test]
    fn a_new_workbook_saves_and_reads_back() {
        let wb = sample();
        let back = read(&write(&wb).unwrap()).unwrap();
        let (a, b) = (&wb.sheets[0], &back.sheets[0]);
        assert_eq!(b.name, "Sheet1");
        assert_eq!(b.value(Pos::new(0, 0)), a.value(Pos::new(0, 0)));
        assert_eq!(b.value(Pos::new(0, 1)), &Value::Num(1234.5));
        assert_eq!(b.value(Pos::new(1, 0)), &Value::Bool(true));
        assert_eq!(b.value(Pos::new(1, 1)), &Value::Err(ErrKind::Div0));
        assert_eq!(b.formula(Pos::new(2, 0)).unwrap().src, "1+2");
        assert_eq!(b.cols.custom(1), Some(120.0));
        assert_eq!(b.rows.custom(0), Some(40.0));
        assert_eq!(b.merges, a.merges);
        let st = back.styles.get(b.get(Pos::new(0, 1)).unwrap().style);
        assert!(st.bold && st.fill == Some(0xE9E2D6) && &*st.numfmt == "#,##0.00");
        assert_eq!(back.names.get("RATE").map(String::as_str), Some("Sheet1!$B$1"));
    }

    #[test]
    fn an_edit_rewrites_the_sheet_and_nothing_else() {
        let mut wb = read(&write(&sample()).unwrap()).unwrap();
        let before = wb.carrier.clone().unwrap();
        // Untouched: the same bytes, part for part.
        let same = write(&wb).unwrap();
        let (mut a, mut b) = (ZipArchive::new(Cursor::new(&before.0.bytes[..])).unwrap(), ZipArchive::new(Cursor::new(&same[..])).unwrap());
        for n in names(&a) {
            let (mut x, mut y) = (vec![], vec![]);
            a.by_name(&n).unwrap().read_to_end(&mut x).unwrap();
            b.by_name(&n).unwrap().read_to_end(&mut y).unwrap();
            assert_eq!(x, y, "{n} changed without an edit");
        }
        // Edited: a new value, a new style, a new sheet.
        let red = wb.styles.intern(Style { color: Some(0xFF0000), italic: true, ..Style::default() });
        wb.sheets[0].load([(Pos::new(4, 4), Cell { value: Value::Num(7.0), style: red })]);
        let mut extra = Sheet::new("Second");
        extra.load([(Pos::new(0, 0), Cell { value: Value::text("hi"), style: 0 })]);
        wb.sheets.push(extra);
        let back = read(&write(&wb).unwrap()).unwrap();
        assert_eq!(back.sheets.len(), 2);
        assert_eq!(back.sheets[1].name, "Second");
        assert_eq!(back.sheets[0].value(Pos::new(4, 4)), &Value::Num(7.0));
        let st = back.styles.get(back.sheets[0].get(Pos::new(4, 4)).unwrap().style);
        assert!(st.italic && st.color == Some(0xFF0000));
        assert_eq!(back.sheets[0].value(Pos::new(0, 1)), &Value::Num(1234.5));
        assert_eq!(back.sheets[0].merges, wb.sheets[0].merges);
    }

    fn part(bytes: &[u8], name: &str) -> String {
        let mut z = ZipArchive::new(Cursor::new(bytes)).unwrap();
        let mut s = String::new();
        z.by_name(name).unwrap().read_to_string(&mut s).unwrap();
        s
    }

    #[test]
    fn an_unchanged_style_keeps_its_xf() {
        let bytes = write(&sample()).unwrap();
        let cell = |b: &[u8], r: &str| {
            let x = part(b, "xl/worksheets/sheet1.xml");
            let at = x.find(&format!("<c r=\"{r}\"")).unwrap();
            let tag = &x[at..x[at..].find('>').unwrap() + at];
            tag.split("s=\"").nth(1).map(|v| v.split('"').next().unwrap().to_string())
        };
        let mut wb = read(&bytes).unwrap();
        wb.sheets[0].load([(Pos::new(9, 9), Cell { value: Value::Num(1.0), style: 0 })]);
        let again = write(&wb).unwrap();
        assert!(cell(&bytes, "B1").is_some());
        assert_eq!(cell(&bytes, "B1"), cell(&again, "B1"));
        // No style was added for it: the styles part is the very same bytes.
        assert_eq!(part(&bytes, "xl/styles.xml"), part(&again, "xl/styles.xml"));
    }

    #[test]
    fn freeze_and_autofilter_are_saved_and_read_back() {
        use crate::data::{AutoFilter, Rule};
        let mut wb = sample();
        wb.sheets[0].freeze = (1, 2);
        let mut f = AutoFilter::new(Range::parse("A1:B5").unwrap());
        f.rules.insert(0, Rule::Contains("ab".into()));
        f.rules.insert(1, Rule::Greater(2.5));
        wb.sheets[0].filter = Some(f.clone());
        let back = read(&write(&wb).unwrap()).unwrap();
        assert_eq!(back.sheets[0].freeze, (1, 2));
        assert_eq!(back.sheets[0].filter.as_ref().map(|x| (&x.range, &x.rules)), Some((&f.range, &f.rules)));
        // On an opened file: edit the filter and the freeze, and take them off again.
        let mut wb = back;
        wb.sheets[0].filter.as_mut().unwrap().rules.insert(1, Rule::Values(vec!["1".into(), "x<y".into()]));
        wb.sheets[0].freeze = (0, 1);
        let back = read(&write(&wb).unwrap()).unwrap();
        assert_eq!(back.sheets[0].freeze, (0, 1));
        assert_eq!(back.sheets[0].filter.as_ref().unwrap().rules[&1], Rule::Values(vec!["1".into(), "x<y".into()]));
        let mut wb = back;
        (wb.sheets[0].filter, wb.sheets[0].freeze) = (None, (0, 0));
        let back = read(&write(&wb).unwrap()).unwrap();
        assert!(back.sheets[0].filter.is_none() && back.sheets[0].freeze == (0, 0));
    }

    #[test]
    fn conditional_formats_are_saved_and_read_back() {
        use crate::cf::{Block, Cmp, Dxf, Kind, Operand, Rule as R, Vo};
        let mut wb = sample();
        let red = Dxf { fill: Some(0xFFC7CE), color: Some(0x9C0006), bold: true, ..Dxf::default() };
        let block = Block {
            ranges: vec![Range::parse("A1:B5").unwrap()],
            rules: vec![
                R { prio: 1, kind: Kind::Cell { cmp: Cmp::Greater, a: Operand::Num(10.0), b: None, fmt: red.clone() } },
                R { prio: 2, kind: Kind::Scale { stops: vec![(Vo::Min, 0xF8696B), (Vo::Max, 0x63BE7B)] } },
                R { prio: 3, kind: Kind::Bar { color: 0x638EC6, min: Vo::Min, max: Vo::Max } },
            ],
        };
        wb.sheets[0].cf.push(block.clone());
        let bytes = write(&wb).unwrap();
        assert!(part(&bytes, "xl/styles.xml").contains("<dxfs count=\"1\">"));
        let mut back = read(&bytes).unwrap();
        assert_eq!(back.sheets[0].cf, vec![block.clone()]);
        // Unrelated edit: the formats are not rewritten, and a changed one is.
        back.sheets[0].load([(Pos::new(8, 8), Cell { value: Value::Num(1.0), style: 0 })]);
        let same = read(&write(&back).unwrap()).unwrap();
        assert_eq!(same.sheets[0].cf, vec![block]);
        back.sheets[0].cf[0].rules.remove(0);
        let fewer = read(&write(&back).unwrap()).unwrap();
        assert_eq!(fewer.sheets[0].cf[0].rules.len(), 2);
    }

    #[test]
    fn a_chart_is_written_once_and_then_left_alone() {
        use crate::chart::{Kind, from_selection};
        let mut wb = Workbook::new();
        let cells = [("Q1", 10.0), ("Q2", 14.0), ("Q3", 8.0)];
        let mut v = vec![(Pos::new(0, 1), Cell { value: Value::text("Sales"), style: 0 })];
        for (i, (q, n)) in cells.iter().enumerate() {
            v.push((Pos::new(i as u32 + 1, 0), Cell { value: Value::text(*q), style: 0 }));
            v.push((Pos::new(i as u32 + 1, 1), Cell { value: Value::Num(*n), style: 0 }));
        }
        wb.sheets[0].load(v);
        for k in [Kind::Bar { horizontal: false, stacked: false }, Kind::Line, Kind::Pie] {
            let c = from_selection(&wb, 0, Range::parse("A1:B4").unwrap(), k).unwrap();
            wb.sheets[0].charts.push(c);
        }
        let bytes = write(&wb).unwrap();
        let mut back = read(&bytes).unwrap();
        assert_eq!(back.sheets[0].charts.len(), 3);
        assert_eq!(back.sheets[0].charts[1].kind, Kind::Line);
        assert_eq!(back.sheets[0].charts[2].data.series[0].1, vec![10.0, 14.0, 8.0]);
        let parts = |b: &[u8]| -> Vec<(String, String)> { (1..=3).map(|n| (format!("xl/charts/chart{n}.xml"), part(b, &format!("xl/charts/chart{n}.xml")))).collect() };
        let first = parts(&bytes);
        // An edit to the cells rewrites the sheet, not the charts; the chart follows the cells.
        back.sheets[0].load([(Pos::new(1, 1), Cell { value: Value::Num(99.0), style: 0 })]);
        chart::refresh_all(&mut back);
        let again = write(&back).unwrap();
        assert_eq!(parts(&again), first);
        let third = read(&again).unwrap();
        assert_eq!(third.sheets[0].charts.len(), 3);
        assert_eq!(third.sheets[0].charts[0].data.series[0].1[0], 99.0);
        // A second chart on a sheet that has a drawing goes into it.
        let mut more = third;
        let c = from_selection(&more, 0, Range::parse("A1:B4").unwrap(), Kind::Pie).unwrap();
        more.sheets[0].charts.push(c);
        let out = read(&write(&more).unwrap()).unwrap();
        assert_eq!(out.sheets[0].charts.len(), 4);
    }

    #[test]
    fn shared_formulas_move_with_their_cell() {
        assert_eq!(shift_formula("SUM(A1:B2)+$C$1+D$4", 2, 1), "SUM(B3:C4)+$C$1+E$4");
    }

    #[test]
    fn references_resolve() {
        assert_eq!(resolve("xl", "worksheets/sheet1.xml"), "xl/worksheets/sheet1.xml");
        assert_eq!(resolve("xl", "/xl/styles.xml"), "xl/styles.xml");
        assert_eq!(resolve("xl/worksheets", "../sharedStrings.xml"), "xl/sharedStrings.xml");
    }

    /// The shared-strings bomb in tests/roundtrip opens in bounded memory (or is refused).
    #[cfg(target_os = "linux")]
    #[test]
    fn a_hostile_file_stays_within_bounds() {
        let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/roundtrip/poi-poc-shared-strings.xlsx");
        let Ok(bytes) = std::fs::read(p) else { return };
        let _ = read(&bytes);
        let status = std::fs::read_to_string("/proc/self/status").unwrap();
        let peak_kb: u64 = status.lines().find_map(|l| l.strip_prefix("VmHWM:")?.trim().trim_end_matches("kB").trim().parse().ok()).unwrap();
        assert!(peak_kb < 500_000, "peak memory {peak_kb} kB");
    }
}
