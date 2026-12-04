//! The timeline: a full-screen layer-shell overlay, drawn in software (tiny-skia, ab_glyph) into
//! shared memory. Thumbnail cards grouped by time, search as you type, arrows/Enter/Delete/Esc,
//! a short fade-in and a selection ring that glides between cards.

use std::collections::HashMap;
use std::os::fd::{AsFd, OwnedFd};
use std::time::Instant;

use ab_glyph::{Font, FontVec, PxScale, ScaleFont, VariableFont};
use serde_json::{json, Value};
use tiny_skia::{Color, FillRule, FilterQuality, Mask, Paint, Path, PathBuilder, Pattern, Pixmap, Rect, Shader, SpreadMode, Stroke, Transform};
use wayland_client::protocol::{wl_buffer, wl_callback, wl_compositor, wl_keyboard, wl_pointer, wl_registry, wl_seat, wl_shm, wl_shm_pool, wl_surface};
use wayland_client::{delegate_noop, globals::{registry_queue_init, GlobalListContents}, Connection, Dispatch, QueueHandle, WEnum};
use wayland_protocols_wlr::layer_shell::v1::client::{zwlr_layer_shell_v1 as ls, zwlr_layer_surface_v1 as lsurf};

// Layout, in logical pixels.
const CW: f32 = 264.0; // card width
const TH: f32 = 165.0; // thumbnail height
const CH: f32 = TH + 62.0;
const GAP: f32 = 22.0;
const HEAD: f32 = 44.0;
const TOP: f32 = 150.0; // where the timeline starts
const ACCENT: (u8, u8, u8) = (157, 120, 255);

struct Card {
    id: u64,
    title: String,
    app: String,
    until: u64,
    open: bool,
    thumb: Option<String>,
}

enum Item {
    Head(String, f32),
    Card(usize, Rect),
}

#[derive(PartialEq)]
enum Quit {
    No,
    Close,
    Restore(u64),
}

struct Fonts {
    regular: FontVec,
    bold: FontVec,
}

struct Ui {
    cards: Vec<Card>,
    shown: Vec<usize>,
    paused: bool,
    query: String,
    sel: usize,
    w: f32,
    h: f32,
    scale: i32,
    opened: Instant,
    ring: (Rect, Rect, Instant),
    scroll: f32,
    scroll_to: f32,
    fonts: Fonts,
    thumbs: HashMap<u64, Option<Pixmap>>,
    tz: i64,
    shift: bool,
    pointer: (f32, f32),
    quit: Quit,
}

fn ease(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn inside(r: &Rect, x: f32, y: f32) -> bool {
    x >= r.x() && x < r.right() && y >= r.y() && y < r.bottom()
}

fn rrect(r: Rect, rad: f32) -> Path {
    let (x, y, w, h) = (r.x(), r.y(), r.width(), r.height());
    let rad = rad.min(w / 2.0).min(h / 2.0);
    let k = rad * 0.4477; // 1 - 0.5523: the cubic's control points
    let mut pb = PathBuilder::new();
    pb.move_to(x + rad, y);
    pb.line_to(x + w - rad, y);
    pb.cubic_to(x + w - k, y, x + w, y + k, x + w, y + rad);
    pb.line_to(x + w, y + h - rad);
    pb.cubic_to(x + w, y + h - k, x + w - k, y + h, x + w - rad, y + h);
    pb.line_to(x + rad, y + h);
    pb.cubic_to(x + k, y + h, x, y + h - k, x, y + h - rad);
    pb.line_to(x, y + rad);
    pb.cubic_to(x, y + k, x + k, y, x + rad, y);
    pb.close();
    pb.finish().unwrap()
}

fn paint(r: u8, g: u8, b: u8, a: f32) -> Paint<'static> {
    let mut p = Paint::default();
    p.set_color(Color::from_rgba8(r, g, b, (a.clamp(0.0, 1.0) * 255.0) as u8));
    p.anti_alias = true;
    p
}

/// A font file from fontconfig (fc-match), e.g. "Inter:weight=200".
fn font(pattern: &str, weight: f32) -> Option<FontVec> {
    let out = std::process::Command::new("fc-match").args(["-f", "%{file}\t%{index}", pattern]).output().ok()?;
    let s = String::from_utf8_lossy(&out.stdout).into_owned();
    let (file, index) = s.split_once('\t')?;
    let mut f = FontVec::try_from_vec_and_index(std::fs::read(file).ok()?, index.parse().unwrap_or(0)).ok()?;
    f.set_variation(b"wght", weight);
    Some(f)
}

/// The local time zone's offset in seconds (from `date`, to stay free of C time functions).
fn tz_offset() -> i64 {
    let out = std::process::Command::new("date").arg("+%z").output().map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string());
    let z = out.unwrap_or_default();
    let (sign, rest) = if let Some(r) = z.strip_prefix('-') { (-1, r) } else { (1, z.trim_start_matches('+')) };
    let n: i64 = rest.parse().unwrap_or(0);
    sign * ((n / 100) * 3600 + (n % 100) * 60)
}

/// (days since epoch) -> (year, month, day); Howard Hinnant's civil_from_days.
fn civil(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + (m <= 2) as i64, m, d)
}

