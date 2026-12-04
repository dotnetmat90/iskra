//! iskra-desktop: the Wayland desktop shell. One iced daemon with a layer surface per part: the
//! top bar, the dock, and the launcher, calendar and quick settings while they are open. iskra-comp frosts
//! what is behind them (by their "iskra-" namespace), so here the glass is only a translucent
//! tint. Windows are listed and controlled through iskra-comp's control socket (its control.rs).

mod ai;
mod config;
mod icons;

use config::Config;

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
    button, checkbox, column, container, horizontal_space, mouse_area, row, scrollable, slider, svg, text, text_input,
    vertical_space, Column, Row,
};
use iced::window::Id;
use iced::{alignment, border, keyboard, Background, Border, Color, Element, Event, Font, Length, Subscription, Task, Theme};

/// The panel's padding, and its buttons after the apps: AI, trash and "show desktop".
const PAD: u32 = 6;
const SIDE_BUTTONS: u32 = 3;
/// What a divider needs, with the row's spacing.
const DIVIDER: u32 = 13;
const TRASH: &str = "cosmic-files --trash";
/// The card and the menu of an app in the panel.
const CARD_W: u32 = 300;
const MENU_W: u32 = 230;
const ROW_H: u32 = 36;
const CARD_ROWS: usize = 8;
/// Pinned to the dock, in this order, if they are installed.
const PINNED: [Kind; 5] = [Kind::Files, Kind::Web, Kind::Terminal, Kind::Editor, Kind::Settings];
/// How long an app may take to open its window before the dock stops waiting for it.
const STARTING: Duration = Duration::from_secs(45);
const TOP_H: u32 = 40;
const TOP_RADIUS: u32 = 12;
const GAP: i32 = 8;
const ACCENT: Color = Color::from_rgb(0.561, 0.549, 1.0); // #8f8cff, from the wallpaper's dusk
const VOLUME: &str = "/scheme/audio/volume";
const COLUMNS: usize = 5;

use icons::Kind;

#[derive(Debug, Clone, PartialEq)]
struct Window {
    id: u64,
    active: bool,
    minimized: bool,
    app: String,
    title: String,
}

impl Window {
    /// The title to show: "Home" for "Home — COSMIC Files", since the app's name is shown too.
    /// (`title` stays whole: it can be all that tells which app this is.)
    fn label(&self) -> &str {
        match self.title.rfind(" — COSMIC ") {
            Some(at) if at > 0 => &self.title[..at],
            _ => &self.title,
        }
    }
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
    Power,
    Ai,
    /// The panel's own settings.
    Panel,
    /// The right-click menu of a tile.
    Menu(usize),
}

/// The launcher's sections.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Section {
    Favorites,
    All,
    Internet,
    Utilities,
    System,
}

impl Section {
    fn has(self, kind: Kind) -> bool {
        match self {
            Section::Favorites => PINNED.contains(&kind),
            Section::All => true,
            Section::Internet => kind == Kind::Web,
            Section::Utilities => matches!(kind, Kind::Files | Kind::Editor | Kind::Other),
            Section::System => matches!(kind, Kind::Terminal | Kind::Settings),
        }
    }
}

/// The AI panel: the chat, what is being written, and the key.
struct Chat {
    key: Option<String>,
    /// The new key while it is entered.
    new_key: Option<String>,
    input: String,
    field: text_input::Id,
    list: iced::id::Id,
    turns: Vec<ai::Turn>,
    note: Option<String>,
    busy: bool,
    /// Counts the questions; answers to older ones are ignored.
    question: u64,
}

struct App {
    config: Config,
    chat: Chat,
    /// As in the compositor's list; more means Settings wants the panel's settings open.
    panel_settings: Option<u32>,
    /// The screen's size, from the compositor.
    screen: (u32, u32),
    section: Section,
    /// The tile under the pointer, and the tile whose card is open. Each change of the first
    /// starts a delay; only the delay started last (`hover_gen`) opens or closes the card.
    hover: Option<usize>,
    card: Option<(usize, Id)>,
    hover_gen: u64,
    /// The tile that was clicked: no card until the pointer has left it.
    clicked: Option<usize>,
    /// CPU use in % and memory use in tenths of a GiB.
    stats: Option<(u64, u64)>,
    /// What "show desktop" minimised.
    hidden: Vec<u64>,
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
    dock_h: u32,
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
    close: svg::Handle,
    minimize: svg::Handle,
    add: svg::Handle,
    window: svg::Handle,
    desktop: svg::Handle,
    star: svg::Handle,
    grid: svg::Handle,
    globe: svg::Handle,
    tools: svg::Handle,
    sliders: svg::Handle,
    user: svg::Handle,
    cpu: svg::Handle,
    memory: svg::Handle,
    trash: svg::Handle,
    sparkles: svg::Handle,
    send: svg::Handle,
}

