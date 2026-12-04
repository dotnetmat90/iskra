//! The installer window (libcosmic, so it has the desktop's theme): the steps listed on the left
//! as a setup wizard has them, the choices on the right, Back and Next at the bottom. Polish and
//! English. Installing runs `pkexec iskra-install --config-stdin --yes --json` and shows its
//! progress lines, so the window, the CLI and iskra-agent install the same way.

use cosmic::app::Task;
use cosmic::iced::{Length, Size};
use cosmic::widget::{self, button, settings, text};
use cosmic::{executor, ApplicationExt, Core, Element};
use iskra_install::{self as ii, Config, Disk, Plan};
use serde_json::Value;
use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Command, Stdio};

pub fn run() {
    let s = cosmic::app::Settings::default().size(Size::new(1000., 680.));
    if let Err(e) = cosmic::app::run::<Ui>(s, ()) {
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
    Encryption,
    Account,
    Summary,
    Installing,
}

const PAGES: [(Page, &str); 8] = [
    (Page::Language, "Language"),
    (Page::Keyboard, "Keyboard"),
    (Page::TimeZone, "Time zone"),
    (Page::Disk, "Disk"),
    (Page::Encryption, "Encryption"),
    (Page::Account, "Account"),
    (Page::Summary, "Summary"),
    (Page::Installing, "Installing"),
];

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
    Progress(String, u32),
    Finished(Result<(), String>),
    Reboot,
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
    plan: Option<Plan>,
    error: Option<String>,
    progress: (String, u32),
    result: Option<Result<(), String>>,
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
            Page::Encryption if self.cfg.encrypt => {
                if self.cfg.passphrase.chars().count() < 8 {
                    Err(self.t("The passphrase needs at least 8 characters.").into())
                } else if self.cfg.passphrase != self.passphrase2 {
                    Err(self.t("The passphrases do not match.").into())
                } else {
                    Ok(())
                }
            }
            Page::Account => {
                if self.cfg.password != self.password2 {
                    return Err(self.t("The passwords do not match.").into());
                }
                let mut c = self.cfg.clone();
                c.passphrase = "--------".into();
                c.check().map_err(|e| self.tr_err(&e))
            }
            _ => Ok(()),
        }
    }

    /// The library's messages, in Polish where they are known.
    fn tr_err(&self, e: &str) -> String {
        if !self.pl() {
            return e.to_string();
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

    fn init(core: Core, _: ()) -> (Self, Task<Msg>) {
        // Polish first when the system already speaks it.
        let lang = if std::env::var("LANG").unwrap_or_default().starts_with("pl") { "pl_PL.UTF-8" } else { "en_US.UTF-8" };
        let cfg = Config { language: lang.into(), ..Default::default() }.filled();
        let mut ui = Ui {
            core,
            page: Page::Language,
            cfg,
            keytest: String::new(),
            tz_search: String::new(),
            timezones: ii::timezones(),
            disks: ii::disks().unwrap_or_default(),
            passphrase2: String::new(),
            password2: String::new(),
            show: false,
            user_typed: false,
            understood: false,
            plan: None,
            error: None,
            progress: (String::new(), 0),
            result: None,
        };
        let t = ui.retitle();
        (ui, t)
    }

    fn update(&mut self, msg: Msg) -> Task<Msg> {
        self.error = None;
        match msg {
            Msg::Language(i) => {
                self.cfg.language = ii::LANGUAGES[i].0.into();
                let pl = self.pl();
                // Follow the language unless chosen already.
                self.cfg.keymap = if pl { "pl" } else { "us" }.into();
                self.cfg.timezone = if pl { "Europe/Warsaw" } else { "UTC" }.into();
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
                    self.cfg.alongside = d.no_alongside.is_none();
                }
            }
            Msg::Alongside(b) => self.cfg.alongside = b,
            Msg::Encrypt(b) => self.cfg.encrypt = b,
            Msg::Passphrase(s) => self.cfg.passphrase = s,
            Msg::Passphrase2(s) => self.passphrase2 = s,
            Msg::Show => self.show = !self.show,
            Msg::FullName(s) => {
                if !self.user_typed {
                    self.cfg.user = user_from(&s);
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
            Msg::Understood(b) => self.understood = b,
            Msg::Back => {
                let i = PAGES.iter().position(|p| p.0 == self.page).unwrap_or(0);
                if i > 0 && self.page != Page::Installing {
                    self.page = PAGES[i - 1].0;
                }
            }
            Msg::Next => {
                if let Err(e) = self.check() {
                    self.error = Some(e);
                    return Task::none();
                }
                let i = PAGES.iter().position(|p| p.0 == self.page).unwrap_or(0);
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
                if i + 1 < PAGES.len() - 1 {
                    self.page = PAGES[i + 1].0;
                }
            }
            Msg::Install => {
                if !self.understood || self.plan.is_none() {
                    return Task::none();
                }
                self.page = Page::Installing;
                self.progress = (String::new(), 0);
                self.result = None;
                return install(self.cfg.clone());
            }
            Msg::Progress(step, pct) => self.progress = (step, pct),
            Msg::Finished(r) => self.result = Some(r),
            Msg::Reboot => {
                let _ = Command::new("systemctl").arg("reboot").spawn();
            }
        }
        Task::none()
    }

    fn view(&self) -> Element<'_, Msg> {
        let sp = cosmic::theme::spacing();
        // The steps, as a wizard's side list: done ones ticked, the current one bold.
        let here = PAGES.iter().position(|p| p.0 == self.page).unwrap_or(0);
        let mut steps = widget::Column::new().spacing(sp.space_s).push(text::title3("Iskra Linux")).push(widget::Space::new().height(sp.space_s));
        for (i, (_, name)) in PAGES.iter().enumerate() {
            let label = format!("{}  {}", if i < here { "✓" } else if i == here { "›" } else { " " }, self.t(name));
            steps = steps.push(if i == here { text::heading(label) } else { text::body(label) });
        }
        let side = widget::container(steps).class(cosmic::theme::Container::Card).padding(sp.space_l).width(Length::Fixed(240.)).height(Length::Fill);

        let (title, sub, body) = self.page_view();
        let mut main = widget::Column::new()
            .spacing(sp.space_m)
            .push(text::title2(title))
            .push(text::body(sub))
            .push(widget::scrollable(body).id(widget::Id::new("page")).height(Length::Fill));
        if let Some(e) = &self.error {
            main = main.push(text::heading(format!("⚠ {e}")));
        }
        main = main.push(self.buttons());
        widget::Row::new()
            .push(side)
            .push(widget::container(main).padding([sp.space_l, sp.space_xl]).width(Length::Fill).height(Length::Fill))
            .spacing(sp.space_m)
            .padding(sp.space_m)
            .into()
    }
}

impl Ui {
    fn buttons(&self) -> Element<'_, Msg> {
        let sp = cosmic::theme::spacing();
        let mut r = widget::Row::new().spacing(sp.space_s).push(widget::Space::new().width(Length::Fill));
        match self.page {
            Page::Installing => match &self.result {
                Some(Ok(())) => r = r.push(button::suggested(self.t("Restart now")).on_press(Msg::Reboot)),
                Some(Err(_)) => r = r.push(button::standard(self.t("Back")).on_press(Msg::Next)),
                None => {}
            },
            Page::Summary => {
                r = r.push(button::standard(self.t("Back")).on_press(Msg::Back));
                r = r.push(button::destructive(self.t("Install")).on_press_maybe(self.understood.then_some(Msg::Install)));
            }
            p => {
                if p != Page::Language {
                    r = r.push(button::standard(self.t("Back")).on_press(Msg::Back));
                }
                r = r.push(button::suggested(self.t("Next")).on_press(Msg::Next));
            }
        }
        r.into()
    }

    fn page_view(&self) -> (&'static str, String, Element<'_, Msg>) {
        let sp = cosmic::theme::spacing();
        let gb = |b: u64| format!("{} GB", (b + 500_000_000) / 1_000_000_000);
        match self.page {
            Page::Language => {
                let sel = ii::LANGUAGES.iter().position(|l| l.0 == self.cfg.language);
                let mut s = settings::section();
                for (i, (_, name)) in ii::LANGUAGES.iter().enumerate() {
                    s = s.add(settings::item::builder(*name).radio(i, sel, Msg::Language));
                }
                (self.t("Welcome to Iskra Linux"), self.t("Choose your language. Everything else can be changed later, too.").into(), s.into())
            }
            Page::Keyboard => {
                let sel = ii::KEYMAPS.iter().position(|k| k.0 == self.cfg.keymap);
                let mut s = settings::section();
                for (i, (_, _, name)) in ii::KEYMAPS.iter().enumerate() {
                    s = s.add(settings::item::builder(*name).radio(i, sel, Msg::Keymap));
                }
                let test = widget::text_input(self.t("Type here to try the layout, e.g. ąęłóż"), &self.keytest).on_input(Msg::KeyTest);
                (
                    self.t("Keyboard layout"),
                    self.t("The layout works at once, so you can try it below.").into(),
                    widget::Column::new().spacing(sp.space_m).push(test).push(s).into(),
                )
            }
            Page::TimeZone => {
                let q = self.tz_search.to_lowercase().replace(' ', "_");
                let mut list = settings::section();
                for z in self.timezones.iter().filter(|z| z.to_lowercase().contains(&q)).take(60) {
                    let name = z.replace('_', " ");
                    let b = settings::item::builder(name).radio(z.as_str(), Some(self.cfg.timezone.as_str()), |z: &str| Msg::Tz(z.to_string()));
                    list = list.add(b);
                }
                let search = widget::search_input(self.t("Search, e.g. Warsaw"), &self.tz_search).on_input(Msg::TzSearch);
                (
                    self.t("Time zone"),
                    format!("{} {}", self.t("Chosen:"), self.cfg.timezone.replace('_', " ")),
                    widget::Column::new().spacing(sp.space_m).push(search).push(list).into(),
                )
            }
            Page::Disk => {
                let sel = self.disks.iter().position(|d| d.path == self.cfg.disk);
                let mut list = settings::section();
                for (i, d) in self.disks.iter().enumerate() {
                    let name = format!("{}  ·  {}  ·  {}", if d.model.is_empty() { self.t("Disk") } else { &d.model }, gb(d.size), d.path);
                    let parts = if d.parts.is_empty() {
                        self.t("Empty").to_string()
                    } else {
                        d.parts.iter().map(|p| format!("{} {}", part_name(p), gb(p.size))).collect::<Vec<_>>().join(", ")
                    };
                    list = match &d.refused {
                        Some(why) => list.add(settings::item::builder(name).description(format!("{}: {}", self.t("Cannot be used"), self.tr_err(why))).control(widget::Space::new().width(1))),
                        None => list.add(settings::item::builder(name).description(parts).radio(i, sel, Msg::Disk)),
                    };
                }
                let mut col = widget::Column::new().spacing(sp.space_m).push(list).push(
                    widget::Row::new().push(widget::Space::new().width(Length::Fill)).push(button::text(self.t("Look for disks again")).on_press(Msg::Rescan)),
                );
                if let Some(d) = self.disk() {
                    let mode = Some(self.cfg.alongside);
                    let mut how = settings::section().title(self.t("How to install"));
                    how = how.add(
                        settings::item::builder(self.t("Erase the disk and install Iskra Linux"))
                            .description(self.t("Everything on the disk is deleted: other systems, files, all of it."))
                            .radio(false, mode, Msg::Alongside),
                    );
                    how = match &d.no_alongside {
                        None => how.add(settings::item::builder(self.t("Install alongside the system already there"))
                            .description(format!("{} {} {}", self.t("Its partitions stay; Iskra Linux uses"), gb(d.free.map_or(0, |f| f.1 * 512)), self.t("of free space. A menu at startup picks the system.")))
                            .radio(true, mode, Msg::Alongside)),
                        Some(why) => how.add(settings::item::builder(self.t("Install alongside the system already there"))
                            .description(format!("{}: {}", self.t("Not possible"), self.tr_err(why)))
                            .control(widget::Space::new().width(1))),
                    };
                    col = col.push(how);
                }
                (self.t("Where to install"), self.t("Nothing is written to a disk before you confirm the summary.").into(), col.into())
            }
            Page::Encryption => {
                let mut s = settings::section().add(settings::item::builder(self.t("Encrypt the disk (LUKS2)")).toggler(self.cfg.encrypt, Msg::Encrypt));
                if self.cfg.encrypt {
                    s = s
                        .add(settings::item(self.t("Passphrase"), widget::secure_input("", &self.cfg.passphrase, Some(Msg::Show), !self.show).on_input(Msg::Passphrase).width(300)))
                        .add(settings::item(self.t("Passphrase again"), widget::secure_input("", &self.passphrase2, Some(Msg::Show), !self.show).on_input(Msg::Passphrase2).width(300)));
                }
                (
                    self.t("Encryption"),
                    self.t("With encryption, the computer asks for a passphrase at every start, and a stolen disk cannot be read. If you forget the passphrase, nothing on the disk can be recovered.").into(),
                    s.into(),
                )
            }
            Page::Account => {
                let s = settings::section()
                    .add(settings::item(self.t("Your name"), widget::text_input("Anna Kowalska", &self.cfg.full_name).on_input(Msg::FullName).width(300)))
                    .add(settings::item(self.t("User name"), widget::text_input("anna", &self.cfg.user).on_input(Msg::User).width(300)))
                    .add(settings::item(self.t("Password"), widget::secure_input("", &self.cfg.password, Some(Msg::Show), !self.show).on_input(Msg::Password).width(300)))
                    .add(settings::item(self.t("Password again"), widget::secure_input("", &self.password2, Some(Msg::Show), !self.show).on_input(Msg::Password2).width(300)))
                    .add(settings::item(self.t("Computer name"), widget::text_input("iskra", &self.cfg.hostname).on_input(Msg::Hostname).width(300)));
                (self.t("Your account"), self.t("You log in with this name and password; it also unlocks administrator tasks.").into(), s.into())
            }
            Page::Summary => {
                let Some(p) = &self.plan else { return ("", String::new(), widget::Space::new().into()) };
                let lang = ii::LANGUAGES.iter().find(|l| l.0 == p.language).map_or("", |l| l.1);
                let kb = ii::KEYMAPS.iter().find(|k| k.0 == p.keymap).map_or("", |k| k.2);
                let yes_no = |b: bool| if b { self.t("Yes (LUKS2)") } else { self.t("No") };
                let about = settings::section()
                    .add(settings::item(self.t("Language"), text::body(lang)))
                    .add(settings::item(self.t("Keyboard"), text::body(kb)))
                    .add(settings::item(self.t("Time zone"), text::body(p.timezone.replace('_', " "))))
                    .add(settings::item(self.t("User"), text::body(format!("{} ({})", self.cfg.full_name, p.user))))
                    .add(settings::item(self.t("Computer name"), text::body(p.hostname.clone())))
                    .add(settings::item(self.t("Encryption"), text::body(yes_no(p.encrypt))));
                let disk = format!("{} · {} · {}", if p.disk.model.is_empty() { self.t("Disk") } else { &p.disk.model }, gb(p.disk.size), p.disk.path);
                let mut what = widget::Column::new().spacing(sp.space_xs);
                if p.alongside {
                    what = what.push(text::heading(format!("{} {}", self.t("Alongside, on"), disk)));
                    what = what.push(text::body(self.t("These partitions stay as they are:")));
                    for x in &p.kept {
                        what = what.push(text::body(format!("    {}  {}  {}", x.path, part_name(x), gb(x.size))));
                    }
                    what = what.push(text::body(format!("{} {} {}", self.t("New: Iskra boot (1 GB) and Iskra Linux"), gb(p.root_size), self.t("in the free space."))));
                } else {
                    what = what.push(text::title4(format!("⚠ {} {}", self.t("The whole disk will be erased:"), disk)));
                    if p.erased.is_empty() {
                        what = what.push(text::body(self.t("It has no partitions now.")));
                    }
                    for x in &p.erased {
                        what = what.push(text::body(format!("    {}  {}  {}  — {}", x.path, part_name(x), gb(x.size), self.t("deleted"))));
                    }
                    what = what.push(text::body(format!("{} {}", self.t("New: EFI system (1 GB) and Iskra Linux"), gb(p.root_size))));
                }
                let ok = settings::section().add(
                    settings::item::builder(if p.alongside { self.t("I have a backup and want to install now") } else { self.t("I understand that everything on this disk is deleted") })
                        .checkbox(self.understood, Msg::Understood),
                );
                (
                    self.t("Ready to install"),
                    self.t("Check everything. Install starts writing to the disk; it cannot be undone.").into(),
                    widget::Column::new()
                        .spacing(sp.space_m)
                        .push(about)
                        .push(widget::container(what).class(cosmic::theme::Container::Card).padding(sp.space_m).width(Length::Fill))
                        .push(ok)
                        .into(),
                )
            }
            Page::Installing => {
                let (sub, body): (String, Element<Msg>) = match &self.result {
                    None => (
                        format!("{} {}", self.t(step_name(&self.progress.0)), format_args!("({} %)", self.progress.1)),
                        widget::Column::new()
                            .spacing(sp.space_m)
                            .push(widget::progress_bar::determinate_linear(self.progress.1 as f32 / 100.0).width(Length::Fill))
                            .push(text::body(self.t("This takes a few minutes. Do not turn the computer off.")))
                            .into(),
                    ),
                    Some(Ok(())) => (
                        self.t("Iskra Linux is installed.").into(),
                        text::body(self.t("Remove the installation medium (or in UTM, the live image's drive), then restart. Snapshot 1, \"as installed\", is in the boot menu.")).into(),
                    ),
                    Some(Err(e)) => (
                        self.t("The installation stopped.").into(),
                        text::body(format!("{}\n\n{}", self.tr_err(e), self.t("The disk may be partly written. Fix the cause and install again."))).into(),
                    ),
                };
                (self.t("Installing Iskra Linux"), sub, body)
            }
        }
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
        "" => "?",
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
        "snapshot" => "Taking the first snapshot…",
        "finish" => "Finishing…",
        _ => "Starting…",
    }
}