/// "Just now", "10 minutes ago", "Today 9:40", "Yesterday 18:02", "3 Dec 9:40".
pub fn when(t_ms: u64, now_ms: u64, tz: i64) -> String {
    let age = now_ms.saturating_sub(t_ms) / 1000;
    if age < 60 {
        return "Just now".into();
    }
    if age < 3600 {
        let m = age / 60;
        return format!("{m} minute{} ago", if m == 1 { "" } else { "s" });
    }
    let local = |ms: u64| ms as i64 / 1000 + tz;
    let (t, n) = (local(t_ms), local(now_ms));
    let (day, nday) = (t.div_euclid(86_400), n.div_euclid(86_400));
    let hm = format!("{}:{:02}", t.rem_euclid(86_400) / 3600, t.rem_euclid(3600) / 60);
    match nday - day {
        0 => format!("Today {hm}"),
        1 => format!("Yesterday {hm}"),
        _ => {
            let (_, m, d) = civil(day);
            let mon = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"][m as usize - 1];
            format!("{d} {mon} {hm}")
        }
    }
}

/// A short app name from its id: com.system76.CosmicTerm -> Cosmic Term.
fn app_name(app_id: &str) -> String {
    let last = app_id.rsplit('.').next().unwrap_or(app_id);
    let mut out = String::new();
    for (i, c) in last.chars().enumerate() {
        if i > 0 && c.is_uppercase() {
            out.push(' ');
        }
        out.push(if i == 0 { c.to_ascii_uppercase() } else { c });
    }
    out
}

impl Ui {
    fn filter(&mut self) {
        let q = self.query.to_lowercase();
        self.shown = (0..self.cards.len())
            .filter(|&i| q.is_empty() || self.cards[i].title.to_lowercase().contains(&q) || self.cards[i].app.to_lowercase().contains(&q))
            .collect();
        self.sel = 0;
        self.scroll_to = 0.0;
    }

    fn cols(&self) -> usize {
        (((self.w - 96.0 + GAP) / (CW + GAP)) as usize).clamp(1, 6)
    }

    /// Headers and cards, newest first. A group starts when an entry is 15 minutes older than
    /// the group's first one, or on another day.
    fn layout(&self, now: u64) -> Vec<Item> {
        let cols = self.cols();
        let x0 = (self.w - (cols as f32 * (CW + GAP) - GAP)) / 2.0;
        let mut items = vec![];
        let mut y = TOP;
        let mut col = cols;
        let mut group: Option<u64> = None;
        for (n, &i) in self.shown.iter().enumerate() {
            let t = self.cards[i].until;
            let day = |ms: u64| (ms as i64 / 1000 + self.tz).div_euclid(86_400);
            if group.is_none_or(|g| g.saturating_sub(t) > 15 * 60_000 || day(g) != day(t)) {
                if group.is_some() {
                    y += CH + GAP + 8.0;
                }
                items.push(Item::Head(when(t, now, self.tz), y));
                y += HEAD;
                group = Some(t);
                col = 0;
            } else if col == cols {
                y += CH + GAP;
                col = 0;
            }
            items.push(Item::Card(n, Rect::from_xywh(x0 + col as f32 * (CW + GAP), y, CW, CH).unwrap()));
            col += 1;
        }
        items
    }

    fn card_rect(&self, n: usize) -> Option<Rect> {
        self.layout(crate::now()).into_iter().find_map(|it| match it {
            Item::Card(m, r) if m == n => Some(r),
            _ => None,
        })
    }

    fn select(&mut self, n: usize) {
        if n == self.sel || n >= self.shown.len() {
            return;
        }
        let t = ease(self.ring.2.elapsed().as_secs_f32() / 0.14);
        let cur = self.ring_rect(t);
        self.sel = n;
        if let Some(r) = self.card_rect(n) {
            self.ring = (cur, r, Instant::now());
            // Keep it on screen.
            let (top, bottom) = (r.y() - TOP + 24.0, r.bottom() - self.h + 40.0);
            if top < self.scroll_to {
                self.scroll_to = top.max(0.0);
            } else if bottom > self.scroll_to {
                self.scroll_to = bottom;
            }
        }
    }

    fn ring_rect(&self, t: f32) -> Rect {
        let (a, b) = (self.ring.0, self.ring.1);
        Rect::from_xywh(lerp(a.x(), b.x(), t), lerp(a.y(), b.y(), t), lerp(a.width(), b.width(), t), lerp(a.height(), b.height(), t))
            .unwrap_or(b)
    }

    /// The card above/below: the nearest in x on the nearest row.
    fn vertical(&mut self, down: bool) {
        let items = self.layout(crate::now());
        let rects: Vec<(usize, Rect)> = items.iter().filter_map(|i| if let Item::Card(n, r) = i { Some((*n, *r)) } else { None }).collect();
        let Some(&(_, cur)) = rects.iter().find(|(n, _)| *n == self.sel) else { return };
        let row = rects
            .iter()
            .filter(|(_, r)| if down { r.y() > cur.y() + 1.0 } else { r.y() < cur.y() - 1.0 })
            .map(|(_, r)| r.y())
            .min_by(|a, b| (a - cur.y()).abs().total_cmp(&(b - cur.y()).abs()));
        let Some(row) = row else { return };
        if let Some(&(n, _)) = rects
            .iter()
            .filter(|(_, r)| r.y() == row)
            .min_by(|a, b| (a.1.x() - cur.x()).abs().total_cmp(&(b.1.x() - cur.x()).abs()))
        {
            self.select(n);
        }
    }

