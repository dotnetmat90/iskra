//! Iskra Settings (DESIGN.md): the pages that are Iskra's own, in a left nav. Appearance writes
//! COSMIC's theme as COSMIC Settings does (builder, then the built theme, dark and light), so every
//! COSMIC app and cosmic-comp follow it; "Follow time of day" is switched by the panel
//! (iskra-desktop), as the image has no cosmic-settings-daemon. History and privacy talk to
//! iskra-history through iskra-agent; Drivers opens iskra-hw; Updates and snapshots use iskra-snap
//! and pacman through pkexec (cosmic-osd is the session's polkit agent). Everything else (displays,
//! Wi-Fi, keyboard, users) stays in COSMIC Settings, one button away.

use cosmic::app::Task;
use cosmic::cosmic_config::CosmicConfigEntry;
use cosmic::cosmic_theme::palette::Srgb;
use cosmic::cosmic_theme::{Theme, ThemeBuilder, ThemeMode};
use cosmic::iced::{Background, Border, Color, Length, Size};
use cosmic::widget::{self, button, nav_bar, settings, text};
use cosmic::{executor, ApplicationExt, Core, Element};
use serde_json::Value;
use std::process::{Command, Stdio};

/// Ember first (DESIGN.md's accent), then the activity colours and a blue.
const ACCENTS: [(&str, u32); 5] =
    [("Ember", 0xFF7A2F), ("Violet", 0x8C6BFF), ("Teal", 0x3DC9A0), ("Amber", 0xE8A23D), ("Blue", 0x4C9BFF)];
/// A page: a column in libcosmic's theme (iced's own Theme is the default otherwise).
type Col<'a> = widget::Column<'a, Msg, cosmic::Theme, cosmic::Renderer>;

const SCALES: [f32; 5] = [1.0, 1.25, 1.5, 1.75, 2.0];
const SCALE_LABELS: [&str; 5] = ["100 %", "125 %", "150 %", "175 %", "200 %"];

