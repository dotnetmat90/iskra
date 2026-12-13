//! The window (libcosmic, so it looks like the COSMIC apps): your Windows apps, and the question
//! shown before a new .exe/.msi runs for the first time.

use crate::core::{self, App, Settings, DPIS, WIN_VERSIONS};
use crate::i18n::{polish, tr, trf};
use cosmic::app::Task;
use cosmic::iced::{Alignment, Length, Size};
use cosmic::widget::{self, button, settings, text};
use cosmic::{executor, ApplicationExt, Core, Element};
use std::path::PathBuf;

pub fn run(file: Option<PathBuf>) {
    let s = cosmic::app::Settings::default().size(Size::new(720., 560.));
    if let Err(e) = cosmic::app::run::<Ui>(s, file) {
        eprintln!("iskra-run: {e}");
        std::process::exit(1);
    }
}

struct Confirm {
    info: core::Inspect,
    name: String,
    portable: bool,
    launcher: bool,
    polish: bool,
}

enum View {
    List,
    Confirm(Confirm),
    Busy(String),
    Logs(String, String),
    Settings(String, Settings, bool),
    Uninstall(String),
    Error(String),
}

#[derive(Clone, Debug)]
enum Msg {
    Back,
    Name(String),
    Portable(bool),
    Launcher(bool),
    Polish(bool),
    Go,
    Done(Result<App, String>),
    Run(String, usize),
    Logs(String),
    Settings(String),
    WinVer(usize),
    Dpi(usize),
    SetPolish(bool),
    SetLauncher(bool),
    Save,
    Saved(Result<App, String>),
    AskUninstall(String),
    Uninstall(String),
}

struct Ui {
    core: Core,
    apps: Vec<App>,
    view: View,
    note: Option<String>,
}

/// Runs blocking work (Wine) off the UI thread.
fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> impl std::future::Future<Output = T> {
    let (tx, rx) = cosmic::iced::futures::channel::oneshot::channel();
    std::thread::spawn(move || {
        let _ = tx.send(f());
    });
    async move { rx.await.expect("worker thread") }
}

fn size(n: u64) -> String {
    if n >= 1 << 20 {
        let mb = format!("{:.1} MB", n as f64 / 1048576.);
        if polish() { mb.replace('.', ",") } else { mb }
    } else {
        format!("{} KB", n.div_ceil(1024))
    }
}

/// `core`'s errors are English (the CLI's JSON): the window's words for the ones it can get.
fn say(e: String) -> String {
    if e == "copying the Wine prefix failed" {
        return tr("Copying the Wine folder failed.").into();
    }
    if e.starts_with("the installer made no shortcuts") {
        return tr("The installer made no shortcuts, so there is nothing to start (see the log).").into();
    }
    if e.starts_with("cannot start wine") {
        return trf("Cannot start Wine. Is it installed?\n{}", &[&e]);
    }
    // "{what} failed ({status}); see {log}"
    if let Some((what, log)) = e.split_once(" failed (").and_then(|(what, rest)| Some((what, rest.split_once("); see ")?.1))) {
        match what {
            "creating the Wine prefix" => return trf("Creating the Wine folder failed. Details are in {}", &[log]),
            "setting the registry" => return trf("Setting up Windows failed. Details are in {}", &[log]),
            "the installer" => return trf("The installer failed. Details are in {}", &[log]),
            _ => {}
        }
    }
    e
}

impl cosmic::Application for Ui {
    type Executor = executor::Default;
    type Flags = Option<PathBuf>;
    type Message = Msg;
    const APP_ID: &'static str = "org.iskra.Run";

    fn core(&self) -> &Core {
        &self.core
    }
    fn core_mut(&mut self) -> &mut Core {
        &mut self.core
    }

    fn init(core: Core, file: Self::Flags) -> (Self, Task<Msg>) {
        let view = match file.map(|f| core::inspect(&f)) {
            None => View::List,
            Some(Err(e)) => View::Error(say(e)),
            Some(Ok(info)) => {
                let name = info.product.clone().unwrap_or_else(|| crate::stem(&info.path));
                let portable = !info.installer;
                View::Confirm(Confirm { info, name, portable, launcher: false, polish: false })
            }
        };
        let mut ui = Ui { core, apps: core::list(), view, note: None };
        let t = ui.set_window_title("Iskra Run".into());
        (ui, t)
    }

