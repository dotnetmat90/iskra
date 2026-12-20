//! iskra-desktop: the Wayland desktop shell. One iced daemon with a layer surface per part: the
//! top bar, the dock, and the launcher, calendar and quick settings while they are open. iskra-comp frosts
//! what is behind them (by their "iskra-" namespace), so here the glass is only a translucent
//! tint. Windows are listed and controlled through iskra-comp's control socket (its control.rs).

mod ai;
mod battery;
#[cfg(target_os = "linux")]
mod blur;
mod config;
mod i18n;
mod icons;
mod procs;
mod quick;
mod runner;

use config::Config;
use i18n::{tr, trf};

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

/// Every window and desktop at a glance.
/// The card and the menu of an app in the panel.
const CARD_W: u32 = 300;
const MENU_W: u32 = 230;
const ROW_H: u32 = 36;
const CARD_ROWS: usize = 8;
/// Pinned to the Hub and the taskbar, in this order, if installed (the .desktop files' names).
const PINNED: [&str; 7] =
    ["org.iskra.Writer", "com.system76.CosmicFiles", "chromium", "org.iskra.Photos", "org.iskra.Grid", "org.iskra.Player", "org.iskra.Settings"];
/// With the top bar off, the tray shows the CPU's load once it stays this high (percent).
const BUSY: u8 = 85;
/// How long an app may take to open its window before the dock stops waiting for it.
const STARTING: Duration = Duration::from_secs(45);
/// The corners of popups and cards.
const POPUP_R: u32 = 8;
/// The top bar, as macOS has it: the active app, CPU and memory, and the busiest processes.
const TOP_H: u32 = 28;
/// The processes list under the top bar's numbers.
const PROCS: usize = 8;
// DESIGN.md §2 ("ember on graphite"): the one accent and the surfaces, lines and text around it.
const ACCENT: Color = Color::from_rgb(1.0, 0.478, 0.184); // ember #FF7A2F
const EMBER_SOFT: u32 = 0x3a2a20;
const SURFACE_3: u32 = 0x22252d;
const LINE: u32 = 0x2c3039;
const LINE_STRONG: u32 = 0x3a3e48;
const TEXT_1: u32 = 0xecedef;
const TEXT_2: u32 = 0xc9ccd3;
const TEXT_3: u32 = 0xa3a7b0;
/// DESIGN.md's `danger-text`.
const DANGER_TEXT: u32 = 0xFFB4A8;
/// A window pill on the taskbar, and the gap between pills.
const PILL_W: u32 = 200;
const PILL_GAP: u32 = 4;
/// A pinned tile in the start menu.
const SETTINGS: &str = "iskra-settings";
const USER_SETTINGS: &str = "cosmic-settings users";
/// `shutdown` waits a minute; systemctl acts at once.
const POWEROFF: &str = "systemctl poweroff";
const REBOOT: &str = "systemctl reboot";
/// Locks first: cosmic-greeter shows the lock screen on wake.
/// ("!": the launcher runs it in a shell.)
const SUSPEND: &str = "!loginctl lock-session; sleep 1; systemctl suspend";
/// cosmic-greeter's lock screen (session-start) answers logind's Lock.
const LOCK: &str = "loginctl lock-session";
const SCREENSHOT: &str = "iskra-agent screenshot save_to=~/Pictures/";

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
    /// The .desktop file's name, which is its windows' app id.
    id: String,
    /// As shown: `Name[pl]` in Polish.
    name: String,
    /// The English name, which tells apps apart and matches windows to them.
    en: String,
    exec: String,
    /// The .desktop file's Keywords (";"-separated), for the search.
    keywords: String,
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
    /// The top bar's list of what uses the CPU and memory.
    Processes,
    Ai,
    /// The panel's own settings.
    Panel,
    /// The right-click menu of a tile.
    Menu(usize),
}

/// A "pick up where you left off" card in the Hub: an entry of Iskra History.
struct Recent {
    id: u64,
    title: String,
    /// "Iskra Writer · closed 5 min ago"
    state: String,
    thumb: Option<iced::widget::image::Handle>,
}

/// The AI panel: the chat and what is being written. Providers and keys are Settings › AI's.
struct Chat {
    /// "Provider · model" when AI is set up (iskra-ai), else None: the panel points to Settings.
    model: Option<String>,
    input: String,
    field: text_input::Id,
    list: iced::id::Id,
    turns: Vec<ai::Turn>,
    /// What the API gets: the turns with their thinking and tool calls.
    history: ai::History,
    note: Option<String>,
    busy: bool,
    /// Counts the questions; answers to older ones are ignored.
    question: u64,
}

struct App {
    config: Config,
    chat: Chat,
    /// iskra-voice is listening (Super+H): a sign in the bar, which stops it when clicked.
    listening: bool,
    /// As in the compositor's list; more means Settings wants the panel's settings open.
    panel_settings: Option<u32>,
    /// The screen's size, from the compositor.
    screen: (u32, u32),
    /// The tile under the pointer, and the tile whose card is open. Each change of the first
    /// starts a delay; only the delay started last (`hover_gen`) opens or closes the card.
    hover: Option<usize>,
    card: Option<(usize, Id)>,
    hover_gen: u64,
    /// The tile that was clicked: no card until the pointer has left it.
    clicked: Option<usize>,
    /// CPU and memory use, the busiest processes, and the last minute of CPU use (oldest first).
    stats: Option<Stats>,
    cpu_history: Vec<u8>,
    /// The Hub's recent work (from `iskra-history list`), and whether it shows all apps instead.
    recent: Vec<Recent>,
    /// iskra-history's `paused` (None: no daemon), read from it every few seconds, and whether
    /// the pointer is on the top bar's indicator.
    history_paused: Option<bool>,
    /// The battery (None: this machine has none), read every 30 s, and what was already done at low charge.
    battery: Option<battery::Battery>,
    battery_at: Instant,
    battery_alerts: battery::Alerts,
    history_hover: bool,
    all_apps: bool,
    panel: Id,
    top: Id,
    popup: Option<(Popup, Id)>,
    search: text_input::Id,
    query: String,
    /// What the query finds (runner.rs), the highlighted row, and the file names it searches.
    hits: Vec<runner::Hit>,
    pick: usize,
    files: Vec<String>,
    time: String,
    date: String,
    volume: Option<u8>,
    /// The action centre's toggles (None: no such device), the backlight, and night light's tint.
    wifi: Option<bool>,
    bluetooth: Option<bool>,
    dnd: bool,
    brightness: Option<(String, u8)>,
    night: Option<Id>,
    apps: Vec<AppEntry>,
    windows: Vec<Window>,
    /// Commands started from here whose window has not opened yet.
    starting: Vec<(String, Instant)>,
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
    lock: svg::Handle,
    close: svg::Handle,
    minimize: svg::Handle,
    add: svg::Handle,
    window: svg::Handle,
    desktop: svg::Handle,
    globe: svg::Handle,
    tools: svg::Handle,
    sliders: svg::Handle,
    user: svg::Handle,
    sparkles: svg::Handle,
    send: svg::Handle,
    wifi: svg::Handle,
    bluetooth: svg::Handle,
    moon: svg::Handle,
    bell_off: svg::Handle,
    sun: svg::Handle,
    history: svg::Handle,
    history_on: svg::Handle,
    history_off: svg::Handle,
    battery: svg::Handle,
    battery_charging: svg::Handle,
    battery_low: svg::Handle,
}

#[derive(Debug, Clone)]
enum Message {
    Tick,
    /// From the launcher's search: the AI panel opens with this question.
    AskAi(String),
    Tile(usize),
    Changed(Option<u32>, (u32, u32), u32, Vec<Window>),
    /// A new setting: shown at once; `Saved` when the pointer lets go of it.
    Config(Config),
    Saved,
    /// Both at once, for what is not dragged.
    Switch(Config),
    OpenAiSettings,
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
    /// The Hub: all apps, or back to recent work.
    AllApps,
    Stats(Stats),
    /// The top bar's History indicator: pause or resume recording.
    HistoryToggle,
    HistoryHover(bool),
    /// End these processes (SIGTERM).
    End(Vec<u32>),
    Toggle(Popup),
    Focused(Id),
    Unfocused(Id),
    ClosePopup,
    Query(String),
    Launch(String),
    LaunchFirst,
    /// Move the highlight in the search results (arrow keys).
    Pick(i32),
    Run(runner::Run),
    CloseWindows(Vec<u64>),
    Volume(u8),
    Wifi(bool),
    Bluetooth(bool),
    Dnd(bool),
    Night(bool),
    Brightness(u8),
    LogOut,
    /// A surface got its size: blur what is behind its glass (Linux).
    Sized(Id, iced::Size),
}

/// The search's own words in the user's language: runner.rs stays English, iskra-agent's
/// `search` tool shares it.
fn localize(hits: &mut [runner::Hit], query: &str) {
    use runner::Source;
    for h in hits {
        match h.source {
            Source::Action | Source::Setting => h.title = tr(&h.title).to_string(),
            Source::Window => {
                if let Some(app) = h.subtitle.strip_prefix("Switch to ") {
                    h.subtitle = trf("Switch to {}", &[app]);
                }
                continue;
            }
            Source::Web if h.subtitle == "DuckDuckGo" => h.title = trf("Search the web for “{}”", &[query]),
            Source::Ai => h.title = trf("Ask AI: {}", &[query]),
            Source::File => continue, // the subtitle is its path
            _ => {}
        }
        h.subtitle = tr(&h.subtitle).to_string();
    }
}

