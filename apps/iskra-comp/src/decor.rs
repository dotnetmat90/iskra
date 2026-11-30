//! Window decorations, drawn once into memory buffers: title bars (buttons laid out like Plasma's
//! Breeze) and shadows. Colours and sizes are DESIGN.md's.

use smithay::{
    backend::{allocator::Fourcc, renderer::element::memory::MemoryRenderBuffer},
    utils::Transform,
};

pub const TITLE_H: i32 = 34;
/// How far shadows reach beyond the window.
pub const SHADOW: i32 = 36;
const RADIUS: f32 = 10.0;

/// Title bar buttons, from the right.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Button {
    Close,
    Maximize,
    Minimize,
}
const BUTTONS: [Button; 3] = [Button::Close, Button::Maximize, Button::Minimize];
const BUTTON_W: i32 = 30;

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
    let (bg, fg) = if key.active { (0x292c30, 0.95) } else { (0x202326, 0.6) };
    c.fill(bg, 1.0, |x, y| sd_rrect(x, y, shape, rad));
    if !key.maximized {
        c.fill(0xffffff, if key.active { 0.18 } else { 0.1 }, |x, y| {
            (sd_rrect(x, y, shape, rad) + 0.5).abs() - 0.5
        });
    }

    let buttons_w = 3 * BUTTON_W + 12;
    if let Some(font) = font {
        let width = |s: &str| s.chars().map(|ch| font.metrics(ch, 13.5).advance_width).sum::<f32>();
        let room = (w - 2 * buttons_w).max(0) as f32;
        let mut title = key.title.clone();
        if width(&title) > room {
            while !title.is_empty() && width(&title) + width("…") > room {
                title.pop();
            }
            title.push('…');
        }
        if room > 20.0 {
            c.text(font, &title, 13.5, (w as f32 - width(&title)) / 2.0, 22.0, 0xffffff, fg);
        }
    }

    for (i, b) in BUTTONS.iter().enumerate() {
        let (cx, cy) = ((w - 6 - i as i32 * BUTTON_W - BUTTON_W / 2) as f32, h as f32 / 2.0);
        let hover = key.hover == Some(*b);
        let circle = move |x: f32, y: f32| (x - cx).hypot(y - cy) - 10.0;
        let mut ink = if key.active { 0xfcfcfc } else { 0x9a9da0 };
        match b {
            Button::Close if hover => c.fill(0xda4453, 1.0, circle),
            _ if hover => {
                c.fill(0xfcfcfc, 1.0, circle);
                ink = 0x292c30;
            }
            _ => {}
        }
        match b {
            Button::Close => {
                c.line(ink, (cx - 4.0, cy - 4.0), (cx + 4.0, cy + 4.0));
                c.line(ink, (cx - 4.0, cy + 4.0), (cx + 4.0, cy - 4.0));
            }
            Button::Maximize if key.maximized => {
                for (a, b) in [((0.0, -5.0), (5.0, 0.0)), ((5.0, 0.0), (0.0, 5.0)), ((0.0, 5.0), (-5.0, 0.0)), ((-5.0, 0.0), (0.0, -5.0))] {
                    c.line(ink, (cx + a.0, cy + a.1), (cx + b.0, cy + b.1));
                }
            }
            Button::Maximize | Button::Minimize => {
                let d = if *b == Button::Maximize { 2.5 } else { -2.5 };
                c.line(ink, (cx - 5.0, cy + d), (cx, cy - d));
                c.line(ink, (cx, cy - d), (cx + 5.0, cy + d));
            }
        }
    }
    c.buffer()
}

/// The shadow and outline around a w*h window, as four strips (offset from the window's corner,
/// buffer). The middle is left out, so nothing transparent is blended over the window.
pub fn shadow(w: i32, h: i32, active: bool) -> Vec<((i32, i32), MemoryRenderBuffer)> {
    let m = SHADOW;
    let strength = if active { 0.55 } else { 0.3 };
    let strip = |x0: i32, y0: i32, sw: i32, sh: i32| {
        let mut c = Canvas::new(sw, sh);
        for y in 0..sh {
            for x in 0..sw {
                let (px, py) = ((x0 + x) as f32 + 0.5, (y0 + y) as f32 + 0.5);
                // Moved down a little: the light comes from above.
                let d = sd_rrect(px, py, (0.0, 6.0, w as f32, h as f32), RADIUS).max(0.0) / (m - 6) as f32;
                c.blend(x, y, 0, strength * (1.0 - d).max(0.0).powi(2));
            }
        }
        ((x0, y0), c.buffer())
    };
    vec![
        // The top strip includes the rounded corners, which the title bar leaves open.
        strip(-m, -m, w + 2 * m, m + RADIUS as i32),
        strip(-m, RADIUS as i32, m, h - RADIUS as i32),
        strip(w, RADIUS as i32, m, h - RADIUS as i32),
        strip(-m, h, w + 2 * m, m),
    ]
}
