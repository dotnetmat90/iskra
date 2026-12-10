//! Sorting a range and filtering rows (the AutoFilter).

use crate::format::{Locale, display};
use crate::io::xlsx::shift_formula;
use crate::model::{Doc, Formula, Op, Pos, Range, Snap, Value, Workbook};
use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SortKey {
    /// A column of the sheet.
    pub col: u32,
    pub asc: bool,
}

/// Excel's order: numbers, then text (case-insensitive), then logical values, then errors.
/// Empty cells always come last, whichever way the sort goes.
fn rank(v: &Value) -> u8 {
    match v {
        Value::Num(_) => 0,
        Value::Text(_) => 1,
        Value::Bool(_) => 2,
        Value::Err(_) => 3,
        Value::Empty => 4,
    }
}

fn cmp_values(a: &Value, b: &Value) -> Ordering {
    match (a, b) {
        (Value::Num(x), Value::Num(y)) => x.total_cmp(y),
        (Value::Text(x), Value::Text(y)) => x.to_lowercase().cmp(&y.to_lowercase()).then_with(|| x.cmp(y)),
        (Value::Bool(x), Value::Bool(y)) => x.cmp(y),
        (Value::Err(x), Value::Err(y)) => x.as_str().cmp(y.as_str()),
        _ => rank(a).cmp(&rank(b)),
    }
}

/// The op that sorts the rows of `r` by `keys` (a stable sort, first key first). With `header`
/// the first row stays where it is. Formulas move with their row: their relative references
/// are adjusted as if copied.
pub fn sort(doc: &Doc, sheet: usize, r: Range, keys: &[SortKey], header: bool) -> Option<Op> {
    let s = &doc.wb.sheets[sheet];
    let first = r.a.row + u32::from(header);
    if keys.is_empty() || first >= r.b.row {
        return None;
    }
    let mut order: Vec<u32> = (first..=r.b.row).collect();
    order.sort_by(|&x, &y| {
        for k in keys {
            let (a, b) = (s.value(Pos::new(x, k.col)), s.value(Pos::new(y, k.col)));
            let o = if a.is_empty() || b.is_empty() {
                rank(a).cmp(&rank(b))
            } else if k.asc {
                cmp_values(a, b)
            } else {
                cmp_values(b, a)
            };
            if o != Ordering::Equal {
                return o;
            }
        }
        Ordering::Equal
    });
    let mut changes = vec![];
    for (i, &src) in order.iter().enumerate() {
        let dst = first + i as u32;
        if src == dst {
            continue;
        }
        for col in r.a.col..=r.b.col {
            let before = s.snap(Pos::new(dst, col));
            let mut after = s.snap(Pos::new(src, col));
            if let Some(f) = &after.formula {
                after.formula = Some(Arc::new(Formula::new(shift_formula(&f.src, dst as i64 - src as i64, 0))));
            }
            if before != after {
                changes.push((Pos::new(dst, col), before, after));
            }
        }
    }
    (!changes.is_empty()).then_some(Op::Cells { sheet, changes })
}