/// Destroys a layer surface, and before it what blurs behind it.
fn destroy(id: Id) -> Task<Message> {
    #[cfg(target_os = "linux")]
    blur::forget(id);
    destroy_layer_surface(id)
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

/// A taskbar button: square, lit when its popup is open.
fn square(lit: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let hover = matches!(status, button::Status::Hovered | button::Status::Pressed);
        button::Style {
            background: (lit || hover).then(|| Background::Color(rgb(SURFACE_3))),
            text_color: rgb(TEXT_1),
            border: Border { color: if lit { rgb(LINE_STRONG) } else { Color::TRANSPARENT }, width: 1.0, radius: border::radius(10.0) },
            ..Default::default()
        }
    }
}

/// A window pill (DESIGN.md §4): `surface-3` and a strong line when active, under the pointer a
/// quiet one.
fn pill(active: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let hover = matches!(status, button::Status::Hovered | button::Status::Pressed);
        let edge = if active { rgb(LINE_STRONG) } else if hover { rgb(LINE) } else { Color::TRANSPARENT };
        button::Style {
            background: (active || hover).then(|| Background::Color(rgb(SURFACE_3))),
            text_color: rgb(TEXT_1),
            border: Border { color: edge, width: 1.0, radius: border::radius(10.0) },
            ..Default::default()
        }
    }
}

/// A card (DESIGN.md §4): `surface-3` with a hairline, stronger under the pointer.
fn card(_: &Theme, status: button::Status) -> button::Style {
    let hover = matches!(status, button::Status::Hovered | button::Status::Pressed);
    button::Style {
        background: Some(Background::Color(rgb(SURFACE_3))),
        text_color: rgb(TEXT_1),
        border: Border { color: rgb(if hover { LINE_STRONG } else { LINE }), width: 1.0, radius: border::radius(14.0) },
        ..Default::default()
    }
}

/// A quiet button: no fill, a hairline.
fn quiet(_: &Theme, status: button::Status) -> button::Style {
    let hover = matches!(status, button::Status::Hovered | button::Status::Pressed);
    button::Style {
        background: hover.then(|| Background::Color(rgb(SURFACE_3))),
        text_color: rgb(TEXT_1),
        border: Border { color: rgb(LINE), width: 1.0, radius: border::radius(12.0) },
        ..Default::default()
    }
}

/// An AI suggestion: a chip in the ember tint.
fn ai_chip(_: &Theme, status: button::Status) -> button::Style {
    let hover = matches!(status, button::Status::Hovered | button::Status::Pressed);
    button::Style {
        background: Some(Background::Color(rgb(if hover { 0x3a2a20 } else { 0x2e211a }))),
        text_color: rgb(0xffd2b3),
        border: Border { color: rgb(0x5a3a27), width: 1.0, radius: border::radius(999.0) },
        ..Default::default()
    }
}

/// The Hub's recent work: the newest Iskra History entries of `n` different titles.
fn recent(n: usize) -> Vec<Recent> {
    let Ok(out) = Command::new("iskra-history").arg("list").output() else { return Vec::new() };
    let Ok(list) = serde_json::from_slice::<serde_json::Value>(&out.stdout) else { return Vec::new() };
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
    let mut seen: Vec<&str> = Vec::new();
    let mut cards = Vec::new();
    for e in list["entries"].as_array().into_iter().flatten() {
        let full = e["title"].as_str().unwrap_or_default();
        if full.is_empty() || seen.contains(&full) {
            continue;
        }
        seen.push(full);
        // "faza1.docx — Iskra Writer": the document, then the app.
        let (title, app) = full.rsplit_once(" — ").or_else(|| full.rsplit_once(" - ")).unwrap_or((full, ""));
        let when = match e["open"].as_bool() {
            Some(true) => tr("open now").to_string(),
            _ => ago(now.saturating_sub(e["until"].as_u64().unwrap_or(now))),
        };
        let state = if app.is_empty() { when } else { format!("{app} · {when}") };
        let thumb = e["thumb"].as_str().filter(|p| std::path::Path::new(p).exists()).map(iced::widget::image::Handle::from_path);
        cards.push(Recent { id: e["id"].as_u64().unwrap_or(0), title: title.to_string(), state, thumb });
        if cards.len() == n {
            break;
        }
    }
    cards
}

/// How long ago a window closed, `ms` milliseconds back.
fn ago(ms: u64) -> String {
    match ms / 60_000 {
        0 => tr("closed just now").into(),
        m @ 1..=59 => trf("closed {} min ago", &[&m.to_string()]),
        m @ 60..=1439 => trf("closed {} h ago", &[&(m / 60).to_string()]),
        1440..=2879 => tr("closed 1 d ago").into(),
        m => trf("closed {} d ago", &[&(m / 1440).to_string()]),
    }
}

/// Tells when the pointer is over `content`, which belongs to tile `n`. iced's mouse_area only
/// looks at moves: it misses the pointer leaving the surface (see `Message::Left`), and then does
/// not say that it is back either, so every move counts as entering.
fn hovered<'a>(content: container::Container<'a, Message>, n: usize) -> iced::widget::MouseArea<'a, Message> {
    mouse_area(content).on_enter(Message::Enter(n)).on_move(move |_| Message::Enter(n)).on_exit(Message::Leave(n))
}

