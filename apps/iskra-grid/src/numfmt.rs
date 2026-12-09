//! Excel number-format codes: `0.00`, `#,##0`, `0%`, `0.00E+00`, `dd.mm.yyyy`, `h:mm AM/PM`,
//! `[h]:mm`, `"zł" #,##0.00`, sections (`pos;neg;zero;text`) and conditions (`[>100]`). Also the
//! 1900 date system (with Excel's 29 February 1900) and `num_to_text`, how a number becomes text
//! in `&` and `TEXT`.

use crate::format::{Locale, general};

// ---- dates ------------------------------------------------------------------------------------

/// Days since 1970-01-01 of a proleptic Gregorian date (Howard Hinnant's algorithm).
pub fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

pub fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// Serial 1 is 1900-01-01; serial 60 is the 29 February 1900 that never was, kept as Excel does.
const EPOCH: i64 = -25569; // days_from_civil(1899, 12, 30)

pub fn ymd_to_serial(y: i64, m: i64, d: i64) -> f64 {
    // Months out of range roll over, as DATE(2024, 14, 1) does.
    let (y, m) = (y + (m - 1).div_euclid(12), (m - 1).rem_euclid(12) + 1);
    if (y, m, d) == (1900, 2, 29) {
        return 60.0; // Excel's phantom leap day
    }
    let n = days_from_civil(y, m, 1) + d - 1 - EPOCH;
    (if n < 61 { n - 1 } else { n }) as f64
}

/// (year, month, day) of a serial; 60 is 1900-02-29.
pub fn serial_to_ymd(serial: f64) -> (i64, i64, i64) {
    let n = serial.floor() as i64;
    match n {
        0 => (1900, 1, 0),
        60 => (1900, 2, 29),
        n if n < 60 => civil_from_days(n + 1 + EPOCH),
        n => civil_from_days(n + EPOCH),
    }
}

/// 0 = Sunday .. 6 = Saturday.
pub fn weekday(serial: f64) -> i64 {
    let n = serial.floor() as i64;
    // 1900-01-01 (serial 1) was a Monday in Excel's world; serial 0 is a Saturday.
    (n + 6).rem_euclid(7)
}

/// (hour, minute, second) of the fraction of a day, rounded to the nearest second.
pub fn serial_to_hms(serial: f64) -> (i64, i64, i64) {
    let secs = ((serial - serial.floor()) * 86400.0 + 1e-6).round() as i64;
    let secs = secs.min(86399);
    (secs / 3600, secs / 60 % 60, secs % 60)
}

// ---- numbers to text -------------------------------------------------------------------------

/// A number as text, with up to 15 significant digits: what `=1/3&""` gives.
pub fn num_to_text(n: f64) -> String {
    if n == 0.0 {
        return "0".into();
    }
    let m = format!("{:.14e}", n);
    let (mant, exp) = m.split_once('e').unwrap();
    let exp: i32 = exp.parse().unwrap();
    let neg = mant.starts_with('-');
    let digits: String = mant.chars().filter(|c| c.is_ascii_digit()).collect();
    let digits = digits.trim_end_matches('0');
    let digits = if digits.is_empty() { "0" } else { digits };
    let sign = if neg { "-" } else { "" };
    if exp >= 21 || exp < -9 {
        let mant = if digits.len() > 1 { format!("{}.{}", &digits[..1], &digits[1..]) } else { digits.to_string() };
        return format!("{sign}{mant}E{}{:02}", if exp < 0 { '-' } else { '+' }, exp.abs());
    }
    if exp >= 0 {
        let e = exp as usize;
        if digits.len() <= e + 1 {
            format!("{sign}{digits}{}", "0".repeat(e + 1 - digits.len()))
        } else {
            format!("{sign}{}.{}", &digits[..e + 1], &digits[e + 1..])
        }
    } else {
        format!("{sign}0.{}{digits}", "0".repeat((-exp - 1) as usize))
    }
}

