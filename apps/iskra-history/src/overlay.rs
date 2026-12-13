//! The timeline: a full-screen layer-shell overlay, drawn in software (tiny-skia, ab_glyph) into
//! shared memory, in the Iskra design (DESIGN.md). On the left: search, a scrubber across today
//! coloured by activity, and thumbnail cards grouped by time (arrows/Enter/Delete/Esc, a
//! selection ring that glides between cards). On the right: the selected moment with Restore
//! all, Restore one and Summarize this session; Recently closed; and Pause / Delete this hour.

use crate::i18n::{self, tr, trf};
use std::collections::HashMap;
use std::sync::mpsc;
use std::os::fd::{AsFd, OwnedFd};
use std::time::Instant;

use ab_glyph::{Font, FontVec, PxScale, ScaleFont, VariableFont};
use serde_json::{json, Value};
use tiny_skia::{Color, FillRule, FilterQuality, Mask, Paint, Path, PathBuilder, Pattern, Pixmap, Rect, SpreadMode, Stroke, Transform};
use wayland_client::protocol::{wl_buffer, wl_callback, wl_compositor, wl_keyboard, wl_pointer, wl_registry, wl_seat, wl_shm, wl_shm_pool, wl_surface};
use wayland_client::{delegate_noop, globals::{registry_queue_init, GlobalListContents}, Connection, Dispatch, QueueHandle, WEnum};
use wayland_protocols_wlr::layer_shell::v1::client::{zwlr_layer_shell_v1 as ls, zwlr_layer_surface_v1 as lsurf};

// Layout, in logical pixels.
const CW: f32 = 248.0; // card width
const TH: f32 = 150.0; // thumbnail height
const CH: f32 = TH + 62.0;
const GAP: f32 = 16.0;
const HEAD: f32 = 40.0;
const PAD: f32 = 56.0; // full-screen views: 56 at the sides, 40 at the top (DESIGN.md §5)
const SIDE: f32 = 340.0; // the right column
const TOP: f32 = 212.0; // where the cards start, under the search and the day scrubber

// DESIGN.md §2.
type Rgb = (u8, u8, u8);
const EMBER: Rgb = (255, 122, 47);
const BG: Rgb = (16, 18, 22);
const SURFACE_1: Rgb = (26, 29, 35);
const SURFACE_3: Rgb = (34, 37, 45);
const LINE: Rgb = (44, 48, 57);
const LINE_STRONG: Rgb = (58, 62, 72);
const TEXT_1: Rgb = (236, 237, 239);
const TEXT_2: Rgb = (201, 204, 211);
const TEXT_3: Rgb = (163, 167, 176);
const TEXT_4: Rgb = (138, 143, 153);
const WRITING: Rgb = (140, 107, 255);
const RESEARCH: Rgb = (61, 201, 160);
const MEDIA: Rgb = (232, 162, 61);

/// The activity colour of a category from history::category.
fn activity(category: &str) -> Rgb {
    match category {
        "writing" => WRITING,
        "media" => MEDIA,
        _ => RESEARCH,
    }
}

/// What a click on the side column or the scrubber does.
#[derive(Clone, Copy)]
enum Act {
    RestoreAll,
    RestoreOne,
    Summarize,
    Reopen(u64),
    Pause,
    DeleteHour,
    /// The scrubber, from this time (ms) over its width, 24 hours.
    Scrub(u64),
}

struct Card {
    id: u64,
    title: String,
    app: String,
    time: u64,
    until: u64,
    color: Rgb,
    open: bool,
    thumb: Option<String>,
    /// Its moment (history::moments): same kind of work, no 10-minute gap.
    moment: Option<u64>,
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
    RestoreAll(Vec<u64>),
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
    /// Where the side column's buttons and the scrubber were drawn last.
    buttons: Vec<(Rect, Act)>,
    /// The AI's summary of the selected session, and the answer still on its way.
    summary: Option<String>,
    summarizing: Option<mpsc::Receiver<String>>,
    /// Closed windows, newest first, one per app and title (history::closed).
    closed: Vec<u64>,
    /// The older cards, loaded in the background once the newest page is on screen.
    later: Option<mpsc::Receiver<Vec<Card>>>,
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
/// Where `fc-match` found a font: "file\tindex". Asked once and remembered in the user's cache,
/// because starting fc-match (it reads the font cache) took seconds on a slow machine.
fn font_file(pattern: &str) -> Option<String> {
    let cache = std::env::var_os("XDG_CACHE_HOME").map(std::path::PathBuf::from).or_else(|| std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join(".cache")))?.join("iskra/history-fonts");
    let known = std::fs::read_to_string(&cache).unwrap_or_default();
    let hit = known.lines().find_map(|l| l.strip_prefix(pattern)?.strip_prefix('\t')).filter(|l| l.split('\t').next().is_some_and(|f| std::path::Path::new(f).exists()));
    if let Some(hit) = hit {
        return Some(hit.to_string());
    }
    let out = std::process::Command::new("fc-match").args(["-f", "%{file}\t%{index}", pattern]).output().ok()?;
    let found = String::from_utf8_lossy(&out.stdout).into_owned();
    if let Some(dir) = cache.parent() {
        let _ = std::fs::create_dir_all(dir);
        let kept: String = known.lines().filter(|l| !l.starts_with(&format!("{pattern}\t"))).map(|l| format!("{l}\n")).collect();
        let _ = std::fs::write(&cache, format!("{kept}{pattern}\t{found}\n"));
    }
    Some(found)
}