/// At most `n` characters of `s`.
/// Whether iskra-voice is recording: its pid file names a live iskra-voice.
fn listening() -> bool {
    let Some(dir) = std::env::var_os("XDG_RUNTIME_DIR") else { return false };
    let Ok(pid) = std::fs::read_to_string(std::path::Path::new(&dir).join("iskra-voice.pid")) else { return false };
    std::fs::read(format!("/proc/{}/cmdline", pid.trim())).is_ok_and(|c| String::from_utf8_lossy(&c).contains("iskra-voice"))
}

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
    // The user's own first (Iskra Run puts Windows apps there).
    let local = std::env::var("HOME").map(|h| format!("{h}/.local/share/applications")).unwrap_or_default();
    for dir in [local.as_str(), "/usr/share/ui/apps", "/usr/share/applications"] {
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let Ok(s) = std::fs::read_to_string(entry.path()) else { continue };
            let (mut name, mut exec, mut hidden, mut keywords) = (None, None, false, String::new());
            let mut icon = "";
            let (mut pl_name, mut pl_keywords) = (None, "");
            for line in s.lines() {
                match line.split_once('=') {
                    Some(("name" | "Name", v)) if name.is_none() => name = Some(v.to_string()),
                    Some(("Icon", v)) => icon = v,
                    Some(("Keywords", v)) => keywords = v.to_string(),
                    Some(("Name[pl]", v)) if pl_name.is_none() => pl_name = Some(v),
                    Some(("Keywords[pl]", v)) => pl_keywords = v,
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
                if !out.iter().any(|a| a.en == name) {
                    let icon = svg::Handle::from_memory(icons::for_app(&name, icon));
                    let kind = icons::kind(&name);
                    let en = name.clone();
                    let name = match pl_name.filter(|_| i18n::polish()) {
                        Some(pl) => {
                            keywords = format!("{pl_keywords};{keywords};{en}");
                            pl.to_string()
                        }
                        None => name,
                    };
                    let id = entry.path().file_stem().unwrap_or_default().to_string_lossy().into_owned();
                    out.push(AppEntry { id, name, en, exec, keywords, icon, kind });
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
            (a.name, a.en) = (tr(name).to_string(), name.to_string());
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

/// Local seconds since 1970: the system zone (/etc/localtime, so daylight saving is followed).
/// Only without one, the fixed UTC offset the installer wrote ("+01:00") is used.
fn local_now() -> i64 {
    let utc = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
    match jiff::tz::TimeZone::try_system() {
        Ok(tz) => local_in(utc, &tz),
        Err(_) => utc + fixed_offset() * 60,
    }
}

/// `utc` (seconds since 1970) as local seconds in the zone `tz`.
fn local_in(utc: i64, tz: &jiff::tz::TimeZone) -> i64 {
    jiff::Timestamp::from_second(utc).map_or(utc, |t| utc + tz.to_offset(t).seconds() as i64)
}

/// The installer's fixed offset in minutes, 0 if there is none.
fn fixed_offset() -> i64 {
    let home = std::env::var("HOME").unwrap_or_default();
    let offset = std::fs::read_to_string(format!("{home}/.config/iskra/utc-offset"))
        .or_else(|_| std::fs::read_to_string("/etc/iskra/utc-offset"))
        .unwrap_or_default();
    let offset = offset.trim();
    let minutes = offset.get(1..).and_then(|o| o.split_once(':')).and_then(|(h, m)| {
        Some(h.parse::<i64>().ok()? * 60 + m.parse::<i64>().ok()?)
    });
    let sign = if offset.starts_with('-') { -1 } else { 1 };
    sign * minutes.unwrap_or(0)
}

#[cfg(test)]
mod clock_tests {
    #[test]
    fn warsaw_follows_daylight_saving() {
        let tz = jiff::tz::TimeZone::get("Europe/Warsaw").unwrap();
        let hour = |utc: &str| super::local_in(utc.parse::<jiff::Timestamp>().unwrap().as_second(), &tz).rem_euclid(86_400) / 3600;
        assert_eq!(hour("2026-07-01T12:00:00Z"), 14);
        assert_eq!(hour("2026-12-01T12:00:00Z"), 13);
    }
}

/// The time and date shown in the top bar.
/// Iskra Settings' "Follow time of day": COSMIC's auto_switch needs cosmic-settings-daemon, which
/// the image does not have, so the panel flips is_dark itself: light from 7:00 to 19:00.
fn follow_day() {
    let dir = std::path::PathBuf::from(std::env::var("HOME").unwrap_or_default()).join(".config/cosmic/com.system76.CosmicTheme.Mode/v1");
    let read = |key: &str| std::fs::read_to_string(dir.join(key)).unwrap_or_default().trim().to_string();
    if read("auto_switch") != "true" {
        return;
    }
    let dark = if (7..19).contains(&(local_now().rem_euclid(86_400) / 3600)) { "false" } else { "true" };
    if read("is_dark") != dark {
        let _ = std::fs::write(dir.join("is_dark"), dark);
    }
}

fn clock() -> (String, String) {
    let t = local_now();
    let (days, secs) = (t.div_euclid(86_400), t.rem_euclid(86_400));
    let (_, month, day) = civil(days);
    (
        format!("{:02}:{:02}", secs / 3600, secs / 60 % 60),
        i18n::short_date((days + 3).rem_euclid(7) as usize, day, month as usize - 1, i18n::polish()),
    )
}



/// On Linux: PipeWire's default output, through wpctl ("Volume: 0.40").
fn volume() -> Option<u8> {
    let out = Command::new("wpctl").args(["get-volume", "@DEFAULT_AUDIO_SINK@"]).output().ok()?;
    let v: f32 = String::from_utf8_lossy(&out.stdout).split_whitespace().nth(1)?.parse().ok()?;
    Some((v * 100.0).round().min(100.0) as u8)
}

fn set_volume(v: u8) {
    let _ = Command::new("wpctl").args(["set-volume", "@DEFAULT_AUDIO_SINK@", &format!("{v}%")]).status();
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
/// changes.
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

/// (busy, total) CPU time since boot, of all CPUs.
fn cpu_time() -> Option<(u64, u64)> {
    // Same layout on both: "cpu user nice system idle ...".
    let stat = std::fs::read_to_string("/proc/stat").ok()?;
    let mut n = stat.lines().next()?.strip_prefix("cpu")?.split_whitespace().map_while(|n| n.parse::<u64>().ok());
    let busy = n.next()? + n.next()? + n.next()?; // user, nice, kernel
    Some((busy, busy + n.next()?))
}

/// Memory used and in all, in bytes.
fn memory() -> Option<(u64, u64)> {
    let info = std::fs::read_to_string("/proc/meminfo").ok()?;
    let kb = |key: &str| info.lines().find(|l| l.starts_with(key))?.split_whitespace().nth(1)?.parse::<u64>().ok();
    let total = kb("MemTotal:")?;
    Some(((total - kb("MemAvailable:")?) * 1024, total * 1024))
}


/// One call to iskra-history's daemon: its answer's `paused`, or None when it is not running.
/// (The daemon alone writes the `paused` file.)
fn history_call(tool: &str, params: &str) -> Option<bool> {
    let dir = std::env::var_os("XDG_RUNTIME_DIR")?;
    let mut conn = UnixStream::connect(std::path::Path::new(&dir).join("iskra-history.sock")).ok()?;
    let timeout = Some(Duration::from_millis(500));
    conn.set_read_timeout(timeout).ok()?;
    conn.set_write_timeout(timeout).ok()?;
    writeln!(conn, r#"{{"tool":"{tool}","params":{params}}}"#).ok()?;
    let mut line = String::new();
    BufReader::new(conn).read_line(&mut line).ok()?;
    serde_json::from_str::<serde_json::Value>(&line).ok()?["ok"]["paused"].as_bool()
}

/// What the top bar shows: CPU use (%), memory used and in all (tenths of a GiB), and the
/// busiest processes.
#[derive(Debug, Clone, PartialEq)]
pub struct Stats {
    cpu: u8,
    used: u64,
    total: u64,
    top: Vec<procs::Proc>,
}

/// Measures CPU, memory and processes every 2 s, and wakes the shell only when what it shows
/// changes.
fn watch_stats() -> impl iced::futures::Stream<Item = Message> {
    iced::stream::channel(1, |mut out| async move {
        std::thread::spawn(move || {
            let (mut last, mut before, mut shown) = (cpu_time(), procs::sample(), None);
            loop {
                std::thread::sleep(Duration::from_secs(2));
                let (now, sample) = (cpu_time(), procs::sample());
                if let (Some((b0, t0)), Some((b1, t1)), Some((used, total))) = (last, now, memory()) {
                    let ticks = t1.saturating_sub(t0).max(1);
                    let next = Stats {
                        cpu: (b1.saturating_sub(b0) * 100 / ticks).min(100) as u8,
                        used: used * 10 / (1 << 30),
                        total: total * 10 / (1 << 30),
                        top: procs::top(&before, &sample, ticks, PROCS),
                    };
                    if shown.as_ref() != Some(&next) {
                        match out.try_send(Message::Stats(next.clone())) {
                            Ok(()) => shown = Some(next),
                            Err(err) if err.is_disconnected() => return,
                            Err(_) => {} // full: sent again next time
                        }
                    }
                }
                (last, before) = (now, sample);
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
        let model = ai::status().ok();
        let mut app = App {
            config: Config::load(),
            listening: false,
            chat: Chat {
                model,
                input: String::new(),
                field: text_input::Id::unique(),
                list: iced::id::Id::unique(),
                turns: Vec::new(),
                history: Default::default(),
                note: None,
                busy: false,
                question: 0,
            },
            panel_settings: None,
            screen: (1280, 800),
            hover: None,
            card: None,
            hover_gen: 0,
            clicked: None,
            stats: None,
            cpu_history: Vec::new(),
            recent: Vec::new(),
            history_paused: history_call("history_state", "{}"),
            battery: None,
            battery_at: Instant::now() - Duration::from_secs(60),
            battery_alerts: Default::default(),
            history_hover: false,
            all_apps: false,
            panel,
            top,
            popup: None,
            search: text_input::Id::unique(),
            query: String::new(),
            hits: Vec::new(),
            pick: 0,
            files: Vec::new(),
            time,
            date,
            volume: volume(),
            wifi: None,
            bluetooth: None,
            dnd: false,
            brightness: None,
            night: None,
            apps: apps(),
            windows: Vec::new(),
            starting: Vec::new(),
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
                lock: load(icons::lock()),
                close: load(icons::close()),
                minimize: load(icons::minimize()),
                add: load(icons::add()),
                window: load(icons::window()),
                desktop: load(icons::desktop()),
                globe: load(icons::globe()),
                tools: load(icons::tools()),
                sliders: load(icons::sliders()),
                user: load(icons::user()),
                sparkles: load(icons::sparkles()),
                send: load(icons::send()),
                wifi: load(icons::wifi()),
                bluetooth: load(icons::bluetooth()),
                moon: load(icons::moon()),
                bell_off: load(icons::bell_off()),
                sun: load(icons::sun()),
                history: load(icons::history()),
                history_on: load(icons::history_on()),
                history_off: load(icons::history_off()),
                battery: load(icons::battery()),
                battery_charging: load(icons::battery_charging()),
                battery_low: load(icons::battery_low()),
            },
        };
        app.dock_h = app.config.size;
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

    /// The top bar's height, 0 without it.
    fn top_h(&self) -> u32 {
        if self.config.top_bar { TOP_H } else { 0 }
    }

    /// Makes the taskbar (the screen's bottom edge, flat), and the top bar if wanted.
    fn make_panels(&self) -> Task<Message> {
        let c = &self.config;
        let top = get_layer_surface(SctkLayerSurfaceSettings {
            id: self.top,
            layer: Layer::Top,
            namespace: c.namespace("iskra-topbar", 0),
            anchor: Anchor::TOP | Anchor::LEFT | Anchor::RIGHT,
            size: Some((None, Some(TOP_H))),
            exclusive_zone: TOP_H as i32,
            ..Default::default()
        });
        let bar = get_layer_surface(SctkLayerSurfaceSettings {
            id: self.panel,
            layer: Layer::Top,
            namespace: c.namespace("iskra-panel", 0),
            anchor: Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT,
            size: Some((None, Some(c.size))),
            exclusive_zone: c.size as i32,
            ..Default::default()
        });
        if c.top_bar { Task::batch([top, bar]) } else { bar }
    }

    /// Replaces the bars: the space they reserve and their blur are fixed when they are made.
    fn remake_panels(&mut self) -> Task<Message> {
        let old = [self.panel, self.top];
        (self.panel, self.top) = (Id::unique(), Id::unique());
        self.dock_h = self.config.size;
        // The new ones first, so that the screen is never without them. (Destroying a top bar
        // that was never made does nothing.)
        self.make_panels().chain(Task::batch(old.map(destroy)))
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
        let mut resize = Task::none();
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

    /// The taskbar's pills: one per app with windows, then the apps still starting. (Pinned apps
    /// are in the Hub: DESIGN.md has no bare icons on the taskbar.)
    fn tiles(&self) -> Vec<Tile> {
        let mut tiles: Vec<Tile> = Vec::new();
        for (n, w) in self.windows.iter().enumerate() {
            let app = self.app_of(w);
            match tiles.iter_mut().find(|t| t.app.is_some() && t.app == app) {
                Some(t) => t.windows.push(n),
                None => tiles.push(Tile { app, windows: vec![n] }),
            }
        }
        for (exec, _) in &self.starting {
            let app = self.apps.iter().position(|a| &a.exec == exec);
            if app.is_some() && !tiles.iter().any(|t| t.app == app) {
                tiles.push(Tile { app, windows: Vec::new() });
            }
        }
        // The pinned apps that are not open: icons after the open ones.
        for id in PINNED {
            let app = self.apps.iter().position(|a| a.id.eq_ignore_ascii_case(id));
            if app.is_some() && !tiles.iter().any(|t| t.app == app) {
                tiles.push(Tile { app, windows: Vec::new() });
            }
        }
        tiles
    }

    fn app_of(&self, w: &Window) -> Option<usize> {
        if let Some(n) = self.apps.iter().position(|a| a.id.eq_ignore_ascii_case(&w.app)) {
            return Some(n);
        }
        match kind_of(w) {
            Kind::Other => {
                let name = if w.app.is_empty() { &w.title } else { &w.app }.to_lowercase();
                self.apps.iter().position(|a| !name.is_empty() && name.contains(&a.en.to_lowercase()))
            }
            kind => self.apps.iter().position(|a| a.kind == kind),
        }
    }

    /// Where something `w` wide starts, centred above tile `n` but on the screen.
    fn above_tile(&self, n: usize, w: u32) -> i32 {
        let middle = (self.config.size + n as u32 * (PILL_W + PILL_GAP) + PILL_W / 2) as i32;
        (middle - w as i32 / 2).min(self.screen.0 as i32 - w as i32).max(0)
    }

    fn request_each(&mut self, what: &str, ids: &[u64]) {
        for id in ids {
            self.control.request(&format!("{what} {id}"));
        }
    }

    /// The tile under the pointer changed: looks at it again after a delay.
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
        self.card.take().map_or_else(Task::none, |(_, id)| destroy(id))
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
            margin: IcedMargin { top: 0, right: 0, bottom: 0, left: self.above_tile(n, CARD_W) },
            size: Some((Some(CARD_W), Some(66 + rows * ROW_H))),
            ..Default::default()
        }))
    }

    /// A tile's icon, name and windows.
    fn describe(&self, tile: &Tile) -> (svg::Handle, String, Vec<&Window>) {
        let windows: Vec<&Window> = tile.windows.iter().map(|i| &self.windows[*i]).collect();
        let (app, title) = windows.first().map_or(("", ""), |w| (w.app.as_str(), w.title.as_str()));
        match tile.app {
            Some(a) => (self.apps[a].icon.clone(), self.apps[a].name.clone(), windows),
            None => (svg::Handle::from_memory(icons::for_app(title, app)), title.to_string(), windows),
        }
    }

    fn resize_dock(&mut self) -> Task<Message> {
        if self.config.size == self.dock_h {
            return Task::none();
        }
        self.dock_h = self.config.size;
        set_size(self.panel, None, Some(self.dock_h))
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
            // Still starting: a second click would start it twice.
            let exec = tile.app.map(|a| self.apps[a].exec.clone()).filter(|e| !self.starting.iter().any(|(s, _)| s == e));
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
        self.hits.clear();
        self.popup.take().map_or_else(Task::none, |(_, id)| destroy(id))
    }

    /// The corners of the glass on the surface `id`, if it is ours and blurred.
    fn glass_radius(&self, id: Id) -> Option<u32> {
        let c = &self.config;
        if !c.blur {
            return None;
        }
        if id == self.panel || id == self.top {
            Some(0)
        } else if self.card.is_some_and(|(_, card)| card == id) || self.popup.is_some_and(|(_, popup)| popup == id) {
            Some(match self.popup {
                Some((Popup::Settings, popup)) if popup == id => 0,
                Some((Popup::Launcher, popup)) if popup == id => 20,
                _ => POPUP_R,
            })
        } else {
            None
        }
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
        let (mut left, mut bottom) = (0, 0);
        let (namespace, side, size) = match popup {
            // The Hub floats 24 px from the screen's edge and the taskbar (DESIGN.md §5).
            Popup::Launcher => {
                self.apps = apps();
                self.files = search_files();
                self.recent = recent(3);
                self.all_apps = false;
                (left, bottom) = (24, 24);
                let room = self.screen.1.saturating_sub(self.config.size + self.top_h() + 48);
                ("iskra-launcher", Anchor::BOTTOM | Anchor::LEFT, (760, room.clamp(400, 620)))
            }
            // The tray's popups: the bottom right corner, above the clock.
            Popup::Calendar => ("iskra-calendar", Anchor::BOTTOM | Anchor::RIGHT, (320, 330)),
            // The action centre: the right edge, from top to taskbar (no height: it stretches).
            Popup::Settings => {
                self.volume = volume();
                (self.wifi, self.bluetooth, self.dnd, self.brightness) =
                    (quick::wifi(), quick::bluetooth(), quick::dnd(), quick::brightness());
                ("iskra-action-centre", Anchor::TOP | Anchor::BOTTOM | Anchor::RIGHT, (360, 0))
            }
            // The right side, the screen's height.
            Popup::Ai => {
                let height = self.screen.1.saturating_sub(self.config.size + self.top_h()).clamp(320, 860);
                ("iskra-ai", Anchor::BOTTOM | Anchor::RIGHT, (440, height))
            }
            Popup::Panel => ("iskra-panel-settings", Anchor::BOTTOM | Anchor::RIGHT, (460, 330)),
            // Under the top bar's numbers, or above the tray's.
            Popup::Processes => ("iskra-processes", if self.config.top_bar { Anchor::TOP } else { Anchor::BOTTOM } | Anchor::RIGHT, (400, 110 + PROCS as u32 * (ROW_H + 4))),
            // The start button's other menu (its right click).
            Popup::Power => ("iskra-power", Anchor::BOTTOM | Anchor::LEFT, (190, 16 + 5 * ROW_H)),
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
            margin: IcedMargin { top: 0, right: 0, bottom, left },
            size: Some((Some(size.0), (size.1 > 0).then_some(size.1))),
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

    /// Every 30 s: read the battery; warn once at 10%, sleep once at 5% (battery.rs).
    fn poll_battery(&mut self) {
        if self.battery_at.elapsed() < Duration::from_secs(30) {
            return;
        }
        self.battery_at = Instant::now();
        let (dir, fake) = battery::dir();
        self.battery = battery::read(&dir);
        let Some(b) = self.battery else { return };
        let (warn, sleep) = self.battery_alerts.step(b);
        if warn {
            battery::warn(b.percent, i18n::polish());
        }
        // ponytail: a fake battery (tests) never suspends the machine it is shown on.
        if sleep && !fake {
            battery::suspend();
        }
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Tick => {
                (self.time, self.date) = clock();
                self.listening = listening();
                follow_day();
                self.history_paused = history_call("history_state", "{}");
                self.poll_battery();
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
            Message::OpenAiSettings => {
                let _ = std::process::Command::new("iskra-settings").arg("ai").spawn();
                return self.close_popup();
            }
            Message::Ask(text) => self.chat.input = text,
            Message::Send => return self.ask(),
            Message::NewChat => {
                self.chat.question += 1;
                self.chat.turns.clear();
                // A new one: an answer still coming writes to the old one.
                self.chat.history = Default::default();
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
            Message::HistoryToggle => {
                // The daemon owns the state; ask it, and show what it answers.
                if let Some(p) = self.history_paused {
                    self.history_paused = history_call("history_pause", &format!("{{\"on\":{}}}", !p)).or(self.history_paused);
                }
            }
            Message::HistoryHover(on) => self.history_hover = on,
            Message::Stats(stats) => {
                // 30 samples of 2 s.
                self.cpu_history.push(stats.cpu);
                if self.cpu_history.len() > 30 {
                    self.cpu_history.remove(0);
                }
                self.stats = Some(stats);
            }
            Message::End(pids) => {
                for pid in pids {
                    let _ = Command::new("kill").arg(pid.to_string()).status();
                }
            }
            Message::Toggle(popup) => return self.toggle(popup),
            Message::AllApps => self.all_apps = !self.all_apps,
            // Only now can the new surface's search field take the focus.
            Message::Focused(id) if matches!(self.popup, Some((Popup::Launcher, p)) if p == id) => {
                return text_input::focus(self.search.clone());
            }
            Message::Focused(id) if self.popup == Some((Popup::Ai, id)) => {
                // Settings › AI may have changed since the panel was last open.
                self.chat.model = ai::status().ok();
                let end = scrollable::snap_to(self.chat.list.clone(), scrollable::RelativeOffset::END);
                return Task::batch([text_input::focus(self.chat.field.clone()), end]);
            }
            // A click elsewhere closes the popup.
            Message::Unfocused(id) if self.popup.is_some_and(|(_, p)| p == id) => return self.close_popup(),
            Message::Focused(_) | Message::Unfocused(_) => {}
            Message::ClosePopup => return self.close_popup(),
            #[cfg(target_os = "linux")]
            Message::Sized(id, size) => {
                if let Some(r) = self.glass_radius(id) {
                    let (w, h) = (size.width.round() as i32, size.height.round() as i32);
                    return iced::window::run_with_handle(id, move |handle| blur::set(id, handle, w, h, r as i32))
                        .discard();
                }
            }
            #[cfg(not(target_os = "linux"))]
            Message::Sized(..) => {}
            Message::Query(q) => {
                self.query = q;
                self.hits = self.search();
                self.pick = runner::best(&self.hits);
            }
            Message::Launch(exec) => return self.launch(&exec),
            // Enter runs the highlighted result.
            Message::LaunchFirst => {
                if let Some(hit) = self.hits.get(self.pick) {
                    return self.update(Message::Run(hit.run.clone()));
                }
            }
            Message::Pick(step) if !self.hits.is_empty() => {
                self.pick = (self.pick as i32 + step).rem_euclid(self.hits.len() as i32) as usize;
            }
            Message::Pick(_) => {}
            Message::Run(run) => return self.run(run),
            Message::AskAi(question) => {
                self.query.clear();
                self.chat.input = question;
                let open = self.toggle(Popup::Ai);
                return Task::batch([open, self.ask()]);
            }
            Message::CloseWindows(ids) => {
                self.request_each("close", &ids);
                if matches!(self.popup, Some((Popup::Menu(_), _))) {
                    return self.close_popup();
                }
            }
            // The greeter sees the session end and has the compositor end it for every app.
            Message::LogOut => return iced::exit(),
            Message::Volume(v) => {
                self.volume = Some(v);
                set_volume(v);
            }
            Message::Wifi(on) => {
                quick::set_wifi(on);
                self.wifi = quick::wifi();
            }
            Message::Bluetooth(on) => {
                quick::set_bluetooth(on);
                self.bluetooth = quick::bluetooth();
            }
            Message::Dnd(on) => {
                quick::set_dnd(on);
                self.dnd = on;
            }
            Message::Night(on) => return self.set_night(on),
            Message::Brightness(b) => {
                if let Some((name, value)) = &mut self.brightness {
                    *value = b;
                    quick::set_brightness(name, b);
                }
            }
        }
        Task::none()
    }

    /// The query's results (runner.rs): apps, windows, the calculator, actions, settings, files,
    /// the web and the AI.
    fn search(&self) -> Vec<runner::Hit> {
        let apps: Vec<runner::App> =
            self.apps.iter().map(|a| runner::App { name: &a.name, exec: &a.exec, keywords: &a.keywords }).collect();
        let names: Vec<String> =
            self.windows.iter().map(|w| self.app_of(w).map_or(w.app.clone(), |i| self.apps[i].name.clone())).collect();
        let windows: Vec<runner::Window> = self
            .windows
            .iter()
            .zip(&names)
            .map(|(w, name)| runner::Window { id: w.id, app: name, title: &w.title })
            .collect();
        let mut hits = runner::search(&self.query, &apps, &windows, &self.files, true);
        localize(&mut hits, self.query.trim());
        hits
    }

    fn run(&mut self, run: runner::Run) -> Task<Message> {
        use runner::Run;
        match run {
            Run::Launch(exec) => self.launch(&exec),
            Run::Activate(id) => {
                self.control.request(&format!("activate {id}"));
                self.close_popup()
            }
            // "!": through sh -c (start_apps).
            Run::Open(target) => self.launch(&format!("!xdg-open {}", quote(&target))),
            Run::Shell(cmd) => self.launch(&format!("!{cmd}")),
            Run::Copy(text) => self.launch(&format!("!iskra-agent clipboard_set text={}", quote(&text))),
            Run::Session("logout") => self.update(Message::LogOut),
            Run::Session("lock") => self.launch(LOCK),
            Run::Session("reboot") => self.launch(REBOOT),
            Run::Session("poweroff") => self.launch(POWEROFF),
            Run::Session("screenshot") => {
                // After the launcher has gone from the screen.
                let close = self.close_popup();
                let _ = writeln!(self.launcher_in, "!sleep 0.3; {SCREENSHOT}");
                close
            }
            Run::Session(_) => Task::none(),
            Run::Ask(question) => self.update(Message::AskAi(question)),
        }
    }

    fn view(&self, id: Id) -> Element<'_, Message> {
        match self.popup {
            Some((Popup::Launcher, p)) if p == id => self.hub(),
            Some((Popup::Settings, p)) if p == id => self.settings(),
            Some((Popup::Calendar, p)) if p == id => self.calendar(),
            Some((Popup::Power, p)) if p == id => self.power_menu(),
            Some((Popup::Processes, p)) if p == id => self.processes(),
            Some((Popup::Ai, p)) if p == id => self.ai(),
            Some((Popup::Panel, p)) if p == id => self.panel_options(),
            Some((Popup::Menu(n), p)) if p == id => self.menu(n),
            _ if self.card.is_some_and(|(_, c)| c == id) => self.card(),
            _ if id == self.panel => self.panel(),
            _ if id == self.top => self.top_bar(),
            _ if self.night == Some(id) => container(horizontal_space())
                .width(Length::Fill)
                .height(Length::Fill)
                .style(|_: &Theme| container::Style { background: Some(Background::Color(Color::from_rgba(1.0, 0.55, 0.1, 0.16))), ..Default::default() })
                .into(),
            _ => horizontal_space().into(),
        }
    }

    /// The top bar, as macOS has it: Iskra's mark and the active app on the left; on the right
    /// the last minute of CPU use, CPU, memory and the busiest process, which open the list.
    fn top_bar(&self) -> Element<'_, Message> {
        let middle = alignment::Vertical::Center;
        let bold = Font { weight: iced::font::Weight::Semibold, ..Font::with_name("Inter") };
        let open = |p| self.popup.is_some_and(|(q, _)| q == p);
        let mark = button(container(icon(&self.icons.spark, 15.0)).center_x(36).center_y(TOP_H as f32))
            .padding(0)
            .style(square(open(Popup::Launcher)))
            .on_press(Message::Toggle(Popup::Launcher));
        let mut left = row![mark].spacing(8).align_y(middle);
        match self.windows.iter().find(|w| w.active) {
            Some(w) => {
                let name = self.app_of(w).map_or(String::new(), |a| self.apps[a].name.clone());
                if !name.is_empty() {
                    left = left.push(text(name.clone()).size(13).font(bold));
                }
                if w.label() != name {
                    left = left.push(text(short(w.label(), 60)).size(12).color(white(0.6)));
                }
            }
            None => left = left.push(text(tr("Desktop")).size(13).font(bold)),
        }

        let mut right = row![].align_y(middle);
        if let Some(paused) = self.history_paused {
            // Ember while recording; grey with a slash while paused. The words show on hover.
            let (handle, tip) = match paused {
                false => (&self.icons.history_on, tr("History is recording. Click to pause.")),
                true => (&self.icons.history_off, tr("History is paused: nothing is recorded. Click to resume.")),
            };
            let button = button(container(icon(handle, 15.0)).center_x(30).center_y(TOP_H as f32)).padding(0).style(square(false)).on_press(Message::HistoryToggle);
            let mut item = row![].align_y(middle).spacing(4);
            if self.history_hover {
                item = item.push(text(tip).size(12).color(white(0.8)));
            }
            right = right.push(mouse_area(item.push(button)).on_enter(Message::HistoryHover(true)).on_exit(Message::HistoryHover(false)));
        }
        if let Some(st) = &self.stats {
            let graph = Row::with_children(self.cpu_history.iter().map(|&c| {
                let h = (c as f32 / 100.0 * 16.0).max(1.0);
                container(filled(2.0, h, ACCENT)).height(16).align_y(alignment::Vertical::Bottom).into()
            }))
            .spacing(1);
            let gb = |t: u64| i18n::decimal(format!("{}.{}", t / 10, t % 10));
            let mut stats = row![
                graph,
                text(format!("CPU {}%", st.cpu)).size(12),
                text(format!("RAM {} / {} GB", gb(st.used), gb(st.total))).size(12)
            ]
            .spacing(10)
            .align_y(middle);
            if let Some(p) = st.top.first().filter(|p| p.cpu > 0) {
                stats = stats.push(text(format!("{} {}%", short(&p.name, 18), p.cpu)).size(12).color(white(0.65)));
            }
            let stats = button(container(stats).padding([0, 10]).center_y(TOP_H as f32)).padding(0).style(square(open(Popup::Processes)));
            right = right.push(stats.on_press(Message::Toggle(Popup::Processes)));
        }
        let bar = row![left, horizontal_space(), right].align_y(middle).padding([0, 4]);
        let c = &self.config;
        container(bar).width(Length::Fill).height(Length::Fill).style(tinted(0.0, c.color, c.opacity)).into()
    }

    /// What uses the CPU and memory now, busiest first. End stops all of a name's processes;
    /// the session's own have none.
    fn processes(&self) -> Element<'_, Message> {
        let middle = alignment::Vertical::Center;
        let head = |s: &'static str, w: f32| text(s).size(11).color(white(0.55)).width(w);
        let mut body = column![
            text(tr("Processes")).size(15),
            row![text(tr("Name")).size(11).color(white(0.55)).width(Length::Fill), head("CPU", 48.0), head(tr("Memory"), 70.0), horizontal_space().width(76)]
                .align_y(middle),
        ]
        .spacing(4);
        for p in self.stats.iter().flat_map(|s| &s.top) {
            let name = if p.pids.len() > 1 { format!("{} ({})", p.name, p.pids.len()) } else { p.name.clone() };
            let memory = if p.mib >= 1024 { i18n::decimal(format!("{:.1} GB", p.mib as f32 / 1024.0)) } else { format!("{} MB", p.mib) };
            let own = ["cosmic-comp", "iskra-desktop", "iskra-session", "session-start", "systemd", "iskra-agent"];
            let end: Element<'_, Message> = if own.contains(&p.name.as_str()) {
                horizontal_space().width(76).into()
            } else {
                button(text(tr("End")).size(12)).width(76).padding([4, 12]).style(flat(false)).on_press(Message::End(p.pids.clone())).into()
            };
            let line = row![
                text(short(&name, 30)).size(13).width(Length::Fill),
                text(format!("{}%", p.cpu)).size(13).width(48),
                text(memory).size(13).width(70),
                end
            ];
            body = body.push(line.height(ROW_H as f32).align_y(middle));
        }
        container(body).padding(14).width(Length::Fill).height(Length::Fill).style(glass(POPUP_R as f32)).into()
    }

    /// The taskbar, left to right: start, search, task view, the apps; then the tray, the clock,
    /// notifications and a strip that shows the desktop.
    /// The taskbar (DESIGN.md §4): the spark, labelled window pills, History, then the tray.
    fn panel(&self) -> Element<'_, Message> {
        let open = |p| self.popup.is_some_and(|(q, _)| q == p);
        let middle = alignment::Vertical::Center;
        let size = self.config.size as f32;
        let h = (size - 16.0).max(28.0);
        let label = |t: String, color: u32| text(t).size(13).color(rgb(color)).wrapping(iced::widget::text::Wrapping::None);

        let spark = button(container(icon(&self.icons.spark, 22.0)).center_x(h).center_y(h))
            .padding(0)
            .style(move |_: &Theme, status| {
                let hover = matches!(status, button::Status::Hovered | button::Status::Pressed);
                button::Style {
                    background: Some(Background::Color(rgb(if hover { 0x4a3526 } else { EMBER_SOFT }))),
                    border: Border { color: ACCENT, width: 1.0, radius: border::radius(10.0) },
                    ..Default::default()
                }
            })
            .on_press(Message::Toggle(Popup::Launcher));
        // As wide as the bar is tall: the same margin on all four sides.
        let start = mouse_area(container(spark).center_x(size).center_y(size)).on_right_press(Message::Toggle(Popup::Power));

        let pills = Row::with_children(self.tiles().iter().enumerate().map(|(n, tile)| {
            let (handle, name, windows) = self.describe(tile);
            // Pinned and not open: only its icon. (Starting has no window yet either, but a pill.)
            if windows.is_empty() && !tile.app.is_some_and(|a| self.starting.iter().any(|(e, _)| *e == self.apps[a].exec)) {
                let press = button(container(icon(&handle, 24.0)).center_x(44).center_y(h)).padding(0).style(pill(false));
                return container(press.on_press(Message::Tile(n))).center_y(size).into();
            }
            let active = windows.iter().any(|w| w.active);
            let title = match windows.iter().find(|w| w.active).or(windows.first()) {
                Some(w) if !w.title.is_empty() => w.title.clone(),
                Some(_) => name,
                None => trf("Starting {}…", &[&name]),
            };
            let more = if windows.len() > 1 { format!(" ({})", windows.len()) } else { String::new() };
            let face = row![icon(&handle, 20.0), label(short(&title, 22) + &more, if active { TEXT_1 } else { TEXT_2 })]
                .spacing(8)
                .align_y(middle);
            // The active pill's 2 px ember line, along its bottom.
            let under = filled(PILL_W as f32 - 28.0, 2.0, if active { ACCENT } else { Color::TRANSPARENT });
            let face = column![container(face).padding([0, 10]).width(Length::Fill).center_y(h - 2.0), under]
                .align_x(alignment::Horizontal::Center);
            let press = button(face).width(PILL_W as f32).height(h).padding(0).style(pill(active)).on_press(Message::Tile(n));
            let ids = windows.iter().map(|w| w.id).collect();
            hovered(container(press).center_y(size), n)
                .on_right_press(Message::Toggle(Popup::Menu(n)))
                .on_middle_press(Message::CloseWindows(ids))
                .into()
        }))
        .spacing(PILL_GAP as f32);

        let mut right = row![].spacing(4).align_y(middle);
        if self.listening {
            let red = Color::from_rgb(1.0, 0.42, 0.45);
            let sign = row![filled(8.0, 8.0, red), label(tr("Listening").into(), TEXT_1)].spacing(6).align_y(middle);
            let sign = button(container(sign).padding([0, 12]).center_y(h)).padding(0).style(square(true));
            right = right.push(sign.on_press(Message::Launch("iskra-voice toggle".into())));
        }
        let history = row![icon(&self.icons.history, 18.0), label(tr("History").into(), TEXT_2)].spacing(8).align_y(middle);
        let history = button(container(history).padding([0, 12]).center_y(h)).padding(0).style(pill(false));
        right = right.push(history.on_press(Message::Launch("iskra-history show".into())));
        // With the top bar off, a CPU that stays busy shows here; the click lists what uses it.
        let busy = self.cpu_history.len() >= 3 && self.cpu_history.iter().rev().take(3).all(|c| *c >= BUSY);
        if let Some(st) = self.stats.as_ref().filter(|_| !self.config.top_bar && (busy || open(Popup::Processes))) {
            let load = button(container(label(format!("CPU {}%", st.cpu), TEXT_2)).padding([0, 12]).center_y(h)).padding(0);
            right = right.push(load.style(square(open(Popup::Processes))).on_press(Message::Toggle(Popup::Processes)));
        }
        let mut tray = row![].spacing(12).align_y(middle);
        if let Some(b) = self.battery {
            let low = b.discharging && b.percent <= 10;
            let (handle, color) = match (low, b.discharging) {
                (true, _) => (&self.icons.battery_low, DANGER_TEXT),
                (_, false) => (&self.icons.battery_charging, TEXT_1),
                _ => (&self.icons.battery, TEXT_1),
            };
            tray = tray.push(row![icon(handle, 18.0), label(format!("{}%", b.percent), color)].spacing(6).align_y(middle));
        }
        let tray = tray.push(icon(&self.icons.network, 18.0)).push(icon(&self.icons.volume, 18.0));
        let tray = button(container(tray).padding([0, 12]).center_y(h)).padding(0).style(square(open(Popup::Settings)));
        let clock = column![label(self.time.clone(), TEXT_1), text(&self.date).size(12).color(rgb(TEXT_2))]
            .align_x(alignment::Horizontal::Right);
        let clock = button(container(clock).padding([0, 12]).center_y(h)).padding(0).style(square(open(Popup::Calendar)));
        let right = right.push(tray.on_press(Message::Toggle(Popup::Settings))).push(clock.on_press(Message::Toggle(Popup::Calendar)));

        let bar = row![start, pills, horizontal_space(), right, horizontal_space().width(8)].align_y(middle);
        let c = &self.config;
        let bar = container(bar).width(Length::Fill).height(Length::Fill).style(tinted(0.0, c.color, c.opacity));
        // Where no app is (they have their own menus): the taskbar's settings.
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
            0 => tr("Not running").to_string(),
            count => i18n::windows(count),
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
            let hint = text(tr("Click to open")).size(12).color(white(0.7));
            body = body.push(container(hint).height(ROW_H as f32).align_y(alignment::Vertical::Center));
        }
        let body = container(body).padding(12).width(Length::Fill).height(Length::Fill).style(glass(POPUP_R as f32));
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
            let label = if windows.is_empty() { tr("Open") } else { tr("New window") };
            out.push((&self.icons.add, label, Message::Launch(self.apps[a].exec.clone())));
            // A laptop with two GPUs (iskra-hw.service, docs/GPU.md): PRIME offload.
            if std::path::Path::new("/run/iskra-hw/dgpu").exists() {
                out.push((&self.icons.add, tr("Run on discrete GPU"), Message::Launch(format!("iskra-hw run-dgpu {}", self.apps[a].exec))));
            }
        }
        if !hidden.is_empty() {
            out.push((&self.icons.window, tr("Restore"), Message::Activate(hidden)));
        }
        if !shown.is_empty() {
            out.push((&self.icons.minimize, tr("Minimise"), Message::Minimize(shown)));
        }
        if !windows.is_empty() {
            let label = if windows.len() == 1 { tr("Close") } else { tr("Close all windows") };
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
        container(body).padding(8).width(Length::Fill).height(Length::Fill).style(glass(POPUP_R as f32)).into()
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
        let reset = button(text(tr("Reset")).size(13))
            .padding([6, 12])
            .style(task(true, false))
            .on_press(Message::Switch(Config::default()));
        let body = column![
            row![text(tr("Taskbar")).size(17), horizontal_space(), reset].align_y(middle),
            heading(tr("Taskbar")),
            line(tr("Height"), format!("{} px", c.size), slide(32, 88, c.size, |c, size| Config { size, ..c })),
            line(tr("Background"), format!("{}%", c.opacity), slide(0, 100, c.opacity, |c, opacity| Config { opacity, ..c })),
            row![text(tr("Colour")).size(13).width(120), colors].spacing(12).height(32).align_y(middle),
            switch(tr("Blur behind it"), c.blur, |c, blur| Config { blur, ..c }),
            switch(tr("Top bar with CPU, memory and processes"), c.top_bar, |c, top_bar| Config { top_bar, ..c }),
        ]
        .spacing(8);
        container(body).padding(18).width(Length::Fill).height(Length::Fill).style(glass(POPUP_R as f32)).into()
    }

    /// Sends what is written to the model.
    fn ask(&mut self) -> Task<Message> {
        let chat = &mut self.chat;
        let question = chat.input.trim().to_string();
        if chat.model.is_none() || chat.busy || question.is_empty() {
            return Task::none();
        }
        chat.input.clear();
        chat.note = None;
        chat.busy = true;
        chat.question += 1;
        chat.turns.push(ai::Turn { user: true, text: question.clone() });
        let id = chat.question;
        let answer = Task::run(ai::ask(chat.history.clone(), question), move |event| Message::Ai(id, event));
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
                empty.then(|| tr("The assistant gave no answer.").to_string())
            }
            ai::Event::Declined => Some(tr("The assistant declined to answer this.").to_string()),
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
            column![text(tr("Assistant")).size(15), text(chat.model.as_deref().unwrap_or(tr("not set up"))).size(11).color(white(0.55))],
            horizontal_space(),
        ]
        .spacing(10)
        .align_y(middle);
        if chat.model.is_some() {
            header = header.push(small(tr("New chat"), Message::NewChat)).push(small(tr("AI settings"), Message::OpenAiSettings));
        }
        let rule = container(horizontal_space()).width(Length::Fill).height(1).style(|_: &Theme| container::Style {
            background: Some(Background::Color(white(0.14))),
            ..Default::default()
        });
        let mut body = column![header, rule].spacing(12);
        let note = chat.note.as_ref().map(|n| text(n.as_str()).size(12).color(Color::from_rgb(1.0, 0.78, 0.5)));

        if chat.model.is_none() {
            let open = button(text(tr("Open Settings › AI")).size(13)).padding([8, 14]).style(task(true, true)).on_press(Message::OpenAiSettings);
            body = body
                .push(text(tr("Connect an AI")).size(17))
                .push(text(tr("Choose a provider in Settings: Anthropic, OpenAI, Mistral, another one, or a model on this computer. Nothing is sent anywhere until you do.")).size(13).color(white(0.8)))
                .push(open)
                .push(text(tr("Your key is kept on this computer, in ~/.config/iskra/keys, which only your user can read. It is only sent to the provider you chose.")).size(12).color(white(0.6)))
                .push_maybe(note);
            return container(body).padding(16).width(Length::Fill).height(Length::Fill).style(glass(POPUP_R as f32)).into();
        }

        let mut list = Column::new().spacing(10).width(Length::Fill);
        if chat.turns.is_empty() {
            list = list
                .push(text(tr("Ask anything")).size(17))
                .push(text(tr("The assistant can see and use the desktop only through its tools, and only if the model can call tools. What you write here is sent to the provider you chose in Settings › AI, unless it is a model on this computer.")).size(13).color(white(0.7)));
        }
        for turn in &chat.turns {
            let words = if turn.text.is_empty() { tr("Thinking…") } else { turn.text.as_str() };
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
        let input = text_input(tr("Ask the assistant"), &chat.input)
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
        container(body).padding(16).width(Length::Fill).height(Length::Fill).style(glass(POPUP_R as f32)).into()
    }

    fn power_menu(&self) -> Element<'_, Message> {
        let item = |handle, label, message| {
            let label = row![icon(handle, 17.0), text(label).size(13)].spacing(10).align_y(alignment::Vertical::Center);
            button(label).width(Length::Fill).height(ROW_H as f32).padding([9, 10]).style(flat(false)).on_press(message)
        };
        let body = column![];
        let body = body.push(item(&self.icons.lock, tr("Lock"), Message::Launch(LOCK.into())));
        let body = body
            .push(item(&self.icons.moon, tr("Sleep"), Message::Launch(SUSPEND.into())))
            .push(item(&self.icons.logout, tr("Log out"), Message::LogOut))
            .push(item(&self.icons.restart, tr("Restart"), Message::Launch(REBOOT.into())))
            .push(item(&self.icons.power, tr("Shut down"), Message::Launch(POWEROFF.into())));
        container(body).padding(8).width(Length::Fill).height(Length::Fill).style(glass(POPUP_R as f32)).into()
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
        let mut body = column![
            text(format!("{} {year}", tr(i18n::MONTHS[month as usize - 1]))).size(17),
            Row::with_children(i18n::WEEK.map(|n| cell(tr(n).into(), white(0.6), false).into())),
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
        container(body).padding(16).width(Length::Fill).height(Length::Fill).style(glass(POPUP_R as f32)).into()
    }

    /// The start menu: a rail (you, settings, power), every app from A to Z, and pinned tiles.
    /// The Hub (DESIGN.md §4 and §5): one ask bar, then recent work with its state, pinned
    /// apps, AI suggestions, and the account. A query shows what it finds instead.
    fn hub(&self) -> Element<'_, Message> {
        let middle = alignment::Vertical::Center;
        let heading = |t: &'static str| text(t).size(14).color(rgb(TEXT_2));
        let one_line = iced::widget::text::Wrapping::None;

        let field = text_input(tr("Ask, find a file or app, or type > for a command"), &self.query)
            .id(self.search.clone())
            .on_input(Message::Query)
            .on_submit(Message::LaunchFirst)
            .size(15)
            .padding([10, 0])
            .style(|theme, status| {
                let mut style = text_input::default(theme, status);
                style.background = Background::Color(Color::TRANSPARENT);
                style.border = Border::default();
                style.placeholder = rgb(TEXT_3);
                style.value = rgb(TEXT_1);
                style
            });
        let kbd = container(text(tr("Enter")).size(12).color(rgb(TEXT_2))).padding([2, 6]).style(|_: &Theme| container::Style {
            border: Border { color: rgb(LINE_STRONG), width: 1.0, radius: border::radius(6.0) },
            ..Default::default()
        });
        let ask = container(row![icon(&self.icons.spark, 20.0), field, kbd].spacing(12).align_y(middle))
            .padding([0, 16])
            .height(52)
            .align_y(middle)
            .style(|_: &Theme| container::Style {
                background: Some(Background::Color(rgb(SURFACE_3))),
                border: Border { color: ACCENT, width: 1.0, radius: border::radius(14.0) },
                ..Default::default()
            });

        let body: Element<'_, Message> = if !self.query.trim().is_empty() {
            self.results()
        } else if self.all_apps {
            self.all_apps_list()
        } else {
            let mut body = column![].spacing(12);
            if !self.recent.is_empty() {
                let cards = Row::with_children(self.recent.iter().map(|r| {
                    let thumb: Element<'_, Message> = match &r.thumb {
                        Some(h) => iced::widget::image(h.clone()).width(Length::Fill).height(96).content_fit(iced::ContentFit::Cover).into(),
                        None => container(horizontal_space()).width(Length::Fill).height(96).style(|_: &Theme| container::Style {
                            background: Some(Background::Color(rgb(0x1a1d23))),
                            border: Border { radius: border::radius(8.0), ..Default::default() },
                            ..Default::default()
                        })
                        .into(),
                    };
                    let face = column![
                        thumb,
                        text(short(&r.title, 26)).size(14).color(rgb(TEXT_1)).wrapping(one_line),
                        text(short(&r.state, 34)).size(12).color(rgb(TEXT_3)).wrapping(one_line)
                    ]
                    .spacing(6);
                    button(face)
                        .width(Length::FillPortion(1))
                        .padding(12)
                        .style(card)
                        .on_press(Message::Launch(format!("iskra-history restore id={}", r.id)))
                        .into()
                }))
                .spacing(12);
                body = body.push(heading(tr("Pick up where you left off"))).push(cards);
            }
            let pinned = Row::with_children(self.pinned().into_iter().map(|a| {
                let face = column![icon(&a.icon, 36.0), text(short(&a.name, 14)).size(12).color(rgb(TEXT_2)).wrapping(one_line)]
                    .spacing(8)
                    .align_x(alignment::Horizontal::Center);
                button(container(face).center_x(Length::Fill).padding([10, 0]))
                    .width(Length::FillPortion(1))
                    .padding(0)
                    .style(pill(false))
                    .on_press(Message::Launch(a.exec.clone()))
                    .into()
            }))
            .spacing(8);
            body = body.push(heading(tr("Pinned"))).push(pinned);
            // AI, always in the ember tint: questions for the AI panel.
            let mut ideas = vec![tr("Summarize what I did today").to_string()];
            if let Some(r) = self.recent.first() {
                ideas.push(trf("Where was I in {}?", &[&short(&r.title, 22)]));
            }
            ideas.push(tr("Tidy my Downloads folder").into());
            let chips = Row::with_children(ideas.into_iter().map(|idea| {
                button(text(idea.clone()).size(13).color(rgb(0xffd2b3)).wrapping(one_line))
                    .padding([8, 12])
                    .style(ai_chip)
                    .on_press(Message::AskAi(idea))
                    .into()
            }))
            .spacing(8);
            body.push(heading(tr("For right now"))).push(chips).into()
        };

        let user = std::env::var("USER").ok().filter(|u| !u.is_empty()).unwrap_or_else(|| tr("user").into());
        let round = |handle, message| button(container(icon(handle, 18.0)).center(36)).padding(0).style(square(false)).on_press(message);
        let who = button(row![icon(&self.icons.user, 18.0), text(user).size(13).color(rgb(TEXT_1))].spacing(10).align_y(middle))
            .padding([8, 10])
            .style(square(false))
            .on_press(Message::Launch(USER_SETTINGS.into()));
        let all = button(text(if self.all_apps { tr("Back") } else { tr("All apps") }).size(13).color(rgb(TEXT_1)))
            .padding([8, 14])
            .style(quiet)
            .on_press(Message::AllApps);
        let account = row![who, horizontal_space(), all, round(&self.icons.sliders, Message::Launch(SETTINGS.into())), round(&self.icons.power, Message::Toggle(Popup::Power))]
            .spacing(8)
            .align_y(middle);
        let rule = container(horizontal_space()).width(Length::Fill).height(1).style(|_: &Theme| container::Style {
            background: Some(Background::Color(rgb(LINE))),
            ..Default::default()
        });

        let hub = column![ask, container(body).height(Length::Fill), rule, account].spacing(16);
        container(hub).padding(20).width(Length::Fill).height(Length::Fill).style(|_: &Theme| container::Style {
            background: Some(Background::Color(Color { a: 0.94, ..rgb(0x1c1f26) })),
            border: Border { color: rgb(LINE), width: 1.0, radius: border::radius(20.0) },
            text_color: Some(rgb(TEXT_1)),
            ..Default::default()
        })
        .into()
    }

    /// The Hub's pinned apps.
    fn pinned(&self) -> Vec<&AppEntry> {
        PINNED.iter().filter_map(|id| self.apps.iter().find(|a| a.id.eq_ignore_ascii_case(id))).collect()
    }

    /// Every app, A to Z under their first letters.
    fn all_apps_list(&self) -> Element<'_, Message> {
        let mut sorted: Vec<&AppEntry> = self.apps.iter().collect();
        sorted.sort_by_key(|a| a.name.to_lowercase());
        let mut list = Column::new().spacing(2);
        let mut last = None;
        for a in sorted {
            let letter = a.name.chars().next().filter(|c| c.is_alphabetic()).map_or('#', |c| c.to_ascii_uppercase());
            if last != Some(letter) {
                last = Some(letter);
                list = list.push(container(text(letter.to_string()).size(12).color(rgb(TEXT_3))).padding([6, 10]));
            }
            let line = row![icon(&a.icon, 24.0), text(short(&a.name, 40)).size(14)].spacing(12).align_y(alignment::Vertical::Center);
            list = list.push(button(line).width(Length::Fill).height(44).padding([0, 10]).style(square(false)).on_press(Message::Launch(a.exec.clone())));
        }
        scrollable(list).height(Length::Fill).into()
    }

    /// The search's results, grouped by where they come from; Enter runs the lit one.
    fn results(&self) -> Element<'_, Message> {
        let mut list = Column::new().spacing(2);
        for (i, hit) in self.hits.iter().enumerate() {
            if i == 0 || self.hits[i - 1].source != hit.source {
                let label = text(tr(hit.source.label())).size(11).color(white(0.5));
                list = list.push(container(label).padding([4, 12]).height((RUNNER_GROUP - 2) as f32).align_y(alignment::Vertical::Bottom));
            }
            let title = column![
                text(short(&hit.title, 64)).size(14),
                text(short(&hit.subtitle, 80)).size(11).color(white(0.55))
            ]
            .spacing(1);
            let line = row![icon(&self.hit_icon(hit), 26.0), title].spacing(12).align_y(alignment::Vertical::Center);
            list = list.push(
                button(line)
                    .width(Length::Fill)
                    .height((RUNNER_ROW - 2) as f32)
                    .padding([6, 12])
                    .style(flat(i == self.pick))
                    .on_press(Message::Run(hit.run.clone())),
            );
        }
        scrollable(list).height(Length::Fill).into()
    }

    fn hit_icon(&self, hit: &runner::Hit) -> svg::Handle {
        use runner::{Run, Source};
        let app = |exec: &str| self.apps.iter().find(|a| a.exec == exec).map(|a| a.icon.clone());
        let window = |id: u64| self.windows.iter().find(|w| w.id == id).and_then(|w| self.app_of(w)).map(|i| self.apps[i].icon.clone());
        let found = match &hit.run {
            Run::Launch(exec) if hit.source == Source::App => app(exec),
            Run::Activate(id) => window(*id),
            _ => None,
        };
        found.unwrap_or_else(|| {
            match hit.source {
                Source::Calculator | Source::Command => &self.icons.tools,
                Source::Window => &self.icons.window,
                Source::Action => &self.icons.power,
                Source::Setting | Source::App => &self.icons.sliders,
                Source::File => &self.icons.desktop,
                Source::Web => &self.icons.globe,
                Source::Ai => &self.icons.sparkles,
            }
            .clone()
        })
    }

    /// The action centre: the right edge, the screen's height. Notifications, then quick
    /// toggles and sliders at the bottom, within reach of the taskbar.
    fn settings(&self) -> Element<'_, Message> {
        let middle = alignment::Vertical::Center;
        // A toggle tile: lit with the accent when on; dim and inert where there is no such thing.
        let tile = |handle: &svg::Handle, label: &'static str, on: Option<bool>, message: fn(bool) -> Message| {
            let face = column![icon(handle, 20.0), text(label).size(12)].spacing(8);
            let lit = on == Some(true);
            let tile = button(container(face).padding([10, 2]).width(Length::Fill).height(Length::Fill))
                .width(Length::FillPortion(1))
                .height(72)
                .padding(0)
                .style(move |_: &Theme, status| {
                    let hover = matches!(status, button::Status::Hovered | button::Status::Pressed);
                    let base = if lit { Color { a: if hover { 0.85 } else { 0.7 }, ..ACCENT } } else { white(if hover { 0.16 } else { 0.1 }) };
                    button::Style {
                        background: Some(Background::Color(base)),
                        border: Border { radius: border::radius(2.0), ..Default::default() },
                        text_color: white(if on.is_some() { 0.95 } else { 0.45 }),
                        ..Default::default()
                    }
                });
            match on {
                Some(on) => tile.on_press(message(!on)),
                None => tile,
            }
        };
        let toggles = row![
            tile(&self.icons.wifi, "Wi-Fi", self.wifi, Message::Wifi),
            tile(&self.icons.bluetooth, "Bluetooth", self.bluetooth, Message::Bluetooth),
            tile(&self.icons.moon, tr("Night light"), Some(self.night.is_some()), Message::Night),
            tile(&self.icons.bell_off, tr("Do not disturb"), Some(self.dnd), Message::Dnd),
        ]
        .spacing(4);

        let slide = |handle, value: u8, message: fn(u8) -> Message| {
            row![icon(handle, 18.0), slider(0..=100, value, message), text(format!("{value}%")).size(12).width(36)]
                .spacing(12)
                .align_y(middle)
        };
        let mut controls = column![toggles].spacing(14);
        match self.volume {
            Some(v) => controls = controls.push(slide(&self.icons.volume, v, Message::Volume)),
            None => {
                let none = row![icon(&self.icons.volume, 18.0), text(tr("No sound device")).size(12).color(white(0.6))];
                controls = controls.push(none.spacing(12).align_y(middle));
            }
        }
        if let Some((_, b)) = &self.brightness {
            controls = controls.push(slide(&self.icons.sun, *b, Message::Brightness));
        }

        let quiet = if self.dnd { tr("Do not disturb is on") } else { tr("No new notifications") };
        let body = column![
            text(tr("Notifications")).size(17),
            container(text(quiet).size(13).color(white(0.55))).center(Length::Fill),
            container(horizontal_space()).width(Length::Fill).height(1).style(|_: &Theme| container::Style {
                background: Some(Background::Color(white(0.12))),
                ..Default::default()
            }),
            controls,
        ]
        .spacing(14);
        container(body).padding(18).width(Length::Fill).height(Length::Fill).style(glass(0.0)).into()
    }

    /// Night light: a warm tint over everything that lets the pointer through.
    fn set_night(&mut self, on: bool) -> Task<Message> {
        match (on, self.night.take()) {
            (true, None) => {
                let id = Id::unique();
                self.night = Some(id);
                get_layer_surface(SctkLayerSurfaceSettings {
                    id,
                    layer: Layer::Overlay,
                    namespace: "iskra-night".into(),
                    keyboard_interactivity: KeyboardInteractivity::None,
                    input_zone: Some(Vec::new()),
                    anchor: Anchor::TOP | Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT,
                    // The whole screen, whatever its size.
                    size: Some((None, None)),
                    size_limits: iced::advanced::layout::Limits::NONE.min_width(1.0).min_height(1.0),
                    exclusive_zone: -1,
                    ..Default::default()
                })
            }
            (false, Some(id)) => destroy(id),
            (_, old) => {
                self.night = old;
                Task::none()
            }
        }
    }
}