    /// A key, as its keysym name ("Return", "Left", "a") and the character it types, if any.
    fn key(&mut self, name: &str, ch: Option<char>) {
        match (name, ch) {
            ("Escape", _) => self.quit = Quit::Close,
            ("Return" | "KP_Enter", _) => {
                if let Some(&i) = self.shown.get(self.sel) {
                    self.quit = Quit::Restore(self.cards[i].id);
                }
            }
            ("Left", _) => self.select(self.sel.saturating_sub(1)),
            ("Right" | "Tab", _) => self.select(self.sel + 1),
            ("Up", _) => self.vertical(false),
            ("Down", _) => self.vertical(true),
            ("Home", _) => self.select(0),
            ("End", _) => self.select(self.shown.len().saturating_sub(1)),
            ("Delete" | "KP_Delete", _) => {
                if let Some(&i) = self.shown.get(self.sel) {
                    let id = self.cards[i].id;
                    if crate::call("history_delete", json!({"id": id})).is_ok() {
                        self.cards.remove(i);
                        let sel = self.sel;
                        self.filter();
                        self.sel = sel.min(self.shown.len().saturating_sub(1));
                        self.snap_ring();
                    }
                }
            }
            ("BackSpace", _) => {
                self.query.pop();
                self.filter();
                self.snap_ring();
            }
            (_, Some(c)) if !c.is_control() => {
                self.query.push(c);
                self.filter();
                self.snap_ring();
            }
            _ => {}
        }
    }

    fn snap_ring(&mut self) {
        let r = self.card_rect(self.sel).unwrap_or(Rect::from_xywh(0.0, 0.0, 1.0, 1.0).unwrap());
        self.ring = (r, r, Instant::now());
    }

    fn click(&mut self) {
        let (x, y) = (self.pointer.0, self.pointer.1 + self.scroll);
        let hit = self.layout(crate::now()).into_iter().find_map(|it| match it {
            Item::Card(n, r) if inside(&r, x, y) && self.pointer.1 > TOP - 30.0 => Some(n),
            _ => None,
        });
        if let Some(n) = hit {
            self.quit = Quit::Restore(self.cards[self.shown[n]].id);
        } else if self.pointer.1 > TOP - 30.0 {
            self.quit = Quit::Close;
        }
    }

    fn animating(&self) -> bool {
        self.opened.elapsed().as_secs_f32() < 0.2 || self.ring.2.elapsed().as_secs_f32() < 0.16 || (self.scroll - self.scroll_to).abs() > 0.5
    }

    fn thumb(&mut self, id: u64, path: &Option<String>, s: f32) -> Option<&Pixmap> {
        self.thumbs
            .entry(id)
            .or_insert_with(|| {
                let src = Pixmap::load_png(path.as_ref()?).ok()?;
                // Cover-fit into the card's thumbnail, once.
                let (tw, th) = (((CW - 16.0) * s) as u32, ((TH - 8.0) * s) as u32);
                let k = (tw as f32 / src.width() as f32).max(th as f32 / src.height() as f32);
                let mut out = Pixmap::new(tw, th)?;
                let dx = (tw as f32 - src.width() as f32 * k) / 2.0;
                out.draw_pixmap(0, 0, src.as_ref(), &tiny_skia::PixmapPaint { quality: FilterQuality::Bicubic, ..Default::default() },
                    Transform::from_row(k, 0.0, 0.0, k, dx, 0.0), None);
                Some(out)
            })
            .as_ref()
    }

