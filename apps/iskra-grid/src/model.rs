//! The workbook: sheets of sparse cells, interned styles, column widths and row heights, merges,
//! and the invertible operations behind undo and redo. No UI in here.
//!
//! Cells live in one `BTreeMap` keyed by (row, column) packed in a u64: sorted by row, then
//! column, with no `Vec` per row, so an empty row costs nothing and a row is a key range.

use crate::layout::Axis;
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

pub const MAX_ROWS: u32 = 1_048_576;
pub const MAX_COLS: u32 = 16_384;
pub const COL_W: f64 = 80.0;
pub const ROW_H: f64 = 26.0;

/// A cell address, 0-based: A1 is (0, 0). Orders by row, then column, like the store.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug, Default)]
pub struct Pos {
    pub row: u32,
    pub col: u32,
}

impl Pos {
    pub const fn new(row: u32, col: u32) -> Pos {
        Pos { row, col }
    }
    pub const fn key(self) -> u64 {
        (self.row as u64) << 14 | self.col as u64
    }
    const fn from_key(k: u64) -> Pos {
        Pos { row: (k >> 14) as u32, col: (k & 0x3FFF) as u32 }
    }
    /// "A1", "XFD1048576".
    pub fn a1(self) -> String {
        format!("{}{}", col_name(self.col), self.row + 1)
    }
    /// Parses "A1" or "$B$7" (a reference without a sheet).
    pub fn parse(s: &str) -> Option<Pos> {
        let s = s.trim().replace('$', "");
        let split = s.find(|c: char| c.is_ascii_digit())?;
        let (c, r) = s.split_at(split);
        let col = col_index(c)?;
        let row: u32 = r.parse().ok()?;
        (row >= 1 && row <= MAX_ROWS).then(|| Pos::new(row - 1, col))
    }
}

/// 0 → "A", 25 → "Z", 26 → "AA".
pub fn col_name(mut c: u32) -> String {
    let mut s = Vec::new();
    loop {
        s.push(b'A' + (c % 26) as u8);
        if c < 26 {
            break;
        }
        c = c / 26 - 1;
    }
    s.reverse();
    String::from_utf8(s).unwrap()
}

/// "A" → 0, "AA" → 26; None past XFD or on a non-letter.
pub fn col_index(s: &str) -> Option<u32> {
    if s.is_empty() || s.len() > 3 || !s.bytes().all(|b| b.is_ascii_alphabetic()) {
        return None;
    }
    let n = s.bytes().fold(0u32, |n, b| n * 26 + (b.to_ascii_uppercase() - b'A') as u32 + 1) - 1;
    (n < MAX_COLS).then_some(n)
}

/// A block of cells; `a` is the top left, `b` the bottom right (both inclusive).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Range {
    pub a: Pos,
    pub b: Pos,
}

