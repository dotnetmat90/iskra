//! `iskra-writer check DIR`: the test corpus report.
//!
//! For every .docx under DIR: read it, write it, read that back and compare (content and
//! formatting), and lay it out. Files saved by Word record their page count in
//! docProps/app.xml: ours is compared with it.

use crate::doc::{Block, Document};
use crate::io::docx;
use std::io::Read;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::time::Instant;

fn files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            files(&p, out);
        } else if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("docx")) {
            out.push(p);
        }
    }
}

/// Word's own page count, if Word saved the file.
fn word_pages(bytes: &[u8]) -> Option<u32> {
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(bytes)).ok()?;
    let mut s = String::new();
    z.by_name("docProps/app.xml").ok()?.read_to_string(&mut s).ok()?;
    if !s.contains("Microsoft Office Word") && !s.contains("Microsoft Word") {
        return None;
    }
    let a = s.find("<Pages>")? + 7;
    s[a..].split('<').next()?.trim().parse().ok()
}

fn texts(d: &Document) -> Vec<String> {
    d.paras(0).iter().map(|(_, p)| p.plain()).collect()
}

/// "same", or what differs first.
fn compare(a: &Document, b: &Document) -> String {
    if texts(a) != texts(b) {
        let (ta, tb) = (texts(a), texts(b));
        let i = ta.iter().zip(&tb).position(|(x, y)| x != y).unwrap_or(ta.len().min(tb.len()));
        return format!("text: para {i} {:?} / {:?}", ta.get(i).map(|s| s.chars().take(40).collect::<String>()), tb.get(i).map(|s| s.chars().take(40).collect::<String>()));
    }
    let (ba, bb) = (a.body(), b.body());
    if let Some(i) = ba.iter().zip(bb).position(|(x, y)| x != y) {
        let what = match (&ba[i], &bb[i]) {
            (Block::Para(x), Block::Para(y)) if x.props != y.props => return format!("para format: block {i}: {:?} / {:?}", x.props, y.props),
            (Block::Para(x), Block::Para(y)) => {
                let d = x.runs.iter().zip(&y.runs).find(|(r, q)| r != q).map(|(r, q)| format!("{:?} / {:?}", r.obj, q.obj).replace("K:\\", "")).unwrap_or_else(|| format!("runs {} / {}", x.runs.len(), y.runs.len()));
                return format!("char format: block {i}: {}", d.chars().take(400).collect::<String>());
            }
            (Block::Table(x), Block::Table(y)) => {
                let d = if x.grid != y.grid { format!("grid {:?} / {:?}", x.grid, y.grid) } else {
                    let r = x.rows.iter().zip(&y.rows).position(|(p, q)| p != q);
                    match r {
                        Some(r) => {
                            let (p, q) = (&x.rows[r], &y.rows[r]);
                            let c = p.cells.iter().zip(&q.cells).position(|(a, b)| a != b);
                            format!("row {r} ({}/{} cells, height {:?}/{:?}) cell {c:?}", p.cells.len(), q.cells.len(), p.height, q.height)
                        }
                        None => format!("rows {} / {}, props", x.rows.len(), y.rows.len()),
                    }
                };
                return format!("table: block {i}: {d}");
            }
            _ => "block kind",
        };
        return format!("{what}: block {i}");
    }
    if a.stories.len() != b.stories.len() {
        return format!("stories {} / {}", a.stories.len(), b.stories.len());
    }
    if a.set.sections.len() != b.set.sections.len() {
        return format!("sections {} / {}", a.set.sections.len(), b.set.sections.len());
    }
    "same".into()
}

pub fn run(dir: &Path) {
    let mut list = Vec::new();
    files(dir, &mut list);
    list.sort();
    std::panic::set_hook(Box::new(|_| {}));
    let mut fs = cosmic_text::FontSystem::new();
    let (mut read_ok, mut same, mut pages_known, mut pages_eq, mut pages_near) = (0, 0, 0, 0, 0);
    let mut fails: Vec<String> = Vec::new();
    for p in &list {
        let name = p.strip_prefix(dir).unwrap_or(p).display().to_string();
        let bytes = std::fs::read(p).unwrap_or_default();
        let t = Instant::now();
        let a = match catch_unwind(|| docx::read(&bytes)) {
            Ok(Ok(d)) => d,
            Ok(Err(e)) => {
                println!("{name}\tread error\t{e}");
                fails.push(format!("read error: {e}"));
                continue;
            }
            Err(_) => {
                println!("{name}\tread PANIC");
                fails.push("read panic".into());
                continue;
            }
        };
        let read_t = t.elapsed();
        read_ok += 1;
        let r = catch_unwind(AssertUnwindSafe(|| {
            let b = docx::read(&docx::write(&a).map_err(|e| format!("write error: {e}"))?).map_err(|e| format!("read back error: {e}"))?;
            Ok::<String, String>(compare(&a, &b))
        }));
        let rt = match r {
            Ok(Ok(s)) => s,
            Ok(Err(e)) => e,
            Err(_) => "round trip PANIC".into(),
        };
        if rt == "same" {
            same += 1;
        } else {
            fails.push(rt.split(':').next().unwrap_or("").to_string());
        }
        let t = Instant::now();
        let ours = catch_unwind(AssertUnwindSafe(|| crate::layout::Engine::new().document(&mut fs, &a).pages.len() as u32)).ok();
        let lay_t = t.elapsed();
        let word = word_pages(&bytes);
        let pages = match (ours, word) {
            (Some(o), Some(w)) => {
                pages_known += 1;
                pages_eq += (o == w) as u32;
                pages_near += (o.abs_diff(w) <= 1) as u32;
                format!("{o}/{w}")
            }
            (Some(o), None) => format!("{o}/-"),
            (None, _) => {
                fails.push("layout panic".into());
                "layout PANIC".into()
            }
        };
        println!("{name}\t{rt}\tpages {pages}\tread {:.0} ms\tlayout {:.0} ms", read_t.as_secs_f64() * 1e3, lay_t.as_secs_f64() * 1e3);
    }
    let n = list.len();
    println!("\n{n} files: {read_ok} read, {same} round-trip unchanged ({:.0}% of all)", 100.0 * same as f64 / n.max(1) as f64);
    println!("pages vs Word's own count ({pages_known} files saved by Word): {pages_eq} equal, {pages_near} within one page");
    let mut kinds: Vec<(String, usize)> = Vec::new();
    for f in fails {
        match kinds.iter_mut().find(|k| k.0 == f) {
            Some(k) => k.1 += 1,
            None => kinds.push((f, 1)),
        }
    }
    kinds.sort_by(|a, b| b.1.cmp(&a.1));
    for (k, c) in kinds.iter().take(12) {
        println!("  {c:4}  {k}");
    }
}
