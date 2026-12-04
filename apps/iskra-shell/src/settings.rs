//! iskra-settings: Iskra's Settings app (design/settings.html, first pages): wallpaper, panel,
//! sound, date and time, about. A native Orbital window drawn with the shell's library; the
//! panel notices the changes itself (it watches the pins file and the wallpaper).

use iskra_shell::*;
use orbclient::image::Image;
use orbclient::{Color, EventOption, Renderer, Window};

const PAGES: [(&str, Glyph); 5] = [
    ("Wallpaper", Glyph::Viewer),
    ("Panel", Glyph::Settings),
    ("Sound", Glyph::Sound),
    ("Date and time", Glyph::Clock),
    ("About", Glyph::Info),
];

const BG: Color = Color::rgb(0x1e, 0x1c, 0x36);
const SIDE: Color = Color::rgb(0x24, 0x22, 0x3f);
const CARD: Color = Color::rgb(0x2d, 0x2a, 0x4d);

#[derive(Clone, Copy, PartialEq)]
enum Hit {
    Page(usize),
    Wallpaper(usize),
    Unpin(usize),
    PinUp(usize),
    ResetPins,
    Slider,
    Mute,
    Offset(i64),
}

struct Wp {
    path: String,
    thumb: Image,
}

struct Settings {
    win: Window,
    s: f32,
    fonts: Fonts,
    page: usize,
    hover: Option<Hit>,
    hits: Vec<(f32, f32, f32, f32, Hit)>,
    wallpapers: Option<Vec<Wp>>, // loaded when the page is first opened (decoding is slow)
    drag: bool,
    vol_restore: i32,
}

fn wallpaper_files() -> Vec<String> {
    let mut v = vec![iskra_shell::default_wallpaper().to_string()];
    let mut dirs = vec!["/usr/share/ui/backgrounds".to_string()];
    if let Ok(h) = std::env::var("HOME") {
        dirs.push(format!("{}/Pictures", h));
    }
    for d in dirs {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        let mut files: Vec<String> = rd
            .flatten()
            .map(|e| e.path().to_string_lossy().to_string())
            .filter(|p| { let l = p.to_lowercase(); l.ends_with(".jpg") || l.ends_with(".jpeg") || l.ends_with(".png") })
            .collect();
        files.sort();
        v.extend(files);
    }
    v.truncate(24);
    v
}

/// Sets the user's wallpaper: a copy at ~/background.{jpg,png}, which `background`, the greeter
/// and the panel all read.
fn set_wallpaper(path: &str) {
    let Ok(home) = std::env::var("HOME") else { return };
    let ext = if path.to_lowercase().ends_with(".png") { "png" } else { "jpg" };
    for e in ["png", "jpg"] {
        let _ = std::fs::remove_file(format!("{}/background.{}", home, e));
    }
    if path != iskra_shell::default_wallpaper() {
        let _ = std::fs::copy(path, format!("{}/background.{}", home, ext));
    }
    let _ = std::fs::create_dir_all(format!("{}/.config/iskra", home));
    let _ = std::fs::write(format!("{}/.config/iskra/wallpaper-source", home), path);
    compositor(&format!("wallpaper {path}"));
}

/// Asks iskra-comp for something (its control.rs). Nothing happens on the Orbital desktop.
fn compositor(request: &str) -> bool {
    use std::io::{BufRead, Write};
    let Ok(path) = std::env::var("ISKRA_COMP_SOCKET") else { return false };
    let Ok(mut conn) = std::os::unix::net::UnixStream::connect(path) else { return false };
    // Wait for the answer: on Redox, a connection closed too early is lost.
    conn.write_all(format!("{request}\n").as_bytes()).is_ok()
        && std::io::BufReader::new(conn).read_line(&mut String::new()).is_ok()
}

