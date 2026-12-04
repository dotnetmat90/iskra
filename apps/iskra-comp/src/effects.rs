//! CPU effects for the Plasma-like look, and `--bench` to time them on the real machine.

use std::hint::black_box;
use std::time::Instant;

use orbclient::{image::{Image, ResizeType}, Renderer};

use crate::decor::Canvas;

pub fn lerp8(a: u32, b: u32, t: u32) -> u32 {
    // Two channels at a time; t is 0..=256.
    let m = |a: u32, b: u32| ((a & 0xff00ff) * (256 - t) + (b & 0xff00ff) * t) >> 8 & 0xff00ff;
    m(a, b) | m(a >> 8, b >> 8) << 8
}

/// One horizontal box-blur pass (radius `r`, edges repeated) that also transposes, so two calls
/// blur both directions and end up the right way round.
fn box_transpose(src: &[u32], dst: &mut [u32], w: usize, h: usize, r: usize) {
    let n = (2 * r + 1) as u32;
    let ch = |p: u32| [p >> 16 & 255, p >> 8 & 255, p & 255];
    for y in 0..h {
        let row = &src[y * w..][..w];
        let at = |i: isize| ch(row[i.clamp(0, w as isize - 1) as usize]);
        let mut sum = [0u32; 3];
        for i in -(r as isize)..=r as isize {
            let c = at(i);
            (0..3).for_each(|k| sum[k] += c[k]);
        }
        for x in 0..w {
            dst[x * h + y] = 0xff00_0000 | (sum[0] / n) << 16 | (sum[1] / n) << 8 | sum[2] / n;
            let (add, sub) = (at((x + r + 1) as isize), at(x as isize - r as isize));
            (0..3).for_each(|k| sum[k] = sum[k] + add[k] - sub[k]);
        }
    }
}

/// Frosted glass for the w*h area at (x, y) of `src`: quarter-size, three box passes (close to a
/// Gaussian of about 20 px), scaled back up bilinearly and tinted.
pub fn frost(src: &[u32], stride: usize, (x, y, w, h): (usize, usize, usize, usize), tint: u32, t: u32) -> Vec<u32> {
    let (sw, sh) = (w.div_ceil(4), h.div_ceil(4));
    let mut a = vec![0u32; sw * sh];
    for sy in 0..sh {
        for sx in 0..sw {
            let mut s = [0u32; 3];
            let (mut n, x0, y0) = (0, sx * 4, sy * 4);
            for py in y0..(y0 + 4).min(h) {
                for px in x0..(x0 + 4).min(w) {
                    let p = src[(y + py) * stride + x + px];
                    s[0] += p >> 16 & 255;
                    s[1] += p >> 8 & 255;
                    s[2] += p & 255;
                    n += 1;
                }
            }
            a[sy * sw + sx] = (s[0] / n) << 16 | (s[1] / n) << 8 | s[2] / n;
        }
    }
    let mut b = vec![0u32; sw * sh];
    for _ in 0..3 {
        box_transpose(&a, &mut b, sw, sh, 3);
        box_transpose(&b, &mut a, sh, sw, 3);
    }
    let mut out = Vec::with_capacity(w * h);
    for py in 0..h {
        let (y0, fy) = (py / 4, (py % 4) as u32 * 64);
        let y1 = (y0 + 1).min(sh - 1);
        for px in 0..w {
            let (x0, fx) = (px / 4, (px % 4) as u32 * 64);
            let x1 = (x0 + 1).min(sw - 1);
            let top = lerp8(a[y0 * sw + x0], a[y0 * sw + x1], fx);
            let bottom = lerp8(a[y1 * sw + x0], a[y1 * sw + x1], fx);
            out.push(0xff00_0000 | lerp8(lerp8(top, bottom, fy), tint, t));
        }
    }
    out
}

