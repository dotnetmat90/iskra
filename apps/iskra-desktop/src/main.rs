//! iskra-desktop: the Wayland desktop shell. One iced daemon with a layer surface per part: the
//! top bar, the dock, and the launcher, calendar and quick settings while they are open. iskra-comp frosts
//! what is behind them (by their "iskra-" namespace), so here the glass is only a translucent
//! tint. Windows are listed and controlled through iskra-comp's control socket (its control.rs).

mod icons;

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::time::{Duration, Instant};

use iced::event::{self, wayland::LayerEvent, PlatformSpecific};
use iced::platform_specific::runtime::wayland::layer_surface::{IcedMargin, SctkLayerSurfaceSettings};
use iced::platform_specific::shell::commands::layer_surface::{
    destroy_layer_surface, get_layer_surface, set_size, Anchor, KeyboardInteractivity, Layer,
};
use iced::widget::{
    button, column, container, horizontal_space, mouse_area, row, scrollable, slider, svg, text, text_input,
    vertical_space, Column, Row,
};
use iced::window::Id;
use iced::{alignment, border, keyboard, Background, Border, Color, Element, Event, Font, Length, Subscription, Task, Theme};

/// The dock: its height, and the width of each app and of everything else in it.
const PANEL_H: u32 = 64;
const TILE_W: u32 = 54;
const DOCK_REST: u32 = TILE_W + 13 + 16;
/// Pinned to the dock, in this order, if they are installed.
const PINNED: [Kind; 5] = [Kind::Files, Kind::Web, Kind::Terminal, Kind::Editor, Kind::Settings];
/// How long an app may take to open its window before the dock stops waiting for it.
const STARTING: Duration = Duration::from_secs(45);
const TOP_H: u32 = 32;
const GAP: i32 = 8;
const ACCENT: Color = Color::from_rgb(0.239, 0.682, 0.914); // #3daee9
const VOLUME: &str = "/scheme/audio/volume";
const COLUMNS: usize = 6;

use icons::Kind;

#[derive(Debug, Clone, PartialEq)]
struct Window {
    id: u64,
    active: bool,
    minimized: bool,
    app: String,
    title: String,
}

#[derive(Debug, Clone)]
struct AppEntry {
    name: String,
    exec: String,
    icon: svg::Handle,
    kind: Kind,
}

/// One icon in the dock: an app (pinned or not), its windows, or both.
struct Tile {
    app: Option<usize>,
    windows: Vec<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Popup {
    Launcher,
    Calendar,
    Settings,
}

struct App {
    panel: Id,
    top: Id,
    popup: Option<(Popup, Id)>,
    search: text_input::Id,
    query: String,
    time: String,
    date: String,
    volume: Option<u8>,
    /// What iskra-vmmd says about the driver VM; None without iskra-vmmd.
    drivers: Option<String>,
    apps: Vec<AppEntry>,
    windows: Vec<Window>,
    /// Commands started from here whose window has not opened yet.
    starting: Vec<(String, Instant)>,
    dock_w: u32,
    control: Control,
    super_taps: Option<u32>,
    /// Commands for the process that starts apps (see `start_apps`).
    launcher_in: ChildStdin,
    icons: Icons,
}

struct Icons {
    spark: svg::Handle,
    volume: svg::Handle,
    network: svg::Handle,
    power: svg::Handle,
    restart: svg::Handle,
    logout: svg::Handle,
}

#[derive(Debug, Clone)]
enum Message {
    Tick,
    Tile(usize),
    Changed(Option<u32>, Vec<Window>),
    Toggle(Popup),
    Focused(Id),
    Unfocused(Id),
    ClosePopup,
    Query(String),
    Launch(String),
    LaunchFirst,
    CloseWindows(Vec<u64>),
    Volume(u8),
    Drivers(Option<String>),
    LogOut,
}

fn white(a: f32) -> Color {
    Color::from_rgba(1.0, 1.0, 1.0, a)
}

/// The tint and hairline border of a glass surface. The radii match iskra-comp's output.rs.
fn glass(radius: f32) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        background: Some(Background::Color(Color::from_rgba(0.075, 0.085, 0.12, 0.62))),
        border: Border { color: white(if radius > 0.0 { 0.12 } else { 0.0 }), width: 1.0, radius: border::radius(radius) },
        text_color: Some(white(0.95)),
        ..Default::default()
    }
}

