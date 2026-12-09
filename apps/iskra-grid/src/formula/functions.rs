//! The worksheet functions. `call` runs one by name; the lazy ones (IF, IFS, IFERROR, IFNA,
//! CHOOSE, SWITCH) evaluate only the arguments they need.

use super::eval::{Arr, Ev, Site, Val, compare, err, parse_datetime, text_to_num, to_bool, to_num, to_text};
use super::parser::Expr;
use crate::model::{ErrKind, Pos, Range, Value};
use crate::numfmt;
use std::cmp::Ordering;

type R = Result<Val, ErrKind>;

fn s(v: Value) -> R {
    Ok(Val::S(v))
}
fn n(x: f64) -> R {
    if x.is_finite() { s(Value::Num(x)) } else { Err(ErrKind::Num) }
}
fn b(x: bool) -> R {
    s(Value::Bool(x))
}
fn t(x: impl Into<String>) -> R {
    s(Value::text(x))
}
fn na<T>() -> Result<T, ErrKind> {
    Err(ErrKind::Na)
}

/// The arguments, evaluated, with helpers to read them.
struct A<'e, 'a> {
    ev: &'e Ev<'a>,
    site: Site,
    v: Vec<Val>,
    omitted: Vec<bool>,
}

impl<'e, 'a> A<'e, 'a> {
    fn len(&self) -> usize {
        self.v.len()
    }
    fn has(&self, i: usize) -> bool {
        i < self.v.len() && !self.omitted[i]
    }
    fn val(&self, i: usize) -> Value {
        self.v.get(i).cloned().map_or(Value::Empty, |v| self.ev.scalar(v, self.site))
    }
    fn num(&self, i: usize) -> Result<f64, ErrKind> {
        to_num(&self.val(i))
    }
    fn num_or(&self, i: usize, d: f64) -> Result<f64, ErrKind> {
        if self.has(i) { self.num(i) } else { Ok(d) }
    }
    fn int_or(&self, i: usize, d: i64) -> Result<i64, ErrKind> {
        Ok(self.num_or(i, d as f64)?.trunc() as i64)
    }
    fn text(&self, i: usize) -> Result<String, ErrKind> {
        to_text(&self.val(i))
    }
    fn flag_or(&self, i: usize, d: bool) -> Result<bool, ErrKind> {
        if self.has(i) { to_bool(&self.val(i)) } else { Ok(d) }
    }
    fn arr(&self, i: usize) -> Arr {
        self.ev.arr(&self.v[i])
    }
    /// A date: a serial, or text that reads as one.
    fn date(&self, i: usize) -> Result<f64, ErrKind> {
        match self.val(i) {
            Value::Text(x) => parse_datetime(&x).or_else(|| text_to_num(&x)).ok_or(ErrKind::Value),
            v => to_num(&v),
        }
    }
    /// The numbers of all arguments, as SUM reads them: in a range only numbers count; typed
    /// directly, booleans and numeric text count too. The first error is returned.
    fn numbers(&self, from: usize) -> Result<Vec<f64>, ErrKind> {
        let mut out = vec![];
        for (i, v) in self.v.iter().enumerate().skip(from) {
            if self.omitted[i] {
                continue;
            }
            match v {
                Val::S(x) => match x {
                    Value::Empty => {}
                    x => out.push(to_num(x)?),
                },
                Val::R(sh, r) => {
                    for (_, x) in self.ev.cells(*sh, *r) {
                        match x {
                            Value::Num(v) => out.push(v),
                            Value::Err(e) => return Err(e),
                            _ => {}
                        }
                    }
                }
                Val::A(a) => {
                    for x in &a.d {
                        match x {
                            Value::Num(v) => out.push(*v),
                            Value::Err(e) => return Err(*e),
                            _ => {}
                        }
                    }
                }
            }
        }
        Ok(out)
    }
}

// ---- criteria (SUMIF, COUNTIF, ...) ----------------------------------------------------------

#[derive(Debug)]
enum Crit {
    Num(char, f64),
    /// "=", "<>" with text, wildcards allowed.
    Text(bool, String),
    Blank(bool),
    Ord(char, String),
}

fn wildcard(pat: &[char], s: &[char]) -> bool {
    match pat.first() {
        None => s.is_empty(),
        Some('*') => (0..=s.len()).any(|k| wildcard(&pat[1..], &s[k..])),
        Some('?') => !s.is_empty() && wildcard(&pat[1..], &s[1..]),
        Some('~') if pat.len() > 1 => !s.is_empty() && s[0] == pat[1] && wildcard(&pat[2..], &s[1..]),
        Some(c) => !s.is_empty() && s[0] == *c && wildcard(&pat[1..], &s[1..]),
    }
}

fn like(pat: &str, text: &str) -> bool {
    let p: Vec<char> = pat.to_lowercase().chars().collect();
    let x: Vec<char> = text.to_lowercase().chars().collect();
    wildcard(&p, &x)
}

impl Crit {
    fn parse(v: &Value) -> Crit {
        match v {
            Value::Num(x) => Crit::Num('=', *x),
            Value::Bool(x) => Crit::Num('=', *x as u8 as f64),
            Value::Text(txt) => {
                let (op, rest) = ["<=", ">=", "<>", "<", ">", "="].iter().find_map(|o| txt.strip_prefix(o).map(|r| (*o, r))).unwrap_or(("=", txt.as_str()));
                let c = match op {
                    "<=" => 'l',
                    ">=" => 'g',
                    "<>" => '!',
                    "<" => '<',
                    ">" => '>',
                    _ => '=',
                };
                if rest.is_empty() {
                    return Crit::Blank(c != '!');
                }
                if let Some(x) = text_to_num(rest) {
                    return Crit::Num(c, x);
                }
                match c {
                    '=' => Crit::Text(true, rest.to_string()),
                    '!' => Crit::Text(false, rest.to_string()),
                    c => Crit::Ord(c, rest.to_string()),
                }
            }
            Value::Empty => Crit::Num('=', 0.0),
            Value::Err(_) => Crit::Text(true, String::new()),
        }
    }

