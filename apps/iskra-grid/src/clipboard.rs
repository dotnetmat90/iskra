//! The clipboard as other programs write it: tab-separated text and an HTML table (what Excel
//! and LibreOffice put on it). Nothing here touches the window system.

#![allow(dead_code)] // the grid widget calls these when copy and paste are wired (T5.8)

use crate::format::{Locale, display};
use crate::model::{Cell, Doc, Formula, HAlign, Input, Op, Pos, Range, Snap, Style, Value, Workbook, parse_input};
use std::sync::Arc;

/// A cell as it travels: the text it shows, its exact number when the source gave one, and the
/// formatting that survives a trip through HTML.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ClipCell {
    pub text: String,
    pub num: Option<f64>,
    pub style: Style,
}

pub type Clip = Vec<Vec<ClipCell>>;

// ---- copy ----

fn tsv_field(s: &str) -> String {
    if s.contains(['\t', '\n', '\r', '"']) { format!("\"{}\"", s.replace('"', "\"\"")) } else { s.to_string() }
}

/// What the range shows, as tab-separated lines (fields with tabs, quotes or line breaks quoted).
pub fn to_tsv(wb: &Workbook, sheet: usize, r: Range, loc: &Locale) -> String {
    let mut out = String::new();
    for row in r.a.row..=r.b.row {
        let line: Vec<String> = (r.a.col..=r.b.col).map(|col| tsv_field(&shown(wb, sheet, Pos::new(row, col), loc))).collect();
        out.push_str(&line.join("\t"));
        out.push('\n');
    }
    out
}

fn shown(wb: &Workbook, sheet: usize, p: Pos, loc: &Locale) -> String {
    match wb.sheets[sheet].get(p) {
        Some(c) => display(&c.value, wb.styles.get(c.style), loc),
        None => String::new(),
    }
}

fn html_text(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('\n', "<br>")
}

/// The range as an HTML table with the formatting Grid has: bold, italic, underline, strike,
/// text and fill colour, alignment, and the exact number in `x:num` (Excel's own attribute).
pub fn to_html(wb: &Workbook, sheet: usize, r: Range, loc: &Locale) -> String {
    let mut out = String::from("<html><head><meta charset=\"utf-8\"></head><body><table>");
    for row in r.a.row..=r.b.row {
        out.push_str("<tr>");
        for col in r.a.col..=r.b.col {
            let p = Pos::new(row, col);
            let cell = wb.sheets[sheet].get(p);
            let st = cell.map(|c| wb.styles.get(c.style));
            let mut css = String::new();
            let mut add = |k: &str, v: &str| {
                css.push_str(&format!("{k}:{v};"));
            };
            if let Some(st) = st {
                if st.bold {
                    add("font-weight", "700");
                }
                if st.italic {
                    add("font-style", "italic");
                }
                match (st.underline, st.strike) {
                    (true, true) => add("text-decoration", "underline line-through"),
                    (true, false) => add("text-decoration", "underline"),
                    (false, true) => add("text-decoration", "line-through"),
                    _ => {}
                }
                if let Some(c) = st.color {
                    add("color", &format!("#{c:06X}"));
                }
                if let Some(c) = st.fill {
                    add("background", &format!("#{c:06X}"));
                }
                match st.halign {
                    HAlign::Left => add("text-align", "left"),
                    HAlign::Center => add("text-align", "center"),
                    HAlign::Right => add("text-align", "right"),
                    HAlign::General => {}
                }
            }
            out.push_str("<td");
            if let Some(Cell { value: Value::Num(n), .. }) = cell {
                out.push_str(&format!(" x:num=\"{}\"", crate::numfmt::num_to_text(*n)));
            }
            if !css.is_empty() {
                out.push_str(&format!(" style=\"{css}\""));
            }
            out.push('>');
            out.push_str(&html_text(&shown(wb, sheet, p, loc)));
            out.push_str("</td>");
        }
        out.push_str("</tr>");
    }
    out.push_str("</table></body></html>");
    out
}

