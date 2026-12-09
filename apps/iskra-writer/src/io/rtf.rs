//! Rich Text Format: read and write.
//!
//! Covered: character and paragraph formatting, fonts and colours, tables (with merged cells),
//! PNG/JPEG pictures, footnotes, links and page fields, header and footer, sections with page
//! size and margins, document title and author. Styles are written resolved (no stylesheet);
//! list labels are written as text.

use crate::doc::*;
use std::collections::HashMap;
use std::sync::Arc;

// ---------- tokens ----------

#[derive(Debug)]
enum Tok {
    Group(Vec<Tok>),
    Ctrl(String, Option<i32>),
    Text(String),
    /// \'hh
    Hex(u8),
}

fn tokens(b: &[u8]) -> Result<Vec<Tok>, String> {
    let mut stack: Vec<Vec<Tok>> = vec![Vec::new()];
    let mut i = 0;
    let text = |stack: &mut Vec<Vec<Tok>>, c: char| {
        let top = stack.last_mut().unwrap();
        match top.last_mut() {
            Some(Tok::Text(t)) => t.push(c),
            _ => top.push(Tok::Text(c.to_string())),
        }
    };
    while i < b.len() {
        match b[i] {
            b'{' => {
                stack.push(Vec::new());
                i += 1;
            }
            b'}' => {
                let g = stack.pop().unwrap();
                if stack.is_empty() {
                    return Ok(g);
                }
                stack.last_mut().unwrap().push(Tok::Group(g));
                i += 1;
            }
            b'\\' => {
                i += 1;
                let Some(&c) = b.get(i) else { break };
                if c.is_ascii_alphabetic() {
                    let s = i;
                    while i < b.len() && b[i].is_ascii_alphabetic() {
                        i += 1;
                    }
                    let word = String::from_utf8_lossy(&b[s..i]).into_owned();
                    let ns = i;
                    if i < b.len() && b[i] == b'-' {
                        i += 1;
                    }
                    while i < b.len() && b[i].is_ascii_digit() {
                        i += 1;
                    }
                    let n = std::str::from_utf8(&b[ns..i]).ok().and_then(|v| v.parse::<i64>().ok()).map(|v| v.clamp(i32::MIN as i64, i32::MAX as i64) as i32);
                    if i < b.len() && b[i] == b' ' {
                        i += 1;
                    }
                    if word == "bin" {
                        i += n.unwrap_or(0).max(0) as usize;
                        continue;
                    }
                    stack.last_mut().unwrap().push(Tok::Ctrl(word, n));
                } else if c == b'\'' {
                    let h = b.get(i + 1..i + 3).and_then(|h| std::str::from_utf8(h).ok()).and_then(|h| u8::from_str_radix(h, 16).ok()).unwrap_or(b'?');
                    stack.last_mut().unwrap().push(Tok::Hex(h));
                    i += 3;
                } else {
                    i += 1;
                    match c {
                        b'\\' | b'{' | b'}' => text(&mut stack, c as char),
                        b'\n' | b'\r' => stack.last_mut().unwrap().push(Tok::Ctrl("par".into(), None)),
                        _ => stack.last_mut().unwrap().push(Tok::Ctrl((c as char).to_string(), None)),
                    }
                }
            }
            b'\r' | b'\n' => i += 1,
            _ => {
                // UTF-8 never appears in real RTF, but take it if it does.
                let len = match b[i] {
                    0xC0..=0xDF => 2,
                    0xE0..=0xEF => 3,
                    0xF0..=0xF7 => 4,
                    _ => 1,
                };
                let s = String::from_utf8_lossy(&b[i..(i + len).min(b.len())]).into_owned();
                for c in s.chars() {
                    text(&mut stack, c);
                }
                i += len;
            }
        }
    }
    // Unclosed groups: take what there is.
    while stack.len() > 1 {
        let g = stack.pop().unwrap();
        stack.last_mut().unwrap().push(Tok::Group(g));
    }
    Ok(stack.pop().unwrap())
}

/// Windows-1250 (Central European) upper half.
const CP1250: [char; 128] = [
    '€', '\u{81}', '‚', '\u{83}', '„', '…', '†', '‡', '\u{88}', '‰', 'Š', '‹', 'Ś', 'Ť', 'Ž', 'Ź', '\u{90}', '‘', '’', '“', '”', '•', '–', '—', '\u{98}', '™', 'š', '›', 'ś', 'ť', 'ž', 'ź', '\u{A0}', 'ˇ', '˘', 'Ł', '¤', 'Ą', '¦', '§',
    '¨', '©', 'Ş', '«', '¬', '\u{AD}', '®', 'Ż', '°', '±', '˛', 'ł', '´', 'µ', '¶', '·', '¸', 'ą', 'ş', '»', 'Ľ', '˝', 'ľ', 'ż', 'Ŕ', 'Á', 'Â', 'Ă', 'Ä', 'Ĺ', 'Ć', 'Ç', 'Č', 'É', 'Ę', 'Ë', 'Ě', 'Í', 'Î', 'Ď', 'Đ', 'Ń', 'Ň', 'Ó', 'Ô', 'Ő', 'Ö',
    '×', 'Ř', 'Ů', 'Ú', 'Ű', 'Ü', 'Ý', 'Ţ', 'ß', 'ŕ', 'á', 'â', 'ă', 'ä', 'ĺ', 'ć', 'ç', 'č', 'é', 'ę', 'ë', 'ě', 'í', 'î', 'ď', 'đ', 'ń', 'ň', 'ó', 'ô', 'ő', 'ö', '÷', 'ř', 'ů', 'ú', 'ű', 'ü', 'ý', 'ţ', '˙',
];