    fn matches(&self, v: &Value) -> bool {
        match self {
            Crit::Num(op, x) => {
                let y = match v {
                    Value::Num(y) => *y,
                    Value::Text(txt) if matches!(op, '=' | '!') => match text_to_num(txt) {
                        Some(y) => y,
                        None => return *op == '!',
                    },
                    Value::Bool(_) | Value::Text(_) | Value::Err(_) => return *op == '!',
                    Value::Empty => return *op == '!',
                };
                match op {
                    '=' => y == *x,
                    '!' => y != *x,
                    '<' => y < *x,
                    '>' => y > *x,
                    'l' => y <= *x,
                    _ => y >= *x,
                }
            }
            Crit::Text(eq, pat) => {
                let hit = matches!(v, Value::Text(txt) if like(pat, txt));
                hit == *eq
            }
            Crit::Blank(eq) => {
                let blank = matches!(v, Value::Empty) || matches!(v, Value::Text(t) if t.is_empty());
                blank == *eq
            }
            Crit::Ord(op, rhs) => match v {
                Value::Text(txt) => {
                    let o = txt.to_lowercase().cmp(&rhs.to_lowercase());
                    match op {
                        '<' => o.is_lt(),
                        '>' => o.is_gt(),
                        'l' => o.is_le(),
                        _ => o.is_ge(),
                    }
                }
                _ => false,
            },
        }
    }
}

/// The cells of `r` that match every (range, criterion) pair, as offsets from the first range's
/// top left. `ranges[0]` sets the shape.
fn matching(ev: &Ev, pairs: &[(Arr, Crit)]) -> Vec<(usize, usize)> {
    let (rows, cols) = (pairs[0].0.rows, pairs[0].0.cols);
    let mut out = vec![];
    for i in 0..rows {
        for j in 0..cols {
            if pairs.iter().all(|(a, c)| i < a.rows && j < a.cols && c.matches(a.get(i, j))) {
                out.push((i, j));
            }
        }
    }
    let _ = ev;
    out
}

/// The block of `v` that lines up with a criteria range of `rows` x `cols` (a sum range may be
/// given as just its top-left cell).
fn aligned(ev: &Ev, v: &Val, rows: u32, cols: u32) -> Arr {
    match v {
        Val::R(sh, r) => {
            let r2 = Range::new(r.a, Pos::new((r.a.row + rows - 1).min(crate::model::MAX_ROWS - 1), (r.a.col + cols - 1).min(crate::model::MAX_COLS - 1)));
            ev.arr(&Val::R(*sh, ev.used(*sh, r2)))
        }
        other => ev.arr(other),
    }
}

/// The shape of a criteria range, before clamping to the data.
fn shape(v: &Val) -> (u32, u32) {
    match v {
        Val::R(_, r) => (r.rows(), r.cols()),
        Val::A(a) => (a.rows as u32, a.cols as u32),
        Val::S(_) => (1, 1),
    }
}

/// SUMIF family. `sum` is the range to add up (None: COUNTIFS), `pairs` the criteria.
fn conditional(ev: &Ev, at: Site, sum: Option<&Val>, crit: &[(&Val, &Val)]) -> Result<(f64, usize, Vec<f64>), ErrKind> {
    let (rows, cols) = shape(crit[0].0);
    for (r, _) in crit {
        if shape(r) != (rows, cols) {
            return Err(ErrKind::Value);
        }
    }
    let mut pairs = vec![];
    for (r, c) in crit {
        let a = aligned(ev, r, rows, cols);
        pairs.push((a, Crit::parse(&ev.scalar((*c).clone(), at))));
    }
    // Rows past the data are empty: they matter only to a criterion that matches blanks.
    let hits = matching(ev, &pairs);
    let vals = match sum {
        Some(sv) => {
            let a = aligned(ev, sv, rows, cols);
            hits.iter().filter_map(|&(i, j)| if i < a.rows && j < a.cols { if let Value::Num(x) = a.get(i, j) { Some(*x) } else { None } } else { None }).collect::<Vec<_>>()
        }
        None => vec![],
    };
    Ok((vals.iter().sum(), hits.len(), vals))
}

// ---- helpers ---------------------------------------------------------------------------------

fn round_digits(x: f64, d: i32, mode: char) -> f64 {
    if !x.is_finite() {
        return x;
    }
    let k = 10f64.powi(d.abs());
    let scaled = if d >= 0 { x.abs() * k } else { x.abs() / k };
    // 1.005 is stored as 1.00499999999999989...; Excel works from 15 digits, so nudge.
    let scaled = scaled * (1.0 + 4.0 * f64::EPSILON);
    let r = match mode {
        'u' => (scaled - 4.0 * f64::EPSILON * scaled).ceil(),
        'd' => scaled.floor(),
        _ => scaled.round(),
    };
    let r = if d >= 0 { r / k } else { r * k };
    r.copysign(x)
}

fn proper(sx: &str) -> String {
    let mut prev_letter = false;
    sx.chars()
        .map(|c| {
            let out: String = if c.is_alphabetic() { if prev_letter { c.to_lowercase().collect() } else { c.to_uppercase().collect() } } else { c.to_string() };
            prev_letter = c.is_alphabetic();
            out
        })
        .collect()
}

fn trim_excel(sx: &str) -> String {
    sx.split(' ').filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ")
}

/// 1 = in the lookup row/column, positions are 0-based.
fn find_exact(vals: &[Value], key: &Value) -> Option<usize> {
    match key {
        Value::Text(pat) if pat.contains(['*', '?', '~']) => vals.iter().position(|v| matches!(v, Value::Text(x) if like(pat, x))),
        _ => vals.iter().position(|v| !matches!((v, key), (Value::Empty, _)) && same_kind(v, key) && compare(v, key) == Ordering::Equal),
    }
}

fn same_kind(a: &Value, b: &Value) -> bool {
    matches!((a, b), (Value::Num(_), Value::Num(_)) | (Value::Text(_), Value::Text(_)) | (Value::Bool(_), Value::Bool(_)))
}

/// MATCH type 1 (largest value <= key, ascending data) or -1 (smallest value >= key, descending).
fn find_approx(vals: &[Value], key: &Value, desc: bool) -> Option<usize> {
    let mut best = None;
    for (i, v) in vals.iter().enumerate() {
        if !same_kind(v, key) {
            continue;
        }
        let o = compare(v, key);
        let ok = if desc { o != Ordering::Less } else { o != Ordering::Greater };
        if ok {
            best = Some(i);
        } else if !desc {
            // Sorted ascending: nothing after this can match.
            break;
        }
    }
    best
}