/// A flat button that lights up under the pointer; `lit` keeps a light background.
fn flat(lit: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let a = match status {
            button::Status::Hovered => 0.14,
            button::Status::Pressed => 0.22,
            _ if lit => 0.1,
            _ => 0.0,
        };
        button::Style {
            background: Some(Background::Color(white(a))),
            text_color: white(0.95),
            border: Border { radius: border::radius(12.0), ..Default::default() },
            ..Default::default()
        }
    }
}

fn icon<'a>(handle: &svg::Handle, size: f32) -> Element<'a, Message> {
    svg(handle.clone()).width(size).height(size).into()
}

/// Launchable apps: orbutils' /usr/share/ui/apps and .desktop files (as in the Orbital shell).
fn apps() -> Vec<AppEntry> {
    let mut out: Vec<AppEntry> = Vec::new();
    for dir in ["/usr/share/ui/apps", "/usr/share/applications"] {
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let Ok(s) = std::fs::read_to_string(entry.path()) else { continue };
            let (mut name, mut exec, mut hidden) = (None, None, false);
            for line in s.lines() {
                match line.split_once('=') {
                    Some(("name" | "Name", v)) if name.is_none() => name = Some(v.to_string()),
                    Some(("binary", v)) => exec = Some(v.to_string()),
                    Some(("Exec", v)) if exec.is_none() => {
                        let words: Vec<_> = v.split_whitespace().filter(|w| !w.starts_with('%')).collect();
                        exec = Some(words.join(" "));
                    }
                    Some(("NoDisplay", "true")) => hidden = true,
                    _ => {}
                }
                if line.starts_with('[') && line != "[Desktop Entry]" {
                    break; // the actions' own sections
                }
            }
            if let (Some(name), Some(exec), false) = (name, exec, hidden) {
                if !out.iter().any(|a| a.name == name) {
                    let icon = svg::Handle::from_memory(icons::for_app(&name));
                    let kind = icons::kind(&name);
                    out.push(AppEntry { name, exec, icon, kind });
                }
            }
        }
    }
    // One app of each main kind, under a plain name; COSMIC's rather than a simpler one.
    out.sort_by_key(|a| !a.exec.contains("cosmic"));
    for (kind, name) in [(Kind::Files, "Files"), (Kind::Terminal, "Terminal"), (Kind::Editor, "Text Editor")] {
        let mut first = true;
        out.retain_mut(|a| {
            if a.kind != kind {
                return true;
            }
            a.name = name.to_string();
            std::mem::take(&mut first)
        });
    }
    out.sort_by_key(|a| a.name.to_lowercase());
    out
}

/// Year, month (1-12) and day of a day counted from 1970-01-01 (Howard Hinnant's algorithm).
fn civil(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + (month <= 2) as i64, month, doy - (153 * mp + 2) / 5 + 1)
}

/// The month that the day `today` is in: its first day, its weekday (0 = Monday) and its length.
fn month_of(today: i64) -> (i64, i64, i64) {
    let first = today - (civil(today).2 - 1);
    let next = (28..=31).find(|n| civil(first + n).2 == 1).unwrap_or(31);
    (first, (first + 3).rem_euclid(7), next)
}

/// Local seconds since 1970 from the fixed UTC offset the Orbital shell uses ("+01:00").
fn local_now() -> i64 {
    let home = std::env::var("HOME").unwrap_or_default();
    let offset = std::fs::read_to_string(format!("{home}/.config/iskra/utc-offset"))
        .or_else(|_| std::fs::read_to_string("/etc/iskra/utc-offset"))
        .unwrap_or_default();
    let offset = offset.trim();
    let minutes = offset.get(1..).and_then(|o| o.split_once(':')).and_then(|(h, m)| {
        Some(h.parse::<i64>().ok()? * 60 + m.parse::<i64>().ok()?)
    });
    let sign = if offset.starts_with('-') { -1 } else { 1 };
    let utc = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
    utc + sign * minutes.unwrap_or(0) * 60
}

const MONTHS: [&str; 12] = [
    "January", "February", "March", "April", "May", "June", "July", "August", "September", "October",
    "November", "December",
];

/// The time and date shown in the top bar.
fn clock() -> (String, String) {
    let t = local_now();
    let (days, secs) = (t.div_euclid(86_400), t.rem_euclid(86_400));
    let (_, month, day) = civil(days);
    const DAYS: [&str; 7] = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"];
    (
        format!("{:02}:{:02}", secs / 3600, secs / 60 % 60),
        format!("{} {day} {}", DAYS[days.rem_euclid(7) as usize], &MONTHS[month as usize - 1][..3]),
    )
}