fn font(pattern: &str, weight: f32) -> Option<FontVec> {
    let s = font_file(pattern)?;
    let (file, index) = s.split_once('\t')?;
    let mut f = FontVec::try_from_vec_and_index(std::fs::read(file).ok()?, index.trim().parse().unwrap_or(0)).ok()?;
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
        return tr("Just now").into();
    }
    if age < 3600 {
        let m = age / 60;
        return if i18n::polish() { format!("{m} min temu") } else { format!("{m} minute{} ago", if m == 1 { "" } else { "s" }) };
    }
    let local = |ms: u64| ms as i64 / 1000 + tz;
    let (t, n) = (local(t_ms), local(now_ms));
    let (day, nday) = (t.div_euclid(86_400), n.div_euclid(86_400));
    let hm = format!("{}:{:02}", t.rem_euclid(86_400) / 3600, t.rem_euclid(3600) / 60);
    match nday - day {
        0 => trf("Today {}", &[&hm]),
        1 => trf("Yesterday {}", &[&hm]),
        _ => {
            let (_, m, d) = civil(day);
            let mon = [tr("Jan"), tr("Feb"), tr("Mar"), tr("Apr"), tr("May"), tr("Jun"), tr("Jul"), tr("Aug"), tr("Sep"), tr("Oct"), tr("Nov"), tr("Dec")][m as usize - 1];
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
        self.refilter();
        self.sel = 0;
        self.scroll_to = 0.0;
    }

    /// The cards that match the query, keeping the selection and scroll where they are.
    fn refilter(&mut self) {
        let q = self.query.to_lowercase();
        self.shown = (0..self.cards.len())
            .filter(|&i| q.is_empty() || self.cards[i].title.to_lowercase().contains(&q) || self.cards[i].app.to_lowercase().contains(&q))
            .collect();
    }

    /// The width left of the side column.
    fn main_w(&self) -> f32 {
        self.w - 2.0 * PAD - SIDE - 24.0
    }

    fn cols(&self) -> usize {
        (((self.main_w() + GAP) / (CW + GAP)) as usize).clamp(1, 6)
    }

    /// The selected card, if any is shown.
    fn current(&self) -> Option<&Card> {
        self.shown.get(self.sel).map(|&i| &self.cards[i])
    }

    /// The selected card's session: the shown cards of its moment.
    fn session(&self) -> Vec<u64> {
        let Some(c) = self.current() else { return vec![] };
        self.shown.iter().map(|&i| &self.cards[i]).filter(|o| o.id == c.id || (c.moment.is_some() && o.moment == c.moment)).map(|o| o.id).collect()
    }

    fn act(&mut self, act: Act) {
        match act {
            Act::RestoreAll => self.quit = Quit::RestoreAll(self.session()),
            Act::RestoreOne => {
                if let Some(c) = self.current() {
                    self.quit = Quit::Restore(c.id);
                }
            }
            Act::Reopen(id) => self.quit = Quit::Restore(id),
            Act::Summarize => {
                let ids = self.session();
                let titles: Vec<String> =
                    self.cards.iter().filter(|c| ids.contains(&c.id)).map(|c| format!("{} ({})", c.title, c.app)).collect();
                let mut prompt = format!(
                    "In two or three short sentences, say what I was doing in this work session, from its windows: {}",
                    titles.join("; ")
                );
                if i18n::polish() {
                    prompt += ". Answer in Polish.";
                }
                let (tx, rx) = mpsc::channel();
                std::thread::spawn(move || {
                    let _ = tx.send(crate::ask_ai(&prompt).unwrap_or_else(|e| e));
                });
                self.summary = Some(tr("Summarizing…").into());
                self.summarizing = Some(rx);
            }
            Act::Pause => {
                if let Ok(v) = crate::call("history_pause", json!({"on": !self.paused})) {
                    self.paused = v["paused"].as_bool().unwrap_or(!self.paused);
                }
            }
            Act::DeleteHour => {
                let since = crate::now().saturating_sub(3_600_000);
                let gone = crate::call("history_delete", json!({"from": since})).unwrap_or_default();
                let gone: Vec<u64> = gone["deleted"].as_array().into_iter().flatten().filter_map(Value::as_u64).collect();
                self.cards.retain(|c| !gone.contains(&c.id));
                self.closed.retain(|id| !gone.contains(id));
                self.filter();
                self.snap_ring();
            }
            Act::Scrub(from) => {
                let Some(r) = self.buttons.iter().find_map(|(r, a)| matches!(a, Act::Scrub(_)).then_some(*r)) else { return };
                let t = from + ((self.pointer.0 - r.x()) / r.width() * 86_400_000.0).max(0.0) as u64;
                let nearest = (0..self.shown.len()).min_by_key(|&n| {
                    let c = &self.cards[self.shown[n]];
                    if (c.time..=c.until.max(c.time)).contains(&t) { 0 } else { c.until.abs_diff(t).min(c.time.abs_diff(t)) }
                });
                if let Some(n) = nearest {
                    self.select(n);
                }
            }
        }
    }

    /// Headers and cards, newest first. A group starts when an entry is 15 minutes older than
    /// the group's first one, or on another day.
    fn layout(&self, now: u64) -> Vec<Item> {
        let cols = self.cols();
        let x0 = PAD;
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
        if let Some(act) = self.buttons.iter().find(|(r, _)| inside(r, self.pointer.0, self.pointer.1)).map(|(_, a)| *a) {
            return self.act(act);
        }
        if self.pointer.0 > PAD + self.main_w() + 12.0 {
            return; // the side column, between its buttons
        }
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
        self.summarizing.is_some() || self.opened.elapsed().as_secs_f32() < 0.2 || self.ring.2.elapsed().as_secs_f32() < 0.16 || (self.scroll - self.scroll_to).abs() > 0.5
    }

    fn thumb(&mut self, id: u64, path: &Option<String>, s: f32) -> Option<&Pixmap> {
        self.thumbs
            .entry(id)
            .or_insert_with(|| {
                let src = crate::capture::load(path.as_ref()?)?;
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
        let mut more = false;
        while let Some(older) = self.later.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.cards.extend(older);
            more = true;
        }
        if more {
            self.refilter();
        }
        let s = self.scale as f32;
        let ts = Transform::from_scale(s, s);
        let now = crate::now();
        let a = ease(self.opened.elapsed().as_secs_f32() / 0.18);
        let rise = (1.0 - a) * 18.0;
        self.scroll = lerp(self.scroll, self.scroll_to, 0.35);
        if (self.scroll - self.scroll_to).abs() < 0.5 {
            self.scroll = self.scroll_to;
        }
        if let Some(answer) = self.summarizing.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.summary = Some(answer);
            self.summarizing = None;
        }
        pix.fill(Color::TRANSPARENT);
        pix.fill_rect(Rect::from_xywh(0.0, 0.0, self.w, self.h).unwrap(), &paint(BG.0, BG.1, BG.2, 0.97 * a), ts, None);
        self.buttons.clear();
        let col = |c: Rgb, k: f32| (c.0, c.1, c.2, k * a);
        let main_w = self.main_w();

        // The title and the search field.
        text(pix, &self.fonts.bold, 28.0, tr("History"), PAD, 40.0 + 30.0 + rise, col(TEXT_1, 1.0), 300.0, s, 0.0);
        let sw = (main_w - 200.0).min(460.0);
        let sr = Rect::from_xywh(PAD + main_w - sw, 40.0 + rise, sw, 44.0).unwrap();
        pix.fill_path(&rrect(sr, 14.0), &paint(SURFACE_3.0, SURFACE_3.1, SURFACE_3.2, a), FillRule::Winding, ts, None);
        let edge = if self.query.is_empty() { LINE } else { EMBER };
        pix.stroke_path(&rrect(sr, 14.0), &paint(edge.0, edge.1, edge.2, a), &Stroke { width: 1.0, ..Default::default() }, ts, None);
        let (label, tone) = if self.query.is_empty() { (tr("Search your history").to_string(), TEXT_3) } else { (self.query.clone(), TEXT_1) };
        let tx = sr.x() + 16.0;
        let end = text(pix, &self.fonts.regular, 14.0, &label, tx, sr.y() + 27.0, col(tone, 1.0), sw - 32.0, s, 0.0);
        let cx = if self.query.is_empty() { tx } else { end + 2.0 };
        pix.fill_rect(Rect::from_xywh(cx, sr.y() + 13.0, 1.5, 18.0).unwrap(), &paint(EMBER.0, EMBER.1, EMBER.2, a), ts, None);

        // The day scrubber: today's 24 hours, each window a segment in its activity's colour.
        let day_start = {
            let local = crate::now() as i64 / 1000 + self.tz;
            ((local.div_euclid(86_400) * 86_400 - self.tz) * 1000) as u64
        };
        let br = Rect::from_xywh(PAD, 112.0 + rise, main_w, 28.0).unwrap();
        pix.fill_path(&rrect(br, 8.0), &paint(SURFACE_1.0, SURFACE_1.1, SURFACE_1.2, a), FillRule::Winding, ts, None);
        pix.stroke_path(&rrect(br, 8.0), &paint(LINE.0, LINE.1, LINE.2, a), &Stroke { width: 1.0, ..Default::default() }, ts, None);
        let x_of = |t: u64| br.x() + (t.saturating_sub(day_start) as f32 / 86_400_000.0).min(1.0) * br.width();
        let sel_id = self.current().map(|c| c.id);
        for c in &self.cards {
            if c.until < day_start {
                continue;
            }
            let (x0, x1) = (x_of(c.time.max(day_start)), x_of(c.until));
            let seg = Rect::from_xywh(x0, br.y() + 6.0, (x1 - x0).max(3.0), br.height() - 12.0).unwrap();
            pix.fill_path(&rrect(seg, 3.0), &paint(c.color.0, c.color.1, c.color.2, a), FillRule::Winding, ts, None);
            if Some(c.id) == sel_id {
                let ring = Rect::from_xywh(seg.x() - 2.0, br.y() + 2.0, seg.width() + 4.0, br.height() - 4.0).unwrap();
                pix.stroke_path(&rrect(ring, 5.0), &paint(EMBER.0, EMBER.1, EMBER.2, a), &Stroke { width: 2.0, ..Default::default() }, ts, None);
            }
        }
        for h in (0..=24).step_by(3) {
            let label = format!("{h}:00");
            let lw = measure(&self.fonts.regular, 12.0, &label);
            let x = (br.x() + br.width() * h as f32 / 24.0 - lw / 2.0).clamp(br.x(), br.right() - lw);
            text(pix, &self.fonts.regular, 12.0, &label, x, br.bottom() + 18.0, col(TEXT_4, 1.0), 60.0, s, 0.0);
        }
        let mut lx = br.right();
        for (name, c) in [(tr("Media"), MEDIA), (tr("Research"), RESEARCH), (tr("Writing"), WRITING)] {
            lx -= measure(&self.fonts.regular, 12.0, name) + 22.0;
            pix.fill_path(&rrect(Rect::from_xywh(lx, br.y() - 16.0, 8.0, 8.0).unwrap(), 4.0), &paint(c.0, c.1, c.2, a), FillRule::Winding, ts, None);
            text(pix, &self.fonts.regular, 12.0, name, lx + 12.0, br.y() - 8.0, col(TEXT_3, 1.0), 100.0, s, 0.0);
        }
        text(pix, &self.fonts.bold, 14.0, tr("Today"), PAD, br.y() - 8.0, col(TEXT_2, 1.0), 100.0, s, 0.0);
        self.buttons.push((br, Act::Scrub(day_start)));

        self.side(pix, a, rise, ts);

        if self.shown.is_empty() {
            let msg = if self.cards.is_empty() { tr("Nothing here yet: the windows you use will show up here.") } else { tr("No match") };
            text(pix, &self.fonts.regular, 16.0, msg, PAD, TOP + 40.0, col(TEXT_3, 1.0), main_w, s, 0.0);
            return;
        }

        let off = rise - self.scroll;
        let tsy = Transform::from_translate(0.0, off).post_scale(s, s);
        let clip_top = (TOP - 34.0) * s;
        for item in self.layout(now) {
            match item {
                Item::Head(label, y) => {
                    if y + off > TOP - 40.0 && y + off < self.h {
                        text(pix, &self.fonts.bold, 15.0, &label, self.card_x0(), y + off + 20.0, (TEXT_2.0, TEXT_2.1, TEXT_2.2, a), self.main_w(), s, clip_top);
                    }
                }
                Item::Card(n, r) => {
                    if r.bottom() + off < TOP - 40.0 || r.y() + off > self.h {
                        continue;
                    }
                    let i = self.shown[n];
                    let (id, thumb_path) = (self.cards[i].id, self.cards[i].thumb.clone());
                    // A soft shadow, the card, its thumbnail (or the app's initial), the words.
                    let hover = inside(&r, self.pointer.0, self.pointer.1 - off);
                    let edge = if hover { LINE_STRONG } else { LINE };
                    pix.fill_path(&rrect(r, 14.0), &paint(SURFACE_3.0, SURFACE_3.1, SURFACE_3.2, a), FillRule::Winding, tsy, Some(clip));
                    pix.stroke_path(&rrect(r, 14.0), &paint(edge.0, edge.1, edge.2, a), &Stroke { width: 1.0, ..Default::default() }, tsy, Some(clip));
                    let shot = Rect::from_xywh(r.x() + 8.0, r.y() + 8.0, CW - 16.0, TH - 8.0).unwrap();
                    let initial = self.cards[i].app.chars().next().unwrap_or('?').to_string();
                    match self.thumb(id, &thumb_path, s).cloned() {
                        Some(t) => {
                            let mut p = Paint::default();
                            p.anti_alias = true;
                            p.shader = Pattern::new(t.as_ref(), SpreadMode::Pad, FilterQuality::Nearest, a,
                                Transform::from_translate((shot.x() * s).round(), ((shot.y() + off) * s).round()));
                            pix.fill_path(&rrect(shot, 8.0), &p, FillRule::Winding, tsy, Some(clip));
                        }
                        None => {
                            // No picture: the activity colour, quietly, under the app's initial.
                            let c = self.cards[i].color;
                            pix.fill_path(&rrect(shot, 8.0), &paint(SURFACE_1.0, SURFACE_1.1, SURFACE_1.2, a), FillRule::Winding, tsy, Some(clip));
                            pix.fill_path(&rrect(shot, 8.0), &paint(c.0, c.1, c.2, 0.18 * a), FillRule::Winding, tsy, Some(clip));
                            let iw = measure(&self.fonts.bold, 54.0, &initial);
                            text(pix, &self.fonts.bold, 54.0, &initial, shot.x() + (shot.width() - iw) / 2.0, shot.y() + off + shot.height() / 2.0 + 20.0,
                                (TEXT_2.0, TEXT_2.1, TEXT_2.2, a), CW, s, clip_top);
                        }
                    }
                    let c = &self.cards[i];
                    if !c.open {
                        let bw = measure(&self.fonts.bold, 12.0, tr("closed")) + 16.0;
                        let br = Rect::from_xywh(shot.right() - bw - 8.0, shot.y() + 8.0, bw, 20.0).unwrap();
                        pix.fill_path(&rrect(br, 10.0), &paint(BG.0, BG.1, BG.2, 0.8 * a), FillRule::Winding, tsy, Some(clip));
                        text(pix, &self.fonts.bold, 12.0, tr("closed"), br.x() + 8.0, br.y() + off + 14.0, (TEXT_2.0, TEXT_2.1, TEXT_2.2, a), bw, s, clip_top);
                    }
                    let title = if c.title.is_empty() { c.app.clone() } else { c.title.clone() };
                    let sub = format!("{}  ·  {}", c.app, when(c.until, now, self.tz));
                    text(pix, &self.fonts.bold, 14.0, &title, r.x() + 14.0, r.y() + off + TH + 25.0, (TEXT_1.0, TEXT_1.1, TEXT_1.2, a), CW - 28.0, s, clip_top);
                    text(pix, &self.fonts.regular, 12.0, &sub, r.x() + 14.0, r.y() + off + TH + 45.0, (TEXT_3.0, TEXT_3.1, TEXT_3.2, a), CW - 28.0, s, clip_top);
                }
            }
        }
        // The selection ring, gliding from the last card to this one.
        let t = ease(self.ring.2.elapsed().as_secs_f32() / 0.14);
        let ring = self.ring_rect(t);
        // The ember focus ring: 2 px, 2 px out (DESIGN.md §7).
        let rr = Rect::from_xywh(ring.x() - 3.0, ring.y() - 3.0, ring.width() + 6.0, ring.height() + 6.0).unwrap();
        pix.stroke_path(&rrect(rr, 17.0), &paint(EMBER.0, EMBER.1, EMBER.2, a), &Stroke { width: 2.0, ..Default::default() }, tsy, Some(clip));
    }

    /// A button in the side column: `kind` 0 primary (ember), 1 secondary, 2 AI, 3 destructive.
    #[allow(clippy::too_many_arguments)]
    fn button(&mut self, pix: &mut Pixmap, r: Rect, label: &str, kind: u8, act: Act, a: f32, ts: Transform) {
        let hover = inside(&r, self.pointer.0, self.pointer.1);
        let (fill, edge, tone): (Option<Rgb>, Option<Rgb>, Rgb) = match kind {
            0 => (Some(EMBER), None, (26, 15, 8)),
            1 => (Some(SURFACE_3), Some(if hover { TEXT_4 } else { LINE_STRONG }), TEXT_1),
            2 => (Some(if hover { (58, 42, 32) } else { (46, 33, 26) }), Some((90, 58, 39)), (255, 210, 179)),
            _ => (hover.then_some(SURFACE_3), Some(LINE), (255, 180, 168)),
        };
        if let Some(f) = fill {
            pix.fill_path(&rrect(r, 12.0), &paint(f.0, f.1, f.2, a), FillRule::Winding, ts, None);
        }
        if let Some(e) = edge {
            pix.stroke_path(&rrect(r, 12.0), &paint(e.0, e.1, e.2, a), &Stroke { width: 1.0, ..Default::default() }, ts, None);
        }
        let font = if kind == 0 { &self.fonts.bold } else { &self.fonts.regular };
        let lw = measure(font, 13.0, label).min(r.width() - 16.0);
        text(pix, font, 13.0, label, r.x() + (r.width() - lw) / 2.0, r.y() + r.height() / 2.0 + 5.0, (tone.0, tone.1, tone.2, a), r.width() - 16.0, self.scale as f32, 0.0);
        self.buttons.push((r, act));
    }

    /// The right column: this moment, recently closed, privacy.
    fn side(&mut self, pix: &mut Pixmap, a: f32, rise: f32, ts: Transform) {
        let s = self.scale as f32;
        let x = self.w - PAD - SIDE;
        let inner = SIDE - 32.0;
        let section = |pix: &mut Pixmap, y: f32, h: f32| {
            let r = Rect::from_xywh(x, y, SIDE, h).unwrap();
            pix.fill_path(&rrect(r, 18.0), &paint(SURFACE_1.0, SURFACE_1.1, SURFACE_1.2, a), FillRule::Winding, ts, None);
            pix.stroke_path(&rrect(r, 18.0), &paint(LINE.0, LINE.1, LINE.2, a), &Stroke { width: 1.0, ..Default::default() }, ts, None);
        };
        let tone = |c: Rgb| (c.0, c.1, c.2, a);

        // This moment.
        let mut y = 40.0 + rise;
        let moment_h = 380.0;
        section(pix, y, moment_h);
        text(pix, &self.fonts.bold, 16.0, tr("This moment"), x + 16.0, y + 30.0, tone(TEXT_1), inner, s, 0.0);
        let pic = Rect::from_xywh(x + 16.0, y + 44.0, inner, 120.0).unwrap();
        pix.fill_path(&rrect(pic, 8.0), &paint(SURFACE_3.0, SURFACE_3.1, SURFACE_3.2, a), FillRule::Winding, ts, None);
        if let Some(sum) = self.summary.clone() {
            // The AI's answer, in the ember tint, where the picture was.
            pix.fill_path(&rrect(pic, 8.0), &paint(46, 33, 26, a), FillRule::Winding, ts, None);
            for (n, line) in wrap(&self.fonts.regular, 12.0, &sum, inner - 20.0).iter().take(6).enumerate() {
                text(pix, &self.fonts.regular, 12.0, line, pic.x() + 10.0, pic.y() + 20.0 + n as f32 * 17.0, tone((255, 210, 179)), inner - 20.0, s, 0.0);
            }
        } else if let Some((id, path)) = self.current().map(|c| (c.id, c.thumb.clone())) {
            if let Some(t) = self.thumb(id, &path, s).cloned() {
                // The card's thumbnail, scaled into the preview.
                let k = (pic.width() * s / t.width() as f32).max(pic.height() * s / t.height() as f32);
                let mut p = Paint::default();
                p.anti_alias = true;
                p.shader = Pattern::new(t.as_ref(), SpreadMode::Pad, FilterQuality::Bilinear, a,
                    Transform::from_row(k, 0.0, 0.0, k, pic.x() * s, pic.y() * s));
                pix.fill_path(&rrect(pic, 8.0), &p, FillRule::Winding, ts, None);
            }
        }
        if let Some(c) = self.current() {
            let (title, state) = (c.title.clone(), format!("{}  ·  {}{}", c.app, when(c.until, crate::now(), self.tz), if c.open { tr("  ·  open") } else { "" }));
            text(pix, &self.fonts.bold, 14.0, &title, x + 16.0, pic.bottom() + 24.0, tone(TEXT_1), inner, s, 0.0);
            text(pix, &self.fonts.regular, 12.0, &state, x + 16.0, pic.bottom() + 42.0, tone(TEXT_3), inner, s, 0.0);
            let n = self.session().len();
            let all = if n > 1 { trf("Restore all ({})", &[&n.to_string()]) } else { tr("Restore all").into() };
            y = pic.bottom() + 58.0;
            self.button(pix, Rect::from_xywh(x + 16.0, y, inner, 44.0).unwrap(), &all, 0, Act::RestoreAll, a, ts);
            self.button(pix, Rect::from_xywh(x + 16.0, y + 52.0, inner, 40.0).unwrap(), tr("Restore one"), 1, Act::RestoreOne, a, ts);
            let ai = if self.summarizing.is_some() { tr("Summarizing…") } else { tr("Summarize this session") };
            self.button(pix, Rect::from_xywh(x + 16.0, y + 100.0, inner, 40.0).unwrap(), ai, 2, Act::Summarize, a, ts);
        }

        // Recently closed.
        y = 40.0 + rise + moment_h + 16.0;
        let closed: Vec<(u64, String, u64)> =
            self.closed.iter().filter_map(|id| self.cards.iter().find(|c| c.id == *id)).take(3).map(|c| (c.id, c.title.clone(), c.until)).collect();
        let closed_h = 56.0 + closed.len().max(1) as f32 * 44.0;
        section(pix, y, closed_h);
        text(pix, &self.fonts.bold, 14.0, tr("Recently closed"), x + 16.0, y + 28.0, tone(TEXT_2), inner, s, 0.0);
        let kbd = "Super+Shift+T";
        let kw = measure(&self.fonts.regular, 12.0, kbd) + 12.0;
        let kr = Rect::from_xywh(x + SIDE - 16.0 - kw, y + 12.0, kw, 22.0).unwrap();
        pix.stroke_path(&rrect(kr, 6.0), &paint(LINE_STRONG.0, LINE_STRONG.1, LINE_STRONG.2, a), &Stroke { width: 1.0, ..Default::default() }, ts, None);
        text(pix, &self.fonts.regular, 12.0, kbd, kr.x() + 6.0, kr.y() + 15.0, tone(TEXT_2), kw, s, 0.0);
        if closed.is_empty() {
            text(pix, &self.fonts.regular, 13.0, tr("Nothing closed yet"), x + 16.0, y + 72.0, tone(TEXT_3), inner, s, 0.0);
        }
        for (n, (id, title, until)) in closed.into_iter().enumerate() {
            let row = Rect::from_xywh(x + 8.0, y + 44.0 + n as f32 * 44.0, SIDE - 16.0, 44.0).unwrap();
            if inside(&row, self.pointer.0, self.pointer.1) {
                pix.fill_path(&rrect(row, 10.0), &paint(SURFACE_3.0, SURFACE_3.1, SURFACE_3.2, a), FillRule::Winding, ts, None);
            }
            let w = when(until, crate::now(), self.tz);
            let ww = measure(&self.fonts.regular, 12.0, &w);
            text(pix, &self.fonts.regular, 13.0, &title, row.x() + 8.0, row.y() + 27.0, tone(TEXT_1), row.width() - ww - 28.0, s, 0.0);
            text(pix, &self.fonts.regular, 12.0, &w, row.right() - ww - 8.0, row.y() + 27.0, tone(TEXT_3), ww + 2.0, s, 0.0);
            self.buttons.push((row, Act::Reopen(id)));
        }

        // Privacy.
        y += closed_h + 16.0;
        section(pix, y, 128.0);
        text(pix, &self.fonts.bold, 14.0, tr("Privacy"), x + 16.0, y + 28.0, tone(TEXT_2), inner, s, 0.0);
        let note = if self.paused { tr("Recording is paused.") } else { tr("Private windows and password apps are never recorded.") };
        text(pix, &self.fonts.regular, 12.0, note, x + 16.0, y + 50.0, tone(TEXT_3), inner, s, 0.0);
        let half = (inner - 8.0) / 2.0;
        let pause = if self.paused { tr("Resume") } else { tr("Pause") };
        self.button(pix, Rect::from_xywh(x + 16.0, y + 68.0, half, 44.0).unwrap(), pause, 1, Act::Pause, a, ts);
        self.button(pix, Rect::from_xywh(x + 24.0 + half, y + 68.0, half, 44.0).unwrap(), tr("Delete this hour"), 3, Act::DeleteHour, a, ts);
    }

    fn card_x0(&self) -> f32 {
        PAD + 4.0
    }
}