/// Which picture the wallpaper was copied from (Settings records it), else the default.
fn wallpaper_source() -> String {
    let home = std::env::var("HOME").unwrap_or_default();
    let current = wallpaper_path(None);
    if current.starts_with("/usr/") {
        return current;
    }
    std::fs::read_to_string(format!("{}/.config/iskra/wallpaper-source", home)).map(|s| s.trim().to_string()).unwrap_or(current)
}

fn os_release(key: &str) -> String {
    let s = std::fs::read_to_string("/usr/lib/os-release").unwrap_or_default();
    s.lines()
        .find_map(|l| l.strip_prefix(&format!("{}=", key)))
        .map(|v| v.trim_matches('"').to_string())
        .unwrap_or_default()
}

impl Settings {
    fn draw(&mut self) {
        let s = self.s;
        let (w, h) = (self.win.width() as f32, self.win.height() as f32);
        if self.page == 0 && self.wallpapers.is_none() {
            let (tw, th) = ((150.0 * s) as u32, (94.0 * s) as u32);
            self.wallpapers = Some(wallpaper_files().into_iter().map(|p| Wp { thumb: wallpaper(&p, tw, th), path: p }).collect());
        }
        let win = &mut self.win;
        let f = &self.fonts;
        win.set(BG);
        self.hits.clear();

        // Sidebar
        let sw = 210.0 * s;
        rrect(win, 0.0, 0.0, sw, h, 0.0, SIDE);
        let mut y = 16.0 * s;
        for (i, (name, g)) in PAGES.iter().enumerate() {
            let rh = 38.0 * s;
            if i == self.page {
                rrect(win, 8.0 * s, y, sw - 16.0 * s, rh, 8.0 * s, Color::rgba(143, 140, 255, 80));
            } else if self.hover == Some(Hit::Page(i)) {
                rrect(win, 8.0 * s, y, sw - 16.0 * s, rh, 8.0 * s, white(0.06));
            }
            let (_, c) = glyph_for(name, "");
            app_icon(win, f, 18.0 * s, y + 8.0 * s, 22.0 * s, *g, c);
            text(win, &f.regular, name, 13.0 * s, 50.0 * s, y + 10.0 * s, WHITE);
            self.hits.push((0.0, y, sw, rh, Hit::Page(i)));
            y += rh + 2.0 * s;
        }

        // Page
        let (px, pw) = (sw + 28.0 * s, w - sw - 56.0 * s);
        text(win, &f.semibold, PAGES[self.page].0, 22.0 * s, px, 20.0 * s, WHITE);
        let top = 70.0 * s;
        let hover = self.hover;
        let mut hit = |r: (f32, f32, f32, f32, Hit)| self.hits.push(r);
        match self.page {
            0 => {
                text(win, &f.regular, "Used for the desktop, the panel's glass and the login screen.", 12.0 * s, px, top - 22.0 * s, white(0.6));
                let current = wallpaper_source();
                let (tw, th, gap) = (150.0 * s, 94.0 * s, 14.0 * s);
                let cols = ((pw + gap) / (tw + gap)).max(1.0) as usize;
                for (i, wp) in self.wallpapers.iter().flatten().enumerate() {
                    let (x, y) = (px + (i % cols) as f32 * (tw + gap), top + 10.0 * s + (i / cols) as f32 * (th + gap));
                    if y + th > h {
                        break;
                    }
                    win.image(x as i32, y as i32, wp.thumb.width(), wp.thumb.height(), wp.thumb.data());
                    if wp.path == current {
                        rrect_border(win, x - 3.0 * s, y - 3.0 * s, tw + 6.0 * s, th + 6.0 * s, 8.0 * s, ACCENT);
                        rrect_border(win, x - 2.0 * s, y - 2.0 * s, tw + 4.0 * s, th + 4.0 * s, 7.0 * s, ACCENT);
                    } else if hover == Some(Hit::Wallpaper(i)) {
                        rrect_border(win, x - 2.0 * s, y - 2.0 * s, tw + 4.0 * s, th + 4.0 * s, 7.0 * s, white(0.5));
                    }
                    hit((x, y, tw, th, Hit::Wallpaper(i)));
                }
            }
            1 => {
                text(win, &f.regular, "Pinned apps, left to right. Right-click a panel tile to pin a running app.", 12.0 * s, px, top - 22.0 * s, white(0.6));
                let pins = load_pins();
                let custom = pins.is_some();
                let pins = pins.unwrap_or_else(|| {
                    [("Files", "cosmic-files"), ("Terminal", "cosmic-term"), ("Browser", "netsurf-fb"), ("Editor", "cosmic-edit"), ("Settings", "iskra-settings"), ("Ask AI", "@ask")]
                        .iter().map(|(n, e)| Pin { name: n.to_string(), exec: e.to_string() }).collect()
                });
                let mut y = top + 6.0 * s;
                let rh = 46.0 * s;
                rrect(win, px, y, pw, rh * pins.len() as f32 + 8.0 * s, 10.0 * s, CARD);
                y += 4.0 * s;
                for (i, p) in pins.iter().enumerate() {
                    let (g, c) = if p.exec == "@ask" { (Glyph::Ai, VIOLET) } else { glyph_for(&p.name, &p.exec) };
                    app_icon(win, f, px + 14.0 * s, y + 8.0 * s, 30.0 * s, g, c);
                    text(win, &f.regular, &p.name, 13.0 * s, px + 56.0 * s, y + 8.0 * s, WHITE);
                    text(win, &f.regular, &p.exec, 11.0 * s, px + 56.0 * s, y + 25.0 * s, white(0.5));
                    let mut bx = px + pw - 14.0 * s;
                    for (label, hh) in [("Remove", Hit::Unpin(i)), ("Move up", Hit::PinUp(i))] {
                        if matches!(hh, Hit::PinUp(0)) {
                            continue;
                        }
                        let bw = text_w(&f.regular, label, 12.0 * s) + 22.0 * s;
                        bx -= bw;
                        rrect(win, bx, y + 9.0 * s, bw, 28.0 * s, 7.0 * s, white(if hover == Some(hh) { 0.16 } else { 0.08 }));
                        text(win, &f.regular, label, 12.0 * s, bx + 11.0 * s, y + 15.0 * s, white(0.9));
                        hit((bx, y + 9.0 * s, bw, 28.0 * s, hh));
                        bx -= 8.0 * s;
                    }
                    y += rh;
                }
                if custom {
                    let label = "Reset to defaults";
                    let bw = text_w(&f.regular, label, 12.0 * s) + 24.0 * s;
                    let by = y + 20.0 * s;
                    rrect(win, px, by, bw, 32.0 * s, 8.0 * s, white(if hover == Some(Hit::ResetPins) { 0.16 } else { 0.08 }));
                    text(win, &f.regular, label, 12.0 * s, px + 12.0 * s, by + 8.0 * s, WHITE);
                    hit((px, by, bw, 32.0 * s, Hit::ResetPins));
                }
            }
            2 => {
                rrect(win, px, top, pw, 76.0 * s, 10.0 * s, CARD);
                text(win, &f.medium, "Output volume", 13.0 * s, px + 16.0 * s, top + 12.0 * s, WHITE);
                let ry = top + 52.0 * s;
                match volume() {
                    Some(v) => {
                        volume_glyph(win, px + 22.0 * s, ry, white(if v == 0 { 0.4 } else { 0.9 }));
                        hit((px + 6.0 * s, ry - 14.0 * s, 32.0 * s, 28.0 * s, Hit::Mute));
                        let (sx, sl) = (px + 50.0 * s, pw - 50.0 * s - 64.0 * s);
                        rrect(win, sx, ry - 2.0 * s, sl, 4.0 * s, 2.0 * s, white(0.18));
                        let fx = sl * v as f32 / 100.0;
                        rrect(win, sx, ry - 2.0 * s, fx, 4.0 * s, 2.0 * s, ACCENT);
                        circle(win, sx + fx, ry, 8.0 * s, WHITE);
                        hit((sx - 8.0 * s, ry - 14.0 * s, sl + 16.0 * s, 28.0 * s, Hit::Slider));
                        let vt = if v == 0 { "Muted".to_string() } else { format!("{}%", v) };
                        text(win, &f.regular, &vt, 12.0 * s, px + pw - 16.0 * s - text_w(&f.regular, &vt, 12.0 * s), ry - 8.0 * s, white(0.8));
                    }
                    None => { text(win, &f.regular, "No audio device found.", 13.0 * s, px + 16.0 * s, ry - 8.0 * s, white(0.55)); }
                }
                text(win, &f.regular, "Volume keys and Super+[ / Super+] change it too.", 12.0 * s, px, top + 92.0 * s, white(0.5));
            }
            3 => {
                let c = now();
                rrect(win, px, top, pw, 110.0 * s, 10.0 * s, CARD);
                text(win, &f.light, &c.hm(), 40.0 * s, px + 18.0 * s, top + 12.0 * s, WHITE);
                text(win, &f.regular, &c.long_date(), 13.0 * s, px + 18.0 * s, top + 70.0 * s, white(0.65));
                let off = utc_offset();
                let y = top + 130.0 * s;
                rrect(win, px, y, pw, 56.0 * s, 10.0 * s, CARD);
                text(win, &f.medium, "Time zone", 13.0 * s, px + 16.0 * s, y + 10.0 * s, WHITE);
                text(win, &f.regular, &format!("UTC{}", format_offset(off)), 12.0 * s, px + 16.0 * s, y + 29.0 * s, white(0.6));
                let mut bx = px + pw - 14.0 * s;
                for (label, d) in [("+30 min", 1800), ("+1 h", 3600), ("−1 h", -3600), ("−30 min", -1800)] {
                    let bw = text_w(&f.regular, label, 12.0 * s) + 20.0 * s;
                    bx -= bw;
                    let hh = Hit::Offset(d);
                    rrect(win, bx, y + 13.0 * s, bw, 30.0 * s, 7.0 * s, white(if hover == Some(hh) { 0.16 } else { 0.08 }));
                    text(win, &f.regular, label, 12.0 * s, bx + 10.0 * s, y + 20.0 * s, WHITE);
                    hit((bx, y + 13.0 * s, bw, 30.0 * s, hh));
                    bx -= 6.0 * s;
                }
                text(win, &f.regular, "A fixed offset from UTC; daylight saving time is not applied automatically.", 12.0 * s, px, y + 70.0 * s, white(0.5));
            }
            _ => {
                rrect(win, px, top, pw, 150.0 * s, 10.0 * s, CARD);
                spark(win, px + 50.0 * s, top + 75.0 * s, 90.0 * s, 0.0, false);
                let name = os_release("PRETTY_NAME");
                text(win, &f.semibold, if name.is_empty() { "Iskra" } else { &name }, 20.0 * s, px + 110.0 * s, top + 32.0 * s, WHITE);
                text(win, &f.regular, "Based on Redox OS", 13.0 * s, px + 110.0 * s, top + 62.0 * s, white(0.65));
                let host = std::fs::read_to_string("/etc/hostname").unwrap_or_default();
                let (dw, dh) = orbclient::get_display_size().unwrap_or((0, 0));
                let rows = [("Computer name", host.trim().to_string()), ("Display", format!("{} × {}", dw, dh))];
                let mut y = top + 170.0 * s;
                for (k, v) in rows {
                    text(win, &f.regular, k, 13.0 * s, px, y, white(0.6));
                    text(win, &f.regular, &v, 13.0 * s, px + 160.0 * s, y, WHITE);
                    y += 26.0 * s;
                }
            }
        }
        win.sync();
    }