    fn draw(&mut self, pix: &mut Pixmap, clip: &Mask) {
        let s = self.scale as f32;
        let ts = Transform::from_scale(s, s);
        let now = crate::now();
        let a = ease(self.opened.elapsed().as_secs_f32() / 0.18);
        let rise = (1.0 - a) * 18.0;
        self.scroll = lerp(self.scroll, self.scroll_to, 0.35);
        if (self.scroll - self.scroll_to).abs() < 0.5 {
            self.scroll = self.scroll_to;
        }
        pix.fill(Color::TRANSPARENT);
        pix.fill_rect(Rect::from_xywh(0.0, 0.0, self.w, self.h).unwrap(), &paint(12, 9, 24, 0.82 * a), ts, None);

        // The search field.
        let sw = (self.w - 64.0).min(620.0);
        let sr = Rect::from_xywh((self.w - sw) / 2.0, 44.0 + rise, sw, 50.0).unwrap();
        pix.fill_path(&rrect(sr, 25.0), &paint(30, 25, 52, 0.92 * a), FillRule::Winding, ts, None);
        pix.stroke_path(&rrect(sr, 25.0), &paint(255, 255, 255, 0.18 * a), &Stroke { width: 1.0, ..Default::default() }, ts, None);
        let (label, alpha) = if self.query.is_empty() { ("Search your history".to_string(), 0.45) } else { (self.query.clone(), 0.95) };
        let tx = sr.x() + 24.0;
        let end = text(pix, &self.fonts.regular, 18.0, &label, tx, sr.y() + 32.0, (255, 255, 255, alpha * a), sw - 48.0, s, 0.0);
        {
            let cx = if self.query.is_empty() { tx } else { end + 2.0 };
            pix.fill_rect(Rect::from_xywh(cx, sr.y() + 15.0, 1.5, 21.0).unwrap(), &paint(ACCENT.0, ACCENT.1, ACCENT.2, a), ts, None);
        }
        let hint = if self.paused { "Recording is paused  ·  Enter to open  ·  Del to forget  ·  Esc to close" } else { "Enter to open  ·  Del to forget  ·  Esc to close" };
        let hw = measure(&self.fonts.regular, 13.0, hint);
        text(pix, &self.fonts.regular, 13.0, hint, (self.w - hw) / 2.0, sr.bottom() + 26.0, (255, 255, 255, 0.45 * a), self.w, s, 0.0);

        if self.shown.is_empty() {
            let msg = if self.cards.is_empty() { "Nothing here yet: the windows you use will show up here." } else { "No match" };
            let mw = measure(&self.fonts.regular, 16.0, msg);
            text(pix, &self.fonts.regular, 16.0, msg, (self.w - mw) / 2.0, TOP + 80.0, (255, 255, 255, 0.6 * a), self.w, s, 0.0);
            return;
        }

        let off = rise - self.scroll;
        let tsy = Transform::from_translate(0.0, off).post_scale(s, s);
        let clip_top = (TOP - 34.0) * s;
        for item in self.layout(now) {
            match item {
                Item::Head(label, y) => {
                    if y + off > TOP - 40.0 && y + off < self.h {
                        text(pix, &self.fonts.bold, 15.0, &label, self.card_x0(), y + off + 20.0, (255, 255, 255, 0.82 * a), self.w, s, clip_top);
                    }
                }
                Item::Card(n, r) => {
                    if r.bottom() + off < TOP - 40.0 || r.y() + off > self.h {
                        continue;
                    }
                    let i = self.shown[n];
                    let (id, thumb_path) = (self.cards[i].id, self.cards[i].thumb.clone());
                    // A soft shadow, the card, its thumbnail (or the app's initial), the words.
                    let sh = Rect::from_xywh(r.x(), r.y() + 6.0, r.width(), r.height()).unwrap();
                    pix.fill_path(&rrect(sh, 18.0), &paint(0, 0, 0, 0.22 * a), FillRule::Winding, tsy, Some(clip));
                    let hover = inside(&r, self.pointer.0, self.pointer.1 - off);
                    pix.fill_path(&rrect(r, 16.0), &paint(24, 20, 42, 0.9 * a), FillRule::Winding, tsy, Some(clip));
                    pix.fill_path(&rrect(r, 16.0), &paint(255, 255, 255, if hover { 0.10 } else { 0.05 } * a), FillRule::Winding, tsy, Some(clip));
                    pix.stroke_path(&rrect(r, 16.0), &paint(255, 255, 255, 0.12 * a), &Stroke { width: 1.0, ..Default::default() }, tsy, Some(clip));
                    let tr = Rect::from_xywh(r.x() + 8.0, r.y() + 8.0, CW - 16.0, TH - 8.0).unwrap();
                    let initial = self.cards[i].app.chars().next().unwrap_or('?').to_string();
                    match self.thumb(id, &thumb_path, s).cloned() {
                        Some(t) => {
                            let mut p = Paint::default();
                            p.anti_alias = true;
                            p.shader = Pattern::new(t.as_ref(), SpreadMode::Pad, FilterQuality::Nearest, a,
                                Transform::from_translate((tr.x() * s).round(), ((tr.y() + off) * s).round()));
                            pix.fill_path(&rrect(tr, 11.0), &p, FillRule::Winding, tsy, Some(clip));
                        }
                        None => {
                            let mut p = Paint::default();
                            p.anti_alias = true;
                            p.shader = tiny_skia::LinearGradient::new(
                                tiny_skia::Point::from_xy(tr.x(), tr.y()),
                                tiny_skia::Point::from_xy(tr.right(), tr.bottom()),
                                vec![
                                    tiny_skia::GradientStop::new(0.0, Color::from_rgba8(ACCENT.0, ACCENT.1, ACCENT.2, (90.0 * a) as u8)),
                                    tiny_skia::GradientStop::new(1.0, Color::from_rgba8(40, 30, 80, (120.0 * a) as u8)),
                                ],
                                SpreadMode::Pad,
                                Transform::identity(),
                            )
                            .unwrap_or(Shader::SolidColor(Color::from_rgba8(60, 50, 110, 120)));
                            pix.fill_path(&rrect(tr, 11.0), &p, FillRule::Winding, tsy, Some(clip));
                            let iw = measure(&self.fonts.bold, 54.0, &initial);
                            text(pix, &self.fonts.bold, 54.0, &initial, tr.x() + (tr.width() - iw) / 2.0, tr.y() + off + tr.height() / 2.0 + 20.0,
                                (255, 255, 255, 0.85 * a), CW, s, clip_top);
                        }
                    }
                    let c = &self.cards[i];
                    if !c.open {
                        let bw = measure(&self.fonts.bold, 11.0, "closed") + 16.0;
                        let br = Rect::from_xywh(tr.right() - bw - 8.0, tr.y() + 8.0, bw, 20.0).unwrap();
                        pix.fill_path(&rrect(br, 10.0), &paint(0, 0, 0, 0.55 * a), FillRule::Winding, tsy, Some(clip));
                        text(pix, &self.fonts.bold, 11.0, "closed", br.x() + 8.0, br.y() + off + 14.0, (255, 255, 255, 0.9 * a), bw, s, clip_top);
                    }
                    let title = if c.title.is_empty() { c.app.clone() } else { c.title.clone() };
                    let sub = format!("{}  ·  {}", c.app, when(c.until, now, self.tz));
                    text(pix, &self.fonts.bold, 14.0, &title, r.x() + 14.0, r.y() + off + TH + 25.0, (255, 255, 255, 0.95 * a), CW - 28.0, s, clip_top);
                    text(pix, &self.fonts.regular, 12.0, &sub, r.x() + 14.0, r.y() + off + TH + 45.0, (255, 255, 255, 0.55 * a), CW - 28.0, s, clip_top);
                }
            }
        }
        // The selection ring, gliding from the last card to this one.
        let t = ease(self.ring.2.elapsed().as_secs_f32() / 0.14);
        let ring = self.ring_rect(t);
        let rr = Rect::from_xywh(ring.x() - 3.0, ring.y() - 3.0, ring.width() + 6.0, ring.height() + 6.0).unwrap();
        pix.stroke_path(&rrect(rr, 19.0), &paint(ACCENT.0, ACCENT.1, ACCENT.2, 0.28 * a), &Stroke { width: 7.0, ..Default::default() }, tsy, Some(clip));
        pix.stroke_path(&rrect(rr, 19.0), &paint(ACCENT.0, ACCENT.1, ACCENT.2, a), &Stroke { width: 2.5, ..Default::default() }, tsy, Some(clip));
    }

