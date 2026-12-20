//! The installer window, in the Iskra design (DESIGN.md: ember on graphite; style.rs is shared
//! with Photos, Player and PDF): a centred panel on `bg`, the steps listed on the left, the
//! choices on the right, Back and Continue at the bottom. Polish and English. Installing runs
//! `pkexec iskra-install --config-stdin --yes --json` and shows its progress lines, so the
//! window, the CLI and iskra-agent install the same way.

#[path = "../../iskra-photos/src/style.rs"]
mod style;

use cosmic::app::Task;
use cosmic::iced::{Alignment, Background, Color, Length};
use cosmic::widget::{self, button, text};
use cosmic::{executor, ApplicationExt, Core, Element};
use iskra_install::detect::Detected;
use iskra_install::suggest::{self as sg, Layout, Why};
use iskra_install::{self as ii, size_text, Config, Disk, Plan};
use serde_json::Value;
use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Command, Stdio};
// ponytail: Space Grotesk (DESIGN.md headings) is not in the image yet; Inter SemiBold until it is.
const HEADING: cosmic::font::Font = style::BOLD;
use style::{Kind, BG, EMBER, EMBER_SOFT, LINE, SURFACE_1, SURFACE_3, TEXT_1, TEXT_2, TEXT_3};

pub fn run() {
    // The panel is 1040×640 (DESIGN.md installer board), on bg, inside a window that fits a
    // 1280×800 screen above the taskbar.
    if let Err(e) = cosmic::app::run::<Ui>(style::settings(1104., 704.), ()) {
        eprintln!("iskra-install: {e}");
        std::process::exit(1);
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Page {
    Language,
    Keyboard,
    TimeZone,
    Disk,
    Account,
    Summary,
    /// Quick install: one page with sensible defaults (whole disk, detected settings, the
    /// recommended drivers); only a name, a password and the confirmation are asked.
    Quick,
    Installing,
}

/// The pages in order; Summary and Installing are both the "Install" step.
const PAGES: [Page; 7] = [Page::Language, Page::Keyboard, Page::TimeZone, Page::Disk, Page::Account, Page::Summary, Page::Installing];
const STEPS: [&str; 6] = ["Language", "Keyboard", "Time zone", "Disk", "Your account", "Install"];
const QUICK_STEPS: [&str; 2] = ["Language", "Quick install"];

#[derive(Clone, Debug)]
enum Msg {
    Language(usize),
    Keymap(usize),
    KeyTest(String),
    TzSearch(String),
    Tz(String),
    Rescan,
    Disk(usize),
    Alongside(bool),
    Encrypt(bool),
    AiEuOnly(bool),
    Passphrase(String),
    Passphrase2(String),
    Show,
    FullName(String),
    User(String),
    Password(String),
    Password2(String),
    Hostname(String),
    Understood(bool),
    Back,
    Next,
    Install,
    Quick,
    /// What this PC has (T14.1), found in the background as the window opens.
    Detected(Box<Detected>),
    Layout(Layout),
    Bring(usize, bool),
    /// From the install job with this number; an older (cancelled) job's are ignored.
    Progress(u64, String, u32),
    Finished(u64, Result<(), String>),
    Reboot,
    /// "Try without installing": closes the installer; the Hub opens it again.
    Try,
    Opened(cosmic::iced::window::Id),
}

struct Ui {
    core: Core,
    page: Page,
    cfg: Config,
    keytest: String,
    tz_search: String,
    timezones: Vec<String>,
    disks: Vec<Disk>,
    passphrase2: String,
    password2: String,
    show: bool,
    /// The user name follows the full name until it is typed itself.
    user_typed: bool,
    understood: bool,
    /// Quick install was chosen on the first page (Advanced is the step-by-step flow).
    quick: bool,
    plan: Option<Plan>,
    error: Option<String>,
    progress: (String, u32),
    result: Option<Result<(), String>>,
    detected: Option<Detected>,
    layout: Layout,
    /// Quick install's folders to bring over: (name, size, ticked, their Windows paths).
    bring: Vec<(String, u64, bool, Vec<String>)>,
    /// The running install job's number, and its stdin while it waits for the account (T14.3:
    /// partitioning and the copy start once the disk is confirmed). Dropping it stops the job.
    job: u64,
    early: Option<std::process::ChildStdin>,
}

impl Ui {
    fn pl(&self) -> bool {
        self.cfg.language.starts_with("pl")
    }

    /// The text in the chosen language (English is the key).
    fn t(&self, en: &'static str) -> &'static str {
        if !self.pl() {
            return en;
        }
        PL.iter().find(|(e, _)| *e == en).map_or(en, |(_, p)| p)
    }

    fn retitle(&mut self) -> Task<Msg> {
        let title = self.t("Install Iskra Linux").to_string();
        match self.core.main_window_id() {
            Some(id) => self.set_window_title(title, id),
            None => Task::none(),
        }
    }

    fn disk(&self) -> Option<&Disk> {
        self.disks.iter().find(|d| d.path == self.cfg.disk)
    }

    /// Whether the page's choices are complete; the message says what is missing.
    fn check(&self) -> Result<(), String> {
        match self.page {
            Page::Disk => match self.disk() {
                None => Err(self.t("Choose a disk.").into()),
                Some(d) if self.cfg.alongside && d.no_alongside.is_some() => Err(self.t("Choose how to install.").into()),
                _ => Ok(()),
            },
            Page::Quick => {
                if self.disk().is_none() {
                    return Err(self.t("Choose a disk.").into());
                }
                if self.cfg.full_name.trim().is_empty() {
                    return Err(self.t("Type your name.").into());
                }
                if self.cfg.password != self.password2 {
                    return Err(self.t("The passwords do not match.").into());
                }
                self.cfg.check().map_err(|e| self.tr_err(&e))
            }
            Page::Account => {
                if self.cfg.password != self.password2 {
                    return Err(self.t("The passwords do not match.").into());
                }
                if self.cfg.encrypt {
                    if self.cfg.passphrase.chars().count() < 8 {
                        return Err(self.t("The passphrase needs at least 8 characters.").into());
                    }
                    if self.cfg.passphrase != self.passphrase2 {
                        return Err(self.t("The passphrases do not match.").into());
                    }
                }
                let mut c = self.cfg.clone();
                c.passphrase = "--------".into();
                c.check().map_err(|e| self.tr_err(&e))
            }
            _ => Ok(()),
        }
    }

    /// The Windows on the chosen disk.
    fn windows(&self) -> Option<ii::windows::Windows> {
        self.detected.as_ref()?.windows.iter().find(|w| w.disk == self.cfg.disk).cloned()
    }

    /// Quick install's choices from the rules (T14.2), for `disk` or the obvious one.
    fn suggest(&mut self, disk: Option<&str>) {
        self.stop_early();
        let Some(d) = &self.detected else { return };
        let s = sg::suggest(d, disk);
        self.cfg.disk = s.disk.unwrap_or_default();
        self.layout = s.layout;
        self.set_bring(s.bring);
    }

    /// One tick per folder name (every Windows user's Documents together), all ticked.
    fn set_bring(&mut self, folders: Vec<ii::windows::Folder>) {
        self.bring.clear();
        for f in folders {
            match self.bring.iter_mut().find(|b| b.0 == f.name) {
                Some(b) => {
                    b.1 += f.size;
                    b.3.push(f.path);
                }
                None => self.bring.push((f.name, f.size, true, vec![f.path])),
            }
        }
    }

    /// The Quick page's state into the choice install gets.
    fn quick_cfg(&mut self) {
        self.cfg.alongside = self.layout == Layout::NextToWindows;
        self.cfg.encrypt = false;
        self.cfg.bring = self.bring.iter().filter(|b| b.2).flat_map(|b| b.3.clone()).collect();
        self.cfg.bring_from = if self.cfg.bring.is_empty() { String::new() } else { self.windows().map(|w| w.part).unwrap_or_default() };
    }

    /// Stop a job that waits for the account (its stdin closes: it stops, and next to Windows
    /// it takes its partitions away again).
    fn stop_early(&mut self) {
        if self.early.take().is_some() {
            self.job += 1;
            self.progress = (String::new(), 0);
        }
        self.understood = false;
    }

    /// Run the install as root; `early`: with only the disk chosen, the account to follow.
    fn start(&mut self, early: bool) -> Task<Msg> {
        self.job += 1;
        self.progress = (String::new(), 0);
        match install(self.cfg.clone(), early, self.job) {
            Ok((t, stdin)) => {
                self.early = stdin;
                t
            }
            Err(e) => {
                self.error = Some(self.tr_err(&e));
                self.understood = false;
                Task::none()
            }
        }
    }

    /// A sentence for a rule's reason.
    fn why(&self, w: &Why) -> String {
        match w {
            Why::NoOtherSystem => self.t("There is no other system on this disk.").into(),
            Why::WindowsHasRoom(b) => self.tf("Windows stays as it is; Iskra uses {} of free space. A menu at startup picks the system.", size_text(*b)),
            Why::WindowsNoRoom(b) => self.tf("There is no free space outside Windows. To keep it, shrink it in Windows' Disk Management first (it has {} free).", size_text(*b)),
            Why::BitLocker => self.t("Windows is encrypted with BitLocker: it stays as it is, and its files cannot be read.").into(),
            Why::ReplaceErases => self.t("Replacing Windows erases its files first. To keep them, install next to Windows.").into(),
            Why::NoFilesFound => self.t("The Windows user folders are empty.").into(),
            Why::Gpu(name) => self.tf("It fits this PC's graphics card: {}.", name.clone()),
            Why::Ram(b) => self.tf("This PC has {} of memory.", size_text(*b)),
            Why::TooLittleRam(b) => self.tf("This PC has {} of memory; a local model needs 8 GB. AI in the cloud still works.", size_text(*b)),
        }
    }

    /// A translated sentence with one value in it.
    fn tf(&self, en: &'static str, v: String) -> String {
        self.t(en).replace("{}", &v)
    }

    /// The library's messages, in Polish where they are known.
    fn tr_err(&self, e: &str) -> String {
        if !self.pl() {
            return e.to_string();
        }
        // The free-space reason starts with the number, so it has no fixed start.
        if let Some((free, rest)) = e.split_once(" GB free; at least ") {
            let need = rest.split_whitespace().next().unwrap_or("");
            return format!("wolne {free} GB; potrzeba co najmniej {need} GB wolnego miejsca (najpierw zmniejsz partycję drugiego systemu)");
        }
        PL_ERRORS.iter().find(|(en, _)| e.starts_with(en)).map_or(e.to_string(), |(_, p)| p.to_string())
    }
}

impl cosmic::Application for Ui {
    type Executor = executor::Default;
    type Flags = ();
    type Message = Msg;
    const APP_ID: &'static str = "org.iskra.Install";

    fn core(&self) -> &Core {
        &self.core
    }
    fn core_mut(&mut self) -> &mut Core {
        &mut self.core
    }

    fn init(mut core: Core, _: ()) -> (Self, Task<Msg>) {
        // Full screen on the live medium (Msg::Opened): no title bar either.
        core.window.show_headerbar = !live();
        // Polish first when the system already speaks it.
        let system = ["LC_ALL", "LC_MESSAGES", "LANG"].iter().filter_map(|v| std::env::var(v).ok()).find(|v| !v.is_empty()).unwrap_or_default();
        let lang = if system.to_lowercase().starts_with("pl") { "pl_PL.UTF-8" } else { "en_US.UTF-8" };
        let mut cfg = Config { language: lang.into(), ..Default::default() }.filled();
        if let Some(tz) = ii::detected_timezone() {
            cfg.timezone = tz;
        }
        let mut ui = Ui {
            core,
            page: Page::Language,
            cfg,
            keytest: String::new(),
            tz_search: String::new(),
            timezones: ii::timezones(),
            // Read once the window is up (Msg::Opened): a slow drive must not hold the window back.
            disks: vec![],
            passphrase2: String::new(),
            password2: String::new(),
            show: false,
            user_typed: false,
            understood: false,
            quick: false,
            plan: None,
            error: None,
            progress: (String::new(), 0),
            result: None,
            detected: None,
            layout: Layout::Whole,
            bring: vec![],
            job: 0,
            early: None,
        };
        let t = ui.retitle();
        // ponytail: ISKRA_INSTALL_PAGE=quick opens on Quick install, for screenshots.
        if std::env::var("ISKRA_INSTALL_PAGE").as_deref() == Ok("quick") {
            ui.quick = true;
            ui.page = Page::Quick;
        }
        (ui, Task::batch([t, detect()]))
    }

    fn subscription(&self) -> cosmic::iced::Subscription<Msg> {
        cosmic::iced::window::open_events().map(Msg::Opened)
    }

    fn update(&mut self, msg: Msg) -> Task<Msg> {
        // Full screen like DESIGN.md's full-screen views: the panel centred on bg. Only once the
        // window exists: asked for in init, it was ignored and cosmic-comp kept it at 2/3 size.
        if let Msg::Opened(id) = msg {
            self.disks = ii::disks().unwrap_or_default();
            // On the live medium the installer is the whole screen, over the taskbar.
            return if live() {
                cosmic::iced::window::set_mode(id, cosmic::iced::window::Mode::Fullscreen)
            } else {
                cosmic::iced::window::maximize(id, true)
            };
        }
        let page = self.page;
        let t = self.update_page(msg);
        if self.page == page {
            return t;
        }
        // A new page starts at its top.
        let top = cosmic::iced::widget::scrollable::snap_to(widget::Id::new("page"), cosmic::iced::widget::scrollable::RelativeOffset { x: None, y: Some(0.) });
        Task::batch([t, top])
    }

    fn view(&self) -> Element<'_, Msg> {
        self.layout()
    }
}

impl Ui {
    fn update_page(&mut self, msg: Msg) -> Task<Msg> {
        self.error = None;
        match msg {
            Msg::Opened(_) => {}
            Msg::Try => std::process::exit(0),
            Msg::Language(i) => {
                self.cfg.language = ii::LANGUAGES[i].0.into();
                let pl = self.pl();
                // Follow the language unless chosen already.
                self.cfg.keymap = if pl { "pl" } else { "us" }.into();
                self.cfg.timezone = ii::detected_timezone().unwrap_or_else(|| if pl { "Europe/Warsaw" } else { "UTC" }.into());
                let _ = ii::preview_keyboard(&self.cfg.keymap);
                return self.retitle();
            }
            Msg::Keymap(i) => {
                self.cfg.keymap = ii::KEYMAPS[i].0.into();
                if let Err(e) = ii::preview_keyboard(&self.cfg.keymap) {
                    self.error = Some(e);
                }
            }
            Msg::KeyTest(s) => self.keytest = s,
            Msg::TzSearch(s) => self.tz_search = s,
            Msg::Tz(z) => self.cfg.timezone = z,
            Msg::Rescan => self.disks = ii::disks().unwrap_or_default(),
            Msg::Disk(i) => {
                if let Some(d) = self.disks.get(i) {
                    self.cfg.disk = d.path.clone();
                    self.cfg.alongside = !self.quick && d.no_alongside.is_none();
                }
                if self.quick {
                    let disk = self.cfg.disk.clone();
                    self.suggest(Some(&disk));
                }
            }
            Msg::Detected(d) => {
                // Windows' language, while the user has not got past the first page.
                let lang = sg::suggest(&d, None).language;
                if !d.disks.is_empty() {
                    self.disks = d.disks.clone();
                }
                self.detected = Some(*d);
                if let (Page::Language, Some(l)) = (self.page, lang) {
                    if l != self.cfg.language {
                        if let Some(i) = ii::LANGUAGES.iter().position(|x| x.0 == l) {
                            return self.update_page(Msg::Language(i));
                        }
                    }
                }
                if self.page == Page::Quick && !self.understood {
                    self.suggest(None);
                }
            }
            Msg::Layout(l) => {
                self.stop_early();
                self.layout = l;
                let w = self.windows();
                self.set_bring(sg::bring(w.as_ref(), l).0);
            }
            Msg::Bring(i, b) => {
                if let Some(f) = self.bring.get_mut(i) {
                    f.2 = b;
                }
            }
            Msg::Alongside(b) => self.cfg.alongside = b,
            Msg::Encrypt(b) => self.cfg.encrypt = b,
            Msg::AiEuOnly(b) => self.cfg.ai_eu_only = b,
            Msg::Passphrase(s) => self.cfg.passphrase = s,
            Msg::Passphrase2(s) => self.passphrase2 = s,
            Msg::Show => self.show = !self.show,
            Msg::FullName(s) => {
                if !self.user_typed {
                    self.cfg.user = user_from(&s);
                    // Quick install has no user name field: a name with no Latin letters still logs in.
                    if self.quick && self.cfg.user.is_empty() && !s.trim().is_empty() {
                        self.cfg.user = "user".into();
                    }
                }
                self.cfg.full_name = s;
            }
            Msg::User(s) => {
                self.user_typed = true;
                self.cfg.user = s;
            }
            Msg::Password(s) => self.cfg.password = s,
            Msg::Password2(s) => self.password2 = s,
            Msg::Hostname(s) => self.cfg.hostname = s,
            Msg::Understood(b) => {
                self.understood = b;
                if self.page == Page::Quick {
                    if !b {
                        self.stop_early();
                    } else if self.disk().is_some() && self.detected.is_some() {
                        // T14.3: the disk is confirmed, so partitioning and the copy start now.
                        self.quick_cfg();
                        return self.start(true);
                    }
                }
            }
            Msg::Back => {
                let i = PAGES.iter().position(|p| *p == self.page).unwrap_or(0);
                if self.page == Page::Installing {
                    // Only after a failed install: back to where it was started.
                    if matches!(self.result, Some(Err(_))) {
                        self.page = if self.quick { Page::Quick } else { Page::Summary };
                        self.understood = false;
                        self.disks = ii::disks().unwrap_or_default();
                    }
                } else if self.page == Page::Quick {
                    self.stop_early();
                    self.understood = false;
                    self.page = Page::Language;
                } else if i > 0 {
                    self.page = PAGES[i - 1];
                }
            }
            Msg::Quick => {
                self.quick = true;
                if self.detected.is_none() {
                    self.disks = ii::disks().unwrap_or_default();
                }
                // Whole disk, no encryption, the computer name "iskra"; the drivers are the
                // recommended ones (install runs iskra-hw apply either way).
                self.cfg.alongside = false;
                self.cfg.encrypt = false;
                self.cfg.disk = ii::quick_disk(&self.disks).unwrap_or_default();
                self.understood = false;
                self.page = Page::Quick;
                self.suggest(None);
            }
            Msg::Next => {
                if let Err(e) = self.check() {
                    self.error = Some(e);
                    return Task::none();
                }
                let i = PAGES.iter().position(|p| *p == self.page).unwrap_or(0);
                if self.page == Page::Account {
                    // The summary shows exactly what install will do.
                    match ii::plan(&self.cfg) {
                        Ok(p) => self.plan = Some(p),
                        Err(e) => {
                            self.error = Some(self.tr_err(&e));
                            return Task::none();
                        }
                    }
                    self.understood = false;
                }
                if self.page == Page::Language {
                    self.quick = false;
                }
                if i + 1 < PAGES.len() - 1 {
                    self.page = PAGES[i + 1];
                }
            }
            Msg::Install => {
                if self.page == Page::Quick {
                    self.quick_cfg();
                    if let Err(e) = self.check() {
                        self.error = Some(e);
                        return Task::none();
                    }
                    match ii::plan(&self.cfg) {
                        Ok(p) => self.plan = Some(p),
                        Err(e) => {
                            self.error = Some(self.tr_err(&e));
                            return Task::none();
                        }
                    }
                }
                if !self.understood || self.plan.is_none() {
                    return Task::none();
                }
                self.page = Page::Installing;
                self.result = None;
                // The early job only waits for the account: send it the whole choice.
                if let Some(mut stdin) = self.early.take() {
                    let line = serde_json::to_string(&self.cfg).unwrap_or_default() + "\n";
                    if stdin.write_all(line.as_bytes()).is_ok() {
                        return Task::none();
                    }
                }
                return self.start(false);
            }
            Msg::Progress(job, step, pct) if job == self.job => self.progress = (step, pct),
            Msg::Finished(job, r) if job == self.job => {
                self.early = None;
                if self.page == Page::Installing {
                    self.result = Some(r);
                } else if let Err(e) = r {
                    // The early start failed before "Install": say so, and let it be ticked again.
                    self.error = Some(self.tr_err(&e));
                    self.understood = false;
                }
            }
            Msg::Progress(..) | Msg::Finished(..) => {}
            Msg::Reboot => {
                let _ = Command::new("systemctl").arg("reboot").spawn();
            }
        }
        Task::none()
    }

    fn layout(&self) -> Element<'_, Msg> {
        // The steps (DESIGN.md installer board): done ones ticked, the current one ember-soft
        // with an ember ring.
        let here = if self.quick { usize::from(self.page != Page::Language) } else { step_of(self.page) };
        let names: &[&str] = if self.quick { &QUICK_STEPS } else { &STEPS };
        let mut steps = widget::column::with_capacity(8).spacing(4).push(
            widget::row::with_capacity(2)
                .spacing(10)
                .align_y(Alignment::Center)
                .push(widget::container(style::icon(style::SPARKLES).size(20)).class(cosmic::theme::Container::custom(|_| widget::container::Style { icon_color: Some(EMBER), ..Default::default() })))
                .push(text("Iskra Linux").size(20).font(HEADING).class(cosmic::theme::Text::Color(TEXT_1))),
        );
        steps = steps.push(widget::Space::new().height(20));
        for (i, name) in names.iter().enumerate() {
            let mark: Element<Msg> = if i < here {
                style::icon(style::CHECK).size(18).into()
            } else {
                widget::container(text((i + 1).to_string()).size(13).class(cosmic::theme::Text::Color(if i == here { TEXT_1 } else { TEXT_3 })))
                    .center(Length::Fixed(18.))
                    .into()
            };
            let label = text(self.t(name)).size(14).font(if i == here { style::BOLD } else { style::FONT }).class(cosmic::theme::Text::Color(if i <= here { TEXT_1 } else { TEXT_3 }));
            let r = widget::row::with_capacity(2).spacing(12).align_y(Alignment::Center).push(mark).push(label);
            let c = widget::container(r).padding([0, 14]).height(44).width(Length::Fill).align_y(Alignment::Center);
            steps = steps.push(if i == here { c.class(style::surface(EMBER_SOFT, 12., Some(EMBER))) } else { c });
        }
        let side = widget::container(steps).padding(24).width(Length::Fixed(240.)).height(Length::Fill);

        let (title, sub, body) = self.page_view();
        let mut main = widget::column::with_capacity(6)
            .spacing(12)
            .push(text(title).size(28).font(HEADING).class(cosmic::theme::Text::Color(TEXT_1)))
            .push(text(sub).size(14).class(cosmic::theme::Text::Color(TEXT_2)))
            .push(widget::Space::new().height(4))
            .push(widget::scrollable(widget::container(body).padding([0, 12, 0, 0])).id(widget::Id::new("page")).height(Length::Fill));
        if let Some(e) = &self.error {
            main = main.push(text(e.clone()).size(14).class(cosmic::theme::Text::Color(style::DANGER)));
        }
        main = main.push(self.buttons());
        let panel = widget::row::with_capacity(3)
            .push(side)
            .push(style::hairline(true))
            .push(widget::container(main).padding([32, 40]).width(Length::Fill).height(Length::Fill));
        let panel = widget::container(panel).max_width(1160).max_height(640).class(style::surface(SURFACE_1, 20., Some(LINE)));
        widget::container(panel).center(Length::Fill).padding(24).class(style::surface(BG, 0., None)).into()
    }
}

impl Ui {
    fn buttons(&self) -> Element<'_, Msg> {
        let b = |label: &'static str, k: Kind, msg: Option<Msg>| -> Element<Msg> {
            button::custom(widget::container(text(self.t(label)).size(14).font(if k == Kind::Primary { style::BOLD } else { style::FONT })).center_y(Length::Fill))
                .padding([0, 20])
                .height(44)
                .class(style::class(k, 12.))
                .on_press_maybe(msg)
                .into()
        };
        let mut r = widget::row::with_capacity(4).spacing(12);
        if self.page == Page::Language && live() {
            r = r.push(b("Try without installing", Kind::Outline, Some(Msg::Try)));
        }
        r = r.push(widget::Space::new().width(Length::Fill));
        match self.page {
            Page::Installing => match &self.result {
                Some(Ok(())) => r = r.push(b("Restart now", Kind::Primary, Some(Msg::Reboot))),
                Some(Err(_)) => r = r.push(b("Back", Kind::Secondary, Some(Msg::Back))),
                None => {}
            },
            Page::Summary | Page::Quick => {
                r = r.push(b("Back", Kind::Secondary, Some(Msg::Back)));
                r = r.push(b("Install now", Kind::Primary, self.understood.then_some(Msg::Install)));
            }
            Page::Language => {
                // Quick install is the one primary button; the step-by-step flow is Advanced.
                r = r.push(b("Advanced setup", Kind::Secondary, Some(Msg::Next)));
                r = r.push(b("Quick install", Kind::Primary, Some(Msg::Quick)));
            }
            p => {
                if p != Page::Language {
                    r = r.push(b("Back", Kind::Secondary, Some(Msg::Back)));
                }
                r = r.push(b("Continue", Kind::Primary, Some(Msg::Next)));
            }
        }
        r.into()
    }

    /// A list row (44 px) with a tick when chosen.
    fn pick<'a>(&self, label: String, chosen: bool, msg: Msg) -> Element<'a, Msg> {
        let mut r = widget::row::with_capacity(3).height(Length::Fill).align_y(Alignment::Center).push(text(label).size(14)).push(style::fill());
        if chosen {
            r = r.push(style::icon(style::CHECK));
        }
        style::row(r, chosen, Some(msg)).into()
    }

    /// A labelled field: the label above, as DESIGN.md's forms have it.
    fn field<'a>(&self, label: &'static str, input: widget::TextInput<'a, Msg>) -> Element<'a, Msg> {
        widget::column::with_capacity(2)
            .spacing(6)
            .push(text(self.t(label)).size(13).class(cosmic::theme::Text::Color(TEXT_2)))
            .push(input.size(14).padding([12, 14]).width(Length::Fill))
            .into()
    }

    /// A checkbox with its label, the whole row a 44 px target.
    fn tick<'a>(&self, label: &'static str, on: bool, msg: fn(bool) -> Msg) -> Element<'a, Msg> {
        let r = widget::row::with_capacity(2)
            .spacing(12)
            .height(Length::Fill)
            .align_y(Alignment::Center)
            .push({
                // A square box: the shared theme's radii would draw cosmic's checkbox round, like a radio.
                let b = widget::container(if on { Element::from(style::icon(style::CHECK).size(16)) } else { widget::Space::new().into() }).center(Length::Fixed(22.));
                let st = move |_: &cosmic::Theme| widget::container::Style {
                    background: on.then_some(Background::Color(EMBER)),
                    border: cosmic::iced::Border { color: if on { EMBER } else { style::LINE_STRONG }, width: 2., radius: 6.0.into() },
                    icon_color: Some(style::ON_EMBER),
                    ..Default::default()
                };
                b.class(cosmic::theme::Container::custom(st))
            })
            .push(text(self.t(label)).size(14).class(cosmic::theme::Text::Color(TEXT_1)));
        button::custom(r).padding([0, 12]).height(44).width(Length::Fill).class(style::class(Kind::Row, 12.)).on_press(msg(!on)).into()
    }

    fn page_view(&self) -> (&'static str, String, Element<'_, Msg>) {
        let col = || widget::column::with_capacity(8).spacing(8);
        match self.page {
            Page::Language => {
                let mut c = col();
                for (i, (id, name)) in ii::LANGUAGES.iter().enumerate() {
                    c = c.push(self.pick(name.to_string(), *id == self.cfg.language, Msg::Language(i)));
                }
                (self.t("Welcome to Iskra Linux"), self.t("Choose your language. Everything else can be changed later, too.").into(), c.into())
            }
            Page::Keyboard => {
                let mut c = col().push(self.field("Try it here", widget::text_input(self.t("Type here to try the layout, e.g. ąęłóż"), &self.keytest).on_input(Msg::KeyTest)));
                c = c.push(widget::Space::new().height(8));
                for (i, (id, _, name)) in ii::KEYMAPS.iter().enumerate() {
                    c = c.push(self.pick(name.to_string(), *id == self.cfg.keymap, Msg::Keymap(i)));
                }
                (self.t("Keyboard layout"), self.t("The layout works at once, so you can try it below.").into(), c.into())
            }
            Page::TimeZone => {
                let q = self.tz_search.to_lowercase().replace(' ', "_");
                let mut c = col().push(widget::search_input(self.t("Search, e.g. Warsaw"), &self.tz_search).on_input(Msg::TzSearch).size(14).padding([12, 14]));
                c = c.push(widget::Space::new().height(8));
                for z in self.timezones.iter().filter(|z| z.to_lowercase().contains(&q)).take(60) {
                    c = c.push(self.pick(z.replace('_', " "), *z == self.cfg.timezone, Msg::Tz(z.clone())));
                }
                (self.t("Time zone"), format!("{} {}", self.t("Chosen:"), self.cfg.timezone.replace('_', " ")), c.into())
            }
            Page::Disk => (self.t("Where should Iskra go?"), self.t("Nothing is written to a disk until you confirm on the last step.").into(), self.disk_page()),
            Page::Account => {
                let mut c = col()
                    .spacing(16)
                    .push(self.field("Your name", widget::text_input("Anna Kowalska", &self.cfg.full_name).on_input(Msg::FullName)))
                    .push(self.field("User name", widget::text_input("anna", &self.cfg.user).on_input(Msg::User)))
                    .push(self.field("Password", widget::secure_input("", &self.cfg.password, Some(Msg::Show), !self.show).on_input(Msg::Password)))
                    .push(self.field("Password again", widget::secure_input("", &self.password2, Some(Msg::Show), !self.show).on_input(Msg::Password2)));
                if self.cfg.encrypt {
                    c = c
                        .push(style::meta(self.t("The disk passphrase is asked for at every start. If you forget it, nothing on the disk can be recovered.")))
                        .push(self.field("Disk passphrase", widget::secure_input("", &self.cfg.passphrase, Some(Msg::Show), !self.show).on_input(Msg::Passphrase)))
                        .push(self.field("Disk passphrase again", widget::secure_input("", &self.passphrase2, Some(Msg::Show), !self.show).on_input(Msg::Passphrase2)));
                }
                c = c.push(self.field("Computer name", widget::text_input("iskra", &self.cfg.hostname).on_input(Msg::Hostname)));
                (self.t("Your account"), self.t("You log in with this name and password; it also unlocks administrator tasks.").into(), c.into())
            }
            Page::Summary => {
                let Some(p) = &self.plan else { return ("", String::new(), widget::Space::new().into()) };
                let lang = ii::LANGUAGES.iter().find(|l| l.0 == p.language).map_or("", |l| l.1);
                let kb = ii::KEYMAPS.iter().find(|k| k.0 == p.keymap).map_or("", |k| k.2);
                let line = |k: &'static str, v: String| -> Element<Msg> {
                    widget::row::with_capacity(2)
                        .push(text(self.t(k)).size(14).width(Length::Fixed(200.)).class(cosmic::theme::Text::Color(TEXT_3)))
                        .push(text(v).size(14).class(cosmic::theme::Text::Color(TEXT_1)))
                        .into()
                };
                let about = col()
                    .push(line("Language", lang.into()))
                    .push(line("Keyboard", kb.into()))
                    .push(line("Time zone", p.timezone.replace('_', " ")))
                    .push(line("User", format!("{} ({})", self.cfg.full_name, p.user)))
                    .push(line("Computer name", p.hostname.clone()))
                    .push(line("Encryption", if p.encrypt { self.t("Yes (LUKS2)") } else { self.t("No") }.into()));
                let disk = format!("{} · {} · {}", if p.disk.model.is_empty() { self.t("Disk") } else { &p.disk.model }, size_text(p.disk.size), p.disk.path);
                let mut what = col().spacing(6);
                if p.alongside {
                    what = what.push(text(format!("{} {}", self.t("Next to the system already there, on"), disk)).size(14).font(style::BOLD));
                    what = what.push(style::meta(self.t("These partitions stay as they are:")));
                    for x in &p.kept {
                        what = what.push(text(format!("{}  ·  {}  ·  {}", x.path, part_name(x), size_text(x.size))).size(13));
                    }
                } else {
                    what = what.push(text(format!("{} {}", self.t("The whole disk will be erased:"), disk)).size(14).font(style::BOLD).class(cosmic::theme::Text::Color(style::DANGER)));
                    for x in &p.erased {
                        what = what.push(text(format!("{}  ·  {}  ·  {}  ·  {}", x.path, part_name(x), size_text(x.size), self.t("deleted"))).size(13));
                    }
                }
                let card = widget::container(what).padding(16).width(Length::Fill).class(style::surface(SURFACE_3, 14., Some(LINE)));
                let ok = if p.alongside { "I have a backup and want to install now" } else { "I understand that everything on this disk is deleted" };
                (
                    self.t("Ready to install"),
                    self.t("Check everything. \"Install now\" starts writing to the disk; it cannot be undone.").into(),
                    col().spacing(16).push(about).push(self.ai_choice()).push(card).push(self.bar(p.disk.size, p.alongside, &p.kept, p.root_size)).push(self.tick(ok, self.understood, Msg::Understood)).into(),
                )
            }
            Page::Quick => (self.t("Quick install"), self.t("Iskra uses sensible settings for this computer. You only give your name and a password.").into(), self.quick_page()),
            Page::Installing => {
                let (sub, body): (String, Element<Msg>) = match &self.result {
                    None => (
                        format!("{} ({} %)", self.t(step_name(&self.progress.0)), self.progress.1),
                        col()
                            .spacing(16)
                            .push(widget::progress_bar::determinate_linear(self.progress.1 as f32 / 100.0).width(Length::Fill))
                            .push(style::meta(self.t("This takes a few minutes. Do not turn the computer off.")))
                            .into(),
                    ),
                    Some(Ok(())) => (
                        self.t("Remove the installation medium (or in UTM, the live image's drive), then restart. Snapshot 1, \"as installed\", is in the boot menu.").into(),
                        // Secure Boot on: MokManager's one question at the next start (docs/SECURE-BOOT.md).
                        match std::fs::read_to_string(ii::MOK_CODE) {
                            Ok(code) => col()
                                .spacing(8)
                                .push(text(self.t("Secure Boot is on. At the next start a blue screen asks once to trust this computer's key: choose “Enroll MOK”, “Continue”, “Yes”, type this code and choose “Reboot”.")).size(14))
                                .push(text(code.trim().to_string()).size(28).class(cosmic::theme::Text::Color(TEXT_1)))
                                .into(),
                            Err(_) => widget::Space::new().into(),
                        },
                    ),
                    Some(Err(e)) => (
                        self.tr_err(e),
                        text(self.t("The disk may be partly written. Fix the cause and install again.")).size(14).into(),
                    ),
                };
                // The heading says what happened, not what was going on.
                let title = match &self.result {
                    None => "Installing Iskra Linux",
                    Some(Ok(())) => "Iskra Linux is installed",
                    Some(Err(_)) => "The installation stopped",
                };
                (self.t(title), sub, body)
            }
        }
    }

    /// Quick install, the smart page (T14.4), in two columns so that it fits a 1280×800 screen
    /// without scrolling: on the left what the rules suggest for this PC, each with its one-line
    /// why and changeable; on the right the account and the confirmation, which starts the copy.
    fn quick_page(&self) -> Element<'_, Msg> {
        // A suggestion: its name on the left, the choice and why on the right.
        let item = |k: &'static str, v: Element<'static, Msg>| -> Element<'static, Msg> {
            widget::row::with_capacity(2)
                .push(text(self.t(k)).size(13).width(Length::Fixed(108.)).class(cosmic::theme::Text::Color(TEXT_3)))
                .push(widget::container(v).width(Length::Fill))
                .into()
        };
        let value = |v: String, why: String| -> Element<'static, Msg> {
            widget::column::with_capacity(2).spacing(2).push(text(v).size(14).class(cosmic::theme::Text::Color(TEXT_1))).push(style::meta(why)).into()
        };
        let mut left = widget::column::with_capacity(8).spacing(10);
        let Some(d) = &self.detected else {
            left = left.push(style::meta(self.t("Looking at this computer…")));
            return self.quick_columns(left);
        };
        // Where: the disk (only when there is no obvious one), then how.
        if ii::quick_disk(&self.disks).is_none() {
            let mut disks = widget::column::with_capacity(4).spacing(8);
            for (i, x) in self.disks.iter().enumerate().filter(|(_, x)| x.refused.is_none()) {
                let name = format!("{}  ·  {}", if x.model.is_empty() { self.t("Disk") } else { &x.model }, size_text(x.size));
                disks = disks.push(card(name, x.path.clone(), x.path == self.cfg.disk, Some(Msg::Disk(i))));
            }
            left = left.push(item("Disk", disks.into()));
        }
        if !self.cfg.disk.is_empty() {
            let s = sg::suggest(d, Some(&self.cfg.disk));
            let has_win = s.windows.is_some();
            let chip = |l: Layout, label: &'static str| -> Element<'static, Msg> {
                let possible = sg::layout_possible(d, &self.cfg.disk, l);
                style::chip(self.t(label), if self.layout == l { Kind::On } else { Kind::Secondary }, possible.then_some(Msg::Layout(l)))
            };
            let mut chips = widget::row::with_capacity(2).spacing(8);
            if has_win {
                chips = chips.push(chip(Layout::NextToWindows, "Next to Windows")).push(chip(Layout::ReplaceWindows, "Replace Windows"));
            } else {
                chips = chips.push(chip(Layout::Whole, "The whole disk"));
            }
            let why = if self.layout == s.layout { self.why(&s.layout_why) } else if self.layout == Layout::ReplaceWindows { self.t("Windows and everything on this disk is erased.").into() } else { String::new() };
            left = left.push(item("Install", widget::column::with_capacity(2).spacing(6).push(chips).push(style::meta(why)).into()));
            if has_win {
                let mut c = widget::column::with_capacity(4).spacing(0);
                for (i, (name, size, on, _)) in self.bring.iter().enumerate() {
                    c = c.push(self.tick_owned(format!("{}  ·  {}", self.t(folder_name(name)), size_text(*size)), *on, move |b| Msg::Bring(i, b)));
                }
                if self.bring.is_empty() {
                    let why = sg::bring(s.windows.as_ref(), self.layout).1.map(|w| self.why(&w)).unwrap_or_default();
                    c = c.push(value(self.t("Nothing").into(), why));
                }
                left = left.push(item("Bring over", c.into()));
            }
            let (drv, why) = match d.nvidia {
                Some(iskra_hw::Nvidia::Proprietary) => ("NVIDIA's driver", d.gpus.iter().find(|g| g.nvidia_turing_plus()).map(|g| g.name.clone()).unwrap_or_default()),
                Some(_) => ("The open NVIDIA driver", self.t("This card is older than the GeForce RTX 20 series.").into()),
                None => ("Built in", self.t("Intel, AMD and virtual graphics need nothing extra.").into()),
            };
            left = left.push(item("Graphics", value(self.t(drv).into(), why)));
            let ai = match &s.model {
                Some(m) => self.tf("{}, when you turn AI on", m.clone()),
                None => self.t("AI in the cloud, when you turn it on").into(),
            };
            left = left.push(item("Local AI", value(ai, self.why(&s.model_why))));
            if !s.apps.is_empty() {
                let apps = s.apps.iter().map(|(w, i)| format!("{w} → {i}")).collect::<Vec<_>>().join(", ");
                left = left.push(item("Your apps", text(apps).size(14).class(cosmic::theme::Text::Color(TEXT_1)).into()));
            }
        }
        self.quick_columns(left)
    }

    fn quick_columns<'a>(&'a self, left: widget::Column<'a, Msg, cosmic::Theme>) -> Element<'a, Msg> {
        let mut right = widget::column::with_capacity(8)
            .spacing(8)
            .push(self.field("Your name", widget::text_input("Anna Kowalska", &self.cfg.full_name).on_input(Msg::FullName)))
            .push(self.field("Password", widget::secure_input("", &self.cfg.password, Some(Msg::Show), !self.show).on_input(Msg::Password)))
            .push(self.field("Password again", widget::secure_input("", &self.password2, Some(Msg::Show), !self.show).on_input(Msg::Password2)));
        if !self.cfg.user.is_empty() {
            right = right.push(style::meta(format!("{} {}", self.t("You log in as"), self.cfg.user)));
        }
        let ok = if self.layout == Layout::NextToWindows { "I have a backup and want to install now" } else { "I understand that everything on this disk is deleted" };
        right = right.push(self.ai_choice()).push(self.tick(ok, self.understood, Msg::Understood));
        if self.early.is_some() {
            let p = if self.progress.1 >= 60 { self.t("The system is copied; it finishes when you press Install now.").to_string() } else { format!("{} ({} %)", self.t("Copying the system in the meantime"), self.progress.1) };
            right = right.push(style::meta(p));
        }
        widget::row::with_capacity(2).spacing(32).push(left.width(Length::FillPortion(1))).push(right.width(Length::FillPortion(1))).into()
    }

    /// `tick` with a label made at run time (a folder and its size).
    fn tick_owned<'a>(&self, label: String, on: bool, msg: impl Fn(bool) -> Msg + 'a) -> Element<'a, Msg> {
        let b = widget::container(if on { Element::from(style::icon(style::CHECK).size(16)) } else { widget::Space::new().into() }).center(Length::Fixed(22.));
        let st = move |_: &cosmic::Theme| widget::container::Style {
            background: on.then_some(Background::Color(EMBER)),
            border: cosmic::iced::Border { color: if on { EMBER } else { style::LINE_STRONG }, width: 2., radius: 6.0.into() },
            icon_color: Some(style::ON_EMBER),
            ..Default::default()
        };
        let r = widget::row::with_capacity(2).spacing(12).height(Length::Fill).align_y(Alignment::Center).push(b.class(cosmic::theme::Container::custom(st))).push(text(label).size(14).class(cosmic::theme::Text::Color(TEXT_1)));
        button::custom(r).padding([0, 12]).height(40).width(Length::Fill).class(style::class(Kind::Row, 12.)).on_press(msg(!on)).into()
    }

    /// AI is off until the user turns it on in Settings; this only decides whether it is then
    /// limited to European providers (apps/iskra-ai).
    fn ai_choice(&self) -> Element<'_, Msg> {
        widget::column::with_capacity(2)
            .spacing(8)
            .push(style::meta(self.t("AI: off until you turn it on in Settings")))
            .push(self.tick("When I turn AI on, use European AI only", self.cfg.ai_eu_only, Msg::AiEuOnly))
            .into()
    }

    /// Disk page: the disks, then how to install as two choice cards, the disk after install,
    /// and encryption.
    fn disk_page(&self) -> Element<'_, Msg> {
        let mut c = widget::column::with_capacity(10).spacing(8);
        for (i, d) in self.disks.iter().enumerate() {
            let name = format!("{}  ·  {}  ·  {}", if d.model.is_empty() { self.t("Disk") } else { &d.model }, size_text(d.size), d.path);
            let desc = match &d.refused {
                Some(why) => format!("{}: {}", self.t("Cannot be used"), self.tr_err(why)),
                None if d.parts.is_empty() => self.t("Empty").to_string(),
                None => d.parts.iter().map(|p| format!("{} {}", part_name(p), size_text(p.size))).collect::<Vec<_>>().join(", "),
            };
            c = c.push(card(name, desc, d.path == self.cfg.disk, d.refused.is_none().then_some(Msg::Disk(i))));
        }
        c = c.push(widget::row::with_capacity(2).push(style::fill()).push(style::tool(style::REFRESH, self.t("Look for disks again"), "", Kind::Quiet, Some(Msg::Rescan))));
        let Some(d) = self.disk() else { return c.into() };
        let other = if d.parts.iter().any(|p| p.fstype == "ntfs" || p.label.to_lowercase().contains("windows") || p.label.contains("Microsoft")) {
            self.t("Install next to Windows")
        } else {
            self.t("Install next to the system already there")
        };
        let choices = widget::row::with_capacity(2)
            .spacing(12)
            .push(card(
                self.t("Erase the disk and install Iskra").into(),
                self.t("Everything on the disk is deleted: other systems, files, all of it.").into(),
                !self.cfg.alongside,
                Some(Msg::Alongside(false)),
            ))
            .push(match &d.no_alongside {
                None => card(
                    other.into(),
                    format!("{} {} {}", self.t("Its partitions stay; Iskra Linux uses"), size_text(d.free.map_or(0, |f| f.1 * 512)), self.t("of free space. A menu at startup picks the system.")),
                    self.cfg.alongside,
                    Some(Msg::Alongside(true)),
                ),
                Some(why) => card(other.into(), format!("{}: {}", self.t("Not possible"), self.tr_err(why)), false, None),
            });
        let root = if self.cfg.alongside { d.free.map_or(0, |f| f.1 * 512).saturating_sub(ii::BOOT_SIZE) } else { d.size.saturating_sub(ii::BOOT_SIZE) };
        let kept: Vec<ii::Part> = if self.cfg.alongside { d.parts.clone() } else { vec![] };
        c.push(widget::Space::new().height(8))
            .push(choices)
            .push(widget::Space::new().height(8))
            .push(self.bar(d.size, self.cfg.alongside, &kept, root))
            .push(self.tick("Encrypt the disk (LUKS2): a passphrase at every start", self.cfg.encrypt, Msg::Encrypt))
            .into()
    }

    /// The disk after install: what stays, Iskra's boot partition, and Iskra with its snapshots.
    fn bar<'a>(&self, size: u64, alongside: bool, kept: &[ii::Part], root: u64) -> Element<'a, Msg> {
        let mut parts: Vec<(String, u64, Color)> = kept.iter().map(|p| (format!("{} {}", part_name(p), size_text(p.size)), p.size, style::LINE_STRONG)).collect();
        parts.push((format!("{} {}", self.t(if alongside { "Iskra boot" } else { "EFI boot" }), size_text(ii::BOOT_SIZE)), ii::BOOT_SIZE, EMBER_SOFT));
        parts.push((format!("{} {}", self.t("Iskra Linux with snapshots"), size_text(root)), root, EMBER));
        let total = size.max(1);
        let mut bar = widget::row::with_capacity(parts.len()).spacing(3).height(28);
        // Two columns: what stays, and what Iskra adds.
        let (mut stays, mut adds) = (widget::column::with_capacity(4).spacing(6), widget::column::with_capacity(2).spacing(6));
        let n = parts.len();
        for (k, (label, b, color)) in parts.into_iter().enumerate() {
            // Small partitions still get a visible sliver.
            let share = ((b as f64 / total as f64 * 200.) as u16).max(6);
            bar = bar.push(widget::container(widget::Space::new()).width(Length::FillPortion(share)).height(Length::Fill).class(style::surface(color, 6., None)));
            let item = widget::row::with_capacity(2)
                .spacing(8)
                .align_y(Alignment::Center)
                .push(widget::container(widget::Space::new()).width(10).height(10).class(style::surface(color, 3., None)))
                .push(style::meta(label));
            if k + 2 < n { stays = stays.push(item) } else { adds = adds.push(item) };
        }
        widget::column::with_capacity(3)
            .spacing(8)
            .push(text(self.t("The disk after install")).size(14).font(style::BOLD).class(cosmic::theme::Text::Color(TEXT_2)))
            .push(bar)
            .push(widget::row::with_capacity(2).spacing(24).push(stays.width(Length::FillPortion(1))).push(adds.width(Length::FillPortion(1))))
            .into()
    }
}

