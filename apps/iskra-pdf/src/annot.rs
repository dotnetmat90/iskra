//! Highlights, notes and signatures on PDF pages: read from the file, drawn on the rendered pages,
//! and written into the file (lopdf) as standard Highlight, Text and Ink annotations, which other
//! PDF viewers show too. Positions are in points from the page's top-left corner, like Char rects.

use hayro::kurbo::{Affine, Point};
use iskra_pdf::{Char, Doc};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq)]
pub enum Mark {
    /// Boxes over text lines.
    Highlight(Vec<[f32; 4]>),
    /// A sticky note at a point.
    Note([f32; 2], String),
    /// One pen stroke of a signature.
    Ink(Vec<[f32; 2]>),
}

#[derive(Clone, Debug)]
pub struct Annot {
    pub page: usize,
    pub mark: Mark,
    /// Already in the file.
    pub saved: bool,
}

impl Annot {
    pub fn kind(&self) -> &'static str {
        match self.mark {
            Mark::Highlight(_) => "highlight",
            Mark::Note(..) => "note",
            Mark::Ink(_) => "signature",
        }
    }
    /// Where it starts (for sorting and scrolling to it).
    pub fn top(&self) -> f32 {
        match &self.mark {
            Mark::Highlight(r) => r.first().map_or(0., |r| r[1]),
            Mark::Note(p, _) => p[1],
            Mark::Ink(s) => s.iter().map(|p| p[1]).fold(f32::MAX, f32::min),
        }
    }
}

const NOTE: f32 = 18.;
pub const HIGHLIGHT: [u8; 3] = [255, 226, 110];
const INK: [u8; 3] = [26, 46, 110];

/// The annotations already in the document (Highlight, Text, Ink).
pub fn read(doc: &Doc) -> Vec<Annot> {
    use hayro::hayro_syntax::object::{Array, Dict, Name};
    let mut out = vec![];
    for (i, p) in doc.pdf.pages().iter().enumerate() {
        let t = doc.xforms[i];
        let at = |x: f32, y: f32| {
            let q = t * Point::new(x as f64, y as f64);
            [q.x as f32, q.y as f32]
        };
        let Some(annots) = p.raw().get::<Array>("Annots") else { continue };
        for a in annots.iter::<Dict>() {
            let nums = |k: &str| a.get::<Array>(k).map(|v| v.iter::<f32>().collect::<Vec<f32>>()).unwrap_or_default();
            let mark = match a.get::<Name>("Subtype").as_ref().map(|n| n.as_str()) {
                Some("Highlight") => {
                    let q = nums("QuadPoints");
                    let boxes: Vec<[f32; 4]> = q
                        .chunks_exact(8)
                        .map(|c| {
                            let pts: Vec<[f32; 2]> = c.chunks_exact(2).map(|p| at(p[0], p[1])).collect();
                            let xs = pts.iter().map(|p| p[0]);
                            let ys = pts.iter().map(|p| p[1]);
                            [xs.clone().fold(f32::MAX, f32::min), ys.clone().fold(f32::MAX, f32::min), xs.fold(f32::MIN, f32::max), ys.fold(f32::MIN, f32::max)]
                        })
                        .collect();
                    Mark::Highlight(boxes)
                }
                Some("Text") => {
                    let r = nums("Rect");
                    if r.len() < 4 {
                        continue;
                    }
                    let (a1, a2) = (at(r[0], r[1]), at(r[2], r[3]));
                    let text = a.get::<hayro::hayro_syntax::object::String>("Contents").map(|s| iskra_pdf::text_string(s.as_bytes())).unwrap_or_default();
                    Mark::Note([a1[0].min(a2[0]), a1[1].min(a2[1])], text)
                }
                Some("Ink") => {
                    for s in a.get::<Array>("InkList").iter().flat_map(|l| l.iter::<Array>()) {
                        let v: Vec<f32> = s.iter::<f32>().collect();
                        out.push(Annot { page: i, mark: Mark::Ink(v.chunks_exact(2).map(|p| at(p[0], p[1])).collect()), saved: true });
                    }
                    continue;
                }
                _ => continue,
            };
            out.push(Annot { page: i, mark, saved: true });
        }
    }
    out
}

