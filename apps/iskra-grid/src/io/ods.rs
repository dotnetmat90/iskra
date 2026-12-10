//! .ods: read with calamine, written by hand (a zip of content.xml, styles.xml and friends).

use super::{FileCell, fill};
use crate::format::Locale;
use crate::formula::{self, lexer::Tok, parser::cell_ref};
use crate::model::{ErrKind, HAlign, Pos, Sheet, Style, Value, Workbook};
use calamine::{Data, Ods, Reader, open_workbook_from_rs};
use iskra_office_core::xml::esc;
use std::io::{Cursor, Write};

// ---- formulas: ODF writes [.A1:.B2] and ; where Excel writes A1:B2 and , ----

fn sheet_name(s: &str) -> String {
    let s = s.trim_start_matches('$');
    s.strip_prefix('\'').and_then(|x| x.strip_suffix('\'')).map(|x| x.replace("''", "'")).unwrap_or_else(|| s.to_string())
}

fn quote_sheet(s: &str) -> String {
    if s.chars().all(|c| c.is_alphanumeric() || c == '_') && !s.starts_with(|c: char| c.is_ascii_digit()) { s.to_string() } else { format!("'{}'", s.replace('\'', "''")) }
}

/// "of:=SUM([.A1:.B2];[$Other.C3])" → "SUM(A1:B2,Other!C3)".
pub fn ods_to_excel(f: &str) -> String {
    let f = f.trim();
    let f = f.split_once(':').filter(|(p, _)| p.chars().all(|c| c.is_ascii_alphabetic())).map_or(f, |(_, r)| r);
    let f = f.strip_prefix('=').unwrap_or(f);
    let (mut out, mut quote) = (String::new(), false);
    let mut it = f.chars().peekable();
    while let Some(c) = it.next() {
        match c {
            '"' => {
                quote = !quote;
                out.push(c);
            }
            _ if quote => out.push(c),
            '[' => {
                let mut inner = String::new();
                let mut q = false;
                for c in it.by_ref() {
                    if c == '\'' {
                        q = !q;
                    }
                    if c == ']' && !q {
                        break;
                    }
                    inner.push(c);
                }
                // One side: "$Sheet.A1" or ".A1"; a range has the second side after ':'.
                let side = |x: &str| -> (String, String) {
                    let split = if x.starts_with('\'') || x.starts_with("$'") {
                        let start = x.find('\'').unwrap();
                        let mut j = start + 1;
                        let b = x.as_bytes();
                        while j < b.len() && !(b[j] == b'\'' && b.get(j + 1) != Some(&b'\'')) {
                            j += if b[j] == b'\'' { 2 } else { 1 };
                        }
                        x[j.min(x.len())..].find('.').map(|d| d + j)
                    } else {
                        x.find('.')
                    };
                    match split {
                        Some(d) => (sheet_name(&x[..d]), x[d + 1..].to_string()),
                        None => (String::new(), x.to_string()),
                    }
                };
                let (a, b) = inner.split_once(':').map_or((inner.as_str(), None), |(a, b)| (a, Some(b)));
                let (sh, ca) = side(a);
                if !sh.is_empty() {
                    out.push_str(&quote_sheet(&sh));
                    out.push('!');
                }
                out.push_str(&ca);
                if let Some(b) = b {
                    out.push(':');
                    out.push_str(&side(b).1);
                }
            }
            ';' => out.push(','),
            c => out.push(c),
        }
    }
    out
}