/// A choice card (DESIGN.md: surface-3, radius 14; the chosen one has a 2 px ember border).
fn card<'a>(title: String, desc: String, chosen: bool, msg: Option<Msg>) -> Element<'a, Msg> {
    let enabled = msg.is_some();
    let style = move |hover: bool, focus: bool| button::Style {
        background: Some(Background::Color(if hover && enabled { style::LINE } else { SURFACE_3 })),
        border_radius: 14.0.into(),
        border_width: if chosen { 2. } else { 1. },
        border_color: if chosen { EMBER } else { LINE },
        outline_width: if focus { 2. } else { 0. },
        outline_color: EMBER,
        text_color: Some(if enabled { TEXT_1 } else { TEXT_3 }),
        ..button::Style::new()
    };
    let col = widget::column::with_capacity(2)
        .spacing(4)
        .push(text(title).size(14).font(style::BOLD))
        .push(text(desc).size(12).class(cosmic::theme::Text::Color(TEXT_3)));
    button::custom(col)
        .padding(16)
        .width(Length::Fill)
        .class(cosmic::theme::Button::Custom {
            active: Box::new(move |f, _| style(false, f)),
            disabled: Box::new(move |_| style(false, false)),
            hovered: Box::new(move |f, _| style(true, f)),
            pressed: Box::new(move |f, _| style(true, f)),
        })
        .on_press_maybe(msg)
        .into()
}

