//! Presenting. The audience gets a full-screen layer surface on the chosen output; the presenter
//! view (current and next slide, notes, timer, clock) is a second layer surface on another output.
//! The show's state and keys are in `crate::present` and tested without windows.
//!
//! Layer surfaces, not `window::set_mode(Fullscreen)`: iced's fullscreen takes the monitor the
//! window is on and cannot name an output. Both surfaces take the keyboard exclusively: the
//! compositor gives it to the one on the screen the pointer is on, so a clicker works from either.

use super::{App, Msg, rgba};
use crate::i18n::{tr, trf};
use crate::anim::{self, Eff, TKind, Trans};
use crate::present::{self, Act, Fps, Go, Show};
use crate::render::Opts;
use crate::style::{self, Kind};
use cosmic::app::Task;
use cosmic::cctk::sctk::output::OutputInfo;
use cosmic::cctk::sctk::reexports::client::protocol::wl_output::WlOutput;
use cosmic::iced::event::wayland::OutputEvent;
use cosmic::iced::platform_specific::runtime::wayland::layer_surface::{IcedOutput, SctkLayerSurfaceSettings};
use cosmic::iced::platform_specific::shell::commands::layer_surface::{Anchor, KeyboardInteractivity, Layer, destroy_layer_surface, get_layer_surface};
use cosmic::iced::widget::image::Handle;
use cosmic::iced::widget::{Column, Row, image, mouse_area, responsive, scrollable};
use cosmic::iced::{Alignment, Length};
use cosmic::iced::window::Id;
use cosmic::widget::{self, button};
use cosmic::{Action, Element};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Instant;
use std::time::{SystemTime, UNIX_EPOCH};

/// A screen the compositor told us about.
#[derive(Clone, Debug)]
pub struct Out {
    pub name: String,
    pub size: (i32, i32),
    pub wl: WlOutput,
    pub label: String,
}

fn label(name: &str, size: (i32, i32)) -> String {
    format!("{name}  ({}×{})", size.0, size.1)
}

pub struct Running {
    pub show: Show,
    pub audience: Id,
    pub presenter: Option<Id>,
    /// Rendered slides by (slide, click effects shown, pixel width), as pictures for the screen
    /// and as pixmaps for the transitions.
    imgs: RefCell<HashMap<(usize, usize, u32), Handle>>,
    pix: RefCell<HashMap<(usize, usize, u32), Rc<tiny_skia::Pixmap>>>,
    steps: Vec<Vec<anim::Step>>,
    trans: Vec<Option<Trans>>,
    play: Option<Play>,
    pub tz: String,
}

/// A transition or a fade-in that is running: from the state `a` to `b`, each (slide, effects shown).
struct Play {
    start: Instant,
    ms: u32,
    kind: TKind,
    a: (usize, usize),
    b: (usize, usize),
}

impl Running {
    pub fn playing(&self) -> bool {
        self.play.is_some()
    }

    /// Ends a transition that has run its time.
    pub fn tick(&mut self, now: Instant) {
        if self.play.as_ref().is_some_and(|p| now.duration_since(p.start).as_millis() as u32 >= p.ms) {
            self.play = None;
        }
    }

    /// The shapes a click effect has yet to show on slide `idx` with `step` effects in.
    fn hidden(&self, idx: usize, step: usize) -> Vec<u32> {
        self.steps[idx].iter().skip(step).flatten().map(|(id, _)| *id).collect()
    }
}

pub fn fps_wanted() -> bool {
    std::env::var_os("ISKRA_FPS").is_some_and(|v| v != "0" && !v.is_empty())
}

pub fn local_offset() -> String {
    std::process::Command::new("date").arg("+%z").output().ok().and_then(|o| String::from_utf8(o.stdout).ok()).map(|s| s.trim().to_string()).unwrap_or_else(|| "+0000".into())
}

/// The wayland output events, as app messages.
pub fn output_event(e: &cosmic::iced::Event) -> Option<Msg> {
    use cosmic::iced::event::{PlatformSpecific, wayland::Event as W};
    match e {
        cosmic::iced::Event::PlatformSpecific(PlatformSpecific::Wayland(W::Output(ev, wl))) => Some(Msg::Output(ev.clone(), wl.clone())),
        _ => None,
    }
}

impl App {
    pub(super) fn on_output(&mut self, ev: OutputEvent, wl: WlOutput) {
        match ev {
            OutputEvent::Removed => self.outputs.retain(|o| o.wl != wl),
            OutputEvent::Created(info) => self.upsert_output(info, wl),
            OutputEvent::InfoUpdate(info) => self.upsert_output(Some(info), wl),
        }
    }

    fn upsert_output(&mut self, info: Option<OutputInfo>, wl: WlOutput) {
        let name = info.as_ref().and_then(|i| i.name.clone()).unwrap_or_else(|| tr("Screen").to_string());
        let size = info.as_ref().and_then(|i| i.logical_size).unwrap_or((0, 0));
        match self.outputs.iter_mut().find(|o| o.wl == wl) {
            Some(o) => {
                o.label = label(&name, size);
                o.name = name;
                o.size = size;
            }
            None => self.outputs.push(Out { label: label(&name, size), name, size, wl }),
        }
    }

