//! Iskra Settings (DESIGN.md): the pages that are Iskra's own, in a left nav. Appearance writes
//! COSMIC's theme as COSMIC Settings does (builder, then the built theme, dark and light), so every
//! COSMIC app and cosmic-comp follow it; "Follow time of day" is switched by the panel
//! (iskra-desktop), as the image has no cosmic-settings-daemon. History and privacy talk to
//! iskra-history through iskra-agent; Drivers opens iskra-hw; Updates and snapshots use iskra-snap
//! and pacman through pkexec (cosmic-osd is the session's polkit agent). Everything else (displays,
//! Wi-Fi, keyboard, users) stays in COSMIC Settings, one button away.

mod about;
mod ai;
mod i18n;
#[path = "../../iskra-photos/src/style.rs"]
mod style;

use cosmic::app::Task;
use i18n::{tr, tr_any};
use cosmic::cosmic_config::CosmicConfigEntry;
use cosmic::cosmic_theme::palette::Srgb;
use cosmic::cosmic_theme::{Theme, ThemeBuilder, ThemeMode};
use cosmic::iced::Length;
use cosmic::widget::{self, button, nav_bar, settings, text};
use cosmic::{executor, ApplicationExt, Core, Element};
use serde_json::Value;
use std::process::{Command, Stdio};

/// A page: a column in libcosmic's theme (iced's own Theme is the default otherwise).
type Col<'a> = ai::Col<'a>;

const SCALES: [f32; 5] = [1.0, 1.25, 1.5, 1.75, 2.0];
const SCALE_LABELS: [&str; 5] = ["100 %", "125 %", "150 %", "175 %", "200 %"];