/// Windows-1252 0x80–0x9F (the rest is Latin-1).
const CP1252: [char; 32] = ['€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8D}', 'Ž', '\u{8F}', '\u{90}', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9D}', 'ž', 'Ÿ'];

fn decode(h: u8, cp1250: bool) -> char {
    match h {
        0..=0x7F => h as char,
        _ if cp1250 => CP1250[(h - 0x80) as usize],
        0x80..=0x9F => CP1252[(h - 0x80) as usize],
        _ => h as char,
    }
}

// ---------- reading ----------

#[derive(Clone, Default)]
struct St {
    c: CharProps,
    p: ParaProps,
    uc: usize,
    intbl: bool,
}

#[derive(Default)]
struct Flow {
    out: Vec<Block>,
    para: Para,
    table: Option<Table>,
    row: Vec<Cell>,
    cell: Vec<Block>,
    /// Cell definitions of the current row: right edge (twips), vertical merge, merged into the
    /// cell before.
    cellx: Vec<(i32, VMerge, bool)>,
}

struct Reader {
    doc: Document,
    fonts: HashMap<i32, String>,
    colors: Vec<Option<Color>>,
    cp1250: bool,
    flow: Flow,
    /// Pending fallback characters after \u.
    skip: usize,
    high: Option<u16>,
    page: PageSetup,
    sec: Section,
    sections: Vec<Section>,
    fldinst: String,
    pics: usize,
}

fn plain(toks: &[Tok], cp1250: bool, out: &mut String) {
    // ponytail: one fallback character after \u (\uc other than 1 is rare in these spots).
    fn go(toks: &[Tok], cp1250: bool, out: &mut String, skip: &mut usize) {
        for t in toks {
            match t {
                Tok::Text(s) => {
                    for c in s.chars() {
                        if *skip > 0 {
                            *skip -= 1;
                        } else {
                            out.push(c);
                        }
                    }
                }
                Tok::Hex(_) if *skip > 0 => *skip -= 1,
                Tok::Hex(h) => out.push(decode(*h, cp1250)),
                Tok::Ctrl(w, Some(n)) if w == "u" => {
                    out.extend(char::from_u32(*n as i16 as u16 as u32));
                    *skip = 1;
                }
                Tok::Group(g) => go(g, cp1250, out, skip),
                _ => {}
            }
        }
    }
    go(toks, cp1250, out, &mut 0);
}

fn twips(n: Option<i32>) -> f32 {
    n.unwrap_or(0) as f32 / 20.0
}

impl Reader {
    fn push_char(&mut self, ch: char, st: &St) {
        if self.skip > 0 {
            self.skip -= 1;
            return;
        }
        let off = self.flow.para.text.len();
        // Appending to the last run directly: one insert per character would be quadratic.
        match self.flow.para.runs.last_mut() {
            Some(r) if r.obj.is_none() && r.props == st.c => {
                r.len += ch.len_utf8();
                self.flow.para.text.push(ch);
            }
            _ => self.flow.para.insert(off, ch.encode_utf8(&mut [0; 4]), st.c.clone()),
        }
    }

    fn push_obj(&mut self, obj: Inline, c: CharProps) {
        let off = self.flow.para.text.len();
        self.flow.para.insert_obj(off, obj, c);
    }

    fn end_para(&mut self, st: &St) {
        let mut p = std::mem::take(&mut self.flow.para);
        p.props = st.p.clone();
        p.normalize();
        if st.intbl {
            self.flow.cell.push(Block::Para(p));
        } else {
            self.flush_table();
            self.flow.out.push(Block::Para(p));
        }
    }

    fn flush_table(&mut self) {
        if let Some(t) = self.flow.table.take() {
            self.flow.out.push(Block::Table(t));
        }
    }

    fn end_cell(&mut self, st: &St) {
        let mut s = st.clone();
        s.intbl = true;
        if !self.flow.para.text.is_empty() || self.flow.cell.is_empty() {
            self.end_para(&s);
        }
        let blocks = std::mem::take(&mut self.flow.cell);
        self.flow.row.push(Cell { blocks, span: 1, ..Default::default() });
    }