impl Range {
    pub fn new(p: Pos, q: Pos) -> Range {
        Range { a: Pos::new(p.row.min(q.row), p.col.min(q.col)), b: Pos::new(p.row.max(q.row), p.col.max(q.col)) }
    }
    pub fn one(p: Pos) -> Range {
        Range { a: p, b: p }
    }
    pub fn contains(&self, p: Pos) -> bool {
        (self.a.row..=self.b.row).contains(&p.row) && (self.a.col..=self.b.col).contains(&p.col)
    }
    pub fn rows(&self) -> u32 {
        self.b.row - self.a.row + 1
    }
    pub fn cols(&self) -> u32 {
        self.b.col - self.a.col + 1
    }
    pub fn is_one(&self) -> bool {
        self.a == self.b
    }
    pub fn whole_cols(&self) -> bool {
        self.a.row == 0 && self.b.row == MAX_ROWS - 1
    }
    pub fn whole_rows(&self) -> bool {
        self.a.col == 0 && self.b.col == MAX_COLS - 1
    }
    /// "A1:C3", or "A1" for one cell.
    pub fn a1(&self) -> String {
        if self.is_one() { self.a.a1() } else { format!("{}:{}", self.a.a1(), self.b.a1()) }
    }
    /// "A1", "A1:C3", "B:B" and "2:5" are understood.
    pub fn parse(s: &str) -> Option<Range> {
        let s = s.trim();
        let Some((x, y)) = s.split_once(':') else { return Pos::parse(s).map(Range::one) };
        if let (Some(p), Some(q)) = (Pos::parse(x), Pos::parse(y)) {
            return Some(Range::new(p, q));
        }
        let (cx, cy) = (col_index(&x.replace('$', "")), col_index(&y.replace('$', "")));
        if let (Some(cx), Some(cy)) = (cx, cy) {
            return Some(Range::new(Pos::new(0, cx), Pos::new(MAX_ROWS - 1, cy)));
        }
        let (rx, ry) = (x.replace('$', "").parse::<u32>().ok()?, y.replace('$', "").parse::<u32>().ok()?);
        (rx >= 1 && ry >= 1 && rx <= MAX_ROWS && ry <= MAX_ROWS).then(|| Range::new(Pos::new(rx - 1, 0), Pos::new(ry - 1, MAX_COLS - 1)))
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ErrKind {
    Div0,
    Na,
    Ref,
    Value,
    Name,
    Num,
    Null,
    Circ,
}

impl ErrKind {
    pub fn as_str(self) -> &'static str {
        match self {
            ErrKind::Div0 => "#DIV/0!",
            ErrKind::Na => "#N/A",
            ErrKind::Ref => "#REF!",
            ErrKind::Value => "#VALUE!",
            ErrKind::Name => "#NAME?",
            ErrKind::Num => "#NUM!",
            ErrKind::Null => "#NULL!",
            ErrKind::Circ => "#CIRC!",
        }
    }
    pub fn parse(s: &str) -> Option<ErrKind> {
        [ErrKind::Div0, ErrKind::Na, ErrKind::Ref, ErrKind::Value, ErrKind::Name, ErrKind::Num, ErrKind::Null, ErrKind::Circ].into_iter().find(|e| e.as_str().eq_ignore_ascii_case(s))
    }
}

/// What a cell holds (or, for a formula cell, its last result). 16 bytes: text is a thin Arc.
#[derive(Clone, PartialEq, Debug, Default)]
pub enum Value {
    #[default]
    Empty,
    Num(f64),
    Text(Arc<String>),
    Bool(bool),
    Err(ErrKind),
}

impl Value {
    pub fn text(s: impl Into<String>) -> Value {
        Value::Text(Arc::new(s.into()))
    }
    pub fn is_empty(&self) -> bool {
        matches!(self, Value::Empty)
    }
}

pub static EMPTY: Value = Value::Empty;

/// A cell: its value and the id of its style in the workbook's style table (0 = default).
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Cell {
    pub value: Value,
    pub style: u32,
}

/// A formula cell's formula: its source without the leading "=", and the parsed tree (None if
/// it does not parse: the cell then shows #NAME?).
#[derive(Clone, PartialEq, Debug)]
pub struct Formula {
    pub src: String,
    pub ast: Option<crate::formula::Expr>,
}

impl Formula {
    pub fn new(src: String) -> Formula {
        let ast = crate::formula::parse(&src).ok();
        Formula { src, ast }
    }
}

/// One cell with its formula: what an edit changes and undo puts back.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Snap {
    pub cell: Option<Cell>,
    pub formula: Option<Arc<Formula>>,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub enum HAlign {
    #[default]
    General,
    Left,
    Center,
    Right,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub struct Border {
    /// 0 none, 1 thin, 2 medium, 3 thick, 4 dashed, 5 dotted, 6 double.
    pub style: u8,
    pub color: u32,
}

/// A cell format. Interned: equal styles share an id.
#[derive(Clone, PartialEq, Eq, Hash, Debug, Default)]
pub struct Style {
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    pub color: Option<u32>,
    pub fill: Option<u32>,
    pub halign: HAlign,
    pub wrap: bool,
    /// An Excel number format code; empty is General.
    pub numfmt: Arc<str>,
    pub font: Option<Arc<str>>,
    /// Tenths of a point; 0 is the default size.
    pub size: u16,
    /// Left, top, right, bottom.
    pub borders: [Border; 4],
    /// The `cellXfs` entry of the file this style was read from. A save points back at it while
    /// the style is unchanged, so what Grid does not model (theme colours, protection, ...)
    /// stays; a changed style gets a new entry.
    pub xf: Option<u32>,
}

#[derive(Clone, Debug)]
pub struct StyleTable {
    list: Vec<Style>,
    ids: HashMap<Style, u32>,
}

impl Default for StyleTable {
    fn default() -> Self {
        let d = Style::default();
        StyleTable { ids: HashMap::from([(d.clone(), 0)]), list: vec![d] }
    }
}

impl StyleTable {
    pub fn get(&self, id: u32) -> &Style {
        self.list.get(id as usize).unwrap_or(&self.list[0])
    }
    pub fn intern(&mut self, s: Style) -> u32 {
        if let Some(&i) = self.ids.get(&s) {
            return i;
        }
        let i = self.list.len() as u32;
        self.ids.insert(s.clone(), i);
        self.list.push(s);
        i
    }
    pub fn len(&self) -> usize {
        self.list.len()
    }
}

#[derive(Clone, Debug)]
pub struct Sheet {
    pub name: String,
    cells: BTreeMap<u64, Cell>,
    formulas: BTreeMap<u64, Arc<Formula>>,
    pub cols: Axis,
    pub rows: Axis,
    pub merges: Vec<Range>,
    /// Frozen rows and columns (T5.6).
    pub freeze: (u32, u32),
    /// The AutoFilter (T5.6).
    pub filter: Option<crate::data::AutoFilter>,
    /// Conditional formatting (T5.7).
    pub cf: Vec<crate::cf::Block>,
    /// Charts drawn over the cells (T5.8).
    pub charts: Vec<crate::chart::Chart>,
    /// Page setup for printing and PDF export (T5.9).
    pub page: crate::print::PageSetup,
    pub cf_cache: crate::cf::Cache,
    /// The right-most column ever filled: an upper bound, never lowered.
    max_col: u32,
}

impl Sheet {
    pub fn new(name: impl Into<String>) -> Sheet {
        Sheet { name: name.into(), cells: BTreeMap::new(), formulas: BTreeMap::new(), cols: Axis::new(COL_W, MAX_COLS), rows: Axis::new(ROW_H, MAX_ROWS), merges: vec![], freeze: (0, 0), filter: None, cf: vec![], cf_cache: Default::default(), charts: vec![], page: Default::default(), max_col: 0 }
    }

    pub fn get(&self, p: Pos) -> Option<&Cell> {
        self.cells.get(&p.key())
    }
    pub fn value(&self, p: Pos) -> &Value {
        self.get(p).map_or(&EMPTY, |c| &c.value)
    }
    pub fn formula(&self, p: Pos) -> Option<&Arc<Formula>> {
        self.formulas.get(&p.key())
    }
    pub fn len(&self) -> usize {
        self.cells.len()
    }

    /// Where the formulas are.
    pub fn formula_cells(&self) -> impl Iterator<Item = Pos> + '_ {
        self.formulas.keys().map(|k| Pos::from_key(*k))
    }

    /// Stores a formula's result in its cell.
    pub fn set_cached(&mut self, p: Pos, v: Value) {
        if let Some(c) = self.cells.get_mut(&p.key()) {
            c.value = v;
            if !self.cf.is_empty() {
                self.cf_cache.clear();
            }
        }
    }

    pub fn snap(&self, p: Pos) -> Snap {
        Snap { cell: self.get(p).cloned(), formula: self.formula(p).cloned() }
    }

    /// Puts a snapshot at `p` (an empty one removes the cell).
    pub fn restore(&mut self, p: Pos, s: &Snap) {
        let k = p.key();
        self.cf_cache.clear();
        match &s.cell {
            Some(c) => {
                self.cells.insert(k, c.clone());
                self.max_col = self.max_col.max(p.col);
            }
            None => {
                self.cells.remove(&k);
            }
        }
        match &s.formula {
            Some(f) => {
                self.formulas.insert(k, f.clone());
            }
            None => {
                self.formulas.remove(&k);
            }
        }
    }

    /// Loads cells fast. Anything in row-major order is appended at the right edge of the tree.
    pub fn load(&mut self, cells: impl IntoIterator<Item = (Pos, Cell)>) {
        self.cf_cache.clear();
        let mut max_col = self.max_col;
        let it = cells.into_iter().map(|(p, c)| {
            max_col = max_col.max(p.col);
            (p.key(), c)
        });
        if self.cells.is_empty() {
            // BTreeMap::from_iter sorts (cheap when already sorted) and builds the tree in bulk.
            self.cells = it.collect();
        } else {
            for (k, c) in it {
                self.cells.insert(k, c);
            }
        }
        self.max_col = max_col;
    }
    pub fn load_formula(&mut self, p: Pos, f: Formula) {
        self.formulas.insert(p.key(), Arc::new(f));
    }

    /// The last row holding a cell, and the last column that ever did (bottom right of the used
    /// area), or None for an empty sheet.
    pub fn used(&self) -> Option<Pos> {
        self.cells.last_key_value().map(|(k, _)| Pos::new(Pos::from_key(*k).row, self.max_col))
    }

    /// The cells of rows `r0..=r1`, columns `c0..=c1`, in order.
    pub fn range(&self, r: Range) -> impl Iterator<Item = (Pos, &Cell)> {
        let (lo, hi) = (r.a.key(), Pos::new(r.b.row, MAX_COLS - 1).key());
        self.cells.range(lo..=hi).map(|(k, c)| (Pos::from_key(*k), c)).filter(move |(p, _)| p.col >= r.a.col && p.col <= r.b.col)
    }

    /// Every cell (row, column order).
    pub fn iter(&self) -> impl Iterator<Item = (Pos, &Cell)> {
        self.cells.iter().map(|(k, c)| (Pos::from_key(*k), c))
    }

    /// The merge that contains `p`, if any.
    pub fn merge_at(&self, p: Pos) -> Option<Range> {
        self.merges.iter().find(|m| m.contains(p)).copied()
    }
}

/// An invertible change. Every edit is a group of these, applied and undone together.
#[derive(Clone, Debug)]
pub enum Op {
    /// (where, before, after).
    Cells { sheet: usize, changes: Vec<(Pos, Snap, Snap)> },
    /// A column width or row height (None: the default).
    Size { sheet: usize, col: bool, index: u32, before: Option<f64>, after: Option<f64> },
    /// Adds the sheet at `at`; undone by removing it.
    AddSheet { at: usize, sheet: Box<Sheet> },
    RemoveSheet { at: usize, sheet: Box<Sheet> },
    Rename { sheet: usize, before: String, after: String },
}

#[derive(Clone, Debug, Default)]
pub struct Workbook {
    pub sheets: Vec<Sheet>,
    pub styles: StyleTable,
    /// Defined names (UPPERCASE) → the reference they stand for, e.g. "Sheet1!$A$1:$A$5".
    pub names: HashMap<String, String>,
    /// The dependency graph of the formulas.
    pub calc: crate::formula::graph::Calc,
    /// A fixed clock for TODAY and NOW (tests); None is the system clock.
    pub now: Option<f64>,
    /// The package the workbook was read from, kept to carry what Grid does not model (charts, validation,
    /// print setup) through a save.
    pub carrier: Option<crate::io::xlsx::Carrier>,
}

impl Workbook {
    pub fn new() -> Workbook {
        Workbook { sheets: vec![Sheet::new("Sheet1")], ..Default::default() }
    }