    fn card_x0(&self) -> f32 {
        let cols = self.cols();
        (self.w - (cols as f32 * (CW + GAP) - GAP)) / 2.0 + 4.0
    }
}

fn measure(font: &FontVec, px: f32, s: &str) -> f32 {
    let f = font.as_scaled(PxScale::from(px));
    let mut w = 0.0;
    let mut prev = None;
    for c in s.chars() {
        let g = f.glyph_id(c);
        if let Some(p) = prev {
            w += f.kern(p, g);
        }
        w += f.h_advance(g);
        prev = Some(g);
    }
    w
}

/// Draws `t` on one line at (x, baseline) in logical pixels, cut with "…" to max_w; skips
/// rows above clip_top (device pixels). Returns where it ended (logical).
#[allow(clippy::too_many_arguments)]
fn text(pix: &mut Pixmap, font: &FontVec, px: f32, t: &str, x: f32, baseline: f32, (r, g, b, a): (u8, u8, u8, f32), max_w: f32, s: f32, clip_top: f32) -> f32 {
    let mut t = t.replace(['\n', '\t'], " ");
    if measure(font, px, &t) > max_w {
        let ell = measure(font, px, "…");
        while !t.is_empty() && measure(font, px, &t) + ell > max_w {
            t.pop();
        }
        t = format!("{}…", t.trim_end());
    }
    let f = font.as_scaled(PxScale::from(px * s));
    let (pw, ph) = (pix.width() as i32, pix.height() as i32);
    let data = pix.data_mut();
    let mut pen = x * s;
    let mut prev = None;
    for c in t.chars() {
        let gid = f.glyph_id(c);
        if let Some(p) = prev {
            pen += f.kern(p, gid);
        }
        let glyph = gid.with_scale_and_position(PxScale::from(px * s), ab_glyph::point(pen, baseline * s));
        pen += f.h_advance(gid);
        prev = Some(gid);
        let Some(og) = font.outline_glyph(glyph) else { continue };
        let bb = og.px_bounds();
        og.draw(|gx, gy, cov| {
            let (xx, yy) = (bb.min.x as i32 + gx as i32, bb.min.y as i32 + gy as i32);
            if xx < 0 || yy < 0 || xx >= pw || yy >= ph || (yy as f32) < clip_top {
                return;
            }
            let k = cov.min(1.0) * a;
            let o = ((yy * pw + xx) * 4) as usize;
            let inv = 1.0 - k;
            for (ch, v) in [r, g, b].into_iter().enumerate() {
                data[o + ch] = (v as f32 * k + data[o + ch] as f32 * inv) as u8;
            }
            data[o + 3] = (255.0 * k + data[o + 3] as f32 * inv) as u8;
        });
    }
    pen / s
}

struct Buf {
    fd: OwnedFd,
    buffer: wl_buffer::WlBuffer,
    busy: bool,
    size: (u32, u32),
}

struct W {
    ui: Ui,
    keys: Keys,
    surface: wl_surface::WlSurface,
    shm: wl_shm::WlShm,
    seat_done: bool,
    bufs: Vec<Buf>,
    pix: Option<Pixmap>,
    clip: Option<Mask>,
    scratch: Vec<u8>,
    configured: bool,
    frame_pending: bool,
    closed: bool,
}