fn volume() -> Option<u8> {
    std::fs::read_to_string(VOLUME).ok()?.trim().parse().ok()
}

/// Connection to iskra-comp's control socket, made again when it fails.
#[derive(Default)]
struct Control(Option<BufReader<UnixStream>>);

impl Control {
    /// Sends one request and returns its reply's lines.
    fn request(&mut self, line: &str) -> Option<Vec<String>> {
        if self.0.is_none() {
            let path = std::env::var("ISKRA_COMP_SOCKET").ok()?;
            self.0 = UnixStream::connect(path).ok().map(BufReader::new);
        }
        let conn = self.0.as_mut()?;
        let mut talk = || -> std::io::Result<Vec<String>> {
            conn.get_mut().write_all(format!("{line}\n").as_bytes())?;
            let mut out = Vec::new();
            loop {
                let mut l = String::new();
                if conn.read_line(&mut l)? == 0 {
                    return Err(std::io::ErrorKind::UnexpectedEof.into());
                }
                match l.trim_end_matches('\n') {
                    "" => return Ok(out),
                    l => out.push(l.to_string()),
                }
            }
        };
        match talk() {
            Ok(reply) => Some(reply),
            Err(err) => {
                eprintln!("iskra-desktop: compositor: {err}");
                self.0 = None;
                None
            }
        }
    }
}

/// Watches the compositor's window list on its own thread, and wakes the shell only when it
/// changes. (Timers in iced are late on Redox while nothing is drawn.)
fn watch() -> impl iced::futures::Stream<Item = Message> {
    iced::stream::channel(8, |mut out| async move {
        std::thread::spawn(move || {
            let mut control = Control::default();
            let mut seen = 0u64;
            loop {
                // Answered when the list changes.
                let Some(reply) = control.request(&format!("wait {seen}")) else {
                    std::thread::sleep(Duration::from_millis(500));
                    continue;
                };
                let mut taps = None;
                let mut windows = Vec::new();
                for line in &reply {
                    if let Some(n) = line.strip_prefix("gen ") {
                        seen = n.parse().unwrap_or(0);
                        continue;
                    }
                    if let Some(n) = line.strip_prefix("super ") {
                        taps = n.parse().ok();
                        continue;
                    }
                    let mut f = line.splitn(5, '\t');
                    let mut next = || f.next().unwrap_or("").to_string();
                    let (id, active, minimized) = (next(), next(), next());
                    if let Ok(id) = id.parse() {
                        let (active, minimized) = (active == "1", minimized == "1");
                        windows.push(Window { id, active, minimized, app: next(), title: next() });
                    }
                }
                let mut message = Message::Changed(taps, windows);
                while let Err(err) = out.try_send(message) {
                    if err.is_disconnected() {
                        return;
                    }
                    message = err.into_inner(); // full
                    std::thread::sleep(Duration::from_millis(20));
                }
            }
        });
        std::future::pending::<()>().await;
    })
}

/// Asks iskra-vmmd about the driver VM now and then, on its own thread (it may answer late).
fn watch_drivers() -> impl iced::futures::Stream<Item = Message> {
    iced::stream::channel(1, |mut out| async move {
        std::thread::spawn(move || {
            let ask = || -> Option<String> {
                let mut conn = UnixStream::connect("/tmp/iskra-vmmd.sock").ok()?;
                conn.write_all(b"status\n").ok()?;
                let mut line = String::new();
                BufReader::new(conn).read_line(&mut line).ok()?;
                Some(line.trim().strip_prefix("driver VM: ")?.to_string())
            };
            let mut last = None;
            loop {
                let now = ask();
                if last.as_ref() != Some(&now) {
                    match out.try_send(Message::Drivers(now.clone())) {
                        Ok(()) => last = Some(now),
                        Err(err) if err.is_disconnected() => return,
                        Err(_) => {} // full: sent again next time
                    }
                }
                std::thread::sleep(Duration::from_secs(5));
            }
        });
        std::future::pending::<()>().await;
    })
}

fn kind_of(w: &Window) -> Kind {
    match icons::kind(&w.app) {
        Kind::Other => icons::kind(&w.title),
        kind => kind,
    }
}

