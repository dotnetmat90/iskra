//! Grid geometry: where columns and rows start, and which one is under a pixel. Pure maths.
//! Sizes are f64 logical px: 1,048,576 rows of 26 px are 27 million px, past what an f32 holds
//! exactly.

use std::collections::BTreeMap;

/// One axis (the columns, or the rows): a default size and per-index overrides (0 hides).
#[derive(Clone, Debug, PartialEq)]
pub struct Axis {
    pub default: f64,
    pub count: u32,
    over: BTreeMap<u32, f64>,
    /// The overridden indexes, and the running sum of (size - default) up to and including each.
    idx: Vec<u32>,
    cum: Vec<f64>,
}

impl Axis {
    pub fn new(default: f64, count: u32) -> Axis {
        Axis { default, count, over: BTreeMap::new(), idx: vec![], cum: vec![] }
    }

    pub fn size(&self, i: u32) -> f64 {
        self.over.get(&i).copied().unwrap_or(self.default)
    }

    /// The explicit size of `i`, if it has one.
    pub fn custom(&self, i: u32) -> Option<f64> {
        self.over.get(&i).copied()
    }

    pub fn overrides(&self) -> impl Iterator<Item = (u32, f64)> + '_ {
        self.over.iter().map(|(i, s)| (*i, *s))
    }

    /// Sets or (with None) clears the size of `i`.
    pub fn set(&mut self, i: u32, size: Option<f64>) {
        match size {
            Some(s) => {
                self.over.insert(i, s.max(0.0));
            }
            None => {
                self.over.remove(&i);
            }
        }
        self.rebuild();
    }

    fn rebuild(&mut self) {
        self.idx = self.over.keys().copied().collect();
        let mut sum = 0.0;
        self.cum = self.over.values().map(|s| { sum += s - self.default; sum }).collect();
    }

    /// Where index `i` starts, from the axis origin.
    pub fn pos(&self, i: u32) -> f64 {
        let k = self.idx.partition_point(|&j| j < i);
        let d = if k == 0 { 0.0 } else { self.cum[k - 1] };
        i as f64 * self.default + d
    }

    /// Total length of the axis.
    pub fn total(&self) -> f64 {
        self.pos(self.count)
    }

    /// The index containing the point `p` (clamped to the axis). Hidden indexes are skipped.
    pub fn at(&self, p: f64) -> u32 {
        if p <= 0.0 {
            return 0;
        }
        // The largest i with pos(i) <= p.
        let (mut lo, mut hi) = (0u32, self.count.saturating_sub(1));
        while lo < hi {
            let mid = lo + (hi - lo + 1) / 2;
            if self.pos(mid) <= p { lo = mid } else { hi = mid - 1 }
        }
        lo
    }

    /// The indexes visible in [from, from + len): first and last (inclusive).
    pub fn visible(&self, from: f64, len: f64) -> (u32, u32) {
        (self.at(from), self.at(from + len - 0.01))
    }

    /// Scrolls so that `i` is fully inside [scroll, scroll + len); returns the new scroll.
    pub fn reveal(&self, i: u32, scroll: f64, len: f64) -> f64 {
        let (a, b) = (self.pos(i), self.pos(i) + self.size(i));
        if a < scroll {
            a
        } else if b > scroll + len {
            (b - len).max(0.0).min(a)
        } else {
            scroll
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn positions_and_hits_agree_with_overrides() {
        let mut a = Axis::new(26.0, 1_048_576);
        assert_eq!(a.pos(10), 260.0);
        a.set(3, Some(100.0));
        a.set(5, Some(0.0)); // hidden
        assert_eq!(a.pos(3), 78.0);
        assert_eq!(a.pos(4), 178.0);
        assert_eq!(a.pos(6), 178.0 + 26.0 + 0.0);
        for i in [0u32, 2, 3, 4, 6, 7, 1000, 999_999] {
            let p = a.pos(i) + a.size(i) / 2.0;
            assert_eq!(a.at(p), i, "index {i}");
        }
        // The point at the start of the hidden index belongs to the next visible one.
        assert_eq!(a.at(a.pos(5)), 6);
        assert!((a.total() - (1_048_576.0 * 26.0 + 74.0 - 26.0)).abs() < 1e-6);
    }

    #[test]
    fn scrolling_to_a_cell_keeps_it_fully_visible() {
        let a = Axis::new(26.0, 1_048_576);
        assert_eq!(a.reveal(5, 0.0, 400.0), 0.0);
        assert_eq!(a.reveal(20, 0.0, 400.0), 21.0 * 26.0 - 400.0);
        assert_eq!(a.reveal(2, 500.0, 400.0), 52.0);
        let y = a.reveal(999_990, 0.0, 700.0);
        let (f, l) = a.visible(y, 700.0);
        assert!(f <= 999_990 && l >= 999_990);
    }
}