impl W {
    fn size(&self) -> (u32, u32) {
        let s = self.ui.scale as f32;
        ((self.ui.w * s) as u32, (self.ui.h * s) as u32)
    }

    fn redraw(&mut self, qh: &QueueHandle<W>) {
        if !self.configured || self.ui.quit != Quit::No {
            return;
        }
        let (w, h) = self.size();
        if w == 0 || h == 0 {
            return;
        }
        if self.pix.as_ref().is_none_or(|p| (p.width(), p.height()) != (w, h)) {
            self.pix = Pixmap::new(w, h);
            let mut m = Mask::new(w, h).unwrap();
            let top = (TOP - 34.0) * self.ui.scale as f32;
            m.fill_path(&PathBuilder::from_rect(Rect::from_xywh(0.0, top, w as f32, h as f32 - top).unwrap()), FillRule::Winding, false, Transform::identity());
            self.clip = Some(m);
            self.bufs.retain(|b| b.busy);
        }
        let (Some(pix), Some(clip)) = (self.pix.as_mut(), self.clip.as_ref()) else { return };
        self.ui.draw(pix, clip);
        let i = match self.bufs.iter().position(|b| !b.busy && b.size == (w, h)) {
            Some(i) => i,
            None => {
                let len = (w * h * 4) as usize;
                let fd = rustix::fs::memfd_create("iskra-history", rustix::fs::MemfdFlags::CLOEXEC).unwrap();
                rustix::fs::ftruncate(&fd, len as u64).unwrap();
                let pool = self.shm.create_pool(fd.as_fd(), len as i32, qh, ());
                let buffer = pool.create_buffer(0, w as i32, h as i32, (w * 4) as i32, wl_shm::Format::Argb8888, qh, ());
                pool.destroy();
                self.bufs.push(Buf { fd, buffer, busy: false, size: (w, h) });
                self.bufs.len() - 1
            }
        };
        // RGBA (premultiplied) -> ARGB8888, which is B G R A in memory.
        self.scratch.clear();
        self.scratch.extend_from_slice(pix.data());
        for px in self.scratch.chunks_exact_mut(4) {
            px.swap(0, 2);
        }
        let b = &mut self.bufs[i];
        let _ = rustix::io::pwrite(&b.fd, &self.scratch, 0);
        b.busy = true;
        self.surface.set_buffer_scale(self.ui.scale);
        self.surface.attach(Some(&b.buffer), 0, 0);
        self.surface.damage_buffer(0, 0, w as i32, h as i32);
        if self.ui.animating() {
            self.surface.frame(qh, ());
            self.frame_pending = true;
        }
        self.surface.commit();
    }

    fn poke(&mut self, qh: &QueueHandle<W>) {
        if !self.frame_pending {
            self.redraw(qh);
        }
    }
}

pub fn run() {
    let list = match crate::call("history_list", json!({"limit": 400})) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("iskra-history: {e}");
            std::process::exit(1);
        }
    };
    let cards: Vec<Card> = list["entries"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|e: &Value| Card {
            id: e["id"].as_u64().unwrap_or(0),
            title: e["title"].as_str().unwrap_or_default().to_string(),
            app: app_name(e["app_id"].as_str().unwrap_or_default()),
            until: e["until"].as_u64().unwrap_or(0),
            open: e["open"].as_bool().unwrap_or(false),
            thumb: e["thumb"].as_str().map(String::from),
        })
        .collect();
    let fonts = Fonts {
        regular: font("Inter:weight=80", 420.0).or_else(|| font("sans", 400.0)).expect("no font (fc-match)"),
        bold: font("Inter:weight=180", 620.0).or_else(|| font("sans:bold", 700.0)).expect("no font (fc-match)"),
    };
    let zero = Rect::from_xywh(0.0, 0.0, 1.0, 1.0).unwrap();
    let mut ui = Ui {
        cards,
        shown: vec![],
        paused: list["paused"].as_bool().unwrap_or(false),
        query: String::new(),
        sel: 0,
        w: 0.0,
        h: 0.0,
        scale: 1,
        opened: Instant::now(),
        ring: (zero, zero, Instant::now()),
        scroll: 0.0,
        scroll_to: 0.0,
        fonts,
        thumbs: HashMap::new(),
        tz: tz_offset(),
        shift: false,
        pointer: (-1.0, -1.0),
        quit: Quit::No,
    };
    ui.filter();

    let conn = Connection::connect_to_env().expect("wayland");
    let (globals, mut queue) = registry_queue_init::<W>(&conn).expect("wayland globals");
    let qh = queue.handle();
    let compositor: wl_compositor::WlCompositor = globals.bind(&qh, 4..=6, ()).expect("wl_compositor");
    let shm: wl_shm::WlShm = globals.bind(&qh, 1..=1, ()).expect("wl_shm");
    let layers: ls::ZwlrLayerShellV1 = globals.bind(&qh, 1..=4, ()).expect("layer shell");
    let _seat: wl_seat::WlSeat = globals.bind(&qh, 1..=7, ()).expect("seat");
    let surface = compositor.create_surface(&qh, ());
    let layer = layers.get_layer_surface(&surface, None, ls::Layer::Overlay, "iskra-history".into(), &qh, ());
    layer.set_anchor(lsurf::Anchor::Top | lsurf::Anchor::Bottom | lsurf::Anchor::Left | lsurf::Anchor::Right);
    layer.set_exclusive_zone(-1);
    layer.set_keyboard_interactivity(lsurf::KeyboardInteractivity::Exclusive);
    surface.commit();
    let mut w = W { ui, keys: Keys::default(), surface, shm, seat_done: false, bufs: vec![], pix: None, clip: None, scratch: vec![], configured: false, frame_pending: false, closed: false };
    while w.ui.quit == Quit::No && !w.closed {
        if queue.blocking_dispatch(&mut w).is_err() {
            break;
        }
    }
    layer.destroy();
    w.surface.destroy();
    let _ = queue.roundtrip(&mut w);
    if let Quit::Restore(id) = w.ui.quit {
        if let Err(e) = crate::call("history_restore", json!({"id": id})) {
            eprintln!("iskra-history: {e}");
        }
    }
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for W {
    fn event(_: &mut Self, _: &wl_registry::WlRegistry, _: wl_registry::Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<Self>) {}
}