impl App {
    fn new(launcher_in: ChildStdin) -> (Self, Task<Message>) {
        let (panel, top) = (Id::unique(), Id::unique());
        let (time, date) = clock();
        let load = |bytes: Vec<u8>| svg::Handle::from_memory(bytes);
        let mut app = App {
            panel,
            top,
            popup: None,
            search: text_input::Id::unique(),
            query: String::new(),
            time,
            date,
            volume: volume(),
            drivers: None,
            apps: apps(),
            windows: Vec::new(),
            starting: Vec::new(),
            dock_w: 0,
            control: Control::default(),
            super_taps: None,
            launcher_in,
            icons: Icons {
                spark: load(icons::spark()),
                volume: load(icons::volume()),
                network: load(icons::network()),
                power: load(icons::power()),
                restart: load(icons::restart()),
                logout: load(icons::logout()),
            },
        };
        app.dock_w = app.dock_width();
        let open = get_layer_surface(SctkLayerSurfaceSettings {
            id: panel,
            layer: Layer::Top,
            namespace: "iskra-panel".into(),
            // Only the bottom edge: centred, as wide as its icons.
            anchor: Anchor::BOTTOM,
            margin: IcedMargin { top: 0, right: 0, bottom: GAP, left: 0 },
            size: Some((Some(app.dock_w), Some(PANEL_H))),
            exclusive_zone: PANEL_H as i32,
            ..Default::default()
        });
        let open_top = get_layer_surface(SctkLayerSurfaceSettings {
            id: top,
            layer: Layer::Top,
            namespace: "iskra-topbar".into(),
            anchor: Anchor::TOP | Anchor::LEFT | Anchor::RIGHT,
            size: Some((None, Some(TOP_H))),
            exclusive_zone: TOP_H as i32,
            ..Default::default()
        });
        (app, Task::batch([open_top, open]))
    }

    /// The compositor's state changed (sent by `watch`).
    fn changed(&mut self, taps: Option<u32>, windows: Vec<Window>) -> Task<Message> {
        // A new window ends the wait for its app; one of unknown kind, the longest wait.
        for w in windows.iter().filter(|w| !self.windows.iter().any(|old| old.id == w.id)) {
            let kind = kind_of(w);
            let apps = &self.apps;
            let same = |exec: &str| apps.iter().any(|a| a.exec == exec && a.kind == kind);
            let found = self.starting.iter().position(|(exec, _)| same(exec));
            if let Some(i) = found.or((kind == Kind::Other && !self.starting.is_empty()).then_some(0)) {
                self.starting.remove(i);
            }
        }
        self.windows = windows;
        let resize = self.resize_dock();
        let tapped = self.super_taps.is_some() && taps != self.super_taps;
        self.super_taps = taps;
        if tapped { Task::batch([resize, self.toggle(Popup::Launcher)]) } else { resize }
    }

    /// The dock's icons: the pinned apps, then whatever else is open.
    fn tiles(&self) -> Vec<Tile> {
        let pinned = PINNED.iter().filter_map(|k| self.apps.iter().position(|a| a.kind == *k));
        let mut tiles: Vec<Tile> = pinned.map(|i| Tile { app: Some(i), windows: Vec::new() }).collect();
        for (n, w) in self.windows.iter().enumerate() {
            let app = self.app_of(w);
            match tiles.iter_mut().find(|t| t.app.is_some() && t.app == app) {
                Some(t) => t.windows.push(n),
                None => tiles.push(Tile { app, windows: vec![n] }),
            }
        }
        tiles
    }

    fn app_of(&self, w: &Window) -> Option<usize> {
        match kind_of(w) {
            Kind::Other => {
                let name = if w.app.is_empty() { &w.title } else { &w.app }.to_lowercase();
                self.apps.iter().position(|a| !name.is_empty() && name.contains(&a.name.to_lowercase()))
            }
            kind => self.apps.iter().position(|a| a.kind == kind),
        }
    }

    fn dock_width(&self) -> u32 {
        DOCK_REST + self.tiles().len() as u32 * TILE_W
    }

    fn resize_dock(&mut self) -> Task<Message> {
        let w = self.dock_width();
        if w == self.dock_w {
            return Task::none();
        }
        self.dock_w = w;
        set_size(self.panel, Some(w), Some(PANEL_H))
    }

