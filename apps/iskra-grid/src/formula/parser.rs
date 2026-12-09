//! Tokens to a syntax tree, with Excel's precedence: negation, %, ^, * /, + -, &, comparisons
//! (`-2^2` is 4; `2^3^2` is 64).

use super::lexer::{Tok, lex};
use crate::model::{ErrKind, MAX_COLS, MAX_ROWS, Pos, col_index};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Pow,
    Cat,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}

/// A cell reference, with the `$` flags.
#[derive(Clone, Debug, PartialEq)]
pub struct Ref {
    pub sheet: Option<String>,
    pub pos: Pos,
    pub abs_col: bool,
    pub abs_row: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RangeRef {
    pub sheet: Option<String>,
    pub a: Pos,
    pub b: Pos,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Expr {
    Num(f64),
    Str(String),
    Bool(bool),
    Err(ErrKind),
    Ref(Ref),
    Range(RangeRef),
    /// A defined name.
    Name(String),
    /// '-' or '+'.
    Un(char, Box<Expr>),
    Pct(Box<Expr>),
    Bin(BinOp, Box<Expr>, Box<Expr>),
    Call(String, Vec<Expr>),
    Array(Vec<Vec<Expr>>),
}

/// "A1", "$A$1" → position and flags.
pub fn cell_ref(w: &str) -> Option<(Pos, bool, bool)> {
    let b = w.as_bytes();
    let (abs_col, rest) = if b.first() == Some(&b'$') { (true, &w[1..]) } else { (false, w) };
    let split = rest.find(|c: char| c == '$' || c.is_ascii_digit())?;
    let (letters, rest) = rest.split_at(split);
    let (abs_row, digits) = if let Some(d) = rest.strip_prefix('$') { (true, d) } else { (false, rest) };
    if letters.is_empty() || digits.is_empty() || !digits.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let col = col_index(letters)?;
    let row: u32 = digits.parse().ok()?;
    (1..=MAX_ROWS).contains(&row).then_some((Pos::new(row - 1, col), abs_col, abs_row))
}

fn col_word(w: &str) -> Option<u32> {
    col_index(w.strip_prefix('$').unwrap_or(w))
}

struct P {
    t: Vec<Tok>,
    i: usize,
}

type R<T> = Result<T, String>;

impl P {
    fn peek(&self) -> Option<&Tok> {
        self.t.get(self.i)
    }
    fn next(&mut self) -> Option<Tok> {
        let t = self.t.get(self.i).cloned();
        self.i += 1;
        t
    }
    fn eat(&mut self, t: &Tok) -> bool {
        if self.peek() == Some(t) {
            self.i += 1;
            true
        } else {
            false
        }
    }

    fn cmp(&mut self) -> R<Expr> {
        let mut l = self.cat()?;
        loop {
            let op = match self.peek() {
                Some(Tok::Op("=")) => BinOp::Eq,
                Some(Tok::Op("<>")) => BinOp::Ne,
                Some(Tok::Op("<")) => BinOp::Lt,
                Some(Tok::Op("<=")) => BinOp::Le,
                Some(Tok::Op(">")) => BinOp::Gt,
                Some(Tok::Op(">=")) => BinOp::Ge,
                _ => return Ok(l),
            };
            self.i += 1;
            l = Expr::Bin(op, Box::new(l), Box::new(self.cat()?));
        }
    }
    fn cat(&mut self) -> R<Expr> {
        let mut l = self.add()?;
        while self.eat(&Tok::Op("&")) {
            l = Expr::Bin(BinOp::Cat, Box::new(l), Box::new(self.add()?));
        }
        Ok(l)
    }
    fn add(&mut self) -> R<Expr> {
        let mut l = self.mul()?;
        loop {
            let op = match self.peek() {
                Some(Tok::Op("+")) => BinOp::Add,
                Some(Tok::Op("-")) => BinOp::Sub,
                _ => return Ok(l),
            };
            self.i += 1;
            l = Expr::Bin(op, Box::new(l), Box::new(self.mul()?));
        }
    }
    fn mul(&mut self) -> R<Expr> {
        let mut l = self.pow()?;
        loop {
            let op = match self.peek() {
                Some(Tok::Op("*")) => BinOp::Mul,
                Some(Tok::Op("/")) => BinOp::Div,
                _ => return Ok(l),
            };
            self.i += 1;
            l = Expr::Bin(op, Box::new(l), Box::new(self.pow()?));
        }
    }
    fn pow(&mut self) -> R<Expr> {
        let mut l = self.unary()?;
        while self.eat(&Tok::Op("^")) {
            l = Expr::Bin(BinOp::Pow, Box::new(l), Box::new(self.unary()?));
        }
        Ok(l)
    }
    fn unary(&mut self) -> R<Expr> {
        match self.peek() {
            Some(Tok::Op("-")) => {
                self.i += 1;
                Ok(Expr::Un('-', Box::new(self.unary()?)))
            }
            Some(Tok::Op("+")) => {
                self.i += 1;
                Ok(Expr::Un('+', Box::new(self.unary()?)))
            }
            _ => self.percent(),
        }
    }
    fn percent(&mut self) -> R<Expr> {
        let mut e = self.primary()?;
        while self.eat(&Tok::Pct) {
            e = Expr::Pct(Box::new(e));
        }
        Ok(e)
    }

    fn args(&mut self) -> R<Vec<Expr>> {
        let mut v = vec![];
        if self.eat(&Tok::RParen) {
            return Ok(v);
        }
        loop {
            // An omitted argument (IF(A1,,2)) is an empty expression.
            if matches!(self.peek(), Some(Tok::Comma | Tok::Semi | Tok::RParen)) {
                v.push(Expr::Call("\u{0}OMITTED".into(), vec![]));
            } else {
                v.push(self.cmp()?);
            }
            match self.next() {
                Some(Tok::Comma | Tok::Semi) => {}
                Some(Tok::RParen) => return Ok(v),
                _ => return Err("expected , or )".into()),
            }
        }
    }

    /// The reference after an optional sheet prefix: A1, A1:B2, A:A, 1:3.
    fn reference(&mut self, sheet: Option<String>, first: Tok) -> R<Expr> {
        match first {
            Tok::Word(w) => {
                if let Some((p, ac, ar)) = cell_ref(&w) {
                    if self.peek() == Some(&Tok::Colon) {
                        if let Some(Tok::Word(w2)) = self.t.get(self.i + 1).cloned() {
                            if let Some((q, ..)) = cell_ref(&w2) {
                                self.i += 2;
                                return Ok(Expr::Range(RangeRef { sheet, a: p, b: q }));
                            }
                        }
                    }
                    return Ok(Expr::Ref(Ref { sheet, pos: p, abs_col: ac, abs_row: ar }));
                }
                // A:A
                if let (Some(c1), Some(Tok::Colon), Some(Tok::Word(w2))) = (col_word(&w), self.peek(), self.t.get(self.i + 1).cloned()) {
                    if let Some(c2) = col_word(&w2) {
                        self.i += 2;
                        return Ok(Expr::Range(RangeRef { sheet, a: Pos::new(0, c1.min(c2)), b: Pos::new(MAX_ROWS - 1, c1.max(c2)) }));
                    }
                }
                Err(format!("{w} is not a reference"))
            }
            Tok::Num(n) if n.fract() == 0.0 && n >= 1.0 && self.peek() == Some(&Tok::Colon) => {
                self.i += 1;
                match self.next() {
                    Some(Tok::Num(m)) if m.fract() == 0.0 && m >= 1.0 && m <= MAX_ROWS as f64 => {
                        let (a, b) = ((n as u32 - 1).min(m as u32 - 1), (n as u32 - 1).max(m as u32 - 1));
                        Ok(Expr::Range(RangeRef { sheet, a: Pos::new(a, 0), b: Pos::new(b, MAX_COLS - 1) }))
                    }
                    _ => Err("bad row range".into()),
                }
            }
            _ => Err("expected a reference".into()),
        }
    }

    fn primary(&mut self) -> R<Expr> {
        match self.next().ok_or("the formula ends too soon")? {
            Tok::Num(n) => {
                if n.fract() == 0.0 && n >= 1.0 && self.peek() == Some(&Tok::Colon) {
                    self.reference(None, Tok::Num(n))
                } else {
                    Ok(Expr::Num(n))
                }
            }
            Tok::Str(s) => Ok(Expr::Str(s)),
            Tok::Err(e) => Ok(Expr::Err(e)),
            Tok::LParen => {
                let e = self.cmp()?;
                if !self.eat(&Tok::RParen) {
                    return Err("missing )".into());
                }
                Ok(e)
            }
            Tok::LBrace => {
                let mut rows = vec![vec![]];
                loop {
                    let e = self.cmp()?;
                    rows.last_mut().unwrap().push(e);
                    match self.next() {
                        Some(Tok::Comma) => {}
                        Some(Tok::Semi) => rows.push(vec![]),
                        Some(Tok::RBrace) => return Ok(Expr::Array(rows)),
                        _ => return Err("bad array constant".into()),
                    }
                }
            }
            Tok::Quoted(name) => {
                if !self.eat(&Tok::Bang) {
                    return Err("a quoted name must be followed by !".into());
                }
                let first = self.next().ok_or("a reference must follow !")?;
                self.reference(Some(name), first)
            }
            Tok::Word(w) => {
                if self.peek() == Some(&Tok::LParen) {
                    self.i += 1;
                    let up = w.to_uppercase();
                    let name = up.strip_prefix("_XLFN.").or_else(|| up.strip_prefix("_XLWS.")).unwrap_or(&up).to_string();
                    return Ok(Expr::Call(name, self.args()?));
                }
                if self.peek() == Some(&Tok::Bang) {
                    self.i += 1;
                    let first = self.next().ok_or("a reference must follow !")?;
                    return self.reference(Some(w), first);
                }
                if w.eq_ignore_ascii_case("TRUE") {
                    return Ok(Expr::Bool(true));
                }
                if w.eq_ignore_ascii_case("FALSE") {
                    return Ok(Expr::Bool(false));
                }
                if cell_ref(&w).is_some() || (col_word(&w).is_some() && self.peek() == Some(&Tok::Colon)) {
                    return self.reference(None, Tok::Word(w));
                }
                Ok(Expr::Name(w))
            }
            t => Err(format!("unexpected {t:?}")),
        }
    }
}

pub fn parse(src: &str) -> Result<Expr, String> {
    let mut p = P { t: lex(src)?, i: 0 };
    let e = p.cmp()?;
    if p.i < p.t.len() {
        return Err(format!("unexpected {:?}", p.t[p.i]));
    }
    Ok(e)
}

/// Every cell range a formula reads, with the sheet it names (None: its own).
pub fn refs(e: &Expr, out: &mut Vec<(Option<String>, Pos, Pos)>) {
    match e {
        Expr::Ref(r) => out.push((r.sheet.clone(), r.pos, r.pos)),
        Expr::Range(r) => out.push((r.sheet.clone(), r.a, r.b)),
        Expr::Un(_, a) | Expr::Pct(a) => refs(a, out),
        Expr::Bin(_, a, b) => {
            refs(a, out);
            refs(b, out);
        }
        Expr::Call(_, v) => v.iter().for_each(|x| refs(x, out)),
        Expr::Array(rows) => rows.iter().flatten().for_each(|x| refs(x, out)),
        _ => {}
    }
}

/// Does the formula depend on the clock or on a reference built at run time?
pub fn volatile(e: &Expr) -> bool {
    match e {
        Expr::Call(n, v) => matches!(n.as_str(), "TODAY" | "NOW" | "OFFSET" | "INDIRECT" | "RAND" | "RANDBETWEEN") || v.iter().any(volatile),
        Expr::Un(_, a) | Expr::Pct(a) => volatile(a),
        Expr::Bin(_, a, b) => volatile(a) || volatile(b),
        Expr::Array(rows) => rows.iter().flatten().any(volatile),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use BinOp::*;

    fn n(x: f64) -> Box<Expr> {
        Box::new(Expr::Num(x))
    }

    #[test]
    fn precedence_is_excels() {
        // -2^2 is (-2)^2.
        assert_eq!(parse("-2^2").unwrap(), Expr::Bin(Pow, Box::new(Expr::Un('-', n(2.0))), n(2.0)));
        // 2^3^2 is left to right.
        assert_eq!(parse("2^3^2").unwrap(), Expr::Bin(Pow, Box::new(Expr::Bin(Pow, n(2.0), n(3.0))), n(2.0)));
        assert_eq!(parse("1+2*3").unwrap(), Expr::Bin(Add, n(1.0), Box::new(Expr::Bin(Mul, n(2.0), n(3.0)))));
        assert_eq!(parse("1&2+3").unwrap(), Expr::Bin(Cat, n(1.0), Box::new(Expr::Bin(Add, n(2.0), n(3.0)))));
        assert_eq!(parse("1+2=3").unwrap(), Expr::Bin(Eq, Box::new(Expr::Bin(Add, n(1.0), n(2.0))), n(3.0)));
        assert_eq!(parse("50%*2").unwrap(), Expr::Bin(Mul, Box::new(Expr::Pct(n(50.0))), n(2.0)));
        assert_eq!(parse("2^-1").unwrap(), Expr::Bin(Pow, n(2.0), Box::new(Expr::Un('-', n(1.0)))));
    }

    #[test]
    fn references_ranges_and_sheets() {
        assert_eq!(parse("$B$7").unwrap(), Expr::Ref(Ref { sheet: None, pos: Pos::new(6, 1), abs_col: true, abs_row: true }));
        assert_eq!(parse("A1:B2").unwrap(), Expr::Range(RangeRef { sheet: None, a: Pos::new(0, 0), b: Pos::new(1, 1) }));
        assert_eq!(parse("Sheet2!C3").unwrap(), Expr::Ref(Ref { sheet: Some("Sheet2".into()), pos: Pos::new(2, 2), abs_col: false, abs_row: false }));
        assert_eq!(parse("'My Data'!A1:A3").unwrap(), Expr::Range(RangeRef { sheet: Some("My Data".into()), a: Pos::new(0, 0), b: Pos::new(2, 0) }));
        assert_eq!(parse("B:C").unwrap(), Expr::Range(RangeRef { sheet: None, a: Pos::new(0, 1), b: Pos::new(MAX_ROWS - 1, 2) }));
        assert_eq!(parse("2:3").unwrap(), Expr::Range(RangeRef { sheet: None, a: Pos::new(1, 0), b: Pos::new(2, MAX_COLS - 1) }));
        assert_eq!(parse("rate").unwrap(), Expr::Name("rate".into()));
        assert_eq!(parse("TRUE").unwrap(), Expr::Bool(true));
        assert_eq!(parse("#REF!").unwrap(), Expr::Err(ErrKind::Ref));
    }

    #[test]
    fn calls_and_arrays() {
        assert_eq!(parse("SUM(A1:A3, 2)").unwrap(), Expr::Call("SUM".into(), vec![Expr::Range(RangeRef { sheet: None, a: Pos::new(0, 0), b: Pos::new(2, 0) }), Expr::Num(2.0)]));
        assert_eq!(parse("_xlfn.IFS(1,2)").unwrap(), Expr::Call("IFS".into(), vec![Expr::Num(1.0), Expr::Num(2.0)]));
        assert_eq!(parse("PI()").unwrap(), Expr::Call("PI".into(), vec![]));
        assert_eq!(parse("LOG10(100)").unwrap(), Expr::Call("LOG10".into(), vec![Expr::Num(100.0)]));
        assert_eq!(parse("{1,2;3,4}").unwrap(), Expr::Array(vec![vec![Expr::Num(1.0), Expr::Num(2.0)], vec![Expr::Num(3.0), Expr::Num(4.0)]]));
        assert!(matches!(parse("IF(A1,,2)").unwrap(), Expr::Call(_, a) if a.len() == 3));
        assert!(parse("1+").is_err());
        assert!(parse("SUM(1").is_err());
        assert!(parse("1 2").is_err());
    }

    #[test]
    fn references_are_collected_and_volatility_found() {
        let e = parse("SUM(A1:B2)+Sheet2!C3+TODAY()").unwrap();
        let mut r = vec![];
        refs(&e, &mut r);
        assert_eq!(r.len(), 2);
        assert!(volatile(&e) && !volatile(&parse("A1+1").unwrap()));
    }
}