    fn update(&mut self, msg: Msg) -> Task<Msg> {
        match msg {
            Msg::Back => {
                self.apps = core::list();
                self.view = View::List;
            }
            Msg::Name(s) => {
                if let View::Confirm(c) = &mut self.view {
                    c.name = s
                }
            }
            Msg::Portable(b) => {
                if let View::Confirm(c) = &mut self.view {
                    c.portable = b
                }
            }
            Msg::Launcher(b) => {
                if let View::Confirm(c) = &mut self.view {
                    c.launcher = b
                }
            }
            Msg::Polish(b) => {
                if let View::Confirm(c) = &mut self.view {
                    c.polish = b
                }
            }
            Msg::Go => {
                let View::Confirm(c) = std::mem::replace(&mut self.view, View::List) else { return Task::none() };
                if c.name.trim().is_empty() {
                    self.view = View::Confirm(c);
                    return Task::none();
                }
                // The user's click: from now on this exact file (by SHA-256) may run.
                if let Err(e) = core::approve(&c.info.source.sha256) {
                    self.view = View::Error(say(e));
                    return Task::none();
                }
                self.view = View::Busy(if c.portable {
                    trf("Preparing {}…", &[&c.name])
                } else {
                    trf("Installing {}… Follow the installer's window.", &[&c.name])
                });
                let settings = Settings { polish: c.polish, ..Default::default() };
                return cosmic::task::future(blocking(move || {
                    let app = core::install(&c.info, c.name.trim(), c.portable, false, settings)?;
                    if c.portable {
                        if c.launcher {
                            core::set_launcher(&app.id, true)?;
                        }
                        core::run(&app.id, 0)?; // "Run": the user asked for it to start
                    }
                    core::load(&app.id)
                }))
                .map(|r| cosmic::Action::App(Msg::Done(r)));
            }
            Msg::Done(r) => {
                self.apps = core::list();
                match r {
                    Ok(app) => {
                        self.note = Some(match (app.kind.as_str(), app.launcher) {
                            ("portable", false) => trf("{} is running.", &[&app.name]),
                            _ => trf("{} is ready, also in the launcher.", &[&app.name]),
                        });
                        self.view = View::List;
                    }
                    Err(e) => self.view = View::Error(say(e)),
                }
            }
            Msg::Run(id, i) => {
                self.note = Some(match core::run(&id, i) {
                    Ok(_) => tr("Starting…").into(),
                    Err(e) => say(e),
                });
            }
            Msg::Logs(id) => self.view = View::Logs(id.clone(), core::logs(&id)),
            Msg::Settings(id) => {
                if let Ok(app) = core::load(&id) {
                    self.view = View::Settings(id, app.settings, app.launcher);
                }
            }
            Msg::WinVer(i) => {
                if let View::Settings(_, s, _) = &mut self.view {
                    s.winver = WIN_VERSIONS[i].into()
                }
            }
            Msg::Dpi(i) => {
                if let View::Settings(_, s, _) = &mut self.view {
                    s.dpi = DPIS[i]
                }
            }
            Msg::SetPolish(b) => {
                if let View::Settings(_, s, _) = &mut self.view {
                    s.polish = b
                }
            }
            Msg::SetLauncher(b) => {
                if let View::Settings(_, _, l) = &mut self.view {
                    *l = b
                }
            }
            Msg::Save => {
                let View::Settings(id, s, launcher) = std::mem::replace(&mut self.view, View::Busy(tr("Saving…").into())) else {
                    return Task::none();
                };
                return cosmic::task::future(blocking(move || {
                    core::set_launcher(&id, launcher)?;
                    core::set_settings(&id, s)
                }))
                .map(|r| cosmic::Action::App(Msg::Saved(r)));
            }
            Msg::Saved(r) => {
                self.apps = core::list();
                self.view = match r {
                    Ok(app) => {
                        self.note = Some(trf("{} saved.", &[&app.name]));
                        View::List
                    }
                    Err(e) => View::Error(say(e)),
                };
            }
            Msg::AskUninstall(id) => self.view = View::Uninstall(id),
            Msg::Uninstall(id) => {
                self.note = Some(match core::uninstall(&id) {
                    Ok(()) => tr("Uninstalled.").into(),
                    Err(e) => say(e),
                });
                self.apps = core::list();
                self.view = View::List;
            }
        }
        Task::none()
    }

