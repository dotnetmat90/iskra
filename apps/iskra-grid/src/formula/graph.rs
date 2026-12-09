//! The dependency graph and recalculation. Each formula cell records the cells and ranges it
//! reads. After an edit only the cells that depend on it (directly or through others) are
//! recalculated; cells that use TODAY, NOW or OFFSET are recalculated every time.

use super::eval::{Ev, Key};
use super::parser::{self, Expr};
use crate::model::{Pos, Range, Sheet, Value, Workbook};
use std::collections::{HashMap, HashSet};

#[derive(Clone, Debug, Default)]
struct Entry {
    deps: Vec<(usize, Range)>,
}

#[derive(Clone, Debug, Default)]
pub struct Calc {
    entries: HashMap<Key, Entry>,
    /// A single cell → the formula cells that read it.
    by_point: HashMap<Key, Vec<Key>>,
    /// Ranges of more than one cell → the formula cell that reads each.
    ranges: Vec<(usize, Range, Key)>,
    volatile: HashSet<Key>,
    /// How many cells the last recalculation evaluated (for tests and the status line).
    pub last: usize,
}

impl Calc {
    fn unregister(&mut self, key: Key) {
        let Some(e) = self.entries.remove(&key) else { return };
        self.volatile.remove(&key);
        for (sh, r) in e.deps {
            if r.is_one() {
                if let Some(v) = self.by_point.get_mut(&(sh, r.a)) {
                    v.retain(|k| *k != key);
                    if v.is_empty() {
                        self.by_point.remove(&(sh, r.a));
                    }
                }
            }
        }
        self.ranges.retain(|(_, _, k)| *k != key);
    }

    fn register(&mut self, sheets: &[Sheet], key: Key, e: &Expr) {
        let mut raw = vec![];
        parser::refs(e, &mut raw);
        let mut deps = vec![];
        for (name, a, b) in raw {
            let sh = match name {
                None => Some(key.0),
                Some(n) => sheets.iter().position(|s| s.name.eq_ignore_ascii_case(&n)),
            };
            if let Some(sh) = sh {
                deps.push((sh, Range::new(a, b)));
            }
        }
        for (sh, r) in &deps {
            if r.is_one() {
                self.by_point.entry((*sh, r.a)).or_default().push(key);
            } else {
                self.ranges.push((*sh, *r, key));
            }
        }
        if parser::volatile(e) {
            self.volatile.insert(key);
        }
        self.entries.insert(key, Entry { deps });
    }

    /// The formula cells that read `k` directly.
    fn readers(&self, k: Key, out: &mut Vec<Key>) {
        if let Some(v) = self.by_point.get(&k) {
            out.extend(v);
        }
        out.extend(self.ranges.iter().filter(|(sh, r, _)| *sh == k.0 && r.contains(k.1)).map(|(_, _, c)| *c));
    }
}

impl Workbook {
    fn clock(&self) -> f64 {
        self.now.unwrap_or_else(|| {
            let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64());
            25569.0 + secs / 86400.0
        })
    }

    /// Forgets the graph and reads it again from the sheets.
    pub fn rebuild_graph(&mut self) {
        let mut calc = Calc::default();
        for (i, s) in self.sheets.iter().enumerate() {
            for p in s.formula_cells() {
                if let Some(e) = s.formula(p).and_then(|f| f.ast.as_ref()) {
                    calc.register(&self.sheets, (i, p), e);
                }
            }
        }
        self.calc = calc;
    }

    /// Calculates every formula (after loading a file, or to check the engine).
    pub fn recalc_all(&mut self) {
        self.rebuild_graph();
        let all: HashSet<Key> = self.sheets.iter().enumerate().flat_map(|(i, s)| s.formula_cells().map(move |p| (i, p))).collect();
        self.run(all);
    }

    /// After cells changed: their dependents are recalculated, and any formula among them.
    pub fn recalc(&mut self, changed: &[(usize, Pos)]) {
        for &(sh, p) in changed {
            self.calc.unregister((sh, p));
            if let Some(e) = self.sheets.get(sh).and_then(|s| s.formula(p)).and_then(|f| f.ast.as_ref()) {
                self.calc.register(&self.sheets, (sh, p), e);
            }
        }
        let mut dirty: HashSet<Key> = HashSet::new();
        let mut frontier: Vec<Key> = vec![];
        for &(sh, p) in changed {
            if self.sheets.get(sh).is_some_and(|s| s.formula(p).is_some()) && dirty.insert((sh, p)) {
                frontier.push((sh, p));
            }
            frontier.push((sh, p));
        }
        for k in self.calc.volatile.iter().copied() {
            if dirty.insert(k) {
                frontier.push(k);
            }
        }
        let mut readers = vec![];
        while let Some(k) = frontier.pop() {
            readers.clear();
            self.calc.readers(k, &mut readers);
            for r in readers.drain(..) {
                if dirty.insert(r) {
                    frontier.push(r);
                }
            }
        }
        self.run(dirty);
    }

    fn run(&mut self, dirty: HashSet<Key>) {
        if dirty.is_empty() {
            self.calc.last = 0;
            return;
        }
        let now = self.clock();
        let count = dirty.len();
        let mut keys: Vec<Key> = dirty.iter().copied().collect();
        keys.sort();
        let work = |wb: &Workbook| {
            let ev = Ev::new(wb, dirty.clone(), now);
            for k in &keys {
                ev.cell(k.0, k.1);
            }
            ev.st.into_inner().done
        };
        // A long chain of formulas recurses deeply: give big recalculations a big stack.
        let done: HashMap<Key, Value> = if count > 300 {
            std::thread::scope(|sc| std::thread::Builder::new().stack_size(1 << 30).spawn_scoped(sc, || work(self)).expect("recalc thread").join().expect("recalc"))
        } else {
            work(self)
        };
        for ((sh, p), v) in done {
            if let Some(s) = self.sheets.get_mut(sh) {
                s.set_cached(p, v);
            }
        }
        self.calc.last = count;
    }
}