/// `s` in lines at most `max_w` wide, broken between words.
fn wrap(font: &FontVec, px: f32, s: &str, max_w: f32) -> Vec<String> {
    let mut lines: Vec<String> = vec![];
    for word in s.split_whitespace() {
        match lines.last_mut() {
            Some(l) if measure(font, px, &format!("{l} {word}")) <= max_w => {
                l.push(' ');
                l.push_str(word);
            }
            _ => lines.push(word.to_string()),
        }
    }
    lines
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
    /// ISKRA_HISTORY_BENCH=1: print the time to the first frame and exit (tools/vm/history-bench.sh).
    bench: Option<Instant>,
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
            let (top, right) = ((TOP - 34.0) * self.ui.scale as f32, (PAD + self.ui.main_w() + 8.0) * self.ui.scale as f32);
            m.fill_path(&PathBuilder::from_rect(Rect::from_xywh(0.0, top, right.min(w as f32), h as f32 - top).unwrap()), FillRule::Winding, false, Transform::identity());
            self.clip = Some(m);
            self.bufs.retain(|b| b.busy);
        }
        let (Some(pix), Some(clip)) = (self.pix.as_mut(), self.clip.as_ref()) else { return };
        let drawing = Instant::now();
        self.ui.draw(pix, clip);
        let drawn = drawing.elapsed().as_millis();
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
        if let Some(t) = self.bench.take() {
            eprintln!("draw-ms {drawn}");
            eprintln!("first-frame-ms {}", t.elapsed().as_millis());
            std::process::exit(0);
        }
    }

    fn poke(&mut self, qh: &QueueHandle<W>) {
        if !self.frame_pending {
            self.redraw(qh);
        }
    }
}