fn step_of(p: Page) -> usize {
    match p {
        Page::Language => 0,
        Page::Keyboard => 1,
        Page::TimeZone => 2,
        Page::Disk => 3,
        Page::Account => 4,
        Page::Summary | Page::Quick | Page::Installing => 5,
    }
}

/// "Anna Kowalska" → "anna".
fn user_from(full: &str) -> String {
    let first = full.split_whitespace().next().unwrap_or("").to_lowercase();
    let map = |c: char| match c {
        'ą' => 'a', 'ć' => 'c', 'ę' => 'e', 'ł' => 'l', 'ń' => 'n', 'ó' => 'o', 'ś' => 's', 'ź' | 'ż' => 'z',
        c => c,
    };
    first.chars().map(map).filter(|c| c.is_ascii_lowercase() || c.is_ascii_digit()).take(32).collect()
}

fn part_name(p: &ii::Part) -> String {
    let kind = match p.fstype.as_str() {
        _ if p.esp => "EFI",
        "ntfs" => "Windows (NTFS)",
        "" if p.label.is_empty() => "?",
        "" => return p.label.clone(),
        f => f,
    };
    if p.label.is_empty() { kind.to_string() } else { format!("{kind} \"{}\"", p.label) }
}

fn step_name(key: &str) -> &'static str {
    match key {
        "partition" => "Partitioning the disk…",
        "encrypt" => "Setting up encryption…",
        "format" => "Making file systems…",
        "copy" => "Copying the system…",
        "configure" => "Setting up your account and settings…",
        "bootloader" => "Installing the boot loader…",
        "bring" => "Bringing over your files from Windows…",
        "snapshot" => "Taking the first snapshot…",
        "finish" => "Finishing…",
        _ => "Starting…",
    }
}