    fn end_row(&mut self) {
        let f = &mut self.flow;
        let mut cells: Vec<Cell> = Vec::new();
        // Right edge of each kept cell (twips).
        let mut right: Vec<i32> = Vec::new();
        for (i, mut c) in std::mem::take(&mut f.row).into_iter().enumerate() {
            let def = f.cellx.get(i).copied().unwrap_or((0, VMerge::None, false));
            if def.2 {
                if let Some(prev) = cells.last_mut() {
                    prev.span += 1;
                    *right.last_mut().unwrap() = def.0;
                    continue;
                }
            }
            c.vmerge = def.1;
            cells.push(c);
            right.push(def.0);
        }
        if cells.is_empty() {
            return;
        }
        if f.table.is_none() {
            let mut grid = Vec::new();
            let mut x = 0;
            for (r, _, _) in &f.cellx {
                grid.push(((r - x).max(200)) as f32 / 20.0);
                x = *r;
            }
            let n = grid.len().max(cells.iter().map(|c| c.span as usize).sum());
            grid.resize(n, 72.0);
            let mut t = Table::new(0, n, grid.iter().sum());
            t.grid = grid;
            f.table = Some(t);
        }
        let t = f.table.as_mut().unwrap();
        // A cell wider than the grid's columns spans those it covers.
        let mut edges = Vec::new();
        let mut x = 0.0;
        for w in &t.grid {
            x += w * 20.0;
            edges.push(x);
        }
        if right.iter().all(|r| *r > 0) {
            let col = |r: i32| edges.iter().enumerate().min_by(|a, b| (a.1 - r as f32).abs().total_cmp(&(b.1 - r as f32).abs())).map(|e| e.0).unwrap_or(0);
            let mut prev: i64 = -1;
            for (c, r) in cells.iter_mut().zip(&right) {
                let k = col(*r) as i64;
                c.span = (k - prev).max(1) as u16;
                prev = prev.max(k);
            }
        }
        // ponytail: rows with another cell count than the first are fitted to its grid.
        let n = t.grid.len();
        let mut used: usize = 0;
        cells.retain(|c| {
            let keep = used < n;
            used += c.span as usize;
            keep
        });
        let used: usize = cells.iter().map(|c| c.span as usize).sum();
        if used < n {
            cells.last_mut().unwrap().span += (n - used) as u16;
        } else if used > n {
            let last = cells.last_mut().unwrap();
            last.span -= (used - n) as u16;
        }
        t.rows.push(Row { cells, height: None, header: false });
    }

    /// Reads a group into a separate story (footnote, header, footer).
    fn story(&mut self, items: &[Tok], kind: StoryKind) -> usize {
        let saved = std::mem::take(&mut self.flow);
        let st = St { uc: 1, ..Default::default() };
        self.walk(items, &mut st.clone());
        if !self.flow.para.text.is_empty() {
            self.end_para(&st);
        }
        self.flush_table();
        let mut blocks = std::mem::replace(&mut self.flow, saved).out;
        if blocks.is_empty() {
            blocks.push(Block::Para(Para::default()));
        }
        self.doc.add_story(kind, blocks)
    }

    fn picture(&mut self, items: &[Tok], st: &St) {
        let (mut w, mut h, mut gw, mut gh, mut sx, mut sy) = (0.0, 0.0, 0.0, 0.0, 100.0, 100.0);
        let mut ext = None;
        let mut hex = String::new();
        for t in items {
            match t {
                Tok::Ctrl(c, n) => match c.as_str() {
                    "pngblip" => ext = Some("png"),
                    "jpegblip" => ext = Some("jpg"),
                    "picw" => w = n.unwrap_or(0) as f32,
                    "pich" => h = n.unwrap_or(0) as f32,
                    "picwgoal" => gw = twips(*n),
                    "pichgoal" => gh = twips(*n),
                    "picscalex" => sx = n.unwrap_or(100) as f32,
                    "picscaley" => sy = n.unwrap_or(100) as f32,
                    _ => {}
                },
                Tok::Text(s) => hex.push_str(s),
                _ => {}
            }
        }
        let Some(ext) = ext else { return };
        let digits: Vec<u8> = hex.bytes().filter(|b| b.is_ascii_hexdigit()).collect();
        let bytes: Vec<u8> = digits.chunks_exact(2).filter_map(|p| u8::from_str_radix(std::str::from_utf8(p).ok()?, 16).ok()).collect();
        if bytes.is_empty() {
            return;
        }
        self.pics += 1;
        let name: Arc<str> = format!("rtf-image{}.{ext}", self.pics).into();
        self.doc.media.insert(name.clone(), Arc::new(bytes));
        let (w, h) = if gw > 0.0 { (gw, gh) } else { (w * 0.75, h * 0.75) };
        self.push_obj(Inline::Image(ImageRef { media: name, w: w * sx / 100.0, h: h * sy / 100.0, float: None, descr: None }), st.c.clone());
    }