fn main() {
    if let Err(e) = cosmic::app::run::<Ui>(style::settings(900., 640.), ()) {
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
    About,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Dark,
    Light,
    Auto,
}

#[derive(Clone, Debug)]
enum Msg {
    Mode(Mode),
    Scale(usize),
    Pause(bool),
    DeleteHour,
    Snapshot,
    Update,
    Done(String),
    Open(&'static str),
    Ai(ai::AiMsg),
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
    mode: Mode,
    output: Option<Output>,
    scale: Option<usize>,
    paused: bool,
    snapshots: Vec<Value>,
    busy: bool,
    status: String,
    /// Settings › AI (src/ai.rs).
    ai: ai::State,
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
            (tr("Appearance"), Page::Appearance, "appearance"),
            (tr("History and privacy"), Page::History, "history"),
            (tr("Drivers"), Page::Drivers, "drivers"),
            (tr("Updates and snapshots"), Page::Updates, "updates"),
            (tr("AI"), Page::Ai, "ai"),
            (tr("About"), Page::About, "about"),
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
        let (ai, ai_task) = ai::State::load();
        let mut ui = Ui {
            core,
            nav,
            mode: mode(),
            output,
            scale,
            paused: agent(&["history_pause"]).map(|v| v["paused"] == true).unwrap_or(false),
            snapshots: snapshots(),
            busy: false,
            status: String::new(),
            ai,
        };
        ui.set_header_title(tr("Settings").into());
        let title = ui.core.main_window_id().map(|id| ui.set_window_title(tr("Settings").into(), id));
        (ui, Task::batch([title.unwrap_or_else(Task::none), ai_task]))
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
                    Ok(_) => tr("Deleted the last hour of history.").into(),
                    Err(e) => e,
                };
            }
            Msg::Snapshot => return self.background(&["iskra-snap", "create", "--desc", "from Settings", "--json"], tr("Snapshot taken.")),
            Msg::Update => return self.background(&["pacman", "-Syu", "--noconfirm"], tr("Up to date.")),
            Msg::Done(s) => {
                self.busy = false;
                self.status = s;
                self.snapshots = snapshots();
            }
            Msg::Open(cmd) => spawn(cmd),
            Msg::Ai(m) => return self.ai.update(m),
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
            Page::Ai => self.ai.view(),
            Page::About => about::view(),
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
        let look = settings::section()
            .title(tr("Look"))
            .add(settings::item::builder(tr("Dark")).radio(Mode::Dark, Some(self.mode), Msg::Mode))
            .add(settings::item::builder(tr("Light")).radio(Mode::Light, Some(self.mode), Msg::Mode))
            .add(
                settings::item::builder(tr("Follow time of day"))
                    .description(tr("Light from 7:00, dark from 19:00"))
                    .radio(Mode::Auto, Some(self.mode), Msg::Mode),
            );
        let mut display = settings::section().title(tr("Display"));
        display = match &self.output {
            Some(o) => display.add(
                settings::item::builder(tr("Scale"))
                    .description(format!("{} · {}×{}", o.name, o.size.0, o.size.1))
                    .control(widget::dropdown(&SCALE_LABELS, self.scale, Msg::Scale)),
            ),
            None => display.add(settings::item::builder(tr("Scale")).description(tr("No display found")).control(widget::Space::new().width(1))),
        };
        // ponytail: no blur or reduce motion: cosmic-comp 1.12 has neither setting. Add them when it does.
        Col::new()
            .push(text::title2(tr("Appearance")))
            .push(look)
            .push(display)
            .push(more())
    }

    fn history(&self) -> Col<'_> {
        let rec = settings::section()
            .title(tr("Recording"))
            .add(
                settings::item::builder(tr("Remember my windows"))
                    .description(tr("History keeps a picture and the state of each window you use, on this computer only."))
                    .toggler(!self.paused, |on| Msg::Pause(!on)),
            )
            .add(settings::item::builder(tr("Status")).control(text::body(if self.paused { tr("Paused") } else { tr("Recording") })))
            .add(
                settings::item::builder(tr("Delete the last hour"))
                    .control(button::destructive(tr("Delete")).on_press(Msg::DeleteHour)),
            )
            .add(settings::item::builder(tr("Open History")).control(button::standard(tr("Open")).on_press(Msg::Open("iskra-history show"))));
        Col::new().push(text::title2(tr("History and privacy"))).push(rec)
    }

    fn drivers(&self) -> Col<'_> {
        let s = settings::section().title(tr("Graphics")).add(
            settings::item::builder(tr("Graphics drivers"))
                .description(tr("Which driver your GPU uses: NVIDIA's or the open-source one."))
                .control(button::standard(tr("Open Drivers")).on_press(Msg::Open("iskra-hw"))),
        );
        Col::new().push(text::title2(tr("Drivers"))).push(s)
    }

    fn updates(&self) -> Col<'_> {
        let busy = |l: &'static str| if self.busy { tr("Working…") } else { l };
        let mut s = settings::section()
            .title(tr("Updates"))
            .add(
                settings::item::builder(tr("Update the system"))
                    .description(tr("A snapshot is taken first, so an update can be rolled back from the boot menu."))
                    .control(button::suggested(busy(tr("Update now"))).on_press_maybe((!self.busy).then_some(Msg::Update))),
            );
        s = s.add(
            settings::item::builder(tr("Snapshot now"))
                .description(tr("Keep the system as it is now."))
                .control(button::standard(busy(tr("Take snapshot"))).on_press_maybe((!self.busy).then_some(Msg::Snapshot))),
        );
        let mut list = settings::section().title(tr("Snapshots"));
        for snap in self.snapshots.iter().take(12) {
            let kind = snap["kind"].as_str().unwrap_or("");
            let what = snap["description"].as_str().filter(|d| !d.is_empty()).unwrap_or(kind);
            list = list.add(
                settings::item::builder(tr_any(what).to_string())
                    .description(format!("#{} · {} · {}", snap["id"], snap["when"].as_str().unwrap_or(""), tr_any(kind)))
                    .control(widget::Space::new().width(1)),
            );
        }
        if self.snapshots.is_empty() {
            list = list.add(settings::item::builder(tr("No snapshots yet")).control(widget::Space::new().width(1)));
        }
        Col::new().push(text::title2(tr("Updates and snapshots"))).push(s).push(list)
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
                    err.lines().last().map_or_else(|| tr("Not authorized.").to_string(), str::to_string)
                }
                Err(e) => format!("pkexec: {e}"),
            };
            let _ = tx.send(r);
        });
        cosmic::task::future(async move { Msg::Done(rx.await.unwrap_or_else(|_| tr("Stopped.").into())) })
    }
}

fn more<'a>() -> Element<'a, Msg> {
    settings::section()
        .add(
            settings::item::builder(tr("More settings"))
                .description(tr("Displays, Wi-Fi, Bluetooth, sound, keyboard, users"))
                .control(button::standard("COSMIC Settings").on_press(Msg::Open("cosmic-settings"))),
        )
        .into()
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

/// Writes ember (DESIGN.md's only accent) into both builders and rebuilds both themes (what COSMIC
/// Settings does).
fn set_theme() -> Result<(), String> {
    for dark in [true, false] {
        let (config, mut b) = builder(dark)?;
        let c = style::EMBER;
        b.accent = Some(Srgb::new(c.r, c.g, c.b));
        // The active window's border follows the accent (DESIGN.md: 1 px in the accent).
        b.window_hint = b.accent;
        b.write_entry(&config).map_err(|e| e.to_string())?;
        let theme = if dark { Theme::dark_config() } else { Theme::light_config() }.map_err(|e| e.to_string())?;
        let mut built = b.build();
        // Accent text stays neutral in the dark theme (as style::theme(); skel's theme has the same).
        if dark {
            let t = style::TEXT_1;
            built.accent_text = Some(cosmic::cosmic_theme::palette::Srgba::new(t.r, t.g, t.b, 1.0));
        }
        built.write_entry(&theme).map_err(|e| e.to_string())?;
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
    // Both themes exist and are ember (also undoes an accent picked before Iskra dropped the picker).
    set_theme()?;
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
    }
}