/// Run this binary as root: pkexec asks unless polkit allows it, as on the live medium.
fn as_root(args: &[&str]) -> Result<std::process::Child, String> {
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    let root = std::fs::read_to_string("/proc/self/status").unwrap_or_default().lines().any(|l| l.starts_with("Uid:\t0\t"));
    let mut cmd = if root { Command::new(&me) } else { Command::new("pkexec") };
    if !root {
        cmd.arg(&me);
    }
    cmd.args(args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|e| format!("pkexec: {e}"))
}

/// What this PC has, as root (so Windows can be looked into), else as the user.
/// Started from the live medium (its kernel command line says so).
fn live() -> bool {
    std::fs::read_to_string("/proc/cmdline").is_ok_and(|c| c.split_whitespace().any(|w| w == "iskra.live"))
}

fn detect() -> Task<Msg> {
    let (tx, rx) = cosmic::iced::futures::channel::oneshot::channel();
    std::thread::spawn(move || {
        let fake = std::env::var_os("ISKRA_INSTALL_DETECTED").is_some();
        let found = (!fake).then(|| as_root(&["detect", "--json"])).and_then(Result::ok).and_then(|c| c.wait_with_output().ok()).and_then(|o| {
            let v: Value = serde_json::from_slice(&o.stdout).ok()?;
            serde_json::from_value::<Detected>(v.get("detected")?.clone()).ok()
        });
        let _ = tx.send(Msg::Detected(Box::new(found.unwrap_or_else(ii::detect::detect))));
    });
    cosmic::task::future(async move { rx.await.unwrap_or(Msg::Detected(Box::default())) })
}