    fn group(&mut self, items: &[Tok], parent: &St) {
        let mut st = parent.clone();
        let first = match items.first() {
            Some(Tok::Ctrl(w, _)) => w.as_str(),
            _ => "",
        };
        match first {
            "*" => {
                if let Some(Tok::Ctrl(w, _)) = items.get(1) {
                    if w == "fldinst" {
                        self.fldinst.clear();
                        let mut s = String::new();
                        plain(&items[2..], self.cp1250, &mut s);
                        self.fldinst = s;
                    } else if w == "bkmkstart" {
                        let mut n = String::new();
                        plain(&items[2..], self.cp1250, &mut n);
                        self.push_obj(Inline::Bookmark(n.trim().into()), st.c.clone());
                    } else if w == "shppict" {
                        self.walk(&items[2..], &mut st);
                    }
                }
            }
            "fonttbl" => {
                let mut entry = |toks: &[Tok]| {
                    let mut id = None;
                    let mut name = String::new();
                    for t in toks {
                        match t {
                            Tok::Ctrl(w, n) if w == "f" => id = *n,
                            Tok::Text(s) => name.push_str(s),
                            _ => {}
                        }
                    }
                    if let Some(id) = id {
                        self.fonts.insert(id, name.trim().trim_end_matches(';').trim().to_string());
                    }
                };
                for t in &items[1..] {
                    if let Tok::Group(g) = t {
                        entry(g);
                    }
                }
            }
            "colortbl" => {
                let (mut rgb, mut any) = ([0u32; 3], false);
                for t in &items[1..] {
                    match t {
                        Tok::Ctrl(w, n) => {
                            let i = match w.as_str() {
                                "red" => 0,
                                "green" => 1,
                                "blue" => 2,
                                _ => continue,
                            };
                            rgb[i] = n.unwrap_or(0).clamp(0, 255) as u32;
                            any = true;
                        }
                        Tok::Text(s) => {
                            for _ in s.matches(';') {
                                self.colors.push(any.then(|| rgb[0] << 16 | rgb[1] << 8 | rgb[2]));
                                (rgb, any) = ([0; 3], false);
                            }
                        }
                        _ => {}
                    }
                }
            }
            "info" => {
                for t in &items[1..] {
                    if let Tok::Group(g) = t {
                        let mut s = String::new();
                        plain(g, self.cp1250, &mut s);
                        let m = &mut self.doc.set.meta;
                        match g.first() {
                            Some(Tok::Ctrl(w, _)) if w == "title" => m.title = s,
                            Some(Tok::Ctrl(w, _)) if w == "author" => m.author = s,
                            Some(Tok::Ctrl(w, _)) if w == "subject" => m.subject = s,
                            Some(Tok::Ctrl(w, _)) if w == "keywords" => m.keywords = s,
                            _ => {}
                        }
                    }
                }
            }
            "pict" => self.picture(items, &st),
            "footnote" => {
                let end = items.iter().any(|t| matches!(t, Tok::Ctrl(w, _) if w == "ftnalt"));
                let s = self.story(&items[1..], if end { StoryKind::Endnote } else { StoryKind::Footnote });
                let mut c = st.c.clone();
                c.valign = None;
                c.style = Some("FootnoteReference".into());
                self.push_obj(Inline::Note(s), c);
            }
            "header" | "headerr" => {
                let s = self.story(&items[1..], StoryKind::Header);
                self.sec.header[0] = Some(s);
            }
            "footer" | "footerr" => {
                let s = self.story(&items[1..], StoryKind::Footer);
                self.sec.footer[0] = Some(s);
            }
            "fldrslt" => {
                let inst = self.fldinst.trim().to_string();
                let word = inst.split_whitespace().next().unwrap_or("").to_ascii_uppercase();
                match word.as_str() {
                    "PAGE" => self.push_obj(Inline::PageNum, st.c.clone()),
                    "NUMPAGES" | "SECTIONPAGES" => self.push_obj(Inline::PageCount, st.c.clone()),
                    "REF" | "PAGEREF" if inst.split_whitespace().nth(1).is_some() => {
                        let name = inst.split_whitespace().nth(1).unwrap();
                        self.push_obj(Inline::Ref { name: name.into(), page: word == "PAGEREF" }, st.c.clone())
                    }
                    _ => {
                        if word == "HYPERLINK" {
                            let url = inst.split('"').nth(1).unwrap_or("").to_string();
                            if !url.is_empty() {
                                st.c.link = Some(url.into());
                                st.c.style = Some("Hyperlink".into());
                            }
                        }
                        self.walk(&items[1..], &mut st);
                    }
                }
            }
            "stylesheet" | "listtable" | "listoverridetable" | "rsidtbl" | "generator" | "xmlnstbl" | "themedata" | "colorschememapping" | "latentstyles" | "datastore" | "revtbl" | "filetbl" | "headerl" | "headerf" | "footerl" | "footerf" | "nonshppict" | "object" | "pntext" | "listtext" => {}
            _ => self.walk(items, &mut st),
        }
    }

    fn walk(&mut self, items: &[Tok], st: &mut St) {
        for t in items {
            match t {
                Tok::Group(g) => self.group(g, st),
                Tok::Text(s) => {
                    for ch in s.chars() {
                        self.push_char(ch, st);
                    }
                }
                Tok::Hex(h) => {
                    let ch = decode(*h, self.cp1250);
                    self.push_char(ch, st);
                }
                Tok::Ctrl(w, n) => self.control(w, *n, st),
            }
        }
    }