/// "SUM(A1:B2,Other!C3)" → "SUM([.A1:.B2];[$Other.C3])".
pub fn excel_to_ods(f: &str) -> String {
    let Ok(toks) = formula::lexer::lex(f) else { return f.to_string() };
    let mut out = String::new();
    let mut i = 0;
    let word_ref = |t: Option<&Tok>| -> Option<String> {
        match t {
            Some(Tok::Word(w)) if cell_ref(w).is_some() => Some(w.clone()),
            _ => None,
        }
    };
    while i < toks.len() {
        // [sheet !] ref [: ref]
        let (sheet, j) = match (&toks.get(i), toks.get(i + 1)) {
            (Some(Tok::Word(w)), Some(Tok::Bang)) | (Some(Tok::Quoted(w)), Some(Tok::Bang)) => (Some(w.clone()), i + 2),
            _ => (None, i),
        };
        if let Some(a) = word_ref(toks.get(j)).filter(|_| !matches!(toks.get(j + 1), Some(Tok::LParen))) {
            let mut r = String::from("[");
            if let Some(s) = &sheet {
                r.push_str(&format!("${}.", if s.chars().all(|c| c.is_alphanumeric() || c == '_') { s.clone() } else { format!("'{s}'") }));
            } else {
                r.push('.');
            }
            r.push_str(&a);
            let mut next = j + 1;
            if matches!(toks.get(next), Some(Tok::Colon)) {
                if let Some(b) = word_ref(toks.get(next + 1)) {
                    r.push_str(&format!(":.{b}"));
                    next += 2;
                }
            }
            r.push(']');
            out.push_str(&r);
            i = next;
            continue;
        }
        match &toks[i] {
            Tok::Num(n) => out.push_str(&crate::numfmt::num_to_text(*n)),
            Tok::Str(s) => out.push_str(&format!("\"{}\"", s.replace('"', "\"\""))),
            Tok::Word(w) => out.push_str(w),
            Tok::Quoted(w) => out.push_str(&format!("'{w}'")),
            Tok::Err(e) => out.push_str(e.as_str()),
            Tok::Op(o) => out.push_str(o),
            Tok::Pct => out.push('%'),
            Tok::LParen => out.push('('),
            Tok::RParen => out.push(')'),
            Tok::LBrace => out.push('{'),
            Tok::RBrace => out.push('}'),
            Tok::Comma | Tok::Semi => out.push(';'),
            Tok::Colon => out.push(':'),
            Tok::Bang => out.push('!'),
        }
        i += 1;
    }
    out
}

// ---- reading ----

pub fn read(bytes: &[u8]) -> Result<Workbook, String> {
    let mut book: Ods<_> = open_workbook_from_rs(Cursor::new(bytes)).map_err(|e| format!("not an .ods: {e}"))?;
    let mut wb = Workbook::new();
    wb.sheets.clear();
    for name in book.sheet_names() {
        let vals = book.worksheet_range(&name).map_err(|e| e.to_string())?;
        let forms = book.worksheet_formula(&name).map_err(|e| e.to_string())?;
        let mut sheet = Sheet::new(name.clone());
        let mut cells = vec![];
        let (r0, c0) = vals.start().unwrap_or((0, 0));
        for (i, row) in vals.rows().enumerate() {
            for (j, d) in row.iter().enumerate() {
                let mut style = Style::default();
                let value = match d {
                    Data::Empty => continue,
                    Data::Int(n) => Value::Num(*n as f64),
                    Data::Float(n) => Value::Num(*n),
                    Data::String(s) => Value::text(s.clone()),
                    Data::Bool(b) => Value::Bool(*b),
                    Data::DateTime(t) => {
                        let n = t.as_f64();
                        style.numfmt = if n.fract() == 0.0 { "yyyy-mm-dd" } else { "yyyy-mm-dd hh:mm:ss" }.into();
                        Value::Num(n)
                    }
                    Data::DateTimeIso(s) | Data::DurationIso(s) => Value::text(s.clone()),
                    Data::Error(_) => Value::Err(ErrKind::Value),
                };
                cells.push(FileCell { pos: Pos::new(r0 + i as u32, c0 + j as u32), value, formula: None, style });
            }
        }
        let (fr0, fc0) = forms.start().unwrap_or((0, 0));
        for (i, row) in forms.rows().enumerate() {
            for (j, f) in row.iter().enumerate() {
                if f.is_empty() {
                    continue;
                }
                let pos = Pos::new(fr0 + i as u32, fc0 + j as u32);
                let f = ods_to_excel(f);
                match cells.iter_mut().find(|c| c.pos == pos) {
                    Some(c) => c.formula = Some(f),
                    None => cells.push(FileCell { pos, value: Value::Empty, formula: Some(f), style: Style::default() }),
                }
            }
        }
        fill(&mut wb, &mut sheet, cells);
        wb.sheets.push(sheet);
    }
    for (n, r) in book.defined_names() {
        wb.names.insert(n.to_uppercase(), ods_to_excel(r));
    }
    if wb.sheets.is_empty() {
        wb.sheets.push(Sheet::new("Sheet1"));
    }
    Ok(wb)
}

// ---- writing ----

fn hex(c: u32) -> String {
    format!("#{c:06x}")
}