/// Start the install job number `job` and turn its JSON lines into messages. `early`: only the
/// disk is chosen; the returned stdin takes the whole choice later (or is dropped to stop it).
fn install(cfg: Config, early: bool, job: u64) -> Result<(Task<Msg>, Option<std::process::ChildStdin>), String> {
    let mut args = vec!["--config-stdin", "--yes", "--json"];
    if early {
        args.push("--early");
    }
    let mut child = as_root(&args)?;
    let mut stdin = child.stdin.take().unwrap();
    let line = serde_json::to_string(&cfg).map_err(|e| e.to_string())? + "\n";
    stdin.write_all(line.as_bytes()).map_err(|e| e.to_string())?;
    let stdin = if early { Some(stdin) } else { None };
    let (tx, rx) = cosmic::iced::futures::channel::mpsc::unbounded();
    std::thread::spawn(move || {
        let send = |m: Msg| {
            let _ = tx.unbounded_send(m);
        };
        let mut error = None;
        for line in BufReader::new(child.stdout.take().unwrap()).lines().map_while(Result::ok) {
            let v: Value = serde_json::from_str(&line).unwrap_or_default();
            if let Some(p) = v.get("progress") {
                send(Msg::Progress(job, p["step"].as_str().unwrap_or("").into(), p["percent"].as_u64().unwrap_or(0) as u32));
            } else if let Some(e) = v["error"].as_str() {
                error = Some(e.to_string());
            }
        }
        let mut stderr = String::new();
        let _ = child.stderr.take().unwrap().read_to_string(&mut stderr);
        let r = match child.wait().map(|s| (s.success(), s.code())) {
            Err(e) => Err(e.to_string()),
            Ok((true, _)) => Ok(()),
            Ok((false, _)) if error.is_some() => Err(error.unwrap_or_default()),
            Ok((false, Some(126 | 127))) => Err("not authorized".into()),
            Ok((false, _)) => Err(stderr.trim().to_string()),
        };
        send(Msg::Finished(job, r));
    });
    Ok((cosmic::task::stream::<Msg, Msg>(rx).map(cosmic::Action::App), stdin))
}