/// The newest entries come first; the rest of the history follows in the background.
const FIRST_PAGE: usize = 500;
const PAGE: usize = 2000;

fn cards_of(list: &Value) -> Vec<Card> {
    list["entries"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|e: &Value| Card {
            id: e["id"].as_u64().unwrap_or(0),
            title: e["title"].as_str().unwrap_or_default().to_string(),
            app: app_name(e["app_id"].as_str().unwrap_or_default()),
            time: e["time"].as_u64().unwrap_or(0),
            until: e["until"].as_u64().unwrap_or(0),
            color: activity(e["category"].as_str().unwrap_or_default()),
            moment: e["moment"].as_u64(),
            open: e["open"].as_bool().unwrap_or(false),
            thumb: e["thumb"].as_str().map(String::from),
        })
        .collect()
}

pub fn run() {
    let bench = std::env::var_os("ISKRA_HISTORY_BENCH").map(|_| Instant::now());
    let list = match crate::call("history_list", json!({"limit": FIRST_PAGE})) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("iskra-history: {e}");
            std::process::exit(1);
        }
    };
    let stamp = |what: &str| {
        if let Some(t) = bench {
            eprintln!("{what}-ms {}", t.elapsed().as_millis());
        }
    };
    stamp("list");
    let cards = cards_of(&list);
    // A full first page means there may be more: fetch the rest while the first frames are drawn.
    let rest = (cards.len() == FIRST_PAGE).then(|| cards.last().map_or(0, |c| c.id));
    let (tx, rx) = mpsc::channel();
    let fonts = Fonts {
        regular: font("Inter:weight=80", 420.0).or_else(|| font("sans", 400.0)).expect("no font (fc-match)"),
        bold: font("Inter:weight=180", 620.0).or_else(|| font("sans:bold", 700.0)).expect("no font (fc-match)"),
    };
    stamp("fonts");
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
        buttons: vec![],
        summary: None,
        summarizing: None,
        closed: list["closed"].as_array().into_iter().flatten().filter_map(Value::as_u64).collect(),
        later: rest.map(|_| rx),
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
    if let Some(before) = rest {
        // The reply wakes the event loop (a sync callback), which then draws the new cards.
        let (conn, qh) = (conn.clone(), qh.clone());
        // In pages, so the daemon is never busy long with one request.
        std::thread::spawn(move || {
            let mut before = before;
            while let Ok(more) = crate::call("history_list", json!({"limit": PAGE, "before": before})) {
                let cards = cards_of(&more);
                let (n, last) = (cards.len(), cards.last().map(|c| c.id));
                if tx.send(cards).is_err() {
                    return;
                }
                conn.display().sync(&qh, ());
                let _ = conn.flush();
                match last {
                    Some(id) if n == PAGE => before = id,
                    _ => return,
                }
            }
        });
    }
    let mut w = W { ui, keys: Keys::default(), surface, shm, seat_done: false, bufs: vec![], pix: None, clip: None, scratch: vec![], configured: false, frame_pending: false, closed: false, bench };
    while w.ui.quit == Quit::No && !w.closed {
        if queue.blocking_dispatch(&mut w).is_err() {
            break;
        }
    }
    layer.destroy();
    w.surface.destroy();
    let _ = queue.roundtrip(&mut w);
    let ids = match w.ui.quit {
        Quit::Restore(id) => vec![id],
        Quit::RestoreAll(ids) => ids,
        _ => vec![],
    };
    // Oldest first, so the newest ends up on top.
    for id in ids.into_iter().rev() {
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
