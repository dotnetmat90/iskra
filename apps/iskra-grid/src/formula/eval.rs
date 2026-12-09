//! Evaluating a formula tree against the workbook. Values are fetched on demand: a formula cell
//! that is waiting to be recalculated is calculated when another formula first asks for it, so
//! dependencies come out in the right order without sorting, and a cell that asks for itself is a
//! cycle (#CIRC!).

use super::parser::{BinOp, Expr, parse};
use crate::model::{ErrKind, Pos, Range, Value, Workbook};
use crate::numfmt;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

pub type Key = (usize, Pos);

#[derive(Default)]
pub struct State {
    /// Formula cells to recalculate.
    pub dirty: HashSet<Key>,
    /// Their new values.
    pub done: HashMap<Key, Value>,
    stack: HashSet<Key>,
}

/// Where the formula being evaluated sits.
#[derive(Clone, Copy, Debug)]
pub struct Site {
    pub sheet: usize,
    pub pos: Pos,
}

/// A block of values.
#[derive(Clone, Debug, PartialEq)]
pub struct Arr {
    pub rows: usize,
    pub cols: usize,
    pub d: Vec<Value>,
}

impl Arr {
    pub fn get(&self, r: usize, c: usize) -> &Value {
        &self.d[r * self.cols + c]
    }
}

/// What an expression gives: one value, a reference to cells, or a block of values.
#[derive(Clone, Debug)]
pub enum Val {
    S(Value),
    R(usize, Range),
    A(Arr),
}

pub fn err(e: ErrKind) -> Val {
    Val::S(Value::Err(e))
}

pub struct Ev<'a> {
    pub wb: &'a Workbook,
    pub st: RefCell<State>,
    /// The clock, as a serial date (TODAY, NOW).
    pub now: f64,
}

// ---- conversions -----------------------------------------------------------------------------

/// A date or time typed as text → serial: 2024-01-31, 31.01.2024, 1/31/2024, 12:30, 12:30:15.
pub fn parse_datetime(s: &str) -> Option<f64> {
    let s = s.trim();
    let (date, time) = match s.split_once(['T', ' ']) {
        Some((d, t)) if d.contains(['-', '.', '/']) => (Some(d), Some(t)),
        _ if s.contains(':') => (None, Some(s)),
        _ => (Some(s), None),
    };
    let mut serial = 0.0;
    if let Some(d) = date {
        let sep = d.chars().find(|c| matches!(c, '-' | '.' | '/'))?;
        let p: Vec<i64> = d.split(sep).map(|x| x.trim().parse().ok()).collect::<Option<_>>()?;
        if p.len() != 3 {
            return None;
        }
        let (y, m, dd) = match (sep, p[0] > 31) {
            ('-', true) | ('/', true) | ('.', true) => (p[0], p[1], p[2]),
            ('/', false) => (p[2], p[0], p[1]),
            _ => (p[2], p[1], p[0]),
        };
        let y = if y < 100 { if y < 30 { 2000 + y } else { 1900 + y } } else { y };
        if !(1..=12).contains(&m) || !(1..=31).contains(&dd) {
            return None;
        }
        serial = numfmt::ymd_to_serial(y, m, dd);
    }
    if let Some(t) = time {
        let pm = t.to_ascii_uppercase().ends_with("PM");
        let am = t.to_ascii_uppercase().ends_with("AM");
        let t = t.trim_end_matches(|c: char| c.is_ascii_alphabetic() || c == ' ');
        let p: Vec<f64> = t.split(':').map(|x| x.trim().parse().ok()).collect::<Option<_>>()?;
        if p.len() < 2 || p.len() > 3 {
            return None;
        }
        let mut h = p[0];
        if pm && h < 12.0 {
            h += 12.0;
        }
        if am && h == 12.0 {
            h = 0.0;
        }
        serial += (h * 3600.0 + p[1] * 60.0 + p.get(2).copied().unwrap_or(0.0)) / 86400.0;
    }
    Some(serial)
}