/// Windows' folder names, as the Iskra home has them (lib.rs home_folder, in English here).
fn folder_name(n: &str) -> &'static str {
    match n {
        "Desktop" => "Desktop",
        "Documents" => "Documents",
        "Downloads" => "Downloads",
        "Music" => "Music",
        "Pictures" => "Pictures",
        "Videos" => "Videos",
        _ => "Other",
    }
}

const PL: &[(&str, &str)] = &[
    ("AI: off until you turn it on in Settings", "AI: wyłączona, dopóki nie włączysz jej w Ustawieniach"),
    ("When I turn AI on, use European AI only", "Gdy włączę AI, używaj tylko europejskiej AI"),
    ("Quick install", "Szybka instalacja"),
    ("Try without installing", "Wypróbuj bez instalacji"),
    ("Advanced setup", "Ustawienia zaawansowane"),
    ("Iskra uses sensible settings for this computer. You only give your name and a password.", "Iskra dobierze rozsądne ustawienia dla tego komputera. Podajesz tylko imię i hasło."),
    ("Drivers", "Sterowniki"),
    ("Recommended for this computer", "Zalecane dla tego komputera"),
    ("To change any of these, encrypt the disk or keep another system, use Advanced setup.", "Aby coś zmienić, zaszyfrować dysk albo zachować inny system, wybierz ustawienia zaawansowane."),
    ("The whole disk is erased:", "Cały dysk zostanie wymazany:"),
    ("Deleted:", "Zostanie usunięte:"),
    ("You log in as", "Logujesz się jako"),
    ("Type your name.", "Wpisz swoje imię."),
    ("Language", "Język"),
    ("Keyboard", "Klawiatura"),
    ("Time zone", "Strefa czasowa"),
    ("Disk", "Dysk"),
    ("Encryption", "Szyfrowanie"),
    ("Account", "Konto"),
    ("Summary", "Podsumowanie"),
    ("Installing", "Instalacja"),
    ("Install Iskra Linux", "Instalacja Iskra Linux"),
    ("Back", "Wstecz"),
    ("Next", "Dalej"),
    ("Continue", "Dalej"),
    ("Install now", "Zainstaluj teraz"),
    ("Try it here", "Wypróbuj tutaj"),
    ("Where should Iskra go?", "Gdzie zainstalować Iskrę?"),
    ("Nothing is written to a disk until you confirm on the last step.", "Nic nie zostanie zapisane na dysku, dopóki nie potwierdzisz w ostatnim kroku."),
    ("Erase the disk and install Iskra", "Wymaż dysk i zainstaluj Iskrę"),
    ("Install next to Windows", "Zainstaluj obok Windows"),
    ("Install next to the system already there", "Zainstaluj obok istniejącego systemu"),
    ("Encrypt the disk (LUKS2): a passphrase at every start", "Zaszyfruj dysk (LUKS2): hasło przy każdym starcie"),
    ("The disk after install", "Dysk po instalacji"),
    ("Iskra boot", "Rozruch Iskry"),
    ("EFI boot", "Rozruch EFI"),
    ("Iskra Linux with snapshots", "Iskra Linux z migawkami"),
    ("Disk passphrase", "Hasło dysku"),
    ("Disk passphrase again", "Powtórz hasło dysku"),
    ("The disk passphrase is asked for at every start. If you forget it, nothing on the disk can be recovered.", "Hasło dysku jest potrzebne przy każdym starcie. Jeśli je zapomnisz, danych z dysku nie da się odzyskać."),
    ("Next to the system already there, on", "Obok istniejącego systemu, na"),
    ("Install", "Instalacja"),
    ("Restart now", "Uruchom ponownie"),
    ("Welcome to Iskra Linux", "Witaj w Iskra Linux"),
    ("Choose your language. Everything else can be changed later, too.", "Wybierz język. Wszystko inne można też zmienić później."),
    ("Keyboard layout", "Układ klawiatury"),
    ("Type here to try the layout, e.g. ąęłóż", "Wpisz tu coś, by sprawdzić układ, np. ąęłóż"),
    ("The layout works at once, so you can try it below.", "Układ działa od razu, możesz go wypróbować poniżej."),
    ("Search, e.g. Warsaw", "Szukaj, np. Warsaw"),
    ("Chosen:", "Wybrana:"),
    ("Empty", "Pusty"),
    ("Cannot be used", "Nie można użyć"),
    ("Look for disks again", "Szukaj dysków ponownie"),
    ("How to install", "Jak zainstalować"),
    ("Erase the disk and install Iskra Linux", "Wymaż dysk i zainstaluj Iskra Linux"),
    ("Everything on the disk is deleted: other systems, files, all of it.", "Wszystko na dysku zostanie usunięte: inne systemy, pliki, wszystko."),
    ("Install alongside the system already there", "Zainstaluj obok istniejącego systemu"),
    ("Its partitions stay; Iskra Linux uses", "Jego partycje zostają; Iskra Linux zajmie"),
    ("of free space. A menu at startup picks the system.", "wolnego miejsca. Przy starcie menu pozwala wybrać system."),
    ("Not possible", "Niemożliwe"),
    ("Where to install", "Gdzie zainstalować"),
    ("Nothing is written to a disk before you confirm the summary.", "Nic nie zostanie zapisane na dysku, zanim nie potwierdzisz podsumowania."),
    ("Encrypt the disk (LUKS2)", "Zaszyfruj dysk (LUKS2)"),
    ("Passphrase", "Hasło dysku"),
    ("Passphrase again", "Powtórz hasło dysku"),
    ("With encryption, the computer asks for a passphrase at every start, and a stolen disk cannot be read. If you forget the passphrase, nothing on the disk can be recovered.", "Z szyfrowaniem komputer pyta o hasło przy każdym starcie, a skradzionego dysku nie da się odczytać. Jeśli zapomnisz hasła, danych z dysku nie da się odzyskać."),
    ("Your name", "Imię i nazwisko"),
    ("User name", "Nazwa użytkownika"),
    ("Password", "Hasło"),
    ("Password again", "Powtórz hasło"),
    ("Computer name", "Nazwa komputera"),
    ("Your account", "Twoje konto"),
    ("You log in with this name and password; it also unlocks administrator tasks.", "Tą nazwą i hasłem się logujesz; hasło odblokowuje też zadania administratora."),
    ("Yes (LUKS2)", "Tak (LUKS2)"),
    ("No", "Nie"),
    ("User", "Użytkownik"),
    ("Alongside, on", "Obok istniejącego systemu, na"),
    ("These partitions stay as they are:", "Te partycje zostają bez zmian:"),
    ("New: Iskra boot (1 GB) and Iskra Linux", "Nowe: Iskra boot (1 GB) i Iskra Linux"),
    ("in the free space.", "w wolnym miejscu."),
    ("The whole disk will be erased:", "Cały dysk zostanie wymazany:"),
    ("It has no partitions now.", "Obecnie nie ma partycji."),
    ("deleted", "usunięta"),
    ("New: EFI system (1 GB) and Iskra Linux", "Nowe: partycja EFI (1 GB) i Iskra Linux"),
    ("I have a backup and want to install now", "Mam kopię zapasową i chcę teraz zainstalować"),
    ("I understand that everything on this disk is deleted", "Rozumiem, że wszystko na tym dysku zostanie usunięte"),
    ("Ready to install", "Gotowe do instalacji"),
    ("Check everything. \"Install now\" starts writing to the disk; it cannot be undone.", "Sprawdź wszystko. „Zainstaluj teraz” zaczyna zapis na dysku; tego nie da się cofnąć."),
    ("This takes a few minutes. Do not turn the computer off.", "To potrwa kilka minut. Nie wyłączaj komputera."),
    ("Iskra Linux is installed", "Iskra Linux jest zainstalowany"),
    ("Secure Boot is on. At the next start a blue screen asks once to trust this computer's key: choose “Enroll MOK”, “Continue”, “Yes”, type this code and choose “Reboot”.", "Secure Boot jest włączony. Przy następnym uruchomieniu niebieski ekran raz poprosi o zaufanie kluczowi tego komputera: wybierz „Enroll MOK”, „Continue”, „Yes”, wpisz ten kod i wybierz „Reboot”."),
    ("Remove the installation medium (or in UTM, the live image's drive), then restart. Snapshot 1, \"as installed\", is in the boot menu.", "Wyjmij nośnik instalacyjny (w UTM: odłącz dysk z obrazem live) i uruchom komputer ponownie. Migawka 1, „as installed”, jest w menu startowym."),
    ("The installation stopped", "Instalacja została przerwana"),
    ("The disk may be partly written. Fix the cause and install again.", "Dysk mógł zostać częściowo zapisany. Usuń przyczynę i zainstaluj ponownie."),
    ("Installing Iskra Linux", "Instalowanie Iskra Linux"),
    ("Choose a disk.", "Wybierz dysk."),
    ("Choose how to install.", "Wybierz sposób instalacji."),
    ("The passphrase needs at least 8 characters.", "Hasło dysku musi mieć co najmniej 8 znaków."),
    ("The passphrases do not match.", "Hasła dysku się różnią."),
    ("The passwords do not match.", "Hasła się różnią."),
    ("Partitioning the disk…", "Dzielenie dysku na partycje…"),
    ("Setting up encryption…", "Konfigurowanie szyfrowania…"),
    ("Making file systems…", "Tworzenie systemów plików…"),
    ("Copying the system…", "Kopiowanie systemu…"),
    ("Setting up your account and settings…", "Tworzenie konta i ustawień…"),
    ("Installing the boot loader…", "Instalowanie programu rozruchowego…"),
    ("Taking the first snapshot…", "Tworzenie pierwszej migawki…"),
    ("Finishing…", "Kończenie…"),
    ("Bringing over your files from Windows…", "Przenoszenie plików z Windows…"),
    ("Looking at this computer…", "Sprawdzam ten komputer…"),
    ("Next to Windows", "Obok Windows"),
    ("Replace Windows", "Zamiast Windows"),
    ("The whole disk", "Cały dysk"),
    ("Windows and everything on this disk is erased.", "Windows i wszystko na tym dysku zostanie usunięte."),
    ("Bring over", "Przenieś"),
    ("Nothing", "Nic"),
    ("Graphics", "Grafika"),
    ("NVIDIA's driver", "Sterownik NVIDIA"),
    ("The open NVIDIA driver", "Otwarty sterownik NVIDIA"),
    ("This card is older than the GeForce RTX 20 series.", "Ta karta jest starsza niż seria GeForce RTX 20."),
    ("Built in", "Wbudowana"),
    ("Intel, AMD and virtual graphics need nothing extra.", "Grafika Intel, AMD i wirtualna nie potrzebuje niczego więcej."),
    ("Local AI", "Lokalna AI"),
    ("{}, when you turn AI on", "{}, gdy włączysz AI"),
    ("AI in the cloud, when you turn it on", "AI w chmurze, gdy ją włączysz"),
    ("Your apps", "Twoje programy"),
    ("The system is copied; it finishes when you press Install now.", "System jest skopiowany; reszta po kliknięciu „Zainstaluj teraz”."),
    ("Copying the system in the meantime", "W międzyczasie kopiuję system"),
    ("There is no other system on this disk.", "Na tym dysku nie ma innego systemu."),
    ("Windows stays as it is; Iskra uses {} of free space. A menu at startup picks the system.", "Windows zostaje bez zmian; Iskra zajmie {} wolnego miejsca. Przy starcie wybierasz system."),
    ("There is no free space outside Windows. To keep it, shrink it in Windows' Disk Management first (it has {} free).", "Poza Windows nie ma wolnego miejsca. Aby go zachować, najpierw zmniejsz go w Zarządzaniu dyskami Windows (ma {} wolne)."),
    ("Windows is encrypted with BitLocker: it stays as it is, and its files cannot be read.", "Windows jest zaszyfrowany BitLockerem: zostaje bez zmian, a jego plików nie da się odczytać."),
    ("Replacing Windows erases its files first. To keep them, install next to Windows.", "Zastąpienie Windows najpierw usuwa jego pliki. Aby je zachować, zainstaluj obok Windows."),
    ("The Windows user folders are empty.", "Foldery użytkownika w Windows są puste."),
    ("It fits this PC's graphics card: {}.", "Pasuje do karty graficznej tego komputera: {}."),
    ("This PC has {} of memory.", "Ten komputer ma {} pamięci."),
    ("This PC has {} of memory; a local model needs 8 GB. AI in the cloud still works.", "Ten komputer ma {} pamięci; model lokalny potrzebuje 8 GB. AI w chmurze działa."),
    ("Desktop", "Pulpit"),
    ("Documents", "Dokumenty"),
    ("Downloads", "Pobrane"),
    ("Music", "Muzyka"),
    ("Pictures", "Obrazy"),
    ("Videos", "Wideo"),
    ("Other", "Inne"),
    ("Starting…", "Rozpoczynanie…"),
];

