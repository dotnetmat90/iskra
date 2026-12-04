//! The spark, its halo and particles, in ember on graphite (DESIGN.md): the drawing of the Redox boot splash
//! (system/base/fbbootlogd-splash.patch, splash.rs), as it is there. ponytail: copied, as that
//! patch copied it from the greeter; the early-boot programs stay without dependencies.

use std::f32::consts::TAU;

/// DESIGN.md's `bg` (#101216); the spark is ember.
const BLACK: u32 = 0xFF10_1216;

fn blend(d: &mut u32, rgb: (f32, f32, f32), a: f32) {
    let ch = |shift: u32, s: f32| {
        let v = ((*d >> shift) & 0xFF) as f32;
        ((v + (s - v) * a).clamp(0.0, 255.0) as u32) << shift
    };
    *d = 0xFF00_0000 | ch(16, rgb.0) | ch(8, rgb.1) | ch(0, rgb.2);
}

struct Canvas<'a> {
    buf: &'a mut [u32],
    stride: usize,
    w: usize,
    h: usize,
}

impl Canvas<'_> {
    /// Fills a box using a signed distance function; coverage = 0.5 - distance.
    fn fill(&mut self, (x0, y0, x1, y1): (f32, f32, f32, f32), color: impl Fn(f32, f32) -> ((f32, f32, f32), f32), sd: impl Fn(f32, f32) -> f32) {
        let ys = (y0.floor().max(0.0) as usize)..(y1.ceil().max(0.0) as usize).min(self.h);
        for y in ys {
            for x in (x0.floor().max(0.0) as usize)..(x1.ceil().max(0.0) as usize).min(self.w) {
                let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
                let cov = (0.5 - sd(px, py)).clamp(0.0, 1.0);
                if cov > 0.0 {
                    let (rgb, a) = color(px, py);
                    blend(&mut self.buf[y * self.stride + x], rgb, a * cov);
                }
            }
        }
    }

    fn circle(&mut self, cx: f32, cy: f32, r: f32, rgb: (f32, f32, f32), a: f32) {
        self.fill((cx - r - 1.0, cy - r - 1.0, cx + r + 1.0, cy + r + 1.0), |_, _| (rgb, a), |px, py| (px - cx).hypot(py - cy) - r);
    }

    fn star(&mut self, cx: f32, cy: f32, r: f32, a: f32) {
        self.fill((cx - r, cy - r, cx + r, cy + r), |_, _| ((255.0, 210.0, 179.0), a), |px, py| {
            let (dx, dy) = (((px - cx) / r).abs(), ((py - cy) / r).abs());
            ((dx.powf(0.55) + dy.powf(0.55)).powf(1.0 / 0.55) - 1.0) * r * 0.45
        });
    }
}

/// Clears the whole screen to black and draws the spark. Returns the damage rectangle.
pub fn full(buf: &mut [u32], stride: usize, w: usize, h: usize, t: f32, particles: bool) -> (u16, u16, u16, u16) {
    for y in 0..h {
        buf[y * stride..y * stride + w].fill(BLACK);
    }
    frame(buf, stride, w, h, t, particles);
    (0, 0, w as u16, h as u16)
}

/// Redraws the spark's box only. Returns the damage rectangle.
pub fn frame(buf: &mut [u32], stride: usize, w: usize, h: usize, t: f32, particles: bool) -> (u16, u16, u16, u16) {
    let s = ((h / 1600) + 1) as f32;
    let size = 52.0 * s;
    let (cx, cy) = ((w / 2) as f32, (h / 2) as f32);
    let (x0, y0) = ((cx - size / 2.0).max(0.0) as usize, (cy - size / 2.0).max(0.0) as usize);
    let (x1, y1) = (((cx + size / 2.0) as usize).min(w), ((cy + size / 2.0) as usize).min(h));
    for y in y0..y1 {
        buf[y * stride + x0..y * stride + x1].fill(BLACK);
    }
    let mut c = Canvas { buf, stride, w, h };
    let breathe = 0.5 - 0.5 * (t * TAU / 4.0).cos(); // 0..1, 4 s period
    let halo = (10.0 + 4.0 * breathe) * s * 1.9;
    c.fill((cx - halo, cy - halo, cx + halo, cy + halo), |px, py| {
        let d = (px - cx).hypot(py - cy) / halo;
        ((255.0, 122.0, 47.0), (1.0 - d).max(0.0).powi(2) * (70.0 + 40.0 * breathe) / 255.0)
    }, |px, py| (px - cx).hypot(py - cy) - halo);
    c.star(cx, cy, (8.0 + 3.0 * breathe) * s, 0.92);
    c.circle(cx, cy, (2.2 + 0.6 * breathe) * s, (255.0, 255.0, 255.0), 1.0);
    if particles {
        for i in 0..12 {
            let fi = i as f32;
            let orbit = (11.0 + (fi * 7.3) % 12.0) * s;
            let speed = 0.25 + (fi * 0.37) % 0.3;
            let a = fi * 2.399 + t * speed * if i % 2 == 0 { 1.0 } else { -1.0 };
            let tw = 0.5 + 0.5 * (t * (1.3 + fi * 0.21) + fi).sin();
            c.circle(cx + orbit * a.cos(), cy + orbit * a.sin(), (0.7 + 0.5 * tw) * s, (255.0, 178.0, 127.0), 0.25 + 0.6 * tw);
        }
    }
    (x0 as u16, y0 as u16, x1 as u16, y1 as u16)
}