fn main() {
    let s = cosmic::app::Settings::default().size(Size::new(900., 640.));
    if let Err(e) = cosmic::app::run::<Ui>(s, ()) {
        eprintln!("iskra-settings: {e}");
        std::process::exit(1);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Page {
    Appearance,
    History,
    Drivers,
    Updates,
    Ai,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Dark,
    Light,
    Auto,
}

#[derive(Clone, Debug)]
enum Msg {
    Accent(u32),
    Mode(Mode),
    Scale(usize),
    Pause(bool),
    DeleteHour,
    Snapshot,
    Update,
    Done(String),
    Open(&'static str),
    Key(String),
    SaveKey,
}

/// A display as cosmic-randr lists it: name, mode, refresh in Hz.
struct Output {
    name: String,
    size: (u32, u32),
    refresh: String,
}

struct Ui {
    core: Core,
    nav: nav_bar::Model,
    accent: u32,
    mode: Mode,
    output: Option<Output>,
    scale: Option<usize>,
    paused: bool,
    snapshots: Vec<Value>,
    busy: bool,
    status: String,
    /// The AI key being typed (never shown back), and whether one is saved.
    key: String,
    has_key: bool,
}

impl cosmic::Application for Ui {
    type Executor = executor::Default;
    type Flags = ();
    type Message = Msg;
    const APP_ID: &'static str = "org.iskra.Settings";

    fn core(&self) -> &Core {
        &self.core
    }
    fn core_mut(&mut self) -> &mut Core {
        &mut self.core
    }

    fn init(core: Core, _: ()) -> (Self, Task<Msg>) {
        let mut nav = nav_bar::Model::default();
        // `iskra-settings history` etc. opens that page (the Hub's search, History's Privacy).
        let first = std::env::args().nth(1).unwrap_or_default();
        for (label, page, word) in [
            ("Appearance", Page::Appearance, "appearance"),
            ("History and privacy", Page::History, "history"),
            ("Drivers", Page::Drivers, "drivers"),
            ("Updates and snapshots", Page::Updates, "updates"),
            ("AI", Page::Ai, "ai"),
        ] {
            let item = nav.insert().text(label).data(page);
            if word == first || (first.is_empty() && page == Page::Appearance) {
                item.activate();
            }
        }
        if nav.active_data::<Page>().is_none() {
            nav.activate_position(0);
        }
        let (output, scale) = display();
        let mut ui = Ui {
            core,
            nav,
            accent: accent(),
            mode: mode(),
            output,
            scale,
            paused: agent(&["history_pause"]).map(|v| v["paused"] == true).unwrap_or(false),
            snapshots: snapshots(),
            busy: false,
            status: String::new(),
            key: String::new(),
            has_key: std::fs::read_to_string(key_path()).is_ok_and(|k| !k.trim().is_empty()),
        };
        ui.set_header_title("Settings".into());
        let title = ui.core.main_window_id().map(|id| ui.set_window_title("Settings".into(), id));
        (ui, title.unwrap_or_else(Task::none))
    }

    fn nav_model(&self) -> Option<&nav_bar::Model> {
        Some(&self.nav)
    }

    fn on_nav_select(&mut self, id: nav_bar::Id) -> Task<Msg> {
        self.nav.activate(id);
        self.status.clear();
        Task::none()
    }

    fn update(&mut self, msg: Msg) -> Task<Msg> {
        match msg {
            Msg::Accent(c) => {
                self.accent = c;
                self.status = set_theme(Some(c)).err().unwrap_or_default();
            }
            Msg::Mode(m) => {
                self.mode = m;
                self.status = set_mode(m).err().unwrap_or_default();
            }
            Msg::Scale(i) => {
                let Some(o) = &self.output else { return Task::none() };
                let (w, h) = (o.size.0.to_string(), o.size.1.to_string());
                let s = SCALES[i].to_string();
                match run("cosmic-randr", &["mode", "--scale", &s, "--refresh", &o.refresh, &o.name, &w, &h]) {
                    Ok(_) => self.scale = Some(i),
                    Err(e) => self.status = e,
                }
            }
            Msg::Pause(on) => match agent(&["history_pause", &format!("on={on}")]) {
                Ok(_) => self.paused = on,
                Err(e) => self.status = e,
            },
            Msg::DeleteHour => {
                let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_millis();
                let (from, to) = (format!("from={}", now - 3_600_000), format!("to={now}"));
                self.status = match agent(&["history_delete", &from, &to]) {
                    Ok(_) => "Deleted the last hour of history.".into(),
                    Err(e) => e,
                };
            }
            Msg::Snapshot => return self.background(&["iskra-snap", "create", "--desc", "from Settings", "--json"], "Snapshot taken."),
            Msg::Update => return self.background(&["pacman", "-Syu", "--noconfirm"], "Up to date."),
            Msg::Done(s) => {
                self.busy = false;
                self.status = s;
                self.snapshots = snapshots();
            }
            Msg::Open(cmd) => spawn(cmd),
            Msg::Key(k) => self.key = k,
            Msg::SaveKey => {
                self.status = match save_key(self.key.trim()) {
                    Ok(()) => {
                        self.has_key = !self.key.trim().is_empty();
                        if self.has_key { "Key saved.".into() } else { "Key removed.".into() }
                    }
                    Err(e) => e,
                };
                self.key.clear();
            }
        }
        Task::none()
    }

    fn view(&self) -> Element<'_, Msg> {
        let sp = cosmic::theme::spacing();
        let page = match self.nav.active_data::<Page>().copied().unwrap_or(Page::Appearance) {
            Page::Appearance => self.appearance(),
            Page::History => self.history(),
            Page::Drivers => self.drivers(),
            Page::Updates => self.updates(),
            Page::Ai => self.ai(),
        };
        let mut page = page.spacing(sp.space_m);
        if !self.status.is_empty() {
            page = page.push(text::body(&self.status));
        }
        widget::container(widget::scrollable(page.width(Length::Fill)))
            .padding(sp.space_l)
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    }
}

impl Ui {
    fn appearance(&self) -> Col<'_> {
        let mut swatches = widget::row::with_capacity(ACCENTS.len()).spacing(8);
        for (_, c) in ACCENTS {
            swatches = swatches.push(swatch(c, c == self.accent));
        }
        let name = ACCENTS.iter().find(|a| a.1 == self.accent).map_or("Custom", |a| a.0);
        let look = settings::section()
            .title("Look")
            .add(settings::item::builder("Accent colour").description(name).control(swatches))
            .add(settings::item::builder("Dark").radio(Mode::Dark, Some(self.mode), Msg::Mode))
            .add(settings::item::builder("Light").radio(Mode::Light, Some(self.mode), Msg::Mode))
            .add(
                settings::item::builder("Follow time of day")
                    .description("Light from 7:00, dark from 19:00")
                    .radio(Mode::Auto, Some(self.mode), Msg::Mode),
            );
        let mut display = settings::section().title("Display");
        display = match &self.output {
            Some(o) => display.add(
                settings::item::builder("Scale")
                    .description(format!("{} · {}×{}", o.name, o.size.0, o.size.1))
                    .control(widget::dropdown(&SCALE_LABELS, self.scale, Msg::Scale)),
            ),
            None => display.add(settings::item::builder("Scale").description("No display found").control(widget::Space::new().width(1))),
        };
        // ponytail: no blur or reduce motion: cosmic-comp 1.12 has neither setting. Add them when it does.
        Col::new()
            .push(text::title2("Appearance"))
            .push(look)
            .push(display)
            .push(more())
    }

    fn history(&self) -> Col<'_> {
        let rec = settings::section()
            .title("Recording")
            .add(
                settings::item::builder("Remember my windows")
                    .description("History keeps a picture and the state of each window you use, on this computer only.")
                    .toggler(!self.paused, |on| Msg::Pause(!on)),
            )
            .add(
                settings::item::builder("Delete the last hour")
                    .control(button::destructive("Delete").on_press(Msg::DeleteHour)),
            )
            .add(settings::item::builder("Open History").control(button::standard("Open").on_press(Msg::Open("iskra-history show"))));
        Col::new().push(text::title2("History and privacy")).push(rec)
    }

    fn drivers(&self) -> Col<'_> {
        let s = settings::section().title("Graphics").add(
            settings::item::builder("Graphics drivers")
                .description("Which driver your GPU uses: NVIDIA's or the open-source one.")
                .control(button::standard("Open Drivers").on_press(Msg::Open("iskra-hw"))),
        );
        Col::new().push(text::title2("Drivers")).push(s)
    }

    fn updates(&self) -> Col<'_> {
        let busy = |l: &'static str| if self.busy { "Working…" } else { l };
        let mut s = settings::section()
            .title("Updates")
            .add(
                settings::item::builder("Update the system")
                    .description("A snapshot is taken first, so an update can be rolled back from the boot menu.")
                    .control(button::suggested(busy("Update now")).on_press_maybe((!self.busy).then_some(Msg::Update))),
            );
        s = s.add(
            settings::item::builder("Snapshot now")
                .description("Keep the system as it is now.")
                .control(button::standard(busy("Take snapshot")).on_press_maybe((!self.busy).then_some(Msg::Snapshot))),
        );
        let mut list = settings::section().title("Snapshots");
        for snap in self.snapshots.iter().take(12) {
            let kind = snap["kind"].as_str().unwrap_or("");
            let what = snap["description"].as_str().filter(|d| !d.is_empty()).unwrap_or(kind);
            list = list.add(
                settings::item::builder(what.to_string())
                    .description(format!("#{} · {} · {kind}", snap["id"], snap["when"].as_str().unwrap_or("")))
                    .control(widget::Space::new().width(1)),
            );
        }
        if self.snapshots.is_empty() {
            list = list.add(settings::item::builder("No snapshots yet").control(widget::Space::new().width(1)));
        }
        Col::new().push(text::title2("Updates and snapshots")).push(s).push(list)
    }

    fn ai(&self) -> Col<'_> {
        let input = widget::text_input(if self.has_key { "A key is saved. Paste a new one to replace it" } else { "Paste your Anthropic API key" }, &self.key)
            .password()
            .on_input(Msg::Key)
            .on_submit(|_| Msg::SaveKey)
            .width(Length::Fill);
        let save = if self.key.trim().is_empty() && self.has_key { "Remove key" } else { "Save" };
        let s = settings::section()
            .title("Claude")
            .add(
                settings::item::builder("API key")
                    .description("Writer, Photos, PDF, History and the Hub ask Claude with this key. It stays on this computer, in ~/.config/iskra/ai-key, readable only by you.")
                    .control(widget::Space::new().width(1)),
            )
            .add(widget::row::with_capacity(2).spacing(8).push(input).push(button::suggested(save).on_press(Msg::SaveKey)));
        Col::new().push(text::title2("AI")).push(s)
    }

    /// Runs a command as root (pkexec) off the UI thread; `done` is shown when it succeeds.
    fn background(&mut self, cmd: &[&str], done: &'static str) -> Task<Msg> {
        self.busy = true;
        self.status.clear();
        let cmd: Vec<String> = cmd.iter().map(|s| s.to_string()).collect();
        let (tx, rx) = cosmic::iced::futures::channel::oneshot::channel();
        std::thread::spawn(move || {
            let r = match Command::new("pkexec").args(&cmd).stdin(Stdio::null()).output() {
                Ok(o) if o.status.success() => done.to_string(),
                Ok(o) => {
                    let err = String::from_utf8_lossy(&o.stderr);
                    err.lines().last().map_or_else(|| "Not authorized.".to_string(), str::to_string)
                }
                Err(e) => format!("pkexec: {e}"),
            };
            let _ = tx.send(r);
        });
        cosmic::task::future(async move { Msg::Done(rx.await.unwrap_or_else(|_| "Stopped.".into())) })
    }
}

