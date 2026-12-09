//! Moving around: arrow steps, Ctrl+arrow jumps to the edge of the data, and Page keys.

use crate::model::{MAX_COLS, MAX_ROWS, Pos, Sheet};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Dir {
    Up,
    Down,
    Left,
    Right,
}

/// One cell in `d`, staying on the sheet.
pub fn step(p: Pos, d: Dir) -> Pos {
    match d {
        Dir::Up => Pos::new(p.row.saturating_sub(1), p.col),
        Dir::Down => Pos::new((p.row + 1).min(MAX_ROWS - 1), p.col),
        Dir::Left => Pos::new(p.row, p.col.saturating_sub(1)),
        Dir::Right => Pos::new(p.row, (p.col + 1).min(MAX_COLS - 1)),
    }
}

fn filled(s: &Sheet, p: Pos) -> bool {
    s.get(p).is_some_and(|c| !c.value.is_empty()) || s.formula(p).is_some()
}

/// Ctrl+arrow, as in Excel: inside a block of data, to the end of the block; from a blank cell or
/// the end of a block, to the next filled cell; failing that, to the edge of the sheet.
pub fn data_edge(s: &Sheet, from: Pos, d: Dir) -> Pos {
    let next = step(from, d);
    if next == from {
        return from;
    }
    let mut p = next;
    if filled(s, from) && filled(s, next) {
        loop {
            let n = step(p, d);
            if n == p || !filled(s, n) {
                return p;
            }
            p = n;
        }
    }
    loop {
        if filled(s, p) {
            return p;
        }
        let n = step(p, d);
        if n == p {
            return p;
        }
        p = n;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Cell, Value};

    fn sheet(cells: &[(u32, u32)]) -> Sheet {
        let mut s = Sheet::new("t");
        s.load(cells.iter().map(|&(r, c)| (Pos::new(r, c), Cell { value: Value::Num(1.0), style: 0 })));
        s
    }

    #[test]
    fn ctrl_arrow_follows_excel() {
        // A1:A3 filled, A5 filled.
        let s = sheet(&[(0, 0), (1, 0), (2, 0), (4, 0)]);
        assert_eq!(data_edge(&s, Pos::new(0, 0), Dir::Down), Pos::new(2, 0), "end of the block");
        assert_eq!(data_edge(&s, Pos::new(2, 0), Dir::Down), Pos::new(4, 0), "next block");
        assert_eq!(data_edge(&s, Pos::new(4, 0), Dir::Down), Pos::new(MAX_ROWS - 1, 0), "the edge");
        assert_eq!(data_edge(&s, Pos::new(4, 0), Dir::Up), Pos::new(2, 0));
        assert_eq!(data_edge(&s, Pos::new(0, 0), Dir::Up), Pos::new(0, 0));
        assert_eq!(data_edge(&s, Pos::new(0, 0), Dir::Right), Pos::new(0, MAX_COLS - 1));
    }
}
