//! iskra-panel: Iskra's floating frosted bottom panel (DESIGN.md "Panel") and the Super+Space
//! command bar (DESIGN.md "Command bar"), replacing Redox's `launcher`. It is the session
//! process: exiting it (Log out) returns to the greeter.
//!
//! Tiles show pinned apps and every open window (Orbital's window list, see
//! system/orbital/window-list.patch): click focuses an app, or minimises it when it is already
//! in front; right-click opens a menu (new window, pin, move, close). Pins are saved in
//! `~/.config/iskra/panel.toml`. The tray opens quick settings (volume, log out, restart, shut
//! down).

use event::{user_data, EventQueue};
use iskra_shell::*;
use orbclient::image::Image;
use orbclient::{Color, EventOption, Renderer, Window, WindowFlag};
use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Write};
use std::os::unix::io::{AsRawFd, FromRawFd};
use std::process::{Child, Command};
use std::time::Instant;

#[derive(Clone)]
struct App {
    name: String,
    exec: String,
    glyph: Glyph,
    color: Color,
}

impl App {
    fn new(name: &str, exec: &str) -> App {
        let (glyph, color) = glyph_for(name, exec);
        App { name: name.into(), exec: exec.into(), glyph, color }
    }

    /// Does a window title look like this app? ("COSMIC Files" for cosmic-files, …)
    fn matches(&self, title: &str) -> bool {
        let bin = self.exec.split_whitespace().next().unwrap_or("");
        let bin = bin.rsplit('/').next().unwrap_or(bin);
        let key = bin.trim_start_matches("cosmic-").trim_end_matches("-fb").to_lowercase();
        let t = title.to_lowercase();
        (key.len() > 2 && t.contains(&key)) || t.contains(&self.name.to_lowercase())
    }
}

fn file_len(path: &str) -> u64 {
    std::fs::metadata(path).map(|m| m.len()).unwrap_or(0)
}

fn exists(bin: &str) -> bool {
    std::path::Path::new(&format!("/usr/bin/{}", bin)).exists()
}

/// Every launchable app: orbutils' /usr/share/ui/apps and freedesktop .desktop files.
fn all_apps() -> Vec<App> {
    let mut apps: Vec<App> = Vec::new();
    let mut add = |name: Option<String>, exec: Option<String>| {
        if let (Some(n), Some(e)) = (name, exec) {
            if !apps.iter().any(|a| a.name == n) {
                apps.push(App::new(&n, &e));
            }
        }
    };
    for dir in ["/usr/share/ui/apps", "/usr/share/applications"] {
        let Ok(rd) = std::fs::read_dir(dir) else { continue };
        for entry in rd.flatten() {
            let Ok(s) = std::fs::read_to_string(entry.path()) else { continue };
            let (mut name, mut exec, mut hidden) = (None, None, false);
            for line in s.lines() {
                match line.split_once('=') {
                    Some(("name" | "Name", v)) if name.is_none() => name = Some(v.to_string()),
                    Some(("binary", v)) => exec = Some(v.to_string()),
                    Some(("Exec", v)) if exec.is_none() => {
                        let v: Vec<&str> = v.split_whitespace().filter(|a| !a.starts_with('%')).collect();
                        exec = Some(v.join(" "));
                    }
                    Some(("NoDisplay", "true")) => hidden = true,
                    _ => {}
                }
                if line.starts_with('[') && line != "[Desktop Entry]" {
                    break; // actions sections
                }
            }
            if !hidden {
                add(name, exec);
            }
        }
    }
    apps.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    apps
}

fn terminal() -> &'static str {
    if exists("cosmic-term") { "cosmic-term" } else { "orbterm" }
}

fn default_pins() -> Vec<App> {
    let mut v: Vec<App> = [("Files", "cosmic-files"), ("Terminal", terminal()), ("Chromium", "iskra-chromium"), ("Browser", "netsurf-fb"), ("Editor", "cosmic-edit"), ("Settings", "iskra-settings")]
        .iter()
        .filter(|(_, e)| exists(e))
        .map(|(n, e)| App::new(n, e))
        .collect();
    v.push(ask_app());
    v
}

fn ask_app() -> App {
    App { name: "Ask AI".into(), exec: "@ask".into(), glyph: Glyph::Ai, color: VIOLET }
}

fn pins_or_default() -> Vec<App> {
    match load_pins() {
        Some(pins) => pins.iter().map(|p| if p.exec == "@ask" { ask_app() } else { App::new(&p.name, &p.exec) }).collect(),
        None => default_pins(),
    }
}

fn store_pins(pins: &[App]) {
    save_pins(pins.iter().map(|a| Pin { name: a.name.clone(), exec: a.exec.clone() }).collect());
}

// ---- Orbital's window list (system/orbital/window-list.patch) ----

#[derive(Clone, PartialEq)]
struct Win {
    id: usize,
    active: bool,
    hidden: bool,
    title: String,
}

fn read_windows(panel_fd: usize) -> Vec<Win> {
    let Ok(fd) = libredox::call::dup(panel_fd, b"windows") else { return Vec::new() };
    let mut f = unsafe { File::from_raw_fd(fd as i32) };
    // One read: the list is generated whole, and a short buffer is plenty for a desktop.
    let mut buf = vec![0u8; 64 * 1024];
    let n = f.read(&mut buf).unwrap_or(0);
    String::from_utf8_lossy(&buf[..n])
        .lines()
        .filter_map(|l| {
            let mut p = l.splitn(4, '\t');
            Some(Win {
                id: p.next()?.parse().ok()?,
                active: p.next()? == "1",
                hidden: p.next()? == "1",
                title: p.next().unwrap_or("").to_string(),
            })
        })
        .collect()
}

/// Focus ('F'), hide ('H') or close ('C') another window.
fn win_cmd(panel_fd: usize, action: char, id: usize) {
    let mut f = std::mem::ManuallyDrop::new(unsafe { File::from_raw_fd(panel_fd as i32) });
    let _ = f.write(format!("W,{},{}", action, id).as_bytes());
}