/// An ODF number style for the simple codes (0, 0.00, #,##0.00, 0%, dates); None: General.
fn data_style(name: &str, code: &str) -> Option<String> {
    let c = code.split(';').next()?.trim();
    if c.is_empty() || c.eq_ignore_ascii_case("general") {
        return None;
    }
    if crate::numfmt::is_date_code(c) {
        let mut out = format!("<number:date-style style:name=\"{name}\">");
        let chars: Vec<char> = c.chars().collect();
        let mut i = 0;
        let mut seen_time = false;
        while i < chars.len() {
            let ch = chars[i].to_ascii_lowercase();
            let n = chars[i..].iter().take_while(|x| x.to_ascii_lowercase() == ch).count();
            let long = n >= 2;
            match ch {
                'y' => out.push_str(&format!("<number:year{}/>", if n >= 4 { " number:style=\"long\"" } else { "" })),
                'm' if seen_time => out.push_str("<number:minutes number:style=\"long\"/>"),
                'm' => out.push_str(&format!("<number:month{}{}/>", if long { " number:style=\"long\"" } else { "" }, if n >= 3 { " number:textual=\"true\"" } else { "" })),
                'd' => out.push_str(&format!("<number:day{}/>", if long { " number:style=\"long\"" } else { "" })),
                'h' => {
                    seen_time = true;
                    out.push_str("<number:hours number:style=\"long\"/>")
                }
                's' => out.push_str("<number:seconds number:style=\"long\"/>"),
                _ => {
                    out.push_str(&format!("<number:text>{}</number:text>", esc(&chars[i..i + n].iter().collect::<String>())));
                }
            }
            i += n;
        }
        out.push_str("</number:date-style>");
        return Some(out);
    }
    let percent = c.ends_with('%');
    let body = c.trim_end_matches('%');
    if !body.chars().all(|x| matches!(x, '0' | '#' | ',' | '.' | '?')) {
        return None;
    }
    let dec = body.split_once('.').map_or(0, |(_, d)| d.len());
    let grouping = body.contains(',');
    let num = format!("<number:number number:decimal-places=\"{dec}\" number:min-integer-digits=\"1\"{}/>", if grouping { " number:grouping=\"true\"" } else { "" });
    Some(if percent {
        format!("<number:percentage-style style:name=\"{name}\">{num}<number:text>%</number:text></number:percentage-style>")
    } else {
        format!("<number:number-style style:name=\"{name}\">{num}</number:number-style>")
    })
}

