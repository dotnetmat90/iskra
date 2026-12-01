//! Window decorations, drawn once into memory buffers: title bars (buttons laid out like Plasma's
//! Breeze) and shadows. Colours and sizes are DESIGN.md's.

use smithay::{
    backend::{allocator::Fourcc, renderer::element::memory::MemoryRenderBuffer},
    utils::Transform,
};

pub const TITLE_H: i32 = 32;
/// How far shadows reach beyond the window.
pub const SHADOW: i32 = 40;
pub const RADIUS: f32 = 12.0;
/// Title bars, and the edge of rounded corners.
const HEADER: u32 = 0x24223f;

/// Title bar buttons, from the right.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Button {
    Close,
    Maximize,
    Minimize,
}
const BUTTONS: [Button; 3] = [Button::Close, Button::Maximize, Button::Minimize];
const BUTTON_W: i32 = 27;

/// The button at (x, y) of a title bar `w` wide.
pub fn button_at(w: i32, x: i32, y: i32) -> Option<Button> {
    let i = (w - 6 - x).div_euclid(BUTTON_W);
    ((0..TITLE_H).contains(&y) && (0..3).contains(&i)).then(|| BUTTONS[i as usize])
}

/// Premultiplied ARGB pixels.
pub struct Canvas {
    pub w: i32,
    pub h: i32,
    pub px: Vec<u32>,
}

impl Canvas {
    pub fn new(w: i32, h: i32) -> Self {
        Canvas { w, h, px: vec![0; (w * h) as usize] }
    }

    /// Blends `rgb` over the pixel with opacity `a` (0..=1).
    pub fn blend(&mut self, x: i32, y: i32, rgb: u32, a: f32) {
        if a <= 0.0 || x < 0 || y < 0 || x >= self.w || y >= self.h {
            return;
        }
        let p = &mut self.px[(y * self.w + x) as usize];
        let mix = |shift: u32, src: f32| {
            let dst = (*p >> shift & 255) as f32;
            ((src * a + dst * (1.0 - a)).round() as u32).min(255) << shift
        };
        *p = mix(24, 255.0)
            | mix(16, (rgb >> 16 & 255) as f32)
            | mix(8, (rgb >> 8 & 255) as f32)
            | mix(0, (rgb & 255) as f32);
    }

    /// Fills where the signed distance `sd` (from pixel centres) is negative, anti-aliased.
    pub fn fill(&mut self, rgb: u32, a: f32, sd: impl Fn(f32, f32) -> f32) {
        for y in 0..self.h {
            for x in 0..self.w {
                let cov = (0.5 - sd(x as f32 + 0.5, y as f32 + 0.5)).clamp(0.0, 1.0);
                self.blend(x, y, rgb, a * cov);
            }
        }
    }