fn quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

#[derive(Clone)]
enum Action {
    Exec(String),
    Ask(String),
    Logout,
    Restart,
    Shutdown,
}

#[derive(Clone)]
struct Row {
    section: &'static str,
    title: String,
    kind: String,
    glyph: Glyph,
    color: Color,
    action: Action,
}

struct CmdBar {
    win: Window,
    query: String,
    sel: usize,
    rows: Vec<Row>,
}

const BAR_W: u32 = 460;

/// A panel tile: a pinned app and/or open windows.
struct Tile {
    app: Option<App>,
    pinned: Option<usize>, // index in pins
    wins: Vec<usize>,      // window ids
    active: bool,
    title: String,
}

#[derive(Clone, Copy, PartialEq)]
enum Hit {
    None,
    Spark,
    Tile(usize),
    Tray,
}

#[derive(Clone)]
enum MenuAct {
    Launch(App),
    Pin(App),
    Unpin(usize),
    Move(usize, i32),
    Close(Vec<usize>),
}

#[derive(Clone, Copy, PartialEq)]
enum PopHit {
    Item(usize),
    Slider,
    Mute,
    Logout,
    Restart,
    Shutdown,
}

enum PopKind {
    Menu(Vec<(String, MenuAct)>),
    Quick,
}

struct Popup {
    win: Window,
    kind: PopKind,
    hits: Vec<(f32, f32, f32, f32, PopHit)>,
    hover: Option<PopHit>,
    drag: bool,
}

struct Panel {
    sw: u32,
    sh: u32,
    s: f32,
    win: Window,
    backdrop: Image,
    fonts: Fonts,
    pins: Vec<App>,
    apps: Vec<App>,
    recent: Vec<App>,
    children: Vec<(String, Child)>,
    wins: Vec<Win>,
    owner: HashMap<usize, String>, // window id -> exec of the app it belongs to ("" = unknown)
    pending: Vec<(String, Instant)>, // launched apps whose window has not appeared yet
    tiles: Vec<Tile>,
    hover: Hit,
    hits: Vec<(f32, f32, Hit)>,
    cmd: Option<CmdBar>,
    pop: Option<Popup>,
    pop_closed: Instant,
    pop_gen: u64,
    vol_restore: i32,
    // Changes made by Settings: the pins file, the wallpaper and the time zone.
    // ponytail: compared by content and size each tick; file times did not change reliably.
    pins_file: Option<String>,
    wp: (String, u64),
    offset: i64,
}

impl Panel {
    fn geometry(sw: u32, sh: u32, s: f32) -> (i32, i32, u32, u32) {
        let w = (sw as f32 * 0.84) as u32;
        let h = (48.0 * s) as u32;
        ((sw - w) as i32 / 2, sh as i32 - (12.0 * s) as i32 - h as i32, w, h)
    }

    /// Picks up changes Settings made; returns true when something must be redrawn.
    fn reload_settings(&mut self) -> bool {
        let mut changed = false;
        let pf = panel_config_path().and_then(|p| std::fs::read_to_string(p).ok());
        if pf != self.pins_file {
            self.pins_file = pf;
            self.pins = pins_or_default();
            self.build_tiles();
            changed = true;
        }
        let path = wallpaper_path(None);
        let wp = (path.clone(), file_len(&path));
        if wp != self.wp {
            self.wp = wp;
            self.backdrop = frost(&wallpaper(&path, self.sw, self.sh), 20.0, 0.85);
            // Orbital's `background` draws the desktop; start it again with the new picture.
            if let Some(i) = self.children.iter().position(|(e, _)| e == "background") {
                let (_, mut c) = self.children.remove(i);
                let _ = c.kill();
                let _ = c.wait();
            }
            if let Ok(c) = Command::new("background").args([&path, "zoom"]).spawn() {
                self.children.push(("background".to_string(), c));
            }
            changed = true;
        }
        let off = utc_offset();
        if off != self.offset {
            self.offset = off;
            changed = true;
        }
        changed
    }

    fn fd(&self) -> usize {
        self.win.as_raw_fd() as usize
    }

    /// Reads the window list; returns true when the tiles changed.
    fn refresh(&mut self) -> bool {
        let wins = read_windows(self.fd());
        if wins == self.wins {
            return false;
        }
        self.pending.retain(|(_, t)| t.elapsed().as_secs() < 30);
        for w in &wins {
            if self.owner.contains_key(&w.id) {
                continue;
            }
            // A new window: the app launched longest ago that is still waiting, else by title.
            let exec = if !self.pending.is_empty() {
                self.pending.remove(0).0
            } else {
                self.pins.iter().chain(self.apps.iter()).find(|a| a.matches(&w.title)).map(|a| a.exec.clone()).unwrap_or_default()
            };
            self.owner.insert(w.id, exec);
        }
        self.owner.retain(|id, _| wins.iter().any(|w| w.id == *id));
        self.wins = wins;
        self.build_tiles();
        true
    }

    fn build_tiles(&mut self) {
        let mut tiles: Vec<Tile> = self
            .pins
            .iter()
            .enumerate()
            .map(|(i, a)| Tile { app: Some(a.clone()), pinned: Some(i), wins: Vec::new(), active: false, title: a.name.clone() })
            .collect();
        for w in &self.wins {
            let exec = self.owner.get(&w.id).cloned().unwrap_or_default();
            let i = if exec.is_empty() {
                None
            } else {
                tiles.iter().position(|t| t.app.as_ref().is_some_and(|a| a.exec == exec))
            };
            let i = match i {
                Some(i) => i,
                None => {
                    let app = (!exec.is_empty()).then(|| {
                        self.apps.iter().chain(self.recent.iter()).find(|a| a.exec == exec).cloned().unwrap_or_else(|| App::new(&exec, &exec))
                    });
                    tiles.push(Tile { app, pinned: None, wins: Vec::new(), active: false, title: w.title.clone() });
                    tiles.len() - 1
                }
            };
            tiles[i].wins.push(w.id);
            tiles[i].active |= w.active;
        }
        self.tiles = tiles;
    }