fn key_path() -> std::path::PathBuf {
    std::path::PathBuf::from(std::env::var("HOME").unwrap_or_default()).join(".config/iskra/ai-key")
}

/// Writes the key readable only by the user (0600 from the start); an empty key removes it.
fn save_key(key: &str) -> Result<(), String> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let path = key_path();
    if key.is_empty() {
        return std::fs::remove_file(&path).or_else(|e| if e.kind() == std::io::ErrorKind::NotFound { Ok(()) } else { Err(e) }).map_err(|e| e.to_string());
    }
    std::fs::create_dir_all(path.parent().unwrap()).map_err(|e| e.to_string())?;
    let mut f = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&path).map_err(|e| e.to_string())?;
    // An older file keeps its mode on open: make it private too.
    use std::os::unix::fs::PermissionsExt;
    f.set_permissions(std::fs::Permissions::from_mode(0o600)).map_err(|e| e.to_string())?;
    f.write_all(format!("{key}\n").as_bytes()).map_err(|e| e.to_string())
}

fn more<'a>() -> Element<'a, Msg> {
    settings::section()
        .add(
            settings::item::builder("More settings")
                .description("Displays, Wi-Fi, Bluetooth, sound, keyboard, users")
                .control(button::standard("COSMIC Settings").on_press(Msg::Open("cosmic-settings"))),
        )
        .into()
}