    fn line(&mut self, rgb: u32, (ax, ay): (f32, f32), (bx, by): (f32, f32)) {
        self.fill(rgb, 1.0, |x, y| {
            let (px, py, dx, dy) = (x - ax, y - ay, bx - ax, by - ay);
            let t = ((px * dx + py * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
            (px - dx * t).hypot(py - dy * t) - 0.75
        });
    }

    pub fn text(&mut self, font: &fontdue::Font, s: &str, size: f32, x: f32, baseline: f32, rgb: u32, a: f32) {
        let mut cx = x;
        for c in s.chars() {
            let (m, bitmap) = font.rasterize(c, size);
            let (gx, gy) = (cx.round() as i32 + m.xmin, baseline as i32 - m.height as i32 - m.ymin);
            for (i, cov) in bitmap.iter().enumerate() {
                let (px, py) = ((i % m.width) as i32, (i / m.width) as i32);
                self.blend(gx + px, gy + py, rgb, a * *cov as f32 / 255.0);
            }
            cx += m.advance_width;
        }
    }

    pub fn buffer(&self) -> MemoryRenderBuffer {
        let bytes: Vec<u8> = self.px.iter().flat_map(|p| p.to_le_bytes()).collect();
        MemoryRenderBuffer::from_slice(&bytes, Fourcc::Argb8888, (self.w, self.h), 1, Transform::Normal, None)
    }
}

/// Signed distance to a rounded rectangle.
pub fn sd_rrect(px: f32, py: f32, (x, y, w, h): (f32, f32, f32, f32), rad: f32) -> f32 {
    let qx = (px - x - w / 2.0).abs() - (w / 2.0 - rad);
    let qy = (py - y - h / 2.0).abs() - (h / 2.0 - rad);
    qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - rad
}

pub fn load_font() -> Option<fontdue::Font> {
    let bytes = std::fs::read("/usr/share/fonts/Sans/Inter/Inter-Medium.ttf").ok()?;
    fontdue::Font::from_bytes(bytes, fontdue::FontSettings::default()).ok()
}

/// What a title bar shows; it is redrawn when this changes.
#[derive(Debug, Clone, PartialEq)]
pub struct TitleKey {
    pub w: i32,
    pub title: String,
    pub active: bool,
    pub maximized: bool,
    pub hover: Option<Button>,
}

pub fn title_bar(key: &TitleKey, font: Option<&fontdue::Font>) -> MemoryRenderBuffer {
    let (w, h) = (key.w, TITLE_H);
    let mut c = Canvas::new(w, h);
    let rad = if key.maximized { 0.0 } else { RADIUS };
    // Taller than the bar, so only the top corners are round.
    let shape = (0.0, 0.0, w as f32, h as f32 + 2.0 * RADIUS);
    let (bg, fg) = if key.active { (HEADER, 0.92) } else { (0x201e37, 0.5) };
    c.fill(bg, 1.0, |x, y| sd_rrect(x, y, shape, rad));
    // A line of light along the top edge only; the outline is part of the shadow.
    if !key.maximized {
        c.fill(0xffffff, 0.07, |x, y| ((sd_rrect(x, y, shape, rad) + 0.5).abs() - 0.5).max(y - RADIUS));
    }

    let buttons_w = 3 * BUTTON_W + 12;
    if let Some(font) = font {
        let width = |s: &str| s.chars().map(|ch| font.metrics(ch, 13.0).advance_width).sum::<f32>();
        let room = (w - 2 * buttons_w).max(0) as f32;
        let mut title = key.title.clone();
        if width(&title) > room {
            while !title.is_empty() && width(&title) + width("…") > room {
                title.pop();
            }
            title.push('…');
        }
        if room > 20.0 {
            c.text(font, &title, 13.0, (w as f32 - width(&title)) / 2.0, 20.5, 0xffffff, fg);
        }
    }

    for (i, b) in BUTTONS.iter().enumerate() {
        let (cx, cy) = ((w - 6 - i as i32 * BUTTON_W - BUTTON_W / 2) as f32, h as f32 / 2.0);
        let hover = key.hover == Some(*b);
        let circle = move |x: f32, y: f32| (x - cx).hypot(y - cy) - 8.0;
        // Plain discs; the one under the pointer shows what it does.
        let disc = match (hover, b) {
            (true, Button::Close) => 0xf2617a,
            (true, _) => 0x8f8cff,
            _ if key.active => 0x77749c,
            _ => 0x4d4a70,
        };
        c.fill(disc, 1.0, circle);
        if !hover {
            continue;
        }
        let ink = 0xffffff;
        match b {
            Button::Close => {
                c.line(ink, (cx - 3.0, cy - 3.0), (cx + 3.0, cy + 3.0));
                c.line(ink, (cx - 3.0, cy + 3.0), (cx + 3.0, cy - 3.0));
            }
            Button::Maximize if key.maximized => {
                // Two squares, one behind the other.
                let (front, back) = ((cx - 4.0, cy - 1.5, 5.5, 5.5), (cx - 1.5, cy - 4.0, 5.5, 5.5));
                c.fill(ink, 1.0, |x, y| sd_rrect(x, y, front, 2.0).abs() - 0.75);
                c.fill(ink, 1.0, |x, y| {
                    (sd_rrect(x, y, back, 2.0).abs() - 0.75).max(1.0 - sd_rrect(x, y, front, 2.0))
                });
            }
            Button::Maximize => {
                let square = (cx - 3.25, cy - 3.25, 6.5, 6.5);
                c.fill(ink, 1.0, |x, y| sd_rrect(x, y, square, 2.0).abs() - 0.75);
            }
            Button::Minimize => c.line(ink, (cx - 3.5, cy), (cx + 3.5, cy)),
        }
    }
    c.buffer()
}

/// The shadow and outline around a w*h window, as four strips (offset from the window's corner,
/// buffer). Most of the middle is left out: it would only cost memory.
///
/// `panel`: around a glass panel with this corner radius instead. Nothing is drawn inside it,
/// since the glass shows what is behind, and it draws its own outline.
pub fn shadow(w: i32, h: i32, active: bool, panel: Option<f32>) -> Vec<((i32, i32), MemoryRenderBuffer)> {
    let radius = panel.unwrap_or(RADIUS);
    let m = SHADOW;
    let (strength, line) = if active { (0.5, 0.2) } else { (0.28, 0.12) };
    let strip = |x0: i32, y0: i32, sw: i32, sh: i32| {
        let mut c = Canvas::new(sw, sh);
        for y in 0..sh {
            for x in 0..sw {
                let (px, py) = ((x0 + x) as f32 + 0.5, (y0 + y) as f32 + 0.5);
                // Moved down a little: the light comes from above.
                let d = sd_rrect(px, py, (0.0, 6.0, w as f32, h as f32), radius).max(0.0) / (m - 6) as f32;
                let edge = sd_rrect(px, py, (0.0, 0.0, w as f32, h as f32), radius);
                let outside = if panel.is_some() { (edge + 0.5).clamp(0.0, 1.0) } else { 1.0 };
                c.blend(x, y, 0, outside * strength * (1.0 - d).max(0.0).powi(2));
                if panel.is_some() {
                    continue;
                }
                // Behind the stepped cut of the corners (see `corner_rows`): their smooth edge.
                c.blend(x, y, HEADER, (0.5 - edge).clamp(0.0, 1.0));
                c.blend(x, y, 0xffffff, line * (1.0 - (edge - 0.5).abs()).clamp(0.0, 1.0));
            }
        }
        ((x0, y0), c.buffer())
    };
    vec![
        // The top strip includes the rounded corners, which the title bar leaves open.
        strip(-m, -m, w + 2 * m, m + radius as i32),
        strip(-m, radius as i32, m, h - 2 * radius as i32),
        strip(w, radius as i32, m, h - 2 * radius as i32),
        strip(-m, h - radius as i32, w + 2 * m, m + radius as i32),
    ]
}

/// How to cut the bottom corners round: (rows above the bottom edge, how many rows, how much to
/// leave out on each side), from the bottom up. Never outside the arc.
pub fn corner_rows() -> Vec<(i32, i32, i32)> {
    let mut out: Vec<(i32, i32, i32)> = Vec::new();
    for row in 0..RADIUS as i32 {
        let dy = RADIUS - row as f32;
        let inset = (RADIUS - (RADIUS * RADIUS - dy * dy).max(0.0).sqrt()).ceil() as i32;
        match out.last_mut() {
            Some((_, n, i)) if *i == inset => *n += 1,
            _ => out.push((row, 1, inset)),
        }
    }
    out
}

/// What the pointer looks like.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Pointer {
    #[default]
    Arrow,
    /// Resizing: left-right, up-down, and the two diagonals (the first is like "\\").
    Horizontal,
    Vertical,
    Diagonal,
    Antidiagonal,
}

pub const POINTER: i32 = 32;

/// Signed distance to a polygon (Inigo Quilez's method).
fn sd_polygon(p: (f32, f32), v: &[(f32, f32)]) -> f32 {
    let (mut d, mut s) = (f32::MAX, 1.0);
    for i in 0..v.len() {
        let (a, b) = (v[i], v[(i + v.len() - 1) % v.len()]);
        let (ex, ey, wx, wy) = (b.0 - a.0, b.1 - a.1, p.0 - a.0, p.1 - a.1);
        let t = ((wx * ex + wy * ey) / (ex * ex + ey * ey)).clamp(0.0, 1.0);
        d = d.min((wx - ex * t).hypot(wy - ey * t));
        let c = [p.1 >= a.1, p.1 < b.1, ex * wy > ey * wx];
        if c.iter().all(|c| *c) || c.iter().all(|c| !*c) {
            s = -s;
        }
    }
    s * d
}

impl Pointer {
    /// Its hot spot within its POINTER * POINTER picture.
    pub fn hot(self) -> (i32, i32) {
        if self == Pointer::Arrow { (4, 3) } else { (POINTER / 2, POINTER / 2) }
    }