    fn draw(&mut self) {
        let s = self.s;
        let (w, h) = (self.win.width() as f32, self.win.height() as f32);
        let (ox, oy) = (self.win.x(), self.win.y());
        for c in self.win.data_mut() {
            *c = Color::rgba(0, 0, 0, 0);
        }
        let win = &mut self.win;
        let f = &self.fonts;
        glass(win, &self.backdrop, ox, oy, 0.0, 0.0, w, h, 16.0 * s, Color::rgba(16, 18, 26, 120));
        self.hits.clear();

        // Right first (the tiles stop before it): agent dot, Wi-Fi, volume, battery, clock.
        let clock = now();
        let (t, d) = (clock.hm(), clock.short_date());
        let tw = text_w(&f.semibold, &t, 13.0 * s).max(text_w(&f.regular, &d, 11.0 * s));
        let mut rx = w - 14.0 * s - tw;
        text(win, &f.semibold, &t, 13.0 * s, w - 14.0 * s - text_w(&f.semibold, &t, 13.0 * s), h / 2.0 - 16.0 * s, WHITE);
        text(win, &f.regular, &d, 11.0 * s, w - 14.0 * s - text_w(&f.regular, &d, 11.0 * s), h / 2.0 + 1.0 * s, white(0.7));
        rx -= 18.0 * s;
        let cy = h / 2.0;
        battery_glyph(win, rx - 8.0, cy, white(0.88));
        rx -= 30.0 * s;
        let muted = volume() == Some(0);
        volume_glyph(win, rx - 6.0, cy, white(if muted { 0.4 } else { 0.88 }));
        rx -= 28.0 * s;
        wifi_glyph(win, rx - 8.0, cy - 3.0, white(0.88));
        rx -= 28.0 * s;
        circle(win, rx - 4.0 * s, cy, 7.0 * s, Color::rgba(61, 174, 233, 50));
        circle(win, rx - 4.0 * s, cy, 4.0 * s, ACCENT);
        let tray_x = rx - 16.0 * s;
        if self.hover == Hit::Tray || self.pop.as_ref().is_some_and(|p| matches!(p.kind, PopKind::Quick)) {
            // drawn under the glyphs would be nicer; a light wash over them reads the same
            rrect(win, tray_x, 6.0 * s, w - 6.0 * s - tray_x, h - 12.0 * s, 10.0 * s, white(0.08));
        }
        self.hits.push((tray_x, w, Hit::Tray));

        // Left: the spark launcher button, a divider, then the tiles.
        let tile = 34.0 * s;
        let ty = (h - tile) / 2.0;
        let mut x = 8.0 * s;
        if self.hover == Hit::Spark || self.cmd.is_some() {
            rrect(win, x - 3.0 * s, ty - 3.0 * s, tile + 6.0 * s, tile + 6.0 * s, 10.0 * s, white(0.12));
        }
        spark(win, x + tile / 2.0, h / 2.0, tile * 1.9, 0.0, false);
        self.hits.push((x, x + tile, Hit::Spark));
        x += tile + 10.0 * s;
        rrect(win, x, h / 2.0 - 12.0 * s, 1.0, 24.0 * s, 0.5, white(0.16));
        x += 11.0 * s;
        for (i, t) in self.tiles.iter().enumerate() {
            if x + tile > tray_x - 8.0 * s {
                break; // ponytail: overflowing tiles are dropped; Super+Tab still reaches them
            }
            // The first unpinned tile gets a divider before it.
            if i > 0 && t.pinned.is_none() && self.tiles[i - 1].pinned.is_some() {
                rrect(win, x - 5.0 * s, h / 2.0 - 10.0 * s, 1.0, 20.0 * s, 0.5, white(0.12));
                x += 6.0 * s;
            }
            let running = !t.wins.is_empty();
            let hov = self.hover == Hit::Tile(i);
            if running || hov {
                let a = if t.active { 0.20 } else if hov { 0.16 } else { 0.08 };
                rrect(win, x - 4.0 * s, ty - 4.0 * s, tile + 8.0 * s, tile + 8.0 * s, 11.0 * s, white(a));
            }
            let (glyph, color) = match &t.app {
                Some(a) => (a.glyph, a.color),
                None => (Glyph::Letter(t.title.chars().next().unwrap_or('?').to_ascii_uppercase()), Color::rgb(0x4b, 0x55, 0x63)),
            };
            app_icon(win, f, x, ty, tile, glyph, color);
            if running {
                let dw = (if t.active { 14.0 } else if t.wins.len() > 1 { 9.0 } else { 6.0 }) * s;
                rrect(win, x + tile / 2.0 - dw / 2.0, h - 4.0 * s, dw, 2.5 * s, 1.2 * s, white(if t.active { 0.95 } else { 0.6 }));
            }
            self.hits.push((x - 4.0 * s, x + tile + 4.0 * s, Hit::Tile(i)));
            x += tile + 10.0 * s;
        }
        win.sync();
    }

    fn hit(&self, mx: i32) -> Hit {
        let x = mx as f32;
        self.hits.iter().find(|r| x >= r.0 && x < r.1).map_or(Hit::None, |r| r.2)
    }

    fn launch(&mut self, app: &App) {
        if app.exec == "@ask" {
            self.open_cmd();
            return;
        }
        if let Some(child) = spawn(&app.exec) {
            self.children.push((app.exec.clone(), child));
            self.pending.push((app.exec.clone(), Instant::now()));
        }
        self.recent.retain(|a| a.name != app.name);
        self.recent.insert(0, app.clone());
        self.recent.truncate(5);
    }