delegate_noop!(W: wl_compositor::WlCompositor);
delegate_noop!(W: wl_shm_pool::WlShmPool);
delegate_noop!(W: ignore wl_shm::WlShm);
delegate_noop!(W: ls::ZwlrLayerShellV1);

impl Dispatch<wl_buffer::WlBuffer, ()> for W {
    fn event(w: &mut Self, b: &wl_buffer::WlBuffer, e: wl_buffer::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let wl_buffer::Event::Release = e {
            if let Some(buf) = w.bufs.iter_mut().find(|x| &x.buffer == b) {
                buf.busy = false;
            }
        }
    }
}

impl Dispatch<wl_surface::WlSurface, ()> for W {
    fn event(w: &mut Self, _: &wl_surface::WlSurface, e: wl_surface::Event, _: &(), _: &Connection, qh: &QueueHandle<Self>) {
        if let wl_surface::Event::PreferredBufferScale { factor } = e {
            if factor != w.ui.scale && factor > 0 {
                w.ui.scale = factor;
                w.ui.thumbs.clear();
                w.poke(qh);
            }
        }
    }
}

impl Dispatch<wl_callback::WlCallback, ()> for W {
    fn event(w: &mut Self, _: &wl_callback::WlCallback, e: wl_callback::Event, _: &(), _: &Connection, qh: &QueueHandle<Self>) {
        if let wl_callback::Event::Done { .. } = e {
            w.frame_pending = false;
            w.redraw(qh);
        }
    }
}

impl Dispatch<lsurf::ZwlrLayerSurfaceV1, ()> for W {
    fn event(w: &mut Self, l: &lsurf::ZwlrLayerSurfaceV1, e: lsurf::Event, _: &(), _: &Connection, qh: &QueueHandle<Self>) {
        match e {
            lsurf::Event::Configure { serial, width, height } => {
                l.ack_configure(serial);
                w.ui.w = width as f32;
                w.ui.h = height as f32;
                w.configured = true;
                if w.ui.shown.len() > 1 && w.ui.sel == 0 {
                    w.ui.sel = 1; // the window before this one, as Alt+Tab would
                }
                w.ui.snap_ring();
                w.redraw(qh);
            }
            lsurf::Event::Closed => w.closed = true,
            _ => {}
        }
    }
}

impl Dispatch<wl_seat::WlSeat, ()> for W {
    fn event(w: &mut Self, seat: &wl_seat::WlSeat, e: wl_seat::Event, _: &(), _: &Connection, qh: &QueueHandle<Self>) {
        if let wl_seat::Event::Capabilities { capabilities: WEnum::Value(c) } = e {
            if !w.seat_done {
                w.seat_done = true;
                if c.contains(wl_seat::Capability::Keyboard) {
                    seat.get_keyboard(qh, ());
                }
                if c.contains(wl_seat::Capability::Pointer) {
                    seat.get_pointer(qh, ());
                }
            }
        }
    }
}

impl Dispatch<wl_keyboard::WlKeyboard, ()> for W {
    fn event(w: &mut Self, _: &wl_keyboard::WlKeyboard, e: wl_keyboard::Event, _: &(), _: &Connection, qh: &QueueHandle<Self>) {
        match e {
            wl_keyboard::Event::Keymap { fd, size, .. } => {
                // pread: the fd's offset is shared with the compositor, which may have left it at the end.
                let mut buf = vec![0u8; size as usize];
                let n = rustix::io::pread(&fd, &mut buf, 0).unwrap_or(0);
                let text = String::from_utf8_lossy(&buf[..n]).into_owned();
                w.keys = Keys::parse(&text);
            }
            wl_keyboard::Event::Key { key, state: WEnum::Value(wl_keyboard::KeyState::Pressed), .. } => {
                let (name, ch) = w.keys.get(key, w.ui.shift);
                w.ui.key(&name, ch);
                w.poke(qh);
            }
            wl_keyboard::Event::Modifiers { mods_depressed, .. } => w.ui.shift = mods_depressed & 1 != 0,
            _ => {}
        }
    }
}