#[derive(Debug, Clone)]
enum Message {
    Tick,
    Tile(usize),
    Changed(Option<u32>, (u32, u32), u32, Vec<Window>),
    /// A new setting: shown at once; `Saved` when the pointer lets go of it.
    Config(Config),
    Saved,
    /// Both at once, for what is not dragged.
    Switch(Config),
    NewKey(String),
    SaveKey,
    ChangeKey,
    ForgetKey,
    Ask(String),
    Send,
    NewChat,
    Ai(u64, ai::Event),
    Enter(usize),
    Leave(usize),
    /// The pointer left a surface.
    Left(Id),
    HoverDue(u64),
    Activate(Vec<u64>),
    Minimize(Vec<u64>),
    ShowDesktop,
    Stats(u64, u64),
    Section(Section),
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

/// A gradient from the top down.
fn down(top: Color, bottom: Color) -> Background {
    let line = iced::gradient::Linear::new(iced::Radians(std::f32::consts::PI));
    Background::from(line.add_stop(0.0, top).add_stop(1.0, bottom))
}

/// The tint and hairline border of a glass surface. The radii match iskra-comp's output.rs, which
/// also adds the shadow.
fn glass(radius: f32) -> impl Fn(&Theme) -> container::Style {
    tinted(radius, config::COLORS[0], 80)
}

/// Glass with a tint (0xRRGGBB) of this opacity (%).
fn tinted(radius: f32, color: u32, opacity: u32) -> impl Fn(&Theme) -> container::Style {
    let tint = Color { a: opacity as f32 / 100.0, ..rgb(color) };
    let edge = white(0.1 * (opacity as f32 / 50.0).min(1.0));
    move |_| container::Style {
        background: Some(Background::Color(tint)),
        border: Border { color: edge, width: 1.0, radius: border::radius(radius) },
        text_color: Some(white(0.95)),
        ..Default::default()
    }
}

fn rgb(color: u32) -> Color {
    Color::from_rgb8((color >> 16) as u8, (color >> 8) as u8, color as u8)
}

/// Text fields: dark, with a bright edge while they are used.
fn field(theme: &Theme, status: text_input::Status) -> text_input::Style {
    let focused = matches!(status, text_input::Status::Focused);
    let mut style = text_input::default(theme, status);
    style.background = Background::Color(Color::from_rgba(0.0, 0.0, 0.0, 0.28));
    style.border = Border { color: if focused { ACCENT } else { white(0.14) }, width: 1.0, radius: border::radius(12.0) };
    style
}

/// A filled shape: dots, bars, badges and dividers.
fn filled<'a>(w: f32, h: f32, color: Color) -> container::Container<'a, Message> {
    container(horizontal_space()).width(w).height(h).style(move |_: &Theme| container::Style {
        background: Some(Background::Color(color)),
        border: Border { radius: border::radius(w.min(h) / 2.0), ..Default::default() },
        ..Default::default()
    })
}

/// An app in the panel: raised when it has windows, tinted when one of them is active.
fn task(open: bool, active: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let lit = match status {
            button::Status::Hovered => 0.09,
            button::Status::Pressed => 0.16,
            _ => 0.0,
        };
        let tint = |a: f32| Color { a, ..ACCENT };
        let (background, edge) = match (active, open) {
            (true, _) => (down(tint(0.36 + lit), tint(0.14 + lit)), tint(0.6)),
            (_, true) => (down(white(0.11 + lit), white(0.04 + lit)), white(0.13)),
            _ => (Background::Color(white(lit)), white(if lit > 0.0 { 0.12 } else { 0.0 })),
        };
        button::Style {
            background: Some(background),
            text_color: white(0.95),
            border: Border { color: edge, width: 1.0, radius: border::radius(11.0) },
            ..Default::default()
        }
    }
}

/// Tells when the pointer is over `content`, which belongs to tile `n`. iced's mouse_area only
/// looks at moves: it misses the pointer leaving the surface (see `Message::Left`), and then does
/// not say that it is back either, so every move counts as entering.
fn hovered<'a>(content: container::Container<'a, Message>, n: usize) -> iced::widget::MouseArea<'a, Message> {
    mouse_area(content).on_enter(Message::Enter(n)).on_move(move |_| Message::Enter(n)).on_exit(Message::Leave(n))
}