    /// Left click on a tile: open the app, bring its windows forward, or minimise them.
    fn click_tile(&mut self, i: usize) {
        let Some(t) = self.tiles.get(i) else { return };
        let fd = self.fd();
        if t.wins.is_empty() {
            if let Some(a) = t.app.clone() {
                self.launch(&a);
            }
        } else if t.active {
            for &id in &t.wins {
                win_cmd(fd, 'H', id);
            }
        } else {
            for &id in t.wins.iter().rev() {
                win_cmd(fd, 'F', id);
            }
        }
        self.refresh();
    }

    // ---- popups: tile menu and quick settings ----

    fn close_pop(&mut self) {
        if self.pop.take().is_some() {
            self.pop_closed = Instant::now();
        }
    }

    fn open_pop(&mut self, kind: PopKind, x: i32, w: u32, h: u32) {
        self.close_pop();
        let y = self.win.y() - h as i32 - (8.0 * self.s) as i32;
        let x = x.clamp(8, self.sw as i32 - w as i32 - 8);
        let Some(win) = Window::new_flags(x, y, w, h, "Panel menu",
            &[WindowFlag::Async, WindowFlag::Borderless, WindowFlag::Transparent, WindowFlag::Front]) else { return };
        self.pop_gen += 1;
        self.pop = Some(Popup { win, kind, hits: Vec::new(), hover: None, drag: false });
        self.draw_pop();
    }

    fn open_menu(&mut self, i: usize) {
        let Some(t) = self.tiles.get(i) else { return };
        let mut items: Vec<(String, MenuAct)> = Vec::new();
        if let Some(a) = &t.app {
            if a.exec != "@ask" {
                items.push((if t.wins.is_empty() { "Open".into() } else { "New window".into() }, MenuAct::Launch(a.clone())));
            }
            match t.pinned {
                Some(p) => {
                    if p > 0 { items.push(("Move left".into(), MenuAct::Move(p, -1))); }
                    if p + 1 < self.pins.len() { items.push(("Move right".into(), MenuAct::Move(p, 1))); }
                    items.push(("Unpin from panel".into(), MenuAct::Unpin(p)));
                }
                None => items.push(("Pin to panel".into(), MenuAct::Pin(a.clone()))),
            }
        }
        if !t.wins.is_empty() {
            let n = t.wins.len();
            items.push((if n > 1 { format!("Close {} windows", n) } else { "Close window".into() }, MenuAct::Close(t.wins.clone())));
        }
        if items.is_empty() {
            return;
        }
        let s = self.s;
        let (w, h) = ((220.0 * s) as u32, ((items.len() as f32 * 32.0 + 12.0) * s) as u32);
        let tx = self.hits.iter().find(|r| r.2 == Hit::Tile(i)).map_or(0.0, |r| r.0);
        self.open_pop(PopKind::Menu(items), self.win.x() + tx as i32, w, h);
    }

    fn open_quick(&mut self) {
        let s = self.s;
        let (w, h) = ((320.0 * s) as u32, (214.0 * s) as u32);
        let x = self.win.x() + self.win.width() as i32 - w as i32;
        self.open_pop(PopKind::Quick, x, w, h);
    }

    fn draw_pop(&mut self) {
        let s = self.s;
        let Some(pop) = self.pop.as_mut() else { return };
        let f = &self.fonts;
        let (w, h) = (pop.win.width() as f32, pop.win.height() as f32);
        let (ox, oy) = (pop.win.x(), pop.win.y());
        let win = &mut pop.win;
        for c in win.data_mut() { *c = Color::rgba(0, 0, 0, 0); }
        glass(win, &self.backdrop, ox, oy, 0.0, 0.0, w, h, 14.0 * s, Color::rgba(16, 18, 26, 150));
        pop.hits.clear();
        match &pop.kind {
            PopKind::Menu(items) => {
                let mut y = 6.0 * s;
                for (i, (label, act)) in items.iter().enumerate() {
                    let rh = 32.0 * s;
                    if pop.hover == Some(PopHit::Item(i)) {
                        rrect(win, 6.0 * s, y, w - 12.0 * s, rh, 8.0 * s, Color::rgba(61, 174, 233, 70));
                    }
                    let c = if matches!(act, MenuAct::Close(_)) { Color::rgb(0xff, 0x8a, 0x8a) } else { WHITE };
                    text(win, &f.regular, label, 13.0 * s, 18.0 * s, y + 8.0 * s, c);
                    pop.hits.push((0.0, y, w, rh, PopHit::Item(i)));
                    y += rh;
                }
            }
            PopKind::Quick => {
                let pad = 18.0 * s;
                let c = now();
                text(win, &f.semibold, &c.hm(), 24.0 * s, pad, 14.0 * s, WHITE);
                text(win, &f.regular, &c.long_date(), 12.0 * s, pad, 48.0 * s, white(0.65));

                // Volume
                let vy = 78.0 * s;
                text(win, &f.medium, "Volume", 12.0 * s, pad, vy, white(0.65));
                let ry = vy + 34.0 * s;
                match volume() {
                    Some(v) => {
                        let mh = pop.hover == Some(PopHit::Mute);
                        if mh { circle(win, pad + 8.0 * s, ry, 15.0 * s, white(0.10)); }
                        volume_glyph(win, pad + 6.0, ry, white(if v == 0 { 0.4 } else { 0.9 }));
                        pop.hits.push((pad - 8.0 * s, ry - 16.0 * s, 32.0 * s, 32.0 * s, PopHit::Mute));
                        let (sx, sw) = (pad + 34.0 * s, w - pad * 2.0 - 34.0 * s - 44.0 * s);
                        rrect(win, sx, ry - 2.0 * s, sw, 4.0 * s, 2.0 * s, white(0.18));
                        let fx = sw * v as f32 / 100.0;
                        rrect(win, sx, ry - 2.0 * s, fx, 4.0 * s, 2.0 * s, ACCENT);
                        circle(win, sx + fx, ry, 8.0 * s, WHITE);
                        pop.hits.push((sx - 8.0 * s, ry - 14.0 * s, sw + 16.0 * s, 28.0 * s, PopHit::Slider));
                        let vt = format!("{}%", v);
                        text(win, &f.regular, &vt, 12.0 * s, w - pad - text_w(&f.regular, &vt, 12.0 * s), ry - 8.0 * s, white(0.8));
                    }
                    None => { text(win, &f.regular, "No audio device", 13.0 * s, pad, ry - 9.0 * s, white(0.5)); }
                }

                // Session buttons
                let by = h - 18.0 * s - 46.0 * s;
                rrect(win, pad, by - 14.0 * s, w - pad * 2.0, 1.0, 0.5, white(0.12));
                let gap = 8.0 * s;
                let bw = (w - pad * 2.0 - gap * 2.0) / 3.0;
                for (k, (label, hit)) in [("Log out", PopHit::Logout), ("Restart", PopHit::Restart), ("Shut down", PopHit::Shutdown)].iter().enumerate() {
                    let bx = pad + k as f32 * (bw + gap);
                    let hov = pop.hover == Some(*hit);
                    let bg = if hov && *hit == PopHit::Shutdown { Color::rgba(229, 72, 77, 200) } else if hov { white(0.16) } else { white(0.08) };
                    rrect(win, bx, by, bw, 46.0 * s, 10.0 * s, bg);
                    let gx = bx + bw / 2.0;
                    match hit {
                        PopHit::Restart => restart_glyph(win, gx, by + 15.0 * s, white(0.9)),
                        PopHit::Shutdown => power_glyph(win, gx, by + 15.0 * s, white(0.9)),
                        _ => { seg(win, gx - 4.0 * s, by + 15.0 * s, gx + 5.0 * s, by + 15.0 * s, 1.6 * s, white(0.9)); seg(win, gx + 2.0 * s, by + 11.0 * s, gx + 5.0 * s, by + 15.0 * s, 1.6 * s, white(0.9)); seg(win, gx + 2.0 * s, by + 19.0 * s, gx + 5.0 * s, by + 15.0 * s, 1.6 * s, white(0.9)); rrect_border(win, gx - 7.0 * s, by + 8.0 * s, 7.0 * s, 14.0 * s, 1.5 * s, white(0.9)); }
                    }
                    let lw = text_w(&f.regular, label, 11.0 * s);
                    text(win, &f.regular, label, 11.0 * s, gx - lw / 2.0, by + 27.0 * s, white(0.85));
                    pop.hits.push((bx, by, bw, 46.0 * s, *hit));
                }
            }
        }
        win.sync();
    }