    /// Applies `op` forwards, or backwards (undo). Returns the positions it touched.
    pub fn apply(&mut self, op: &Op, forward: bool) -> Vec<(usize, Pos)> {
        match op {
            Op::Cells { sheet, changes } => {
                let s = &mut self.sheets[*sheet];
                for (p, before, after) in changes {
                    s.restore(*p, if forward { after } else { before });
                }
                let touched: Vec<(usize, Pos)> = changes.iter().map(|(p, ..)| (*sheet, *p)).collect();
                self.recalc(&touched);
                touched
            }
            Op::Size { sheet, col, index, before, after } => {
                let s = &mut self.sheets[*sheet];
                let to = if forward { *after } else { *before };
                if *col { s.cols.set(*index, to) } else { s.rows.set(*index, to) }
                vec![]
            }
            Op::AddSheet { at, sheet } | Op::RemoveSheet { at, sheet } => {
                let add = matches!(op, Op::AddSheet { .. }) == forward;
                let at_end = *at >= self.sheets.len();
                if add {
                    self.sheets.insert(*at, (**sheet).clone());
                } else {
                    self.sheets.remove(*at);
                }
                if !(add && at_end) {
                    // Sheet numbers moved: formulas that name a sheet may point elsewhere.
                    self.recalc_all();
                }
                vec![]
            }
            Op::Rename { sheet, before, after } => {
                self.sheets[*sheet].name = if forward { after.clone() } else { before.clone() };
                self.recalc_all();
                vec![]
            }
        }
    }
}

/// What the user typed into a cell.
#[derive(Clone, PartialEq, Debug)]
pub enum Input {
    Empty,
    /// A value and, when typing implies one (12%), a number format.
    Value(Value, Option<&'static str>),
    /// A formula, without the "=".
    Formula(String),
}

/// Reads what was typed: `=…` is a formula, then numbers (the locale's decimal comma too),
/// percentages, TRUE/FALSE, errors, and text.
pub fn parse_input(s: &str, decimal: char) -> Input {
    let t = s.trim();
    if t.is_empty() {
        return Input::Empty;
    }
    if let Some(f) = t.strip_prefix('=') {
        return if f.trim().is_empty() { Input::Value(Value::text(s), None) } else { Input::Formula(f.to_string()) };
    }
    if t.eq_ignore_ascii_case("true") || t.eq_ignore_ascii_case("false") {
        return Input::Value(Value::Bool(t.eq_ignore_ascii_case("true")), None);
    }
    if t.starts_with('#') {
        if let Some(e) = ErrKind::parse(t) {
            return Input::Value(Value::Err(e), None);
        }
    }
    let num = |x: &str| -> Option<f64> {
        let x = x.trim().replace(['\u{a0}', ' '], "");
        let x = if decimal == ',' && !x.contains('.') { x.replace(',', ".") } else { x };
        let ok = x.chars().all(|c| c.is_ascii_digit() || matches!(c, '.' | '-' | '+' | 'e' | 'E')) && x.chars().any(|c| c.is_ascii_digit());
        ok.then(|| x.parse::<f64>().ok()).flatten().filter(|v| v.is_finite())
    };
    if let Some(p) = t.strip_suffix('%').and_then(num) {
        return Input::Value(Value::Num(p / 100.0), Some("0%"));
    }
    match num(t) {
        Some(n) => Input::Value(Value::Num(n), None),
        None => Input::Value(Value::text(s), None),
    }
}

/// The workbook with its undo history.
#[derive(Default)]
pub struct Doc {
    pub wb: Workbook,
    undo: Vec<Vec<Op>>,
    redo: Vec<Vec<Op>>,
    /// Edits since the last save.
    pub dirty: bool,
}

impl Doc {
    pub fn new() -> Doc {
        Doc { wb: Workbook::new(), ..Default::default() }
    }

