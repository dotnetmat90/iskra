//! Comma, semicolon and tab separated text.

use crate::model::{Cell, Input, Pos, Sheet, Value, Workbook, parse_input};

/// The separator a text most likely uses: whichever of , ; Tab is commonest in the first lines
/// (outside quotes).
fn sniff(text: &str) -> char {
    let mut counts = [0usize; 3];
    let (mut quote, mut lines) = (false, 0);
    for c in text.chars() {
        match c {
            '"' => quote = !quote,
            '\n' if !quote => {
                lines += 1;
                if lines >= 10 {
                    break;
                }
            }
            ',' if !quote => counts[0] += 1,
            ';' if !quote => counts[1] += 1,
            '\t' if !quote => counts[2] += 1,
            _ => {}
        }
    }
    let best = (0..3).max_by_key(|&i| (counts[i], 3 - i)).unwrap();
    if counts[best] == 0 { ',' } else { [',', ';', '\t'][best] }
}

/// Splits records and fields (RFC 4180: quotes, doubled quotes, line breaks inside quotes).
pub fn parse(text: &str, sep: char) -> Vec<Vec<String>> {
    let (mut rows, mut row, mut field) = (vec![], vec![], String::new());
    let (mut quote, mut was_quoted) = (false, false);
    let mut it = text.chars().peekable();
    while let Some(c) = it.next() {
        match c {
            '"' if quote => {
                if it.peek() == Some(&'"') {
                    field.push('"');
                    it.next();
                } else {
                    quote = false;
                }
            }
            '"' if field.is_empty() && !was_quoted => {
                quote = true;
                was_quoted = true;
            }
            c if c == sep && !quote => {
                row.push(std::mem::take(&mut field));
                was_quoted = false;
            }
            '\r' if !quote => {}
            '\n' if !quote => {
                row.push(std::mem::take(&mut field));
                rows.push(std::mem::take(&mut row));
                was_quoted = false;
            }
            c => field.push(c),
        }
    }
    if !field.is_empty() || !row.is_empty() {
        row.push(field);
        rows.push(row);
    }
    rows
}

pub fn read(bytes: &[u8], name: &str) -> Result<Workbook, String> {
    let text = String::from_utf8_lossy(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes));
    let sep = sniff(&text);
    // A semicolon file is from a comma-decimal locale.
    let decimal = if sep == ';' { ',' } else { '.' };
    let mut wb = Workbook::new();
    let mut sheet = Sheet::new(name);
    let mut cells = vec![];
    for (r, row) in parse(&text, sep).iter().enumerate() {
        for (c, f) in row.iter().enumerate() {
            let value = match parse_input(f, decimal) {
                Input::Value(v, _) => v,
                // A formula in a text file is kept as typed.
                Input::Formula(_) | Input::Empty if f.trim().is_empty() => continue,
                Input::Formula(_) | Input::Empty => Value::text(f.clone()),
            };
            cells.push((Pos::new(r as u32, c as u32), Cell { value, style: 0 }));
        }
    }
    sheet.load(cells);
    wb.sheets = vec![sheet];
    Ok(wb)
}

fn quote(s: &str, sep: char) -> String {
    if s.contains([sep, '"', '\n', '\r']) { format!("\"{}\"", s.replace('"', "\"\"")) } else { s.to_string() }
}

/// One sheet as text: values with a point as the decimal separator, `sep` (a comma by default).
pub fn write(wb: &Workbook, sheet: usize, sep: Option<char>) -> String {
    let sep = sep.unwrap_or(',');
    let Some(s) = wb.sheets.get(sheet) else { return String::new() };
    let Some(end) = s.used() else { return String::new() };
    let mut out = String::new();
    for r in 0..=end.row {
        for c in 0..=end.col {
            if c > 0 {
                out.push(sep);
            }
            out.push_str(&quote(&match s.value(Pos::new(r, c)) {
                Value::Empty => String::new(),
                Value::Num(n) => crate::numfmt::num_to_text(*n),
                Value::Text(t) => t.to_string(),
                Value::Bool(b) => if *b { "TRUE" } else { "FALSE" }.into(),
                Value::Err(e) => e.as_str().into(),
            }, sep));
        }
        out.push_str("\r\n");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quotes_and_line_breaks() {
        let r = parse("a,\"b,\"\"c\"\"\",d\r\n\"x\ny\",,z\n", ',');
        assert_eq!(r, vec![vec!["a", "b,\"c\"", "d"], vec!["x\ny", "", "z"]]);
    }

    #[test]
    fn separator_and_decimal_follow_the_file() {
        let wb = read("n;v\nPi;3,14\nbig;1 000,5\n".as_bytes(), "t").unwrap();
        let s = &wb.sheets[0];
        assert_eq!(s.value(Pos::new(1, 1)), &Value::Num(3.14));
        assert_eq!(s.value(Pos::new(2, 1)), &Value::Num(1000.5));
        let wb = read(b"a\tb\n1\t2.5\n", "t").unwrap();
        assert_eq!(wb.sheets[0].value(Pos::new(1, 1)), &Value::Num(2.5));
    }

    #[test]
    fn writes_what_it_reads() {
        let src = "name,qty,note\r\n\"Smith, J\",3,\"say \"\"hi\"\"\"\r\nx,0.1,\r\n";
        let wb = read(src.as_bytes(), "t").unwrap();
        assert_eq!(write(&wb, 0, None), src);
        assert_eq!(write(&wb, 0, Some(';')).lines().next().unwrap(), "name;qty;note");
    }
}