    fn pop_hit(&self, x: i32, y: i32) -> Option<PopHit> {
        let pop = self.pop.as_ref()?;
        let (x, y) = (x as f32, y as f32);
        pop.hits.iter().find(|r| x >= r.0 && x < r.0 + r.2 && y >= r.1 && y < r.1 + r.3).map(|r| r.4)
    }

    fn slider_to(&mut self, x: i32) {
        let s = self.s;
        let Some(pop) = self.pop.as_ref() else { return };
        let w = pop.win.width() as f32;
        let pad = 18.0 * s;
        let (sx, sw) = (pad + 34.0 * s, w - pad * 2.0 - 34.0 * s - 44.0 * s);
        let v = ((x as f32 - sx) / sw * 100.0).round() as i32;
        set_volume(v);
        self.draw_pop();
    }

    /// Handles a popup event; returns false to end the session.
    fn pop_event(&mut self, e: EventOption, m: &mut (i32, i32, bool)) -> bool {
        match e {
            EventOption::Mouse(me) => {
                (m.0, m.1) = (me.x, me.y);
                if self.pop.as_ref().is_some_and(|p| p.drag) {
                    self.slider_to(me.x);
                    return true;
                }
                let hv = self.pop_hit(me.x, me.y);
                let changed = self.pop.as_mut().is_some_and(|p| std::mem::replace(&mut p.hover, hv) != hv);
                if changed { self.draw_pop(); }
            }
            EventOption::Button(b) => {
                let pressed = b.left && !m.2;
                let released = !b.left && m.2;
                m.2 = b.left;
                if released {
                    if let Some(p) = self.pop.as_mut() { p.drag = false; }
                }
                if !pressed {
                    return true;
                }
                match self.pop_hit(m.0, m.1) {
                    Some(PopHit::Slider) => {
                        if let Some(p) = self.pop.as_mut() { p.drag = true; }
                        self.slider_to(m.0);
                    }
                    Some(PopHit::Mute) => {
                        let v = volume().unwrap_or(0);
                        if v > 0 { self.vol_restore = v; set_volume(0) } else { set_volume(self.vol_restore.max(10)) }
                        self.draw_pop();
                        self.draw();
                    }
                    Some(PopHit::Logout) => return self.run(Action::Logout),
                    Some(PopHit::Restart) => return self.run(Action::Restart),
                    Some(PopHit::Shutdown) => return self.run(Action::Shutdown),
                    Some(PopHit::Item(i)) => {
                        let act = match self.pop.as_ref().map(|p| &p.kind) {
                            Some(PopKind::Menu(items)) => items.get(i).map(|it| it.1.clone()),
                            _ => None,
                        };
                        self.close_pop();
                        if let Some(act) = act { self.menu_act(act); }
                    }
                    None => {}
                }
            }
            EventOption::Key(k) if k.pressed && k.scancode == orbclient::K_ESC => self.close_pop(),
            EventOption::Focus(f) if !f.focused => self.close_pop(),
            _ => {}
        }
        true
    }

    fn menu_act(&mut self, act: MenuAct) {
        match act {
            MenuAct::Launch(a) => self.launch(&a),
            MenuAct::Pin(a) => { self.pins.push(a); store_pins(&self.pins); }
            MenuAct::Unpin(i) => { if i < self.pins.len() { self.pins.remove(i); store_pins(&self.pins); } }
            MenuAct::Move(i, d) => {
                let j = i as i32 + d;
                if j >= 0 && (j as usize) < self.pins.len() { self.pins.swap(i, j as usize); store_pins(&self.pins); }
            }
            MenuAct::Close(ids) => { let fd = self.fd(); for id in ids { win_cmd(fd, 'C', id); } }
        }
        self.build_tiles();
        self.draw();
    }