    fn view(&self) -> Element<'_, Msg> {
        let sp = cosmic::theme::spacing();
        let body: Element<Msg> = match &self.view {
            View::List => self.list(),
            View::Confirm(c) => confirm(c),
            View::Busy(s) => widget::Column::new()
                .push(widget::progress_bar::circular::Circular::new().size(48.0))
                .push(text::body(s.clone()))
                .spacing(sp.space_m)
                .align_x(Alignment::Center)
                .width(Length::Fill)
                .into(),
            View::Logs(id, log) => widget::Column::new()
                .push(back_row(trf("Log: {}", &[id])))
                .push(
                    widget::container(widget::scrollable(text::monotext(if log.is_empty() { tr("(empty)").into() } else { log.replace("--- last run ---", tr("--- last run ---")) })))
                        .class(cosmic::theme::Container::Card)
                        .padding(sp.space_s)
                        .height(Length::Fill)
                        .width(Length::Fill),
                )
                .spacing(sp.space_s)
                .into(),
            View::Settings(id, s, launcher) => {
                let name = self.apps.iter().find(|a| &a.id == id).map(|a| a.name.clone()).unwrap_or_default();
                let wv = WIN_VERSIONS.iter().position(|v| *v == s.winver);
                let dpi = DPIS.iter().position(|v| *v == s.dpi);
                widget::Column::new()
                    .push(back_row(trf("{}: setup", &[&name])))
                    .push(
                        settings::section()
                            .add(settings::item(tr("Windows version"), widget::dropdown(&WIN_LABELS[..], wv, Msg::WinVer)))
                            .add(settings::item(tr("Scaling (DPI)"), widget::dropdown(&DPI_LABELS[..], dpi, Msg::Dpi)))
                            .add(settings::item::builder(tr("Polish language")).toggler(s.polish, Msg::SetPolish))
                            .add(settings::item::builder(tr("In the launcher")).toggler(*launcher, Msg::SetLauncher)),
                    )
                    .push(widget::Row::new().push(widget::Space::new().width(Length::Fill)).push(button::suggested(tr("Save")).on_press(Msg::Save)))
                    .spacing(sp.space_m)
                    .into()
            }
            View::Uninstall(id) => {
                let name = self.apps.iter().find(|a| &a.id == id).map(|a| a.name.clone()).unwrap_or_default();
                widget::Column::new()
                    .push(text::title3(trf("Uninstall {}?", &[&name])))
                    .push(text::body(tr("Its Windows folder (settings and files it saved there) and its launcher entries are deleted. This cannot be undone.")))
                    .push(
                        widget::Row::new()
                            .push(widget::Space::new().width(Length::Fill))
                            .push(button::standard(tr("Cancel")).on_press(Msg::Back))
                            .push(button::destructive(tr("Uninstall")).on_press(Msg::Uninstall(id.clone())))
                            .spacing(sp.space_s),
                    )
                    .spacing(sp.space_m)
                    .into()
            }
            View::Error(e) => widget::Column::new()
                .push(text::title3(tr("Something went wrong")))
                .push(text::body(e.clone()))
                .push(widget::Row::new().push(widget::Space::new().width(Length::Fill)).push(button::standard(tr("Back")).on_press(Msg::Back)))
                .spacing(sp.space_m)
                .into(),
        };
        widget::container(body).padding(sp.space_l).width(Length::Fill).height(Length::Fill).into()
    }
}

const WIN_LABELS: [&str; 5] = ["Windows 11", "Windows 10", "Windows 8.1", "Windows 7", "Windows XP"];
const DPI_LABELS: [&str; 4] = ["100 % (96)", "125 % (120)", "150 % (144)", "200 % (192)"];

fn back_row<'a>(title: String) -> Element<'a, Msg> {
    widget::Row::new()
        .push(button::icon(widget::icon::from_name("go-previous-symbolic")).on_press(Msg::Back))
        .push(text::title4(title))
        .spacing(cosmic::theme::spacing().space_s)
        .align_y(Alignment::Center)
        .into()
}

fn app_icon<'a>(path: Option<&String>, px: f32) -> Element<'a, Msg> {
    match path {
        Some(p) => widget::image(widget::image::Handle::from_path(p)).width(px).height(px).into(),
        None => widget::icon::from_name("application-x-executable").size(px as u16).into(),
    }
}