    /// Applies a group of ops as one undo step. Returns what they touched.
    pub fn exec(&mut self, ops: Vec<Op>) -> Vec<(usize, Pos)> {
        let mut touched = vec![];
        for op in &ops {
            touched.extend(self.wb.apply(op, true));
        }
        if !ops.is_empty() {
            crate::chart::refresh_all(&mut self.wb);
            self.undo.push(ops);
            self.redo.clear();
            self.dirty = true;
        }
        touched
    }

    pub fn undo(&mut self) -> Option<Vec<(usize, Pos)>> {
        let g = self.undo.pop()?;
        let touched = g.iter().rev().flat_map(|op| self.wb.apply(op, false)).collect();
        crate::chart::refresh_all(&mut self.wb);
        self.redo.push(g);
        self.dirty = true;
        Some(touched)
    }

    pub fn redo(&mut self) -> Option<Vec<(usize, Pos)>> {
        let g = self.redo.pop()?;
        let touched = g.iter().flat_map(|op| self.wb.apply(op, true)).collect();
        crate::chart::refresh_all(&mut self.wb);
        self.undo.push(g);
        self.dirty = true;
        Some(touched)
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// The op that puts `input` in the cell, keeping its style (None if nothing changes).
    pub fn set_input(&mut self, sheet: usize, p: Pos, input: Input) -> Option<Op> {
        let before = self.wb.sheets[sheet].snap(p);
        let mut style = before.cell.as_ref().map_or(0, |c| c.style);
        let mut after = Snap::default();
        match input {
            Input::Empty => {}
            Input::Value(v, fmt) => {
                if let Some(f) = fmt {
                    let mut st = self.wb.styles.get(style).clone();
                    if st.numfmt.is_empty() {
                        st.numfmt = f.into();
                        style = self.wb.styles.intern(st);
                    }
                }
                after.cell = Some(Cell { value: v, style });
            }
            Input::Formula(src) => {
                after.cell = Some(Cell { value: Value::Empty, style });
                after.formula = Some(Arc::new(Formula::new(src)));
            }
        }
        // A styled cell stays when its content is cleared; an unstyled empty one does not exist.
        if after.cell.is_none() && style != 0 {
            after.cell = Some(Cell { value: Value::Empty, style });
        }
        (before != after).then(|| Op::Cells { sheet, changes: vec![(p, before, after)] })
    }

    /// The op that gives every cell of `r` the style `f` makes from its current one.
    pub fn restyle(&mut self, sheet: usize, r: Range, f: impl Fn(&mut Style)) -> Option<Op> {
        // Only existing cells and a bounded block are visited: a whole column is not 1M cells.
        let mut changes = vec![];
        let s = &self.wb.sheets[sheet];
        let targets: Vec<Pos> = if (r.rows() as u64) * (r.cols() as u64) <= 100_000 {
            (r.a.row..=r.b.row).flat_map(|row| (r.a.col..=r.b.col).map(move |col| Pos::new(row, col))).collect()
        } else {
            s.range(r).map(|(p, _)| p).collect()
        };
        for p in targets {
            let before = self.wb.sheets[sheet].snap(p);
            let mut st = self.wb.styles.get(before.cell.as_ref().map_or(0, |c| c.style)).clone();
            f(&mut st);
            let id = self.wb.styles.intern(st);
            let mut after = before.clone();
            match &mut after.cell {
                Some(c) => c.style = id,
                None if id != 0 => after.cell = Some(Cell { value: Value::Empty, style: id }),
                None => {}
            }
            if before != after {
                changes.push((p, before, after));
            }
        }
        (!changes.is_empty()).then_some(Op::Cells { sheet, changes })
    }

    /// The op that empties every cell of `r` (styles stay).
    pub fn clear(&self, sheet: usize, r: Range) -> Option<Op> {
        let s = &self.wb.sheets[sheet];
        let mut changes = vec![];
        for (p, c) in s.range(r) {
            let before = s.snap(p);
            let after = if c.style == 0 { Snap::default() } else { Snap { cell: Some(Cell { value: Value::Empty, style: c.style }), formula: None } };
            if before != after {
                changes.push((p, before, after));
            }
        }
        (!changes.is_empty()).then_some(Op::Cells { sheet, changes })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 1,000,000 rows of 10 numbers: the size the sparse store is held to.
    const BENCH_ROWS: u32 = 1_000_000;
    const BENCH_COLS: u32 = 10;

    #[test]
    fn a1_names_round_trip() {
        assert_eq!(col_name(0), "A");
        assert_eq!(col_name(25), "Z");
        assert_eq!(col_name(26), "AA");
        assert_eq!(col_name(16_383), "XFD");
        assert_eq!(col_index("XFD"), Some(16_383));
        assert_eq!(col_index("XFE"), None);
        assert_eq!(Pos::parse("$B$7"), Some(Pos::new(6, 1)));
        assert_eq!(Pos::new(999_999, 27).a1(), "AB1000000");
        assert_eq!(Range::parse("b2:a1").map(|r| r.a1()), Some("A1:B2".into()));
        assert_eq!(Range::parse("B:C").map(|r| (r.a, r.b.col)), Some((Pos::new(0, 1), 2)));
        assert_eq!(Range::parse("2:3").map(|r| (r.a.row, r.b.row)), Some((1, 2)));
        assert_eq!(Pos::parse("A0"), None);
    }

    #[test]
    fn typing_is_parsed_like_a_spreadsheet() {
        assert_eq!(parse_input("12,5", ','), Input::Value(Value::Num(12.5), None));
        assert_eq!(parse_input("12.5", ','), Input::Value(Value::Num(12.5), None));
        assert_eq!(parse_input("12,5", '.'), Input::Value(Value::text("12,5"), None));
        assert_eq!(parse_input("1 000", '.'), Input::Value(Value::Num(1000.0), None));
        assert_eq!(parse_input("5%", '.'), Input::Value(Value::Num(0.05), Some("0%")));
        assert_eq!(parse_input("true", '.'), Input::Value(Value::Bool(true), None));
        assert_eq!(parse_input("#N/A", '.'), Input::Value(Value::Err(ErrKind::Na), None));
        assert_eq!(parse_input("=SUM(A1:A3)", '.'), Input::Formula("SUM(A1:A3)".into()));
        assert_eq!(parse_input("hello", '.'), Input::Value(Value::text("hello"), None));
        assert_eq!(parse_input("   ", '.'), Input::Empty);
        assert_eq!(parse_input("-", '.'), Input::Value(Value::text("-"), None));
    }

    #[test]
    fn edits_undo_and_redo() {
        let mut d = Doc::new();
        let a1 = Pos::new(0, 0);
        let op = d.set_input(0, a1, parse_input("7", '.')).unwrap();
        d.exec(vec![op]);
        assert_eq!(d.wb.sheets[0].value(a1), &Value::Num(7.0));
        assert!(d.set_input(0, a1, parse_input("7", '.')).is_none(), "no change, no step");
        let op = d.set_input(0, a1, parse_input("=A2*2", '.')).unwrap();
        d.exec(vec![op]);
        assert!(d.wb.sheets[0].formula(a1).is_some());
        d.undo();
        assert_eq!(d.wb.sheets[0].value(a1), &Value::Num(7.0));
        assert!(d.wb.sheets[0].formula(a1).is_none());
        d.undo();
        assert!(d.wb.sheets[0].get(a1).is_none());
        assert!(!d.can_undo());
        d.redo();
        d.redo();
        assert!(d.wb.sheets[0].formula(a1).is_some());
        // A new edit drops the redo history.
        d.undo();
        let op = d.set_input(0, a1, Input::Empty).unwrap();
        d.exec(vec![op]);
        assert!(!d.can_redo());
    }

    #[test]
    fn styles_are_interned_and_survive_clearing() {
        let mut d = Doc::new();
        let r = Range::new(Pos::new(0, 0), Pos::new(1, 1));
        let op = d.restyle(0, r, |s| s.bold = true).unwrap();
        d.exec(vec![op]);
        let ids: std::collections::HashSet<u32> = (0..2).flat_map(|r| (0..2).map(move |c| Pos::new(r, c))).map(|p| d.wb.sheets[0].get(p).unwrap().style).collect();
        assert_eq!(ids.len(), 1, "one bold style, shared");
        assert_eq!(d.wb.styles.len(), 2);
        let op = d.set_input(0, Pos::new(0, 0), parse_input("x", '.')).unwrap();
        d.exec(vec![op]);
        let op = d.clear(0, r).unwrap();
        d.exec(vec![op]);
        let c = d.wb.sheets[0].get(Pos::new(0, 0)).unwrap();
        assert!(c.value.is_empty() && d.wb.styles.get(c.style).bold);
    }

    #[test]
    fn sheets_and_sizes_undo() {
        let mut d = Doc::new();
        d.exec(vec![Op::AddSheet { at: 1, sheet: Box::new(Sheet::new("Two")) }, Op::Rename { sheet: 0, before: "Sheet1".into(), after: "Budget".into() }]);
        assert_eq!((d.wb.sheets.len(), d.wb.sheets[0].name.as_str()), (2, "Budget"));
        d.exec(vec![Op::Size { sheet: 1, col: true, index: 2, before: None, after: Some(150.0) }]);
        assert_eq!(d.wb.sheets[1].cols.pos(3), 2.0 * COL_W + 150.0);
        d.undo();
        assert_eq!(d.wb.sheets[1].cols.pos(3), 3.0 * COL_W);
        d.undo();
        assert_eq!((d.wb.sheets.len(), d.wb.sheets[0].name.as_str()), (1, "Sheet1"));
    }

    #[test]
    fn range_queries_see_only_their_block() {
        let mut s = Sheet::new("t");
        s.load((0..5).flat_map(|r| (0..5).map(move |c| (Pos::new(r, c), Cell { value: Value::Num((r * 10 + c) as f64), style: 0 }))));
        let got: Vec<f64> = s.range(Range::new(Pos::new(1, 1), Pos::new(2, 2))).map(|(_, c)| if let Value::Num(n) = c.value { n } else { -1.0 }).collect();
        assert_eq!(got, vec![11.0, 12.0, 21.0, 22.0]);
        assert_eq!(s.used(), Some(Pos::new(4, 4)));
    }

    /// T5.2 acceptance: a million rows of ten numbers load in under a second (release build).
    #[test]
    fn a_million_rows_load_in_under_a_second() {
        let mut s = Sheet::new("big");
        let t = std::time::Instant::now();
        s.load((0..BENCH_ROWS).flat_map(|r| (0..BENCH_COLS).map(move |c| (Pos::new(r, c), Cell { value: Value::Num(r as f64 * 0.5 + c as f64), style: 0 }))));
        let took = t.elapsed();
        eprintln!("loaded {} cells in {took:?}", s.len());
        assert_eq!(s.len(), (BENCH_ROWS * BENCH_COLS) as usize);
        assert_eq!(s.value(Pos::new(999_999, 9)), &Value::Num(999_999.0 * 0.5 + 9.0));
        assert_eq!(s.used(), Some(Pos::new(BENCH_ROWS - 1, BENCH_COLS - 1)));
        if !cfg!(debug_assertions) {
            assert!(took.as_secs_f64() < 1.0, "took {took:?}");
        }
    }
}