/// What one column of an AutoFilter lets through.
#[derive(Clone, Debug, PartialEq)]
pub enum Rule {
    /// Only these shown texts.
    Values(Vec<String>),
    /// Text containing this (any case).
    Contains(String),
    Greater(f64),
    Less(f64),
    /// A criterion read from a file that Grid does not evaluate (colours, top 10, ...): kept
    /// as the file's own XML and not applied.
    Other(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct AutoFilter {
    /// The header row and the rows under it.
    pub range: Range,
    pub rules: BTreeMap<u32, Rule>,
    /// Rows this filter hid, and the height each had (None: the default).
    pub saved: BTreeMap<u32, Option<f64>>,
}

impl AutoFilter {
    pub fn new(range: Range) -> AutoFilter {
        AutoFilter { range, rules: BTreeMap::new(), saved: BTreeMap::new() }
    }
}

fn passes(rule: &Rule, v: &Value, shown: &str) -> bool {
    match rule {
        Rule::Values(list) => list.iter().any(|x| x == shown),
        Rule::Contains(t) => shown.to_lowercase().contains(&t.to_lowercase()),
        Rule::Greater(n) => matches!(v, Value::Num(x) if x > n),
        Rule::Less(n) => matches!(v, Value::Num(x) if x < n),
        Rule::Other(_) => true,
    }
}

/// The distinct texts of a column under the header, in sheet order, for the dropdown's list.
pub fn distinct(wb: &Workbook, sheet: usize, f: &AutoFilter, col: u32, loc: &Locale, limit: usize) -> Vec<String> {
    let s = &wb.sheets[sheet];
    let mut out: Vec<String> = vec![];
    let mut seen = std::collections::HashSet::new();
    for row in f.range.a.row + 1..=f.range.b.row {
        let p = Pos::new(row, col);
        let t = s.get(p).map_or(String::new(), |c| display(&c.value, wb.styles.get(c.style), loc));
        if seen.insert(t.clone()) {
            out.push(t);
            if out.len() >= limit {
                break;
            }
        }
    }
    out
}

/// Hides the rows of the filter's range that its rules turn away, and shows the others again.
/// (Rows the user hid by hand inside the range are shown by a row that passes: the filter owns
/// the range.)
pub fn apply(wb: &mut Workbook, sheet: usize, loc: &Locale) {
    let Some(f) = wb.sheets[sheet].filter.clone() else { return };
    let mut hide = vec![];
    for row in f.range.a.row + 1..=f.range.b.row {
        let ok = f.rules.iter().all(|(&col, rule)| {
            let p = Pos::new(row, col);
            match wb.sheets[sheet].get(p) {
                Some(c) => passes(rule, &c.value, &display(&c.value, wb.styles.get(c.style), loc)),
                None => passes(rule, &Value::Empty, ""),
            }
        });
        if !ok {
            hide.push(row);
        }
    }
    let s = &mut wb.sheets[sheet];
    let Some(f) = &mut s.filter else { return };
    let mut saved = std::mem::take(&mut f.saved);
    let range = f.range;
    let mut hidden = hide.iter().copied().peekable();
    for row in range.a.row + 1..=range.b.row {
        let turn_away = hidden.next_if_eq(&row).is_some();
        let now = s.rows.custom(row);
        if turn_away {
            if now != Some(0.0) {
                saved.insert(row, now);
                s.rows.set(row, Some(0.0));
            }
        } else if now == Some(0.0) {
            s.rows.set(row, saved.remove(&row).flatten());
        }
    }
    saved.retain(|r, _| s.rows.custom(*r) == Some(0.0));
    if let Some(f) = &mut s.filter {
        f.saved = saved;
    }
}

/// Sets (or, with `None`, clears) the rule of one column and applies the filter.
pub fn set_rule(wb: &mut Workbook, sheet: usize, col: u32, rule: Option<Rule>, loc: &Locale) {
    let Some(f) = &mut wb.sheets[sheet].filter else { return };
    match rule {
        Some(r) => f.rules.insert(col, r),
        None => f.rules.remove(&col),
    };
    apply(wb, sheet, loc);
}

/// Puts an AutoFilter on `r` (its first row is the header) or, with None, takes it off and
/// shows every row it hid.
pub fn set_filter(wb: &mut Workbook, sheet: usize, r: Option<Range>, loc: &Locale) {
    match r {
        Some(r) => wb.sheets[sheet].filter = Some(AutoFilter::new(r)),
        None => {
            if let Some(f) = &mut wb.sheets[sheet].filter {
                f.rules.clear();
            }
            apply(wb, sheet, loc);
            wb.sheets[sheet].filter = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Cell;

    fn doc() -> Doc {
        let mut d = Doc::new();
        let rows: [(&str, f64); 5] = [("pear", 3.0), ("Apple", 10.0), ("fig", 3.0), ("apple", 7.0), ("kiwi", 1.0)];
        let mut cells = vec![(Pos::new(0, 0), Cell { value: Value::text("Name"), style: 0 }), (Pos::new(0, 1), Cell { value: Value::text("Qty"), style: 0 })];
        for (i, (n, q)) in rows.iter().enumerate() {
            cells.push((Pos::new(i as u32 + 1, 0), Cell { value: Value::text(*n), style: 0 }));
            cells.push((Pos::new(i as u32 + 1, 1), Cell { value: Value::Num(*q), style: 0 }));
        }
        d.wb.sheets[0].load(cells);
        d.wb.sheets[0].load_formula(Pos::new(1, 2), Formula::new("B2*2".into()));
        d.wb.sheets[0].load([(Pos::new(1, 2), Cell { value: Value::Num(6.0), style: 0 })]);
        d
    }

    fn col(d: &Doc, c: u32) -> Vec<String> {
        (1..=5).map(|r| match d.wb.sheets[0].value(Pos::new(r, c)) {
            Value::Text(t) => t.to_string(),
            Value::Num(n) => n.to_string(),
            _ => String::new(),
        }).collect()
    }

    #[test]
    fn sorts_by_two_keys_stably_and_undoes() {
        let mut d = doc();
        let r = Range::new(Pos::new(0, 0), Pos::new(5, 2));
        let op = sort(&d, 0, r, &[SortKey { col: 1, asc: true }, SortKey { col: 0, asc: true }], true).unwrap();
        d.exec(vec![op]);
        assert_eq!(col(&d, 1), ["1", "3", "3", "7", "10"]);
        assert_eq!(col(&d, 0), ["kiwi", "fig", "pear", "apple", "Apple"]);
        // The header stayed, and the formula moved with its row (pear's row was 2; it is now row 4... B*2 of its own row).
        assert_eq!(d.wb.sheets[0].value(Pos::new(0, 0)), &Value::text("Name"));
        let moved = (1..=5).find_map(|r| d.wb.sheets[0].formula(Pos::new(r, 2)).map(|f| (r, f.src.clone()))).unwrap();
        assert_eq!(moved.1, format!("B{}*2", moved.0 + 1));
        d.undo();
        assert_eq!(col(&d, 0), ["pear", "Apple", "fig", "apple", "kiwi"]);
        // Descending, and empty cells last.
        let op = sort(&d, 0, r, &[SortKey { col: 0, asc: false }], true).unwrap();
        d.exec(vec![op]);
        assert_eq!(col(&d, 0), ["pear", "kiwi", "fig", "apple", "Apple"]);
    }

    #[test]
    fn filter_hides_and_restores_rows() {
        let mut d = doc();
        let loc = Locale::EN;
        set_filter(&mut d.wb, 0, Some(Range::new(Pos::new(0, 0), Pos::new(5, 2))), &loc);
        set_rule(&mut d.wb, 0, 1, Some(Rule::Greater(2.0)), &loc);
        let hidden = |d: &Doc| (1..=5).filter(|&r| d.wb.sheets[0].rows.custom(r) == Some(0.0)).collect::<Vec<_>>();
        assert_eq!(hidden(&d), [5], "only kiwi (1) is turned away");
        set_rule(&mut d.wb, 0, 0, Some(Rule::Contains("APP".into())), &loc);
        assert_eq!(hidden(&d), [1, 3, 5]);
        set_rule(&mut d.wb, 0, 1, Some(Rule::Values(vec!["10".into()])), &loc);
        assert_eq!(hidden(&d), [1, 3, 4, 5]);
        assert_eq!(distinct(&d.wb, 0, d.wb.sheets[0].filter.as_ref().unwrap(), 1, &loc, 100), ["3", "10", "7", "1"]);
        // A row with its own height gets it back.
        d.wb.sheets[0].rows.set(2, Some(40.0));
        set_rule(&mut d.wb, 0, 1, None, &loc);
        set_rule(&mut d.wb, 0, 0, Some(Rule::Contains("fig".into())), &loc);
        assert_eq!(d.wb.sheets[0].rows.custom(2), Some(0.0));
        set_filter(&mut d.wb, 0, None, &loc);
        assert_eq!(hidden(&d), Vec::<u32>::new());
        assert_eq!(d.wb.sheets[0].rows.custom(2), Some(40.0));
        assert!(d.wb.sheets[0].filter.is_none());
    }
}