    /// The Present button: asks which screen when there are several.
    pub(super) fn present(&mut self) -> Task<Msg> {
        self.commit();
        if self.show.is_some() {
            return Task::none();
        }
        match self.outputs.len() {
            0 => {
                self.status = tr("No screen to present on.").to_string();
                Task::none()
            }
            1 => self.start_on(0),
            _ => {
                self.picking = true;
                Task::none()
            }
        }
    }

    pub(super) fn start_on(&mut self, i: usize) -> Task<Msg> {
        self.picking = false;
        let Some(aud) = self.outputs.get(i).cloned() else { return Task::none() };
        let other = self.outputs.iter().enumerate().find(|(k, _)| *k != i).map(|(_, o)| o.clone());
        let (audience, presenter) = (Id::unique(), other.as_ref().map(|_| Id::unique()));
        let mut tasks = vec![surface(audience, aud.wl, KeyboardInteractivity::Exclusive, "iskra-stage-show")];
        if let (Some(id), Some(o)) = (presenter, other) {
            tasks.push(surface(id, o.wl, KeyboardInteractivity::Exclusive, "iskra-stage-presenter"));
        }
        let steps: Vec<Vec<anim::Step>> = self.deck.slides.iter().map(|s| anim::read_steps(&s.root)).collect();
        let trans = self.deck.slides.iter().map(|s| anim::read_transition(&s.root)).collect();
        let counts = steps.iter().map(|s| s.len()).collect();
        self.show = Some(Running { show: Show::new(self.cur, counts), audience, presenter, imgs: RefCell::new(HashMap::new()), pix: RefCell::new(HashMap::new()), steps, trans, play: None, tz: local_offset() });
        Task::batch(tasks)
    }

    pub(super) fn stop_show(&mut self) -> Task<Msg> {
        let Some(r) = self.show.take() else { return Task::none() };
        self.go(r.show.idx);
        let mut t = vec![destroy_layer_surface::<Action<Msg>>(r.audience)];
        if let Some(p) = r.presenter {
            t.push(destroy_layer_surface(p));
        }
        Task::batch(t)
    }

    pub(super) fn show_act(&mut self, a: Act) -> Task<Msg> {
        let Some(r) = &mut self.show else { return Task::none() };
        let now = Instant::now();
        r.play = match r.show.apply(a) {
            Go::Over => return self.stop_show(),
            Go::Cut => None,
            Go::Reveal(n) => {
                let (idx, step) = (r.show.idx, r.show.step);
                r.steps[idx][n].iter().any(|(_, e)| *e == Eff::Fade).then_some(Play { start: now, ms: anim::FADE_MS, kind: TKind::Fade, a: (idx, step - 1), b: (idx, step) })
            }
            Go::Slide { from, to, play } => r.trans[to].filter(|_| play).map(|t| Play { start: now, ms: t.ms, kind: t.kind, a: (from, r.show.counts[from]), b: (to, 0) }),
        };
        Task::none()
    }

    pub(super) fn frame(&mut self, at: std::time::Instant) {
        if let Some(r) = &mut self.show {
            r.tick(Instant::now());
        }
        if let Some(l) = self.fps.as_mut().and_then(|f: &mut Fps| f.frame(at)) {
            eprintln!("{l}");
        }
    }