    /// An icon in the dock was clicked: start the app, or show or hide its windows.
    fn tile_clicked(&mut self, n: usize) -> Task<Message> {
        let tiles = self.tiles();
        let Some(tile) = tiles.get(n) else { return Task::none() };
        let windows: Vec<(u64, bool)> =
            tile.windows.iter().map(|i| (self.windows[*i].id, self.windows[*i].active)).collect();
        if windows.is_empty() {
            let exec = tile.app.map(|a| self.apps[a].exec.clone());
            return exec.map_or_else(Task::none, |exec| self.launch(&exec));
        }
        // One window: show or hide it. Several: each click goes to the next one.
        let request = match windows.iter().position(|(_, active)| *active) {
            Some(0) if windows.len() == 1 => format!("minimize {}", windows[0].0),
            Some(i) => format!("activate {}", windows[(i + 1) % windows.len()].0),
            None => format!("activate {}", windows[0].0),
        };
        self.control.request(&request);
        Task::none()
    }

    fn close_popup(&mut self) -> Task<Message> {
        self.query.clear();
        self.popup.take().map_or_else(Task::none, |(_, id)| destroy_layer_surface(id))
    }

    fn toggle(&mut self, popup: Popup) -> Task<Message> {
        let was = self.popup.map(|(p, _)| p);
        let close = self.close_popup();
        if was == Some(popup) {
            return close;
        }
        let id = Id::unique();
        self.popup = Some((popup, id));
        let (namespace, side, size) = match popup {
            Popup::Launcher => {
                self.apps = apps();
                // No edge: in the middle of the screen.
                ("iskra-launcher", Anchor::empty(), (760, 500))
            }
            // Only the top edge: centred, under the clock.
            Popup::Calendar => ("iskra-calendar", Anchor::TOP, (320, 330)),
            Popup::Settings => {
                self.volume = volume();
                ("iskra-settings", Anchor::TOP | Anchor::RIGHT, (400, 250))
            }
        };
        close.chain(get_layer_surface(SctkLayerSurfaceSettings {
            id,
            layer: Layer::Top,
            namespace: namespace.into(),
            keyboard_interactivity: KeyboardInteractivity::Exclusive,
            anchor: side,
            margin: IcedMargin { top: GAP, right: GAP, bottom: GAP, left: GAP },
            size: Some((Some(size.0), Some(size.1))),
            ..Default::default()
        }))
    }