/// Text to a number as VALUE and arithmetic read it: numbers, 12%, 1,234.5, dates and times.
pub fn text_to_num(s: &str) -> Option<f64> {
    let t = s.trim().replace('\u{a0}', "");
    if t.is_empty() {
        return None;
    }
    let plain = |x: &str| -> Option<f64> {
        let ok = x.chars().all(|c| c.is_ascii_digit() || matches!(c, '.' | '-' | '+' | 'e' | 'E')) && x.chars().any(|c| c.is_ascii_digit());
        ok.then(|| x.parse::<f64>().ok()).flatten().filter(|v| v.is_finite())
    };
    if let Some(n) = plain(&t) {
        return Some(n);
    }
    if let Some(p) = t.strip_suffix('%').and_then(|x| plain(x.trim())) {
        return Some(p / 100.0);
    }
    if t.contains(',') && !t.contains(' ') {
        if let Some(n) = plain(&t.replace(',', "")) {
            return Some(n);
        }
    }
    parse_datetime(&t)
}

pub fn to_num(v: &Value) -> Result<f64, ErrKind> {
    match v {
        Value::Num(n) => Ok(*n),
        Value::Bool(b) => Ok(*b as u8 as f64),
        Value::Empty => Ok(0.0),
        Value::Text(t) => text_to_num(t).ok_or(ErrKind::Value),
        Value::Err(e) => Err(*e),
    }
}

pub fn to_text(v: &Value) -> Result<String, ErrKind> {
    match v {
        Value::Num(n) => Ok(numfmt::num_to_text(*n)),
        Value::Bool(b) => Ok(if *b { "TRUE" } else { "FALSE" }.into()),
        Value::Empty => Ok(String::new()),
        Value::Text(t) => Ok(t.to_string()),
        Value::Err(e) => Err(*e),
    }
}

pub fn to_bool(v: &Value) -> Result<bool, ErrKind> {
    match v {
        Value::Bool(b) => Ok(*b),
        Value::Num(n) => Ok(*n != 0.0),
        Value::Empty => Ok(false),
        Value::Text(t) if t.eq_ignore_ascii_case("true") => Ok(true),
        Value::Text(t) if t.eq_ignore_ascii_case("false") => Ok(false),
        Value::Text(_) => Err(ErrKind::Value),
        Value::Err(e) => Err(*e),
    }
}

fn rank(v: &Value) -> u8 {
    match v {
        Value::Num(_) | Value::Empty => 0,
        Value::Text(_) => 1,
        Value::Bool(_) => 2,
        Value::Err(_) => 3,
    }
}

/// Excel's ordering: numbers, then text (case-insensitive), then logicals. An empty cell
/// compares as 0, "" or FALSE, whichever the other side is.
pub fn compare(a: &Value, b: &Value) -> std::cmp::Ordering {
    use std::cmp::Ordering::*;
    let (a, b) = match (a, b) {
        (Value::Empty, Value::Text(_)) => (&Value::text(""), b),
        (Value::Text(_), Value::Empty) => (a, &Value::text("")),
        (Value::Empty, Value::Bool(_)) => (&Value::Bool(false), b),
        (Value::Bool(_), Value::Empty) => (a, &Value::Bool(false)),
        _ => (a, b),
    };
    match (a, b) {
        (Value::Text(x), Value::Text(y)) => x.to_lowercase().cmp(&y.to_lowercase()),
        (Value::Bool(x), Value::Bool(y)) => x.cmp(y),
        (x, y) if rank(x) != rank(y) => rank(x).cmp(&rank(y)),
        (x, y) => to_num(x).unwrap_or(0.0).partial_cmp(&to_num(y).unwrap_or(0.0)).unwrap_or(Equal),
    }
}

fn arith(op: BinOp, a: &Value, b: &Value) -> Value {
    use BinOp::*;
    if let Value::Err(e) = a {
        return Value::Err(*e);
    }
    if let Value::Err(e) = b {
        return Value::Err(*e);
    }
    match op {
        Cat => match (to_text(a), to_text(b)) {
            (Ok(x), Ok(y)) => Value::text(x + &y),
            (Err(e), _) | (_, Err(e)) => Value::Err(e),
        },
        Eq | Ne | Lt | Le | Gt | Ge => {
            let o = compare(a, b);
            Value::Bool(match op {
                Eq => o.is_eq(),
                Ne => o.is_ne(),
                Lt => o.is_lt(),
                Le => o.is_le(),
                Gt => o.is_gt(),
                _ => o.is_ge(),
            })
        }
        _ => {
            let (x, y) = match (to_num(a), to_num(b)) {
                (Ok(x), Ok(y)) => (x, y),
                (Err(e), _) | (_, Err(e)) => return Value::Err(e),
            };
            let r = match op {
                Add => x + y,
                Sub => x - y,
                Mul => x * y,
                Div => {
                    if y == 0.0 {
                        return Value::Err(ErrKind::Div0);
                    }
                    x / y
                }
                _ => {
                    if x == 0.0 && y == 0.0 {
                        return Value::Err(ErrKind::Num);
                    }
                    x.powf(y)
                }
            };
            // Sums like 0.1+0.2-0.3 leave dust; Excel snaps results this close to zero.
            let r = if matches!(op, Add | Sub) && r != 0.0 && r.abs() < (x.abs().max(y.abs())) * 1e-15 { 0.0 } else { r };
            if r.is_finite() { Value::Num(r) } else { Value::Err(ErrKind::Num) }
        }
    }
}