    fn at(&self, x: i32, y: i32) -> Option<Hit> {
        let (x, y) = (x as f32, y as f32);
        self.hits.iter().find(|r| x >= r.0 && x < r.0 + r.2 && y >= r.1 && y < r.1 + r.3).map(|r| r.4)
    }

    fn slider_to(&mut self, x: i32) {
        let s = self.s;
        let (px, pw) = (210.0 * s + 28.0 * s, self.win.width() as f32 - 210.0 * s - 56.0 * s);
        let (sx, sl) = (px + 50.0 * s, pw - 50.0 * s - 64.0 * s);
        set_volume(((x as f32 - sx) / sl * 100.0).round() as i32);
    }

    fn click(&mut self, h: Hit, x: i32) {
        match h {
            // The Wayland desktop's panel has its own settings, which change it as you drag.
            Hit::Page(1) if compositor("panel-settings") => return,
            Hit::Page(i) => self.page = i,
            Hit::Wallpaper(i) => {
                if let Some(p) = self.wallpapers.as_ref().and_then(|w| w.get(i)).map(|w| w.path.clone()) {
                    set_wallpaper(&p);
                }
            }
            Hit::Unpin(i) | Hit::PinUp(i) => {
                let mut pins = load_pins().unwrap_or_else(|| {
                    [("Files", "cosmic-files"), ("Terminal", "cosmic-term"), ("Browser", "netsurf-fb"), ("Editor", "cosmic-edit"), ("Settings", "iskra-settings"), ("Ask AI", "@ask")]
                        .iter().map(|(n, e)| Pin { name: n.to_string(), exec: e.to_string() }).collect()
                });
                if i < pins.len() {
                    if matches!(h, Hit::Unpin(_)) { pins.remove(i); } else if i > 0 { pins.swap(i, i - 1); }
                }
                save_pins(pins);
            }
            Hit::ResetPins => save_pins(Vec::new()),
            Hit::Slider => { self.drag = true; self.slider_to(x); }
            Hit::Mute => {
                let v = volume().unwrap_or(0);
                if v > 0 { self.vol_restore = v; set_volume(0) } else { set_volume(self.vol_restore.max(10)) }
            }
            Hit::Offset(d) => set_utc_offset((utc_offset() + d).clamp(-12 * 3600, 14 * 3600)),
        }
        self.draw();
    }
}