/// Darkens the `m` px ring around a w*h window at (x, y); the fall-off is computed per pixel.
pub fn shadow(dst: &mut [u32], stride: usize, (x, y, w, h): (usize, usize, usize, usize), m: usize) {
    let (mx, my) = (x as i32, y as i32);
    for py in y - m..y + h + m {
        for px in x - m..x + w + m {
            let dx = (mx - px as i32).max(px as i32 - (mx + w as i32 - 1)).max(0);
            let dy = (my - py as i32).max(py as i32 - (my + h as i32 - 1)).max(0);
            if dx == 0 && dy == 0 {
                continue;
            }
            let d = ((dx * dx + dy * dy) as f32).sqrt() / m as f32;
            if d < 1.0 {
                let p = &mut dst[py * stride + px];
                *p = 0xff00_0000 | lerp8(*p, 0, ((1.0 - d) * (1.0 - d) * 128.0) as u32);
            }
        }
    }
}

/// The wallpaper, scaled to cover the screen (the same lookup as the Orbital shell's).
/// `chosen` comes first, if it can be read.
pub fn wallpaper(w: i32, h: i32, chosen: Option<&str>) -> Canvas {
    let home = std::env::var("HOME").unwrap_or_default();
    let chosen = chosen.unwrap_or_default().to_string();
    let image = [
        chosen,
        format!("{home}/background.png"),
        format!("{home}/background.jpg"),
        "/usr/share/iskra/wallpaper.png".into(),
        "/usr/share/ui/background.jpg".into()]
        .iter()
        .find_map(|p| Image::from_path(p).ok());
    let mut c = Canvas::new(w, h);
    c.px.fill(0xff0d_1326);
    if let Some(img) = image {
        let s = (w as f32 / img.width() as f32).max(h as f32 / img.height() as f32);
        let (sw, sh) = ((img.width() as f32 * s).ceil() as u32, (img.height() as f32 * s).ceil() as u32);
        let img = img.resize(sw.max(w as u32), sh.max(h as u32), ResizeType::Bilinear);
        let (iw, ox, oy) = (img.width(), (img.width() - w as u32) / 2, (img.height() - h as u32) / 2);
        for (y, row) in c.px.chunks_exact_mut(w as usize).enumerate() {
            let from = ((y as u32 + oy) * iw + ox) as usize;
            for (d, s) in row.iter_mut().zip(&img.data()[from..]) {
                *d = s.data | 0xff00_0000;
            }
        }
    }
    c
}

/// The wallpaper strongly blurred and a little darker: what is behind see-through windows. It is
/// made once, so it costs nothing per frame (but other windows do not show through).
pub fn backdrop(wallpaper: &Canvas) -> Canvas {
    let (w, h) = (wallpaper.w as usize, wallpaper.h as usize);
    let mut px = frost(&wallpaper.px, w, (0, 0, w, h), 0, 0);
    for _ in 0..2 {
        px = frost(&px, w, (0, 0, w, h), 0, 0);
    }
    px = frost(&px, w, (0, 0, w, h), 0x1d1b3a, 40);
    Canvas { w: wallpaper.w, h: wallpaper.h, px }
}

pub fn bench() {
    for (w, h) in [(1280usize, 800usize), (1920, 1080)] {
        let src: Vec<u32> = (0..w * h).map(|i| (i as u32).wrapping_mul(2_654_435_761) >> 8).collect();
        let mut dst = src.clone();
        let time = |name: &str, f: &mut dyn FnMut()| {
            f(); // warm up
            let start = Instant::now();
            for _ in 0..20 {
                f();
            }
            eprintln!("bench {w}x{h} {name}: {:.2} ms", start.elapsed().as_secs_f32() * 50.0);
        };
        let pw = w * 84 / 100;
        time("copy the whole frame", &mut || black_box(&mut dst).copy_from_slice(black_box(&src)));
        time("frost the panel", &mut || {
            black_box(frost(black_box(&src), w, ((w - pw) / 2, h - 60, pw, 48), 0x14161c, 128));
        });
        time("frost a 660x560 launcher", &mut || {
            black_box(frost(black_box(&src), w, (100, 100, 660, 560), 0x14161c, 128));
        });
        time("frost the whole screen", &mut || {
            black_box(frost(black_box(&src), w, (0, 0, w, h), 0x14161c, 128));
        });
        time("shadow of a 900x600 window", &mut || shadow(black_box(&mut dst), w, (60, 60, 900, 600), 40));
    }
}