pub fn write(wb: &Workbook) -> Result<Vec<u8>, String> {
    let loc = Locale::EN;
    // Styles: one data style per number format, one cell style per interned style used.
    let mut data = String::new();
    let mut cells_styles = String::new();
    let mut used = std::collections::BTreeSet::new();
    for sh in &wb.sheets {
        for (_, c) in sh.iter() {
            if c.style != 0 {
                used.insert(c.style);
            }
        }
    }
    let mut fmt_names: std::collections::HashMap<String, Option<String>> = Default::default();
    for id in &used {
        let st = wb.styles.get(*id);
        let dn = if st.numfmt.is_empty() {
            None
        } else {
            let n = fmt_names.len();
            fmt_names.entry(st.numfmt.to_string()).or_insert_with(|| {
                let name = format!("N{n}");
                data_style(&name, &st.numfmt).map(|s| {
                    data.push_str(&s);
                    name
                })
            }).clone()
        };
        let mut x = format!("<style:style style:name=\"ce{id}\" style:family=\"table-cell\"{}>", dn.map_or(String::new(), |n| format!(" style:data-style-name=\"{n}\"")));
        let mut cellp = String::new();
        if let Some(f) = st.fill {
            cellp.push_str(&format!(" fo:background-color=\"{}\"", hex(f)));
        }
        if st.wrap {
            cellp.push_str(" fo:wrap-option=\"wrap\"");
        }
        let names = ["left", "top", "right", "bottom"];
        for (i, b) in st.borders.iter().enumerate() {
            if b.style != 0 {
                let w = match b.style { 2 => "1.5pt", 3 => "2.25pt", 6 => "1.5pt", _ => "0.75pt" };
                let kind = match b.style { 4 => "dashed", 5 => "dotted", 6 => "double", _ => "solid" };
                cellp.push_str(&format!(" fo:border-{}=\"{w} {kind} {}\"", names[i], hex(b.color)));
            }
        }
        if !cellp.is_empty() {
            x.push_str(&format!("<style:table-cell-properties{cellp}/>"));
        }
        let mut text = String::new();
        if st.bold {
            text.push_str(" fo:font-weight=\"bold\"");
        }
        if st.italic {
            text.push_str(" fo:font-style=\"italic\"");
        }
        if st.underline {
            text.push_str(" style:text-underline-style=\"solid\" style:text-underline-width=\"auto\" style:text-underline-color=\"font-color\"");
        }
        if st.strike {
            text.push_str(" style:text-line-through-style=\"solid\"");
        }
        if let Some(c) = st.color {
            text.push_str(&format!(" fo:color=\"{}\"", hex(c)));
        }
        if let Some(f) = &st.font {
            text.push_str(&format!(" style:font-name=\"{}\" fo:font-family=\"{}\"", esc(f), esc(f)));
        }
        if st.size != 0 {
            text.push_str(&format!(" fo:font-size=\"{}pt\"", st.size as f64 / 10.0));
        }
        if !text.is_empty() {
            x.push_str(&format!("<style:text-properties{text}/>"));
        }
        match st.halign {
            HAlign::General => {}
            a => x.push_str(&format!("<style:paragraph-properties fo:text-align=\"{}\"/>", match a { HAlign::Left => "start", HAlign::Center => "center", _ => "end" })),
        }
        x.push_str("</style:style>");
        cells_styles.push_str(&x);
    }
    let mut body = String::new();
    let mut col_styles = String::new();
    for (si, sh) in wb.sheets.iter().enumerate() {
        body.push_str(&format!("<table:table table:name=\"{}\">", esc(&sh.name)));
        let end = sh.used();
        let (rows, cols) = end.map_or((0, 0), |e| (e.row + 1, e.col + 1));
        let widest = sh.cols.overrides().map(|(i, _)| i + 1).max().unwrap_or(0).max(cols);
        for c in 0..widest {
            match sh.cols.custom(c) {
                Some(w) => {
                    col_styles.push_str(&format!("<style:style style:name=\"co{si}_{c}\" style:family=\"table-column\"><style:table-column-properties style:column-width=\"{:.3}cm\"/></style:style>", w / 96.0 * 2.54));
                    body.push_str(&format!("<table:table-column table:style-name=\"co{si}_{c}\"/>"));
                }
                None => body.push_str("<table:table-column/>"),
            }
        }
        let merged: std::collections::HashMap<(u32, u32), (u32, u32)> = sh.merges.iter().map(|m| ((m.a.row, m.a.col), (m.b.row - m.a.row + 1, m.b.col - m.a.col + 1))).collect();
        let covered = |r: u32, c: u32| sh.merges.iter().any(|m| (m.a.row, m.a.col) != (r, c) && (m.a.row..=m.b.row).contains(&r) && (m.a.col..=m.b.col).contains(&c));
        for r in 0..rows {
            let h = sh.rows.custom(r);
            if let Some(h) = h {
                col_styles.push_str(&format!("<style:style style:name=\"ro{si}_{r}\" style:family=\"table-row\"><style:table-row-properties style:row-height=\"{:.3}cm\"/></style:style>", h / 96.0 * 2.54));
                body.push_str(&format!("<table:table-row table:style-name=\"ro{si}_{r}\">"));
            } else {
                body.push_str("<table:table-row>");
            }
            for c in 0..cols {
                let p = Pos::new(r, c);
                if covered(r, c) {
                    body.push_str("<table:covered-table-cell/>");
                    continue;
                }
                let cell = sh.get(p);
                let (v, style) = cell.map_or((&Value::Empty, 0), |c| (&c.value, c.style));
                let f = sh.formula(p).map(|f| format!(" table:formula=\"of:={}\"", esc(&excel_to_ods(&f.src)))).unwrap_or_default();
                let mut attrs = String::new();
                if style != 0 {
                    attrs.push_str(&format!(" table:style-name=\"ce{style}\""));
                }
                if let Some((rs, cs)) = merged.get(&(r, c)) {
                    attrs.push_str(&format!(" table:number-rows-spanned=\"{rs}\" table:number-columns-spanned=\"{cs}\""));
                }
                let shown = crate::format::display(v, wb.styles.get(style), &loc);
                match v {
                    Value::Empty if f.is_empty() => body.push_str(&format!("<table:table-cell{attrs}/>")),
                    Value::Empty => body.push_str(&format!("<table:table-cell{attrs}{f}/>")),
                    Value::Num(n) => body.push_str(&format!("<table:table-cell{attrs}{f} office:value-type=\"float\" office:value=\"{}\"><text:p>{}</text:p></table:table-cell>", crate::numfmt::num_to_text(*n), esc(&shown))),
                    Value::Bool(b) => body.push_str(&format!("<table:table-cell{attrs}{f} office:value-type=\"boolean\" office:boolean-value=\"{b}\"><text:p>{}</text:p></table:table-cell>", if *b { "TRUE" } else { "FALSE" })),
                    Value::Text(t) => body.push_str(&format!("<table:table-cell{attrs}{f} office:value-type=\"string\" office:string-value=\"{}\"><text:p>{}</text:p></table:table-cell>", esc(t), esc(t))),
                    Value::Err(e) => body.push_str(&format!("<table:table-cell{attrs}{f} office:value-type=\"string\" office:string-value=\"{}\"><text:p>{}</text:p></table:table-cell>", e.as_str(), e.as_str())),
                }
            }
            body.push_str("</table:table-row>");
        }
        body.push_str("</table:table>");
    }
    let names = if wb.names.is_empty() {
        String::new()
    } else {
        let list: String = wb.names.iter().map(|(n, a)| format!("<table:named-range table:name=\"{}\" table:base-cell-address=\"$A$1\" table:cell-range-address=\"{}\"/>", esc(n), esc(&excel_to_ods(a).trim_matches(['[', ']']).replacen("$", "", 0)))).collect();
        format!("<table:named-expressions>{list}</table:named-expressions>")
    };
    let ns = "xmlns:office=\"urn:oasis:names:tc:opendocument:xmlns:office:1.0\" xmlns:style=\"urn:oasis:names:tc:opendocument:xmlns:style:1.0\" xmlns:text=\"urn:oasis:names:tc:opendocument:xmlns:text:1.0\" xmlns:table=\"urn:oasis:names:tc:opendocument:xmlns:table:1.0\" xmlns:fo=\"urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0\" xmlns:number=\"urn:oasis:names:tc:opendocument:xmlns:datastyle:1.0\" xmlns:of=\"urn:oasis:names:tc:opendocument:xmlns:of:1.2\" xmlns:svg=\"urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0\"";
    let content = format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?><office:document-content {ns} office:version=\"1.3\"><office:automatic-styles>{data}{cells_styles}{col_styles}</office:automatic-styles><office:body><office:spreadsheet>{body}{names}</office:spreadsheet></office:body></office:document-content>");
    let styles = format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?><office:document-styles {ns} office:version=\"1.3\"><office:styles/></office:document-styles>");
    let manifest = "<?xml version=\"1.0\" encoding=\"UTF-8\"?><manifest:manifest xmlns:manifest=\"urn:oasis:names:tc:opendocument:xmlns:manifest:1.0\" manifest:version=\"1.3\"><manifest:file-entry manifest:full-path=\"/\" manifest:media-type=\"application/vnd.oasis.opendocument.spreadsheet\"/><manifest:file-entry manifest:full-path=\"content.xml\" manifest:media-type=\"text/xml\"/><manifest:file-entry manifest:full-path=\"styles.xml\" manifest:media-type=\"text/xml\"/></manifest:manifest>";
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let stored = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    let deflated = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    for (name, data, opt) in [("mimetype", "application/vnd.oasis.opendocument.spreadsheet", stored), ("content.xml", &content, deflated), ("styles.xml", &styles, deflated), ("META-INF/manifest.xml", manifest, deflated)] {
        zip.start_file(name, opt).map_err(|e| e.to_string())?;
        zip.write_all(data.as_bytes()).map_err(|e| e.to_string())?;
    }
    Ok(zip.finish().map_err(|e| e.to_string())?.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formulas_convert_both_ways() {
        assert_eq!(ods_to_excel("of:=SUM([.A1:.B2];[$Other.C3])*2"), "SUM(A1:B2,Other!C3)*2");
        assert_eq!(ods_to_excel("of:=IF([.A1]=\"a;b\";1;2)"), "IF(A1=\"a;b\",1,2)");
        assert_eq!(ods_to_excel("of:=[$'My Sheet'.A1]+1"), "'My Sheet'!A1+1");
        assert_eq!(excel_to_ods("SUM(A1:B2,Other!C3)*2"), "SUM([.A1:.B2];[$Other.C3])*2");
        assert_eq!(excel_to_ods("IF(A1=\"a,b\",1,2)"), "IF([.A1]=\"a,b\";1;2)");
    }
}