/// A round accent swatch; the picked one has a light ring.
fn swatch<'a>(c: u32, picked: bool) -> Element<'a, Msg> {
    let color = hex(c);
    let dot = widget::container(widget::Space::new().width(28).height(28)).class(cosmic::theme::Container::custom(move |_| {
        widget::container::Style {
            background: Some(Background::Color(color)),
            border: Border { color: if picked { hex(0xECEDEF) } else { Color::TRANSPARENT }, width: 2., radius: 14.0.into() },
            ..Default::default()
        }
    }));
    button::custom(dot).padding(2).class(cosmic::theme::Button::Text).on_press(Msg::Accent(c)).into()
}

fn hex(h: u32) -> Color {
    Color::from_rgb8((h >> 16) as u8, (h >> 8) as u8, h as u8)
}

fn to_hex(c: Srgb) -> u32 {
    let b = |v: f32| (v.clamp(0., 1.) * 255.).round() as u32;
    b(c.red) << 16 | b(c.green) << 8 | b(c.blue)
}

fn builder(dark: bool) -> Result<(cosmic::cosmic_config::Config, ThemeBuilder), String> {
    let config = if dark { ThemeBuilder::dark_config() } else { ThemeBuilder::light_config() }.map_err(|e| e.to_string())?;
    let b = match ThemeBuilder::get_entry(&config) {
        Ok(b) => b,
        // Iskra's dark builder sets only some keys (the rest default); a light one may not exist yet.
        Err((_, b)) if dark => b,
        Err(_) => ThemeBuilder::light(),
    };
    Ok((config, b))
}

fn accent() -> u32 {
    builder(true).ok().and_then(|(_, b)| b.accent).map_or(ACCENTS[0].1, to_hex)
}