    pub(super) fn output_picker(&self) -> Element<'_, Msg> {
        let mut col = Column::new().spacing(8);
        for (i, o) in self.outputs.iter().enumerate() {
            col = col.push(style::chip(&o.label, Kind::Outline, Some(Msg::StartOn(i))));
        }
        widget::dialog().title(tr("Present on")).control(col).secondary_action(button::standard(tr("Cancel")).on_press(Msg::CloseDialog)).into()
    }

    fn fit(&self, size: cosmic::iced::Size) -> (f32, f32, u32) {
        let aspect = self.deck.size.0 as f32 / self.deck.size.1 as f32;
        let (aw, ah) = (size.width.max(8.), size.height.max(8.));
        let (w, h) = if aw / ah > aspect { (ah * aspect, ah) } else { (aw, aw / aspect) };
        (w, h, (w * self.core.scale_factor()).round().max(8.) as u32)
    }

    /// A slide in a state (effects shown), drawn once per size.
    fn pixmap(&self, r: &Running, idx: usize, step: usize, pw: u32) -> Rc<tiny_skia::Pixmap> {
        let hit = r.pix.borrow().get(&(idx, step, pw)).cloned();
        hit.unwrap_or_else(|| {
            let o = Opts { hidden: r.hidden(idx, step), ..Opts::default() };
            let pm = Rc::new(self.r.borrow_mut().slide(&self.deck, idx, pw, &o));
            let mut m = r.pix.borrow_mut();
            if m.len() > 8 {
                m.clear();
            }
            m.insert((idx, step, pw), pm.clone());
            pm
        })
    }

    /// A slide as an image fitted into `size` (logical px), rendered once per size and state.
    /// With `animate`, a running transition is drawn as its current frame.
    fn fitted<'a>(&'a self, r: &'a Running, idx: usize, step: usize, size: cosmic::iced::Size, animate: bool) -> Element<'a, Msg> {
        let (w, h, pw) = self.fit(size);
        let handle = match r.play.as_ref().filter(|_| animate) {
            Some(p) => {
                let t = anim::ease(p.start.elapsed().as_secs_f32() * 1000.0 / p.ms as f32);
                let f = anim::compose(&self.pixmap(r, p.a.0, p.a.1, pw), &self.pixmap(r, p.b.0, p.b.1, pw), p.kind, t);
                Handle::from_rgba(f.width(), f.height(), rgba(&f))
            }
            None => {
                let hit = r.imgs.borrow().get(&(idx, step, pw)).cloned();
                hit.unwrap_or_else(|| {
                    let pm = self.pixmap(r, idx, step, pw);
                    let h = Handle::from_rgba(pm.width(), pm.height(), rgba(&pm));
                    let mut m = r.imgs.borrow_mut();
                    if m.len() > 12 {
                        m.clear();
                    }
                    m.insert((idx, step, pw), h.clone());
                    h
                })
            }
        };
        image(handle).width(Length::Fixed(w)).height(Length::Fixed(h)).into()
    }

    pub(super) fn show_view(&self, id: Id) -> Element<'_, Msg> {
        let Some(r) = &self.show else { return widget::Space::new().into() };
        if Some(id) == r.presenter { self.presenter_view(r) } else { self.audience_view(r) }
    }

    fn audience_view<'a>(&'a self, r: &'a Running) -> Element<'a, Msg> {
        let black = |c: Element<'a, Msg>| widget::container(c).center(Length::Fill).class(style::surface(cosmic::iced::Color::BLACK, 0., None));
        if r.show.black {
            return mouse_area(black(widget::Space::new().into())).on_press(Msg::ShowAct(Act::Next)).into();
        }
        let (idx, step) = (r.show.idx, r.show.step);
        mouse_area(responsive(move |size| black(self.fitted(r, idx, step, size, true)).into())).on_press(Msg::ShowAct(Act::Next)).into()
    }

    fn presenter_view<'a>(&'a self, r: &'a Running) -> Element<'a, Msg> {
        let secs = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        let head = Row::new()
            .spacing(24)
            .align_y(Alignment::Center)
            .push(widget::text::title1(present::timer(r.show.started.elapsed())))
            .push(widget::text::title3(trf("Slide {} of {}", &[&(r.show.idx + 1).to_string(), &r.show.n.to_string()])))
            .push(widget::Space::new().width(Length::Fill))
            .push(widget::text::title1(present::clock(secs, &r.tz)));
        let (idx, step) = (r.show.idx, r.show.step);
        let cur = responsive(move |size| widget::container(self.fitted(r, idx, step, size, false)).center(Length::Fill).into());
        let next: Element<Msg> = match r.show.next() {
            Some(n) => responsive(move |size| widget::container(self.fitted(r, n, 0, size, false)).center(Length::Fill).into()).into(),
            None => widget::container(style::meta(tr("End of the presentation"))).center(Length::Fill).into(),
        };
        let notes = &self.deck.slides[idx].notes.text;
        let side = Column::new()
            .spacing(12)
            .width(Length::FillPortion(2))
            .push(style::heading(tr("Next")))
            .push(widget::container(next).height(Length::FillPortion(2)).width(Length::Fill).class(style::surface(style::BG, 8., Some(style::LINE))))
            .push(style::heading(tr("Notes")))
            .push(widget::container(scrollable(widget::text::body(if notes.is_empty() { tr("No notes for this slide.").to_string() } else { notes.clone() }).size(26.)).height(Length::Fill)).height(Length::FillPortion(3)).width(Length::Fill));
        let body = Row::new().spacing(24).height(Length::Fill).push(widget::container(cur).width(Length::FillPortion(3)).height(Length::Fill).class(style::surface(style::BG, 8., Some(style::LINE)))).push(side);
        widget::container(Column::new().spacing(16).padding(24).push(head).push(body)).width(Length::Fill).height(Length::Fill).class(style::surface(style::SURFACE_1, 0., None)).into()
    }
}

fn surface(id: Id, output: WlOutput, keys: KeyboardInteractivity, ns: &str) -> Task<Msg> {
    get_layer_surface::<Action<Msg>>(SctkLayerSurfaceSettings {
        id,
        layer: Layer::Overlay,
        keyboard_interactivity: keys,
        anchor: Anchor::TOP | Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT,
        output: IcedOutput::Output(output),
        namespace: ns.to_string(),
        size: Some((None, None)),
        exclusive_zone: -1,
        size_limits: cosmic::iced::Limits::NONE.min_height(1.0).min_width(1.0).max_width(16384.0).max_height(16384.0),
        ..Default::default()
    })
}
