//! Showing values: the locale (decimal separator from `LANG`) and General number display.
//! Number-format codes (`0.00`, `#,##0`, dates) are added by T5.4.

use crate::model::{Style, Value};

/// How numbers are written and read.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Locale {
    pub decimal: char,
    pub thousands: char,
    /// Polish and most of Europe write dates day first, with dots.
    pub pl: bool,
}

impl Locale {
    pub const EN: Locale = Locale { decimal: '.', thousands: ',', pl: false };
    pub const PL: Locale = Locale { decimal: ',', thousands: '\u{a0}', pl: true };

    /// From LC_ALL, LC_NUMERIC or LANG: a comma-decimal language gets a comma.
    pub fn from_env() -> Locale {
        let v = ["LC_ALL", "LC_NUMERIC", "LANG"].iter().filter_map(|k| std::env::var(k).ok()).find(|v| !v.is_empty()).unwrap_or_default();
        Locale::from_lang(&v)
    }

    pub fn from_lang(v: &str) -> Locale {
        let lang = v.split(['_', '.', '@', '-']).next().unwrap_or("").to_ascii_lowercase();
        match lang.as_str() {
            "pl" => Locale::PL,
            "de" | "fr" | "es" | "it" | "pt" | "ru" | "cs" | "sk" | "uk" | "nl" | "sv" | "da" | "nb" | "no" | "fi" | "tr" | "hu" | "ro" | "bg" | "hr" | "sl" | "lt" | "lv" | "et" => Locale { decimal: ',', thousands: '\u{a0}', pl: false },
            _ => Locale::EN,
        }
    }
}

/// Excel's General format: at most `max` characters, so 1/3 shows as 0.333333333 in a normal
/// column. Large and small numbers switch to E notation.
pub fn general(n: f64, max: usize) -> String {
    if n == 0.0 {
        return "0".into();
    }
    if !n.is_finite() {
        return "#NUM!".into();
    }
    let a = n.abs();
    let s = if !(1e-9..1e11).contains(&a) {
        let m = format!("{:.5E}", n);
        let (mant, exp) = m.split_once('E').unwrap();
        let mant = if mant.contains('.') { mant.trim_end_matches('0').trim_end_matches('.') } else { mant };
        let e: i32 = exp.parse().unwrap_or(0);
        format!("{mant}E{}{:02}", if e < 0 { '-' } else { '+' }, e.abs())
    } else {
        let int_digits = if a >= 1.0 { a.log10().floor() as usize + 1 } else { 1 };
        let dec = max.saturating_sub(usize::from(n < 0.0) + int_digits + 1).min(10);
        let s = format!("{:.*}", dec, n);
        let s = if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').to_string() } else { s };
        if s == "-0" { "0".into() } else { s }
    };
    s
}

fn with_decimal(s: String, loc: &Locale) -> String {
    if loc.decimal == '.' { s } else { s.replace('.', &loc.decimal.to_string()) }
}

/// Digits with the thousands separator: 1234567.891 with 2 decimals → "1,234,567.89".
fn grouped(n: f64, dec: usize, loc: &Locale) -> String {
    let s = format!("{:.*}", dec, n.abs());
    let (int, frac) = s.split_once('.').map_or((s.as_str(), ""), |(a, b)| (a, b));
    let mut out = String::new();
    for (i, ch) in int.chars().enumerate() {
        if i > 0 && (int.len() - i) % 3 == 0 {
            out.push(loc.thousands);
        }
        out.push(ch);
    }
    if !frac.is_empty() {
        out.push(loc.decimal);
        out.push_str(frac);
    }
    if n < 0.0 && out.chars().any(|c| c.is_ascii_digit() && c != '0') { format!("-{out}") } else { out }
}

/// The few codes understood before T5.4's full engine; None means General.
fn simple_code(n: f64, code: &str, loc: &Locale) -> Option<String> {
    let dec = |c: &str| c.split_once('.').map_or(0, |(_, d)| d.chars().take_while(|c| *c == '0').count());
    match code {
        "0" => Some(grouped(n, 0, &Locale { thousands: '\0', ..*loc }).replace('\0', "")),
        c if c.ends_with('%') => Some(format!("{}%", grouped(n * 100.0, dec(c.trim_end_matches('%')), &Locale { thousands: '\0', ..*loc }).replace('\0', ""))),
        c if c.starts_with("0.") && c.chars().skip(2).all(|x| x == '0') => Some(grouped(n, dec(c), &Locale { thousands: '\0', ..*loc }).replace('\0', "")),
        c if c.starts_with("#,##0") => Some(grouped(n, dec(c), loc)),
        _ => None,
    }
}

/// The text a cell shows.
pub fn display(v: &Value, st: &Style, loc: &Locale) -> String {
    match v {
        Value::Empty => String::new(),
        Value::Text(t) => t.to_string(),
        Value::Bool(b) => if *b { "TRUE" } else { "FALSE" }.into(),
        Value::Err(e) => e.as_str().into(),
        Value::Num(n) => {
            if !st.numfmt.is_empty() {
                if let Some(s) = simple_code(*n, &st.numfmt, loc) {
                    return s;
                }
            }
            with_decimal(general(*n, 11), loc)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn general_fits_the_column_like_excel() {
        assert_eq!(general(1.0 / 3.0, 11), "0.333333333");
        assert_eq!(general(1234.5, 11), "1234.5");
        assert_eq!(general(-0.1 - 0.2, 11), "-0.3");
        assert_eq!(general(100.0, 11), "100");
        assert_eq!(general(1.5e15, 11), "1.5E+15");
        assert_eq!(general(1.234567e-12, 11), "1.23457E-12");
        assert_eq!(general(0.1 + 0.2, 11), "0.3");
        assert_eq!(general(-0.0, 11), "0");
    }

    #[test]
    fn locale_follows_lang() {
        assert_eq!(Locale::from_lang("pl_PL.UTF-8"), Locale::PL);
        assert_eq!(Locale::from_lang("en_US.UTF-8"), Locale::EN);
        assert_eq!(Locale::from_lang("de_DE@euro").decimal, ',');
        assert_eq!(Locale::from_lang("C"), Locale::EN);
    }

    #[test]
    fn numbers_show_with_the_locale() {
        let g = Style::default();
        assert_eq!(display(&Value::Num(12.5), &g, &Locale::PL), "12,5");
        assert_eq!(display(&Value::Num(12.5), &g, &Locale::EN), "12.5");
        let pct = Style { numfmt: "0.0%".into(), ..Style::default() };
        assert_eq!(display(&Value::Num(0.256), &pct, &Locale::PL), "25,6%");
        let k = Style { numfmt: "#,##0.00".into(), ..Style::default() };
        assert_eq!(display(&Value::Num(1234567.891), &k, &Locale::EN), "1,234,567.89");
        assert_eq!(display(&Value::Num(-1234.5), &k, &Locale::PL), "-1\u{a0}234,50");
        assert_eq!(display(&Value::Bool(true), &g, &Locale::EN), "TRUE");
    }
}
