//! Settings › AI (docs/AI.md): the cloud switch, providers and their keys, the two model pickers,
//! and the local servers found. Everything is edited in memory and written by the one primary
//! button, Save: ai.toml (no secrets) and the key files (iskra-ai's keys.rs, mode 0600). AI controls
//! use the ember tint (DESIGN.md).
use crate::{style, Msg};
use cosmic::iced::{Alignment, Length};
use cosmic::widget::{self, button, settings, text};
use cosmic::Element;
use iskra_ai::providers::{host, preset, ProviderInfo, PROVIDERS};
use iskra_ai::agents::{self, AgentInfo, AGENTS};
use iskra_ai::{keys, local, plus, probe, Config, Job, Provider};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::collections::HashMap;
use style::Kind;

pub type Col<'a> = widget::Column<'a, Msg, cosmic::Theme, cosmic::Renderer>;

#[derive(Clone, Debug)]
pub enum AiMsg {
    Cloud(bool),
    EuOnly(bool),
    Connect(&'static str),
    Disconnect(&'static str),
    RunAgent(&'static str),
    UseKey(&'static str, bool),
    Add(&'static str),
    Remove(String),
    /// The key being typed for a provider (never shown back).
    Key(String, String),
    /// A model id typed by hand, for a provider whose list is empty.
    ModelId(String, String),
    UseModelId(String),
    Test(String),
    Pick(Job, usize),
    Save,
    // Answers from the threads below.
    Models(String, Result<Vec<String>, String>),
    Tested(String, Result<(), String>),
    Tools(String, Result<bool, String>),
    Locals(Vec<(&'static ProviderInfo, bool)>),
    /// Which agents are installed and which are connected.
    Agents(Vec<(&'static str, bool, bool)>),
    Connected(&'static str, bool, Result<(), String>),
    // Iskra AI Plus (docs/AI.md). These act at once: the token is saved by the sign-in itself.
    PlusUrl(String),
    PlusSignIn,
    PlusCancel,
    PlusStarted(Result<plus::Device, String>),
    /// One poll: Ok(None) = keep waiting, Ok(Some) = signed in, with the service's /v1/info.
    PlusPolled(Result<Option<plus::Info>, String>),
    PlusInfo(Result<plus::Info, String>),
    PlusUsage(Result<plus::Usage, String>),
    PlusOpen(String),
    PlusSignOut,
    PlusSignedOut,
    // Local AI (iskra-ai local.rs): the one button, only ever from a click here.
    /// The hardware, whether it is set up, and the free space.
    LocalInfo(local::Hw, bool, u64),
    LocalModel(usize),
    LocalSetup,
    LocalCancel,
    LocalTick,
    LocalDone(Result<String, (local::Step, String)>),
    LocalRemove,
    LocalRemoved(Result<(), String>),
}

#[derive(Default)]
pub struct State {
    pub cfg: Config,
    /// Provider ids removed here: their key files go on Save.
    removed: Vec<String>,
    /// Keys typed and not yet saved, by provider id.
    typed: HashMap<String, String>,
    models: HashMap<String, Result<Vec<String>, String>>,
    /// Model ids typed by hand, by provider id.
    by_hand: HashMap<String, String>,
    tested: HashMap<String, Result<(), String>>,
    /// "provider:model" -> can it call tools (the probe's answer).
    tools: HashMap<String, Result<bool, String>>,
    locals: Vec<(&'static ProviderInfo, bool)>,
    /// id, installed, connected (docs/AI.md "Agents").
    agents: Vec<(&'static str, bool, bool)>,
    use_key: HashMap<&'static str, bool>,
    /// What the pickers offer: the value ("provider:model") and the label.
    values: Vec<String>,
    labels: Vec<String>,
    dirty: bool,
    pub note: String,
    /// Iskra AI Plus: the service address typed, what its /v1/info said, a sign-in in progress, the meter.
    plus_url: String,
    plus_info: Option<plus::Info>,
    plus_device: Option<plus::Device>,
    plus_usage: Option<Result<plus::Usage, String>>,
    local: LocalAi,
}

#[derive(Default)]
struct LocalAi {
    hw: local::Hw,
    /// Index into hw.models().
    model: usize,
    installed: bool,
    free: u64,
    /// Set while the button works; shared with its thread.
    running: Option<Arc<local::Progress>>,
}

fn local_info() -> (local::Hw, bool, u64) {
    (local::Hw::detect(), local::installed(), local::free_space(&local::dir()).unwrap_or(0))
}

fn tick() -> Task {
    background(|| std::thread::sleep(std::time::Duration::from_millis(500)), |()| AiMsg::LocalTick)
}

fn gb(bytes: u64) -> String {
    format!("{:.2} GB", bytes as f64 / 1e9)
}

fn step_name(s: local::Step) -> &'static str {
    match s {
        local::Step::Space => t("checking free space"),
        local::Step::Engine => t("downloading the engine"),
        local::Step::Model => t("downloading the model"),
        local::Step::Unpack => t("unpacking"),
        local::Step::Start => t("starting the engine"),
        local::Step::Test => t("the test message"),
    }
}

type Task = cosmic::app::Task<Msg>;

/// Runs `work` off the UI thread; its result comes back as a message.
fn background<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static, done: impl FnOnce(T) -> AiMsg + Send + 'static) -> Task {
    let (tx, rx) = cosmic::iced::futures::channel::oneshot::channel();
    std::thread::spawn(move || {
        let _ = tx.send(work());
    });
    cosmic::task::future(async move {
        match rx.await {
            Ok(v) => Msg::Ai(done(v)),
            Err(_) => Msg::Done("Stopped.".into()),
        }
    })
}

impl State {
    /// Loads ai.toml; local servers are looked for at once (loopback only: nothing leaves this computer).
    pub fn load() -> (State, Task) {
        let mut st = State::default();
        match Config::load() {
            Ok(cfg) => st.cfg = cfg,
            Err(e) => st.note = e,
        }
        st.plus_url = st.cfg.provider(plus::ID).map(|p| p.url.clone()).or_else(|| option_env!("ISKRA_PLUS_URL").map(String::from)).unwrap_or_default();
        let mut tasks = vec![background(probe::local_servers, AiMsg::Locals), background(agent_states, AiMsg::Agents), background(local_info, |(hw, i, f)| AiMsg::LocalInfo(hw, i, f))];
        if plus::signed_in() && st.cfg.provider(plus::ID).is_some() {
            tasks.extend(st.plus_refresh());
        }
        for p in st.cfg.providers.clone().into_iter().filter(|p| p.is_local()) {
            tasks.push(st.fetch_models(&p));
        }
        st.rebuild();
        (st, Task::batch(tasks))
    }

    /// The service's /v1/info (is it still European?) and the usage meter.
    fn plus_refresh(&self) -> Vec<Task> {
        let url = self.plus_url.trim().to_string();
        let u = url.clone();
        vec![background(move || plus::info(&u), AiMsg::PlusInfo), background(move || plus::usage(&url), AiMsg::PlusUsage)]
    }

    /// Waits one interval, then asks whether the user has confirmed the link.
    fn plus_wait(&self, d: &plus::Device) -> Task {
        let (url, d) = (self.plus_url.trim().to_string(), d.clone());
        background(
            move || {
                std::thread::sleep(std::time::Duration::from_secs(d.interval));
                match plus::poll(&url, &d)? {
                    true => plus::info(&url).map(Some),
                    false => Ok(None),
                }
            },
            AiMsg::PlusPolled,
        )
    }

    fn fetch_models(&self, p: &Provider) -> Task {
        let (cfg, p) = (self.cfg.clone(), p.clone());
        let id = p.id.clone();
        background(move || probe::models(&cfg, &p), move |r| AiMsg::Models(id, r))
    }

    /// Can this provider be used now: cloud on (or it is local), and European if that is required.
    fn usable(&self, p: &Provider) -> bool {
        (self.cfg.use_.cloud || p.is_local()) && (!self.cfg.use_.eu_only || p.eu_ok())
    }

    fn has_key(&self, id: &str) -> bool {
        keys::has(id)
    }

    /// The model pickers' entries: the models of every usable provider, and what is chosen now.
    fn rebuild(&mut self) {
        let mut values: Vec<String> = Vec::new();
        for p in &self.cfg.providers {
            if !self.usable(p) {
                continue;
            }
            if let Some(Ok(list)) = self.models.get(&p.id) {
                values.extend(list.iter().map(|m| format!("{}:{m}", p.id)));
            }
            if let Some(m) = self.by_hand.get(&p.id) {
                values.push(format!("{}:{m}", p.id));
            }
        }
        for c in [&self.cfg.use_.chat, &self.cfg.use_.quick].into_iter().flatten() {
            if !values.contains(c) {
                values.push(c.clone());
            }
        }
        values.dedup();
        self.labels = values.iter().map(|v| self.label(v)).collect();
        self.values = values;
    }

    fn label(&self, value: &str) -> String {
        let (id, model) = value.split_once(':').unwrap_or(("", value));
        let name = if id == plus::ID { "Iskra AI Plus" } else { preset(id).map_or(id, |i| i.name) };
        match self.cfg.provider(id) {
            Some(p) if p.is_local() => format!("{name} · {model} · {}", t("this computer")),
            _ => format!("{name} · {model}"),
        }
    }

    pub fn update(&mut self, msg: AiMsg) -> Task {
        self.note.clear();
        match msg.clone() {
            AiMsg::Cloud(on) => {
                self.cfg.use_.cloud = on;
                self.dirty = true;
            }
            AiMsg::EuOnly(on) => {
                self.cfg.use_.eu_only = on;
                self.dirty = true;
                self.rebuild();
            }
            AiMsg::Connect(id) | AiMsg::Disconnect(id) if agents::info(id).is_some() => {
                let connect = matches!(msg, AiMsg::Connect(_));
                let a = *agents::info(id).unwrap();
                return background(move || if connect { agents::connect(&a) } else { agents::disconnect(&a) }, move |r| AiMsg::Connected(id, connect, r));
            }
            AiMsg::Connect(_) | AiMsg::Disconnect(_) => {}
            AiMsg::RunAgent(id) => {
                if let Some(a) = agents::info(id) {
                    let home = keys::home();
                    if let Err(e) = agents::run(a, &home, self.use_key.get(id).copied().unwrap_or(false), &self.cfg) {
                        self.note = e;
                    }
                }
            }
            AiMsg::UseKey(id, on) => {
                self.use_key.insert(id, on);
            }
            AiMsg::Add(id) => {
                if self.cfg.provider(id).is_none() {
                    if let Some(p) = Provider::from_preset(id) {
                        self.removed.retain(|r| r != id);
                        self.cfg.providers.push(p.clone());
                        self.dirty = true;
                        self.rebuild();
                        return if p.is_local() { self.fetch_models(&p) } else { Task::none() };
                    }
                }
            }
            AiMsg::Remove(id) => {
                self.cfg.providers.retain(|p| p.id != id);
                for choice in [&mut self.cfg.use_.chat, &mut self.cfg.use_.quick] {
                    if choice.as_deref().is_some_and(|c| c.starts_with(&format!("{id}:"))) {
                        *choice = None;
                    }
                }
                self.typed.remove(&id);
                self.removed.push(id);
                self.dirty = true;
                self.rebuild();
            }
            AiMsg::Key(id, k) => {
                self.typed.insert(id, k);
                self.dirty = true;
            }
            AiMsg::ModelId(id, m) => {
                self.by_hand.insert(id, m);
            }
            AiMsg::UseModelId(id) => {
                if self.by_hand.get(&id).is_some_and(|m| !m.trim().is_empty()) {
                    let m = self.by_hand[&id].trim().to_string();
                    self.by_hand.insert(id, m);
                    self.rebuild();
                }
            }
            AiMsg::Test(id) => {
                // The key is saved first: the test uses what Save would keep.
                if let Err(e) = self.save() {
                    self.note = e;
                    return Task::none();
                }
                let Some(p) = self.cfg.provider(&id).cloned() else { return Task::none() };
                let cfg = self.cfg.clone();
                let model = self.model_for(&id);
                let fetch = self.fetch_models(&p);
                let id2 = id.clone();
                let test = background(
                    move || match model {
                        Some(m) => probe::test(&cfg, &p, &m),
                        None => probe::models(&cfg, &p).map(|_| ()),
                    },
                    move |r| AiMsg::Tested(id2, r),
                );
                return Task::batch([fetch, test]);
            }
            AiMsg::Pick(job, i) => {
                let Some(value) = self.values.get(i).cloned() else { return Task::none() };
                match job {
                    Job::Chat => self.cfg.use_.chat = Some(value.clone()),
                    Job::Quick => self.cfg.use_.quick = Some(value.clone()),
                }
                self.dirty = true;
                if job == Job::Chat {
                    return self.probe_tools(&value);
                }
            }
            AiMsg::Save => {
                self.note = match self.save() {
                    Ok(()) => t("Saved.").to_string(),
                    Err(e) => e,
                };
                // What was saved may now work: look at the models again (a key, a local server).
                let tasks: Vec<Task> = self.cfg.providers.clone().iter().filter(|p| p.is_local() || self.has_key(&p.id)).map(|p| self.fetch_models(p)).collect();
                return Task::batch(tasks);
            }
            AiMsg::Models(id, r) => {
                self.models.insert(id, r);
                self.rebuild();
            }
            AiMsg::Tested(id, r) => {
                self.tested.insert(id, r);
            }
            AiMsg::Tools(value, r) => {
                if let (Ok(yes), Some((id, _))) = (&r, value.split_once(':')) {
                    if let Some(p) = self.cfg.providers.iter_mut().find(|p| p.id == id) {
                        p.tools = *yes;
                        self.dirty = true;
                    }
                }
                self.tools.insert(value, r);
            }
            AiMsg::Locals(l) => self.locals = l,
            AiMsg::Agents(a) => self.agents = a,
            AiMsg::PlusUrl(u) => self.plus_url = u,
            AiMsg::PlusSignIn => {
                let url = self.plus_url.trim().to_string();
                return background(move || plus::start(&url), AiMsg::PlusStarted);
            }
            AiMsg::PlusCancel => self.plus_device = None,
            AiMsg::PlusStarted(Ok(d)) => {
                self.plus_device = Some(d.clone());
                let _ = self.plus_open(&d.url);
                return self.plus_wait(&d);
            }
            AiMsg::PlusStarted(Err(e)) => self.note = e,
            AiMsg::PlusPolled(Ok(None)) => {
                // Still waiting, unless the user cancelled.
                if let Some(d) = self.plus_device.clone() {
                    return self.plus_wait(&d);
                }
            }
            AiMsg::PlusPolled(Ok(Some(info))) => {
                self.plus_device = None;
                let url = self.plus_url.trim().to_string();
                plus::connect(&mut self.cfg, &url, &info);
                self.plus_info = Some(info);
                self.rebuild();
                self.note = match self.save() {
                    Ok(()) => t("Signed in to Iskra AI Plus.").to_string(),
                    Err(e) => e,
                };
                return Task::batch(self.plus_refresh());
            }
            AiMsg::PlusPolled(Err(e)) => {
                self.plus_device = None;
                self.note = e;
            }
            AiMsg::PlusInfo(Ok(info)) => {
                // What the service says now (a stale "European" would be wrong): the provider follows it.
                if let Some(p) = self.cfg.providers.iter_mut().find(|p| p.id == plus::ID) {
                    p.eu = Some(info.eu);
                }
                self.plus_info = Some(info);
                self.rebuild();
            }
            AiMsg::PlusInfo(Err(e)) => self.note = e,
            AiMsg::PlusUsage(r) => self.plus_usage = Some(r),
            AiMsg::PlusOpen(url) => {
                if let Err(e) = self.plus_open(&url) {
                    self.note = e;
                }
            }
            AiMsg::PlusSignOut => {
                // The token is revoked on the service and deleted here (the thread); the provider goes now.
                let url = self.plus_url.trim().to_string();
                self.cfg.providers.retain(|p| p.id != plus::ID);
                for choice in [&mut self.cfg.use_.chat, &mut self.cfg.use_.quick] {
                    if choice.as_deref().is_some_and(|c| c.starts_with("plus:")) {
                        *choice = None;
                    }
                }
                (self.plus_info, self.plus_usage, self.plus_device) = (None, None, None);
                self.rebuild();
                if let Err(e) = self.save() {
                    self.note = e;
                }
                return background(move || plus::sign_out(&url), |_| AiMsg::PlusSignedOut);
            }
            AiMsg::PlusSignedOut => self.note = t("Signed out of Iskra AI Plus.").to_string(),
            AiMsg::LocalInfo(hw, installed, free) => {
                (self.local.hw, self.local.installed, self.local.free) = (hw, installed, free);
            }
            AiMsg::LocalModel(i) => self.local.model = i,
            AiMsg::LocalSetup => {
                let (engine, model) = match (self.local.hw.engine(), self.local.hw.models().get(self.local.model).copied()) {
                    (Ok(e), Some(m)) if self.local.running.is_none() => (e, m),
                    (Err(e), _) => {
                        self.note = e;
                        return Task::none();
                    }
                    _ => return Task::none(),
                };
                let progress = Arc::new(local::Progress::default());
                self.local.running = Some(progress.clone());
                return Task::batch([background(move || local::setup(engine, model, &progress), AiMsg::LocalDone), tick()]);
            }
            AiMsg::LocalCancel => {
                if let Some(p) = &self.local.running {
                    p.cancel.store(true, Ordering::Relaxed);
                }
            }
            // Redraws the progress bar while the thread works.
            AiMsg::LocalTick => {
                if self.local.running.is_some() {
                    return tick();
                }
            }
            AiMsg::LocalDone(r) => {
                let cancelled = self.local.running.take().is_some_and(|p| p.cancel.load(Ordering::Relaxed));
                let refresh = background(local_info, |(hw, i, f)| AiMsg::LocalInfo(hw, i, f));
                match r {
                    Ok(model) => {
                        let Some(p) = Provider::from_preset(local::PROVIDER) else { return refresh };
                        self.cfg.providers.retain(|x| x.id != p.id);
                        self.removed.retain(|x| *x != p.id);
                        self.cfg.providers.push(p.clone());
                        let value = format!("{}:{model}", p.id);
                        self.cfg.use_.chat = Some(value.clone());
                        self.cfg.use_.quick = Some(value.clone());
                        self.models.insert(p.id.clone(), Ok(vec![model]));
                        self.rebuild();
                        self.note = match self.save() {
                            Ok(()) => t("Local AI is ready.").to_string(),
                            Err(e) => e,
                        };
                        return Task::batch([refresh, self.probe_tools(&value)]);
                    }
                    Err(_) if cancelled => self.note = t("Cancelled. What was downloaded is kept for next time.").to_string(),
                    Err((step, e)) => self.note = format!("{} {}. {e}. {}", t("Failed at:"), step_name(step), t("Your AI settings were not changed.")),
                }
                return refresh;
            }
            AiMsg::LocalRemove => {
                self.cfg.providers.retain(|p| p.id != local::PROVIDER);
                for choice in [&mut self.cfg.use_.chat, &mut self.cfg.use_.quick] {
                    if choice.as_deref().is_some_and(|c| c.starts_with("mistralrs:")) {
                        *choice = None;
                    }
                }
                self.models.remove(local::PROVIDER);
                self.rebuild();
                if let Err(e) = self.save() {
                    self.note = e;
                }
                return background(local::remove, AiMsg::LocalRemoved);
            }
            AiMsg::LocalRemoved(r) => {
                self.note = match r {
                    Ok(()) => t("Local AI removed.").to_string(),
                    Err(e) => e,
                };
                return background(local_info, |(hw, i, f)| AiMsg::LocalInfo(hw, i, f));
            }
            AiMsg::Connected(id, connect, r) => {
                match r {
                    Ok(()) => {
                        if let Some(row) = self.agents.iter_mut().find(|a| a.0 == id) {
                            row.2 = connect;
                        }
                        // Remember which agents are connected in ai.toml's [[agent]] list.
                        self.cfg.agents.retain(|a| a.id != id);
                        if connect {
                            self.cfg.agents.push(iskra_ai::AgentCfg { id: id.into(), mcp: true });
                        }
                        self.dirty = true;
                    }
                    Err(e) => self.note = e,
                }
            }
        }
        Task::none()
    }

    /// Opens a page from the service in the browser: a link from the service, so http(s) only.
    fn plus_open(&self, url: &str) -> Result<(), String> {
        if !(url.starts_with("https://") || iskra_ai::providers::is_loopback(url)) {
            return Err(format!("Not opening {url}: it is not an https address."));
        }
        std::process::Command::new("xdg-open").arg(url).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn().map(|_| ()).map_err(|e| format!("xdg-open: {e}"))
    }

    /// The model Test uses: what is chosen for this provider, else one it listed.
    fn model_for(&self, id: &str) -> Option<String> {
        let prefix = format!("{id}:");
        [&self.cfg.use_.chat, &self.cfg.use_.quick]
            .into_iter()
            .flatten()
            .find_map(|c| c.strip_prefix(&prefix).map(str::to_string))
            .or_else(|| self.models.get(id).and_then(|r| r.as_ref().ok()).and_then(|l| l.first().cloned()))
            .or_else(|| self.by_hand.get(id).cloned())
    }

    fn probe_tools(&self, value: &str) -> Task {
        let Some((id, model)) = value.split_once(':') else { return Task::none() };
        let Some(p) = self.cfg.provider(id).cloned() else { return Task::none() };
        if !self.cfg.use_.cloud && !p.is_local() || (p.needs_key() && !self.has_key(id) && !self.typed.contains_key(id)) {
            return Task::none();
        }
        // The probe needs the saved key: save quietly first.
        let (cfg, model, value) = (self.cfg.clone(), model.to_string(), value.to_string());
        background(move || probe::tools_supported(&cfg, &p, &model), move |r| AiMsg::Tools(value, r))
    }

    /// ai.toml and the key files. Typed keys are saved and forgotten; removed providers lose theirs.
    fn save(&mut self) -> Result<(), String> {
        self.cfg.save()?;
        for id in self.removed.drain(..) {
            keys::remove(&id);
        }
        for (id, k) in std::mem::take(&mut self.typed) {
            if !k.trim().is_empty() {
                keys::set(&id, &k)?;
            }
        }
        self.dirty = false;
        // Another provider chosen: the local engine stops (and starts again when it is chosen).
        // Not while the button works: its test needs the engine before ai.toml names it.
        if self.local.installed && self.local.running.is_none() {
            let on = local::chosen(&self.cfg);
            std::thread::spawn(move || local::run_engine(on));
        }
        Ok(())
    }

    pub fn view(&self) -> Col<'_> {
        let sp = cosmic::theme::spacing();
        let mut page = Col::new().spacing(sp.space_m).push(text::title2(t("AI")));
        if !self.note.is_empty() {
            page = page.push(text::body(&self.note));
        }

        page = page.push(
            settings::section().title(t("Cloud AI")).add(
                settings::item::builder(t("Use cloud AI"))
                    .description(t("Off: only models on this computer can be used, and every AI button says \"Local AI only\"."))
                    .toggler(self.cfg.use_.cloud, |on| Msg::Ai(AiMsg::Cloud(on))),
            ),
        );

        page = page.push(
            settings::section().add(
                settings::item::builder(t("European AI only (Mistral AI and models on this computer)"))
                    .description(t("A US company's EU region is not the same: the company is still under US law. Those regions are not offered here."))
                    .toggler(self.cfg.use_.eu_only, |on| Msg::Ai(AiMsg::EuOnly(on))),
            ),
        );

        // Providers.
        let mut list = settings::section().title(t("Providers"));
        if self.cfg.providers.is_empty() {
            list = list.add(settings::item::builder(t("No provider yet")).description(t("AI is off until you add one below. Nothing is sent anywhere.")).control(widget::Space::new().width(1)));
        }
        // AI Plus has its own section: its "key" is a sign-in token, never typed.
        let mine: Vec<_> = self.cfg.providers.iter().filter(|p| p.id != plus::ID).collect();
        if mine.is_empty() && self.cfg.provider(plus::ID).is_some() {
            list = list.add(settings::item::builder(t("Only Iskra AI Plus so far")).description(t("Add your own key below, or a model on this computer, any time.")).control(widget::Space::new().width(1)));
        }
        for p in mine {
            list = list.add(self.provider_row(p));
        }
        page = page.push(list);
        page = page.push(self.plus_section());

        let mut add = Vec::new();
        for info in PROVIDERS.iter().filter(|i| self.cfg.provider(i.id).is_none()) {
            add.push(btn(info.name, Kind::Ai, Some(Msg::Ai(AiMsg::Add(info.id)))));
        }
        if !add.is_empty() {
            page = page.push(
                Col::new().spacing(8).push(style::heading(t("Add a provider"))).push(widget::flex_row(add).row_spacing(8).column_spacing(8)),
            );
        }

        // Models.
        let sel = |c: &Option<String>| c.as_ref().and_then(|c| self.values.iter().position(|v| v == c));
        let tools_line = self.cfg.use_.chat.as_ref().map(|c| match self.tools.get(c) {
            Some(Ok(true)) => t("Can use tools: yes"),
            Some(Ok(false)) => t("Can use tools: no (the assistant will answer without controlling the desktop)"),
            Some(Err(_)) => t("Can use tools: could not be checked"),
            None => t("Can use tools: not checked yet. Pick the model again to check."),
        });
        let mut models = settings::section().title(t("Models")).add(
            settings::item::builder(t("Assistant (Hub)"))
                .description(t("Answers in the Hub, with the desktop tools."))
                .control(widget::dropdown(&self.labels, sel(&self.cfg.use_.chat), |i| Msg::Ai(AiMsg::Pick(Job::Chat, i)))),
        );
        if let Some(l) = tools_line {
            models = models.add(settings::item::builder(l).control(widget::Space::new().width(1)));
        }
        models = models.add(
            settings::item::builder(t("Quick actions (apps)"))
                .description(t("Shorten, translate, describe: the buttons in Writer, Photos, PDF and Player."))
                .control(widget::dropdown(&self.labels, sel(&self.cfg.use_.quick), |i| Msg::Ai(AiMsg::Pick(Job::Quick, i)))),
        );
        page = page.push(models);

        // Local servers.
        let mut local = settings::section().title(t("On this computer"));
        for (info, up) in &self.locals {
            let added = self.cfg.provider(info.id).is_some();
            let state = if *up { t("Running") } else { t("Not running") };
            let control: Element<'_, Msg> = if added { text::body(t("Added")).into() } else { btn(t("Add"), Kind::Ai, Some(Msg::Ai(AiMsg::Add(info.id)))) };
            local = local.add(settings::item::builder(info.name).description(format!("{state} · {}", host(info.url))).control(control));
        }
        page = page.push(local);
        page = page.push(self.local_section());

        // Coding agents.
        let mut coding = settings::section()
            .title(t("Coding agents"))
            .add(settings::item::builder(t("They run as you, with no sandbox.")).description(t("Iskra finds them and connects its desktop tools (iskra-agent mcp). It does not install them. Keys are never written into an agent's own config.")).control(widget::Space::new().width(1)));
        for a in AGENTS {
            coding = coding.add(self.agent_row(a));
        }
        coding = coding.add(settings::item::builder(t("Any other MCP client")).description(agents::MCP_COMMAND).control(widget::Space::new().width(1)));
        page = page.push(coding);

        // The one primary button.
        let save = btn(t("Save"), Kind::Primary, self.dirty.then_some(Msg::Ai(AiMsg::Save)));
        page.push(widget::container(save).width(Length::Fill).align_x(Alignment::End))
    }

    /// Iskra AI Plus: sign in with a code, the usage meter, manage, sign out. Optional, never required.
    fn plus_section(&self) -> Element<'_, Msg> {
        let none = || widget::Space::new().width(1);
        let mut s = settings::section().title(t("Iskra AI Plus")).add(
            settings::item::builder(t("An optional subscription: AI in every Iskra app without your own key."))
                .description(t("Never required: your own key and local models stay free. No ads and no tracking. Your text goes through the Iskra AI Plus service to its AI provider."))
                .control(none()),
        );
        if plus::signed_in() && self.cfg.provider(plus::ID).is_some() {
            let eu = self.plus_info.as_ref().map_or(String::new(), |i| format!(" · {}", if i.eu { t("European") } else { t("Not European") }));
            let mut buttons = widget::row::with_capacity(2).spacing(8);
            if let Some(url) = self.plus_info.as_ref().and_then(|i| i.portal_url.clone()) {
                buttons = buttons.push(btn(t("Manage subscription"), Kind::Ai, Some(Msg::Ai(AiMsg::PlusOpen(url)))));
            }
            buttons = buttons.push(btn(t("Sign out"), Kind::Outline, Some(Msg::Ai(AiMsg::PlusSignOut))));
            s = s.add(settings::item::builder(t("Signed in")).description(format!("{}{eu}", host(&self.plus_url))).control(buttons));
            s = match &self.plus_usage {
                Some(Ok(u)) => {
                    let frac = if u.tokens_limit == 0 { 0.0 } else { (u.tokens_used as f32 / u.tokens_limit as f32).clamp(0.0, 1.0) };
                    s.add(
                        settings::item::builder(format!("{}: {} / {}", t("Used this month"), u.tokens_used, u.tokens_limit))
                            .description(format!("{} {}", t("Resets on"), u.resets))
                            .control(widget::container(widget::progress_bar::determinate_linear(frac)).width(200)),
                    )
                }
                Some(Err(e)) => s.add(settings::item::builder(e.as_str()).control(none())),
                None => s,
            };
        } else if let Some(d) = &self.plus_device {
            s = s.add(
                settings::item::builder(format!("{} {}", t("Your code:"), d.code))
                    .description(t("A page opened in your browser. Check the code matches, enter your email, and open the link we send you."))
                    .control(widget::row::with_capacity(2).spacing(8).push(btn(t("Open the page again"), Kind::Ai, Some(Msg::Ai(AiMsg::PlusOpen(d.url.clone()))))).push(btn(t("Cancel"), Kind::Outline, Some(Msg::Ai(AiMsg::PlusCancel))))),
            );
        } else {
            let ready = !self.plus_url.trim().is_empty();
            s = s.add(
                settings::item::builder(t("Service address")).description(t("Where Iskra AI Plus runs (https://…/v1).")).control(
                    widget::text_input("https://…/v1", &self.plus_url).style(style::input(false)).on_input(|u| Msg::Ai(AiMsg::PlusUrl(u))).width(300),
                ),
            );
            s = s.add(settings::item::builder(t("Sign in")).description(t("You get a code. Nothing is sent until you press the button.")).control(btn(t("Sign in"), Kind::Ai, ready.then_some(Msg::Ai(AiMsg::PlusSignIn)))));
        }
        s.into()
    }

    /// One button: download the engine and a model, start it, send a test message.
    fn local_section(&self) -> Element<'_, Msg> {
        let l = &self.local;
        let none = || widget::Space::new().width(1);
        let mut s = settings::section().title(t("Local AI (this computer)")).add(
            settings::item::builder(t("Iskra downloads the engine (mistral.rs) and a model. After that your text stays on this computer."))
                .description(t("The download comes from GitHub and Hugging Face (US companies). Nothing is downloaded until you press the button."))
                .control(none()),
        );
        let (Ok(engine), Some(model)) = (l.hw.engine(), l.hw.models().get(l.model).copied()) else { return s.into() };
        let total = engine.size + model.size;
        if let Some(p) = &l.running {
            let done = p.done.load(Ordering::Relaxed).min(total);
            let state = if done == total { t("Checking and starting the engine (this can take a few minutes)").to_string() } else { format!("{} / {}", gb(done), gb(total)) };
            let cancel = btn(t("Cancel"), Kind::Outline, Some(Msg::Ai(AiMsg::LocalCancel)));
            s = s.add(settings::item::builder(state).control(widget::row::with_capacity(2).spacing(8).align_y(Alignment::Center).push(widget::container(widget::progress_bar::determinate_linear(done as f32 / total as f32)).width(200)).push(cancel)));
        } else if l.installed {
            s = s.add(settings::item::builder(t("Installed")).control(btn(t("Remove"), Kind::Danger, Some(Msg::Ai(AiMsg::LocalRemove)))));
        } else {
            let models = l.hw.models();
            if models.len() > 1 {
                let mut row = widget::row::with_capacity(models.len()).spacing(8);
                for (i, m) in models.iter().enumerate() {
                    let name = m.name.split("-Q4").next().unwrap_or(m.name);
                    row = row.push(btn(name, if i == l.model { Kind::Secondary } else { Kind::Outline }, Some(Msg::Ai(AiMsg::LocalModel(i)))));
                }
                s = s.add(settings::item::builder(t("Model")).control(row));
            }
            let sizes = format!("{} {} · {} {}", t("Download:"), gb(total), t("Free space:"), gb(l.free));
            s = s.add(
                settings::item::builder(model.name.split("-Q4").next().unwrap_or(model.name))
                    .description(sizes)
                    .control(btn(t("Download and set up"), Kind::Ai, Some(Msg::Ai(AiMsg::LocalSetup)))),
            );
        }
        s.into()
    }

    fn agent_row(&self, a: &'static AgentInfo) -> Element<'_, Msg> {
        let (found, connected) = self.agents.iter().find(|r| r.0 == a.id).map_or((false, false), |r| (r.1, r.2));
        if !found {
            return settings::item::builder(a.name).description(t("Not found")).control(widget::Space::new().width(1)).into();
        }
        let state = if connected { t("Found · connected") } else { t("Found · not connected") };
        let toggle = if connected { btn(t("Disconnect"), Kind::Outline, Some(Msg::Ai(AiMsg::Disconnect(a.id)))) } else { btn(t("Connect"), Kind::Ai, Some(Msg::Ai(AiMsg::Connect(a.id)))) };
        let use_key = self.use_key.get(a.id).copied().unwrap_or(false);
        let controls = widget::row::with_capacity(3)
            .spacing(8)
            .align_y(Alignment::Center)
            .push(widget::checkbox(use_key).on_toggle(move |on| Msg::Ai(AiMsg::UseKey(a.id, on))))
            .push(text::body(t("Use my Iskra key")))
            .push(toggle)
            .push(btn(t("Run"), Kind::Secondary, Some(Msg::Ai(AiMsg::RunAgent(a.id)))));
        settings::item::builder(a.name).description(state).control(controls).into()
    }

    fn provider_row<'a>(&'a self, p: &'a Provider) -> Element<'a, Msg> {
        let name = preset(&p.id).map_or(p.id.as_str(), |i| i.name);
        let local = p.is_local();
        if self.cfg.use_.eu_only && !p.eu_ok() {
            // Greyed out, with the reason: nothing here can be used while the switch is on.
            let dim = |s: String| text::body(s).class(cosmic::theme::Text::Color(style::TEXT_4));
            let remove = btn(t("Remove"), Kind::Danger, Some(Msg::Ai(AiMsg::Remove(p.id.clone()))));
            let head = widget::row::with_capacity(3).spacing(8).align_y(Alignment::Center).push(dim(name.to_string())).push(widget::Space::new().width(Length::Fill)).push(btn(t("Test"), Kind::Ai, None)).push(remove);
            let why = dim(format!("{} {}", t("Not available: European AI only is on, and this is not a European provider."), t("Turn the switch off to use it.")));
            return widget::container(Col::new().spacing(4).push(head).push(why)).padding([6, 0]).into();
        }
        let status = if local {
            match self.locals.iter().find(|(i, _)| i.id == p.id) {
                Some((_, true)) => t("Running").to_string(),
                Some((_, false)) => t("Not running").to_string(),
                None => t("This computer").to_string(),
            }
        } else if self.has_key(&p.id) && !self.typed.contains_key(&p.id) {
            t("A key is saved").to_string()
        } else if self.typed.get(&p.id).is_some_and(|k| !k.trim().is_empty()) {
            t("Key typed: press Save").to_string()
        } else {
            t("No key").to_string()
        };
        let mut desc = status;
        if !local {
            desc += &format!(" · {} {}", t("Sends data to:"), host(&p.url));
        }
        if let Some(r) = self.tested.get(&p.id) {
            desc += &match r {
                Ok(()) => format!(" · {}", t("Test passed")),
                Err(e) => format!(" · {e}"),
            };
        }
        if let Some(Err(e)) = self.models.get(&p.id).filter(|_| !local || self.locals.iter().any(|(i, up)| i.id == p.id && *up)) {
            desc += &format!(" · {e}");
        }
        let buttons = widget::row::with_capacity(2)
            .spacing(8)
            .push(btn(t("Test"), Kind::Ai, Some(Msg::Ai(AiMsg::Test(p.id.clone())))))
            .push(btn(t("Remove"), Kind::Danger, Some(Msg::Ai(AiMsg::Remove(p.id.clone())))));
        let mut col = Col::new().spacing(8).push(settings::item::builder(name).description(desc).control(buttons));
        if !local {
            let placeholder = if self.has_key(&p.id) { t("A key is saved. Paste a new one to replace it") } else { t("Paste the API key") };
            let id = p.id.clone();
            col = col.push(
                widget::text_input(placeholder, self.typed.get(&p.id).map_or("", String::as_str))
                    .password()
                    .style(style::input(false))
                    .on_input(move |k| Msg::Ai(AiMsg::Key(id.clone(), k)))
                    .width(Length::Fill),
            );
        }
        if matches!(self.models.get(&p.id), Some(Err(_)) | Some(Ok(_)) if self.models.get(&p.id).is_some_and(|r| r.as_ref().map_or(true, Vec::is_empty))) {
            let (id, id2) = (p.id.clone(), p.id.clone());
            col = col.push(
                widget::text_input(t("No model list: type a model id"), self.by_hand.get(&p.id).map_or("", String::as_str))
                    .style(style::input(false))
                    .on_input(move |m| Msg::Ai(AiMsg::ModelId(id.clone(), m)))
                    .on_submit(move |_| Msg::Ai(AiMsg::UseModelId(id2.clone())))
                    .width(Length::Fill),
            );
        }
        widget::container(col).padding([6, 0]).into()
    }
}

/// Which coding agents are installed, and which have Iskra's tools connected.
fn agent_states() -> Vec<(&'static str, bool, bool)> {
    AGENTS.iter().map(|a| {
        let found = agents::find(a).is_some();
        (a.id, found, found && agents::is_connected(a))
    }).collect()
}

/// A 44 px button in the Iskra kit.
fn btn<'a>(label: &'a str, k: Kind, msg: Option<Msg>) -> Element<'a, Msg> {
    button::custom(widget::container(text::body(label).size(style::FS_CONTROL)).center_y(Length::Fill))
        .padding([0, 16])
        .height(style::TARGET)
        .class(style::class(k, style::R_BUTTON))
        .on_press_maybe(msg)
        .into()
}

fn pl() -> bool {
    std::env::var("LANG").unwrap_or_default().starts_with("pl")
}

/// The text in the user's language (English is the key; $LANG starting "pl" gives Polish).
pub fn t(en: &'static str) -> &'static str {
    if !pl() {
        return en;
    }
    PL.iter().find(|(e, _)| *e == en).map_or(en, |(_, p)| p)
}

const PL: &[(&str, &str)] = &[
    ("AI", "AI"),
    ("Saved.", "Zapisano."),
    ("Cloud AI", "AI w chmurze"),
    ("Use cloud AI", "Używaj AI w chmurze"),
    ("Off: only models on this computer can be used, and every AI button says \"Local AI only\".", "Wyłączone: można używać tylko modeli na tym komputerze, a każdy przycisk AI pokazuje „Tylko lokalne AI”."),
    ("Providers", "Dostawcy"),
    ("No provider yet", "Nie ma jeszcze dostawcy"),
    ("AI is off until you add one below. Nothing is sent anywhere.", "AI jest wyłączone, dopóki nie dodasz dostawcy poniżej. Nic nie jest nigdzie wysyłane."),
    ("Add a provider", "Dodaj dostawcę"),
    ("Models", "Modele"),
    ("Assistant (Hub)", "Asystent (Hub)"),
    ("Answers in the Hub, with the desktop tools.", "Odpowiada w Hubie, z narzędziami pulpitu."),
    ("Quick actions (apps)", "Szybkie akcje (aplikacje)"),
    ("Shorten, translate, describe: the buttons in Writer, Photos, PDF and Player.", "Skracanie, tłumaczenie, opisywanie: przyciski w Writerze, Zdjęciach, PDF i Odtwarzaczu."),
    ("Can use tools: yes", "Obsługuje narzędzia: tak"),
    ("Can use tools: no (the assistant will answer without controlling the desktop)", "Obsługuje narzędzia: nie (asystent odpowie, nie sterując pulpitem)"),
    ("Can use tools: could not be checked", "Obsługuje narzędzia: nie udało się sprawdzić"),
    ("Can use tools: not checked yet. Pick the model again to check.", "Obsługuje narzędzia: jeszcze nie sprawdzono. Wybierz model ponownie, aby sprawdzić."),
    ("On this computer", "Na tym komputerze"),
    ("Running", "Działa"),
    ("Not running", "Nie działa"),
    ("Added", "Dodano"),
    ("Add", "Dodaj"),
    ("Save", "Zapisz"),
    ("checking free space", "sprawdzanie wolnego miejsca"),
    ("downloading the engine", "pobieranie silnika"),
    ("downloading the model", "pobieranie modelu"),
    ("unpacking", "rozpakowywanie"),
    ("starting the engine", "uruchamianie silnika"),
    ("the test message", "wiadomość testowa"),
    ("Local AI is ready.", "Lokalne AI jest gotowe."),
    ("Cancelled. What was downloaded is kept for next time.", "Anulowano. Pobrana część zostaje na następny raz."),
    ("Failed at:", "Nie udało się na etapie:"),
    ("Your AI settings were not changed.", "Ustawienia AI nie zostały zmienione."),
    ("Local AI removed.", "Usunięto lokalne AI."),
    ("Local AI (this computer)", "Lokalne AI (ten komputer)"),
    ("Iskra downloads the engine (mistral.rs) and a model. After that your text stays on this computer.", "Iskra pobierze silnik (mistral.rs) i model. Potem Twój tekst zostaje na tym komputerze."),
    ("The download comes from GitHub and Hugging Face (US companies). Nothing is downloaded until you press the button.", "Pliki pochodzą z GitHuba i Hugging Face (firmy z USA). Nic się nie pobiera, dopóki nie naciśniesz przycisku."),
    ("Checking and starting the engine (this can take a few minutes)", "Sprawdzanie i uruchamianie silnika (może potrwać kilka minut)"),
    ("Installed", "Zainstalowane"),
    ("Model", "Model"),
    ("Download:", "Do pobrania:"),
    ("Free space:", "Wolne miejsce:"),
    ("Download and set up", "Pobierz i skonfiguruj"),
    ("This computer", "Ten komputer"),
    ("this computer", "ten komputer"),
    ("A key is saved", "Klucz jest zapisany"),
    ("Key typed: press Save", "Klucz wpisany: naciśnij Zapisz"),
    ("No key", "Brak klucza"),
    ("Sends data to:", "Wysyła dane do:"),
    ("Test passed", "Test udany"),
    ("Test", "Testuj"),
    ("Remove", "Usuń"),
    ("A key is saved. Paste a new one to replace it", "Klucz jest zapisany. Wklej nowy, aby go zastąpić"),
    ("Paste the API key", "Wklej klucz API"),
    ("No model list: type a model id", "Brak listy modeli: wpisz identyfikator modelu"),
    ("European AI only (Mistral AI and models on this computer)", "Tylko europejskie AI (Mistral AI i modele na tym komputerze)"),
    ("A US company's EU region is not the same: the company is still under US law. Those regions are not offered here.", "Region UE amerykańskiej firmy to co innego: firma nadal podlega prawu USA. Takich regionów tu nie oferujemy."),
    ("Not available: European AI only is on, and this is not a European provider.", "Niedostępne: włączono tylko europejskie AI, a to nie jest europejski dostawca."),
    ("Turn the switch off to use it.", "Wyłącz przełącznik, aby go użyć."),
    ("Coding agents", "Agenci programistyczni"),
    ("They run as you, with no sandbox.", "Działają jako Ty, bez piaskownicy."),
    ("Iskra finds them and connects its desktop tools (iskra-agent mcp). It does not install them. Keys are never written into an agent's own config.", "Iskra je znajduje i łączy z nimi narzędzia pulpitu (iskra-agent mcp). Nie instaluje ich. Klucze nigdy nie trafiają do konfiguracji agenta."),
    ("Any other MCP client", "Inny klient MCP"),
    ("Not found", "Nie znaleziono"),
    ("Found · connected", "Znaleziono · połączony"),
    ("Found · not connected", "Znaleziono · niepołączony"),
    ("Connect", "Połącz"),
    ("Disconnect", "Rozłącz"),
    ("Run", "Uruchom"),
    ("Use my Iskra key", "Użyj mojego klucza Iskry"),
    ("Iskra AI Plus", "Iskra AI Plus"),
    ("An optional subscription: AI in every Iskra app without your own key.", "Opcjonalna subskrypcja: AI we wszystkich aplikacjach Iskry bez własnego klucza."),
    ("Never required: your own key and local models stay free. No ads and no tracking. Your text goes through the Iskra AI Plus service to its AI provider.", "Nigdy nie jest wymagana: własny klucz i modele lokalne pozostają darmowe. Bez reklam i śledzenia. Twój tekst trafia przez usługę Iskra AI Plus do jej dostawcy AI."),
    ("Only Iskra AI Plus so far", "Na razie tylko Iskra AI Plus"),
    ("Add your own key below, or a model on this computer, any time.", "Własny klucz lub model na tym komputerze możesz dodać poniżej w każdej chwili."),
    ("European", "Europejska"),
    ("Not European", "Nieeuropejska"),
    ("Manage subscription", "Zarządzaj subskrypcją"),
    ("Sign out", "Wyloguj"),
    ("Signed in", "Zalogowano"),
    ("Used this month", "Zużyto w tym miesiącu"),
    ("Resets on", "Odnawia się"),
    ("Your code:", "Twój kod:"),
    ("A page opened in your browser. Check the code matches, enter your email, and open the link we send you.", "W przeglądarce otworzyła się strona. Sprawdź, czy kod się zgadza, wpisz swój e-mail i otwórz link, który wyślemy."),
    ("Open the page again", "Otwórz stronę ponownie"),
    ("Cancel", "Anuluj"),
    ("Service address", "Adres usługi"),
    ("Where Iskra AI Plus runs (https://…/v1).", "Gdzie działa Iskra AI Plus (https://…/v1)."),
    ("Sign in", "Zaloguj"),
    ("You get a code. Nothing is sent until you press the button.", "Dostaniesz kod. Nic nie jest wysyłane, dopóki nie naciśniesz przycisku."),
    ("Signed in to Iskra AI Plus.", "Zalogowano do Iskra AI Plus."),
    ("Signed out of Iskra AI Plus.", "Wylogowano z Iskra AI Plus."),
];

#[cfg(test)]
mod tests {
    use super::*;
    use iskra_ai::providers::is_loopback;

    #[test]
    fn every_provider_name_is_data_not_code() {
        // Presets are the only place that names a provider.
        assert!(PROVIDERS.iter().all(|p| !p.name.is_empty()));
        assert!(is_loopback("http://127.0.0.1:11434/v1"));
    }

    #[test]
    fn polish_covers_the_page() {
        std::env::set_var("LANG", "pl_PL.UTF-8");
        for en in ["Cloud AI", "Providers", "Save", "Test", "Remove", "No key", "Running", "Manage subscription", "Sign out", "Used this month", "Service address", "Your code:", "Local AI (this computer)", "Download and set up", "Failed at:", "downloading the model"] {
            assert_ne!(t(en), en, "{en}");
        }
        std::env::remove_var("LANG");
    }
}