/// Line boxes over the text from the char nearest `a` to the char nearest `b`, in reading order.
pub fn select(chars: &[Char], a: [f32; 2], b: [f32; 2]) -> Vec<[f32; 4]> {
    let near = |p: [f32; 2]| {
        chars.iter().enumerate().min_by(|(_, x), (_, y)| {
            let d = |c: &Char| {
                let dx = (c.rect[0] - p[0]).max(p[0] - c.rect[2]).max(0.);
                let dy = (c.rect[1] - p[1]).max(p[1] - c.rect[3]).max(0.);
                dx * dx + dy * dy * 4.
            };
            d(x).total_cmp(&d(y))
        })
    };
    let (Some((i, _)), Some((j, _))) = (near(a), near(b)) else { return vec![] };
    let (i, j) = (i.min(j), i.max(j));
    let mut out: Vec<[f32; 4]> = vec![];
    for c in &chars[i..=j] {
        let r = c.rect;
        match out.last_mut() {
            // same line: grow the box
            Some(l) if (r[1] - l[1]).abs() < (l[3] - l[1]) * 0.5 && r[0] >= l[0] - 1. => {
                l[2] = l[2].max(r[2]);
                l[1] = l[1].min(r[1]);
                l[3] = l[3].max(r[3]);
            }
            _ => out.push(r),
        }
    }
    out
}

/// Draws the marks of one page into its pixels (scale: pixels per point).
pub fn draw(px: &mut [u8], w: u32, h: u32, s: f32, marks: &[&Annot], dark: bool) {
    for a in marks {
        match &a.mark {
            Mark::Highlight(r) => {
                for b in r {
                    crate::tint(px, w, h, b.map(|v| v * s), HIGHLIGHT, dark);
                }
            }
            Mark::Note(p, _) => {
                let (x, y, n) = (p[0] * s, p[1] * s, NOTE * s.max(0.5));
                fill(px, w, h, [x, y, x + n, y + n], [255, 122, 47]);
                fill(px, w, h, [x + n * 0.2, y + n * 0.3, x + n * 0.8, y + n * 0.38], [255, 255, 255]);
                fill(px, w, h, [x + n * 0.2, y + n * 0.55, x + n * 0.65, y + n * 0.63], [255, 255, 255]);
            }
            Mark::Ink(pts) => {
                let ink = if dark { INK.map(|c| 255 - c) } else { INK };
                let r = (1.2 * s).max(1.);
                for seg in pts.windows(2) {
                    line(px, w, h, [seg[0][0] * s, seg[0][1] * s], [seg[1][0] * s, seg[1][1] * s], r, ink);
                }
            }
        }
    }
}

fn fill(px: &mut [u8], w: u32, h: u32, r: [f32; 4], c: [u8; 3]) {
    let (x0, y0) = (r[0].max(0.) as u32, r[1].max(0.) as u32);
    let (x1, y1) = ((r[2].max(0.) as u32).min(w), (r[3].max(0.) as u32).min(h));
    for y in y0..y1 {
        for x in x0..x1 {
            let i = ((y * w + x) * 4) as usize;
            px[i..i + 3].copy_from_slice(&c);
        }
    }
}

/// A round-ended line of radius `r`.
pub fn line(px: &mut [u8], w: u32, h: u32, a: [f32; 2], b: [f32; 2], r: f32, c: [u8; 3]) {
    let n = ((b[0] - a[0]).hypot(b[1] - a[1]) / (r * 0.5)).ceil().max(1.) as usize;
    for k in 0..=n {
        let t = k as f32 / n as f32;
        let (cx, cy) = (a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t);
        fill_disc(px, w, h, cx, cy, r, c);
    }
}

fn fill_disc(px: &mut [u8], w: u32, h: u32, cx: f32, cy: f32, r: f32, c: [u8; 3]) {
    let (x0, x1) = ((cx - r).floor().max(0.) as u32, ((cx + r).ceil().max(0.) as u32).min(w));
    let (y0, y1) = ((cy - r).floor().max(0.) as u32, ((cy + r).ceil().max(0.) as u32).min(h));
    for y in y0..y1 {
        for x in x0..x1 {
            if (x as f32 + 0.5 - cx).powi(2) + (y as f32 + 0.5 - cy).powi(2) <= r * r {
                let i = ((y * w + x) * 4) as usize;
                px[i..i + 3].copy_from_slice(&c);
            }
        }
    }
}