/// The library's messages that a user meets, by their start.
const PL_ERRORS: &[(&str, &str)] = &[
    ("user name:", "Nazwa użytkownika: małe litery, cyfry, - i _, zaczyna się literą."),
    ("the user name", "Ta nazwa użytkownika jest zajęta przez system."),
    ("the full name", "Imię i nazwisko nie może zawierać : , ani końca wiersza."),
    ("give the user a password", "Podaj hasło użytkownika."),
    ("computer name:", "Nazwa komputera: litery, cyfry i -, najwyżej 63 znaki."),
    ("this is the disk Iskra Linux was started from", "to dysk, z którego uruchomiono Iskra Linux"),
    ("a partition on this disk is in use", "partycja na tym dysku jest w użyciu (zamontowana)"),
    ("the disk is read-only", "dysk jest tylko do odczytu"),
    ("too small", "za mały: Iskra Linux potrzebuje co najmniej 14 GB"),
    ("the disk is empty", "dysk jest pusty"),
    ("the disk has an MBR partition table", "dysk ma tablicę partycji MBR, nie GPT"),
    ("the disk has no EFI system partition", "na dysku nie ma partycji systemowej EFI"),
    ("not authorized", "Brak uprawnień administratora."),
    ("installing needs root", "instalacja wymaga uprawnień administratora"),
    ("not started from the Iskra Linux live medium", "system nie został uruchomiony z nośnika instalacyjnego Iskra Linux"),
    ("the live medium has no EFI system partition", "na nośniku instalacyjnym nie ma partycji systemowej EFI"),
    ("the system to copy is not", "system do skopiowania nie pochodzi z nośnika instalacyjnego Iskra Linux"),
    ("no free space", "brak wolnego miejsca"),
    ("files cannot be brought over", "nie da się przenieść plików z dysku, który zostanie wymazany"),
    ("the disk choice changed", "wybór dysku zmienił się po rozpoczęciu kopiowania"),
];

