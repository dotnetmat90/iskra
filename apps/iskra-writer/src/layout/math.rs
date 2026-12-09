//! Equations: a small layout of our own for the OMML tree (fractions, scripts, roots, n-ary
//! operators, brackets, matrices). A box is built bottom-up; glyphs sit at `x` from its left edge
//! and `dy` from its baseline (positive down), like the glyphs of a line of text.

use super::{Deco, G};
use crate::doc::Math;
use cosmic_text::{Attrs, AttrsList, Family, FontSystem, Metrics, ShapeLine, Shaping, Style as FStyle};

#[derive(Clone, Debug, Default)]
pub struct B {
    pub w: f32,
    pub asc: f32,
    pub desc: f32,
    pub glyphs: Vec<G>,
    pub decos: Vec<Deco>,
}

/// Everything a node needs to know about where it sits.
#[derive(Clone, Copy)]
struct Cx<'a> {
    family: &'a str,
    color: u32,
}

/// The math axis (where fraction bars and minus signs sit), above the baseline, in em.
const AXIS: f32 = 0.27;

impl B {
    fn put(&mut self, c: &B, dx: f32, dy: f32) {
        for g in &c.glyphs {
            let mut g = g.clone();
            g.x += dx;
            g.dy += dy;
            self.glyphs.push(g);
        }
        for d in &c.decos {
            let mut d = d.clone();
            d.x += dx;
            d.y += dy;
            self.decos.push(d);
        }
        self.w = self.w.max(dx + c.w);
        self.asc = self.asc.max(c.asc - dy);
        self.desc = self.desc.max(c.desc + dy);
    }

    fn rule(&mut self, x: f32, y: f32, w: f32, h: f32, color: u32) {
        self.decos.push(Deco { x, y, w, h, color, under: false });
        self.asc = self.asc.max(-y);
        self.desc = self.desc.max(y + h);
        self.w = self.w.max(x + w);
    }
}

/// The whole equation at `size` points.
pub fn layout(fs: &mut FontSystem, m: &Math, family: &str, size: f32, color: u32) -> B {
    node(fs, m, Cx { family, color }, size)
}

/// A piece of text in one font style, as one box.
fn text(fs: &mut FontSystem, s: &str, cx: Cx, size: f32, italic: bool) -> B {
    let mut b = B::default();
    if s.is_empty() {
        return b;
    }
    let a = Attrs::new().family(Family::Name(cx.family)).style(if italic { FStyle::Italic } else { FStyle::Normal }).metrics(Metrics::new(size, size * 1.2));
    let shaped = ShapeLine::new(fs, s, &AttrsList::new(&a), Shaping::Advanced, 4);
    let mut x = 0.0;
    for span in &shaped.spans {
        for w in &span.words {
            for g in &w.glyphs {
                let adv = g.width(size);
                b.glyphs.push(G { font: g.font_id, weight: g.font_weight, flags: g.cache_key_flags, id: g.glyph_id, size, x: x + g.x_offset * size, dy: -g.y_offset * size, adv, color: cx.color, start: 0, end: 0, kind: 0 });
                // The font's ascent counts accents and gaps; use the ink of ordinary letters.
                b.asc = b.asc.max((g.ascent * size).min(0.8 * size));
                b.desc = b.desc.max((g.descent.abs() * size).min(0.25 * size));
                x += adv;
            }
        }
    }
    b.w = x;
    b
}

/// One character, stretched to cover `h` points and centred on `centre` (down from the baseline).
fn stretched(fs: &mut FontSystem, ch: char, cx: Cx, size: f32, h: f32, centre: f32) -> B {
    let mut s = size;
    let one = text(fs, &ch.to_string(), cx, s, false);
    let natural = (one.asc + one.desc).max(0.01);
    if h > natural {
        s = (size * h / natural).min(size * 4.0);
    }
    let mut b = text(fs, &ch.to_string(), cx, s, false);
    // Where the glyph's own middle is, and where it should be.
    let mid = (b.desc - b.asc) / 2.0;
    let dy = centre - mid;
    for g in &mut b.glyphs {
        g.dy += dy;
    }
    b.asc = (b.asc - dy).max(0.0);
    b.desc = (b.desc + dy).max(0.0);
    b
}

fn is_op(c: char) -> bool {
    "+−-=<>≤≥≠≈±×÷·→←⇒⇔∈∉⊂⊆∪∩∧∨∼≡∝".contains(c)
}

fn run(fs: &mut FontSystem, s: &str, plain: bool, cx: Cx, size: f32) -> B {
    // Segments of one kind: italic letters, upright others, operators (padded).
    let kind = |c: char| if is_op(c) { 2 } else if !plain && c.is_alphabetic() { 0 } else { 1 };
    let mut b = B::default();
    let mut seg = String::new();
    let mut k = 0;
    let flush = |fs: &mut FontSystem, b: &mut B, seg: &mut String, k: i32| {
        if seg.is_empty() {
            return;
        }
        let pad = if k == 2 { 0.22 * size } else { 0.0 };
        let t = text(fs, &seg.replace('-', "−"), cx, size, k == 0);
        let x = b.w + pad;
        b.put(&t, x, 0.0);
        b.w = x + t.w + pad;
        seg.clear();
    };
    for c in s.chars() {
        let ck = kind(c);
        // Operators are one at a time so each gets its own padding.
        if ck != k || ck == 2 {
            flush(fs, &mut b, &mut seg, k);
            k = ck;
        }
        seg.push(c);
    }
    flush(fs, &mut b, &mut seg, k);
    b
}