/// Writes the unsaved marks into the PDF at `path` (a new file is written, then renamed over it).
pub fn save(path: &Path, doc: &Doc, marks: &[Annot]) -> Result<PathBuf, String> {
    use lopdf::{Dictionary, Object, StringFormat};
    let mut pdf = lopdf::Document::load(path).map_err(|e| format!("cannot read the PDF to save into it: {e}"))?;
    if pdf.is_encrypted() {
        return Err("the PDF is encrypted; marks cannot be saved into it".into());
    }
    let pages = pdf.get_pages();
    let real = |v: f32| Object::Real(v);
    for a in marks.iter().filter(|a| !a.saved) {
        let Some(page_id) = pages.get(&(a.page as u32 + 1)).copied() else { continue };
        let inv: Affine = doc.xforms[a.page].inverse();
        let pdf_pt = |p: [f32; 2]| {
            let q = inv * Point::new(p[0] as f64, p[1] as f64);
            [q.x as f32, q.y as f32]
        };
        let bounds = |pts: &[[f32; 2]]| {
            let xs = pts.iter().map(|p| p[0]);
            let ys = pts.iter().map(|p| p[1]);
            vec![real(xs.clone().fold(f32::MAX, f32::min)), real(ys.clone().fold(f32::MAX, f32::min)), real(xs.fold(f32::MIN, f32::max)), real(ys.fold(f32::MIN, f32::max))]
        };
        let mut d = Dictionary::new();
        d.set("Type", Object::Name(b"Annot".to_vec()));
        d.set("F", Object::Integer(4)); // print
        let now = date();
        d.set("M", Object::String(now.into_bytes(), StringFormat::Literal));
        match &a.mark {
            Mark::Highlight(boxes) => {
                let mut quads = vec![];
                let mut all = vec![];
                for b in boxes {
                    // QuadPoints order: top-left, top-right, bottom-left, bottom-right (in PDF space).
                    for p in [[b[0], b[1]], [b[2], b[1]], [b[0], b[3]], [b[2], b[3]]] {
                        let q = pdf_pt(p);
                        all.push(q);
                        quads.extend([real(q[0]), real(q[1])]);
                    }
                }
                d.set("Subtype", Object::Name(b"Highlight".to_vec()));
                d.set("Rect", Object::Array(bounds(&all)));
                d.set("QuadPoints", Object::Array(quads));
                d.set("C", Object::Array(HIGHLIGHT.iter().map(|c| real(*c as f32 / 255.)).collect()));
            }
            Mark::Note(p, text) => {
                let (a1, a2) = (pdf_pt(*p), pdf_pt([p[0] + NOTE, p[1] + NOTE]));
                d.set("Subtype", Object::Name(b"Text".to_vec()));
                d.set("Rect", Object::Array(bounds(&[a1, a2])));
                d.set("Contents", Object::String(utf16(text), StringFormat::Hexadecimal));
                d.set("Name", Object::Name(b"Note".to_vec()));
                d.set("C", Object::Array(vec![real(1.), real(0.48), real(0.18)]));
            }
            Mark::Ink(pts) => {
                let q: Vec<[f32; 2]> = pts.iter().map(|p| pdf_pt(*p)).collect();
                d.set("Subtype", Object::Name(b"Ink".to_vec()));
                d.set("Rect", Object::Array(bounds(&q)));
                d.set("InkList", Object::Array(vec![Object::Array(q.iter().flat_map(|p| [real(p[0]), real(p[1])]).collect())]));
                d.set("C", Object::Array(INK.iter().map(|c| real(*c as f32 / 255.)).collect()));
                let mut bs = Dictionary::new();
                bs.set("W", real(2.4));
                d.set("BS", Object::Dictionary(bs));
            }
        }
        let id = pdf.add_object(Object::Dictionary(d));
        let page = pdf.get_dictionary_mut(page_id).map_err(|e| e.to_string())?;
        match page.get(b"Annots").ok().cloned() {
            Some(Object::Reference(r)) => {
                if let Ok(Object::Array(v)) = pdf.get_object_mut(r) {
                    v.push(Object::Reference(id));
                }
            }
            Some(Object::Array(mut v)) => {
                v.push(Object::Reference(id));
                pdf.get_dictionary_mut(page_id).map_err(|e| e.to_string())?.set("Annots", Object::Array(v));
            }
            _ => page.set("Annots", Object::Array(vec![Object::Reference(id)])),
        }
    }
    let tmp = path.with_file_name(format!(".{}.iskra-tmp", path.file_name().unwrap_or_default().to_string_lossy()));
    let r = pdf.save(&tmp).map_err(|e| e.to_string()).and_then(|_| std::fs::rename(&tmp, path).map_err(|e| e.to_string()));
    if r.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    r.map(|_| path.to_path_buf())
}

