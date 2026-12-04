//! PNG in and out, crops, and the golden-image comparison with masks.

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

impl Rect {
    /// "x,y,w,h"
    pub fn parse(s: &str) -> Result<Rect, String> {
        let n: Vec<u32> = s.split(',').map(|v| v.trim().parse().map_err(|_| format!("bad rectangle {s:?}"))).collect::<Result<_, _>>()?;
        match n[..] {
            [x, y, w, h] => Ok(Rect { x, y, w, h }),
            _ => Err(format!("a rectangle is x,y,w,h, not {s:?}")),
        }
    }
    /// Logical pixels to screenshot pixels (HiDPI: a scale-2 screen's screenshots are twice the size).
    pub fn scaled(self, f: f64) -> Rect {
        let m = |v: u32| (v as f64 * f).round() as u32;
        Rect { x: m(self.x), y: m(self.y), w: m(self.w), h: m(self.h) }
    }
    fn contains(&self, x: u32, y: u32) -> bool {
        x >= self.x && y >= self.y && x < self.x + self.w && y < self.y + self.h
    }
}

/// RGBA, 8 bits a channel.
pub struct Img {
    pub w: u32,
    pub h: u32,
    pub px: Vec<u8>,
}

pub fn decode(bytes: &[u8]) -> Result<Img, String> {
    let mut dec = png::Decoder::new(bytes);
    dec.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = dec.read_info().map_err(|e| e.to_string())?;
    let mut buf = vec![0; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buf).map_err(|e| e.to_string())?;
    let buf = &buf[..info.buffer_size()];
    let px = match info.color_type {
        png::ColorType::Rgba => buf.to_vec(),
        png::ColorType::Rgb => buf.chunks(3).flat_map(|p| [p[0], p[1], p[2], 255]).collect(),
        png::ColorType::Grayscale => buf.iter().flat_map(|&g| [g, g, g, 255]).collect(),
        png::ColorType::GrayscaleAlpha => buf.chunks(2).flat_map(|p| [p[0], p[0], p[0], p[1]]).collect(),
        png::ColorType::Indexed => return Err("indexed PNG after expansion".into()),
    };
    Ok(Img { w: info.width, h: info.height, px })
}

pub fn encode(img: &Img) -> Vec<u8> {
    let mut out = Vec::new();
    let mut enc = png::Encoder::new(&mut out, img.w, img.h);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header().and_then(|mut w| w.write_image_data(&img.px)).expect("PNG encoding into memory");
    out
}

pub fn crop(img: &Img, r: Rect) -> Result<Img, String> {
    if r.x + r.w > img.w || r.y + r.h > img.h || r.w == 0 || r.h == 0 {
        return Err(format!("region {r:?} is outside the {}x{} screen", img.w, img.h));
    }
    let mut px = Vec::with_capacity((r.w * r.h * 4) as usize);
    for y in r.y..r.y + r.h {
        let start = ((y * img.w + r.x) * 4) as usize;
        px.extend_from_slice(&img.px[start..start + (r.w * 4) as usize]);
    }
    Ok(Img { w: r.w, h: r.h, px })
}

/// A pixel differs when a channel is off by more than this (blur, dithering and font hinting
/// move channels by a few steps between runs).
const CHANNEL: u8 = 32;

/// The share of unmasked pixels that differ, and a diff image: the golden image dimmed to grey,
/// differing pixels red, masked areas blue.
pub fn compare(golden: &Img, actual: &Img, masks: &[Rect]) -> Result<(f64, Img), String> {
    if (golden.w, golden.h) != (actual.w, actual.h) {
        return Err(format!("size {}x{}, golden image {}x{}", actual.w, actual.h, golden.w, golden.h));
    }
    let (mut differ, mut counted) = (0u64, 0u64);
    let mut px = Vec::with_capacity(golden.px.len());
    for (i, (g, a)) in golden.px.chunks(4).zip(actual.px.chunks(4)).enumerate() {
        let (x, y) = (i as u32 % golden.w, i as u32 / golden.w);
        let grey = ((g[0] as u32 + g[1] as u32 + g[2] as u32) / 9) as u8;
        if masks.iter().any(|m| m.contains(x, y)) {
            px.extend_from_slice(&[grey / 2, grey / 2, 120, 255]);
            continue;
        }
        counted += 1;
        if g.iter().zip(a).take(3).any(|(g, a)| g.abs_diff(*a) > CHANNEL) {
            differ += 1;
            px.extend_from_slice(&[255, 0, 0, 255]);
        } else {
            px.extend_from_slice(&[grey, grey, grey, 255]);
        }
    }
    let share = if counted == 0 { 0.0 } else { differ as f64 / counted as f64 };
    Ok((share, Img { w: golden.w, h: golden.h, px }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid(w: u32, h: u32, c: [u8; 4]) -> Img {
        Img { w, h, px: c.repeat((w * h) as usize) }
    }

    #[test]
    fn compare_masks_and_round_trip() {
        let g = solid(10, 10, [10, 20, 30, 255]);
        let mut a = solid(10, 10, [12, 20, 30, 255]); // within tolerance
        assert_eq!(compare(&g, &a, &[]).unwrap().0, 0.0);
        a.px[0] = 200; // pixel (0,0) differs
        assert_eq!(compare(&g, &a, &[]).unwrap().0, 0.01);
        let mask = Rect::parse("0,0,1,1").unwrap();
        assert_eq!(compare(&g, &a, &[mask]).unwrap().0, 0.0);
        let back = decode(&encode(&a)).unwrap();
        assert_eq!(back.px, a.px);
        assert_eq!(crop(&a, Rect::parse("0,0,2,1").unwrap()).unwrap().px[..4], [200, 20, 30, 255]);
        assert!(crop(&a, Rect::parse("5,5,6,1").unwrap()).is_err());
        assert_eq!(Rect::parse("1,2,3,4").unwrap().scaled(2.0), Rect::parse("2,4,6,8").unwrap());
    }
}