/// Run the install as root (pkexec asks unless polkit allows it, as on the live medium) and turn
/// its JSON lines into messages.
fn install(cfg: Config) -> Task<Msg> {
    let (tx, rx) = cosmic::iced::futures::channel::mpsc::unbounded();
    std::thread::spawn(move || {
        let send = |m: Msg| {
            let _ = tx.unbounded_send(m);
        };
        let r = (|| -> Result<(), String> {
            let me = std::env::current_exe().map_err(|e| e.to_string())?;
            let root = std::fs::read_to_string("/proc/self/status").unwrap_or_default().lines().any(|l| l.starts_with("Uid:\t0\t"));
            let mut cmd = if root { Command::new(&me) } else { Command::new("pkexec") };
            if !root {
                cmd.arg(&me);
            }
            let mut child = cmd
                .args(["--config-stdin", "--yes", "--json"])
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .map_err(|e| format!("pkexec: {e}"))?;
            let cfg = serde_json::to_string(&cfg).map_err(|e| e.to_string())?;
            child.stdin.take().unwrap().write_all(cfg.as_bytes()).map_err(|e| e.to_string())?;
            let mut error = None;
            for line in BufReader::new(child.stdout.take().unwrap()).lines().map_while(Result::ok) {
                let v: Value = serde_json::from_str(&line).unwrap_or_default();
                if let Some(p) = v.get("progress") {
                    send(Msg::Progress(p["step"].as_str().unwrap_or("").into(), p["percent"].as_u64().unwrap_or(0) as u32));
                } else if let Some(e) = v["error"].as_str() {
                    error = Some(e.to_string());
                }
            }
            let mut stderr = String::new();
            let _ = child.stderr.take().unwrap().read_to_string(&mut stderr);
            let status = child.wait().map_err(|e| e.to_string())?;
            match (status.success(), error) {
                (true, _) => Ok(()),
                (false, Some(e)) => Err(e),
                (false, None) if matches!(status.code(), Some(126 | 127)) => Err("not authorized".into()),
                (false, None) => Err(stderr.trim().to_string()),
            }
        })();
        send(Msg::Finished(r));
    });
    cosmic::task::stream::<Msg, Msg>(rx).map(cosmic::Action::App)
}

const PL: &[(&str, &str)] = &[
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
    ("Install", "Zainstaluj"),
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
    ("Check everything. Install starts writing to the disk; it cannot be undone.", "Sprawdź wszystko. „Zainstaluj” zaczyna zapis na dysku; tego nie da się cofnąć."),
    ("This takes a few minutes. Do not turn the computer off.", "To potrwa kilka minut. Nie wyłączaj komputera."),
    ("Iskra Linux is installed.", "Iskra Linux jest zainstalowany."),
    ("Remove the installation medium (or in UTM, the live image's drive), then restart. Snapshot 1, \"as installed\", is in the boot menu.", "Wyjmij nośnik instalacyjny (w UTM: odłącz dysk z obrazem live) i uruchom komputer ponownie. Migawka 1, „as installed”, jest w menu startowym."),
    ("The installation stopped.", "Instalacja została przerwana."),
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
];