    // ---- command bar ----

    fn open_cmd(&mut self) {
        if self.cmd.is_some() {
            return;
        }
        self.close_pop();
        let x = (self.sw - (BAR_W as f32 * self.s) as u32) as i32 / 2;
        let y = (self.sh as f32 * 0.16) as i32;
        let Some(win) = Window::new_flags(x, y, (BAR_W as f32 * self.s) as u32, 100, "Command bar",
            &[WindowFlag::Async, WindowFlag::Borderless, WindowFlag::Transparent, WindowFlag::Front]) else { return };
        self.cmd = Some(CmdBar { win, query: String::new(), sel: 0, rows: Vec::new() });
        self.update_rows();
    }

    fn update_rows(&mut self) {
        let Some(cmd) = self.cmd.as_mut() else { return };
        let q = cmd.query.trim().to_lowercase();
        let mut rows = Vec::new();
        let app_row = |section, a: &App| Row { section, title: a.name.clone(), kind: "Application".into(), glyph: a.glyph, color: a.color, action: Action::Exec(a.exec.clone()) };
        if q.is_empty() {
            let src = if self.recent.is_empty() { &self.pins } else { &self.recent };
            for a in src.iter().filter(|a| a.exec != "@ask") {
                rows.push(app_row("Recent", a));
            }
        } else {
            for a in self.apps.iter().chain(self.pins.iter()).filter(|a| a.exec != "@ask" && a.name.to_lowercase().contains(&q)).take(6) {
                if !rows.iter().any(|r: &Row| matches!(&r.action, Action::Exec(e) if *e == a.exec)) {
                    rows.push(app_row("Apps", a));
                }
            }
            for (path, is_dir) in find_files(&q, 4) {
                let name = path.rsplit('/').next().unwrap_or(&path).to_string();
                let home = std::env::var("HOME").unwrap_or_default();
                let shown = path.replacen(&home, "~", 1);
                let exec = if is_dir { format!("cosmic-files {}", path) } else { format!("launcher {}", path) };
                let (glyph, color) = if is_dir { (Glyph::Files, ACCENT) } else { (Glyph::Editor, Color::rgb(0x4b, 0x55, 0x63)) };
                rows.push(Row { section: "Files", title: name, kind: shown, glyph, color, action: Action::Exec(exec) });
            }
            for (title, action) in [("Log out", Action::Logout), ("Restart", Action::Restart), ("Shut down", Action::Shutdown)] {
                if title.to_lowercase().contains(&q) {
                    rows.push(Row { section: "Actions", title: title.into(), kind: "System".into(), glyph: Glyph::Settings, color: Color::rgb(0x6b, 0x72, 0x80), action });
                }
            }
            rows.push(Row { section: "Ask AI", title: format!("Ask AI: {}", cmd.query.trim()), kind: "Tab".into(), glyph: Glyph::Ai, color: VIOLET, action: Action::Ask(cmd.query.trim().into()) });
        }
        cmd.sel = cmd.sel.min(rows.len().saturating_sub(1));
        cmd.rows = rows;
        self.draw_cmd();
    }

    fn draw_cmd(&mut self) {
        let s = self.s;
        let Some(cmd) = self.cmd.as_mut() else { return };
        let f = &self.fonts;
        // Height from content: input row, rows with section headers, footer.
        let (input_h, row_h, head_h, foot_h) = (52.0 * s, 36.0 * s, 26.0 * s, 34.0 * s);
        let mut list_h = 8.0 * s;
        let mut last = "";
        for r in &cmd.rows {
            if r.section != last { list_h += head_h; last = r.section; }
            list_h += row_h;
        }
        list_h += 6.0 * s;
        let total = (input_h + list_h + foot_h + 12.0 * s).ceil();
        let w = cmd.win.width() as f32;
        if cmd.win.height() != total as u32 {
            cmd.win.set_size(w as u32, total as u32);
        }
        let (ox, oy) = (cmd.win.x(), cmd.win.y());
        let win = &mut cmd.win;
        for c in win.data_mut() { *c = Color::rgba(0, 0, 0, 0); }
        glass(win, &self.backdrop, ox, oy, 0.0, 0.0, w, total, 14.0 * s, Color::rgba(16, 18, 26, 125));

        // Input row.
        search_glyph(win, 22.0 * s, input_h / 2.0, white(0.75));
        let tx = 40.0 * s;
        if cmd.query.is_empty() {
            text(win, &f.regular, "Search apps, files, or ask anything", 15.0 * s, tx, input_h / 2.0 - 10.0 * s, white(0.55));
            rrect(win, tx - 1.0, input_h / 2.0 - 9.0 * s, 1.5 * s, 18.0 * s, 0.5, ACCENT);
        } else {
            let qw = text(win, &f.regular, &cmd.query, 15.0 * s, tx, input_h / 2.0 - 10.0 * s, WHITE);
            rrect(win, tx + qw + 2.0, input_h / 2.0 - 9.0 * s, 1.5 * s, 18.0 * s, 0.5, ACCENT);
        }

        // Results on a solid surface.
        let (lx, ly, lw) = (6.0 * s, input_h, w - 12.0 * s);
        rrect(win, lx, ly, lw, list_h, 10.0 * s, Color::rgba(22, 24, 32, 245));
        let mut y = ly + 8.0 * s;
        let mut last = "";
        for (i, r) in cmd.rows.iter().enumerate() {
            if r.section != last {
                text(win, &f.semibold, r.section, 11.0 * s, lx + 12.0 * s, y + 8.0 * s, white(0.55));
                y += head_h;
                last = r.section;
            }
            if i == cmd.sel {
                rrect(win, lx + 4.0 * s, y, lw - 8.0 * s, row_h, 8.0 * s, Color::rgba(61, 174, 233, 64));
            }
            app_icon(win, f, lx + 12.0 * s, y + 7.0 * s, 22.0 * s, r.glyph, r.color);
            let mut title = r.title.clone();
            while title.len() > 4 && text_w(&f.regular, &title, 13.0 * s) > lw * 0.6 { title.pop(); }
            text(win, &f.regular, &title, 13.0 * s, lx + 44.0 * s, y + 10.0 * s, WHITE);
            let kw = text_w(&f.regular, &r.kind, 11.0 * s);
            text(win, &f.regular, &r.kind, 11.0 * s, lx + lw - 14.0 * s - kw, y + 12.0 * s, white(0.55));
            y += row_h;
        }

        // Footer: shortcuts.
        let mut fx = 14.0 * s;
        let fy = total - foot_h + 4.0 * s;
        for (key, label) in [("Enter", "Open"), ("Tab", "Ask AI"), ("Esc", "Close")] {
            let kw = text_w(&f.medium, key, 11.0 * s) + 12.0 * s;
            rrect(win, fx, fy + 4.0 * s, kw, 20.0 * s, 5.0 * s, white(0.10));
            text(win, &f.medium, key, 11.0 * s, fx + 6.0 * s, fy + 7.0 * s, white(0.85));
            fx += kw + 6.0 * s;
            fx += text(win, &f.regular, label, 11.0 * s, fx, fy + 7.0 * s, white(0.7)) + 16.0 * s;
        }
        win.sync();
    }