    fn launch(&mut self, exec: &str) -> Task<Message> {
        match writeln!(self.launcher_in, "{exec}") {
            Ok(()) if self.apps.iter().any(|a| a.exec == exec) => {
                self.starting.retain(|(e, _)| e != exec);
                self.starting.push((exec.to_string(), Instant::now()));
            }
            Ok(()) => {}
            Err(err) => eprintln!("iskra-desktop: cannot start {exec}: {err}"),
        }
        self.close_popup()
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Tick => {
                (self.time, self.date) = clock();
                self.starting.retain(|(_, since)| since.elapsed() < STARTING);
            }
            Message::Tile(n) => return self.tile_clicked(n),
            Message::Changed(taps, windows) => return self.changed(taps, windows),
            Message::Toggle(popup) => return self.toggle(popup),
            // Only now can the new surface's search field take the focus.
            Message::Focused(id) if self.popup == Some((Popup::Launcher, id)) => {
                return text_input::focus(self.search.clone());
            }
            // A click elsewhere closes the popup.
            Message::Unfocused(id) if self.popup.is_some_and(|(_, p)| p == id) => return self.close_popup(),
            Message::Focused(_) | Message::Unfocused(_) => {}
            Message::ClosePopup => return self.close_popup(),
            Message::Query(q) => self.query = q,
            Message::Launch(exec) => return self.launch(&exec),
            Message::LaunchFirst => {
                let first = self.found().next().map(|a| a.exec.clone());
                if let Some(exec) = first {
                    return self.launch(&exec);
                }
            }
            Message::CloseWindows(ids) => {
                for id in ids {
                    self.control.request(&format!("close {id}"));
                }
            }
            Message::Drivers(status) => self.drivers = status,
            // The greeter sees the session end and has the compositor end it for every app.
            Message::LogOut => return iced::exit(),
            Message::Volume(v) => {
                self.volume = Some(v);
                let _ = std::fs::write(VOLUME, v.to_string());
            }
        }
        Task::none()
    }

    fn found(&self) -> impl Iterator<Item = &AppEntry> {
        let q = self.query.to_lowercase();
        self.apps.iter().filter(move |a| a.name.to_lowercase().contains(&q))
    }

    fn view(&self, id: Id) -> Element<'_, Message> {
        match self.popup {
            Some((Popup::Launcher, p)) if p == id => self.launcher(),
            Some((Popup::Settings, p)) if p == id => self.settings(),
            Some((Popup::Calendar, p)) if p == id => self.calendar(),
            _ if id == self.panel => self.panel(),
            _ if id == self.top => self.top_bar(),
            _ => horizontal_space().into(),
        }
    }

    fn panel(&self) -> Element<'_, Message> {
        let open = self.popup.is_some_and(|(p, _)| p == Popup::Launcher);
        let start = button(container(icon(&self.icons.spark, 30.0)).center(44))
            .padding(1)
            .style(flat(open))
            .on_press(Message::Toggle(Popup::Launcher));
        let divider = container(horizontal_space()).width(1).height(32).style(|_: &Theme| container::Style {
            background: Some(Background::Color(white(0.14))),
            ..Default::default()
        });

        let tiles = Row::with_children(self.tiles().into_iter().enumerate().map(|(n, tile)| {
            let windows: Vec<&Window> = tile.windows.iter().map(|i| &self.windows[*i]).collect();
            let app = tile.app.map(|a| &self.apps[a]);
            let handle = match app {
                Some(app) => app.icon.clone(),
                None => svg::Handle::from_memory(icons::for_app(windows.first().map_or("", |w| w.title.as_str()))),
            };
            let active = windows.iter().any(|w| w.active);
            let starting = app.is_some_and(|a| self.starting.iter().any(|(exec, _)| *exec == a.exec));
            // Under the icon: nothing, a dot (open), a bar (active), or amber while it starts.
            let (width, color) = match (starting, active, windows.is_empty()) {
                (true, ..) => (18.0, Color::from_rgb(0.95, 0.7, 0.25)),
                (_, true, _) => (18.0, ACCENT),
                (_, _, false) => (5.0, white(0.6)),
                _ => (5.0, Color::TRANSPARENT),
            };
            let mark = container(horizontal_space()).width(width).height(4).style(move |_: &Theme| container::Style {
                background: Some(Background::Color(color)),
                border: Border { radius: border::radius(2.0), ..Default::default() },
                ..Default::default()
            });
            let face = column![icon(&handle, 42.0), mark].spacing(3).align_x(alignment::Horizontal::Center);
            let press = button(container(face).center_x(Length::Fill))
                .width(TILE_W as f32 - 4.0)
                .padding([2, 0])
                .style(flat(active))
                .on_press(Message::Tile(n));
            let ids = windows.iter().map(|w| w.id).collect();
            mouse_area(container(press).center_x(TILE_W as f32)).on_middle_press(Message::CloseWindows(ids)).into()
        }));

        let bar = row![container(start).center_x(TILE_W as f32), divider, tiles]
            .spacing(6)
            .align_y(alignment::Vertical::Center);
        container(bar).center(Length::Fill).style(glass(20.0)).into()
    }

    fn top_bar(&self) -> Element<'_, Message> {
        let open = |p| self.popup.is_some_and(|(q, _)| q == p);
        let active = self.windows.iter().find(|w| w.active);
        let title: String = active.map_or("Iskra", |w| &w.title).chars().take(40).collect();
        let time = button(text(format!("{}   {}", self.date, self.time)).size(13))
            .padding([4, 12])
            .style(flat(open(Popup::Calendar)))
            .on_press(Message::Toggle(Popup::Calendar));
        // Green: the driver VM answers. Amber: it is starting, or starting again.
        let mut tray = row![].spacing(12).align_y(alignment::Vertical::Center);
        if let Some(status) = &self.drivers {
            let up = status.starts_with("up");
            let color = if up { Color::from_rgb(0.3, 0.8, 0.45) } else { Color::from_rgb(0.95, 0.7, 0.25) };
            let dot = container(horizontal_space()).width(8).height(8).style(move |_: &Theme| container::Style {
                background: Some(Background::Color(color)),
                border: Border { radius: border::radius(4.0), ..Default::default() },
                ..Default::default()
            });
            tray = tray.push(
                row![dot, text("Drivers").size(12).color(white(0.85))].spacing(6).align_y(alignment::Vertical::Center),
            );
        }
        let tray = tray.push(icon(&self.icons.network, 17.0)).push(icon(&self.icons.volume, 17.0));
        let tray = button(tray)
            .padding([4, 10])
            .style(flat(open(Popup::Settings)))
            .on_press(Message::Toggle(Popup::Settings));
        // Equal outer parts keep the clock in the middle.
        let side = |e: Element<'static, Message>, x| container(e).width(Length::FillPortion(1)).align_x(x);
        let bar = row![
            side(text(title).size(13).into(), alignment::Horizontal::Left),
            time,
            container(tray).width(Length::FillPortion(1)).align_x(alignment::Horizontal::Right),
        ]
        .align_y(alignment::Vertical::Center)
        .padding([0, 10]);
        container(bar)
            .width(Length::Fill)
            .height(Length::Fill)
            .align_y(alignment::Vertical::Center)
            .style(glass(0.0))
            .into()
    }

    fn calendar(&self) -> Element<'_, Message> {
        let today = local_now().div_euclid(86_400);
        let (year, month, _) = civil(today);
        let (first, weekday, length) = month_of(today);
        let cell = |label: String, color: Color, lit: bool| {
            container(text(label).size(13).color(color)).center_x(Length::FillPortion(1)).padding([7, 0]).style(
                move |_: &Theme| container::Style {
                    background: lit.then_some(Background::Color(ACCENT)),
                    border: Border { radius: border::radius(8.0), ..Default::default() },
                    ..Default::default()
                },
            )
        };
        let names = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
        let mut body = column![
            text(format!("{} {year}", MONTHS[month as usize - 1])).size(17),
            Row::with_children(names.map(|n| cell(n.into(), white(0.6), false).into())),
        ]
        .spacing(4);
        let mut day = first - weekday;
        while day < first + length {
            body = body.push(Row::with_children((day..day + 7).map(|d| {
                let inside = d >= first && d < first + length;
                let label = if inside { (d - first + 1).to_string() } else { String::new() };
                cell(label, white(0.95), d == today).into()
            })));
            day += 7;
        }
        container(body).padding(16).width(Length::Fill).height(Length::Fill).style(glass(20.0)).into()
    }

    fn power(&self) -> Row<'_, Message> {
        let item = |handle, label, message| {
            button(row![icon(handle, 17.0), text(label).size(13)].spacing(8).align_y(alignment::Vertical::Center))
                .padding([8, 12])
                .style(flat(false))
                .on_press(message)
        };
        row![
            item(&self.icons.logout, "Log out", Message::LogOut),
            item(&self.icons.restart, "Restart", Message::Launch("shutdown -r".into())),
            item(&self.icons.power, "Shut down", Message::Launch("shutdown".into()))
        ]
        .spacing(4)
    }

    fn launcher(&self) -> Element<'_, Message> {
        let search = text_input("Search applications", &self.query)
            .id(self.search.clone())
            .on_input(Message::Query)
            .on_submit(Message::LaunchFirst)
            .size(18)
            .padding(14)
            .style(|theme, status| {
                let focused = matches!(status, text_input::Status::Focused);
                let mut style = text_input::default(theme, status);
                style.background = Background::Color(Color::from_rgba(0.0, 0.0, 0.0, 0.28));
                style.border = Border {
                    color: if focused { ACCENT } else { white(0.14) },
                    width: 1.0,
                    radius: border::radius(14.0),
                };
                style
            });

        let found: Vec<_> = self.found().collect();
        let mut grid = Column::new().spacing(6);
        for (r, apps) in found.chunks(COLUMNS).enumerate() {
            let mut line = Row::new().spacing(6);
            for (c, a) in apps.iter().enumerate() {
                let tile = column![icon(&a.icon, 56.0), text(&a.name).size(13)]
                    .spacing(8)
                    .width(Length::Fill)
                    .align_x(alignment::Horizontal::Center);
                // Enter starts the first result of a search.
                let first = r == 0 && c == 0 && !self.query.is_empty();
                line = line.push(
                    button(tile)
                        .width(Length::FillPortion(1))
                        .padding(12)
                        .style(flat(first))
                        .on_press(Message::Launch(a.exec.clone())),
                );
            }
            for _ in apps.len()..COLUMNS {
                line = line.push(horizontal_space().width(Length::FillPortion(1)));
            }
            grid = grid.push(line);
        }
        let heading = match (self.query.is_empty(), found.is_empty()) {
            (true, _) => "All applications",
            (false, false) => "Results",
            (false, true) => "No applications found",
        };
        let footer = row![text("Iskra").size(13).color(white(0.7)), horizontal_space(), self.power()]
            .align_y(alignment::Vertical::Center);
        let body = column![
            search,
            text(heading).size(13).color(white(0.7)),
            scrollable(grid).height(Length::Fill),
            footer
        ]
        .spacing(14);
        container(body).padding(16).width(Length::Fill).height(Length::Fill).style(glass(20.0)).into()
    }

    fn settings(&self) -> Element<'_, Message> {
        let sound: Element<'_, Message> = match self.volume {
            Some(v) => row![
                icon(&self.icons.volume, 20.0),
                slider(0..=100, v, Message::Volume),
                text(format!("{v}%")).size(13).width(40)
            ]
            .spacing(12)
            .align_y(alignment::Vertical::Center)
            .into(),
            None => row![icon(&self.icons.volume, 20.0), text("No sound device").size(13).color(white(0.7))]
                .spacing(12)
                .align_y(alignment::Vertical::Center)
                .into(),
        };
        let body = column![
            text("Quick settings").size(17),
            vertical_space().height(8),
            sound,
            row![
                icon(&self.icons.network, 20.0),
                text(format!("Driver VM: {}", self.drivers.as_deref().unwrap_or("not running")))
                    .size(13)
                    .color(white(0.8))
            ]
            .spacing(12)
            .align_y(alignment::Vertical::Center),
            vertical_space(),
            self.power()
        ]
        .spacing(6);
        container(body).padding(18).width(Length::Fill).height(Length::Fill).style(glass(20.0)).into()
    }
}

