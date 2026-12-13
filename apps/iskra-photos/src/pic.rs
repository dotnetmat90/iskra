//! Decoding, editing and saving pictures, and their EXIF.

use crate::i18n::tr;
use cosmic::widget::image::Handle;
use image::codecs::{gif, webp};
use image::{AnimationDecoder, DynamicImage, ImageDecoder, ImageReader, RgbaImage, imageops};
use std::fs::File;
use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const EXTS: &[&str] = &["png", "jpg", "jpeg", "jpe", "jfif", "webp", "gif", "tif", "tiff", "bmp", "ico", "svg", "svgz"];
/// GPUs refuse bigger textures; the screen copy is scaled down, saving uses the file.
const MAX_TEX: u32 = 8192;

pub fn is_image(p: &Path) -> bool {
    ext(p).is_some_and(|e| EXTS.contains(&e.as_str()))
}

fn ext(p: &Path) -> Option<String> {
    p.extension().map(|e| e.to_string_lossy().to_ascii_lowercase())
}

pub fn mime(p: &Path) -> &'static str {
    match ext(p).as_deref() {
        Some("png") => "image/png",
        Some("jpg" | "jpeg" | "jpe" | "jfif") => "image/jpeg",
        Some("webp") => "image/webp",
        Some("gif") => "image/gif",
        Some("tif" | "tiff") => "image/tiff",
        Some("bmp") => "image/bmp",
        Some("ico") => "image/vnd.microsoft.icon",
        Some("svg" | "svgz") => "image/svg+xml",
        _ => "application/octet-stream",
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Op {
    RotRight,
    RotLeft,
    FlipH,
    FlipV,
    /// Crops the middle to this aspect ratio (width, height), turned to match the picture.
    Crop(u32, u32),
}

/// The centred box (x, y, w, h) of aspect a:b in a w×h picture; a portrait picture gets b:a.
pub fn crop_box(w: u32, h: u32, a: u32, b: u32) -> (u32, u32, u32, u32) {
    let (a, b) = if (h > w) != (b > a) { (b, a) } else { (a, b) };
    let (nw, nh) = if w as u64 * b as u64 > h as u64 * a as u64 { ((h as u64 * a as u64 / b as u64) as u32, h) } else { (w, (w as u64 * b as u64 / a as u64) as u32) };
    let (nw, nh) = (nw.max(1), nh.max(1));
    ((w - nw) / 2, (h - nh) / 2, nw, nh)
}

fn apply(op: Op, i: &RgbaImage) -> RgbaImage {
    match op {
        Op::Crop(a, b) => {
            let (x, y, w, h) = crop_box(i.width(), i.height(), a, b);
            imageops::crop_imm(i, x, y, w, h).to_image()
        }
        Op::RotRight => imageops::rotate90(i),
        Op::RotLeft => imageops::rotate270(i),
        Op::FlipH => imageops::flip_horizontal(i),
        Op::FlipV => imageops::flip_vertical(i),
    }
}

/// A picture on screen: its frames (one unless animated) and what is known about it.
#[derive(Clone, Debug)]
pub struct Pic {
    pub path: PathBuf,
    pub frames: Vec<(Handle, Duration)>,
    pub width: u32,
    pub height: u32,
    pub format: &'static str,
    pub bytes: u64,
    pub exif: Vec<(&'static str, String)>,
}

impl Pic {
    /// Rotates or flips what is on screen (the file changes on save).
    pub fn edit(&mut self, op: Op) {
        for (h, _) in &mut self.frames {
            if let Handle::Rgba { width, height, pixels, .. } = h
                && let Some(i) = RgbaImage::from_raw(*width, *height, pixels.to_vec())
            {
                let o = apply(op, &i);
                *h = Handle::from_rgba(o.width(), o.height(), o.into_raw());
            }
        }
        match op {
            Op::RotLeft | Op::RotRight => std::mem::swap(&mut self.width, &mut self.height),
            Op::Crop(a, b) => (_, _, self.width, self.height) = crop_box(self.width, self.height, a, b),
            _ => {}
        }
    }
}

/// All frames at full size, with their delays.
fn decode(path: &Path) -> Result<Vec<(RgbaImage, Duration)>, String> {
    let e = |e: image::ImageError| e.to_string();
    let anim = |frames: image::Frames| -> Result<Vec<(RgbaImage, Duration)>, String> {
        Ok(frames
            .collect_frames()
            .map_err(e)?
            .into_iter()
            .map(|f| {
                let (n, d) = f.delay().numer_denom_ms();
                let ms = if n == 0 { 100 } else { (n / d.max(1)).max(20) };
                (f.into_buffer(), Duration::from_millis(ms as u64))
            })
            .collect())
    };
    let open = || File::open(path).map(BufReader::new).map_err(|e| e.to_string());
    match ext(path).as_deref() {
        Some("svg" | "svgz") => return svg(path).map(|i| vec![(i, Duration::ZERO)]),
        Some("gif") => return anim(gif::GifDecoder::new(open()?).map_err(e)?.into_frames()),
        Some("webp") => {
            let d = webp::WebPDecoder::new(open()?).map_err(e)?;
            if d.has_animation() {
                return anim(d.into_frames());
            }
        }
        _ => {}
    }
    let mut d = ImageReader::open(path).map_err(|e| e.to_string())?.with_guessed_format().map_err(|e| e.to_string())?.into_decoder().map_err(e)?;
    let o = d.orientation().ok();
    let mut i = DynamicImage::from_decoder(d).map_err(e)?;
    if let Some(o) = o {
        i.apply_orientation(o);
    }
    Ok(vec![(i.into_rgba8(), Duration::ZERO)])
}

/// SVG through resvg, about 2048 pixels on its long side.
fn svg(path: &Path) -> Result<RgbaImage, String> {
    use resvg::{tiny_skia, usvg};
    let data = std::fs::read(path).map_err(|e| e.to_string())?;
    let mut opt = usvg::Options { resources_dir: path.parent().map(Path::to_path_buf), ..Default::default() };
    opt.fontdb_mut().load_system_fonts();
    let tree = usvg::Tree::from_data(&data, &opt).map_err(|e| e.to_string())?;
    let s = tree.size();
    let k = 2048. / s.width().max(s.height());
    let (w, h) = (((s.width() * k).ceil() as u32).max(1), ((s.height() * k).ceil() as u32).max(1));
    let mut pm = tiny_skia::Pixmap::new(w, h).ok_or(tr("empty SVG"))?;
    resvg::render(&tree, tiny_skia::Transform::from_scale(k, k), &mut pm.as_mut());
    let mut px = pm.take();
    for p in px.chunks_exact_mut(4) {
        let a = p[3] as u32;
        if a > 0 && a < 255 {
            for c in &mut p[..3] {
                *c = (*c as u32 * 255 / a).min(255) as u8;
            }
        }
    }
    RgbaImage::from_raw(w, h, px).ok_or_else(|| tr("bad SVG raster").into())
}

pub fn load(path: &Path) -> Result<Pic, String> {
    let frames = decode(path)?;
    let (width, height) = frames.first().map(|(i, _)| i.dimensions()).ok_or(tr("no frames"))?;
    let frames = frames
        .into_iter()
        .map(|(i, d)| {
            let i = if i.width() > MAX_TEX || i.height() > MAX_TEX {
                DynamicImage::ImageRgba8(i).resize(MAX_TEX, MAX_TEX, imageops::FilterType::Triangle).into_rgba8()
            } else {
                i
            };
            (Handle::from_rgba(i.width(), i.height(), i.into_raw()), d)
        })
        .collect();
    let format = match mime(path) {
        "image/png" => "PNG",
        "image/jpeg" => "JPEG",
        "image/webp" => "WebP",
        "image/gif" => "GIF",
        "image/tiff" => "TIFF",
        "image/bmp" => "BMP",
        "image/svg+xml" => "SVG",
        _ => "ICO",
    };
    Ok(Pic { path: path.into(), frames, width, height, format, bytes: std::fs::metadata(path).map(|m| m.len()).unwrap_or(0), exif: exif(path) })
}

pub fn thumb(path: &Path) -> Option<Handle> {
    // Square, centre-cropped: the filmstrip slot is square and a Cover fit would draw past it.
    let i = small(path, 128)?;
    let s = i.width().min(i.height());
    let t = i.crop_imm((i.width() - s) / 2, (i.height() - s) / 2, s, s).into_rgba8();
    Some(Handle::from_rgba(t.width(), t.height(), t.into_raw()))
}

/// A JPEG of the picture at most `max` pixels on its long side (for the AI to look at).
pub fn small_jpeg(path: &Path, max: u32, out: &Path) -> Option<()> {
    small(path, max)?.into_rgb8().save_with_format(out, image::ImageFormat::Jpeg).ok()
}

/// The first frame, oriented, at most `max` pixels on its long side.
fn small(path: &Path, max: u32) -> Option<DynamicImage> {
    let i = if ext(path).is_some_and(|e| e.starts_with("svg")) {
        DynamicImage::ImageRgba8(svg(path).ok()?)
    } else {
        // Only the first frame, and orientation as in load().
        let mut d = ImageReader::open(path).ok()?.with_guessed_format().ok()?.into_decoder().ok()?;
        let o = d.orientation().ok();
        let mut i = DynamicImage::from_decoder(d).ok()?;
        if let Some(o) = o {
            i.apply_orientation(o);
        }
        i
    };
    Some(i.thumbnail(max, max))
}

/// A 64-bit difference hash of the picture (first frame): near pictures differ in few bits.
pub fn hash(path: &Path) -> Option<u64> {
    let mut d = ImageReader::open(path).ok()?.with_guessed_format().ok()?.into_decoder().ok()?;
    let o = d.orientation().ok();
    let mut i = DynamicImage::from_decoder(d).ok()?;
    if let Some(o) = o {
        i.apply_orientation(o);
    }
    let g = i.thumbnail(64, 64).resize_exact(9, 8, imageops::FilterType::Triangle).into_luma8();
    let mut h = 0u64;
    for y in 0..8 {
        for x in 0..8 {
            h = h << 1 | (g.get_pixel(x, y)[0] > g.get_pixel(x + 1, y)[0]) as u64;
        }
    }
    Some(h)
}

/// Saves the picture with these edits, from the file at full size (an SVG becomes a PNG next to
/// it). Writes a temporary file first, so a failure never loses the original. Returns where.
pub fn save(path: &Path, ops: &[Op]) -> Result<PathBuf, String> {
    let e = |e: image::ImageError| e.to_string();
    let frames: Vec<(RgbaImage, Duration)> =
        decode(path)?.into_iter().map(|(i, d)| (ops.iter().fold(i, |i, op| apply(*op, &i)), d)).collect();
    let svg = ext(path).is_some_and(|e| e.starts_with("svg"));
    let out = if svg { path.with_extension("png") } else { path.to_path_buf() };
    let tmp = out.with_file_name(format!(".{}.iskra-tmp", out.file_name().unwrap_or_default().to_string_lossy()));
    let fmt = if svg { image::ImageFormat::Png } else { image::ImageFormat::from_path(path).map_err(e)? };
    let write = || -> Result<(), String> {
        let mut f = std::io::BufWriter::new(File::create(&tmp).map_err(|e| e.to_string())?);
        match fmt {
            image::ImageFormat::Gif if frames.len() > 1 => {
                let mut g = gif::GifEncoder::new(f);
                g.set_repeat(gif::Repeat::Infinite).map_err(e)?;
                g.encode_frames(frames.into_iter().map(|(i, d)| image::Frame::from_parts(i, 0, 0, image::Delay::from_saturating_duration(d)))).map_err(e)
            }
            _ if frames.len() > 1 => Err(tr("Saving animated WebP is not supported; the file was not changed").into()),
            image::ImageFormat::Jpeg => {
                let rgb = DynamicImage::ImageRgba8(frames.into_iter().next().unwrap().0).into_rgb8();
                image::codecs::jpeg::JpegEncoder::new_with_quality(f, 92).encode_image(&rgb).map_err(e)
            }
            _ => DynamicImage::ImageRgba8(frames.into_iter().next().unwrap().0).write_to(&mut f, fmt).map_err(e),
        }
    };
    // ponytail: JPEG EXIF is not carried over on save (orientation is applied to the pixels).
    match write().and_then(|_| std::fs::rename(&tmp, &out).map_err(|e| e.to_string())) {
        Ok(()) => Ok(out),
        Err(e) => {
            let _ = std::fs::remove_file(&tmp);
            Err(e)
        }
    }
}

fn exif(path: &Path) -> Vec<(&'static str, String)> {
    use exif::Tag;
    let Ok(f) = File::open(path) else { return vec![] };
    let Ok(ex) = exif::Reader::new().read_from_container(&mut BufReader::new(f)) else { return vec![] };
    let get = |t: Tag| ex.get_field(t, exif::In::PRIMARY).map(|f| f.display_value().with_unit(&ex).to_string().trim_matches('"').to_string());
    let mut out = vec![];
    for (t, label) in [
        (Tag::DateTimeOriginal, "Date taken"),
        (Tag::Make, "Camera maker"),
        (Tag::Model, "Camera model"),
        (Tag::LensModel, "Lens"),
        (Tag::ExposureTime, "Exposure"),
        (Tag::FNumber, "F-stop"),
        (Tag::PhotographicSensitivity, "ISO"),
        (Tag::FocalLength, "Focal length"),
        (Tag::Flash, "Flash"),
        (Tag::Artist, "Author"),
        (Tag::Copyright, "Copyright"),
        (Tag::Software, "Software"),
    ] {
        if let Some(v) = get(t).filter(|v| !v.is_empty()) {
            out.push((label, v));
        }
    }
    if let (Some(la), Some(lo)) = (get(Tag::GPSLatitude), get(Tag::GPSLongitude)) {
        let r = |t| get(t).unwrap_or_default();
        out.push(("Location", format!("{la} {}, {lo} {}", r(Tag::GPSLatitudeRef), r(Tag::GPSLongitudeRef))));
    }
    out
}

#[test]
fn crop_boxes() {
    assert_eq!(crop_box(400, 300, 1, 1), (50, 0, 300, 300));
    assert_eq!(crop_box(400, 300, 16, 9), (0, 37, 400, 225));
    assert_eq!(crop_box(300, 400, 4, 3), (0, 0, 300, 400));
    assert_eq!(crop_box(300, 400, 16, 9), (37, 0, 225, 400));
}