    /// Dark with a white rim and a soft shadow, so it can be seen on anything.
    pub fn draw(self) -> Canvas {
        let arrow = [(4.5, 3.5), (4.5, 20.5), (8.7, 16.8), (11.6, 23.2), (14.6, 21.9), (11.8, 15.6), (17.2, 15.2)];
        // A double arrow along the x axis, around (0, 0).
        let double = [
            (-10.0, 0.0), (-4.5, -5.0), (-4.5, -1.6), (4.5, -1.6), (4.5, -5.0),
            (10.0, 0.0), (4.5, 5.0), (4.5, 1.6), (-4.5, 1.6), (-4.5, 5.0),
        ];
        let turn = match self {
            Pointer::Arrow | Pointer::Horizontal => 0.0,
            Pointer::Vertical => 0.25,
            Pointer::Diagonal => 0.125,
            Pointer::Antidiagonal => -0.125,
        };
        let (sin, cos) = (turn * std::f32::consts::TAU).sin_cos();
        let c = POINTER as f32 / 2.0;
        let turned: Vec<_> = double.iter().map(|(x, y)| (c + x * cos - y * sin, c + x * sin + y * cos)).collect();
        let shape: &[(f32, f32)] = if self == Pointer::Arrow { &arrow } else { &turned };
        let mut out = Canvas::new(POINTER, POINTER);
        for y in 0..POINTER {
            for x in 0..POINTER {
                let d = sd_polygon((x as f32 + 0.5, y as f32 - 1.0), shape);
                out.blend(x, y, 0, 0.35 * (1.0 - d / 4.0).clamp(0.0, 1.0).powi(2));
            }
        }
        out.fill(0xffffff, 1.0, |x, y| sd_polygon((x, y), shape) - 1.4);
        out.fill(0x14161d, 1.0, |x, y| sd_polygon((x, y), shape));
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn corners_are_cut_inside_the_arc() {
        let rows = corner_rows();
        assert_eq!(rows.iter().map(|r| r.1).sum::<i32>(), RADIUS as i32);
        assert!(rows.windows(2).all(|w| w[0].2 > w[1].2 && w[0].0 + w[0].1 == w[1].0));
        for (from, n, inset) in rows {
            for row in from..from + n {
                // The outermost corner of the first pixel kept in this row.
                let (dx, dy) = (RADIUS - inset as f32, RADIUS - row as f32);
                assert!(dx.hypot(dy) <= RADIUS + 0.01, "row {row}");
            }
        }
    }

    #[test]
    fn pointers_fit_and_start_at_their_hot_spot() {
        for p in [Pointer::Arrow, Pointer::Horizontal, Pointer::Vertical, Pointer::Diagonal, Pointer::Antidiagonal] {
            let c = p.draw();
            let (x, y) = p.hot();
            assert!(c.px[(y * POINTER + x) as usize] >> 24 > 128, "{p:?}");
            assert!((0..POINTER).all(|i| c.px[(i * POINTER + POINTER - 1) as usize] >> 24 < 128), "{p:?}");
        }
    }
}