fn vec_of(a: &Arr) -> Vec<Value> {
    a.d.clone()
}

fn weeknum(serial: f64, kind: i64) -> f64 {
    let (y, _, _) = numfmt::serial_to_ymd(serial);
    if kind == 21 {
        // ISO 8601: the week with the year's first Thursday is week 1.
        let wd = (numfmt::weekday(serial) + 6) % 7; // Monday = 0
        let thursday = serial.floor() - wd as f64 + 3.0;
        let (ty, _, _) = numfmt::serial_to_ymd(thursday);
        let jan1 = numfmt::ymd_to_serial(ty, 1, 1);
        return ((thursday - jan1) / 7.0).floor() + 1.0;
    }
    let start_monday = matches!(kind, 2 | 11 | 12 | 13 | 14 | 15 | 16 | 17);
    let jan1 = numfmt::ymd_to_serial(y, 1, 1);
    let first_wd = numfmt::weekday(jan1); // 0 = Sunday
    let offset = if start_monday { (first_wd + 6) % 7 } else { first_wd };
    (((serial.floor() - jan1) + offset as f64) / 7.0).floor() + 1.0
}

fn add_months(serial: f64, m: i64) -> f64 {
    let (y, mo, d) = numfmt::serial_to_ymd(serial);
    let total = y * 12 + (mo - 1) + m;
    let (ny, nm) = (total.div_euclid(12), total.rem_euclid(12) + 1);
    let last = days_in_month(ny, nm);
    numfmt::ymd_to_serial(ny, nm, d.min(last))
}

fn days_in_month(y: i64, m: i64) -> i64 {
    numfmt::days_from_civil(if m == 12 { y + 1 } else { y }, if m == 12 { 1 } else { m + 1 }, 1) - numfmt::days_from_civil(y, m, 1)
}

fn is_workday(serial: f64, holidays: &[f64]) -> bool {
    let wd = numfmt::weekday(serial);
    wd != 0 && wd != 6 && !holidays.contains(&serial.floor())
}

fn datedif(a: f64, b: f64, unit: &str) -> Result<f64, ErrKind> {
    if a > b {
        return Err(ErrKind::Num);
    }
    let ((y1, m1, d1), (y2, m2, d2)) = (numfmt::serial_to_ymd(a), numfmt::serial_to_ymd(b));
    let months = (y2 - y1) * 12 + (m2 - m1) - if d2 < d1 { 1 } else { 0 };
    Ok(match unit.to_uppercase().as_str() {
        "Y" => (months / 12) as f64,
        "M" => months as f64,
        "D" => (b.floor() - a.floor()) as f64,
        "MD" => {
            // Days from the start date moved forward by the whole months.
            let t = m1 - 1 + months;
            b.floor() - numfmt::ymd_to_serial(y1 + t.div_euclid(12), t.rem_euclid(12) + 1, d1)
        }
        "YM" => (months % 12) as f64,
        "YD" => {
            let mut y = y2;
            let mut anniv = numfmt::ymd_to_serial(y, m1, d1.min(days_in_month(y, m1)));
            if anniv > b.floor() {
                y -= 1;
                anniv = numfmt::ymd_to_serial(y, m1, d1.min(days_in_month(y, m1)));
            }
            b.floor() - anniv
        }
        _ => return Err(ErrKind::Num),
    })
}

fn variance(x: &[f64], sample: bool) -> Result<f64, ErrKind> {
    let k = x.len();
    if k == 0 || (sample && k < 2) {
        return Err(ErrKind::Div0);
    }
    let mean = x.iter().sum::<f64>() / k as f64;
    Ok(x.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / if sample { k - 1 } else { k } as f64)
}

/// TEXT(value, code).
fn text_fn(v: &Value, code: &str) -> Result<String, ErrKind> {
    let loc = crate::format::Locale::EN;
    match v {
        Value::Err(e) => Err(*e),
        Value::Text(x) => Ok(match text_to_num(x) {
            Some(nv) if !code.contains('@') => numfmt::format_number(nv, code, &loc),
            _ => numfmt::format_text(x, code),
        }),
        Value::Bool(x) => Ok(if *x { "TRUE" } else { "FALSE" }.into()),
        v => Ok(numfmt::format_number(to_num(v)?, code, &loc)),
    }
}

pub fn call(ev: &Ev, name: &str, args: &[Expr], at: Site) -> Val {
    match call_inner(ev, name, args, at) {
        Ok(v) => v,
        Err(e) => err(e),
    }
}

fn lazy_cond(ev: &Ev, e: &Expr, at: Site) -> Result<bool, ErrKind> {
    let v = ev.eval(e, at);
    to_bool(&ev.scalar(v, at))
}