/// At most `n` characters of `s`.
fn short(s: &str, n: usize) -> String {
    match s.chars().count() > n {
        true => s.chars().take(n - 1).chain(['…']).collect(),
        false => s.to_string(),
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
                let mut screen = (1280, 800);
                let mut panel_settings = 0;
                let mut windows = Vec::new();
                for line in &reply {
                    if let Some(n) = line.strip_prefix("gen ") {
                        seen = n.parse().unwrap_or(0);
                        continue;
                    }
                    if let Some((w, h)) = line.strip_prefix("screen ").and_then(|l| l.split_once(' ')) {
                        screen = (w.parse().unwrap_or(screen.0), h.parse().unwrap_or(screen.1));
                        continue;
                    }
                    if let Some(n) = line.strip_prefix("panel-settings ") {
                        panel_settings = n.parse().unwrap_or(0);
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
                let mut message = Message::Changed(taps, screen, panel_settings, windows);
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

/// (busy, total) CPU time since boot, of all CPUs.
fn cpu_time() -> Option<(u64, u64)> {
    let stat = std::fs::read_to_string("/scheme/sys/stat").ok()?;
    let mut n = stat.lines().next()?.strip_prefix("cpu")?.split_whitespace().map_while(|n| n.parse::<u64>().ok());
    let busy = n.next()? + n.next()? + n.next()?; // user, nice, kernel
    Some((busy, busy + n.next()?))
}

fn memory_used() -> Option<u64> {
    let stat = libredox::Fd::open("/scheme/memory", libredox::flag::O_PATH, 0).ok()?.statvfs().ok()?;
    Some((stat.f_blocks as u64 - stat.f_bfree as u64) * stat.f_bsize as u64)
}

/// Measures CPU and memory use now and then, and wakes the shell only when the numbers it shows
/// change.
fn watch_stats() -> impl iced::futures::Stream<Item = Message> {
    iced::stream::channel(1, |mut out| async move {
        std::thread::spawn(move || {
            let (mut last, mut shown) = (cpu_time(), None);
            loop {
                std::thread::sleep(Duration::from_secs(5));
                let now = cpu_time();
                if let (Some((b0, t0)), Some((b1, t1)), Some(memory)) = (last, now, memory_used()) {
                    let total = t1.saturating_sub(t0).max(1);
                    let cpu = (b1.saturating_sub(b0) * 100 / total).min(100);
                    let next = (cpu, memory * 10 / (1 << 30));
                    if shown != Some(next) {
                        match out.try_send(Message::Stats(next.0, next.1)) {
                            Ok(()) => shown = Some(next),
                            Err(err) if err.is_disconnected() => return,
                            Err(_) => {} // full: sent again next time
                        }
                    }
                }
                last = now;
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
        let key = ai::key();
        let mut app = App {
            config: Config::load(),
            chat: Chat {
                new_key: key.is_none().then(String::new),
                key,
                input: String::new(),
                field: text_input::Id::unique(),
                list: iced::id::Id::unique(),
                turns: Vec::new(),
                note: None,
                busy: false,
                question: 0,
            },
            panel_settings: None,
            screen: (1280, 800),
            section: Section::All,
            hover: None,
            card: None,
            hover_gen: 0,
            clicked: None,
            stats: None,
            hidden: Vec::new(),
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
            dock_h: 0,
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
                close: load(icons::close()),
                minimize: load(icons::minimize()),
                add: load(icons::add()),
                window: load(icons::window()),
                desktop: load(icons::desktop()),
                star: load(icons::star()),
                grid: load(icons::grid()),
                globe: load(icons::globe()),
                tools: load(icons::tools()),
                sliders: load(icons::sliders()),
                user: load(icons::user()),
                cpu: load(icons::cpu()),
                memory: load(icons::memory()),
                trash: load(icons::trash()),
                sparkles: load(icons::sparkles()),
                send: load(icons::send()),
            },
        };
        (app.dock_w, app.dock_h) = (app.dock_width(), app.config.size);
        // The compositor starts with the default wallpaper; it does not know who logged in.
        let home = std::env::var("HOME").unwrap_or_default();
        for file in ["background.png", "background.jpg"].map(|f| format!("{home}/{f}")) {
            if std::path::Path::new(&file).is_file() {
                app.control.request(&format!("wallpaper {file}"));
                break;
            }
        }
        let open = app.make_panels();
        (app, open)
    }

    /// Makes the dock's and the top bar's surfaces, as configured.
    fn make_panels(&self) -> Task<Message> {
        let c = &self.config;
        let gap = if c.floating { GAP } else { 0 };
        let radius = if c.floating { c.radius } else { 0 };
        let dock = get_layer_surface(SctkLayerSurfaceSettings {
            id: self.panel,
            layer: Layer::Top,
            namespace: c.namespace("iskra-panel", radius),
            // Only the bottom edge: centred, as wide as its icons.
            anchor: if c.wide { Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT } else { Anchor::BOTTOM },
            margin: IcedMargin { top: 0, right: gap, bottom: gap, left: gap },
            size: Some(((!c.wide).then_some(self.dock_w), Some(c.size))),
            exclusive_zone: c.size as i32,
            ..Default::default()
        });
        let top = get_layer_surface(SctkLayerSurfaceSettings {
            id: self.top,
            layer: Layer::Top,
            namespace: c.namespace("iskra-topbar", if c.floating { TOP_RADIUS } else { 0 }),
            anchor: Anchor::TOP | Anchor::LEFT | Anchor::RIGHT,
            margin: IcedMargin { top: gap, right: gap, bottom: 0, left: gap },
            size: Some((None, Some(TOP_H))),
            exclusive_zone: TOP_H as i32,
            ..Default::default()
        });
        Task::batch([top, dock])
    }

    /// Replaces both surfaces: their place, the space they reserve and their blur are fixed when
    /// they are made.
    fn remake_panels(&mut self) -> Task<Message> {
        let old = [self.panel, self.top];
        (self.panel, self.top) = (Id::unique(), Id::unique());
        self.dock_w = self.dock_width();
        // The new ones first, so that the screen is never without them.
        self.make_panels().chain(Task::batch(old.map(destroy_layer_surface)))
    }

    fn tile_w(&self) -> u32 {
        self.config.size - 2
    }

    /// The buttons after the apps.
    fn side_w(&self) -> u32 {
        self.config.size * 4 / 5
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
        // Cards and menus show their tile by its number, which may mean another app now.
        let same = self.windows.iter().map(|w| w.id).eq(windows.iter().map(|w| w.id));
        self.windows = windows;
        let mut resize = self.resize_dock();
        if !same {
            resize = Task::batch([resize, self.close_card()]);
            if matches!(self.popup, Some((Popup::Menu(_), _))) {
                resize = Task::batch([resize, self.close_popup()]);
            }
        }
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
        // Launcher and divider, apps, divider, and the other buttons with the space between them.
        let after = DIVIDER + SIDE_BUTTONS * self.side_w() + (SIDE_BUTTONS - 1) * 6;
        2 * PAD + self.tile_w() + DIVIDER + self.tiles().len() as u32 * self.tile_w() + after
    }

    /// Where something `w` wide starts, centred above tile `n` but on the screen.
    fn above_tile(&self, n: usize, w: u32) -> i32 {
        let left = (self.screen.0 as i32 - self.dock_w as i32) / 2 + (PAD + DIVIDER + (n as u32 + 1) * self.tile_w()) as i32;
        let middle = left + self.tile_w() as i32 / 2;
        (middle - w as i32 / 2).min(self.screen.0 as i32 - w as i32 - GAP).max(GAP)
    }

    fn request_each(&mut self, what: &str, ids: &[u64]) {
        for id in ids {
            self.control.request(&format!("{what} {id}"));
        }
    }

    /// The tile under the pointer changed: looks at it again after a delay. (On a thread, because
    /// iced's timers are late on Redox while nothing is drawn.)
    fn hover_later(&mut self, ms: u64) -> Task<Message> {
        self.hover_gen += 1;
        let gen = self.hover_gen;
        let (tx, rx) = iced::futures::channel::oneshot::channel::<()>();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(ms));
            let _ = tx.send(());
        });
        Task::perform(rx, move |_| Message::HoverDue(gen))
    }

    fn close_card(&mut self) -> Task<Message> {
        self.card.take().map_or_else(Task::none, |(_, id)| destroy_layer_surface(id))
    }

    /// Opens, moves or closes the card, to match the tile under the pointer.
    fn update_card(&mut self) -> Task<Message> {
        if self.popup.is_none() && self.hover.is_some() && self.card.map(|(n, _)| n) == self.hover {
            return Task::none();
        }
        let close = self.close_card();
        let tiles = self.tiles();
        let Some((n, tile)) = self.hover.filter(|_| self.popup.is_none()).and_then(|n| Some((n, tiles.get(n)?)))
        else {
            return close;
        };
        let rows = tile.windows.len().clamp(1, CARD_ROWS) as u32;
        let id = Id::unique();
        self.card = Some((n, id));
        close.chain(get_layer_surface(SctkLayerSurfaceSettings {
            id,
            layer: Layer::Top,
            namespace: "iskra-card".into(),
            keyboard_interactivity: KeyboardInteractivity::None,
            anchor: Anchor::BOTTOM | Anchor::LEFT,
            margin: IcedMargin { top: 0, right: 0, bottom: GAP, left: self.above_tile(n, CARD_W) },
            size: Some((Some(CARD_W), Some(66 + rows * ROW_H))),
            ..Default::default()
        }))
    }

    /// A tile's icon, name and windows.
    fn describe(&self, tile: &Tile) -> (svg::Handle, String, Vec<&Window>) {
        let windows: Vec<&Window> = tile.windows.iter().map(|i| &self.windows[*i]).collect();
        let title = windows.first().map_or("", |w| w.title.as_str());
        match tile.app {
            Some(a) => (self.apps[a].icon.clone(), self.apps[a].name.clone(), windows),
            None => (svg::Handle::from_memory(icons::for_app(title)), title.to_string(), windows),
        }
    }

    fn resize_dock(&mut self) -> Task<Message> {
        let size = (self.dock_width(), self.config.size);
        if size == (self.dock_w, self.dock_h) {
            return Task::none();
        }
        (self.dock_w, self.dock_h) = size;
        set_size(self.panel, (!self.config.wide).then_some(size.0), Some(size.1))
    }

    /// An icon in the dock was clicked: start the app, or show or hide its windows.
    fn tile_clicked(&mut self, n: usize) -> Task<Message> {
        self.clicked = Some(n);
        self.hover = None;
        self.hover_gen += 1;
        let close = self.close_card();
        Task::batch([close, self.use_tile(n)])
    }

    fn use_tile(&mut self, n: usize) -> Task<Message> {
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
        self.hover = None;
        self.hover_gen += 1;
        let close = Task::batch([self.close_card(), self.close_popup()]);
        if was == Some(popup) {
            return close;
        }
        let id = Id::unique();
        self.popup = Some((popup, id));
        let mut left = GAP;
        let (namespace, side, size) = match popup {
            Popup::Launcher => {
                self.apps = apps();
                self.section = Section::All;
                // Only the bottom edge: centred, above the panel.
                ("iskra-launcher", Anchor::BOTTOM, (820, 560))
            }
            // Only the top edge: centred, under the clock.
            Popup::Calendar => ("iskra-calendar", Anchor::TOP, (320, 330)),
            Popup::Settings => {
                self.volume = volume();
                ("iskra-settings", Anchor::TOP | Anchor::RIGHT, (400, 250))
            }
            // The right side, between the bars.
            Popup::Ai => {
                let height = self.screen.1.saturating_sub(TOP_H + self.config.size + 5 * GAP as u32).clamp(320, 860);
                ("iskra-ai", Anchor::TOP | Anchor::RIGHT, (440, height))
            }
            Popup::Panel => ("iskra-panel-settings", Anchor::BOTTOM, (460, 452)),
            Popup::Power => ("iskra-power", Anchor::TOP | Anchor::RIGHT, (190, 16 + 3 * ROW_H)),
            Popup::Menu(n) => {
                left = self.above_tile(n, MENU_W);
                let rows = self.menu_items(n).len() as u32;
                ("iskra-menu", Anchor::BOTTOM | Anchor::LEFT, (MENU_W, 56 + rows * ROW_H))
            }
        };
        close.chain(get_layer_surface(SctkLayerSurfaceSettings {
            id,
            layer: Layer::Top,
            namespace: namespace.into(),
            keyboard_interactivity: KeyboardInteractivity::Exclusive,
            anchor: side,
            margin: IcedMargin { top: GAP, right: GAP, bottom: GAP, left },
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
            Message::Changed(taps, screen, panel_settings, windows) => {
                self.screen = screen;
                let asked = self.panel_settings.replace(panel_settings).is_some_and(|old| old != panel_settings);
                let changed = self.changed(taps, windows);
                if asked && !matches!(self.popup, Some((Popup::Panel, _))) {
                    return changed.chain(self.toggle(Popup::Panel));
                }
                return changed;
            }
            Message::Config(config) => {
                let resize = config.size != self.config.size;
                self.config = config;
                if resize {
                    return self.resize_dock();
                }
            }
            Message::Switch(config) => {
                self.config = config;
                self.config.save();
                return self.remake_panels();
            }
            Message::Saved => {
                self.config.save();
                return self.remake_panels();
            }
            Message::NewKey(key) => self.chat.new_key = Some(key),
            Message::SaveKey => {
                let key = self.chat.new_key.take().unwrap_or_default().trim().to_string();
                if key.is_empty() {
                    self.chat.new_key = Some(String::new());
                    return Task::none();
                }
                self.chat.note = ai::save_key(&key).err().map(|err| format!("The key is not saved: {err}"));
                self.chat.key = Some(key);
                return text_input::focus(self.chat.field.clone());
            }
            Message::ChangeKey => {
                self.chat.new_key = if self.chat.new_key.is_some() && self.chat.key.is_some() {
                    None
                } else {
                    Some(String::new())
                };
                return text_input::focus(self.chat.field.clone());
            }
            Message::ForgetKey => {
                ai::forget_key();
                self.chat.key = None;
                self.chat.new_key = Some(String::new());
            }
            Message::Ask(text) => self.chat.input = text,
            Message::Send => return self.ask(),
            Message::NewChat => {
                self.chat.question += 1;
                self.chat.turns.clear();
                (self.chat.note, self.chat.busy) = (None, false);
                return text_input::focus(self.chat.field.clone());
            }
            Message::Ai(question, event) if question == self.chat.question => return self.answer(event),
            Message::Ai(..) => {}
            // Sent on every move too (see `hovered`).
            Message::Enter(n) if self.hover == Some(n) || self.clicked == Some(n) => {}
            Message::Enter(n) => {
                self.clicked = None;
                self.hover = Some(n);
                return self.hover_later(if self.card.is_some() { 90 } else { 350 });
            }
            // Entering the next tile may come before leaving this one.
            Message::Leave(n) if self.hover == Some(n) => {
                self.hover = None;
                return self.hover_later(250);
            }
            Message::Leave(n) => self.clicked = self.clicked.filter(|c| *c != n),
            Message::Left(id) if id == self.panel || self.card.is_some_and(|(_, c)| c == id) => {
                self.clicked = None;
                if self.hover.take().is_some() {
                    return self.hover_later(250);
                }
            }
            Message::Left(_) => {}
            Message::HoverDue(gen) if gen == self.hover_gen => return self.update_card(),
            Message::HoverDue(_) => {}
            Message::Activate(ids) => {
                self.request_each("activate", &ids);
                return Task::batch([self.close_card(), self.close_popup()]);
            }
            Message::Minimize(ids) => {
                self.request_each("minimize", &ids);
                return Task::batch([self.close_card(), self.close_popup()]);
            }
            Message::ShowDesktop => {
                let shown: Vec<u64> = self.windows.iter().filter(|w| !w.minimized).map(|w| w.id).collect();
                if shown.is_empty() {
                    let hidden = std::mem::take(&mut self.hidden);
                    self.request_each("activate", &hidden);
                } else {
                    self.request_each("minimize", &shown);
                    self.hidden = shown;
                }
            }
            Message::Stats(cpu, memory) => self.stats = Some((cpu, memory)),
            Message::Section(section) => {
                self.section = section;
                self.query.clear();
            }
            Message::Toggle(popup) => return self.toggle(popup),
            // Only now can the new surface's search field take the focus.
            Message::Focused(id) if self.popup == Some((Popup::Launcher, id)) => {
                return text_input::focus(self.search.clone());
            }
            Message::Focused(id) if self.popup == Some((Popup::Ai, id)) => {
                let end = scrollable::snap_to(self.chat.list.clone(), scrollable::RelativeOffset::END);
                return Task::batch([text_input::focus(self.chat.field.clone()), end]);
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
                self.request_each("close", &ids);
                if matches!(self.popup, Some((Popup::Menu(_), _))) {
                    return self.close_popup();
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
        // A search looks in every section.
        self.apps.iter().filter(move |a| match q.is_empty() {
            true => self.section.has(a.kind),
            false => a.name.to_lowercase().contains(&q),
        })
    }

    fn view(&self, id: Id) -> Element<'_, Message> {
        match self.popup {
            Some((Popup::Launcher, p)) if p == id => self.launcher(),
            Some((Popup::Settings, p)) if p == id => self.settings(),
            Some((Popup::Calendar, p)) if p == id => self.calendar(),
            Some((Popup::Power, p)) if p == id => self.power_menu(),
            Some((Popup::Ai, p)) if p == id => self.ai(),
            Some((Popup::Panel, p)) if p == id => self.panel_options(),
            Some((Popup::Menu(n), p)) if p == id => self.menu(n),
            _ if self.card.is_some_and(|(_, c)| c == id) => self.card(),
            _ if id == self.panel => self.panel(),
            _ if id == self.top => self.top_bar(),
            _ => horizontal_space().into(),
        }
    }

    fn panel(&self) -> Element<'_, Message> {
        let open = self.popup.is_some_and(|(p, _)| p == Popup::Launcher);
        let (size, tile_w, side_w) = (self.config.size as f32, self.tile_w() as f32, self.side_w() as f32);
        let start = button(container(icon(&self.icons.spark, size * 0.56)).center(side_w))
            .padding(0)
            .style(flat(open))
            .on_press(Message::Toggle(Popup::Launcher));
        let divider = || filled(1.0, size * 0.52, white(0.2));

        let tiles = Row::with_children(self.tiles().iter().enumerate().map(|(n, tile)| {
            let (handle, _, windows) = self.describe(tile);
            let active = windows.iter().any(|w| w.active);
            let starting = tile.app.is_some_and(|a| self.starting.iter().any(|(e, _)| *e == self.apps[a].exec));
            // Along the panel's edge: full width when active, shorter when open, amber while the
            // app starts; two marks for several windows.
            let (width, color) = match (starting, active, windows.is_empty()) {
                (true, ..) => (tile_w * 0.6, Color::from_rgb(1.0, 0.75, 0.45)),
                (_, true, _) => (tile_w - 6.0, ACCENT),
                (_, _, false) => (tile_w * 0.45, white(0.5)),
                _ => (tile_w * 0.45, Color::TRANSPARENT),
            };
            let marks = match windows.len() > 1 {
                true => row![filled(width / 2.0 - 2.0, 3.0, color), filled(width / 2.0 - 2.0, 3.0, color)].spacing(4),
                false => row![filled(width, 3.0, color)],
            };
            let face = container(icon(&handle, size * 0.68)).center_x(Length::Fill).center_y(size - 5.0);
            let press = button(column![face, marks].align_x(alignment::Horizontal::Center))
                .width(tile_w - 4.0)
                .height(size - 2.0)
                .padding(0)
                .style(move |_: &Theme, status| {
                    let hover = matches!(status, button::Status::Hovered | button::Status::Pressed);
                    let a = if active { 0.17 } else { 0.0 } + if hover { 0.1 } else { 0.0 };
                    button::Style {
                        background: Some(Background::Color(white(a))),
                        border: Border { radius: border::radius(6.0), ..Default::default() },
                        ..Default::default()
                    }
                })
                .on_press(Message::Tile(n));
            let ids = windows.iter().map(|w| w.id).collect();
            hovered(container(press).center_x(tile_w), n)
                .on_right_press(Message::Toggle(Popup::Menu(n)))
                .on_middle_press(Message::CloseWindows(ids))
                .into()
        }));

        let chatting = self.popup.is_some_and(|(p, _)| p == Popup::Ai);
        let side = |handle, lit, message| {
            let face = container(icon(handle, size * 0.48)).center(side_w);
            button(face).padding(0).style(flat(lit)).on_press(message)
        };
        let bar = row![
            container(start).center_x(tile_w),
            divider(),
            tiles,
            divider(),
            side(&self.icons.sparkles, chatting, Message::Toggle(Popup::Ai)),
            side(&self.icons.trash, false, Message::Launch(TRASH.into())),
            side(&self.icons.desktop, false, Message::ShowDesktop),
        ]
        .spacing(6)
        .align_y(alignment::Vertical::Center);
        let c = &self.config;
        let radius = if c.floating { c.radius as f32 } else { 0.0 };
        let bar = container(bar).center(Length::Fill).style(tinted(radius, c.color, c.opacity));
        // Where no app is (they have their own menus): the panel's settings.
        mouse_area(bar).on_right_press(Message::Toggle(Popup::Panel)).into()
    }

    /// The card above a tile: the app, and its windows to switch to or close.
    fn card(&self) -> Element<'_, Message> {
        let tiles = self.tiles();
        let Some((n, tile)) = self.card.and_then(|(n, _)| Some((n, tiles.get(n)?))) else {
            return horizontal_space().into();
        };
        let (handle, name, windows) = self.describe(tile);
        let about = match windows.len() {
            0 => "Not running".to_string(),
            1 => "1 window".to_string(),
            count => format!("{count} windows"),
        };
        let mut body = column![row![
            icon(&handle, 36.0),
            column![text(short(&name, 26)).size(14), text(about).size(11).color(white(0.6))].spacing(1)
        ]
        .spacing(10)
        .height(42)
        .align_y(alignment::Vertical::Center)];
        for w in windows.iter().take(CARD_ROWS) {
            let label = row![
                icon(&self.icons.window, 15.0),
                text(short(w.label(), 27)).size(13).color(white(if w.minimized { 0.6 } else { 0.95 }))
            ]
            .spacing(8)
            .align_y(alignment::Vertical::Center);
            let go = button(label)
                .width(Length::Fill)
                .padding([7, 8])
                .style(flat(w.active))
                .on_press(Message::Activate(vec![w.id]));
            let close = button(icon(&self.icons.close, 15.0))
                .padding(8)
                .style(flat(false))
                .on_press(Message::CloseWindows(vec![w.id]));
            body = body.push(row![go, close].spacing(2).height(ROW_H as f32).align_y(alignment::Vertical::Center));
        }
        if windows.is_empty() {
            let hint = text("Click to open").size(12).color(white(0.7));
            body = body.push(container(hint).height(ROW_H as f32).align_y(alignment::Vertical::Center));
        }
        let body = container(body).padding(12).width(Length::Fill).height(Length::Fill).style(glass(16.0));
        // The pointer may move from the tile to its card.
        hovered(body, n).into()
    }

    /// What the menu of tile `n` offers.
    fn menu_items(&self, n: usize) -> Vec<(&svg::Handle, &'static str, Message)> {
        let tiles = self.tiles();
        let Some(tile) = tiles.get(n) else { return Vec::new() };
        let windows: Vec<&Window> = tile.windows.iter().map(|i| &self.windows[*i]).collect();
        let ids = |minimized: bool| -> Vec<u64> {
            windows.iter().filter(|w| w.minimized == minimized).map(|w| w.id).collect()
        };
        let (shown, hidden) = (ids(false), ids(true));
        let mut out = Vec::new();
        if let Some(a) = tile.app {
            let label = if windows.is_empty() { "Open" } else { "New window" };
            out.push((&self.icons.add, label, Message::Launch(self.apps[a].exec.clone())));
        }
        if !hidden.is_empty() {
            out.push((&self.icons.window, "Restore", Message::Activate(hidden)));
        }
        if !shown.is_empty() {
            out.push((&self.icons.minimize, "Minimise", Message::Minimize(shown)));
        }
        if !windows.is_empty() {
            let label = if windows.len() == 1 { "Close" } else { "Close all windows" };
            out.push((&self.icons.close, label, Message::CloseWindows(windows.iter().map(|w| w.id).collect())));
        }
        out
    }

    fn menu(&self, n: usize) -> Element<'_, Message> {
        let name = self.tiles().get(n).map_or(String::new(), |t| self.describe(t).1);
        let mut body = column![
            container(text(short(&name, 24)).size(12).color(white(0.6))).padding([4, 10]).height(26),
            filled(MENU_W as f32 - 16.0, 1.0, white(0.14)),
            vertical_space().height(5)
        ];
        for (handle, label, message) in self.menu_items(n) {
            let label = row![icon(handle, 16.0), text(label).size(13)].spacing(10).align_y(alignment::Vertical::Center);
            let item = button(label).width(Length::Fill).height(ROW_H as f32).padding([9, 10]).style(flat(false));
            body = body.push(item.on_press(message));
        }
        container(body).padding(8).width(Length::Fill).height(Length::Fill).style(glass(16.0)).into()
    }

    fn top_bar(&self) -> Element<'_, Message> {
        let open = |p| self.popup.is_some_and(|(q, _)| q == p);
        let middle = alignment::Vertical::Center;
        let divider = || filled(1.0, 22.0, white(0.2));
        let bold = Font { weight: iced::font::Weight::Semibold, ..Font::with_name("Inter") };

        let mut left = row![
            button(container(icon(&self.icons.spark, 22.0)).center(32))
                .padding(0)
                .style(flat(open(Popup::Launcher)))
                .on_press(Message::Toggle(Popup::Launcher)),
            divider(),
        ]
        .spacing(10)
        .align_y(middle);
        match self.windows.iter().find(|w| w.active) {
            Some(w) => {
                let name = self.app_of(w).map_or(String::new(), |a| self.apps[a].name.clone());
                if !name.is_empty() {
                    left = left.push(text(name.clone()).size(14).font(bold));
                }
                if w.label() != name {
                    left = left.push(text(short(w.label(), 48)).size(13).color(white(0.65)));
                }
            }
            None => left = left.push(text("Desktop").size(14).font(bold)),
        }

        let clock = row![text(&self.date).size(14).color(white(0.75)), text(&self.time).size(14).font(bold)].spacing(10);
        let clock =
            button(clock).padding([5, 14]).style(flat(open(Popup::Calendar))).on_press(Message::Toggle(Popup::Calendar));

        let mut right = row![].spacing(10).align_y(middle);
        if let Some((cpu, memory)) = self.stats.filter(|_| self.config.stats) {
            let stat = |handle, value: String, width: f32| {
                row![icon(handle, 18.0), text(value).size(13).width(width)].spacing(6).align_y(middle)
            };
            right = right
                .push(stat(&self.icons.cpu, format!("{cpu}%"), 34.0))
                .push(stat(&self.icons.memory, format!("{}.{} GB", memory / 10, memory % 10), 50.0))
                .push(divider());
        }
        // Green: the driver VM answers. Amber: it is starting, or starting again.
        let mut tray = row![].spacing(14).align_y(middle);
        if let Some(status) = &self.drivers {
            let up = status.starts_with("up");
            let color = if up { Color::from_rgb(0.4, 0.88, 0.62) } else { Color::from_rgb(1.0, 0.75, 0.45) };
            tray = tray.push(row![filled(8.0, 8.0, color), text("Drivers").size(13)].spacing(6).align_y(middle));
        }
        let tray = tray.push(icon(&self.icons.network, 20.0)).push(icon(&self.icons.volume, 20.0));
        let tray = button(tray).padding([6, 10]).style(flat(open(Popup::Settings))).on_press(Message::Toggle(Popup::Settings));
        let power = button(container(icon(&self.icons.power, 20.0)).center(32))
            .padding(0)
            .style(flat(open(Popup::Power)))
            .on_press(Message::Toggle(Popup::Power));
        let chat = button(row![icon(&self.icons.sparkles, 18.0), text("AI").size(13)].spacing(6).align_y(middle))
            .padding([6, 10])
            .style(flat(open(Popup::Ai)))
            .on_press(Message::Toggle(Popup::Ai));
        let right = right.push(chat).push(tray).push(divider()).push(power);

        // Equal outer parts keep the clock in the middle.
        let bar = row![
            container(left).width(Length::FillPortion(1)).align_x(alignment::Horizontal::Left),
            clock,
            container(right).width(Length::FillPortion(1)).align_x(alignment::Horizontal::Right),
        ]
        .align_y(middle)
        .padding([0, 6]);
        let c = &self.config;
        let radius = if c.floating { TOP_RADIUS as f32 } else { 0.0 };
        let bar = container(bar).width(Length::Fill).height(Length::Fill).align_y(middle);
        mouse_area(bar.style(tinted(radius, c.color, c.top_opacity))).on_right_press(Message::Toggle(Popup::Panel)).into()
    }

    /// The panel's settings. Sliders and switches change it at once.
    fn panel_options(&self) -> Element<'_, Message> {
        let c = &self.config;
        let middle = alignment::Vertical::Center;
        let line = |name: &'static str, value: String, control: Element<'static, Message>| {
            row![text(name).size(13).width(120), control, text(value).size(12).color(white(0.65)).width(44)]
                .spacing(12)
                .height(32)
                .align_y(middle)
        };
        let slide = |min: u32, max: u32, value: u32, set: fn(Config, u32) -> Config| -> Element<'static, Message> {
            let config = c.clone();
            slider(min..=max, value, move |v| Message::Config(set(config.clone(), v))).on_release(Message::Saved).into()
        };
        let colors = Row::with_children(config::COLORS.map(|color| {
            let chosen = c.color == color;
            button(horizontal_space())
                .width(34)
                .height(24)
                .style(move |_: &Theme, _| button::Style {
                    background: Some(Background::Color(rgb(color))),
                    border: Border {
                        color: if chosen { ACCENT } else { white(0.3) },
                        width: if chosen { 2.5 } else { 1.0 },
                        radius: border::radius(8.0),
                    },
                    ..Default::default()
                })
                .on_press(Message::Switch(Config { color, ..c.clone() }))
                .into()
        }))
        .spacing(8);
        let switch = |name: &'static str, on: bool, set: fn(Config, bool) -> Config| {
            let config = c.clone();
            checkbox(name, on).size(17).text_size(13).on_toggle(move |v| Message::Switch(set(config.clone(), v)))
        };
        let heading = |name: &'static str| text(name).size(12).color(white(0.6));
        let reset = button(text("Reset").size(13))
            .padding([6, 12])
            .style(task(true, false))
            .on_press(Message::Switch(Config::default()));
        let body = column![
            row![text("Panel").size(17), horizontal_space(), reset].align_y(middle),
            heading("Dock"),
            line("Size", format!("{} px", c.size), slide(40, 88, c.size, |c, size| Config { size, ..c })),
            line("Corners", format!("{} px", c.radius), slide(0, 28, c.radius, |c, radius| Config { radius, ..c })),
            line("Background", format!("{}%", c.opacity), slide(0, 100, c.opacity, |c, opacity| Config { opacity, ..c })),
            switch("As wide as the screen", c.wide, |c, wide| Config { wide, ..c }),
            heading("Top bar"),
            line(
                "Background",
                format!("{}%", c.top_opacity),
                slide(0, 100, c.top_opacity, |c, top_opacity| Config { top_opacity, ..c })
            ),
            switch("Show CPU and memory", c.stats, |c, stats| Config { stats, ..c }),
            heading("Both"),
            row![text("Colour").size(13).width(120), colors].spacing(12).height(32).align_y(middle),
            row![
                switch("Blur behind them", c.blur, |c, blur| Config { blur, ..c }),
                switch("Away from the edges", c.floating, |c, floating| Config { floating, ..c })
            ]
            .spacing(24),
        ]
        .spacing(8);
        container(body).padding(18).width(Length::Fill).height(Length::Fill).style(glass(16.0)).into()
    }

    /// Sends what is written to the model.
    fn ask(&mut self) -> Task<Message> {
        let chat = &mut self.chat;
        let question = chat.input.trim().to_string();
        let Some(key) = chat.key.clone().filter(|_| !chat.busy && !question.is_empty()) else { return Task::none() };
        chat.input.clear();
        chat.note = None;
        chat.busy = true;
        chat.question += 1;
        chat.turns.push(ai::Turn { user: true, text: question });
        let id = chat.question;
        let answer = Task::run(ai::ask(key, chat.turns.clone()), move |event| Message::Ai(id, event));
        // Where the answer goes.
        chat.turns.push(ai::Turn { user: false, text: String::new() });
        Task::batch([answer, scrollable::snap_to(chat.list.clone(), scrollable::RelativeOffset::END)])
    }

    fn answer(&mut self, event: ai::Event) -> Task<Message> {
        let chat = &mut self.chat;
        let failed = match event {
            ai::Event::Text(text) => {
                if let Some(turn) = chat.turns.last_mut() {
                    turn.text += &text;
                }
                return scrollable::snap_to(chat.list.clone(), scrollable::RelativeOffset::END);
            }
            ai::Event::Done(note) => {
                chat.note = note;
                let empty = chat.turns.last().is_some_and(|t| t.text.trim().is_empty());
                empty.then(|| "Claude gave no answer.".to_string())
            }
            ai::Event::Declined => Some("Claude declined to answer this.".to_string()),
            ai::Event::Failed(why) => Some(why),
        };
        chat.busy = false;
        if failed.is_some() {
            // Not part of the conversation: take back the answer, and the question to try again.
            chat.turns.pop();
            let question = chat.turns.pop().map(|t| t.text).unwrap_or_default();
            if chat.input.is_empty() {
                chat.input = question;
            }
            chat.note = failed;
        }
        Task::none()
    }

    fn ai(&self) -> Element<'_, Message> {
        let chat = &self.chat;
        let middle = alignment::Vertical::Center;
        let small = |label: &'static str, message| {
            button(text(label).size(12)).padding([5, 9]).style(flat(false)).on_press(message)
        };
        let mut header = row![
            icon(&self.icons.sparkles, 22.0),
            column![text("Claude").size(15), text(ai::MODEL).size(11).color(white(0.55))],
            horizontal_space(),
        ]
        .spacing(10)
        .align_y(middle);
        if chat.key.is_some() {
            header = header.push(small("New chat", Message::NewChat)).push(small("Change key", Message::ChangeKey));
        }
        let rule = container(horizontal_space()).width(Length::Fill).height(1).style(|_: &Theme| container::Style {
            background: Some(Background::Color(white(0.14))),
            ..Default::default()
        });
        let mut body = column![header, rule].spacing(12);
        let note = chat.note.as_ref().map(|n| text(n.as_str()).size(12).color(Color::from_rgb(1.0, 0.78, 0.5)));

        if let Some(key) = &chat.new_key {
            let key_field = text_input("sk-ant-…", key)
                .id(chat.field.clone())
                .secure(true)
                .on_input(Message::NewKey)
                .on_submit(Message::SaveKey)
                .size(14)
                .padding(12)
                .style(field);
            let save = button(text("Save key").size(13)).padding([8, 14]).style(task(true, true)).on_press(Message::SaveKey);
            let mut buttons = row![save].spacing(8);
            if chat.key.is_some() {
                buttons = buttons.push(small("Remove key", Message::ForgetKey)).push(small("Cancel", Message::ChangeKey));
            }
            body = body
                .push(text("Connect Claude").size(17))
                .push(text("The AI panel uses your own Anthropic API key. Make one at platform.claude.com, under API keys. Anthropic charges you for what you use.").size(13).color(white(0.8)))
                .push(key_field)
                .push(buttons)
                .push(text("The key is kept on this computer, in ~/.config/iskra/ai-key, which only your user can read. It is only sent to Anthropic.").size(12).color(white(0.6)))
                .push_maybe(note);
            return container(body).padding(16).width(Length::Fill).height(Length::Fill).style(glass(16.0)).into();
        }

        let mut list = Column::new().spacing(10).width(Length::Fill);
        if chat.turns.is_empty() {
            list = list
                .push(text("Ask anything").size(17))
                .push(text("Claude cannot see your screen or files, and cannot change anything. What you write here is sent to Anthropic.").size(13).color(white(0.7)));
        }
        for turn in &chat.turns {
            let words = if turn.text.is_empty() { "Thinking…" } else { turn.text.as_str() };
            let tint = if turn.user { Color { a: 0.28, ..ACCENT } } else { white(0.07) };
            let bubble = container(text(words).size(14)).padding([9, 12]).max_width(370).style(move |_: &Theme| {
                container::Style {
                    background: Some(Background::Color(tint)),
                    border: Border { radius: border::radius(12.0), ..Default::default() },
                    ..Default::default()
                }
            });
            let side = if turn.user { alignment::Horizontal::Right } else { alignment::Horizontal::Left };
            list = list.push(container(bubble).width(Length::Fill).align_x(side));
        }
        let input = text_input("Ask Claude", &chat.input)
            .id(chat.field.clone())
            .on_input(Message::Ask)
            .on_submit(Message::Send)
            .size(14)
            .padding(12)
            .style(field);
        let send = button(container(icon(&self.icons.send, 18.0)).center(40))
            .padding(0)
            .style(task(true, !chat.busy))
            .on_press_maybe((!chat.busy).then_some(Message::Send));
        let body = body
            .push(scrollable(list).id(chat.list.clone()).height(Length::Fill))
            .push_maybe(note)
            .push(row![input, send].spacing(8).align_y(middle));
        container(body).padding(16).width(Length::Fill).height(Length::Fill).style(glass(16.0)).into()
    }

    fn power_menu(&self) -> Element<'_, Message> {
        let item = |handle, label, message| {
            let label = row![icon(handle, 17.0), text(label).size(13)].spacing(10).align_y(alignment::Vertical::Center);
            button(label).width(Length::Fill).height(ROW_H as f32).padding([9, 10]).style(flat(false)).on_press(message)
        };
        let body = column![
            item(&self.icons.logout, "Log out", Message::LogOut),
            item(&self.icons.restart, "Restart", Message::Launch("shutdown -r".into())),
            item(&self.icons.power, "Shut down", Message::Launch("shutdown".into())),
        ];
        container(body).padding(8).width(Length::Fill).height(Length::Fill).style(glass(16.0)).into()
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
        container(body).padding(16).width(Length::Fill).height(Length::Fill).style(glass(16.0)).into()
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
                let running =
                    self.windows.iter().any(|w| self.app_of(w).is_some_and(|i| self.apps[i].exec == a.exec));
                let dot = filled(6.0, 6.0, if running { ACCENT } else { Color::TRANSPARENT });
                let tile = column![icon(&a.icon, 60.0), text(&a.name).size(13), dot]
                    .spacing(6)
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
            (true, _) => match self.section {
                Section::Favorites => "Favourites",
                Section::All => "All applications",
                Section::Internet => "Internet",
                Section::Utilities => "Utilities",
                Section::System => "System",
            },
            (false, false) => "Results",
            (false, true) => "No applications found",
        };
        let user = std::env::var("USER").ok().filter(|u| !u.is_empty()).unwrap_or_else(|| "user".into());
        let avatar = container(icon(&self.icons.user, 24.0)).center(44).style(|_: &Theme| container::Style {
            background: Some(down(Color::from_rgb(0.35, 0.75, 0.97), Color::from_rgb(0.45, 0.32, 0.9))),
            border: Border { color: white(0.45), width: 1.0, radius: border::radius(22.0) },
            ..Default::default()
        });
        let who = row![
            avatar,
            column![text(short(&user, 14)).size(15), text("Iskra").size(11).color(white(0.6))].spacing(1)
        ]
        .spacing(10)
        .width(180)
        .align_y(alignment::Vertical::Center);
        let header = row![who, search].spacing(14).align_y(alignment::Vertical::Center);

        let section = |handle, label, section| {
            let lit = self.query.is_empty() && self.section == section;
            let label = row![icon(handle, 18.0), text(label).size(14)].spacing(12).align_y(alignment::Vertical::Center);
            button(label)
                .width(Length::Fill)
                .padding([11, 12])
                .style(task(false, lit))
                .on_press(Message::Section(section))
        };
        let sections = column![
            section(&self.icons.star, "Favourites", Section::Favorites),
            section(&self.icons.grid, "All applications", Section::All),
            section(&self.icons.globe, "Internet", Section::Internet),
            section(&self.icons.tools, "Utilities", Section::Utilities),
            section(&self.icons.sliders, "System", Section::System),
        ]
        .spacing(4)
        .width(180);
        let results = column![text(heading).size(13).color(white(0.7)), scrollable(grid).height(Length::Fill)]
            .spacing(12)
            .width(Length::Fill);
        let rule = || container(horizontal_space()).width(Length::Fill).height(1).style(|_: &Theme| container::Style {
            background: Some(Background::Color(white(0.14))),
            ..Default::default()
        });
        let middle = row![sections, results].spacing(18).height(Length::Fill);
        let count = text(format!("{} applications", self.apps.len())).size(12).color(white(0.6));
        let footer = row![count, horizontal_space(), self.power()].align_y(alignment::Vertical::Center);
        let body = column![header, rule(), middle, rule(), footer].spacing(12);
        container(body).padding(16).width(Length::Fill).height(Length::Fill).style(glass(16.0)).into()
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
        container(body).padding(18).width(Length::Fill).height(Length::Fill).style(glass(16.0)).into()
    }
}

fn listen(event: Event, _: event::Status, id: Id) -> Option<Message> {
    match event {
        Event::PlatformSpecific(PlatformSpecific::Wayland(event::wayland::Event::Layer(e, _, id))) => match e {
            LayerEvent::Focused => Some(Message::Focused(id)),
            LayerEvent::Unfocused => Some(Message::Unfocused(id)),
            LayerEvent::Done => None,
        },
        Event::Mouse(iced::mouse::Event::CursorLeft) => Some(Message::Left(id)),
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
        .theme(|_, _| Theme::custom("Iskra".to_string(), iced::theme::Palette { primary: ACCENT, ..iced::theme::Palette::DARK }))
        .default_font(Font::with_name("Inter"))
        .subscription(|_| {
            Subscription::batch([
                iced::time::every(Duration::from_secs(5)).map(|_| Message::Tick),
                Subscription::run(watch),
                Subscription::run(watch_drivers),
                Subscription::run(watch_stats),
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