    /// Returns false when the session should end.
    fn run(&mut self, action: Action) -> bool {
        self.cmd = None;
        self.close_pop();
        match action {
            Action::Exec(e) => {
                let app = self.apps.iter().chain(self.pins.iter()).find(|a| a.exec == e).cloned().unwrap_or_else(|| App::new(&e, &e));
                self.launch(&app);
            }
            Action::Ask(q) if !q.is_empty() => {
                let script = format!("ai {}; echo; printf 'Press Enter to close'; read x", quote(&q));
                if let Ok(c) = Command::new(terminal()).args(["sh", "-c", &script]).spawn() {
                    self.children.push(("@ask".into(), c));
                    self.pending.push(("@ask".into(), Instant::now()));
                }
            }
            Action::Ask(_) => {}
            Action::Logout => return false,
            Action::Restart => { spawn("shutdown -r"); }
            Action::Shutdown => { spawn("shutdown"); }
        }
        true
    }

    /// Handles a key in the command bar; returns false to end the session.
    fn cmd_event(&mut self, e: EventOption) -> bool {
        let Some(cmd) = self.cmd.as_mut() else { return true };
        match e {
            EventOption::TextInput(t) if !t.character.is_control() => {
                cmd.query.push(t.character);
                cmd.sel = 0;
                self.update_rows();
            }
            EventOption::Key(k) if k.pressed => match k.scancode {
                orbclient::K_ESC => self.cmd = None,
                orbclient::K_BKSP => { cmd.query.pop(); cmd.sel = 0; self.update_rows(); }
                orbclient::K_UP => { cmd.sel = cmd.sel.saturating_sub(1); self.draw_cmd(); }
                orbclient::K_DOWN => { cmd.sel = (cmd.sel + 1).min(cmd.rows.len().saturating_sub(1)); self.draw_cmd(); }
                orbclient::K_ENTER => {
                    if let Some(r) = cmd.rows.get(cmd.sel).cloned() { return self.run(r.action); }
                }
                orbclient::K_TAB => {
                    let q = cmd.query.trim().to_string();
                    return self.run(Action::Ask(q));
                }
                _ => {}
            },
            EventOption::Focus(f) if !f.focused => self.cmd = None,
            _ => {}
        }
        true
    }
}

/// Files and folders under $HOME (two levels) whose name contains `q`.
fn find_files(q: &str, max: usize) -> Vec<(String, bool)> {
    let mut out = Vec::new();
    let Ok(home) = std::env::var("HOME") else { return out };
    let mut dirs = vec![(home, 0)];
    while let Some((d, depth)) = dirs.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if name.starts_with('.') { continue; }
            let path = format!("{}/{}", d, name);
            let is_dir = e.file_type().map(|t| t.is_dir()).unwrap_or(false);
            if name.to_lowercase().contains(q) {
                out.push((path.clone(), is_dir));
                if out.len() >= max { return out; }
            }
            if is_dir && depth < 1 { dirs.push((path, depth + 1)); }
        }
    }
    out
}