// ---- the codes -------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq)]
enum Dt {
    Y(usize),
    /// Month, or minute once resolved.
    Mo(usize),
    Mi(usize),
    D(usize),
    H(usize),
    S(usize),
    Frac(usize),
    /// [h], [m], [s]: elapsed.
    El(char),
}

#[derive(Clone, Debug, PartialEq)]
enum T {
    Lit(String),
    Zero,
    Hash,
    Q,
    Point,
    Comma,
    Pct,
    Exp(bool),
    At,
    Ampm(bool),
    D(Dt),
}

#[derive(Debug)]
struct Section {
    toks: Vec<T>,
    cond: Option<(char, char, f64)>,
    date: bool,
    general: bool,
}

fn split_sections(code: &str) -> Vec<&str> {
    let mut out = vec![];
    let (mut start, mut quote, mut esc, mut br) = (0, false, false, false);
    for (i, c) in code.char_indices() {
        match c {
            _ if esc => esc = false,
            '\\' => esc = true,
            '"' => quote = !quote,
            '[' if !quote => br = true,
            ']' if !quote => br = false,
            ';' if !quote && !br => {
                out.push(&code[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    out.push(&code[start..]);
    out
}

fn parse_section(s: &str) -> Section {
    let chars: Vec<char> = s.chars().collect();
    let mut cond = None;
    let mut general = false;
    // First find out whether it is a date: a y/m/d/h/s outside quotes, brackets and escapes.
    let mut date = false;
    {
        let (mut i, mut quote) = (0, false);
        while i < chars.len() {
            match chars[i] {
                '"' => quote = !quote,
                '\\' | '_' | '*' if !quote => i += 1,
                '[' if !quote => {
                    let end = chars[i..].iter().position(|&c| c == ']').map_or(chars.len(), |p| i + p);
                    let inner: String = chars[i + 1..end.min(chars.len())].iter().collect();
                    if matches!(inner.to_ascii_lowercase().as_str(), "h" | "hh" | "m" | "mm" | "s" | "ss") {
                        date = true;
                    }
                    i = end;
                }
                c if !quote && "ymdhsYMDHS".contains(c) => date = true,
                _ => {}
            }
            i += 1;
        }
        general = s.to_ascii_lowercase().contains("general");
    }
    let mut toks = vec![];
    let lit = |toks: &mut Vec<T>, s: &str| match toks.last_mut() {
        Some(T::Lit(l)) => l.push_str(s),
        _ => toks.push(T::Lit(s.to_string())),
    };
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let run = |ch: char| chars[i..].iter().take_while(|x| x.eq_ignore_ascii_case(&ch)).count();
        match c {
            '"' => {
                let end = chars[i + 1..].iter().position(|&x| x == '"').map_or(chars.len(), |p| i + 1 + p);
                lit(&mut toks, &chars[i + 1..end.min(chars.len())].iter().collect::<String>());
                i = end;
            }
            '\\' => {
                if let Some(n) = chars.get(i + 1) {
                    lit(&mut toks, &n.to_string());
                }
                i += 1;
            }
            '_' => {
                lit(&mut toks, " ");
                i += 1;
            }
            '*' => i += 1,
            '[' => {
                let end = chars[i..].iter().position(|&c| c == ']').map_or(chars.len(), |p| i + p);
                let inner: String = chars[i + 1..end.min(chars.len())].iter().collect();
                let low = inner.to_ascii_lowercase();
                if let Some(rest) = inner.strip_prefix('$') {
                    lit(&mut toks, rest.split('-').next().unwrap_or(""));
                } else if matches!(low.as_str(), "h" | "hh") {
                    toks.push(T::D(Dt::El('h')));
                } else if matches!(low.as_str(), "m" | "mm") {
                    toks.push(T::D(Dt::El('m')));
                } else if matches!(low.as_str(), "s" | "ss") {
                    toks.push(T::D(Dt::El('s')));
                } else if let Some(c) = ['>', '<', '='].iter().find(|c| inner.starts_with(**c)) {
                    let rest = &inner[1..];
                    let (op2, num) = match rest.chars().next() {
                        Some(o @ ('=' | '>')) => (o, &rest[1..]),
                        _ => (' ', rest),
                    };
                    if let Ok(n) = num.trim().parse::<f64>() {
                        cond = Some((*c, op2, n));
                    }
                }
                i = end;
            }
            '0' => toks.push(T::Zero),
            '#' => toks.push(T::Hash),
            '?' => toks.push(T::Q),
            '.' if date => {
                let z = chars[i + 1..].iter().take_while(|&&c| c == '0').count();
                if z > 0 {
                    toks.push(T::D(Dt::Frac(z)));
                    i += z;
                } else {
                    lit(&mut toks, ".");
                }
            }
            '.' => toks.push(T::Point),
            ',' if !date => toks.push(T::Comma),
            '%' => toks.push(T::Pct),
            '@' => toks.push(T::At),
            'E' | 'e' if !date && matches!(chars.get(i + 1), Some('+' | '-')) => {
                toks.push(T::Exp(chars[i + 1] == '+'));
                i += 1;
            }
            'a' | 'A' if date && s[chars[..i].iter().map(|c| c.len_utf8()).sum::<usize>()..].to_ascii_uppercase().starts_with("AM/PM") => {
                toks.push(T::Ampm(false));
                i += 4;
            }
            'a' | 'A' if date && s[chars[..i].iter().map(|c| c.len_utf8()).sum::<usize>()..].to_ascii_uppercase().starts_with("A/P") => {
                toks.push(T::Ampm(true));
                i += 2;
            }
            'y' | 'Y' if date => {
                let n = run('y');
                toks.push(T::D(Dt::Y(n)));
                i += n - 1;
            }
            'm' | 'M' if date => {
                let n = run('m');
                toks.push(T::D(Dt::Mo(n)));
                i += n - 1;
            }
            'd' | 'D' if date => {
                let n = run('d');
                toks.push(T::D(Dt::D(n)));
                i += n - 1;
            }
            'h' | 'H' if date => {
                let n = run('h');
                toks.push(T::D(Dt::H(n)));
                i += n - 1;
            }
            's' | 'S' if date => {
                let n = run('s');
                toks.push(T::D(Dt::S(n)));
                i += n - 1;
            }
            'G' | 'g' if general && s.to_ascii_lowercase().contains("general") => {
                // The keyword General: stands for the General display.
                toks.push(T::Lit("\u{0}general".into()));
                i += 6;
            }
            c => lit(&mut toks, &c.to_string()),
        }
        i += 1;
    }
    // m after h, or before s, is minutes.
    for k in 0..toks.len() {
        if let T::D(Dt::Mo(n)) = toks[k] {
            let prev = toks[..k].iter().rev().find_map(|t| if let T::D(d) = t { Some(*d) } else { None });
            let next = toks[k + 1..].iter().find_map(|t| if let T::D(d) = t { Some(*d) } else { None });
            if matches!(prev, Some(Dt::H(_)) | Some(Dt::El('h'))) || matches!(next, Some(Dt::S(_)) | Some(Dt::El('s'))) {
                toks[k] = T::D(Dt::Mi(n));
            }
        }
    }
    Section { toks, cond, date, general }
}

fn cond_holds(c: (char, char, f64), v: f64) -> bool {
    match (c.0, c.1) {
        ('>', '=') => v >= c.2,
        ('<', '=') => v <= c.2,
        ('<', '>') => v != c.2,
        ('>', _) => v > c.2,
        ('<', _) => v < c.2,
        _ => v == c.2,
    }
}

const MONTHS_EN: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
const MONTHS_PL: [&str; 12] = ["styczeń", "luty", "marzec", "kwiecień", "maj", "czerwiec", "lipiec", "sierpień", "wrzesień", "październik", "listopad", "grudzień"];
const DAYS_EN: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
const DAYS_PL: [&str; 7] = ["niedziela", "poniedziałek", "wtorek", "środa", "czwartek", "piątek", "sobota"];

fn round_half_up(v: f64, places: usize) -> f64 {
    let k = 10f64.powi(places as i32);
    ((v * k) * (1.0 + 1e-15)).round() / k
}

/// (integer digits, fraction digits) of `v >= 0` rounded to `places` decimals.
fn digits(v: f64, places: usize) -> (String, String) {
    let r = round_half_up(v, places);
    let s = if r >= 1e15 { format!("{:.*}", places, r) } else { format!("{:.*}", places, r) };
    match s.split_once('.') {
        Some((a, b)) => (a.to_string(), b.to_string()),
        None => (s, String::new()),
    }
}

fn fmt_date(v: f64, sec: &Section, loc: &Locale) -> String {
    let (y, mo, d) = serial_to_ymd(v);
    let (mut h, mut mi, mut s) = serial_to_hms(v);
    let wd = weekday(v) as usize;
    // With fractional seconds shown, seconds are cut off, not rounded (the digits carry the rest).
    let nfrac = sec.toks.iter().filter_map(|t| if let T::D(Dt::Frac(n)) = t { Some(*n) } else { None }).max();
    let mut frac_digits = 0i64;
    if let Some(n) = nfrac {
        let scale = 10f64.powi(n as i32);
        let scaled = ((v - v.floor()) * 86400.0 * scale).round() as i64;
        let total = (scaled / scale as i64).min(86399);
        frac_digits = scaled - total * scale as i64;
        (h, mi, s) = (total / 3600, total / 60 % 60, total % 60);
    }
    let ampm = sec.toks.iter().any(|t| matches!(t, T::Ampm(_)));
    let mut out = String::new();
    for t in &sec.toks {
        match t {
            T::Lit(l) => out.push_str(l),
            T::D(Dt::Y(n)) => out.push_str(&if *n <= 2 { format!("{:02}", y.rem_euclid(100)) } else { format!("{y:04}") }),
            T::D(Dt::Mo(n)) => {
                let name = if loc.pl { MONTHS_PL[mo as usize - 1] } else { MONTHS_EN[mo as usize - 1] };
                match n {
                    1 => out.push_str(&mo.to_string()),
                    2 => out.push_str(&format!("{mo:02}")),
                    3 => out.push_str(&name.chars().take(3).collect::<String>()),
                    4 => out.push_str(name),
                    _ => out.push_str(&name.chars().take(1).collect::<String>().to_uppercase()),
                }
            }
            T::D(Dt::D(n)) => {
                let name = if loc.pl { DAYS_PL[wd] } else { DAYS_EN[wd] };
                match n {
                    1 => out.push_str(&d.to_string()),
                    2 => out.push_str(&format!("{d:02}")),
                    3 => out.push_str(&name.chars().take(3).collect::<String>()),
                    _ => out.push_str(name),
                }
            }
            T::D(Dt::H(n)) => {
                let hh = if ampm { if h % 12 == 0 { 12 } else { h % 12 } } else { h };
                out.push_str(&if *n >= 2 { format!("{hh:02}") } else { hh.to_string() });
            }
            T::D(Dt::Mi(n)) => out.push_str(&if *n >= 2 { format!("{mi:02}") } else { mi.to_string() }),
            T::D(Dt::S(n)) => out.push_str(&if *n >= 2 { format!("{s:02}") } else { s.to_string() }),
            T::D(Dt::Frac(n)) => {
                let d = frac_digits.to_string();
                let d = format!("{d:0>w$}", w = nfrac.unwrap_or(*n));
                out.push('.');
                out.push_str(&d[..(*n).min(d.len())]);
            }
            T::D(Dt::El(c)) => {
                let total = match c {
                    'h' => (v * 24.0 + 1e-9).floor(),
                    'm' => (v * 1440.0 + 1e-9).floor(),
                    _ => (v * 86400.0 + 1e-6).round(),
                };
                out.push_str(&format!("{}", total as i64));
            }
            T::Ampm(short) => out.push_str(match (h >= 12, short) {
                (false, false) => "AM",
                (true, false) => "PM",
                (false, true) => "A",
                (true, true) => "P",
            }),
            T::Point => out.push('.'),
            T::Comma => out.push(','),
            T::Pct => out.push('%'),
            _ => {}
        }
    }
    out
}

fn is_ph(t: &T) -> bool {
    matches!(t, T::Zero | T::Hash | T::Q)
}

/// Writes `v` (>= 0, already scaled) into the placeholders of `toks`.
fn emit(v: f64, toks: &[T], group: bool, loc: &Locale) -> String {
    let point = toks.iter().position(|t| *t == T::Point);
    let int_end = point.unwrap_or(toks.len());
    let frac_slots: Vec<usize> = point.map(|p| (p + 1..toks.len()).filter(|&i| is_ph(&toks[i])).collect()).unwrap_or_default();
    let (ip, fp) = digits(v, frac_slots.len());
    let int_slots = toks[..int_end].iter().filter(|t| is_ph(t)).count();
    let has_zero_int = toks[..int_end].iter().any(|t| *t == T::Zero);
    let digs: Vec<char> = if ip == "0" && !has_zero_int { vec![] } else { ip.chars().collect() };
    let n = digs.len();
    let last_nz = fp.char_indices().rev().find(|&(_, c)| c != '0').map(|(i, _)| i);
    let mut out = String::new();
    let mut slot = 0;
    let mut spilled = int_slots > 0; // digits with no placeholder to take them
    for (i, t) in toks.iter().enumerate() {
        match t {
            T::Lit(l) => out.push_str(&l.replace("\u{0}general", "")),
            T::Pct => out.push('%'),
            t if is_ph(t) && i < int_end => {
                let r = int_slots - 1 - slot; // placeholders to the right of this one
                let put = |out: &mut String, d: char, ri: usize| {
                    out.push(d);
                    if group && ri > 0 && ri % 3 == 0 {
                        out.push(loc.thousands);
                    }
                };
                if slot == 0 && n > int_slots {
                    // The first placeholder takes the extra leading digits.
                    for (k, d) in digs[..n - int_slots + 1].iter().enumerate() {
                        put(&mut out, *d, n - 1 - k);
                    }
                } else if r < n {
                    put(&mut out, digs[n - 1 - r], r);
                } else {
                    match t {
                        T::Zero => put(&mut out, '0', r),
                        T::Q => out.push(' '),
                        _ => {}
                    }
                }
                slot += 1;
            }
            t if is_ph(t) => {
                let k = frac_slots.iter().position(|&x| x == i).unwrap_or(0);
                let d = fp.chars().nth(k).unwrap_or('0');
                let nonzero_after = last_nz.is_some_and(|l| k <= l);
                match t {
                    T::Zero => out.push(d),
                    T::Hash if nonzero_after => out.push(d),
                    T::Q if nonzero_after => out.push(d),
                    T::Q => out.push(' '),
                    _ => {}
                }
            }
            T::Point => {
                if !spilled && !digs.is_empty() {
                    // No integer placeholder at all: the digits stand before the point.
                    out.extend(digs.iter());
                }
                spilled = true;
                out.push(loc.decimal);
            }
            _ => {}
        }
    }
    out
}

fn fmt_number(v: f64, neg_auto: bool, sec: &Section, loc: &Locale) -> String {
    let all = &sec.toks;
    let exp_at = all.iter().position(|t| matches!(t, T::Exp(_)));
    let toks = &all[..exp_at.unwrap_or(all.len())];
    let pct = toks.iter().filter(|t| **t == T::Pct).count();
    let first_ph = toks.iter().position(is_ph);
    let last_ph = toks.iter().rposition(is_ph);
    // Commas: between placeholders they group, after the last one they scale by 1000.
    let (mut group, mut scale) = (false, 0);
    for (i, t) in toks.iter().enumerate() {
        if *t == T::Comma {
            match (first_ph, last_ph) {
                (Some(f), Some(l)) if i > f && i < l => group = true,
                (_, Some(l)) if i > l => scale += 1,
                _ => {}
            }
        }
    }
    let mut v = v.abs() * 100f64.powi(pct as i32) / 1000f64.powi(scale);
    let mut out = String::new();
    if neg_auto {
        out.push('-');
    }
    let Some(e_at) = exp_at else {
        out.push_str(&emit(v, toks, group, loc));
        return out;
    };
    // Scientific: the mantissa goes through the placeholders, then E and the exponent.
    let int_slots = toks.iter().take_while(|t| **t != T::Point).filter(|t| is_ph(t)).count().max(1) as i32;
    let frac = toks.iter().skip_while(|t| **t != T::Point).filter(|t| is_ph(t)).count();
    let mut e = 0;
    if v != 0.0 {
        e = v.log10().floor() as i32;
        if int_slots > 1 {
            e = e.div_euclid(int_slots) * int_slots; // engineering style: ##0.0E+0
        }
        v /= 10f64.powi(e);
        if round_half_up(v, frac) >= 10f64.powi(int_slots) {
            v /= 10f64.powi(int_slots);
            e += int_slots;
        }
    }
    out.push_str(&emit(v, toks, group, loc));
    let zeros = all[e_at + 1..].iter().take_while(|t| **t == T::Zero).count().max(1);
    out.push('E');
    if e < 0 {
        out.push('-');
    } else if matches!(all[e_at], T::Exp(true)) {
        out.push('+');
    }
    out.push_str(&format!("{:0w$}", e.abs(), w = zeros));
    for t in all[e_at + 1..].iter().skip_while(|t| **t == T::Zero) {
        if let T::Lit(l) = t {
            out.push_str(l);
        }
    }
    out
}

fn is_text_only(sec: &Section) -> bool {
    sec.toks.iter().any(|t| *t == T::At)
}

/// Applies a text section (`@`) to a string.
fn fmt_text(s: &str, sec: &Section) -> String {
    sec.toks
        .iter()
        .map(|t| match t {
            T::At => s.to_string(),
            T::Lit(l) => l.clone(),
            _ => String::new(),
        })
        .collect()
}

/// Formats a number with a code. "General" or an empty code gives General.
pub fn format_number(n: f64, code: &str, loc: &Locale) -> String {
    let code = code.trim();
    if code.is_empty() || code.eq_ignore_ascii_case("general") {
        return with_loc(general(n, 11), loc);
    }
    let parts = split_sections(code);
    let secs: Vec<Section> = parts.iter().map(|p| parse_section(p)).collect();
    // Which section: conditions first, then sign.
    let any_cond = secs.iter().any(|s| s.cond.is_some());
    let (idx, neg_auto) = if any_cond {
        let i = secs.iter().position(|s| s.cond.is_some_and(|c| cond_holds(c, n))).unwrap_or_else(|| secs.iter().rposition(|s| s.cond.is_none()).unwrap_or(secs.len() - 1));
        (i, n < 0.0 && secs.len() == 1 || (n < 0.0 && i == 0 && secs[0].cond.is_some_and(|c| c.0 == '>')))
    } else {
        match (secs.len(), n) {
            (1, _) => (0, n < 0.0),
            (_, x) if x > 0.0 => (0, false),
            (2, _) => (1, false),
            (_, x) if x < 0.0 => (1, false),
            (_, _) => (2.min(secs.len() - 1), false),
        }
    };
    let sec = &secs[idx];
    if sec.general || sec.toks.iter().any(|t| matches!(t, T::Lit(l) if l.contains("\u{0}general"))) {
        let body = with_loc(general(n.abs(), 11), loc);
        let pre: String = sec.toks.iter().take_while(|t| matches!(t, T::Lit(l) if !l.contains('\u{0}'))).filter_map(|t| if let T::Lit(l) = t { Some(l.as_str()) } else { None }).collect();
        return format!("{}{pre}{body}", if neg_auto { "-" } else { "" });
    }
    if sec.date {
        // A negative serial is not a date.
        return if n < 0.0 { "#".repeat(10) } else { fmt_date(n, sec, loc) };
    }
    fmt_number(n, neg_auto, sec, loc)
}

fn with_loc(s: String, loc: &Locale) -> String {
    if loc.decimal == '.' { s } else { s.replace('.', &loc.decimal.to_string()) }
}

/// Formats text with a code that has a text section; otherwise the text as it is.
pub fn format_text(s: &str, code: &str) -> String {
    let parts = split_sections(code);
    let sec = parse_section(parts.get(3).or(parts.last()).copied().unwrap_or(""));
    if (parts.len() >= 4 || parts.len() == 1) && is_text_only(&sec) { fmt_text(s, &sec) } else { s.to_string() }
}

/// True for codes that show a date or time: the importer uses it to read a number as a date.
pub fn is_date_code(code: &str) -> bool {
    split_sections(code).first().is_some_and(|s| parse_section(s).date)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn f(n: f64, code: &str) -> String {
        format_number(n, code, &Locale::EN)
    }

    #[test]
    fn plain_numbers() {
        assert_eq!(f(1234.567, "0.00"), "1234.57");
        assert_eq!(f(1234.567, "0"), "1235");
        assert_eq!(f(0.5, "0"), "1", "half rounds away from zero");
        assert_eq!(f(2.5, "0"), "3");
        assert_eq!(f(1234567.891, "#,##0.00"), "1,234,567.89");
        assert_eq!(f(1234.5, "#,##0"), "1,235");
        assert_eq!(f(5.0, "#,##0"), "5");
        assert_eq!(f(0.0, "#,##0"), "0");
        assert_eq!(f(-1234.5, "#,##0.00"), "-1,234.50");
        assert_eq!(f(0.5, "#.00"), ".50");
        assert_eq!(f(5.0, "0.0#"), "5.0");
        assert_eq!(f(5.25, "0.0#"), "5.25");
        assert_eq!(f(5.0, "00000"), "00005");
        assert_eq!(f(1234567.0, "#,##0,"), "1,235", "a trailing comma divides by 1000");
        assert_eq!(f(1234567.0, "0.0,,\"M\""), "1.2M");
        assert_eq!(f(12.0, "000-000"), "000-012");
    }

    #[test]
    fn percent_currency_and_text() {
        assert_eq!(f(0.256, "0%"), "26%");
        assert_eq!(f(0.256, "0.0%"), "25.6%");
        assert_eq!(f(1234.5, "$#,##0.00"), "$1,234.50");
        assert_eq!(f(-5.0, "$#,##0.00"), "-$5.00");
        assert_eq!(f(1234.5, "#,##0.00 \"zł\""), "1,234.50 zł");
        assert_eq!(f(1234.5, "[$€-407] #,##0.00"), "€ 1,234.50");
        assert_eq!(f(42.0, "\"Total: \"0"), "Total: 42");
        assert_eq!(format_text("abc", "@"), "abc");
        assert_eq!(format_text("abc", "0;0;0;\"[\"@\"]\""), "[abc]");
    }

    #[test]
    fn sections_and_conditions() {
        assert_eq!(f(5.0, "0.0;-0.0;\"zero\""), "5.0");
        assert_eq!(f(-5.0, "0.0;(0.0);\"zero\""), "(5.0)");
        assert_eq!(f(0.0, "0.0;-0.0;\"zero\""), "zero");
        assert_eq!(f(-5.0, "0.0;[Red]-0.0"), "-5.0");
        assert_eq!(f(150.0, "[>100]\"big\";0"), "big");
        assert_eq!(f(50.0, "[>100]\"big\";0"), "50");
        assert_eq!(f(-5.0, "General"), "-5");
    }

    #[test]
    fn scientific() {
        assert_eq!(f(12345.0, "0.00E+00"), "1.23E+04");
        assert_eq!(f(0.00012345, "0.00E+00"), "1.23E-04");
        assert_eq!(f(12345.0, "0.0E+0"), "1.2E+4");
    }

    #[test]
    fn the_1900_date_system_with_excels_leap_day() {
        assert_eq!(ymd_to_serial(1900, 1, 1), 1.0);
        assert_eq!(ymd_to_serial(1900, 2, 28), 59.0);
        assert_eq!(ymd_to_serial(1900, 2, 29), 60.0);
        assert_eq!(ymd_to_serial(1900, 3, 1), 61.0);
        assert_eq!(ymd_to_serial(2024, 1, 31), 45322.0);
        assert_eq!(ymd_to_serial(1970, 1, 1), 25569.0);
        assert_eq!(ymd_to_serial(2024, 14, 1), ymd_to_serial(2025, 2, 1));
        assert_eq!(serial_to_ymd(60.0), (1900, 2, 29));
        assert_eq!(serial_to_ymd(1.0), (1900, 1, 1));
        assert_eq!(serial_to_ymd(45322.0), (2024, 1, 31));
        assert_eq!(weekday(45322.0), 3, "31 January 2024 was a Wednesday");
        assert_eq!(weekday(1.0), 0, "Excel says 1 January 1900 was a Sunday");
        assert_eq!(serial_to_hms(0.75), (18, 0, 0));
        assert_eq!(serial_to_hms(0.999999), (23, 59, 59));
    }

    #[test]
    fn dates_and_times() {
        let d = 45322.0; // 2024-01-31
        assert_eq!(f(d, "dd.mm.yyyy"), "31.01.2024");
        assert_eq!(f(d, "yyyy-mm-dd"), "2024-01-31");
        assert_eq!(f(d, "d/m/yy"), "31/1/24");
        assert_eq!(f(d, "mmm d, yyyy"), "Jan 31, 2024");
        assert_eq!(f(d, "dddd, mmmm d"), "Wednesday, January 31");
        assert_eq!(format_number(d, "dddd d mmmm yyyy", &Locale::PL), "środa 31 styczeń 2024");
        assert_eq!(f(d + 0.5, "h:mm"), "12:00");
        assert_eq!(f(d + 0.75 + 30.0 / 86400.0, "hh:mm:ss"), "18:00:30");
        assert_eq!(f(d + 0.75, "h:mm AM/PM"), "6:00 PM");
        assert_eq!(f(d + 0.0, "h:mm AM/PM"), "12:00 AM");
        assert_eq!(f(1.5, "[h]:mm"), "36:00");
        assert_eq!(f(d + 0.5, "yyyy-mm-dd hh:mm"), "2024-01-31 12:00");
        assert!(is_date_code("dd.mm.yyyy") && is_date_code("[h]:mm") && !is_date_code("0.00") && !is_date_code("#,##0 \"d\""));
    }

    #[test]
    fn numbers_become_text_with_15_digits() {
        assert_eq!(num_to_text(1.0 / 3.0), "0.333333333333333");
        assert_eq!(num_to_text(0.1 + 0.2), "0.3");
        assert_eq!(num_to_text(100.0), "100");
        assert_eq!(num_to_text(-2.5), "-2.5");
        assert_eq!(num_to_text(1e15), "1000000000000000");
        assert_eq!(num_to_text(1.5e25), "1.5E+25");
        assert_eq!(num_to_text(0.00001), "0.00001");
        assert_eq!(num_to_text(123456789012345678.0), "123456789012346000");
    }
}