fn call_inner(ev: &Ev, name: &str, args: &[Expr], at: Site) -> R {
    // The functions that must not evaluate every argument.
    match name {
        "IF" => {
            if args.len() < 2 || args.len() > 3 {
                return Err(ErrKind::Value);
            }
            let c = lazy_cond(ev, &args[0], at)?;
            return match (c, args.get(2)) {
                (true, _) => Ok(ev.eval(&args[1], at)),
                (false, Some(e)) => Ok(ev.eval(e, at)),
                (false, None) => b(false),
            };
        }
        "IFS" => {
            for pair in args.chunks(2) {
                if pair.len() < 2 {
                    return Err(ErrKind::Value);
                }
                if lazy_cond(ev, &pair[0], at)? {
                    return Ok(ev.eval(&pair[1], at));
                }
            }
            return na();
        }
        "IFERROR" | "IFNA" => {
            if args.len() != 2 {
                return Err(ErrKind::Value);
            }
            let v = ev.eval(&args[0], at);
            let sc = ev.scalar(v.clone(), at);
            let hit = match (&sc, name) {
                (Value::Err(ErrKind::Na), _) => true,
                (Value::Err(_), "IFERROR") => true,
                _ => false,
            };
            return Ok(if hit { ev.eval(&args[1], at) } else { v });
        }
        "CHOOSE" => {
            if args.len() < 2 {
                return Err(ErrKind::Value);
            }
            let i = ev.eval(&args[0], at);
            let i = to_num(&ev.scalar(i, at))?.trunc() as usize;
            return match args.get(i) {
                Some(e) if i >= 1 => Ok(ev.eval(e, at)),
                _ => Err(ErrKind::Value),
            };
        }
        "SWITCH" => {
            if args.len() < 3 {
                return Err(ErrKind::Value);
            }
            let v = ev.eval(&args[0], at);
            let key = ev.scalar(v, at);
            if let Value::Err(e) = key {
                return Err(e);
            }
            let rest = &args[1..];
            for pair in rest.chunks(2) {
                if pair.len() == 2 {
                    let c = ev.eval(&pair[0], at);
                    let c = ev.scalar(c, at);
                    if compare(&c, &key) == Ordering::Equal && same_kind_loose(&c, &key) {
                        return Ok(ev.eval(&pair[1], at));
                    }
                } else {
                    return Ok(ev.eval(&pair[0], at)); // the default
                }
            }
            return na();
        }
        _ => {}
    }
    let a = A { ev, site: at, v: args.iter().map(|e| ev.eval(e, at)).collect(), omitted: args.iter().map(|e| matches!(e, Expr::Call(n, _) if n == "\u{0}OMITTED")).collect() };
    let argc = a.len();
    let need = |lo: usize, hi: usize| if argc < lo || argc > hi { Err(ErrKind::Value) } else { Ok(()) };
    match name {
        // ---- math ----
        "SUM" => n(a.numbers(0)?.iter().sum::<f64>() + 0.0), // + 0.0: an empty sum is 0, not -0
        "PRODUCT" => n(a.numbers(0)?.iter().product()),
        "AVERAGE" => {
            let x = a.numbers(0)?;
            if x.is_empty() { Err(ErrKind::Div0) } else { n(x.iter().sum::<f64>() / x.len() as f64) }
        }
        "MIN" => n(a.numbers(0)?.into_iter().fold(None, |m: Option<f64>, x| Some(m.map_or(x, |m| m.min(x)))).unwrap_or(0.0)),
        "MAX" => n(a.numbers(0)?.into_iter().fold(None, |m: Option<f64>, x| Some(m.map_or(x, |m| m.max(x)))).unwrap_or(0.0)),
        "COUNT" => {
            let mut k = 0;
            for (i, v) in a.v.iter().enumerate() {
                match v {
                    Val::S(x) if !a.omitted[i] => {
                        if to_num(x).is_ok() && !matches!(x, Value::Empty) {
                            k += 1;
                        }
                    }
                    Val::S(_) => {}
                    Val::R(sh, r) => k += ev.cells(*sh, *r).iter().filter(|(_, x)| matches!(x, Value::Num(_))).count(),
                    Val::A(m) => k += m.d.iter().filter(|x| matches!(x, Value::Num(_))).count(),
                }
            }
            n(k as f64)
        }
        "COUNTA" => {
            let mut k = 0;
            for (i, v) in a.v.iter().enumerate() {
                match v {
                    Val::S(_) => k += usize::from(!a.omitted[i]),
                    Val::R(sh, r) => k += ev.cells(*sh, *r).iter().filter(|(_, x)| !matches!(x, Value::Empty)).count(),
                    Val::A(m) => k += m.d.iter().filter(|x| !matches!(x, Value::Empty)).count(),
                }
            }
            n(k as f64)
        }
        "COUNTBLANK" => {
            need(1, 1)?;
            match &a.v[0] {
                Val::R(sh, r) => {
                    let total = r.rows() as f64 * r.cols() as f64;
                    let filled = ev.cells(*sh, *r).iter().filter(|(_, x)| !matches!(x, Value::Empty) && !matches!(x, Value::Text(t) if t.is_empty())).count();
                    n(total - filled as f64)
                }
                other => {
                    let m = ev.arr(other);
                    n(m.d.iter().filter(|x| matches!(x, Value::Empty) || matches!(x, Value::Text(t) if t.is_empty())).count() as f64)
                }
            }
        }
        "ROUND" | "ROUNDUP" | "ROUNDDOWN" => {
            need(2, 2)?;
            n(round_digits(a.num(0)?, a.num(1)?.trunc() as i32, match name { "ROUNDUP" => 'u', "ROUNDDOWN" => 'd', _ => 'r' }))
        }
        "INT" => {
            need(1, 1)?;
            n(a.num(0)?.floor())
        }
        "TRUNC" => n(round_digits(a.num(0)?, a.num_or(1, 0.0)?.trunc() as i32, 'd')),
        "MOD" => {
            need(2, 2)?;
            let (x, y) = (a.num(0)?, a.num(1)?);
            if y == 0.0 { Err(ErrKind::Div0) } else { n(x - y * (x / y).floor()) }
        }
        "ABS" => n(a.num(0)?.abs()),
        "SIGN" => n(a.num(0)?.signum() * if a.num(0)? == 0.0 { 0.0 } else { 1.0 }),
        "POWER" => {
            need(2, 2)?;
            let (x, y) = (a.num(0)?, a.num(1)?);
            if x == 0.0 && y == 0.0 { Err(ErrKind::Num) } else if x == 0.0 && y < 0.0 { Err(ErrKind::Div0) } else { n(x.powf(y)) }
        }
        "SQRT" => {
            let x = a.num(0)?;
            if x < 0.0 { Err(ErrKind::Num) } else { n(x.sqrt()) }
        }
        "EXP" => n(a.num(0)?.exp()),
        "SIN" => n(a.num(0)?.sin()),
        "COS" => n(a.num(0)?.cos()),
        "TAN" => n(a.num(0)?.tan()),
        "ATAN" => n(a.num(0)?.atan()),
        "SINH" => n(a.num(0)?.sinh()),
        "COSH" => n(a.num(0)?.cosh()),
        "TANH" => n(a.num(0)?.tanh()),
        "ASINH" => n(a.num(0)?.asinh()),
        "DEGREES" => n(a.num(0)?.to_degrees()),
        "RADIANS" => n(a.num(0)?.to_radians()),
        "ASIN" | "ACOS" => {
            let x = a.num(0)?;
            if !(-1.0..=1.0).contains(&x) { Err(ErrKind::Num) } else { n(if name == "ASIN" { x.asin() } else { x.acos() }) }
        }
        "ATAN2" => {
            need(2, 2)?;
            let (x, y) = (a.num(0)?, a.num(1)?);
            if x == 0.0 && y == 0.0 { Err(ErrKind::Div0) } else { n(y.atan2(x)) }
        }
        "FACT" => {
            let x = a.num(0)?.trunc();
            if x < 0.0 || x > 170.0 { Err(ErrKind::Num) } else { n((1..=x as u64).fold(1.0, |p, k| p * k as f64)) }
        }
        "LN" => {
            let x = a.num(0)?;
            if x <= 0.0 { Err(ErrKind::Num) } else { n(x.ln()) }
        }
        "LOG10" => {
            let x = a.num(0)?;
            if x <= 0.0 { Err(ErrKind::Num) } else { n(x.log10()) }
        }
        "LOG" => {
            let (x, base) = (a.num(0)?, a.num_or(1, 10.0)?);
            if x <= 0.0 || base <= 0.0 || base == 1.0 { Err(ErrKind::Num) } else { n(x.ln() / base.ln()) }
        }
        "PI" => n(std::f64::consts::PI),
        "CEILING" | "FLOOR" => {
            let (x, sig) = (a.num(0)?, a.num_or(1, 1.0)?);
            if sig == 0.0 {
                return n(0.0);
            }
            if x > 0.0 && sig < 0.0 {
                return Err(ErrKind::Num);
            }
            let q = x / sig;
            n(if name == "CEILING" { q.ceil() * sig } else { q.floor() * sig })
        }
        "SUMPRODUCT" => {
            if a.v.is_empty() {
                return Err(ErrKind::Value);
            }
            let arrs: Vec<Arr> = (0..argc).map(|i| a.arr(i)).collect();
            if arrs.iter().any(|m| (m.rows, m.cols) != (arrs[0].rows, arrs[0].cols)) {
                return Err(ErrKind::Value);
            }
            let mut sum = 0.0;
            for k in 0..arrs[0].d.len() {
                let mut p = 1.0;
                for m in &arrs {
                    match &m.d[k] {
                        Value::Num(x) => p *= x,
                        Value::Err(e) => return Err(*e),
                        _ => p = 0.0,
                    }
                }
                sum += p;
            }
            n(sum)
        }
        "SUMIF" | "AVERAGEIF" => {
            need(2, 3)?;
            let sum = if argc == 3 { &a.v[2] } else { &a.v[0] };
            let (total, _, vals) = conditional(ev, at, Some(sum), &[(&a.v[0], &a.v[1])])?;
            if name == "SUMIF" { n(total) } else if vals.is_empty() { Err(ErrKind::Div0) } else { n(total / vals.len() as f64) }
        }
        "SUMIFS" | "AVERAGEIFS" => {
            if argc < 3 || argc % 2 == 0 {
                return Err(ErrKind::Value);
            }
            let crit: Vec<(&Val, &Val)> = a.v[1..].chunks(2).map(|c| (&c[0], &c[1])).collect();
            let (total, _, vals) = conditional(ev, at, Some(&a.v[0]), &crit)?;
            if name == "SUMIFS" { n(total) } else if vals.is_empty() { Err(ErrKind::Div0) } else { n(total / vals.len() as f64) }
        }
        "COUNTIF" => {
            need(2, 2)?;
            n(conditional(ev, at, None, &[(&a.v[0], &a.v[1])])?.1 as f64)
        }
        "COUNTIFS" => {
            if argc < 2 || argc % 2 == 1 {
                return Err(ErrKind::Value);
            }
            let crit: Vec<(&Val, &Val)> = a.v.chunks(2).map(|c| (&c[0], &c[1])).collect();
            n(conditional(ev, at, None, &crit)?.1 as f64)
        }
        // ---- logic ----
        "AND" | "OR" | "XOR" => {
            let mut vals = vec![];
            for (i, v) in a.v.iter().enumerate() {
                match v {
                    Val::S(x) => {
                        if !a.omitted[i] {
                            vals.push(to_bool(x)?)
                        }
                    }
                    other => {
                        for x in ev.arr(other).d {
                            match x {
                                Value::Bool(v) => vals.push(v),
                                Value::Num(v) => vals.push(v != 0.0),
                                Value::Err(e) => return Err(e),
                                _ => {}
                            }
                        }
                    }
                }
            }
            if vals.is_empty() {
                return Err(ErrKind::Value);
            }
            b(match name {
                "AND" => vals.iter().all(|x| *x),
                "OR" => vals.iter().any(|x| *x),
                _ => vals.iter().filter(|x| **x).count() % 2 == 1,
            })
        }
        "NOT" => {
            need(1, 1)?;
            b(!to_bool(&a.val(0))?)
        }
        "TRUE" => b(true),
        "FALSE" => b(false),
        "NA" => na(),
        // ---- type checks ----
        "ISBLANK" => b(matches!(a.val(0), Value::Empty)),
        "ISNUMBER" => b(matches!(a.val(0), Value::Num(_))),
        "ISTEXT" => b(matches!(a.val(0), Value::Text(_))),
        "ISLOGICAL" => b(matches!(a.val(0), Value::Bool(_))),
        "ISERROR" => b(matches!(a.val(0), Value::Err(_))),
        "ISNA" => b(matches!(a.val(0), Value::Err(ErrKind::Na))),
        "ISERR" => b(matches!(a.val(0), Value::Err(e) if e != ErrKind::Na)),
        "N" => s(match a.val(0) {
            Value::Num(x) => Value::Num(x),
            Value::Bool(x) => Value::Num(x as u8 as f64),
            Value::Err(e) => Value::Err(e),
            _ => Value::Num(0.0),
        }),
        // ---- lookup ----
        "ROW" | "COLUMN" => {
            let row = name == "ROW";
            match a.v.first() {
                None => n(if row { at.pos.row } else { at.pos.col } as f64 + 1.0),
                Some(Val::R(_, r)) => n(if row { r.a.row } else { r.a.col } as f64 + 1.0),
                _ => Err(ErrKind::Value),
            }
        }
        "ROWS" | "COLUMNS" => {
            need(1, 1)?;
            let (r, c) = shape(&a.v[0]);
            n(if name == "ROWS" { r } else { c } as f64)
        }
        "VLOOKUP" | "HLOOKUP" => {
            need(3, 4)?;
            let key = a.val(0);
            if let Value::Err(e) = key {
                return Err(e);
            }
            let m = a.arr(1);
            let idx = a.num(2)?.trunc() as i64;
            let vertical = name == "VLOOKUP";
            let (len, depth) = if vertical { (m.rows, m.cols) } else { (m.cols, m.rows) };
            if idx < 1 {
                return Err(ErrKind::Value);
            }
            if idx as usize > depth {
                return Err(ErrKind::Ref);
            }
            let line: Vec<Value> = (0..len).map(|i| if vertical { m.get(i, 0).clone() } else { m.get(0, i).clone() }).collect();
            let pos = if a.flag_or(3, true)? { find_approx(&line, &key, false) } else { find_exact(&line, &key) };
            let i = pos.ok_or(ErrKind::Na)?;
            s(if vertical { m.get(i, idx as usize - 1).clone() } else { m.get(idx as usize - 1, i).clone() })
        }
        "MATCH" => {
            need(2, 3)?;
            let key = a.val(0);
            if let Value::Err(e) = key {
                return Err(e);
            }
            let m = a.arr(1);
            if m.rows != 1 && m.cols != 1 {
                return na();
            }
            let vals = vec_of(&m);
            let kind = a.num_or(2, 1.0)?;
            let pos = if kind == 0.0 { find_exact(&vals, &key) } else { find_approx(&vals, &key, kind < 0.0) };
            n(pos.ok_or(ErrKind::Na)? as f64 + 1.0)
        }
        "XMATCH" | "XLOOKUP" => {
            let x = name == "XLOOKUP";
            if x { need(3, 6)? } else { need(2, 4)? }
            let key = a.val(0);
            if let Value::Err(e) = key {
                return Err(e);
            }
            let look = a.arr(1);
            if look.rows != 1 && look.cols != 1 {
                return Err(ErrKind::Value);
            }
            let vals = vec_of(&look);
            let (mode_i, search_i) = if x { (4, 5) } else { (2, 3) };
            let mode = a.num_or(mode_i, 0.0)? as i64;
            let search = a.num_or(search_i, 1.0)? as i64;
            let order: Vec<usize> = if search < 0 { (0..vals.len()).rev().collect() } else { (0..vals.len()).collect() };
            let mut found = None;
            match mode {
                0 | 2 => {
                    for &i in &order {
                        let hit = if mode == 2 { matches!((&vals[i], &key), (Value::Text(x), Value::Text(p)) if like(p, x)) } else { same_kind(&vals[i], &key) && compare(&vals[i], &key) == Ordering::Equal };
                        if hit {
                            found = Some(i);
                            break;
                        }
                    }
                }
                -1 | 1 => {
                    // The exact match, or the next smaller (-1) / larger (1) item.
                    let mut best: Option<usize> = None;
                    for &i in &order {
                        if !same_kind(&vals[i], &key) {
                            continue;
                        }
                        let o = compare(&vals[i], &key);
                        if o == Ordering::Equal {
                            best = Some(i);
                            break;
                        }
                        let better = |j: usize| if mode == -1 { compare(&vals[i], &vals[j]) == Ordering::Greater } else { compare(&vals[i], &vals[j]) == Ordering::Less };
                        if (mode == -1 && o == Ordering::Less) || (mode == 1 && o == Ordering::Greater) {
                            if best.is_none_or(better) {
                                best = Some(i);
                            }
                        }
                    }
                    found = best;
                }
                _ => return Err(ErrKind::Value),
            }
            if !x {
                return n(found.ok_or(ErrKind::Na)? as f64 + 1.0);
            }
            match found {
                Some(i) => {
                    let ret = a.arr(2);
                    if look.cols == 1 {
                        // A column of keys: return the row i.
                        if ret.rows != look.rows {
                            return Err(ErrKind::Value);
                        }
                        if ret.cols == 1 { s(ret.get(i, 0).clone()) } else { Ok(Val::A(Arr { rows: 1, cols: ret.cols, d: (0..ret.cols).map(|c| ret.get(i, c).clone()).collect() })) }
                    } else {
                        if ret.cols != look.cols {
                            return Err(ErrKind::Value);
                        }
                        if ret.rows == 1 { s(ret.get(0, i).clone()) } else { Ok(Val::A(Arr { rows: ret.rows, cols: 1, d: (0..ret.rows).map(|r| ret.get(r, i).clone()).collect() })) }
                    }
                }
                None if a.has(3) => Ok(a.v[3].clone()),
                None => na(),
            }
        }
        "INDEX" => {
            need(2, 4)?;
            let (r, c) = (a.int_or(1, 0)?, a.int_or(2, 0)?);
            if r < 0 || c < 0 {
                return Err(ErrKind::Value);
            }
            let (rows, cols) = shape(&a.v[0]);
            // A single row or column takes its index from whichever argument is given.
            let (r, c) = if rows == 1 && argc == 2 { (1, r) } else if cols == 1 && argc == 2 { (r, 1) } else if cols == 1 && argc >= 3 && a.omitted.get(1) == Some(&false) && rows == 1 { (1, c) } else { (r, c) };
            if r as u32 > rows || c as u32 > cols {
                return Err(ErrKind::Ref);
            }
            match &a.v[0] {
                Val::R(sh, rg) => {
                    let (r0, c0) = (rg.a.row, rg.a.col);
                    let new = match (r, c) {
                        (0, 0) => *rg,
                        (0, c) => Range::new(Pos::new(r0, c0 + c as u32 - 1), Pos::new(rg.b.row, c0 + c as u32 - 1)),
                        (r, 0) => Range::new(Pos::new(r0 + r as u32 - 1, c0), Pos::new(r0 + r as u32 - 1, rg.b.col)),
                        (r, c) => Range::one(Pos::new(r0 + r as u32 - 1, c0 + c as u32 - 1)),
                    };
                    Ok(Val::R(*sh, new))
                }
                other => {
                    let m = ev.arr(other);
                    let (r, c) = (r.max(1) as usize - 1, c.max(1) as usize - 1);
                    s(m.get(r.min(m.rows - 1), c.min(m.cols - 1)).clone())
                }
            }
        }
        "OFFSET" => {
            need(3, 5)?;
            let Val::R(sh, rg) = &a.v[0] else { return Err(ErrKind::Value) };
            let (dr, dc) = (a.num(1)?.trunc() as i64, a.num(2)?.trunc() as i64);
            let h = if a.has(3) { a.num(3)?.trunc() as i64 } else { rg.rows() as i64 };
            let w = if a.has(4) { a.num(4)?.trunc() as i64 } else { rg.cols() as i64 };
            let (r0, c0) = (rg.a.row as i64 + dr, rg.a.col as i64 + dc);
            if h < 1 || w < 1 || r0 < 0 || c0 < 0 || r0 + h > crate::model::MAX_ROWS as i64 || c0 + w > crate::model::MAX_COLS as i64 {
                return Err(ErrKind::Ref);
            }
            Ok(Val::R(*sh, Range::new(Pos::new(r0 as u32, c0 as u32), Pos::new((r0 + h - 1) as u32, (c0 + w - 1) as u32))))
        }
        // ---- text ----
        "CONCAT" | "CONCATENATE" => {
            let mut out = String::new();
            for (i, v) in a.v.iter().enumerate() {
                if a.omitted[i] {
                    continue;
                }
                match v {
                    Val::S(x) => out.push_str(&to_text(x)?),
                    other => {
                        for x in ev.arr(other).d {
                            out.push_str(&to_text(&x)?);
                        }
                    }
                }
            }
            t(out)
        }
        "TEXTJOIN" => {
            if argc < 3 {
                return Err(ErrKind::Value);
            }
            let (delim, skip) = (a.text(0)?, to_bool(&a.val(1))?);
            let mut parts = vec![];
            for v in &a.v[2..] {
                let items = match v {
                    Val::S(x) => vec![x.clone()],
                    other => ev.arr(other).d,
                };
                for x in items {
                    let sx = to_text(&x)?;
                    if !(skip && sx.is_empty()) {
                        parts.push(sx);
                    }
                }
            }
            t(parts.join(&delim))
        }
        "LEFT" | "RIGHT" => {
            need(1, 2)?;
            let (text, k) = (a.text(0)?, a.num_or(1, 1.0)?);
            if k < 0.0 {
                return Err(ErrKind::Value);
            }
            let k = k as usize;
            let c: Vec<char> = text.chars().collect();
            t(if name == "LEFT" { c.iter().take(k).collect::<String>() } else { c[c.len().saturating_sub(k)..].iter().collect::<String>() })
        }
        "MID" => {
            need(3, 3)?;
            let (text, st, k) = (a.text(0)?, a.num(1)?, a.num(2)?);
            if st < 1.0 || k < 0.0 {
                return Err(ErrKind::Value);
            }
            t(text.chars().skip(st as usize - 1).take(k as usize).collect::<String>())
        }
        "LEN" => n(a.text(0)?.chars().count() as f64),
        "LOWER" => t(a.text(0)?.to_lowercase()),
        "UPPER" => t(a.text(0)?.to_uppercase()),
        "PROPER" => t(proper(&a.text(0)?)),
        "TRIM" => t(trim_excel(&a.text(0)?)),
        "SUBSTITUTE" => {
            need(3, 4)?;
            let (text, old, new) = (a.text(0)?, a.text(1)?, a.text(2)?);
            if old.is_empty() {
                return t(text);
            }
            if a.has(3) {
                let which = a.num(3)?.trunc() as usize;
                if which < 1 {
                    return Err(ErrKind::Value);
                }
                let mut out = String::new();
                let mut rest = text.as_str();
                let mut seen = 0;
                while let Some(i) = rest.find(&old) {
                    seen += 1;
                    out.push_str(&rest[..i]);
                    out.push_str(if seen == which { &new } else { &old });
                    rest = &rest[i + old.len()..];
                }
                out.push_str(rest);
                t(out)
            } else {
                t(text.replace(&old, &new))
            }
        }
        "REPLACE" => {
            need(4, 4)?;
            let (text, st, k, new) = (a.text(0)?, a.num(1)?, a.num(2)?, a.text(3)?);
            if st < 1.0 || k < 0.0 {
                return Err(ErrKind::Value);
            }
            let c: Vec<char> = text.chars().collect();
            let st = (st as usize - 1).min(c.len());
            let end = (st + k as usize).min(c.len());
            t(format!("{}{}{}", c[..st].iter().collect::<String>(), new, c[end..].iter().collect::<String>()))
        }
        "FIND" | "SEARCH" => {
            need(2, 3)?;
            let (needle, hay) = (a.text(0)?, a.text(1)?);
            let start = a.num_or(2, 1.0)?;
            if start < 1.0 {
                return Err(ErrKind::Value);
            }
            let h: Vec<char> = hay.chars().collect();
            if start as usize > h.len() + 1 {
                return Err(ErrKind::Value);
            }
            let from = start as usize - 1;
            let found = if name == "FIND" {
                let nd: Vec<char> = needle.chars().collect();
                (from..=h.len().saturating_sub(nd.len())).find(|&i| h[i..].starts_with(&nd))
            } else {
                let (nd, hl): (Vec<char>, Vec<char>) = (needle.to_lowercase().chars().collect(), hay.to_lowercase().chars().collect());
                (from..=hl.len()).find(|&i| (i..=hl.len()).any(|j| wildcard_exact(&nd, &hl[i..j])) && !nd.is_empty() || nd.is_empty() && i == from)
            };
            n(found.ok_or(ErrKind::Value)? as f64 + 1.0)
        }
        "TEXT" => {
            need(2, 2)?;
            let code = a.text(1)?;
            t(text_fn(&a.val(0), &code)?)
        }
        "VALUE" => {
            need(1, 1)?;
            match a.val(0) {
                Value::Text(x) => n(text_to_num(&x).ok_or(ErrKind::Value)?),
                v => n(to_num(&v)?),
            }
        }
        "REPT" => {
            need(2, 2)?;
            let k = a.num(1)?;
            if k < 0.0 {
                return Err(ErrKind::Value);
            }
            t(a.text(0)?.repeat(k as usize))
        }
        "EXACT" => {
            need(2, 2)?;
            b(a.text(0)? == a.text(1)?)
        }
        // ---- dates ----
        "TODAY" => n(ev.now.floor()),
        "NOW" => n(ev.now),
        "DATE" => {
            need(3, 3)?;
            let (mut y, m, d) = (a.num(0)?.trunc() as i64, a.num(1)?.trunc() as i64, a.num(2)?.trunc() as i64);
            if !(0..=9999).contains(&y) {
                return Err(ErrKind::Num);
            }
            if y < 1900 {
                y += 1900;
            }
            // Days roll over too: DATE(2024, 1, 32) is 1 February.
            let base = numfmt::ymd_to_serial(y, m, 1);
            let serial = base + (d - 1) as f64;
            if serial < 0.0 { Err(ErrKind::Num) } else { n(serial) }
        }
        "YEAR" | "MONTH" | "DAY" => {
            need(1, 1)?;
            let d = a.date(0)?;
            if d < 0.0 {
                return Err(ErrKind::Num);
            }
            let (y, m, dd) = numfmt::serial_to_ymd(d);
            n(match name { "YEAR" => y, "MONTH" => m, _ => dd } as f64)
        }
        "WEEKDAY" => {
            need(1, 2)?;
            let wd = numfmt::weekday(a.date(0)?); // 0 = Sunday
            let kind = a.int_or(1, 1)?;
            n(match kind {
                1 => wd + 1,
                2 => (wd + 6) % 7 + 1,
                3 => (wd + 6) % 7,
                11..=17 => {
                    let start = (kind - 10) % 7; // 11 = Monday .. 17 = Sunday
                    let first = if kind == 17 { 0 } else { start };
                    (wd - first).rem_euclid(7) + 1
                }
                _ => return Err(ErrKind::Num),
            } as f64)
        }
        "WEEKNUM" => {
            need(1, 2)?;
            n(weeknum(a.date(0)?, a.int_or(1, 1)?))
        }
        "EDATE" => {
            need(2, 2)?;
            n(add_months(a.date(0)?.floor(), a.num(1)?.trunc() as i64))
        }
        "EOMONTH" => {
            need(2, 2)?;
            let m = add_months(a.date(0)?.floor(), a.num(1)?.trunc() as i64);
            let (y, mo, _) = numfmt::serial_to_ymd(m);
            n(numfmt::ymd_to_serial(y, mo, days_in_month(y, mo)))
        }
        "DATEDIF" => {
            need(3, 3)?;
            n(datedif(a.date(0)?.floor(), a.date(1)?.floor(), &a.text(2)?)?)
        }
        "NETWORKDAYS" | "WORKDAY" => {
            need(2, 3)?;
            let hol: Vec<f64> = if a.has(2) { a.arr(2).d.iter().filter_map(|x| if let Value::Num(v) = x { Some(v.floor()) } else { None }).collect() } else { vec![] };
            let start = a.date(0)?.floor();
            if name == "NETWORKDAYS" {
                let end = a.date(1)?.floor();
                let (lo, hi, sign) = if start <= end { (start, end, 1.0) } else { (end, start, -1.0) };
                let mut k = 0.0;
                let mut d = lo;
                while d <= hi {
                    if is_workday(d, &hol) {
                        k += 1.0;
                    }
                    d += 1.0;
                }
                n(k * sign)
            } else {
                let days = a.num(1)?.trunc() as i64;
                let step = if days < 0 { -1.0 } else { 1.0 };
                let mut left = days.abs();
                let mut d = start;
                while left > 0 {
                    d += step;
                    if is_workday(d, &hol) {
                        left -= 1;
                    }
                }
                n(d)
            }
        }
        "HOUR" | "MINUTE" | "SECOND" => {
            need(1, 1)?;
            let (h, m, sec) = numfmt::serial_to_hms(a.date(0)?);
            n(match name { "HOUR" => h, "MINUTE" => m, _ => sec } as f64)
        }
        "TIME" => {
            need(3, 3)?;
            let total = a.num(0)?.trunc() * 3600.0 + a.num(1)?.trunc() * 60.0 + a.num(2)?.trunc();
            if total < 0.0 { Err(ErrKind::Num) } else { n((total / 86400.0).fract()) }
        }
        // ---- statistics ----
        "MEDIAN" => {
            let mut x = a.numbers(0)?;
            if x.is_empty() {
                return Err(ErrKind::Num);
            }
            x.sort_by(f64::total_cmp);
            let k = x.len();
            n(if k % 2 == 1 { x[k / 2] } else { (x[k / 2 - 1] + x[k / 2]) / 2.0 })
        }
        "MODE" | "MODE.SNGL" => {
            let x = a.numbers(0)?;
            let (mut best, mut best_n) = (None, 1);
            for (i, v) in x.iter().enumerate() {
                let c = x.iter().filter(|w| *w == v).count();
                if c > best_n && x[..i].iter().all(|w| w != v) {
                    best = Some(*v);
                    best_n = c;
                }
            }
            n(best.ok_or(ErrKind::Na)?)
        }
        "STDEV" | "STDEV.S" => n(variance(&a.numbers(0)?, true)?.sqrt()),
        "STDEVP" | "STDEV.P" => n(variance(&a.numbers(0)?, false)?.sqrt()),
        "VAR" | "VAR.S" => n(variance(&a.numbers(0)?, true)?),
        "VARP" | "VAR.P" => n(variance(&a.numbers(0)?, false)?),
        "LARGE" | "SMALL" => {
            need(2, 2)?;
            let mut x = a.numbers(0).map(|_| ()).and_then(|_| {
                let mut v = vec![];
                for i in 0..1 {
                    for val in ev.arr(&a.v[i]).d {
                        match val {
                            Value::Num(x) => v.push(x),
                            Value::Err(e) => return Err(e),
                            _ => {}
                        }
                    }
                }
                Ok(v)
            })?;
            let k = a.num(1)?.ceil();
            if k < 1.0 || k as usize > x.len() {
                return Err(ErrKind::Num);
            }
            x.sort_by(f64::total_cmp);
            n(if name == "SMALL" { x[k as usize - 1] } else { x[x.len() - k as usize] })
        }
        "RANK" | "RANK.EQ" => {
            need(2, 3)?;
            let x = a.num(0)?;
            let list: Vec<f64> = ev.arr(&a.v[1]).d.iter().filter_map(|v| if let Value::Num(y) = v { Some(*y) } else { None }).collect();
            if !list.contains(&x) {
                return na();
            }
            let asc = a.num_or(2, 0.0)? != 0.0;
            n(list.iter().filter(|y| if asc { **y < x } else { **y > x }).count() as f64 + 1.0)
        }
        _ => Err(ErrKind::Name),
    }
}

fn same_kind_loose(a: &Value, b: &Value) -> bool {
    same_kind(a, b) || matches!((a, b), (Value::Empty, _) | (_, Value::Empty))
}

/// `pat` (with wildcards, lowercase) matches the whole of `s`.
fn wildcard_exact(pat: &[char], s: &[char]) -> bool {
    wildcard(pat, s)
}