    fn control(&mut self, w: &str, n: Option<i32>, st: &mut St) {
        let on = n != Some(0);
        let color = |r: &Reader, n: Option<i32>| r.colors.get(n.unwrap_or(0).max(0) as usize).copied().flatten();
        match w {
            "u" => {
                let v = n.unwrap_or(0) as i16 as u16;
                let ch = if (0xD800..0xDC00).contains(&v) {
                    self.high = Some(v);
                    None
                } else if let (Some(hi), true) = (self.high.take(), (0xDC00..0xE000).contains(&v)) {
                    char::from_u32(0x10000 + ((hi as u32 - 0xD800) << 10) + (v as u32 - 0xDC00))
                } else {
                    char::from_u32(v as u32)
                };
                self.skip = 0;
                if let Some(ch) = ch {
                    self.push_char(ch, st);
                }
                self.skip = st.uc;
            }
            "uc" => st.uc = n.unwrap_or(1).max(0) as usize,
            "ansicpg" => self.cp1250 = n == Some(1250),
            "par" => self.end_para(st),
            "line" => self.push_char(LINE_BREAK, st),
            "tab" => self.push_char('\t', st),
            "page" => self.push_char(PAGE_BREAK, st),
            "emdash" => self.push_char('—', st),
            "endash" => self.push_char('–', st),
            "bullet" => self.push_char('•', st),
            "lquote" => self.push_char('‘', st),
            "rquote" => self.push_char('’', st),
            "ldblquote" => self.push_char('“', st),
            "rdblquote" => self.push_char('”', st),
            "~" => self.push_char('\u{A0}', st),
            "_" => self.push_char('\u{2011}', st),
            "pard" => {
                st.p = ParaProps::default();
                st.intbl = false;
            }
            "plain" => {
                let link = (st.c.link.clone(), st.c.style.clone());
                st.c = CharProps::default();
                (st.c.link, st.c.style) = link;
            }
            "b" => st.c.bold = Some(on),
            "i" => st.c.italic = Some(on),
            "ul" => st.c.underline = Some(on),
            "uld" | "uldb" | "ulw" | "ulwave" | "ulth" | "uldash" => st.c.underline = Some(true),
            "ulnone" => st.c.underline = Some(false),
            "strike" | "striked" => st.c.strike = Some(on),
            "caps" => st.c.caps = Some(on),
            "fs" => st.c.size = n.map(|v| v as f32 / 2.0),
            "f" => st.c.font = n.and_then(|v| self.fonts.get(&v)).map(|f| f.as_str().into()),
            "cf" => st.c.color = color(self, n),
            "highlight" | "cb" | "chcbpat" => st.c.highlight = color(self, n),
            "super" => st.c.valign = Some(1),
            "sub" => st.c.valign = Some(-1),
            "nosupersub" => st.c.valign = None,
            "ql" => st.p.align = Some(Align::Left),
            "qc" => st.p.align = Some(Align::Center),
            "qr" => st.p.align = Some(Align::Right),
            "qj" => st.p.align = Some(Align::Justify),
            "li" => st.p.indent_left = Some(twips(n)),
            "ri" => st.p.indent_right = Some(twips(n)),
            "fi" => st.p.indent_first = Some(twips(n)),
            "sb" => st.p.space_before = Some(twips(n)),
            "sa" => st.p.space_after = Some(twips(n)),
            "sl" => {
                let v = n.unwrap_or(0);
                st.p.line = match v {
                    0 => None,
                    v if v < 0 => Some(LineSpacing::Exact(-v as f32 / 20.0)),
                    v => Some(LineSpacing::AtLeast(v as f32 / 20.0)),
                }
            }
            "slmult" if n == Some(1) => {
                if let Some(LineSpacing::AtLeast(v)) = st.p.line {
                    st.p.line = Some(LineSpacing::Auto(v * 20.0 / 240.0));
                }
            }
            "keepn" => st.p.keep_next = Some(true),
            "pagebb" => st.p.page_break_before = Some(true),
            "outlinelevel" => {
                let l = n.unwrap_or(0).clamp(0, 8) as u8;
                st.p.outline = Some(l);
                if l < 3 {
                    st.p.style = Some(format!("Heading{}", l + 1).into());
                }
            }
            "cbpat" => st.p.shading = color(self, n),
            "intbl" => st.intbl = true,
            "cell" => self.end_cell(st),
            "row" => self.end_row(),
            "trowd" => self.flow.cellx.clear(),
            "cellx" => {
                let (vm, hm) = match self.flow.cellx.last() {
                    Some(&(-1, vm, hm)) => {
                        self.flow.cellx.pop();
                        (vm, hm)
                    }
                    _ => (VMerge::None, false),
                };
                self.flow.cellx.push((n.unwrap_or(0), vm, hm));
            }
            "clvmgf" | "clvmrg" | "clmrg" => {
                // Cell properties come before their \cellx: kept in a placeholder entry.
                if self.flow.cellx.last().is_none_or(|c| c.0 != -1) {
                    self.flow.cellx.push((-1, VMerge::None, false));
                }
                let c = self.flow.cellx.last_mut().unwrap();
                match w {
                    "clvmgf" => c.1 = VMerge::Restart,
                    "clvmrg" => c.1 = VMerge::Continue,
                    _ => c.2 = true,
                }
            }
            "paperw" => self.page.width = twips(n),
            "paperh" => self.page.height = twips(n),
            "margt" => self.page.margin[0] = twips(n),
            "margr" => self.page.margin[1] = twips(n),
            "margb" => self.page.margin[2] = twips(n),
            "margl" => self.page.margin[3] = twips(n),
            "sectd" => self.sec.page = self.page,
            "pgwsxn" => self.sec.page.width = twips(n),
            "pghsxn" => self.sec.page.height = twips(n),
            "margtsxn" => self.sec.page.margin[0] = twips(n),
            "margrsxn" => self.sec.page.margin[1] = twips(n),
            "margbsxn" => self.sec.page.margin[2] = twips(n),
            "marglsxn" => self.sec.page.margin[3] = twips(n),
            "sbknone" => self.sec.continuous = true,
            "sect" => {
                if !self.flow.para.text.is_empty() {
                    self.end_para(st);
                }
                self.flush_table();
                let mut s = std::mem::take(&mut self.sec);
                s.end = self.flow.out.len().saturating_sub(1);
                self.sections.push(s);
                self.sec.page = self.page;
            }
            _ => {}
        }
    }
}