impl Dispatch<wl_pointer::WlPointer, ()> for W {
    fn event(w: &mut Self, _: &wl_pointer::WlPointer, e: wl_pointer::Event, _: &(), _: &Connection, qh: &QueueHandle<Self>) {
        match e {
            wl_pointer::Event::Enter { surface_x, surface_y, .. } | wl_pointer::Event::Motion { surface_x, surface_y, .. } => {
                w.ui.pointer = (surface_x as f32, surface_y as f32);
                w.poke(qh);
            }
            wl_pointer::Event::Button { button: 0x110, state: WEnum::Value(wl_pointer::ButtonState::Pressed), .. } => w.ui.click(),
            wl_pointer::Event::Axis { axis: WEnum::Value(wl_pointer::Axis::VerticalScroll), value, .. } => {
                let bottom = w.ui.layout(crate::now()).iter().map(|i| match i {
                    Item::Card(_, r) => r.bottom(),
                    Item::Head(_, y) => *y,
                }).fold(0.0, f32::max);
                w.ui.scroll_to = (w.ui.scroll_to + value as f32 * 2.0).clamp(0.0, (bottom - w.ui.h + 60.0).max(0.0));
                w.poke(qh);
            }
            _ => {}
        }
    }
}

/// The compositor's XKB keymap, read just enough to know what each key is: the keysym names of
/// its first two levels in group 1. (Pure Rust; libxkbcommon would also do modifiers and groups.)
#[derive(Default)]
struct Keys {
    syms: HashMap<u32, [String; 2]>,
    names: HashMap<&'static str, u32>,
}

impl Keys {
    fn parse(text: &str) -> Keys {
        let mut codes = HashMap::new();
        let (kc, sy) = (text.find("xkb_keycodes"), text.find("xkb_symbols"));
        if let Some(kc) = kc {
            for line in text[kc..].lines().take_while(|l| !l.trim_start().starts_with("};")) {
                let l = line.trim();
                if let (Some(rest), Some((_, num))) = (l.strip_prefix('<'), l.split_once('=')) {
                    if let (Some(n), Ok(v)) = (rest.split('>').next(), num.trim().trim_end_matches(';').trim().parse::<u32>()) {
                        codes.insert(n.to_string(), v);
                    }
                }
            }
        }
        let mut syms = HashMap::new();
        if let Some(sy) = sy {
            for key in text[sy..].split("key <").skip(1) {
                let Some((name, rest)) = key.split_once('>') else { continue };
                let Some(code) = codes.get(name) else { continue };
                let Some(list) = rest.split_once('[').and_then(|(_, r)| r.split_once(']')).map(|(l, _)| l) else { continue };
                let mut it = list.split(',').map(|s| s.trim().to_string());
                let l1 = it.next().unwrap_or_default();
                let l2 = it.next().unwrap_or_else(|| l1.clone());
                syms.insert(code.saturating_sub(8), [l1, l2]);
            }
        }
        let names = (0..=0xffffu32).filter_map(|r| Some((xkeysym::Keysym::new(r).name()?.trim_start_matches("XK_"), r))).collect();
        Keys { syms, names }
    }

    /// (keysym name, character) of an evdev key code.
    fn get(&self, code: u32, shift: bool) -> (String, Option<char>) {
        let Some(s) = self.syms.get(&code) else { return us_key(code, shift) };
        let name = &s[shift as usize];
        let hex = |p: &str| name.strip_prefix(p).filter(|h| h.len() > 1).and_then(|h| u32::from_str_radix(h, 16).ok());
        let raw = hex("0x").or_else(|| hex("U").map(|u| 0x0100_0000 + u)).or_else(|| self.names.get(name.as_str()).copied());
        let ch = raw.and_then(|r| xkeysym::Keysym::new(r).key_char()).or_else(|| (name.chars().count() == 1).then(|| name.chars().next().unwrap()));
        // Keymaps may name keysyms by number (iskra-agent's does: 0xff1b is Escape).
        let canon = raw.and_then(|r| xkeysym::Keysym::new(r).name()).map(|n| n.trim_start_matches("XK_").to_string());
        (canon.unwrap_or_else(|| name.clone()), ch)
    }
}

/// Without a keymap: a US layout by evdev code.
fn us_key(code: u32, shift: bool) -> (String, Option<char>) {
    let named = match code {
        1 => "Escape", 14 => "BackSpace", 15 => "Tab", 28 => "Return", 96 => "KP_Enter", 102 => "Home", 103 => "Up",
        105 => "Left", 106 => "Right", 107 => "End", 108 => "Down", 111 => "Delete",
        _ => "",
    };
    if !named.is_empty() {
        return (named.into(), None);
    }
    let ch = match code {
        16..=25 => "qwertyuiop".chars().nth(code as usize - 16),
        30..=38 => "asdfghjkl".chars().nth(code as usize - 30),
        44..=50 => "zxcvbnm".chars().nth(code as usize - 44),
        2..=11 => "1234567890".chars().nth(code as usize - 2),
        57 => Some(' '),
        12 => Some('-'),
        52 => Some('.'),
        53 => Some('/'),
        _ => None,
    };
    (String::new(), ch.map(|c| if shift { c.to_ascii_uppercase() } else { c }))
}