impl<'a> Ev<'a> {
    pub fn new(wb: &'a Workbook, dirty: HashSet<Key>, now: f64) -> Ev<'a> {
        Ev { wb, st: RefCell::new(State { dirty, ..Default::default() }), now }
    }

    pub fn sheet_index(&self, name: &Option<String>, site: Site) -> Result<usize, ErrKind> {
        match name {
            None => Ok(site.sheet),
            Some(n) => self.wb.sheets.iter().position(|s| s.name.eq_ignore_ascii_case(n)).ok_or(ErrKind::Ref),
        }
    }

    /// The value of a cell, calculating it first if it is waiting.
    pub fn cell(&self, sheet: usize, p: Pos) -> Value {
        let key = (sheet, p);
        {
            let st = self.st.borrow();
            if let Some(v) = st.done.get(&key) {
                return v.clone();
            }
            if !st.dirty.contains(&key) {
                return self.wb.sheets[sheet].value(p).clone();
            }
            if st.stack.contains(&key) {
                return Value::Err(ErrKind::Circ);
            }
        }
        self.st.borrow_mut().stack.insert(key);
        let v = match self.wb.sheets[sheet].formula(p) {
            Some(f) => match &f.ast {
                Some(e) => {
                    let site = Site { sheet, pos: p };
                    let r = self.eval(e, site);
                    match self.scalar(r, site) {
                        Value::Empty => Value::Num(0.0),
                        v => v,
                    }
                }
                None => Value::Err(ErrKind::Name),
            },
            None => self.wb.sheets[sheet].value(p).clone(),
        };
        let mut st = self.st.borrow_mut();
        st.stack.remove(&key);
        st.done.insert(key, v.clone());
        v
    }

    /// The cells that hold something in `r`, with their values.
    pub fn cells(&self, sheet: usize, r: Range) -> Vec<(Pos, Value)> {
        let dirty_any = !self.st.borrow().dirty.is_empty();
        self.wb.sheets[sheet].range(r).map(|(p, c)| (p, if dirty_any { self.cell(sheet, p) } else { c.value.clone() })).collect()
    }

    /// `r` clamped to the part of the sheet that has data.
    pub fn used(&self, sheet: usize, r: Range) -> Range {
        match self.wb.sheets[sheet].used() {
            Some(u) => Range::new(r.a, Pos::new(r.b.row.min(u.row.max(r.a.row)), r.b.col.min(u.col.max(r.a.col)))),
            None => Range::one(r.a),
        }
    }

    pub fn arr(&self, v: &Val) -> Arr {
        match v {
            Val::S(x) => Arr { rows: 1, cols: 1, d: vec![x.clone()] },
            Val::A(a) => a.clone(),
            Val::R(sh, r) => {
                let r = self.used(*sh, *r);
                let (rows, cols) = (r.rows() as usize, r.cols() as usize);
                let mut d = vec![Value::Empty; rows * cols];
                for (p, v) in self.cells(*sh, r) {
                    d[(p.row - r.a.row) as usize * cols + (p.col - r.a.col) as usize] = v;
                }
                Arr { rows, cols, d }
            }
        }
    }

    pub fn is_block(v: &Val) -> bool {
        match v {
            Val::S(_) => false,
            Val::R(_, r) => !r.is_one(),
            Val::A(a) => a.d.len() > 1,
        }
    }

    /// One value from anything: a reference reads its cell, a block gives its first cell (or, for
    /// a single row or column, the cell beside the formula).
    pub fn scalar(&self, v: Val, at: Site) -> Value {
        match v {
            Val::S(x) => x,
            Val::R(sh, r) => {
                if r.is_one() {
                    return self.cell(sh, r.a);
                }
                if sh == at.sheet {
                    if r.cols() == 1 && (r.a.row..=r.b.row).contains(&at.pos.row) {
                        return self.cell(sh, Pos::new(at.pos.row, r.a.col));
                    }
                    if r.rows() == 1 && (r.a.col..=r.b.col).contains(&at.pos.col) {
                        return self.cell(sh, Pos::new(r.a.row, at.pos.col));
                    }
                }
                self.cell(sh, r.a)
            }
            Val::A(a) => a.d.first().cloned().unwrap_or(Value::Empty),
        }
    }

    fn zip(&self, a: Val, b: Val, at: Site, f: &dyn Fn(&Value, &Value) -> Value) -> Val {
        if !Self::is_block(&a) && !Self::is_block(&b) {
            return Val::S(f(&self.scalar(a, at), &self.scalar(b, at)));
        }
        let (x, y) = (self.arr(&a), self.arr(&b));
        let dim = |p: usize, q: usize| if p == 1 { q } else if q == 1 { p } else { p.max(q) };
        let (rows, cols) = (dim(x.rows, y.rows), dim(x.cols, y.cols));
        let at_ = |m: &Arr, i: usize, j: usize| -> Value {
            let (i, j) = (if m.rows == 1 { 0 } else { i }, if m.cols == 1 { 0 } else { j });
            if i < m.rows && j < m.cols { m.get(i, j).clone() } else { Value::Err(ErrKind::Na) }
        };
        let mut d = Vec::with_capacity(rows * cols);
        for i in 0..rows {
            for j in 0..cols {
                d.push(f(&at_(&x, i, j), &at_(&y, i, j)));
            }
        }
        Val::A(Arr { rows, cols, d })
    }

    fn map(&self, a: Val, at: Site, f: &dyn Fn(&Value) -> Value) -> Val {
        if !Self::is_block(&a) {
            return Val::S(f(&self.scalar(a, at)));
        }
        let x = self.arr(&a);
        Val::A(Arr { rows: x.rows, cols: x.cols, d: x.d.iter().map(f).collect() })
    }

    pub fn eval(&self, e: &Expr, at: Site) -> Val {
        match e {
            Expr::Num(n) => Val::S(Value::Num(*n)),
            Expr::Str(s) => Val::S(Value::text(s.clone())),
            Expr::Bool(b) => Val::S(Value::Bool(*b)),
            Expr::Err(k) => err(*k),
            Expr::Ref(r) => match self.sheet_index(&r.sheet, at) {
                Ok(sh) => Val::R(sh, Range::one(r.pos)),
                Err(k) => err(k),
            },
            Expr::Range(r) => match self.sheet_index(&r.sheet, at) {
                Ok(sh) => Val::R(sh, Range::new(r.a, r.b)),
                Err(k) => err(k),
            },
            Expr::Name(n) => match self.wb.names.get(&n.to_uppercase()).and_then(|t| parse(t).ok()) {
                Some(e) => self.eval(&e, at),
                None => err(ErrKind::Name),
            },
            Expr::Un(op, x) => {
                let v = self.eval(x, at);
                if *op == '+' {
                    return v;
                }
                self.map(v, at, &|a| match to_num(a) {
                    Ok(n) => Value::Num(-n),
                    Err(k) => Value::Err(k),
                })
            }
            Expr::Pct(x) => {
                let v = self.eval(x, at);
                self.map(v, at, &|a| match to_num(a) {
                    Ok(n) => Value::Num(n / 100.0),
                    Err(k) => Value::Err(k),
                })
            }
            Expr::Bin(op, l, r) => {
                let (a, b) = (self.eval(l, at), self.eval(r, at));
                let op = *op;
                self.zip(a, b, at, &move |x, y| arith(op, x, y))
            }
            Expr::Array(rows) => {
                let mut d = vec![];
                for row in rows {
                    for x in row {
                        let v = self.eval(x, at);
                        d.push(self.scalar(v, at));
                    }
                }
                Val::A(Arr { rows: rows.len(), cols: rows.first().map_or(0, |r| r.len()), d })
            }
            Expr::Call(name, args) => super::functions::call(self, name, args, at),
        }
    }
}
