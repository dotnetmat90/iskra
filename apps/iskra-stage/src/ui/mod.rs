//! The Stage window: a slide strip on the left, the canvas, a side panel for text and notes, and
//! a sorter view. All drawing goes through `render::Renderer`.

use crate::i18n::{tr, trf};
use crate::model::*;
use crate::render::{Opts, Renderer, handles};
use crate::style::{self, Kind};
use crate::{anim, io, ipc, themes};
use cosmic::app::{Core, Task};
use cosmic::iced::widget::{Column, Row, image, mouse_area, responsive, text_editor};
use cosmic::iced::{Alignment, Length, Point, Subscription};
use cosmic::widget::{self, button};
use cosmic::{Application, ApplicationExt, Element, executor};
use serde_json::json;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::PathBuf;

#[path = "../../../iskra-photos/src/chooser.rs"]
mod chooser;
mod present;
use chooser::{Chooser, Pick};
use present::{Out, Running};

macro_rules! icon {
    ($name:ident, $body:literal) => {
        const $name: &str = concat!(r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#000" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">"##, $body, "</svg>");
    };
}
icon!(PLAY, r#"<polygon points="6 3 20 12 6 21 6 3"/>"#);
icon!(SAVE, r#"<path d="M15.2 3a2 2 0 0 1 1.4.6l3.8 3.8a2 2 0 0 1 .6 1.4V19a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2z"/><path d="M17 21v-7a1 1 0 0 0-1-1H8a1 1 0 0 0-1 1v7"/><path d="M7 3v4a1 1 0 0 0 1 1h7"/>"#);
icon!(PDF, r#"<path d="M15 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V7z"/><path d="M14 2v4a2 2 0 0 0 2 2h4"/><path d="M12 18v-6"/><path d="m9 15 3 3 3-3"/>"#);
icon!(RECT, r#"<rect x="3" y="5" width="18" height="14" rx="1"/>"#);
icon!(ROUND, r#"<rect x="3" y="5" width="18" height="14" rx="5"/>"#);
icon!(ELLIPSE, r#"<ellipse cx="12" cy="12" rx="9" ry="7"/>"#);
icon!(LINE, r#"<path d="M4 19 20 5"/>"#);
icon!(ARROW, r#"<path d="M3 9h11V5l7 7-7 7v-4H3z"/>"#);
icon!(SORTER, r#"<rect x="3" y="3" width="7" height="7" rx="1"/><rect x="14" y="3" width="7" height="7" rx="1"/><rect x="3" y="14" width="7" height="7" rx="1"/><rect x="14" y="14" width="7" height="7" rx="1"/>"#);
icon!(SLIDE, r#"<rect x="3" y="5" width="18" height="14" rx="2"/>"#);
icon!(TEXTBOX, r#"<path d="M4 7V5h16v2"/><path d="M12 5v14"/><path d="M9 19h6"/>"#);

#[derive(Clone, Copy, PartialEq, Debug)]
enum View {
    Edit,
    Sorter,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Tool {
    Text,
    Shape(&'static str),
}

#[derive(Clone, Debug)]
enum Drag {
    Move { from: (f64, f64), orig: Xfrm, before: Option<Xfrm> },
    Resize { handle: usize, orig: Xfrm, before: Option<Xfrm> },
}

/// An edit still being typed: committed as one undo step.
enum Pending {
    Text { s: usize, i: usize, orig: Option<TextBody> },
    Notes { s: usize, orig: String },
}

/// What a range copied in Grid becomes.
#[derive(Clone, Copy, Debug)]
pub enum Paste {
    Table,
    Chart(crate::chart::CKind),
}

#[derive(Clone, Debug)]
pub enum Msg {
    New,
    NewDialog,
    NewTheme(usize),
    NewFrom(Option<usize>),
    ShowOpen,
    Save,
    ExportPdf,
    Present,
    StartOn(usize),
    ShowAct(crate::present::Act),
    Output(cosmic::iced::event::wayland::OutputEvent, cosmic::cctk::sctk::reexports::client::protocol::wl_output::WlOutput),
    Frame(std::time::Instant),
    Tick,
    Pick(Pick),
    Select(usize),
    AddSlide(usize),
    Dup,
    DelSlide,
    MoveSlide(isize),
    Undo,
    Redo,
    Arm(Tool),
    Pointer(Point),
    Press,
    Release,
    View(View),
    Size(Emu2),
    TextAction(text_editor::Action),
    NotesAction(text_editor::Action),
    DeleteShape,
    Z(bool),
    DraftAsk,
    DraftText(Option<String>),
    Drafted(Result<Vec<crate::draft::DraftSlide>, String>),
    Paste(Paste),
    Pasted(Paste, Option<String>),
    SetTrans(Option<anim::TKind>),
    SetEff(Option<anim::Eff>),
    SortPress(usize),
    SortEnter(usize),
    Key(cosmic::iced::keyboard::Key, cosmic::iced::keyboard::Modifiers),
    Agent(ipc::Req),
    CloseDialog,
}

pub struct App {
    core: Core,
    deck: Deck,
    path: Option<PathBuf>,
    r: RefCell<Renderer>,
    cur: usize,
    sel: Option<usize>,
    view: View,
    tool: Option<Tool>,
    drag: Option<Drag>,
    /// Logical pixels per EMU of the canvas as last drawn, and the last pointer position (px).
    k: Cell<f64>,
    ptr: (f64, f64),
    thumbs: RefCell<HashMap<String, (u64, u32, image::Handle)>>,
    canvas: RefCell<Option<((String, u64, usize, Vec<usize>, u32), image::Handle)>>,
    text: text_editor::Content,
    notes: text_editor::Content,
    pending: Option<Pending>,
    sort_from: Option<usize>,
    sort_to: Option<usize>,
    chooser: Option<Chooser>,
    status: String,
    outputs: Vec<Out>,
    show: Option<Running>,
    picking: bool,
    new_dlg: bool,
    drafting: bool,
    new_theme: usize,
    fps: Option<crate::present::Fps>,
}

pub fn run(arg: Option<PathBuf>) -> cosmic::iced::Result {
    cosmic::app::run::<App>(style::settings(1280., 800.), arg)
}

impl App {
    fn retitle(&mut self) -> Task<Msg> {
        let name = self.path.as_ref().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| tr("Untitled").into());
        let t = format!("{}{} — Iskra Stage", if self.deck.modified() { "• " } else { "" }, name);
        match self.core.main_window_id() {
            Some(id) => self.set_window_title(t, id),
            None => Task::none(),
        }
    }

    /// Where Save and Export go: beside the opened file, else ~/Documents/Untitled.
    /// ponytail: no Save As dialog yet (the kit has an open chooser only); ROADMAP §9.
    fn target(&self, ext: &str) -> PathBuf {
        match &self.path {
            Some(p) => p.with_extension(ext),
            None => {
                let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| "/tmp".into());
                let dir = home.join("Documents");
                let _ = std::fs::create_dir_all(&dir);
                dir.join(format!("{}.{ext}", tr("Untitled")))
            }
        }
    }

    fn page(&self) -> &Page {
        &self.deck.slides[self.cur]
    }

    /// Writes any text being typed into the deck as one undo step.
    fn commit(&mut self) {
        match self.pending.take() {
            Some(Pending::Text { s, i, orig }) => {
                let now = self.deck.slides.get(s).and_then(|p| p.shapes.get(i)).and_then(|sh| sh.text.clone());
                if let (Some(now), Some(sh)) = (now, self.deck.slides.get_mut(s).and_then(|p| p.shapes.get_mut(i))) {
                    sh.text = orig.clone();
                    self.deck.apply(Op::SetText { s, i, from: orig, to: Some(now) });
                }
            }
            Some(Pending::Notes { s, orig }) => {
                if let Some(p) = self.deck.slides.get_mut(s) {
                    let now = std::mem::replace(&mut p.notes.text, orig.clone());
                    self.deck.apply(Op::Notes { s, from: orig, to: now });
                }
            }
            None => {}
        }
    }

    /// The editors follow the selection and the slide.
    fn sync(&mut self) {
        let t = self.sel.and_then(|i| self.page().shapes.get(i)).and_then(|s| s.text.as_ref()).map(|t| t.plain()).unwrap_or_default();
        self.text = text_editor::Content::with_text(&t);
        self.notes = text_editor::Content::with_text(&self.page().notes.text);
    }

    /// A new deck's pages restart their revisions, so the pictures of the old one must go.
    fn forget_pictures(&mut self) {
        self.thumbs.borrow_mut().clear();
        *self.canvas.borrow_mut() = None;
    }

    fn go(&mut self, i: usize) {
        self.commit();
        self.cur = i.min(self.deck.slides.len() - 1);
        self.sel = None;
        self.drag = None;
        self.sync();
    }

    fn open(&mut self, p: PathBuf) -> Task<Msg> {
        match io::open(&p) {
            Ok(d) => {
                self.forget_pictures();
                self.deck = d;
                self.path = Some(p);
                self.status.clear();
                self.go(0);
            }
            Err(e) => self.status = trf("Could not open: {}", &[&e]),
        }
        self.retitle()
    }

    fn apply(&mut self, op: Op) {
        self.commit();
        self.deck.apply(op);
    }

    /// The shape (top-level index) under a point in EMU, topmost first.
    fn hit(&self, x: f64, y: f64) -> Option<usize> {
        let ctx = crate::layout::Ctx { deck: &self.deck, slide: self.page() };
        self.page().shapes.iter().enumerate().rev().find(|(_, s)| !s.is_locked() && ctx.xfrm(s).is_some_and(|b| b.contains(x, y))).map(|(i, _)| i)
    }

    fn xfrm_of(&self, i: usize) -> Option<Xfrm> {
        let ctx = crate::layout::Ctx { deck: &self.deck, slide: self.page() };
        self.page().shapes.get(i).and_then(|s| ctx.xfrm(s))
    }

    fn handle_at(&self, i: usize, px: (f64, f64)) -> Option<usize> {
        let x = self.xfrm_of(i)?;
        let k = self.k.get();
        let hs = handles((x.x as f64 * k) as f32, (x.y as f64 * k) as f32, (x.cx as f64 * k) as f32, (x.cy as f64 * k) as f32);
        hs.iter().position(|(hx, hy)| ((*hx as f64 - px.0).powi(2) + (*hy as f64 - px.1).powi(2)).sqrt() < 8.0)
    }

    fn insert(&mut self, tool: Tool, at: (f64, f64)) {
        let s = self.cur;
        let id = self.deck.fresh_id();
        let (w, h) = (self.deck.size.0, self.deck.size.1);
        let clamp = |v: f64, size: Emu, max: Emu| ((v as Emu) - size / 2).clamp(0, (max - size).max(0));
        let shape = match tool {
            Tool::Text => {
                let (cx, cy) = (4 * IN, IN * 3 / 4);
                text_box(id, clamp(at.0, cx, w), clamp(at.1, cy, h), cx, cy, "")
            }
            Tool::Shape(p) => {
                let (cx, cy) = if p == "line" { (2 * IN, 0) } else { (2 * IN, IN * 6 / 5) };
                preset(id, p, clamp(at.0, cx, w), clamp(at.1, cy, h), cx, cy)
            }
        };
        let i = self.deck.slides[s].shapes.len();
        self.apply(Op::Insert { s, i, shape: Box::new(shape) });
        self.sel = Some(i);
        self.sync();
    }

    fn state(&self) -> serde_json::Value {
        json!({
            "file": self.path.as_ref().map(|p| p.display().to_string()),
            "slide": self.cur + 1,
            "slides": self.deck.slides.len(),
            "size": if self.deck.size == STANDARD { "4:3" } else { "16:9" },
            "selected": self.sel.map(|i| self.page().shapes[i].name.clone()),
            "shapes": self.page().shapes.iter().map(|s| s.name.clone()).collect::<Vec<_>>(),
            "texts": self.page().shapes.iter().map(|s| s.text.as_ref().map(|t| t.plain())).collect::<Vec<_>>(),
            "titles": self.deck.slides.iter().map(|p| p.shapes.iter().find(|s| s.ph.is_some() && s.text.is_some()).and_then(|s| s.text.as_ref()).map(|t| t.plain()).unwrap_or_default()).collect::<Vec<_>>(),
            "view": if self.view == View::Sorter { "sorter" } else { "edit" },
            "unsaved_edits": self.deck.modified(),
        })
    }

    fn agent(&mut self, r: ipc::Req) -> Task<Msg> {
        match r.tool.as_str() {
            "stage_state" => r.reply(Ok(self.state())),
            "stage_open" => match r.str("path") {
                Some(p) => {
                    self.status.clear();
                    let t = self.open(ipc::expand(p));
                    r.reply(if self.status.is_empty() { Ok(self.state()) } else { Err(self.status.clone()) });
                    return t;
                }
                None => r.reply(Err("path is required".into())),
            },
            "stage_add_slide" => {
                let layout = match r.str("layout") {
                    Some(l) => l.parse::<usize>().unwrap_or_else(|_| crate::draft::layout_of(&json!(l))),
                    None => 1,
                };
                if layout >= self.deck.layouts.len() {
                    r.reply(Err(format!("layout must be 0 to {} (title, content, section, two content, picture with caption, blank)", self.deck.layouts.len() - 1)));
                } else {
                    let d = crate::draft::DraftSlide { layout, title: r.str("title").unwrap_or("").into(), bullets: r.str("body").unwrap_or("").lines().map(str::to_string).collect(), notes: r.str("notes").unwrap_or("").into() };
                    self.commit();
                    let p = crate::draft::page(&mut self.deck, &d);
                    let at = self.cur + 1;
                    self.deck.apply(Op::InsertSlide { i: at, slide: Box::new(p) });
                    self.go(at);
                    r.reply(Ok(self.state()));
                }
            }
            "stage_set_text" => {
                let (s, text) = (r.num("slide").map_or(self.cur, |n| (n as usize).saturating_sub(1)), r.str("text"));
                match (self.deck.slides.get(s), text) {
                    (None, _) => r.reply(Err(format!("slide must be 1 to {}", self.deck.slides.len()))),
                    (_, None) => r.reply(Err("text is required".into())),
                    (Some(p), Some(text)) => {
                        // The shape: its number in `shapes` (from stage_state), or its name; the first title by default.
                        let i = match (r.num("shape"), r.str("shape")) {
                            (Some(n), _) => Some(n as usize),
                            (_, Some(name)) => p.shapes.iter().position(|sh| sh.name == name),
                            _ => p.shapes.iter().position(|sh| sh.text.is_some() && sh.ph.is_some()),
                        };
                        match i.and_then(|i| p.shapes.get(i).map(|sh| (i, sh))) {
                            Some((i, sh)) if sh.text.is_some() && !p.readonly => {
                                let from = sh.text.clone();
                                let mut to = from.clone().unwrap_or_else(TextBody::empty);
                                to.set_plain(text);
                                self.commit();
                                self.deck.apply(Op::SetText { s, i, from, to: Some(to) });
                                self.go(s);
                                self.sel = Some(i);
                                self.sync();
                                r.reply(Ok(self.state()));
                            }
                            _ => r.reply(Err("no such text shape on that slide (see shapes in stage_state)".into())),
                        }
                    }
                }
            }
            "stage_export_pdf" => {
                self.commit();
                let to = r.str("path").map(ipc::expand).unwrap_or_else(|| self.target("pdf"));
                let title = to.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                match crate::pdf::export(&mut self.r.borrow_mut(), &self.deck, &title).and_then(|b| crate::io::write_atomic(&to, &b).map(|_| b.len())) {
                    Ok(n) => r.reply(Ok(json!({"path": to.display().to_string(), "bytes": n, "pages": self.deck.slides.len()}))),
                    Err(e) => r.reply(Err(e)),
                }
            }
            t => r.reply(Err(format!("unknown tool {t}"))),
        }
        Task::none()
    }

    fn thumb(&self, i: usize, w: u32) -> image::Handle {
        let p = &self.deck.slides[i];
        let mut c = self.thumbs.borrow_mut();
        if let Some((rev, tw, h)) = c.get(&p.part) {
            if *rev == p.rev && *tw == w {
                return h.clone();
            }
        }
        let pm = self.r.borrow_mut().slide(&self.deck, i, w, &Opts::default());
        let h = image::Handle::from_rgba(pm.width(), pm.height(), rgba(&pm));
        c.insert(p.part.clone(), (p.rev, w, h.clone()));
        h
    }
}

/// Straight RGBA from a premultiplied pixmap.
pub(crate) fn rgba(pm: &tiny_skia::Pixmap) -> Vec<u8> {
    let mut v = pm.data().to_vec();
    for px in v.chunks_exact_mut(4) {
        let a = px[3] as u32;
        if a > 0 && a < 255 {
            for c in &mut px[..3] {
                *c = ((*c as u32 * 255 + a / 2) / a).min(255) as u8;
            }
        }
    }
    v
}

impl Application for App {
    type Executor = executor::Default;
    type Flags = Option<PathBuf>;
    type Message = Msg;
    const APP_ID: &'static str = "org.iskra.Stage";

    fn core(&self) -> &Core {
        &self.core
    }
    fn core_mut(&mut self) -> &mut Core {
        &mut self.core
    }

    fn init(core: Core, arg: Option<PathBuf>) -> (Self, Task<Msg>) {
        let mut app = App {
            core,
            deck: Deck::blank(),
            path: None,
            r: RefCell::new(Renderer::new()),
            cur: 0,
            sel: None,
            view: View::Edit,
            tool: None,
            drag: None,
            k: Cell::new(1.0),
            ptr: (0.0, 0.0),
            thumbs: RefCell::new(HashMap::new()),
            canvas: RefCell::new(None),
            text: text_editor::Content::new(),
            notes: text_editor::Content::new(),
            pending: None,
            sort_from: None,
            sort_to: None,
            chooser: None,
            outputs: Vec::new(),
            show: None,
            picking: false,
            new_dlg: false,
            drafting: false,
            new_theme: 0,
            fps: present::fps_wanted().then(Default::default),
            status: String::new(),
        };
        let t = match arg {
            Some(p) => app.open(p),
            None => app.retitle(),
        };
        (app, t)
    }

    fn view_window(&self, id: cosmic::iced::window::Id) -> Element<'_, Msg> {
        self.show_view(id)
    }

    fn dialog(&self) -> Option<Element<'_, Msg>> {
        if self.new_dlg {
            return Some(self.new_dialog());
        }
        if self.picking {
            return Some(self.output_picker());
        }
        self.chooser.as_ref().map(|c| c.view(tr("Open a presentation"), Msg::Pick))
    }

    fn on_escape(&mut self) -> Task<Msg> {
        if self.show.is_some() {
            return self.stop_show();
        }
        if self.new_dlg {
            self.new_dlg = false;
        } else if self.picking {
            self.picking = false;
        } else if self.chooser.is_some() {
            self.chooser = None;
        } else if self.tool.is_some() {
            self.tool = None;
        } else if self.sel.is_some() {
            self.commit();
            self.sel = None;
            self.sync();
        }
        Task::none()
    }

    fn subscription(&self) -> Subscription<Msg> {
        use cosmic::iced::event::{self, Event, Status};
        use cosmic::iced::keyboard::Event as K;
        use cosmic::iced::mouse;
        let mut subs = vec![
            ipc::serve("iskra-stage").map(Msg::Agent),
            event::listen_with(|e, status, _| if let Some(m) = present::output_event(&e) { return Some(m) } else { match e {
                Event::Keyboard(K::KeyPressed { key, modifiers, .. }) if status == Status::Ignored => Some(Msg::Key(key, modifiers)),
                Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => Some(Msg::Release),
                _ => None,
            } }),
        ];
        if self.show.is_some() {
            subs.push(cosmic::iced::time::every(std::time::Duration::from_secs(1)).map(|_| Msg::Tick));
            if self.fps.is_some() || self.show.as_ref().is_some_and(|r| r.playing()) {
                subs.push(cosmic::iced::window::frames().map(|(_, at)| Msg::Frame(at)));
            }
        }
        Subscription::batch(subs)
    }

    fn update(&mut self, msg: Msg) -> Task<Msg> {
        match msg {
            Msg::Agent(r) => return self.agent(r),
            Msg::New => {
                self.commit();
                self.forget_pictures();
                self.deck = Deck::blank();
                self.path = None;
                self.go(0);
                return self.retitle();
            }
            Msg::DraftAsk => {
                if !self.drafting {
                    return cosmic::iced::clipboard::read().map(|t| cosmic::Action::App(Msg::DraftText(t)));
                }
            }
            Msg::DraftText(t) => {
                self.commit();
                let src = t.filter(|t| !t.trim().is_empty()).unwrap_or_else(|| crate::draft::outline(&self.deck));
                if src.trim().is_empty() {
                    self.status = tr("There is no text to make slides from.").to_string();
                    return Task::none();
                }
                self.drafting = true;
                self.status = tr("Asking the AI…").to_string();
                return cosmic::task::future(async move { Msg::Drafted(ipc::blocking(move || crate::draft::run(&src, |p, t| crate::ai::ask(p, Some(t), &[], true))).await) });
            }
            Msg::Drafted(r) => {
                self.drafting = false;
                match r {
                    Ok(drafts) => {
                        self.commit();
                        let mut at = self.cur + 1;
                        for d in &drafts {
                            let p = crate::draft::page(&mut self.deck, d);
                            self.deck.apply(Op::InsertSlide { i: at, slide: Box::new(p) });
                            at += 1;
                        }
                        self.go(self.cur + 1);
                        self.status = trf("{} slides added.", &[&drafts.len().to_string()]);
                    }
                    Err(e) => self.status = if e == crate::ai::NO_KEY { tr("Add your AI key in Settings › AI").to_string() } else { e },
                }
            }
            Msg::Paste(k) => return cosmic::iced::clipboard::read().map(move |t| cosmic::Action::App(Msg::Pasted(k, t))),
            Msg::Pasted(k, t) => {
                let cells = crate::chart::rows(&t.unwrap_or_default());
                let s = self.cur;
                if self.page().readonly {
                    return Task::none();
                }
                let shape = match k {
                    Paste::Table if !cells.is_empty() => {
                        let cells: Vec<Vec<String>> = cells.into_iter().take(20).map(|r| r.into_iter().take(8).collect()).collect();
                        Some(self.deck.table_shape(&cells))
                    }
                    Paste::Chart(kind) => crate::chart::from_rows(&cells, kind).map(|c| self.deck.chart_shape(s, c)),
                    Paste::Table => None,
                };
                match shape {
                    Some(shape) => {
                        let i = self.page().shapes.len();
                        self.apply(Op::Insert { s, i, shape: Box::new(shape) });
                        self.sel = Some(i);
                        self.status.clear();
                        self.sync();
                    }
                    None => self.status = tr("Nothing to insert: copy a range with numbers in Grid first.").to_string(),
                }
            }
            Msg::SetTrans(k) => {
                let s = self.cur;
                if !self.page().readonly {
                    let from = anim::extras(&self.page().root);
                    let to = anim::with_transition(&self.page().root, k.map(|kind| anim::Trans { kind, ms: 750 }));
                    self.apply(Op::Extras { s, from, to });
                }
            }
            Msg::SetEff(e) => {
                let Some(id) = self.sel.and_then(|i| self.page().shapes.get(i)).map(|s| s.id) else { return Task::none() };
                let s = self.cur;
                let mut steps = anim::read_steps(&self.page().root);
                for st in steps.iter_mut() {
                    st.retain(|(i, _)| *i != id);
                }
                steps.retain(|st| !st.is_empty());
                if let Some(e) = e {
                    steps.push(vec![(id, e)]);
                }
                let from = anim::extras(&self.page().root);
                let to = anim::with_steps(&self.page().root, &steps);
                self.apply(Op::Extras { s, from, to });
            }
            Msg::NewDialog => {
                self.commit();
                self.new_dlg = true;
            }
            Msg::NewTheme(t) => self.new_theme = t.min(themes::THEME_COUNT - 1),
            Msg::NewFrom(t) => {
                self.new_dlg = false;
                self.forget_pictures();
                self.deck = match t.and_then(|i| crate::templates::TEMPLATES.get(i)) {
                    Some(t) => t.deck(),
                    None => Deck::new(self.new_theme),
                };
                self.path = None;
                self.go(0);
                return self.retitle();
            }
            Msg::ShowOpen => {
                let dir = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| "/".into());
                self.chooser = Some(Chooser::new(dir, &["pptx", "pptm", "potx", "ppsx"]));
            }
            Msg::Pick(p) => {
                if let Some(c) = &mut self.chooser {
                    if let Some(done) = c.update(p) {
                        self.chooser = None;
                        if let Some(f) = done {
                            return self.open(f);
                        }
                    }
                }
            }
            Msg::CloseDialog => {
                self.new_dlg = false;
                self.chooser = None;
                self.picking = false;
            }
            Msg::Present => return self.present(),
            Msg::StartOn(i) => return self.start_on(i),
            Msg::ShowAct(a) => return self.show_act(a),
            Msg::Output(e, wl) => self.on_output(e, wl),
            Msg::Frame(at) => self.frame(at),
            Msg::Tick => {}
            Msg::Save => {
                self.commit();
                let to = self.target("pptx");
                match crate::io::save(&self.deck, &to) {
                    Ok(()) => {
                        self.deck.mark_saved();
                        self.status = trf("Saved {}", &[&to.display().to_string()]);
                        self.path = Some(to);
                    }
                    Err(e) => self.status = trf("Could not save: {}", &[&e]),
                }
                return self.retitle();
            }
            Msg::ExportPdf => {
                self.commit();
                let to = self.target("pdf");
                let title = to.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                let r = crate::pdf::export(&mut self.r.borrow_mut(), &self.deck, &title).and_then(|b| crate::io::write_atomic(&to, &b));
                self.status = match r {
                    Ok(()) => trf("Exported {}", &[&to.display().to_string()]),
                    Err(e) => trf("Could not export: {}", &[&e]),
                };
            }
            Msg::Select(i) => self.go(i),
            Msg::AddSlide(layout) => {
                self.commit();
                let s = self.deck.new_slide(layout);
                let at = self.cur + 1;
                self.deck.apply(Op::InsertSlide { i: at, slide: Box::new(s) });
                self.go(at);
            }
            Msg::Dup => {
                self.commit();
                let mut s = self.page().clone();
                let n = self.deck.next_slide_n();
                s.part = format!("ppt/slides/slide{n}.xml");
                s.sld_id = self.deck.slides.iter().map(|p| p.sld_id).max().unwrap_or(255) + 1;
                s.rid = format!("rIdStage{n}");
                s.notes = Notes::default();
                s.orig = None;
                s.dirty = true;
                s.rev = 1;
                s.rels.retain(|r| r.typ != "notesSlide");
                s.rels_dirty = true;
                let at = self.cur + 1;
                self.deck.apply(Op::InsertSlide { i: at, slide: Box::new(s) });
                self.go(at);
            }
            Msg::DelSlide => {
                self.commit();
                let i = self.cur;
                let s = self.page().clone();
                if self.deck.apply(Op::RemoveSlide { i, slide: Box::new(s) }) {
                    self.go(i.min(self.deck.slides.len() - 1));
                }
            }
            Msg::MoveSlide(d) => {
                let to = self.cur as isize + d;
                if to >= 0 && (to as usize) < self.deck.slides.len() {
                    self.apply(Op::MoveSlide { from: self.cur, to: to as usize });
                    self.cur = to as usize;
                }
            }
            Msg::Undo => {
                self.commit();
                self.deck.undo();
                self.cur = self.cur.min(self.deck.slides.len() - 1);
                self.sel = self.sel.filter(|i| *i < self.page().shapes.len());
                self.sync();
            }
            Msg::Redo => {
                self.commit();
                self.deck.redo();
                self.cur = self.cur.min(self.deck.slides.len() - 1);
                self.sel = self.sel.filter(|i| *i < self.page().shapes.len());
                self.sync();
            }
            Msg::Arm(t) => self.tool = if self.tool == Some(t) { None } else { Some(t) },
            Msg::Pointer(p) => {
                self.ptr = (p.x as f64, p.y as f64);
                let k = self.k.get();
                match self.drag.clone() {
                    Some(Drag::Move { from, orig, .. }) => {
                        if let Some(i) = self.sel {
                            let (dx, dy) = ((self.ptr.0 - from.0) / k, (self.ptr.1 - from.1) / k);
                            let mut x = orig;
                            x.x += dx.round() as Emu;
                            x.y += dy.round() as Emu;
                            self.deck.slides[self.cur].shapes[i].xfrm = Some(x);
                            self.deck.slides[self.cur].touch();
                        }
                    }
                    Some(Drag::Resize { handle, orig, .. }) => {
                        if let Some(i) = self.sel {
                            let (px, py) = ((self.ptr.0 / k).round() as Emu, (self.ptr.1 / k).round() as Emu);
                            let (mut l, mut t, mut r, mut b) = (orig.x, orig.y, orig.x + orig.cx, orig.y + orig.cy);
                            // Handles run clockwise from the top left (see render::handles).
                            if matches!(handle, 0 | 6 | 7) {
                                l = px;
                            }
                            if matches!(handle, 2 | 3 | 4) {
                                r = px;
                            }
                            if matches!(handle, 0..=2) {
                                t = py;
                            }
                            if matches!(handle, 4..=6) {
                                b = py;
                            }
                            let x = Xfrm { x: l.min(r), y: t.min(b), cx: (r - l).abs().max(IN / 20), cy: (b - t).abs().max(IN / 20), ..orig };
                            self.deck.slides[self.cur].shapes[i].xfrm = Some(x);
                            self.deck.slides[self.cur].touch();
                        }
                    }
                    None => {}
                }
            }
            Msg::Press => {
                if self.page().readonly {
                    return Task::none();
                }
                let k = self.k.get();
                if let Some(t) = self.tool.take() {
                    self.insert(t, (self.ptr.0 / k, self.ptr.1 / k));
                    return self.retitle();
                }
                if let Some(i) = self.sel {
                    if let (Some(h), Some(orig)) = (self.handle_at(i, self.ptr), self.xfrm_of(i)) {
                        self.commit();
                        let before = self.page().shapes[i].xfrm;
                        self.drag = Some(Drag::Resize { handle: h, orig, before });
                        return Task::none();
                    }
                }
                let hit = self.hit(self.ptr.0 / k, self.ptr.1 / k);
                if hit != self.sel {
                    self.commit();
                    self.sel = hit;
                    self.sync();
                }
                if let Some(i) = hit {
                    if let Some(orig) = self.xfrm_of(i) {
                        // A placeholder without its own position gets the inherited one on the first drag.
                        let before = self.page().shapes[i].xfrm;
                        self.drag = Some(Drag::Move { from: self.ptr, orig, before });
                    }
                }
            }
            Msg::Release => {
                if let (Some(d), Some(i)) = (self.drag.take(), self.sel) {
                    let (Drag::Move { before, .. } | Drag::Resize { before, .. }) = d;
                    let cur = self.page().shapes[i].xfrm;
                    if cur != before {
                        // The drag moved the shape live; undo goes back to where it was (None: inherited).
                        self.deck.slides[self.cur].shapes[i].xfrm = before;
                        self.deck.apply(Op::SetXfrm { s: self.cur, i, from: before, to: cur });
                    }
                    return self.retitle();
                }
                if let Some(from) = self.sort_from.take() {
                    if let Some(to) = self.sort_to.take().filter(|t| *t != from) {
                        self.apply(Op::MoveSlide { from, to });
                        self.cur = to;
                        return self.retitle();
                    }
                }
                self.sort_to = None;
            }
            Msg::View(v) => {
                self.commit();
                self.view = v;
                self.tool = None;
            }
            Msg::Size(sz) => {
                if self.deck.size != sz {
                    self.apply(Op::Size { from: self.deck.size, to: sz });
                    self.status = tr("Slide size changed").into();
                    return self.retitle();
                }
            }
            Msg::TextAction(a) => {
                let edit = a.is_edit();
                if let (Some(i), false) = (self.sel, self.page().readonly) {
                    if edit && self.pending.is_none() {
                        self.pending = Some(Pending::Text { s: self.cur, i, orig: self.page().shapes[i].text.clone() });
                    }
                    self.text.perform(a);
                    if edit {
                        let s = self.text.text();
                        let s = s.strip_suffix('\n').unwrap_or(&s).to_string();
                        let cur = self.cur;
                        if let Some(t) = self.deck.slides[cur].shapes[i].text.as_mut() {
                            t.set_plain(&s);
                        }
                        self.deck.slides[cur].touch();
                    }
                }
            }
            Msg::NotesAction(a) => {
                let edit = a.is_edit();
                if !self.page().readonly {
                    if edit && !matches!(self.pending, Some(Pending::Notes { .. })) {
                        self.commit();
                        self.pending = Some(Pending::Notes { s: self.cur, orig: self.page().notes.text.clone() });
                    }
                    self.notes.perform(a);
                    if edit {
                        let s = self.notes.text();
                        let s = s.strip_suffix('\n').unwrap_or(&s).to_string();
                        let cur = self.cur;
                        self.deck.slides[cur].notes.text = s;
                        self.deck.slides[cur].dirty = true;
                    }
                }
            }
            Msg::DeleteShape => {
                if let Some(i) = self.sel.take() {
                    self.commit();
                    let shape = self.page().shapes[i].clone();
                    self.apply(Op::Remove { s: self.cur, i, shape: Box::new(shape) });
                    self.sync();
                    return self.retitle();
                }
            }
            Msg::Z(front) => {
                if let Some(i) = self.sel {
                    let to = if front { self.page().shapes.len() - 1 } else { 0 };
                    if to != i {
                        self.apply(Op::Z { s: self.cur, from: i, to });
                        self.sel = Some(to);
                    }
                }
            }
            Msg::SortPress(i) => {
                self.commit();
                self.cur = i;
                self.sort_from = Some(i);
                self.sort_to = None;
            }
            Msg::SortEnter(i) => {
                if self.sort_from.is_some() {
                    self.sort_to = Some(i);
                }
            }
            Msg::Key(key, m) => {
                if self.show.is_some() {
                    return match crate::present::act(&key) {
                        Some(a) => self.show_act(a),
                        None => Task::none(),
                    };
                }
                use cosmic::iced::keyboard::Key;
                use cosmic::iced::keyboard::key::Named;
                let ctrl = m.control();
                match key.as_ref() {
                    Key::Character("z") if ctrl && m.shift() => return self.update(Msg::Redo),
                    Key::Character("z") if ctrl => return self.update(Msg::Undo),
                    Key::Character("y") if ctrl => return self.update(Msg::Redo),
                    Key::Character("o") if ctrl => return self.update(Msg::ShowOpen),
                    Key::Character("s") if ctrl => return self.update(Msg::Save),
                    Key::Named(Named::F5) => return self.update(Msg::Present),
                    Key::Character("n") if ctrl => return self.update(Msg::NewDialog),
                    Key::Named(Named::Delete) if self.sel.is_some() => return self.update(Msg::DeleteShape),
                    Key::Named(Named::PageDown) | Key::Named(Named::ArrowDown) if self.sel.is_none() => self.go(self.cur + 1),
                    Key::Named(Named::PageUp) | Key::Named(Named::ArrowUp) if self.sel.is_none() => self.go(self.cur.saturating_sub(1)),
                    Key::Named(n @ (Named::ArrowLeft | Named::ArrowRight | Named::ArrowUp | Named::ArrowDown)) => {
                        if let (Some(i), Some(x)) = (self.sel, self.sel.and_then(|i| self.xfrm_of(i))) {
                            let step = if m.shift() { IN } else { IN / 10 };
                            let mut y = x;
                            match n {
                                Named::ArrowLeft => y.x -= step,
                                Named::ArrowRight => y.x += step,
                                Named::ArrowUp => y.y -= step,
                                _ => y.y += step,
                            }
                            self.apply(Op::SetXfrm { s: self.cur, i, from: self.page().shapes[i].xfrm, to: Some(y) });
                        }
                    }
                    _ => {}
                }
            }
        }
        Task::none()
    }

    fn view(&self) -> Element<'_, Msg> {
        let can = !self.page().readonly;
        let tool = |t: Tool| if self.tool == Some(t) { Kind::On } else { Kind::Quiet };
        let edit = self.view == View::Edit;
        let tools = vec![
            style::tool(style::PLUS, tr("New"), "Ctrl+N", Kind::Quiet, Some(Msg::NewDialog)),
            style::tool(style::FOLDER, tr("Open"), "Ctrl+O", Kind::Quiet, Some(Msg::ShowOpen)),
            style::tool(SAVE, "", tr("Save"), Kind::Quiet, Some(Msg::Save)),
            style::tool(PDF, "", tr("Export PDF"), Kind::Quiet, Some(Msg::ExportPdf)),
            style::tool(PLAY, tr("Present"), "F5", Kind::Quiet, Some(Msg::Present)),
            style::tool(style::UNDO, "", tr("Undo"), Kind::Quiet, self.deck.can_undo().then_some(Msg::Undo)),
            style::tool(style::REDO, "", tr("Redo"), Kind::Quiet, self.deck.can_redo().then_some(Msg::Redo)),
            vsep(),
            style::tool(style::PLUS, tr("Add slide"), "", Kind::Quiet, Some(Msg::AddSlide(1.min(self.deck.layouts.len().saturating_sub(1))))),
            style::tool(style::COPY, "", tr("Duplicate slide"), Kind::Quiet, can.then_some(Msg::Dup)),
            style::tool(style::TRASH, "", tr("Delete slide"), Kind::Quiet, (self.deck.slides.len() > 1).then_some(Msg::DelSlide)),
            vsep(),
            style::tool(TEXTBOX, "", tr("Text box"), tool(Tool::Text), (can && edit).then_some(Msg::Arm(Tool::Text))),
            style::tool(RECT, "", tr("Rectangle"), tool(Tool::Shape("rect")), (can && edit).then_some(Msg::Arm(Tool::Shape("rect")))),
            style::tool(ROUND, "", tr("Rounded rectangle"), tool(Tool::Shape("roundRect")), (can && edit).then_some(Msg::Arm(Tool::Shape("roundRect")))),
            style::tool(ELLIPSE, "", tr("Ellipse"), tool(Tool::Shape("ellipse")), (can && edit).then_some(Msg::Arm(Tool::Shape("ellipse")))),
            style::tool(LINE, "", tr("Line"), tool(Tool::Shape("line")), (can && edit).then_some(Msg::Arm(Tool::Shape("line")))),
            style::tool(ARROW, "", tr("Arrow"), tool(Tool::Shape("rightArrow")), (can && edit).then_some(Msg::Arm(Tool::Shape("rightArrow")))),
            style::fill(),
            style::tool(SLIDE, "16:9", tr("Widescreen 16:9"), if self.deck.size == STANDARD { Kind::Quiet } else { Kind::On }, Some(Msg::Size(WIDE))),
            style::tool(SLIDE, "4:3", tr("Standard 4:3"), if self.deck.size == STANDARD { Kind::On } else { Kind::Quiet }, Some(Msg::Size(STANDARD))),
            vsep(),
            style::tool(SLIDE, "", tr("Edit"), if edit { Kind::On } else { Kind::Quiet }, Some(Msg::View(View::Edit))),
            style::tool(SORTER, "", tr("Sorter"), if edit { Kind::Quiet } else { Kind::On }, Some(Msg::View(View::Sorter))),
        ];

        let body: Element<Msg> = if edit {
            Row::new().push(self.strip()).push(style::hairline(true)).push(self.canvas()).push(style::hairline(true)).push(self.side()).into()
        } else {
            self.sorter()
        };
        let state = format!(
            "{}  ·  {}{}",
            trf("Slide {} of {}", &[&(self.cur + 1).to_string(), &self.deck.slides.len().to_string()]),
            if self.deck.size == STANDARD { "4:3" } else { "16:9" },
            if self.deck.modified() { format!("  ·  {}", tr("edits not saved")) } else { String::new() }
        );
        let status = widget::container(Row::new().push(style::meta(if self.status.is_empty() { state } else { self.status.clone() })).padding([6, 16])).width(Length::Fill).class(style::surface(style::SURFACE_1, 0., None));
        Column::new().push(style::toolbar(tools)).push(widget::container(body).height(Length::Fill).width(Length::Fill)).push(style::hairline(false)).push(status).into()
    }
}

/// A divider between toolbar groups. The kit's vertical hairline fills the height, which would
/// stretch the toolbar row to the whole window.
fn vsep<'a>() -> Element<'a, Msg> {
    widget::container(widget::Space::new()).width(1).height(Length::Fixed(24.)).class(style::surface(style::LINE, 0., None)).into()
}

impl App {
    fn new_dialog(&self) -> Element<'_, Msg> {
        let mut themes_row = Row::new().spacing(8);
        for (i, l) in themes::THEME_LABELS.iter().enumerate() {
            themes_row = themes_row.push(style::chip(tr(*l), if i == self.new_theme { Kind::On } else { Kind::Outline }, Some(Msg::NewTheme(i))));
        }
        let mut starts = Row::new().spacing(8);
        let mut col = Column::new().spacing(8);
        starts = starts.push(style::chip(tr("Empty"), Kind::Outline, Some(Msg::NewFrom(None))));
        for (i, t) in crate::templates::TEMPLATES.iter().enumerate() {
            if i % 3 == 2 {
                col = col.push(std::mem::replace(&mut starts, Row::new().spacing(8)));
            }
            starts = starts.push(style::chip(tr(t.name), Kind::Outline, Some(Msg::NewFrom(Some(i)))));
        }
        col = col.push(starts);
        let body = Column::new().spacing(12).push(style::heading(tr("Theme of an empty presentation"))).push(themes_row).push(style::heading(tr("Start from"))).push(col);
        widget::dialog().title(tr("New presentation")).control(body).secondary_action(button::standard(tr("Cancel")).on_press(Msg::CloseDialog)).into()
    }

    fn strip(&self) -> Element<'_, Msg> {
        let mut col = Column::new().spacing(8).padding(12).width(Length::Fixed(196.));
        for i in 0..self.deck.slides.len() {
            let on = i == self.cur;
            let h = self.thumb(i, (172. * self.core.scale_factor()) as u32);
            let thumb = widget::container(image(h).width(Length::Fixed(172.)).height(Length::Shrink)).padding(2).class(style::surface(if on { style::EMBER } else { style::LINE }, 8., None));
            let n = style::meta(format!("{}", i + 1));
            col = col.push(button::custom(Row::new().spacing(8).align_y(Alignment::Start).push(widget::container(n).width(Length::Fixed(14.))).push(thumb)).padding(4).class(style::class(if on { Kind::Selected } else { Kind::Row }, style::R_SMALL)).on_press(Msg::Select(i)));
        }
        widget::container(widget::scrollable(col)).width(Length::Fixed(196.)).height(Length::Fill).class(style::surface(style::SURFACE_1, 0., None)).into()
    }

    fn canvas(&self) -> Element<'_, Msg> {
        responsive(move |size| {
            let aspect = self.deck.size.0 as f32 / self.deck.size.1 as f32;
            let (aw, ah) = ((size.width - 48.).max(120.), (size.height - 48.).max(80.));
            let (w, h) = if aw / ah > aspect { (ah * aspect, ah) } else { (aw, aw / aspect) };
            let sf = self.core.scale_factor();
            let pw = (w * sf).round() as u32;
            self.k.set(w as f64 / self.deck.size.0 as f64);
            let key = (self.page().part.clone(), self.page().rev, pw as usize, self.sel.iter().copied().collect::<Vec<_>>(), (self.tool.is_some()) as u32);
            let hit = self.canvas.borrow().as_ref().filter(|(k, _)| *k == key).map(|(_, h)| h.clone());
            let handle = hit.unwrap_or_else(|| {
                let o = Opts { edit: true, selected: self.sel.iter().copied().collect(), hide_text: None, hidden: vec![] };
                let pm = self.r.borrow_mut().slide(&self.deck, self.cur, pw, &o);
                let h = image::Handle::from_rgba(pm.width(), pm.height(), rgba(&pm));
                *self.canvas.borrow_mut() = Some((key, h.clone()));
                h
            });
            let img = image(handle).width(Length::Fixed(w)).height(Length::Fixed(h));
            let area = mouse_area(img).on_move(Msg::Pointer).on_press(Msg::Press);
            let framed = widget::container(area).padding(1).class(style::surface(style::LINE, 0., None));
            widget::container(framed).center(Length::Fill).class(style::surface(style::BG, 0., None)).into()
        })
        .into()
    }

    fn side(&self) -> Element<'_, Msg> {
        let mut col = Column::new().spacing(12).padding(16).width(Length::Fixed(style::SIDE_PANEL));
        col = col.push(style::heading(tr("Layouts")));
        let mut row = Row::new().spacing(6);
        let mut n = 0;
        let mut lines = Column::new().spacing(6);
        for (i, name) in themes::layout_names().iter().enumerate().take(self.deck.layouts.len()) {
            row = row.push(style::chip(tr(name), Kind::Outline, Some(Msg::AddSlide(i))));
            n += 1;
            if n % 2 == 0 {
                lines = lines.push(std::mem::replace(&mut row, Row::new().spacing(6)));
            }
        }
        col = col.push(lines.push(row));
        if self.page().readonly {
            col = col.push(style::meta(tr("This slide could not be read; it is kept as it is.")));
        }
        col = col.push(style::heading(tr("From Grid")));
        col = col.push(style::meta(tr("Copy a range in Grid, then choose what to make.")));
        let mut g1 = Row::new().spacing(6);
        g1 = g1.push(style::chip(tr("Table"), Kind::Outline, Some(Msg::Paste(Paste::Table))));
        g1 = g1.push(style::chip(tr("Bar chart"), Kind::Outline, Some(Msg::Paste(Paste::Chart(crate::chart::CKind::Bar)))));
        let g2 = Row::new().spacing(6).push(style::chip(tr("Line chart"), Kind::Outline, Some(Msg::Paste(Paste::Chart(crate::chart::CKind::Line))))).push(style::chip(tr("Pie chart"), Kind::Outline, Some(Msg::Paste(Paste::Chart(crate::chart::CKind::Pie)))));
        col = col.push(Column::new().spacing(6).push(g1).push(g2));
        col = col.push(style::heading(tr("AI")));
        col = col.push(style::meta(tr("Makes slides from the text you copied (for example in Writer), or from this deck's text.")));
        col = col.push(style::chip(tr("Draft slides"), Kind::Outline, (!self.drafting).then_some(Msg::DraftAsk)));
        col = col.push(style::heading(tr("Text")));
        let has_text = self.sel.and_then(|i| self.page().shapes.get(i)).is_some_and(|s| s.text.is_some());
        if has_text {
            col = col.push(text_editor(&self.text).on_action(Msg::TextAction).height(Length::Fixed(160.)));
        } else {
            col = col.push(style::meta(tr("Select a shape to edit its text.")));
        }
        if self.sel.is_some() {
            col = col.push(Row::new().spacing(6).push(style::chip(tr("Bring to front"), Kind::Outline, Some(Msg::Z(true)))).push(style::chip(tr("Send to back"), Kind::Outline, Some(Msg::Z(false)))));
            col = col.push(style::chip(tr("Delete"), Kind::Danger, Some(Msg::DeleteShape)));
        }
        col = col.push(style::heading(tr("Transition")));
        let cur = anim::read_transition(&self.page().root).map(|t| t.kind);
        let mut tr_row = Row::new().spacing(6);
        for (k, l) in [(None, "None"), (Some(anim::TKind::Fade), "Fade"), (Some(anim::TKind::Push), "Push"), (Some(anim::TKind::Wipe), "Wipe")] {
            tr_row = tr_row.push(style::chip(tr(l), if cur == k { Kind::On } else { Kind::Outline }, Some(Msg::SetTrans(k))));
        }
        col = col.push(tr_row);
        if let Some(id) = self.sel.and_then(|i| self.page().shapes.get(i)).map(|s| s.id) {
            col = col.push(style::heading(tr("Animation on click")));
            let cur = anim::read_steps(&self.page().root).iter().flatten().find(|(i, _)| *i == id).map(|(_, e)| *e);
            let mut er = Row::new().spacing(6);
            for (k, l) in [(None, "None"), (Some(anim::Eff::Appear), "Appear"), (Some(anim::Eff::Fade), "Fade in")] {
                er = er.push(style::chip(tr(l), if cur == k { Kind::On } else { Kind::Outline }, Some(Msg::SetEff(k))));
            }
            col = col.push(er);
        }
        col = col.push(style::heading(tr("Notes")));
        col = col.push(text_editor(&self.notes).on_action(Msg::NotesAction).placeholder(tr("Add notes for the presenter")).height(Length::Fixed(140.)));
        widget::container(widget::scrollable(col)).width(Length::Fixed(style::SIDE_PANEL)).height(Length::Fill).class(style::surface(style::SURFACE_1, 0., None)).into()
    }

    fn sorter(&self) -> Element<'_, Msg> {
        let w = 240.0f32;
        let per = 4usize;
        let mut rows = Column::new().spacing(20).padding(40);
        rows = rows.push(style::meta(tr("Drag a slide to move it")));
        let mut row = Row::new().spacing(20);
        let n = self.deck.slides.len();
        for i in 0..n {
            let h = self.thumb(i, (w as f64 * self.core.scale_factor() as f64) as u32);
            let target = self.sort_from.is_some() && self.sort_to == Some(i);
            let edge = if target { style::EMBER } else if i == self.cur { style::TEXT_3 } else { style::LINE };
            let card = widget::container(image(h).width(Length::Fixed(w)).height(Length::Shrink)).padding(3).class(style::surface(edge, 8., None));
            let label = style::meta(trf("Slide {}", &[&(i + 1).to_string()]));
            let cell = mouse_area(Column::new().spacing(6).push(card).push(label)).on_press(Msg::SortPress(i)).on_enter(Msg::SortEnter(i));
            row = row.push(cell);
            if (i + 1) % per == 0 || i + 1 == n {
                rows = rows.push(std::mem::replace(&mut row, Row::new().spacing(20)));
            }
        }
        widget::container(widget::scrollable(rows)).width(Length::Fill).height(Length::Fill).class(style::surface(style::BG, 0., None)).into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn handles_are_clockwise_from_top_left() {
        let h = handles(0.0, 0.0, 100.0, 50.0);
        assert_eq!(h[0], (0.0, 0.0));
        assert_eq!(h[4], (100.0, 50.0));
    }
}