pub fn read(bytes: &[u8]) -> Result<Document, String> {
    if !bytes.starts_with(b"{\\rtf") {
        return Err("not an RTF file".into());
    }
    let toks = tokens(bytes)?;
    let mut r = Reader { doc: Document::new(), fonts: HashMap::new(), colors: Vec::new(), cp1250: false, flow: Flow::default(), skip: 0, high: None, page: PageSetup::default(), sec: Section::default(), sections: Vec::new(), fldinst: String::new(), pics: 0 };
    let mut st = St { uc: 1, ..Default::default() };
    // Page size given before the first section applies to it.
    r.walk(&toks, &mut st);
    if !r.flow.para.text.is_empty() || r.flow.out.is_empty() {
        r.end_para(&St { intbl: false, ..st });
    }
    r.flush_table();
    let mut sec = std::mem::take(&mut r.sec);
    if r.sections.is_empty() && sec.page == PageSetup::default() {
        sec.page = r.page;
    }
    sec.end = r.flow.out.len().saturating_sub(1);
    r.sections.push(sec);
    // Sections that ended up empty (\sect at the very end) go.
    r.sections.dedup_by(|b, a| b.end == a.end);
    let mut doc = r.doc;
    doc.stories[0].blocks = r.flow.out;
    doc.set.sections = r.sections;
    Ok(doc)
}

// ---------- writing ----------

struct Writer<'a> {
    doc: &'a Document,
    fonts: Vec<String>,
    colors: Vec<Color>,
    labels: HashMap<Vec<usize>, String>,
}

fn tw(v: f32) -> i32 {
    (v * 20.0).round() as i32
}

fn esc(out: &mut String, t: &str) {
    for c in t.chars() {
        match c {
            '\\' | '{' | '}' => {
                out.push('\\');
                out.push(c);
            }
            '\t' => out.push_str("\\tab "),
            LINE_BREAK => out.push_str("\\line "),
            PAGE_BREAK => out.push_str("\\page "),
            OBJ => {}
            '\u{A0}' => out.push_str("\\~"),
            c if (c as u32) < 0x20 => {}
            c if c.is_ascii() => out.push(c),
            c => {
                let mut b = [0u16; 2];
                for u in c.encode_utf16(&mut b) {
                    out.push_str(&format!("\\u{}?", *u as i16));
                }
            }
        }
    }
}