fn listen(event: Event, _: event::Status, id: Id) -> Option<Message> {
    match event {
        Event::PlatformSpecific(PlatformSpecific::Wayland(event::wayland::Event::Layer(e, _, id))) => match e {
            LayerEvent::Focused => Some(Message::Focused(id)),
            LayerEvent::Unfocused => Some(Message::Unfocused(id)),
            LayerEvent::Done => None,
        },
        Event::Window(iced::window::Event::Opened { size, .. } | iced::window::Event::Resized(size)) => {
            Some(Message::Sized(id, size))
        }
        Event::Mouse(iced::mouse::Event::CursorLeft) => Some(Message::Left(id)),
        Event::Keyboard(keyboard::Event::KeyPressed { key: keyboard::Key::Named(key), .. }) => {
            let _ = id;
            match key {
                keyboard::key::Named::Escape => Some(Message::ClosePopup),
                keyboard::key::Named::ArrowDown => Some(Message::Pick(1)),
                keyboard::key::Named::ArrowUp => Some(Message::Pick(-1)),
                _ => None,
            }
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
        // "!…": a shell command line (the launcher's "> command", xdg-open with a quoted path).
        let mut command = match line.strip_prefix('!') {
            Some(script) => {
                let mut sh = Command::new("sh");
                sh.args(["-c", script]);
                sh
            }
            None => {
                let mut words = line.split_whitespace();
                let Some(cmd) = words.next() else { continue };
                let mut c = Command::new(cmd);
                c.args(words);
                c
            }
        };
        match command.stdin(Stdio::null()).spawn() {
            Ok(child) => running.push(child),
            Err(err) => eprintln!("iskra-desktop: cannot start {line}: {err}"),
        }
    }
}

/// For sh: one word, whatever it holds.
fn quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', r"'\''"))
}

/// The file names the launcher searches (runner.rs), from the home folder.
fn search_files() -> Vec<String> {
    std::env::var_os("HOME").map_or_else(Vec::new, |home| runner::files(std::path::Path::new(&home)))
}

const RUNNER_ROW: u32 = 50;
const RUNNER_GROUP: u32 = 26;

/// The search bar's height: the bar, and the results under it (scrolled beyond 9 rows).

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
    fn writer_is_not_the_text_editor() {
        // apps() keeps one app per main kind: Writer must not be one, or it disappears.
        assert_eq!(icons::kind("Iskra Writer"), Kind::Other);
        assert_eq!(icons::kind("COSMIC Text Editor"), Kind::Editor);
        assert_ne!(icons::for_app("Iskra Writer", ""), icons::for_app("Vim", ""), "Writer has its own drawing");
    }

    #[test]
    fn ago_reads_like_a_person() {
        assert_eq!(super::ago(10_000), "closed just now");
        assert_eq!(super::ago(5 * 60_000), "closed 5 min ago");
        assert_eq!(super::ago(3 * 3_600_000), "closed 3 h ago");
        assert_eq!(super::ago(49 * 3_600_000), "closed 2 d ago");
    }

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