#[cfg(test)]
mod tests {
    use super::*;

    /// Every literal the window translates has a Polish entry.
    #[test]
    fn every_key_has_a_polish_text() {
        let src = include_str!("gui.rs").split("const PL:").next().unwrap();
        let mut want: Vec<&str> = STEPS.iter().chain(&QUICK_STEPS).copied().collect();
        for pre in ["self.t(\"", "self.tf(\"", "item(\"", "chip(Layout::NextToWindows, \"", "chip(Layout::ReplaceWindows, \"", "chip(Layout::Whole, \"", "=> (\"", "self.field(\"", "self.tick(\"", "line(\"", "b(\"", "=> \""] {
            for (i, _) in src.match_indices(pre) {
                let rest = &src[i + pre.len()..];
                // A literal with escaped quotes is cut short here: match it by its start.
                want.push(rest.split('"').next().unwrap());
            }
        }
        assert!(want.len() > 60, "the scan found only {} keys", want.len());
        // Partition names (fs_name): the same in every language.
        want.retain(|k| !["EFI", "Windows (NTFS)", "?"].contains(k));
        let missing: Vec<_> = want.iter().filter(|k| !PL.iter().any(|(e, _)| e == *k || (k.ends_with('\\') && e.starts_with(k.trim_end_matches('\\'))))).collect();
        assert!(missing.is_empty(), "no Polish entry for: {missing:?}");
    }
}