fn listen(event: Event, _: event::Status, id: Id) -> Option<Message> {
    match event {
        Event::PlatformSpecific(PlatformSpecific::Wayland(event::wayland::Event::Layer(e, _, id))) => match e {
            LayerEvent::Focused => Some(Message::Focused(id)),
            LayerEvent::Unfocused => Some(Message::Unfocused(id)),
            LayerEvent::Done => None,
        },
        Event::Keyboard(keyboard::Event::KeyPressed {
            key: keyboard::Key::Named(keyboard::key::Named::Escape),
            ..
        }) => {
            let _ = id;
            Some(Message::ClosePopup)
        }
        _ => None,
    }
}

/// The process that starts apps: one command per line on stdin, until the shell exits. It has a
/// single thread and never blocks on a child, so the shell never forks while iced's threads run.
fn start_apps() {
    let mut running: Vec<Child> = Vec::new();
    for line in std::io::stdin().lines().map_while(Result::ok) {
        // Reap the ones that have exited.
        running.retain_mut(|c| matches!(c.try_wait(), Ok(None)));
        let mut words = line.split_whitespace();
        let Some(cmd) = words.next() else { continue };
        match Command::new(cmd).args(words).stdin(Stdio::null()).spawn() {
            Ok(child) => running.push(child),
            Err(err) => eprintln!("iskra-desktop: cannot start {cmd}: {err}"),
        }
    }
}