fn confirm(c: &Confirm) -> Element<'_, Msg> {
    let sp = cosmic::theme::spacing();
    let i = &c.info;
    let file = i.path.file_name().unwrap().to_string_lossy().to_string();
    let source = match &i.source.url {
        Some(u) => u.clone(),
        None => trf("Unknown (on this computer: {})", &[&i.path.parent().unwrap().display().to_string()]),
    };
    let mut facts = settings::section()
        .add(settings::item(tr("File"), text::body(file)))
        .add(settings::item(tr("Downloaded from"), text::body(source)))
        .add(settings::item(tr("Size"), text::body(size(i.size))))
        .add(settings::item("SHA-256", text::caption(i.source.sha256[..16].to_string() + "…")));
    if let Some(p) = &i.publisher {
        facts = facts.add(settings::item(tr("Publisher (as the file says)"), text::body(p.clone())));
    }
    let mut choices = settings::section()
        .add(settings::item(tr("Name"), widget::text_input(tr("App name"), &c.name).on_input(Msg::Name).width(260)));
    if !i.msi {
        choices = choices.add(settings::item::builder(tr("Installer (uncheck for an app that runs as it is)")).toggler(!c.portable, |b| Msg::Portable(!b)));
    }
    if c.portable {
        choices = choices.add(settings::item::builder(tr("Add to launcher")).toggler(c.launcher, Msg::Launcher));
    }
    choices = choices.add(settings::item::builder(tr("Polish language")).toggler(c.polish, Msg::Polish));
    let go = if c.portable { tr("Run") } else { tr("Install") };
    widget::Column::new()
        .push(text::title3(tr("Run a Windows program?")))
        .push(text::body(tr("Only run programs you trust and that come from their maker's own site. It runs in its own Windows folder, apart from your other apps.")))
        .push(widget::scrollable(widget::Column::new().push(facts).push(choices).spacing(sp.space_m)).height(Length::Fill))
        .push(
            widget::Row::new()
                .push(widget::Space::new().width(Length::Fill))
                .push(button::standard(tr("Cancel")).on_press(Msg::Back))
                .push(button::suggested(go).on_press(Msg::Go))
                .spacing(sp.space_s),
        )
        .spacing(sp.space_m)
        .into()
}

impl Ui {
    fn list(&self) -> Element<'_, Msg> {
        let sp = cosmic::theme::spacing();
        let mut col = widget::Column::new().spacing(sp.space_m);
        col = col.push(text::title3(tr("Windows apps")));
        if let Some(n) = &self.note {
            col = col.push(text::caption(n.clone()));
        }
        if self.apps.is_empty() {
            return col
                .push(text::body(tr("No Windows apps yet. Open an .exe or .msi file (double-click it in Files) to install or run it.")))
                .into();
        }
        let mut list = widget::list_column();
        for app in &self.apps {
            let ver = WIN_VERSIONS.iter().position(|v| *v == app.settings.winver).map(|i| WIN_LABELS[i]).unwrap_or("");
            let kind = if app.kind == "portable" { tr("Runs as it is") } else { tr("Installed") };
            let mut info = widget::Column::new()
                .push(text::body(app.name.clone()))
                .push(text::caption(format!("{kind} · {ver}")));
            // Several shortcuts (e.g. an app and its settings tool): one small button each.
            if app.entries.len() > 1 {
                let mut r = widget::Row::new().spacing(sp.space_xxs);
                for (i, e) in app.entries.iter().enumerate() {
                    r = r.push(button::text(e.name.clone()).on_press(Msg::Run(app.id.clone(), i)));
                }
                info = info.push(r);
            }
            let row = widget::Row::new()
                .push(app_icon(app.entries.first().and_then(|e| e.icon.as_ref()), 40.0))
                .push(info.width(Length::Fill))
                .push(button::suggested(tr("Run")).on_press(Msg::Run(app.id.clone(), 0)))
                .push(button::icon(widget::icon::from_name("text-x-generic-symbolic")).tooltip(tr("Log")).on_press(Msg::Logs(app.id.clone())))
                .push(button::icon(widget::icon::from_name("emblem-system-symbolic")).tooltip(tr("Set up")).on_press(Msg::Settings(app.id.clone())))
                .push(button::icon(widget::icon::from_name("user-trash-symbolic")).tooltip(tr("Uninstall")).on_press(Msg::AskUninstall(app.id.clone())))
                .spacing(sp.space_s)
                .align_y(Alignment::Center);
            list = list.add(row);
        }
        col.push(widget::scrollable(list).height(Length::Fill)).into()
    }
}