impl Writer<'_> {
    fn font(&mut self, f: &str) -> usize {
        match self.fonts.iter().position(|x| x == f) {
            Some(i) => i,
            None => {
                self.fonts.push(f.to_string());
                self.fonts.len() - 1
            }
        }
    }

    /// Colour table index (0 is "auto").
    fn color(&mut self, c: Color) -> usize {
        match self.colors.iter().position(|x| *x == c) {
            Some(i) => i + 1,
            None => {
                self.colors.push(c);
                self.colors.len()
            }
        }
    }

    fn char_ctrl(&mut self, c: &CharProps, out: &mut String) {
        let f = self.font(c.font.as_deref().unwrap_or("Inter"));
        out.push_str(&format!("\\f{f}\\fs{}", (c.size.unwrap_or(11.0) * 2.0).round() as i32));
        for (on, w) in [(c.bold, "\\b"), (c.italic, "\\i"), (c.underline, "\\ul"), (c.strike, "\\strike"), (c.caps, "\\caps")] {
            if on == Some(true) {
                out.push_str(w);
            }
        }
        if let Some(col) = c.color {
            let i = self.color(col);
            out.push_str(&format!("\\cf{i}"));
        }
        if let Some(h) = c.highlight {
            let i = self.color(h);
            out.push_str(&format!("\\chcbpat{i}\\highlight{i}"));
        }
        match c.valign {
            Some(1) => out.push_str("\\super"),
            Some(-1) => out.push_str("\\sub"),
            _ => {}
        }
        out.push(' ');
    }

    fn para(&mut self, p: &Para, path: &[usize], intbl: bool, end: &str, out: &mut String) {
        let (pp, base) = self.doc.resolve_para(p);
        out.push_str("\\pard\\plain");
        if intbl {
            out.push_str("\\intbl");
        }
        if let Some(a) = pp.align {
            out.push_str(match a {
                Align::Left => "\\ql",
                Align::Center => "\\qc",
                Align::Right => "\\qr",
                Align::Justify => "\\qj",
            });
        }
        let label = self.labels.get(path).cloned();
        let (mut li, mut fi) = (pp.indent_left, pp.indent_first);
        if let (Some(_), Some((id, lvl))) = (&label, pp.num) {
            if let Some(l) = self.doc.num_level(id, lvl) {
                li = li.or(Some(l.indent));
                fi = fi.or(Some(-l.hanging));
            }
        }
        for (v, w) in [(li, "li"), (pp.indent_right, "ri"), (fi, "fi"), (pp.space_before, "sb"), (pp.space_after, "sa")] {
            if let Some(v) = v {
                out.push_str(&format!("\\{w}{}", tw(v)));
            }
        }
        match pp.line {
            Some(LineSpacing::Auto(x)) => out.push_str(&format!("\\sl{}\\slmult1", (x * 240.0).round() as i32)),
            Some(LineSpacing::Exact(x)) => out.push_str(&format!("\\sl-{}\\slmult0", tw(x))),
            Some(LineSpacing::AtLeast(x)) => out.push_str(&format!("\\sl{}\\slmult0", tw(x))),
            None => {}
        }
        if pp.keep_next == Some(true) {
            out.push_str("\\keepn");
        }
        if pp.page_break_before == Some(true) {
            out.push_str("\\pagebb");
        }
        if let Some(l) = pp.outline {
            out.push_str(&format!("\\outlinelevel{l}"));
        }
        if let Some(s) = pp.shading {
            let i = self.color(s);
            out.push_str(&format!("\\cbpat{i}"));
        }
        out.push(' ');
        if let Some(l) = label {
            out.push('{');
            self.char_ctrl(&base, out);
            esc(out, &l);
            out.push_str("\\tab}");
        }
        for (start, r) in p.spans() {
            if r.props.rev != 0 && self.doc.set.revisions.get(r.props.rev as usize - 1).is_some_and(|v| v.kind == RevKind::Delete) {
                continue;
            }
            let c = self.doc.resolve_char(&base, &r.props);
            let mut piece = String::from("{");
            self.char_ctrl(&c, &mut piece);
            match &r.obj {
                Some(Inline::Image(img)) => {
                    let Some(b) = self.doc.media.get(&img.media) else { continue };
                    let kind = if b.starts_with(&[0x89, b'P', b'N', b'G']) {
                        "\\pngblip"
                    } else if b.starts_with(&[0xFF, 0xD8]) {
                        "\\jpegblip"
                    } else {
                        continue;
                    };
                    piece += &format!("{{\\*\\shppict{{\\pict{kind}\\picwgoal{}\\pichgoal{}\n", tw(img.w), tw(img.h));
                    for chunk in b.chunks(64) {
                        for x in chunk {
                            piece += &format!("{x:02x}");
                        }
                        piece.push('\n');
                    }
                    piece += "}}";
                }
                // ponytail: .rtf has no text boxes here yet: their text stays, in the line.
                Some(Inline::Math(m)) => esc(&mut piece, &m.tree.linear()),
                Some(Inline::Shape(sh)) => {
                    piece.push(' ');
                    let t = self.doc.shape_text(sh);
                    esc(&mut piece, &t);
                }
                Some(Inline::Note(s)) => {
                    let end = self.doc.stories.get(*s).is_some_and(|x| x.kind == StoryKind::Endnote);
                    piece += if end { "\\super\\chftn}{\\footnote\\ftnalt\\pard\\plain{\\super\\chftn} " } else { "\\super\\chftn}{\\footnote\\pard\\plain{\\super\\chftn} " };
                    if let Some(st) = self.doc.stories.get(*s) {
                        let blocks = st.blocks.clone();
                        let mut inner = String::new();
                        self.blocks(&blocks, &[usize::MAX], false, &mut inner);
                        // The note's last paragraph ends with the group, not \par.
                        piece += inner.trim_end().trim_end_matches("\\par");
                    }
                }
                Some(Inline::PageNum) => piece += "{\\field{\\*\\fldinst PAGE}{\\fldrslt 1}}",
                Some(Inline::PageCount) => piece += "{\\field{\\*\\fldinst NUMPAGES}{\\fldrslt 1}}",
                Some(Inline::Bookmark(n)) => {
                    piece += "{\\*\\bkmkstart ";
                    esc(&mut piece, n);
                    piece += "}{\\*\\bkmkend ";
                    esc(&mut piece, n);
                    piece += "}";
                }
                Some(Inline::Ref { name, page }) => {
                    let (code, res) = if *page { ("PAGEREF", "1".to_string()) } else { ("REF", self.doc.bookmark_text(name)) };
                    piece += &format!("{{\\field{{\\*\\fldinst {code} ");
                    esc(&mut piece, name);
                    piece += " \\\\h}{\\fldrslt ";
                    esc(&mut piece, &res);
                    piece += "}}";
                }
                None => esc(&mut piece, &p.text[start..start + r.len]),
            }
            piece.push('}');
            match (&r.props.link, &r.obj) {
                (Some(l), None) => {
                    out.push_str("{\\field{\\*\\fldinst HYPERLINK \"");
                    esc(out, l);
                    out.push_str("\"}{\\fldrslt ");
                    out.push_str(&piece);
                    out.push_str("}}");
                }
                _ => out.push_str(&piece),
            }
        }
        out.push_str(end);
        out.push('\n');
    }

    fn table(&mut self, t: &Table, path: &[usize], out: &mut String) {
        for (ri, row) in t.rows.iter().enumerate() {
            let mut def = String::from("\\trowd\\trgaph108");
            let b = |side: &str| format!("\\clbrdr{side}\\brdrs\\brdrw{}", tw(t.border.width.max(0.25)).max(2));
            let mut x = 0.0;
            let mut col = 0;
            for c in &row.cells {
                let span = c.span.max(1) as usize;
                match c.vmerge {
                    VMerge::Restart => def += "\\clvmgf",
                    VMerge::Continue => def += "\\clvmrg",
                    VMerge::None => {}
                }
                for s in ["t", "l", "b", "r"] {
                    def += &b(s);
                }
                if let Some(s) = c.shading {
                    let i = self.color(s);
                    def += &format!("\\clcbpat{i}");
                }
                x += t.grid[col..(col + span).min(t.grid.len())].iter().sum::<f32>();
                col += span;
                def += &format!("\\cellx{}", tw(x));
            }
            out.push_str(&def);
            out.push('\n');
            for (ci, c) in row.cells.iter().enumerate() {
                let mut p = path.to_vec();
                p.extend([ri, ci]);
                for (bi, blk) in c.blocks.iter().enumerate() {
                    let last = bi + 1 == c.blocks.len();
                    let mut bp = p.clone();
                    bp.push(bi);
                    match blk {
                        Block::Para(para) => self.para(para, &bp, true, if last { "\\cell" } else { "\\par" }, out),
                        // ponytail: nested tables are flattened to their text.
                        Block::Table(_) => out.push_str(if last { "\\pard\\intbl\\cell\n" } else { "" }),
                    }
                }
                if c.blocks.is_empty() {
                    out.push_str("\\pard\\intbl\\cell\n");
                }
            }
            out.push_str(&def);
            out.push_str("\\row\n");
        }
    }

    fn blocks(&mut self, blocks: &[Block], prefix: &[usize], intbl: bool, out: &mut String) {
        for (i, b) in blocks.iter().enumerate() {
            let mut path = prefix.to_vec();
            path.push(i);
            match b {
                Block::Para(p) => self.para(p, &path, intbl, "\\par", out),
                Block::Table(t) => self.table(t, &path, out),
            }
        }
    }
}