pub fn main() -> iced::Result {
    if std::env::args().nth(1).as_deref() == Some("--start-apps") {
        start_apps();
        return Ok(());
    }
    // Before iced starts its threads.
    let launcher_in = Command::new("iskra-desktop")
        .arg("--start-apps")
        .stdin(Stdio::piped())
        .spawn()
        .ok()
        .and_then(|mut child| child.stdin.take())
        .expect("cannot start iskra-desktop --start-apps");

    iced::daemon(|_: &App, _: Id| String::from("Iskra"), App::update, App::view)
        .style(|_, _| iced::daemon::Appearance {
            background_color: Color::TRANSPARENT,
            text_color: white(0.95),
            icon_color: white(0.95),
        })
        .theme(|_, _| Theme::Dark)
        .default_font(Font::with_name("Inter"))
        .subscription(|_| {
            Subscription::batch([
                iced::time::every(Duration::from_secs(5)).map(|_| Message::Tick),
                Subscription::run(watch),
                Subscription::run(watch_drivers),
                event::listen_with(listen),
            ])
        })
        .run_with(move || App::new(launcher_in))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calendar_months() {
        assert_eq!(civil(0), (1970, 1, 1));
        assert_eq!(month_of(0), (0, 3, 31)); // Thursday
        let nov_30 = 20_787; // 2026-11-30, a Monday; the 1st was a Sunday
        assert_eq!(civil(nov_30), (2026, 11, 30));
        assert_eq!(month_of(nov_30), (nov_30 - 29, 6, 30));
        let leap_day = 11_016;
        assert_eq!(civil(leap_day), (2000, 2, 29));
        assert_eq!(month_of(leap_day).2, 29);
    }
}