/// Writes the accent into both builders and rebuilds both themes (what COSMIC Settings does).
fn set_theme(accent: Option<u32>) -> Result<(), String> {
    for dark in [true, false] {
        let (config, mut b) = builder(dark)?;
        if let Some(c) = accent {
            let c = hex(c);
            b.accent = Some(Srgb::new(c.r, c.g, c.b));
            // The active window's border follows the accent (DESIGN.md: 1 px in the accent).
            b.window_hint = b.accent;
            b.write_entry(&config).map_err(|e| e.to_string())?;
        }
        let theme = if dark { Theme::dark_config() } else { Theme::light_config() }.map_err(|e| e.to_string())?;
        b.build().write_entry(&theme).map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn mode() -> Mode {
    let m = ThemeMode::config().ok().map(|c| ThemeMode::get_entry(&c).unwrap_or_else(|(_, m)| m)).unwrap_or_default();
    if m.auto_switch {
        Mode::Auto
    } else if m.is_dark {
        Mode::Dark
    } else {
        Mode::Light
    }
}

fn set_mode(m: Mode) -> Result<(), String> {
    if m != Mode::Dark {
        // The light theme must exist, in the same accent.
        set_theme(None)?;
    }
    let config = ThemeMode::config().map_err(|e| e.to_string())?;
    let mut t = ThemeMode::get_entry(&config).unwrap_or_else(|(_, t)| t);
    t.auto_switch = m == Mode::Auto;
    t.is_dark = match m {
        Mode::Dark => true,
        Mode::Light => false,
        Mode::Auto => !day(),
    };
    t.write_entry(&config).map_err(|e| e.to_string())
}

/// 7:00 to 19:00, local time (as the panel switches it).
fn day() -> bool {
    run("date", &["+%H"]).ok().and_then(|h| h.trim().parse::<u32>().ok()).is_some_and(|h| (7..19).contains(&h))
}

/// The first enabled display and its scale, from `cosmic-randr list`.
fn display() -> (Option<Output>, Option<usize>) {
    let Ok(out) = run("cosmic-randr", &["list"]) else { return (None, None) };
    parse_randr(&strip_ansi(&out))
}

fn parse_randr(list: &str) -> (Option<Output>, Option<usize>) {
    let (mut name, mut size, mut refresh, mut scale) = (None, None, None, None);
    for line in list.lines() {
        if !line.starts_with(' ') && line.contains("(enabled)") {
            if name.is_some() {
                break;
            }
            name = line.split_whitespace().next().map(str::to_string);
        } else if name.is_some() && line.trim_start().starts_with("Scale:") {
            let pct: Option<f32> = line.split(':').nth(1).and_then(|s| s.trim().trim_end_matches('%').parse().ok());
            scale = pct.and_then(|p| SCALES.iter().position(|s| (s * 100. - p).abs() < 1.));
        } else if name.is_some() && line.contains("(current)") {
            let mut it = line.split_whitespace();
            let wh = it.next().and_then(|m| m.split_once('x')).and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)));
            size = wh;
            refresh = it.nth(1).map(str::to_string);
        }
    }
    let output = (|| Some(Output { name: name?, size: size?, refresh: refresh? }))();
    (output, scale)
}

fn strip_ansi(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut esc = false;
    for c in s.chars() {
        match (esc, c) {
            (false, '\x1b') => esc = true,
            (true, c) if c.is_ascii_alphabetic() => esc = false,
            (true, _) => {}
            (false, c) => out.push(c),
        }
    }
    out
}

fn snapshots() -> Vec<Value> {
    let v: Value = run("iskra-snap", &["list", "--json"]).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
    let mut list = v["snapshots"].as_array().cloned().unwrap_or_default();
    list.sort_by_key(|s| std::cmp::Reverse(s["id"].as_u64()));
    list
}

fn agent(args: &[&str]) -> Result<Value, String> {
    serde_json::from_str(&run("iskra-agent", args)?).map_err(|e| e.to_string())
}

fn run(cmd: &str, args: &[&str]) -> Result<String, String> {
    let out = Command::new(cmd).args(args).stdin(Stdio::null()).output().map_err(|e| format!("{cmd}: {e}"))?;
    if !out.status.success() {
        return Err(format!("{cmd}: {}", String::from_utf8_lossy(&out.stderr).trim()));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

fn spawn(cmd: &str) {
    let _ = Command::new("sh").args(["-c", &format!("{cmd} >/dev/null 2>&1 &")]).status();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn randr() {
        let list = "\x1b[1mVirtual-1\x1b[0m \x1b[1;32m(enabled)\x1b[0m\n  Scale: 200%\n  Modes:\n    \x1b[35m2560x1600\x1b[0m @ \x1b[36m 60.000 Hz\x1b[0m\x1b[1;35m (current)\x1b[0m\n";
        let (o, s) = parse_randr(&strip_ansi(list));
        let o = o.unwrap();
        assert_eq!((o.name.as_str(), o.size, o.refresh.as_str(), s), ("Virtual-1", (2560, 1600), "60.000", Some(4)));
        assert_eq!(to_hex(Srgb::new(1., 122. / 255., 47. / 255.)), 0xFF7A2F);
    }
}