fn row(fs: &mut FontSystem, v: &[Math], cx: Cx, size: f32) -> B {
    let mut b = B::default();
    for m in v {
        let c = node(fs, m, cx, size);
        let x = b.w;
        b.put(&c, x, 0.0);
        b.w = x + c.w;
    }
    b
}

fn scripts(fs: &mut FontSystem, base: B, sub: Option<&Math>, sup: Option<&Math>, cx: Cx, size: f32) -> B {
    let s = size * 0.7;
    let mut b = B::default();
    b.put(&base, 0.0, 0.0);
    let x = base.w + 0.03 * size;
    let mut w = base.w;
    if let Some(m) = sup {
        let c = node(fs, m, cx, s);
        b.put(&c, x, -(0.4 * size).max(base.asc - 0.3 * size));
        w = w.max(x + c.w);
    }
    if let Some(m) = sub {
        let c = node(fs, m, cx, s);
        b.put(&c, x, (0.2 * size).max(base.desc - 0.05 * size));
        w = w.max(x + c.w);
    }
    b.w = w + 0.04 * size;
    b
}

fn node(fs: &mut FontSystem, m: &Math, cx: Cx, size: f32) -> B {
    let th = 0.06 * size;
    let axis = AXIS * size;
    match m {
        Math::Run { text: t, plain } => run(fs, t, *plain, cx, size),
        Math::Row(v) => row(fs, v, cx, size),
        Math::Frac { num, den, bar } => {
            let s = size * 0.85;
            let n = node(fs, num, cx, s);
            let d = node(fs, den, cx, s);
            let gap = 0.12 * size;
            let w = n.w.max(d.w) + 0.25 * size;
            let mut b = B::default();
            b.put(&n, (w - n.w) / 2.0, -(axis + th / 2.0 + gap + n.desc));
            b.put(&d, (w - d.w) / 2.0, -axis + th / 2.0 + gap + d.asc);
            if *bar {
                b.rule(0.0, -axis - th / 2.0, w, th, cx.color);
            }
            b.w = w;
            b
        }
        Math::Sup { base, sup } => {
            let bb = node(fs, base, cx, size);
            scripts(fs, bb, None, Some(sup), cx, size)
        }
        Math::Sub { base, sub } => {
            let bb = node(fs, base, cx, size);
            scripts(fs, bb, Some(sub), None, cx, size)
        }
        Math::SubSup { base, sub, sup } => {
            let bb = node(fs, base, cx, size);
            scripts(fs, bb, Some(sub), Some(sup), cx, size)
        }
        Math::Rad { deg, e } => {
            let eb = node(fs, e, cx, size);
            let gap = 0.12 * size;
            let top = eb.asc + gap;
            let h = top + eb.desc + 0.05 * size;
            let rad = stretched(fs, '√', cx, size, h, (eb.desc + 0.05 * size - top) / 2.0);
            let dg = deg.as_ref().map(|d| node(fs, d, cx, size * 0.55));
            let dw = dg.as_ref().map(|d| (d.w - 0.3 * size).max(0.0)).unwrap_or(0.0);
            let mut b = B::default();
            b.put(&rad, dw, 0.0);
            if let Some(d) = &dg {
                b.put(d, (dw - d.w + 0.3 * size).max(0.0), -(h * 0.55));
            }
            let x = dw + rad.w;
            b.put(&eb, x + 0.04 * size, 0.0);
            b.rule(x, -top - th, eb.w + 0.08 * size, th, cx.color);
            b.w = x + eb.w + 0.1 * size;
            b
        }
        Math::Nary { chr, sub, sup, e } => {
            let eb = node(fs, e, cx, size);
            let big = stretched(fs, *chr, cx, size, size * if "∫∬∭∮".contains(*chr) { 1.9 } else { 1.4 }, -axis);
            let s = size * 0.7;
            let mut b = B::default();
            if "∫∬∭∮".contains(*chr) {
                let sb = sub.as_ref().map(|m| node(fs, m, cx, s));
                let pb = sup.as_ref().map(|m| node(fs, m, cx, s));
                b.put(&big, 0.0, 0.0);
                if let Some(p) = &pb {
                    b.put(p, big.w, -(big.asc - 0.1 * size));
                }
                if let Some(q) = &sb {
                    b.put(q, big.w * 0.6, big.desc + 0.05 * size);
                }
                b.w = big.w + sb.iter().chain(pb.iter()).map(|c| c.w).fold(0.0, f32::max) + 0.1 * size;
            } else {
                // Limits over and under, centred on the operator.
                let sb = sub.as_ref().map(|m| node(fs, m, cx, s));
                let pb = sup.as_ref().map(|m| node(fs, m, cx, s));
                let w = [Some(big.w), sb.as_ref().map(|c| c.w), pb.as_ref().map(|c| c.w)].into_iter().flatten().fold(0.0, f32::max);
                b.put(&big, (w - big.w) / 2.0, 0.0);
                if let Some(p) = &pb {
                    b.put(p, (w - p.w) / 2.0, -(big.asc + 0.04 * size + p.desc));
                }
                if let Some(q) = &sb {
                    b.put(q, (w - q.w) / 2.0, big.desc + 0.04 * size + q.asc);
                }
                b.w = w + 0.1 * size;
            }
            let x = b.w;
            b.put(&eb, x, 0.0);
            b.w = x + eb.w;
            b
        }
        Math::Delim { open, close, sep, items } => {
            let mut inner = B::default();
            for (i, it) in items.iter().enumerate() {
                if i > 0 && *sep != '\0' {
                    let s = text(fs, &sep.to_string(), cx, size, false);
                    let x = inner.w;
                    inner.put(&s, x, 0.0);
                    inner.w = x + s.w + 0.1 * size;
                }
                let c = node(fs, it, cx, size);
                let x = inner.w;
                inner.put(&c, x, 0.0);
                inner.w = x + c.w;
            }
            // Brackets cover the content and are centred on it.
            let h = (inner.asc + inner.desc) * 1.05;
            let centre = (inner.desc - inner.asc) / 2.0;
            let mut b = B::default();
            if let Some(o) = open {
                let g = stretched(fs, *o, cx, size, h, centre);
                b.put(&g, 0.0, 0.0);
                b.w = g.w + 0.05 * size;
            }
            let x = b.w;
            b.put(&inner, x, 0.0);
            b.w = x + inner.w;
            if let Some(c) = close {
                let g = stretched(fs, *c, cx, size, h, centre);
                let x = b.w + 0.05 * size;
                b.put(&g, x, 0.0);
                b.w = x + g.w;
            }
            b
        }
        Math::Matrix { rows } => {
            let cells: Vec<Vec<B>> = rows.iter().map(|r| r.iter().map(|c| node(fs, c, cx, size)).collect()).collect();
            let cols = cells.iter().map(|r| r.len()).max().unwrap_or(0);
            let cw: Vec<f32> = (0..cols).map(|c| cells.iter().filter_map(|r| r.get(c)).map(|b| b.w).fold(0.0, f32::max)).collect();
            let rh: Vec<(f32, f32)> = cells.iter().map(|r| (r.iter().map(|b| b.asc).fold(0.0, f32::max), r.iter().map(|b| b.desc).fold(0.0, f32::max))).collect();
            let rgap = 0.3 * size;
            let cgap = 0.9 * size;
            let total: f32 = rh.iter().map(|(a, d)| a + d).sum::<f32>() + rgap * rows.len().saturating_sub(1) as f32;
            // Centred on the axis.
            let mut y = -axis - total / 2.0;
            let mut b = B::default();
            for (r, row) in cells.iter().enumerate() {
                let base = y + rh[r].0;
                let mut x = 0.0;
                for (c, cell) in row.iter().enumerate() {
                    b.put(cell, x + (cw[c] - cell.w) / 2.0, base);
                    x += cw[c] + cgap;
                }
                y += rh[r].0 + rh[r].1 + rgap;
            }
            b.w = cw.iter().sum::<f32>() + cgap * cols.saturating_sub(1) as f32;
            b
        }
        Math::Func { name, e } => {
            // Function names are upright.
            let n = if let Math::Run { text: t, .. } = &**name { run(fs, t, true, cx, size) } else { node(fs, name, cx, size) };
            let eb = node(fs, e, cx, size);
            let mut b = B::default();
            b.put(&n, 0.0, 0.0);
            let x = n.w + 0.17 * size;
            b.put(&eb, x, 0.0);
            b.w = x + eb.w;
            b
        }
        Math::Acc { chr, e } => {
            let eb = node(fs, e, cx, size);
            let mark = match *chr as u32 {
                0x302 | 0x5E => '^',
                0x303 | 0x7E => '~',
                0x307 => '˙',
                0x308 => '¨',
                0x304 | 0xAF => '¯',
                0x20D7 => '→',
                _ => *chr,
            };
            let m = text(fs, &mark.to_string(), cx, size * 0.9, false);
            let dy = if eb.asc <= 1.05 * size { -0.22 * size } else { -(eb.asc - 0.8 * size) };
            let mut b = B::default();
            b.put(&eb, 0.0, 0.0);
            b.put(&m, (eb.w - m.w) / 2.0, dy);
            b.w = eb.w;
            b
        }
        Math::Bar { e, top } => {
            let eb = node(fs, e, cx, size);
            let mut b = B::default();
            b.put(&eb, 0.0, 0.0);
            if *top {
                b.rule(0.0, -eb.asc - 0.1 * size, eb.w, th, cx.color);
            } else {
                b.rule(0.0, eb.desc + 0.05 * size, eb.w, th, cx.color);
            }
            b.w = eb.w;
            b
        }
    }
}