// ---- reading what is on the clipboard ----

/// Tab-separated text: quoted fields may hold tabs, line breaks and doubled quotes. A final
/// line break does not start another row.
pub fn parse_tsv(s: &str) -> Clip {
    let (mut rows, mut row, mut f) = (vec![], vec![], String::new());
    let (mut quoted, mut was_quoted, mut at_start) = (false, false, true);
    let mut it = s.chars().peekable();
    let end = |row: &mut Vec<ClipCell>, f: &mut String| {
        row.push(ClipCell { text: std::mem::take(f), ..Default::default() });
    };
    while let Some(c) = it.next() {
        match c {
            '"' if quoted => {
                if it.peek() == Some(&'"') {
                    it.next();
                    f.push('"');
                } else {
                    quoted = false;
                }
            }
            '"' if at_start => (quoted, was_quoted, at_start) = (true, true, false),
            _ if quoted => f.push(c),
            '\t' => {
                end(&mut row, &mut f);
                (at_start, was_quoted) = (true, false);
            }
            '\r' => {}
            '\n' => {
                end(&mut row, &mut f);
                rows.push(std::mem::take(&mut row));
                (at_start, was_quoted) = (true, false);
            }
            _ => {
                f.push(c);
                at_start = false;
            }
        }
    }
    if !row.is_empty() || !f.is_empty() || was_quoted {
        end(&mut row, &mut f);
        rows.push(row);
    }
    rows
}

fn entity(name: &str) -> Option<char> {
    match name {
        "amp" => Some('&'),
        "lt" => Some('<'),
        "gt" => Some('>'),
        "quot" => Some('"'),
        "apos" => Some('\''),
        "nbsp" => Some('\u{a0}'),
        n => {
            let n = n.strip_prefix('#')?;
            let code = match n.strip_prefix(['x', 'X']) {
                Some(h) => u32::from_str_radix(h, 16).ok()?,
                None => n.parse().ok()?,
            };
            char::from_u32(code)
        }
    }
}

fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        match rest.find(';').filter(|&j| j <= 10).and_then(|j| entity(&rest[1..j]).map(|c| (c, j))) {
            Some((c, j)) => {
                out.push(c);
                rest = &rest[j + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// `name="v"`, `name='v'` and `name=v` out of a tag's attributes (names compared lowercase).
fn attrs(tag: &str) -> Vec<(String, String)> {
    let b = tag.as_bytes();
    let (mut i, mut out) = (0, vec![]);
    // Skip the tag name.
    while i < b.len() && !b[i].is_ascii_whitespace() {
        i += 1;
    }
    while i < b.len() {
        while i < b.len() && (b[i].is_ascii_whitespace() || b[i] == b'/') {
            i += 1;
        }
        let s = i;
        while i < b.len() && !b[i].is_ascii_whitespace() && b[i] != b'=' && b[i] != b'/' {
            i += 1;
        }
        let name = tag[s..i].to_ascii_lowercase();
        while i < b.len() && b[i].is_ascii_whitespace() {
            i += 1;
        }
        let mut val = String::new();
        if i < b.len() && b[i] == b'=' {
            i += 1;
            while i < b.len() && b[i].is_ascii_whitespace() {
                i += 1;
            }
            if i < b.len() && (b[i] == b'"' || b[i] == b'\'') {
                let q = b[i];
                let s = i + 1;
                i = s;
                while i < b.len() && b[i] != q {
                    i += 1;
                }
                val = unescape(&tag[s..i]);
                i += 1;
            } else {
                let s = i;
                while i < b.len() && !b[i].is_ascii_whitespace() {
                    i += 1;
                }
                val = unescape(&tag[s..i]);
            }
        }
        if !name.is_empty() {
            out.push((name, val));
        }
    }
    out
}

fn color(v: &str) -> Option<u32> {
    let v = v.trim().trim_start_matches('#');
    match v.len() {
        6 => u32::from_str_radix(v, 16).ok(),
        3 => u32::from_str_radix(v, 16).ok().map(|n| ((n >> 8) * 17) << 16 | (((n >> 4) & 15) * 17) << 8 | ((n & 15) * 17)),
        _ => None,
    }
    .or_else(|| {
        let l = v.to_ascii_lowercase();
        let n = l.strip_prefix("rgb(")?.strip_suffix(')')?;
        let p: Vec<u32> = n.split(',').filter_map(|x| x.trim().parse().ok()).collect();
        (p.len() == 3).then(|| p[0] << 16 | p[1] << 8 | p[2])
    })
    .or(match v.to_ascii_lowercase().as_str() {
        "red" => Some(0xFF0000),
        "blue" => Some(0x0000FF),
        "green" => Some(0x008000),
        "yellow" => Some(0xFFFF00),
        "white" => Some(0xFFFFFF),
        _ => None,
    })
    // Black is "automatic" in the model.
    .filter(|&c| c != 0)
}

/// Applies a CSS declaration list (`font-weight:700;color:#f00`) to a style.
fn css(style: &mut Style, decls: &str) {
    for d in decls.split(';') {
        let Some((k, v)) = d.split_once(':') else { continue };
        let (k, v) = (k.trim().to_ascii_lowercase(), v.trim().to_ascii_lowercase());
        match k.as_str() {
            "font-weight" => style.bold = v == "bold" || v.parse::<u32>().is_ok_and(|n| n >= 600),
            "font-style" => style.italic = v == "italic" || v == "oblique",
            "text-decoration" | "text-decoration-line" => {
                style.underline |= v.contains("underline");
                style.strike |= v.contains("line-through");
            }
            "color" => style.color = color(&v),
            "background" | "background-color" => {
                // "background:#FFFF00 none repeat" and "background:white": take the colour word.
                style.fill = v.split_whitespace().find_map(color);
            }
            "text-align" => {
                style.halign = match v.as_str() {
                    "left" => HAlign::Left,
                    "center" => HAlign::Center,
                    "right" => HAlign::Right,
                    _ => HAlign::General,
                }
            }
            "white-space" => style.wrap |= v == "normal" || v == "pre-wrap",
            _ => {}
        }
    }
}

/// The first table in an HTML fragment (CF_HTML headers, conditional comments, unquoted
/// attributes, `<br>` and entities included).
pub fn parse_html(html: &str) -> Clip {
    let (mut rows, mut row): (Clip, Vec<ClipCell>) = (vec![], vec![]);
    let mut cell: Option<ClipCell> = None;
    let mut buf = String::new();
    // Open font-like wrappers inside a cell, as (tag, previous style) to restore on close.
    let mut stack: Vec<(String, Style)> = vec![];
    let (mut depth, mut seen_table) = (0usize, false);
    let mut i = 0;
    let b = html.as_bytes();
    let mut skip_to_end_of: Option<&str> = None;
    // Whitespace runs in the source are one space; <br> is a real line break.
    let flush = |buf: &mut String, cell: &mut Option<ClipCell>| {
        if let Some(c) = cell {
            let mut prev_space = c.text.ends_with([' ', '\n']) || c.text.is_empty();
            for ch in buf.chars() {
                if ch.is_whitespace() && ch != '\u{a0}' {
                    if !prev_space {
                        c.text.push(' ');
                    }
                    prev_space = true;
                } else {
                    c.text.push(ch);
                    prev_space = false;
                }
            }
        }
        buf.clear();
    };
    let close_cell = |cell: &mut Option<ClipCell>, row: &mut Vec<ClipCell>, buf: &mut String, stack: &mut Vec<(String, Style)>| {
        flush(buf, cell);
        stack.clear();
        if let Some(mut c) = cell.take() {
            c.text = c.text.trim_matches([' ', '\n']).to_string();
            row.push(c);
        }
    };
    while i < b.len() {
        if b[i] != b'<' {
            let j = html[i..].find('<').map_or(b.len(), |n| i + n);
            if skip_to_end_of.is_none() && depth == 1 && cell.is_some() {
                buf.push_str(&unescape(&html[i..j]));
            }
            i = j;
            continue;
        }
        if html[i..].starts_with("<!--") {
            i = html[i..].find("-->").map_or(b.len(), |n| i + n + 3);
            continue;
        }
        let Some(end) = html[i..].find('>').map(|n| i + n) else { break };
        let tag = &html[i + 1..end];
        i = end + 1;
        if tag.starts_with(['!', '?']) {
            continue;
        }
        let closing = tag.starts_with('/');
        let name_src = tag.trim_start_matches('/');
        let name: String = name_src.chars().take_while(|c| c.is_ascii_alphanumeric()).collect::<String>().to_ascii_lowercase();
        if let Some(sk) = skip_to_end_of {
            if closing && name == sk {
                skip_to_end_of = None;
            }
            continue;
        }
        match (name.as_str(), closing) {
            ("style" | "script" | "head", false) => skip_to_end_of = Some(if name == "style" { "style" } else if name == "script" { "script" } else { "head" }),
            ("table", false) => {
                if seen_table && depth == 0 {
                    break;
                }
                depth += 1;
                seen_table = true;
            }
            ("table", true) => {
                if depth == 1 {
                    close_cell(&mut cell, &mut row, &mut buf, &mut stack);
                    if !row.is_empty() {
                        rows.push(std::mem::take(&mut row));
                    }
                    break;
                }
                depth = depth.saturating_sub(1);
            }
            ("tr", false) if depth == 1 => {
                close_cell(&mut cell, &mut row, &mut buf, &mut stack);
                if !row.is_empty() {
                    rows.push(std::mem::take(&mut row));
                }
            }
            ("tr", true) if depth == 1 => {
                close_cell(&mut cell, &mut row, &mut buf, &mut stack);
                rows.push(std::mem::take(&mut row));
            }
            ("td" | "th", false) if depth == 1 => {
                close_cell(&mut cell, &mut row, &mut buf, &mut stack);
                let a = attrs(tag);
                let get = |k: &str| a.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
                let mut c = ClipCell::default();
                if name == "th" {
                    c.style.bold = true;
                }
                match get("align") {
                    Some("left") => c.style.halign = HAlign::Left,
                    Some("center") => c.style.halign = HAlign::Center,
                    Some("right") => c.style.halign = HAlign::Right,
                    _ => {}
                }
                if let Some(v) = get("bgcolor") {
                    c.style.fill = color(v);
                }
                if let Some(s) = get("style") {
                    css(&mut c.style, s);
                }
                // Excel: x:num="1234.5"; LibreOffice: sdval="1234.5".
                c.num = get("x:num").or(get("sdval")).and_then(|v| v.trim().parse::<f64>().ok()).filter(|n| n.is_finite());
                let span = get("colspan").and_then(|v| v.parse::<usize>().ok()).unwrap_or(1).clamp(1, 1000);
                cell = Some(c);
                if span > 1 {
                    // A spanned cell covers the columns to its right: they are empty here.
                    let pending = span - 1;
                    stack.push((format!("span{pending}"), Style::default()));
                }
            }
            ("td" | "th", true) if depth == 1 => {
                let span = stack.iter().find_map(|(n, _)| n.strip_prefix("span")?.parse::<usize>().ok());
                close_cell(&mut cell, &mut row, &mut buf, &mut stack);
                row.extend(std::iter::repeat_n(ClipCell::default(), span.unwrap_or(0)));
            }
            ("br", _) if depth == 1 && cell.is_some() => {
                flush(&mut buf, &mut cell);
                if let Some(c) = &mut cell {
                    c.text.push('\n');
                }
            }
            (tag_name, false) if depth == 1 && cell.is_some() && matches!(tag_name, "b" | "strong" | "i" | "em" | "u" | "s" | "strike" | "del" | "font" | "span") => {
                flush(&mut buf, &mut cell);
                let c = cell.as_mut().unwrap();
                stack.push((name.clone(), c.style.clone()));
                match tag_name {
                    "b" | "strong" => c.style.bold = true,
                    "i" | "em" => c.style.italic = true,
                    "u" => c.style.underline = true,
                    "s" | "strike" | "del" => c.style.strike = true,
                    _ => {
                        let a = attrs(tag);
                        for (k, v) in &a {
                            match k.as_str() {
                                "color" => c.style.color = color(v),
                                "style" => css(&mut c.style, v),
                                _ => {}
                            }
                        }
                    }
                }
            }
            (tag_name, true) if depth == 1 && cell.is_some() && matches!(tag_name, "b" | "strong" | "i" | "em" | "u" | "s" | "strike" | "del" | "font" | "span") => {
                flush(&mut buf, &mut cell);
                if let Some(at) = stack.iter().rposition(|(n, _)| *n == name) {
                    // Style is per cell here, not per run: closing keeps the cell's look.
                    stack.truncate(at);
                }
            }
            _ => {}
        }
    }
    close_cell(&mut cell, &mut row, &mut buf, &mut stack);
    if !row.is_empty() {
        rows.push(row);
    }
    rows
}

/// What to paste: the HTML table if there is one (it carries formatting), else the text.
pub fn read(html: Option<&str>, text: Option<&str>) -> Clip {
    if let Some(h) = html {
        let c = parse_html(h);
        if !c.is_empty() {
            return c;
        }
    }
    text.map(parse_tsv).unwrap_or_default()
}

// ---- paste ----

/// The op that puts `clip` with its top-left cell at `at`. Text is read as if typed (numbers,
/// percentages, TRUE/FALSE, "=formulas"); an exact number from the source wins over the text.
pub fn paste(doc: &mut Doc, sheet: usize, at: Pos, clip: &Clip, loc: &Locale) -> Option<Op> {
    let mut changes = vec![];
    for (dr, row) in clip.iter().enumerate() {
        for (dc, c) in row.iter().enumerate() {
            let (r, col) = (at.row + dr as u32, at.col + dc as u32);
            if r >= crate::model::MAX_ROWS || col >= crate::model::MAX_COLS {
                continue;
            }
            let p = Pos::new(r, col);
            let before = doc.wb.sheets[sheet].snap(p);
            let mut style = c.style.clone();
            let mut after = Snap::default();
            let input = match c.num {
                Some(n) => Input::Value(Value::Num(n), None),
                None => parse_input(&c.text, loc.decimal),
            };
            match input {
                Input::Empty => {}
                Input::Value(v, fmt) => {
                    if let (Some(f), true) = (fmt, style.numfmt.is_empty()) {
                        style.numfmt = f.into();
                    }
                    after.cell = Some(Cell { value: v, style: 0 });
                }
                Input::Formula(src) => {
                    after.cell = Some(Cell { value: Value::Empty, style: 0 });
                    after.formula = Some(Arc::new(Formula::new(src)));
                }
            }
            let id = doc.wb.styles.intern(style);
            match &mut after.cell {
                Some(cell) => cell.style = id,
                None if id != 0 => after.cell = Some(Cell { value: Value::Empty, style: id }),
                None => {}
            }
            if before != after {
                changes.push((p, before, after));
            }
        }
    }
    (!changes.is_empty()).then_some(Op::Cells { sheet, changes })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Excel puts a CF_HTML header, conditional comments, unquoted attributes and `x:num` on it.
    const EXCEL: &str = "Version:0.9\r\nStartHTML:0000000105\r\nEndHTML:0000001000\r\nStartFragment:0000000141\r\nEndFragment:0000000900\r\n<html xmlns:o=\"urn:schemas-microsoft-com:office:office\"\r\nxmlns:x=\"urn:schemas-microsoft-com:office:excel\">\r\n<head><meta name=ProgId content=Excel.Sheet>\r\n<style>\r\n<!--table\r\n\t{mso-displayed-decimal-separator:\"\\,\";}\r\ntd {text-align:center}\r\n-->\r\n</style></head>\r\n<body>\r\n<!--StartFragment-->\r\n<table border=0 cellpadding=0 cellspacing=0 width=192 style='border-collapse:collapse;width:144pt'>\r\n <col width=64 span=3 style='width:48pt'>\r\n <tr height=20 style='height:15.0pt'>\r\n  <td height=20 class=xl65 width=64 style='height:15.0pt;width:48pt'>Nazwa</td>\r\n  <td class=xl66 align=right x:num=\"1234.5\" style='font-weight:700;background:#FFFF00'>1&nbsp;234,50</td>\r\n  <td class=xl67 x:str=\"'007\" style='color:red'>007</td>\r\n </tr>\r\n <tr height=20>\r\n  <td height=20 class=xl65 colspan=2 style='mso-ignore:colspan'>a &amp; b &lt;c&gt;<br>druga linia</td>\r\n  <td class=xl68 x:num=\"45292\" x:fmla=\"=A1+1\">01.01.2024</td>\r\n </tr>\r\n</table>\r\n<![if supportMisalignedColumns]>\r\n<tr height=0 style='display:none'><td width=64 style='width:48pt'></td></tr>\r\n<![endif]>\r\n<!--EndFragment-->\r\n</body></html>";

    /// LibreOffice Calc: quoted attributes, `sdval` / `sdnum`, <font> and <b> inside cells.
    const LO: &str = "<!DOCTYPE html>\n<html><head><meta http-equiv=\"content-type\" content=\"text/html; charset=utf-8\"/><title></title>\n<style type=\"text/css\">\n\tbody,div,table,thead,tbody,tfoot,tr,th,td,p { font-family:\"Liberation Sans\"; font-size:x-small }\n</style></head>\n<body>\n<table cellspacing=\"0\" border=\"0\">\n\t<colgroup width=\"85\"></colgroup>\n\t<tr>\n\t\t<td style=\"border-top: 1px solid #000000\" height=\"17\" align=\"left\"><b>Nazwa</b></td>\n\t\t<td style=\"border-top: 1px solid #000000\" align=\"right\" sdval=\"1234.5\" sdnum=\"1045;0;#,##0.00\"><font color=\"#FF0000\">1 234,50</font></td>\n\t\t<td bgcolor=\"#FFFF00\" align=\"center\"><i>dwa</i> <u>słowa</u></td>\n\t</tr>\n\t<tr>\n\t\t<td align=\"left\">x</td><td align=\"left\"><br></td><td align=\"left\" sdval=\"1\" sdnum=\"1033;\">TRUE</td>\n\t</tr>\n</table>\n<!-- ************************************************************************** -->\n</body></html>";

    #[test]
    fn excel_html() {
        let c = parse_html(EXCEL);
        assert_eq!(c.len(), 2, "{c:?}");
        assert_eq!(c[0][0].text, "Nazwa");
        assert_eq!(c[0][1].num, Some(1234.5));
        assert!(c[0][1].style.bold && c[0][1].style.fill == Some(0xFFFF00) && c[0][1].style.halign == HAlign::Right);
        assert_eq!(c[0][1].text, "1\u{a0}234,50");
        assert_eq!(c[0][2].text, "007");
        assert_eq!(c[0][2].style.color, Some(0xFF0000));
        // The spanned cell covers a column: row 2 has three cells.
        assert_eq!(c[1].len(), 3);
        assert_eq!(c[1][0].text, "a & b <c>\ndruga linia");
        assert_eq!(c[1][2].num, Some(45292.0));
        // Nothing from outside the table (the conditional <tr>) came in.
        assert_eq!(c[0].len(), 3);
    }

    #[test]
    fn libreoffice_html() {
        let c = parse_html(LO);
        assert_eq!(c.len(), 2, "{c:?}");
        assert!(c[0][0].style.bold && c[0][0].style.halign == HAlign::Left);
        assert_eq!(c[0][1].num, Some(1234.5));
        assert_eq!(c[0][1].style.color, Some(0xFF0000));
        assert_eq!(c[0][2].style.fill, Some(0xFFFF00));
        assert_eq!(c[0][2].text, "dwa słowa");
        assert!(c[0][2].style.italic || c[0][2].style.underline);
        assert_eq!(c[1][1].text, "");
        assert_eq!(c[1][2].text, "TRUE");
    }

    #[test]
    fn tsv_quoting() {
        let c = parse_tsv("a\t\"b\tc\"\t\"x \"\"y\"\"\"\r\n1\t2\t\n");
        assert_eq!(c.len(), 2);
        assert_eq!(c[0].iter().map(|x| x.text.as_str()).collect::<Vec<_>>(), ["a", "b\tc", "x \"y\""]);
        assert_eq!(c[1].len(), 3);
        assert_eq!(tsv_field("b\tc"), "\"b\tc\"");
        assert_eq!(tsv_field("x \"y\""), "\"x \"\"y\"\"\"");
    }

    #[test]
    fn copy_then_paste_keeps_values_and_looks() {
        let mut d = Doc::new();
        let st = d.wb.styles.intern(Style { bold: true, fill: Some(0xE9E2D6), numfmt: "#,##0.00".into(), ..Style::default() });
        d.wb.sheets[0].load([(Pos::new(0, 0), Cell { value: Value::Num(1234.5), style: st }), (Pos::new(0, 1), Cell { value: Value::text("a\nb & <c>"), style: 0 })]);
        let r = Range::new(Pos::new(0, 0), Pos::new(0, 1));
        let loc = Locale::EN;
        assert_eq!(to_tsv(&d.wb, 0, r, &loc), "1,234.50\t\"a\nb & <c>\"\n");
        let html = to_html(&d.wb, 0, r, &loc);
        let clip = read(Some(&html), None);
        assert_eq!(clip[0][0].num, Some(1234.5));
        assert!(clip[0][0].style.bold && clip[0][0].style.fill == Some(0xE9E2D6));
        assert_eq!(clip[0][1].text, "a\nb & <c>");
        let op = paste(&mut d, 0, Pos::new(3, 2), &clip, &loc).unwrap();
        d.exec(vec![op]);
        assert_eq!(d.wb.sheets[0].value(Pos::new(3, 2)), &Value::Num(1234.5));
        assert!(d.wb.styles.get(d.wb.sheets[0].get(Pos::new(3, 2)).unwrap().style).bold);
        assert_eq!(d.wb.sheets[0].value(Pos::new(3, 3)), &Value::text("a\nb & <c>"));
        // Plain text pastes as if typed: numbers, comma decimals, formulas.
        let clip = read(None, Some("3,5\t=A1+1\nabc\t12%\n"));
        let op = paste(&mut d, 0, Pos::new(10, 0), &clip, &Locale::PL).unwrap();
        d.exec(vec![op]);
        assert_eq!(d.wb.sheets[0].value(Pos::new(10, 0)), &Value::Num(3.5));
        assert_eq!(d.wb.sheets[0].formula(Pos::new(10, 1)).unwrap().src, "A1+1");
        assert_eq!(d.wb.sheets[0].value(Pos::new(11, 1)), &Value::Num(0.12));
    }
}