fn page_ctrl(pg: &PageSetup, sect: bool) -> String {
    let s = if sect { "sxn" } else { "" };
    let m = |n: &str| if sect { format!("\\marg{n}sxn") } else { format!("\\marg{n}") };
    format!(
        "\\{}{}\\{}{}{}{}{}{}{}{}{}{}{}",
        if sect { "pgw" } else { "paperw" },
        if sect { format!("{s}{}", tw(pg.width)) } else { tw(pg.width).to_string() },
        if sect { "pgh" } else { "paperh" },
        if sect { format!("{s}{}", tw(pg.height)) } else { tw(pg.height).to_string() },
        m("t"),
        tw(pg.margin[0]),
        m("r"),
        tw(pg.margin[1]),
        m("b"),
        tw(pg.margin[2]),
        m("l"),
        tw(pg.margin[3]),
        if pg.landscape() && sect { "\\lndscpsxn" } else { "" }
    )
}

pub fn write(doc: &Document) -> Vec<u8> {
    let (labels, _) = crate::layout::Engine::new().labels(doc);
    let mut w = Writer { doc, fonts: Vec::new(), colors: Vec::new(), labels };
    let mut body = String::new();
    let blocks = &doc.stories[0].blocks;
    let mut start = 0;
    for (i, sec) in doc.set.sections.iter().enumerate() {
        let end = sec.end.min(blocks.len().saturating_sub(1));
        if start > end && i > 0 {
            continue;
        }
        if i > 0 {
            body.push_str(if sec.continuous { "\\sect\\sectd\\sbknone" } else { "\\sect\\sectd" });
        } else {
            body.push_str("\\sectd");
        }
        body.push_str(&page_ctrl(&sec.page, true));
        body.push('\n');
        for (story, tag) in [(sec.header[0], "header"), (sec.footer[0], "footer")] {
            if let Some(s) = story.and_then(|s| doc.stories.get(s)) {
                let mut inner = String::new();
                w.blocks(&s.blocks, &[usize::MAX], false, &mut inner);
                body += &format!("{{\\{tag} {inner}}}\n");
            }
        }
        for (j, b) in blocks[start..=end].iter().enumerate() {
            let path = [0, start + j];
            match b {
                Block::Para(p) => w.para(p, &path, false, "\\par", &mut body),
                Block::Table(t) => w.table(t, &path, &mut body),
            }
        }
        start = end + 1;
    }
    let mut out = String::from("{\\rtf1\\ansi\\ansicpg1252\\deff0\\uc1\n{\\fonttbl");
    for (i, f) in w.fonts.iter().enumerate() {
        out += &format!("{{\\f{i}\\fnil ");
        esc(&mut out, f);
        out += ";}";
    }
    out += "}\n{\\colortbl;";
    for c in &w.colors {
        out += &format!("\\red{}\\green{}\\blue{};", c >> 16 & 0xFF, c >> 8 & 0xFF, c & 0xFF);
    }
    out += "}\n{\\info";
    let m = &doc.set.meta;
    for (v, tag) in [(&m.title, "title"), (&m.author, "author"), (&m.subject, "subject"), (&m.keywords, "keywords")] {
        if !v.is_empty() {
            out += &format!("{{\\{tag} ");
            esc(&mut out, v);
            out += "}";
        }
    }
    out += "}\n";
    out += &page_ctrl(&doc.set.sections[0].page, false);
    out += "\n";
    out += &body;
    out += "}\n";
    out.into_bytes()
}