fn main() {
    let (dw, dh) = orbclient::get_display_size().expect("iskra-settings: no display");
    let s = ((dh / 1600) + 1) as f32;
    let (w, h) = ((860.0 * s) as u32, (560.0 * s) as u32);
    let win = Window::new_flags((dw as i32 - w as i32) / 2, (dh as i32 - h as i32) / 3, w, h, "Settings", &[])
        .expect("iskra-settings: failed to open window");
    let mut st = Settings { win, s, fonts: Fonts::load(), page: 0, hover: None, hits: Vec::new(), wallpapers: None, drag: false, vol_restore: 50 };
    st.draw();
    let (mut mx, mut my, mut left) = (0, 0, false);
    'events: loop {
        let events: Vec<_> = st.win.events().collect();
        for e in events {
            match e.to_option() {
                EventOption::Mouse(m) => {
                    (mx, my) = (m.x, m.y);
                    if st.drag {
                        st.slider_to(mx);
                        st.draw();
                        continue;
                    }
                    let hv = st.at(mx, my);
                    if hv != st.hover { st.hover = hv; st.draw(); }
                }
                EventOption::Button(b) => {
                    if b.left && !left {
                        if let Some(h) = st.at(mx, my) { st.click(h, mx); }
                    }
                    if !b.left { st.drag = false; }
                    left = b.left;
                }
                EventOption::Quit(_) => break 'events,
                _ => {}
            }
        }
    }
}