fn utf16(s: &str) -> Vec<u8> {
    let mut v = vec![0xfe, 0xff];
    for u in s.encode_utf16() {
        v.extend(u.to_be_bytes());
    }
    v
}

/// D:YYYYMMDDHHmmSSZ, now (UTC).
fn date() -> String {
    let s = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let z = (s / 86400) as i64 + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + (m <= 2) as i64;
    format!("D:{y:04}{m:02}{d:02}{:02}{:02}{:02}Z", s / 3600 % 24, s / 60 % 60, s % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c(t: &str, x: f32, y: f32) -> Char {
        Char { text: t.into(), rect: [x, y - 8., x + 5., y + 2.] }
    }

    #[test]
    fn selects_lines() {
        let v = vec![c("a", 0., 10.), c("b", 5., 10.), c("c", 10., 10.), c("d", 0., 30.), c("e", 5., 30.)];
        let r = select(&v, [6., 9.], [6., 29.]);
        assert_eq!(r, vec![[5., 2., 15., 12.], [0., 22., 10., 32.]]);
        assert!(date().starts_with("D:20"));
        assert_eq!(utf16("A"), vec![0xfe, 0xff, 0, 65]);
    }

    /// Marks written into a PDF come back from it, where they were drawn.
    #[test]
    fn saves_and_reads_back() {
        use lopdf::{Dictionary, Object};
        let mut pdf = lopdf::Document::with_version("1.7");
        let pages_id = pdf.new_object_id();
        let mut page = Dictionary::new();
        page.set("Type", Object::Name(b"Page".to_vec()));
        page.set("Parent", Object::Reference(pages_id));
        page.set("MediaBox", Object::Array(vec![0.into(), 0.into(), 600.into(), 800.into()]));
        let page_id = pdf.add_object(page);
        let mut pages = Dictionary::new();
        pages.set("Type", Object::Name(b"Pages".to_vec()));
        pages.set("Kids", Object::Array(vec![Object::Reference(page_id)]));
        pages.set("Count", Object::Integer(1));
        pdf.objects.insert(pages_id, Object::Dictionary(pages));
        let mut cat = Dictionary::new();
        cat.set("Type", Object::Name(b"Catalog".to_vec()));
        cat.set("Pages", Object::Reference(pages_id));
        let cat_id = pdf.add_object(cat);
        pdf.trailer.set("Root", Object::Reference(cat_id));
        let path = std::env::temp_dir().join(format!("iskra-annot-{}.pdf", std::process::id()));
        pdf.save(&path).unwrap();

        let doc = Doc::open(&path).unwrap();
        let marks = vec![
            Annot { page: 0, mark: Mark::Highlight(vec![[100., 50., 300., 70.]]), saved: false },
            Annot { page: 0, mark: Mark::Note([40., 60.], "Zażółć gęślą".into()), saved: false },
            Annot { page: 0, mark: Mark::Ink(vec![[10., 700.], [20., 710.], [30., 705.]]), saved: false },
        ];
        save(&path, &doc, &marks).unwrap();
        let back = read(&Doc::open(&path).unwrap());
        std::fs::remove_file(&path).unwrap();
        assert_eq!(back.len(), 3);
        let close = |a: f32, b: f32| (a - b).abs() < 0.01;
        match &back[0].mark {
            Mark::Highlight(b) => assert!(b.len() == 1 && close(b[0][0], 100.) && close(b[0][1], 50.) && close(b[0][2], 300.) && close(b[0][3], 70.), "{b:?}"),
            m => panic!("{m:?}"),
        }
        match &back[1].mark {
            Mark::Note(p, t) => assert!(close(p[0], 40.) && close(p[1], 60.) && t == "Zażółć gęślą", "{p:?} {t}"),
            m => panic!("{m:?}"),
        }
        match &back[2].mark {
            Mark::Ink(p) => assert!(p.len() == 3 && close(p[1][0], 20.) && close(p[1][1], 710.), "{p:?}"),
            m => panic!("{m:?}"),
        }
    }
}