fn main() {
    let (sw, sh) = orbclient::get_display_size().expect("iskra-panel: no display");
    let s = ((sh / 1600) + 1) as f32;
    let (x, y, w, h) = Panel::geometry(sw, sh, s);
    // The panel window must exist before any other window of the session: Orbital sends
    // Super+key events to the oldest window. Front keeps it above app windows (and out of
    // the window list).
    let win = Window::new_flags(x, y, w, h, "Panel", &[WindowFlag::Async, WindowFlag::Borderless, WindowFlag::Transparent, WindowFlag::Front])
        .expect("iskra-panel: failed to open window");
    let wp = wallpaper_path(None);
    let mut children = Vec::new();
    if let Ok(c) = Command::new("background").args([&wp, "zoom"]).spawn() {
        children.push(("background".to_string(), c));
    }
    let backdrop = frost(&wallpaper(&wp, sw, sh), 20.0, 0.85);
    let mut p = Panel {
        sw, sh, s, win, backdrop, fonts: Fonts::load(), pins: pins_or_default(), apps: all_apps(), recent: Vec::new(),
        children, wins: Vec::new(), owner: HashMap::new(), pending: Vec::new(), tiles: Vec::new(),
        hover: Hit::None, hits: Vec::new(), cmd: None, pop: None, pop_closed: Instant::now(), pop_gen: 0, vol_restore: 50,
        pins_file: panel_config_path().and_then(|p| std::fs::read_to_string(p).ok()),
        wp: (wp.clone(), file_len(&wp)), offset: utc_offset(),
    };
    p.refresh();
    p.build_tiles();
    p.draw();

    user_data! { enum Ev { Panel, Cmd, Pop, Tick } }
    let queue = EventQueue::<Ev>::new().expect("event queue");
    let mut timer = Timer::new().expect("timer");
    queue.subscribe(p.win.as_raw_fd() as usize, Ev::Panel, event::EventFlags::READ).unwrap();
    queue.subscribe(timer.0.as_raw_fd() as usize, Ev::Tick, event::EventFlags::READ).unwrap();
    // ponytail: the window list is polled; an Orbital "windows changed" event would make it instant.
    const TICK_MS: u64 = 400;
    timer.arm(TICK_MS);
    let (mut cmd_fd, mut pop_fd): (Option<usize>, Option<(usize, u64)>) = (None, None);
    let mut last_min = now().min;
    let (mut mx, mut my, mut left, mut right) = (-1, -1, false, false);
    let mut pm = (-1, -1, false);

    'events: for ev in queue.iter() {
        let Ok(ev) = ev else { break };
        match ev.user_data {
            Ev::Tick => {
                p.children.retain_mut(|(_, c)| matches!(c.try_wait(), Ok(None)));
                let changed = p.refresh() | p.reload_settings();
                if changed || now().min != last_min {
                    last_min = now().min;
                    p.draw();
                }
                timer.arm(TICK_MS);
            }
            Ev::Panel => {
                let events: Vec<_> = p.win.events().collect();
                for e in events {
                    if e.code >= 0x1000_0000 {
                        // Super+key, forwarded by Orbital (see orbital's scheme.rs).
                        let mut se = e;
                        se.code -= 0x1000_0000;
                        if let EventOption::Key(k) = se.to_option() {
                            if k.pressed {
                                match k.scancode {
                                    orbclient::K_SPACE => if p.cmd.is_some() { p.cmd = None } else { p.open_cmd() },
                                    orbclient::K_T => p.launch(&App::new("Terminal", terminal())),
                                    orbclient::K_F => p.launch(&App::new("Files", "cosmic-files")),
                                    orbclient::K_B => p.launch(&if exists("iskra-chromium") { App::new("Chromium", "iskra-chromium") } else { App::new("Browser", "netsurf-fb") }),
                                    _ => {}
                                }
                            }
                        }
                        continue;
                    }
                    match e.to_option() {
                        EventOption::Mouse(m) => {
                            (mx, my) = (m.x, m.y);
                            let hv = p.hit(mx);
                            if hv != p.hover { p.hover = hv; p.draw(); }
                        }
                        EventOption::Hover(hv) if !hv.entered => { if p.hover != Hit::None { p.hover = Hit::None; p.draw(); } }
                        EventOption::Button(b) => {
                            // A popup that lost focus to this click has just closed: don't reopen it.
                            let just_closed = p.pop_closed.elapsed().as_millis() < 250;
                            if b.left && !left && my >= 0 {
                                match p.hit(mx) {
                                    Hit::Spark => if p.cmd.is_some() { p.cmd = None } else { p.open_cmd() },
                                    Hit::Tile(i) => { p.close_pop(); p.click_tile(i); }
                                    Hit::Tray => if p.pop.is_some() { p.close_pop() } else if !just_closed { p.open_quick() },
                                    Hit::None => p.close_pop(),
                                }
                                p.draw();
                            }
                            if b.right && !right && my >= 0 {
                                if let Hit::Tile(i) = p.hit(mx) { p.open_menu(i); p.draw(); }
                            }
                            (left, right) = (b.left, b.right);
                        }
                        EventOption::Screen(se) => {
                            p.sw = se.width;
                            p.sh = se.height;
                            let (x, y, w, h) = Panel::geometry(se.width, se.height, p.s);
                            p.win.set_pos(x, y);
                            p.win.set_size(w, h);
                            p.backdrop = frost(&wallpaper(&wallpaper_path(None), se.width, se.height), 20.0, 0.85);
                            p.draw();
                        }
                        EventOption::Quit(_) => break 'events,
                        _ => {}
                    }
                }
            }
            Ev::Cmd => {
                let events: Vec<EventOption> = match p.cmd.as_mut() {
                    Some(c) => c.win.events().map(|e| e.to_option()).collect(),
                    None => Vec::new(),
                };
                for e in events {
                    if !p.cmd_event(e) { break 'events; }
                }
            }
            Ev::Pop => {
                let events: Vec<EventOption> = match p.pop.as_mut() {
                    Some(w) => w.win.events().map(|e| e.to_option()).collect(),
                    None => Vec::new(),
                };
                for e in events {
                    if !p.pop_event(e, &mut pm) { break 'events; }
                }
            }
        }
        // Keep the command bar's and popup's windows subscribed while they are open.
        let fd = p.cmd.as_ref().map(|c| c.win.as_raw_fd() as usize);
        if fd != cmd_fd {
            if let Some(old) = cmd_fd { let _ = queue.unsubscribe(old); }
            if let Some(new) = fd { let _ = queue.subscribe(new, Ev::Cmd, event::EventFlags::READ); }
            cmd_fd = fd;
            p.draw();
        }
        let fd = p.pop.as_ref().map(|c| (c.win.as_raw_fd() as usize, p.pop_gen));
        if fd != pop_fd {
            if let Some((old, _)) = pop_fd { let _ = queue.unsubscribe(old); }
            if let Some((new, _)) = fd { let _ = queue.subscribe(new, Ev::Pop, event::EventFlags::READ); }
            pop_fd = fd;
            pm = (-1, -1, false);
            p.draw();
        }
    }

    // Log out: close everything this session started.
    for (_, c) in p.children.iter_mut() {
        let _ = c.kill();
        let _ = c.wait();
    }
}
