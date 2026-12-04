//! Iskra PDF: a PDF viewer. `iskra-pdf [FILE]`. Rendering is in render.rs (the iskra_pdf
//! library); AI agents drive the app through $XDG_RUNTIME_DIR/iskra-pdf.sock (pdf_* tools).

#[path = "../../iskra-photos/src/chooser.rs"]
mod chooser;
#[path = "../../iskra-photos/src/ipc.rs"]
mod ipc;

use chooser::{Chooser, Pick};
use cosmic::app::{Core, Task};
use cosmic::iced::keyboard::{Key, Modifiers, key::Named};
use cosmic::iced::widget::scrollable::{AbsoluteOffset, Viewport};
use cosmic::iced::widget::{Column, Row, text_editor};
use cosmic::iced::{Alignment, ContentFit, Length, Size, Subscription};
use cosmic::widget::{self, button, icon, image::Handle, text, tooltip};
use cosmic::{Application, ApplicationExt, Element, executor};
use iskra_pdf::{Char, Doc};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock};

const GAP: f32 = 12.;
const THUMB_W: f32 = 120.;
const SIDEBAR_W: f32 = 180.;
const DRAWER_W: f32 = 400.;
static PAGES_ID: LazyLock<widget::Id> = LazyLock::new(|| widget::Id::new("pages"));
static SEARCH_ID: LazyLock<widget::Id> = LazyLock::new(|| widget::Id::new("search"));

fn main() -> cosmic::iced::Result {
    let arg = std::env::args().nth(1).filter(|a| !a.starts_with('-')).map(|a| ipc::expand(&a));
    cosmic::app::run::<App>(cosmic::app::Settings::default().size(Size::new(1100., 820.)), arg)
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Zoom {
    Width,
    Page,
    /// Percent; 100% = 96 dpi.
    Pct(f32),
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Side {
    None,
    Thumbs,
    Outline,
}

struct Rendered {
    scale: f32,
    dark: bool,
    hits_gen: u64,
    handle: Handle,
}

/// One search hit: page and the boxes (in points) to highlight.
#[derive(Clone, Debug)]
struct Hit {
    page: usize,
    rects: Vec<[f32; 4]>,
    context: String,
}

enum Dialog {
    Open(Chooser),
    Print(String),
}

struct App {
    core: Core,
    path: Option<PathBuf>,
    doc: Option<Arc<Doc>>,
    error: Option<String>,
    busy: bool,
    zoom: Zoom,
    /// The window size; the page area is this minus header, footer, sidebar and panel.
    win: Size,
    scroll_y: f32,
    page: usize,
    pages: HashMap<usize, Rendered>,
    rendering: bool,
    dark: bool,
    side: Side,
    thumbs: HashMap<usize, Handle>,
    thumbs_busy: bool,
    texts: Option<Arc<Vec<Vec<Char>>>>,
    query: String,
    hits: Vec<Hit>,
    hit: usize,
    hits_gen: u64,
    dialog: Option<Dialog>,
    /// The page-text panel: page and its text (selectable, Ctrl+C copies).
    text_view: Option<(usize, text_editor::Content)>,
    note: String,
    seq: u64,
    waiting: Option<ipc::Req>,
}

#[derive(Clone, Debug)]
enum Msg {
    Open(PathBuf),
    Loaded(u64, Result<Arc<Doc>, String>),
    Rendered(u64, usize, f32, bool, u64, Option<Handle>),
    Thumb(u64, usize, Option<Handle>),
    ThumbsDone,
    Scrolled(Viewport),
    Goto(usize),
    GotoY(f32),
    Zoom(Zoom),
    ZoomStep(bool),
    Dark(bool),
    Side(Side),
    Query(String),
    Search,
    Texts(u64, Arc<Vec<Vec<Char>>>),
    FindNext(bool),
    TextView(bool),
    PageText(usize, String),
    TextAction(text_editor::Action),
    Copy(Option<usize>),
    Clip(String),
    ShowOpen,
    Pick(Pick),
    ShowPrint,
    PrintPath(String),
    Print(PathBuf),
    Printed(Result<PathBuf, String>),
    CloseDialog,
    Key(Key, Modifiers),
    Agent(ipc::Req),
    Reply(ipc::Req, Result<Value, String>),
}

fn name(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

impl App {
    fn area(&self) -> Size {
        let side = if self.side == Side::None { 0. } else { SIDEBAR_W };
        let drawer = if self.text_view.is_some() { DRAWER_W } else { 0. };
        // ponytail: header+footer height guessed (~84 px); on_scroll corrects the height.
        Size::new((self.win.width - side - drawer).max(200.), (self.win.height - 84.).max(200.))
    }

    fn scale(&self) -> f32 {
        let Some(d) = &self.doc else { return 1. };
        let a = self.area();
        let maxw = d.sizes.iter().map(|s| s.0).fold(1., f32::max);
        let fit_w = ((a.width - 2. * GAP - 14.) / maxw).max(0.05);
        match self.zoom {
            Zoom::Width => fit_w,
            Zoom::Page => {
                let (w, h) = d.sizes.get(self.page).copied().unwrap_or((maxw, maxw));
                ((a.width - 2. * GAP) / w).min((a.height - 2. * GAP) / h).max(0.05)
            }
            Zoom::Pct(p) => p / 100. * 96. / 72.,
        }
    }

    fn percent(&self) -> f32 {
        (self.scale() * 72. / 96. * 100.).round()
    }

    /// Top of page `i` in the scrolled column.
    fn top(&self, i: usize) -> f32 {
        let s = self.scale();
        let Some(d) = &self.doc else { return 0. };
        GAP + d.sizes[..i.min(d.len())].iter().map(|p| p.1 * s + GAP).sum::<f32>()
    }

    /// The pages in view (first, last).
    fn visible(&self) -> (usize, usize) {
        let Some(d) = &self.doc else { return (0, 0) };
        let (s, vh) = (self.scale(), self.area().height);
        let (mut y, mut lo, mut hi) = (GAP, None, 0);
        for (i, p) in d.sizes.iter().enumerate() {
            let bottom = y + p.1 * s;
            if y > self.scroll_y + vh {
                break;
            }
            if bottom >= self.scroll_y {
                lo.get_or_insert(i);
                hi = i;
            }
            y = bottom + GAP;
        }
        (lo.unwrap_or(0), hi)
    }

    fn state(&self) -> Value {
        let d = self.doc.as_ref();
        json!({
            "file": self.path,
            "title": d.and_then(|d| d.title.clone()),
            "pages": d.map(|d| d.len()),
            "page": d.map(|_| self.page + 1),
            "visible_pages": d.map(|_| { let (a, b) = self.visible(); [a + 1, b + 1] }),
            "zoom": match self.zoom { Zoom::Width => "fit-width", Zoom::Page => "fit-page", Zoom::Pct(_) => "percent" },
            "percent": self.percent(),
            "dark": self.dark,
            "sidebar": match self.side { Side::None => "none", Side::Thumbs => "thumbnails", Side::Outline => "outline" },
            "text_panel": self.text_view.is_some(),
            "search": {"query": self.query, "hits": self.hits.len(), "current": (!self.hits.is_empty()).then_some(self.hit + 1)},
            "error": self.error,
        })
    }

    fn set_title(&mut self, t: String) -> Task<Msg> {
        match self.core.main_window_id() {
            Some(id) => self.set_window_title(t, id),
            None => Task::none(),
        }
    }

    /// Renders the next page in view (±1) that is missing or stale; drops far ones (memory).
    fn want(&mut self) -> Task<Msg> {
        let Some(d) = self.doc.clone() else { return Task::none() };
        let (lo, hi) = self.visible();
        let (lo, hi) = (lo.saturating_sub(1), (hi + 1).min(d.len() - 1));
        self.pages.retain(|i, _| *i + 3 >= lo && *i <= hi + 3);
        if self.rendering {
            return Task::none();
        }
        let s = self.scale();
        let fresh = |r: &Rendered| (r.scale - s).abs() < 0.001 && r.dark == self.dark && r.hits_gen == self.hits_gen;
        // the current page first, then the rest in view, then the margins
        let Some(i) = std::iter::once(self.page).chain(lo..=hi).filter(|i| *i < d.len()).find(|i| !self.pages.get(i).is_some_and(fresh)) else {
            return Task::none();
        };
        self.rendering = true;
        let (dark, gen_, seq) = (self.dark, self.hits_gen, self.seq);
        let marks: Vec<(Vec<[f32; 4]>, bool)> =
            self.hits.iter().enumerate().filter(|(_, h)| h.page == i).map(|(k, h)| (h.rects.clone(), k == self.hit)).collect();
        cosmic::task::future(async move {
            let h = ipc::blocking(move || {
                let (w, h, mut px) = d.render(i, s, dark)?;
                for (rects, current) in marks {
                    for r in rects {
                        tint(&mut px, w, h, r.map(|v| v * s), if current { [255, 150, 40] } else { [255, 230, 60] }, dark);
                    }
                }
                Some(Handle::from_rgba(w, h, px))
            })
            .await;
            Msg::Rendered(seq, i, s, dark, gen_, h)
        })
    }

    /// Thumbnails near the current page, one at a time.
    fn thumbs_task(&mut self) -> Task<Msg> {
        let Some(d) = self.doc.clone() else { return Task::none() };
        if self.side != Side::Thumbs || self.thumbs_busy {
            return Task::none();
        }
        let (lo, hi) = (self.page.saturating_sub(10), (self.page + 15).min(d.len()));
        self.thumbs.retain(|i, _| *i + 40 >= lo && *i <= hi + 40);
        let want: Vec<usize> = (lo..hi).filter(|i| !self.thumbs.contains_key(i)).collect();
        if want.is_empty() {
            return Task::none();
        }
        self.thumbs_busy = true;
        let seq = self.seq;
        cosmic::task::stream(cosmic::iced::stream::channel(4, move |mut tx: cosmic::iced::futures::channel::mpsc::Sender<Msg>| async move {
            use cosmic::iced::futures::SinkExt;
            for i in want {
                let d = d.clone();
                let h = ipc::blocking(move || {
                    let s = THUMB_W / d.sizes[i].0.max(1.);
                    d.render(i, s, false).map(|(w, h, px)| Handle::from_rgba(w, h, px))
                })
                .await;
                let _ = tx.send(Msg::Thumb(seq, i, h)).await;
            }
            let _ = tx.send(Msg::ThumbsDone).await;
        }))
    }

    fn scroll_to(&mut self, y: f32) -> Task<Msg> {
        self.scroll_y = y.max(0.);
        self.page = self.visible().0;
        Task::batch([
            cosmic::iced::widget::scrollable::scroll_to(PAGES_ID.clone(), AbsoluteOffset { x: None, y: Some(self.scroll_y) }),
            self.want(),
            self.thumbs_task(),
        ])
    }

    /// Changes something that moves the pages (zoom, panels) and keeps the reading position.
    fn keep(&mut self, f: impl FnOnce(&mut Self)) -> Task<Msg> {
        let page = self.page;
        let within = (self.scroll_y - self.top(page)) / self.scale();
        f(self);
        let y = self.top(page) + within * self.scale();
        let t = self.scroll_to(y);
        self.page = page;
        t
    }

    fn goto(&mut self, i: usize) -> Task<Msg> {
        let Some(d) = &self.doc else { return Task::none() };
        let i = i.min(d.len().saturating_sub(1));
        let t = self.scroll_to(self.top(i) - GAP);
        self.page = i;
        t
    }

    fn show_hit(&mut self) -> Task<Msg> {
        let Some(h) = self.hits.get(self.hit) else { return Task::none() };
        let (page, y0) = (h.page, h.rects.first().map(|r| r[1]).unwrap_or(0.));
        self.hits_gen += 1;
        let t = self.scroll_to(self.top(page) + y0 * self.scale() - self.area().height / 3.);
        self.page = page;
        t
    }

    /// Searches every page; their text is extracted once, in the background.
    fn search(&mut self) -> Task<Msg> {
        let Some(d) = self.doc.clone() else { return Task::none() };
        let Some(texts) = self.texts.clone() else {
            self.busy = true;
            let seq = self.seq;
            return cosmic::task::future(async move {
                let t = ipc::blocking(move || (0..d.len()).map(|i| d.chars(i)).collect::<Vec<_>>()).await;
                Msg::Texts(seq, Arc::new(t))
            });
        };
        self.busy = false;
        let q = self.query.trim().to_string();
        self.hits = if q.is_empty() {
            vec![]
        } else {
            texts.iter().enumerate().flat_map(|(p, chars)| iskra_pdf::find(chars, &q).into_iter().map(move |(rects, context)| Hit { page: p, rects, context })).collect()
        };
        self.hits_gen += 1;
        self.hit = self.hits.iter().position(|h| h.page >= self.page).unwrap_or(0);
        self.note = if q.is_empty() { String::new() } else { format!("{} matches for “{q}”", self.hits.len()) };
        if let Some(w) = self.waiting.take() {
            let hits: Vec<Value> = self.hits.iter().take(200).map(|h| json!({"page": h.page + 1, "text": h.context})).collect();
            w.reply(Ok(json!({"query": q, "count": self.hits.len(), "hits": hits, "shown": (!self.hits.is_empty()).then_some(self.hit + 1)})));
        }
        if self.hits.is_empty() { self.want() } else { self.show_hit() }
    }

    /// The text of page `i`, from the search cache or extracted in the background.
    fn text_of(&self, i: usize, then: impl FnOnce(String) -> Msg + Send + 'static) -> Task<Msg> {
        let Some(d) = self.doc.clone() else { return Task::none() };
        let cached = self.texts.as_ref().and_then(|t| t.get(i)).map(|c| iskra_pdf::join(c).0);
        cosmic::task::future(async move {
            let t = match cached {
                Some(t) => t,
                None => ipc::blocking(move || d.text(i)).await,
            };
            then(t)
        })
    }

    fn fail(&mut self, e: String) {
        self.note = format!("Error: {e}");
    }

    fn tool(&self, icon_name: &'static str, tip: &'static str, msg: Option<Msg>) -> Element<'_, Msg> {
        tooltip(button::icon(icon::from_name(icon_name)).on_press_maybe(msg), text(tip), tooltip::Position::Bottom).into()
    }

    fn agent(&mut self, r: ipc::Req) -> Task<Msg> {
        let path = r.str("path").map(ipc::expand);
        let tool = r.tool.clone();
        if !matches!(tool.as_str(), "pdf_state" | "pdf_open") && self.doc.is_none() {
            r.reply(Err("no PDF is open (pdf_open first)".into()));
            return Task::none();
        }
        let n = self.doc.as_ref().map_or(0, |d| d.len());
        let msg = match tool.as_str() {
            "pdf_state" => {
                r.reply(Ok(self.state()));
                return Task::none();
            }
            // answered when done (Loaded, Printed, search)
            "pdf_open" | "pdf_print_to_file" => {
                let Some(p) = path else {
                    r.reply(Err("missing path".into()));
                    return Task::none();
                };
                self.waiting = Some(r);
                return self.update(if tool == "pdf_open" { Msg::Open(p) } else { Msg::Print(p) });
            }
            "pdf_search" => {
                self.query = r.str("query").unwrap_or_default().to_string();
                self.waiting = Some(r);
                return self.search();
            }
            "pdf_outline" => {
                let d = self.doc.as_ref().expect("doc");
                let v: Vec<Value> = d.outline.iter().map(|e| json!({"title": e.title, "page": e.page.map(|p| p + 1), "depth": e.depth})).collect();
                r.reply(Ok(json!(v)));
                return Task::none();
            }
            "pdf_text" | "pdf_copy" => {
                let i = r.num("page").map(|p| (p as usize).saturating_sub(1)).unwrap_or(self.page);
                if i >= n {
                    r.reply(Err(format!("the document has {n} pages")));
                    return Task::none();
                }
                let copy = tool == "pdf_copy";
                let t = self.text_of(i, move |t| Msg::Reply(r, Ok(json!({"page": i + 1, "copied": copy, "text": t}))));
                return if copy { Task::batch([t, self.update(Msg::Copy(Some(i)))]) } else { t };
            }
            "pdf_goto_page" => match r.num("page") {
                Some(p) if p >= 1. && (p as usize) <= n => Msg::Goto(p as usize - 1),
                _ => {
                    r.reply(Err(format!("page must be 1 to {n}")));
                    return Task::none();
                }
            },
            "pdf_next" => Msg::Goto(self.page + 1),
            "pdf_prev" => Msg::Goto(self.page.saturating_sub(1)),
            "pdf_zoom" => match (r.str("mode"), r.num("percent")) {
                (_, Some(p)) => Msg::Zoom(Zoom::Pct(p.clamp(10., 800.) as f32)),
                (Some("fit-page"), _) => Msg::Zoom(Zoom::Page),
                (Some("in"), _) => Msg::ZoomStep(true),
                (Some("out"), _) => Msg::ZoomStep(false),
                _ => Msg::Zoom(Zoom::Width),
            },
            "pdf_search_next" => Msg::FindNext(r.flag("back").unwrap_or(false)),
            "pdf_dark" => Msg::Dark(r.flag("on").unwrap_or(!self.dark)),
            "pdf_sidebar" => Msg::Side(match r.str("mode") {
                Some("thumbnails") => Side::Thumbs,
                Some("outline") => Side::Outline,
                _ => Side::None,
            }),
            "pdf_show_text" => Msg::TextView(r.flag("on").unwrap_or(self.text_view.is_none())),
            t => {
                let e = format!("unknown tool {t}");
                r.reply(Err(e));
                return Task::none();
            }
        };
        let t = self.update(msg);
        r.reply(Ok(self.state()));
        t
    }
}

/// Multiplies a highlight color into the box (dark pages: blends it in).
fn tint(px: &mut [u8], w: u32, h: u32, r: [f32; 4], c: [u8; 3], dark: bool) {
    let (x0, y0) = (r[0].floor().max(0.) as u32, r[1].floor().max(0.) as u32);
    let (x1, y1) = ((r[2].ceil().max(0.) as u32).min(w), (r[3].ceil().max(0.) as u32).min(h));
    for y in y0..y1 {
        for x in x0..x1 {
            let i = ((y * w + x) * 4) as usize;
            for k in 0..3 {
                let v = px[i + k] as u16;
                px[i + k] = if dark { ((v + c[k] as u16) / 2) as u8 } else { (v * c[k] as u16 / 255) as u8 };
            }
        }
    }
}

impl cosmic::Application for App {
    type Executor = executor::Default;
    type Flags = Option<PathBuf>;
    type Message = Msg;
    const APP_ID: &'static str = "org.iskra.PDF";

    fn core(&self) -> &Core {
        &self.core
    }
    fn core_mut(&mut self) -> &mut Core {
        &mut self.core
    }

    fn init(core: Core, arg: Option<PathBuf>) -> (Self, Task<Msg>) {
        let mut app = App {
            core,
            path: None,
            doc: None,
            error: None,
            busy: false,
            zoom: Zoom::Width,
            win: Size::new(1100., 820.),
            scroll_y: 0.,
            page: 0,
            pages: HashMap::new(),
            rendering: false,
            dark: false,
            side: Side::None,
            thumbs: HashMap::new(),
            thumbs_busy: false,
            texts: None,
            query: String::new(),
            hits: vec![],
            hit: 0,
            hits_gen: 0,
            dialog: None,
            text_view: None,
            note: String::new(),
            seq: 0,
            waiting: None,
        };
        let t = match arg {
            Some(p) => app.update(Msg::Open(p)),
            None => app.set_title("Iskra PDF".into()),
        };
        (app, t)
    }

    fn on_window_resize(&mut self, _id: cosmic::iced::window::Id, w: f32, h: f32) {
        self.win = Size::new(w, h);
    }

    fn header_start(&self) -> Vec<Element<'_, Msg>> {
        let d = self.doc.is_some();
        vec![
            self.tool("document-open-symbolic", "Open (Ctrl+O)", Some(Msg::ShowOpen)),
            self.tool("view-paged-symbolic", "Pages (F9)", d.then_some(Msg::Side(if self.side == Side::Thumbs { Side::None } else { Side::Thumbs }))),
            self.tool("view-list-symbolic", "Outline", d.then_some(Msg::Side(if self.side == Side::Outline { Side::None } else { Side::Outline }))),
            self.tool("go-up-symbolic", "Previous page (Left)", d.then_some(Msg::Goto(self.page.saturating_sub(1)))),
            self.tool("go-down-symbolic", "Next page (Right)", d.then_some(Msg::Goto(self.page + 1))),
        ]
    }

    fn header_center(&self) -> Vec<Element<'_, Msg>> {
        if self.doc.is_none() {
            return vec![];
        }
        vec![
            widget::search_input("Search (Ctrl+F)", self.query.as_str())
                .id(SEARCH_ID.clone())
                .width(Length::Fixed(260.))
                .on_input(Msg::Query)
                .on_submit(|_| Msg::Search)
                .into(),
        ]
    }

    fn header_end(&self) -> Vec<Element<'_, Msg>> {
        let d = self.doc.is_some();
        let on = |m: Msg| d.then_some(m);
        vec![
            self.tool("zoom-out-symbolic", "Zoom out (Ctrl+-)", on(Msg::ZoomStep(false))),
            widget::container(text::body(if d { format!("{}%", self.percent()) } else { String::new() })).center_x(Length::Fixed(48.)).into(),
            self.tool("zoom-in-symbolic", "Zoom in (Ctrl+=)", on(Msg::ZoomStep(true))),
            self.tool("zoom-fit-best-symbolic", "Fit width (Ctrl+0)", on(Msg::Zoom(Zoom::Width))),
            self.tool("zoom-original-symbolic", "Fit page", on(Msg::Zoom(Zoom::Page))),
            self.tool("weather-clear-night-symbolic", "Dark pages (D)", on(Msg::Dark(!self.dark))),
            self.tool("format-justify-left-symbolic", "Page text, to select and copy (T)", on(Msg::TextView(self.text_view.is_none()))),
            self.tool("edit-copy-symbolic", "Copy page text", on(Msg::Copy(None))),
            self.tool("document-print-symbolic", "Print to file (Ctrl+P)", on(Msg::ShowPrint)),
        ]
    }

    fn dialog(&self) -> Option<Element<'_, Msg>> {
        match self.dialog.as_ref()? {
            Dialog::Open(c) => Some(c.view("Open a PDF", Msg::Pick)),
            Dialog::Print(p) => Some(
                widget::dialog()
                    .title("Print to file")
                    .body("Saves the document as a PDF file.")
                    .control(widget::text_input("File", p.as_str()).on_input(Msg::PrintPath))
                    .primary_action(button::suggested("Save").on_press(Msg::Print(ipc::expand(p))))
                    .secondary_action(button::standard("Cancel").on_press(Msg::CloseDialog))
                    .into(),
            ),
        }
    }

    fn footer(&self) -> Option<Element<'_, Msg>> {
        let d = self.doc.as_ref()?;
        let mut s = format!("Page {} of {}", self.page + 1, d.len());
        if let Some(p) = &self.path {
            s = format!("{}   {s}", name(p));
        }
        if !self.hits.is_empty() {
            s += &format!("   Match {} of {}", self.hit + 1, self.hits.len());
        }
        if self.busy {
            s += "   Working…";
        }
        if !self.note.is_empty() {
            s += &format!("   {}", self.note);
        }
        Some(widget::container(text::caption(s)).padding([4, 12]).into())
    }

    fn on_escape(&mut self) -> Task<Msg> {
        if self.dialog.is_some() {
            self.dialog = None;
        } else if self.text_view.is_some() {
            return self.update(Msg::TextView(false));
        } else if !self.hits.is_empty() {
            self.hits.clear();
            self.hits_gen += 1;
            self.note.clear();
            return self.want();
        }
        Task::none()
    }

    fn subscription(&self) -> Subscription<Msg> {
        use cosmic::iced::event::{self, Event, Status};
        use cosmic::iced::keyboard::Event as K;
        Subscription::batch([
            ipc::serve("iskra-pdf").map(Msg::Agent),
            event::listen_with(|e, status, _| match e {
                Event::Keyboard(K::KeyPressed { key, modifiers, .. }) if status == Status::Ignored => Some(Msg::Key(key, modifiers)),
                _ => None,
            }),
        ])
    }

    fn update(&mut self, msg: Msg) -> Task<Msg> {
        match msg {
            Msg::Agent(r) => return self.agent(r),
            Msg::Reply(r, v) => r.reply(v),
            Msg::Open(p) => {
                self.dialog = None;
                self.seq += 1;
                self.busy = true;
                let seq = self.seq;
                let q = p.clone();
                self.path = Some(p);
                return cosmic::task::future(async move { Msg::Loaded(seq, ipc::blocking(move || Doc::open(&q)).await) });
            }
            Msg::Loaded(seq, r) => {
                if seq != self.seq {
                    return Task::none();
                }
                self.busy = false;
                self.pages.clear();
                self.thumbs.clear();
                self.texts = None;
                self.hits.clear();
                self.text_view = None;
                self.note.clear();
                match r {
                    Ok(d) => {
                        let n = self.path.as_deref().map(name).unwrap_or_default();
                        let title = match &d.title {
                            Some(t) => format!("{t} ({n}) — Iskra PDF"),
                            None => format!("{n} — Iskra PDF"),
                        };
                        self.doc = Some(d);
                        self.error = None;
                        if let Some(w) = self.waiting.take() {
                            w.reply(Ok(self.state()));
                        }
                        let t = self.set_title(title);
                        return Task::batch([t, self.goto(0)]);
                    }
                    Err(e) => {
                        self.doc = None;
                        self.error = Some(format!("Cannot open {}: {e}", self.path.as_deref().map(name).unwrap_or_default()));
                        if let Some(w) = self.waiting.take() {
                            w.reply(Err(e));
                        }
                    }
                }
            }
            Msg::Rendered(seq, i, s, dark, gen_, h) => {
                self.rendering = false;
                if let (true, Some(handle)) = (seq == self.seq, h) {
                    self.pages.insert(i, Rendered { scale: s, dark, hits_gen: gen_, handle });
                }
                return self.want();
            }
            Msg::Thumb(seq, i, h) => {
                if let (true, Some(h)) = (seq == self.seq, h) {
                    self.thumbs.insert(i, h);
                }
            }
            Msg::ThumbsDone => {
                self.thumbs_busy = false;
                return self.thumbs_task();
            }
            Msg::Scrolled(v) => {
                self.scroll_y = v.absolute_offset().y;
                let (lo, hi) = self.visible();
                // the last page whose top is above the top third of the view
                let probe = self.scroll_y + self.area().height / 3.;
                self.page = (lo..=hi).rev().find(|i| self.top(*i) <= probe).unwrap_or(lo);
                return Task::batch([self.want(), self.thumbs_task()]);
            }
            Msg::Goto(i) => return self.goto(i),
            Msg::GotoY(y) => return self.scroll_to(y),
            Msg::Zoom(z) => return self.keep(|a| a.zoom = z),
            Msg::ZoomStep(up) => {
                let p = self.percent();
                let steps = [25., 50., 67., 75., 90., 100., 110., 125., 150., 175., 200., 250., 300., 400., 500., 800.];
                let next = if up { steps.iter().find(|s| **s > p + 0.5) } else { steps.iter().rev().find(|s| **s < p - 0.5) };
                if let Some(n) = next {
                    return self.update(Msg::Zoom(Zoom::Pct(*n)));
                }
            }
            Msg::Dark(on) => {
                self.dark = on;
                return self.want();
            }
            Msg::Side(s) => {
                let t = self.keep(|a| a.side = s);
                return Task::batch([t, self.thumbs_task()]);
            }
            Msg::Query(q) => {
                if q != self.query && !self.hits.is_empty() {
                    self.hits.clear();
                    self.hits_gen += 1;
                }
                self.query = q;
            }
            Msg::Search => {
                return if self.hits.is_empty() { self.search() } else { self.update(Msg::FindNext(false)) };
            }
            Msg::Texts(seq, t) => {
                if seq == self.seq {
                    self.texts = Some(t);
                    return self.search();
                }
            }
            Msg::FindNext(back) => {
                if self.hits.is_empty() {
                    return self.search();
                }
                let n = self.hits.len();
                self.hit = if back { (self.hit + n - 1) % n } else { (self.hit + 1) % n };
                return self.show_hit();
            }
            Msg::TextView(on) => {
                let i = self.page;
                let t = self.keep(|a| a.text_view = (on && a.doc.is_some()).then(|| (i, text_editor::Content::with_text("…"))));
                if self.text_view.is_some() {
                    return Task::batch([t, self.text_of(i, move |t| Msg::PageText(i, t))]);
                }
                return t;
            }
            Msg::PageText(i, t) => {
                if let Some((p, c)) = &mut self.text_view
                    && *p == i
                {
                    *c = text_editor::Content::with_text(&t);
                }
            }
            Msg::TextAction(a) => {
                // read-only: selection and copy, no edits
                if let Some((_, c)) = &mut self.text_view
                    && !a.is_edit()
                {
                    c.perform(a);
                }
            }
            Msg::Copy(p) => {
                let i = p.unwrap_or(self.page);
                self.note = format!("Copied the text of page {}", i + 1);
                return self.text_of(i, Msg::Clip);
            }
            Msg::Clip(t) => return cosmic::iced::clipboard::write(t),
            Msg::ShowOpen => {
                let dir = self.path.as_ref().and_then(|p| p.parent()).map(Path::to_path_buf).unwrap_or_else(|| {
                    let h = PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
                    if h.join("Documents").is_dir() { h.join("Documents") } else { h }
                });
                self.dialog = Some(Dialog::Open(Chooser::new(dir, &["pdf"])));
            }
            Msg::Pick(p) => {
                if let Some(Dialog::Open(c)) = &mut self.dialog
                    && let Some(r) = c.update(p)
                {
                    self.dialog = None;
                    if let Some(f) = r {
                        return self.update(Msg::Open(f));
                    }
                }
            }
            Msg::ShowPrint => {
                if let Some(p) = &self.path {
                    let stem = p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                    let dir = p.parent().map(Path::to_path_buf).unwrap_or_default();
                    self.dialog = Some(Dialog::Print(dir.join(format!("{stem} (print).pdf")).to_string_lossy().into_owned()));
                }
            }
            Msg::PrintPath(p) => self.dialog = Some(Dialog::Print(p)),
            Msg::Print(dst) => {
                self.dialog = None;
                let Some(src) = self.path.clone() else { return Task::none() };
                // ponytail: writes the whole document as it is; page ranges need a PDF writer.
                return cosmic::task::future(async move {
                    Msg::Printed(
                        ipc::blocking(move || {
                            if dst.exists() && dst.canonicalize().ok() == src.canonicalize().ok() {
                                return Err("that is the open file".to_string());
                            }
                            if let Some(d) = dst.parent() {
                                std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
                            }
                            std::fs::copy(&src, &dst).map(|_| dst).map_err(|e| e.to_string())
                        })
                        .await,
                    )
                });
            }
            Msg::Printed(r) => {
                match &r {
                    Ok(p) => self.note = format!("Saved {}", p.display()),
                    Err(e) => self.fail(e.clone()),
                }
                if let Some(w) = self.waiting.take() {
                    w.reply(r.map(|p| json!({"saved": p})));
                }
            }
            Msg::CloseDialog => self.dialog = None,
            Msg::Key(key, m) => {
                let ctrl = m.control() || m.logo();
                if self.dialog.is_some() || (self.doc.is_none() && !(ctrl && key.as_ref() == Key::Character("o"))) {
                    return Task::none();
                }
                let vh = self.area().height;
                let msg = match key.as_ref() {
                    Key::Character("o") if ctrl => Msg::ShowOpen,
                    Key::Character("f") if ctrl => return cosmic::widget::text_input::focus(SEARCH_ID.clone()),
                    Key::Character("p") if ctrl => Msg::ShowPrint,
                    Key::Character("=" | "+") if ctrl => Msg::ZoomStep(true),
                    Key::Character("-") if ctrl => Msg::ZoomStep(false),
                    Key::Character("0") if ctrl => Msg::Zoom(Zoom::Width),
                    Key::Character("d") if !ctrl => Msg::Dark(!self.dark),
                    Key::Character("t") if !ctrl => Msg::TextView(self.text_view.is_none()),
                    Key::Named(Named::F3) => Msg::FindNext(m.shift()),
                    Key::Named(Named::F9) => Msg::Side(if self.side == Side::None { Side::Thumbs } else { Side::None }),
                    Key::Named(Named::PageDown) | Key::Character(" ") => Msg::GotoY(self.scroll_y + vh * 0.9),
                    Key::Named(Named::PageUp) => Msg::GotoY(self.scroll_y - vh * 0.9),
                    Key::Named(Named::ArrowDown) => Msg::GotoY(self.scroll_y + 60.),
                    Key::Named(Named::ArrowUp) => Msg::GotoY(self.scroll_y - 60.),
                    Key::Named(Named::ArrowRight) => Msg::Goto(self.page + 1),
                    Key::Named(Named::ArrowLeft) => Msg::Goto(self.page.saturating_sub(1)),
                    Key::Named(Named::Home) => Msg::Goto(0),
                    Key::Named(Named::End) => Msg::Goto(usize::MAX),
                    _ => return Task::none(),
                };
                return self.update(msg);
            }
        }
        Task::none()
    }

    fn view(&self) -> Element<'_, Msg> {
        let Some(d) = &self.doc else {
            let inner: Element<Msg> = match &self.error {
                Some(e) => text::body(e.clone()).into(),
                None if self.busy => text::body("Opening…").into(),
                None => Column::new()
                    .spacing(12)
                    .align_x(Alignment::Center)
                    .push(icon::from_name("x-office-document-symbolic").size(64))
                    .push(text::title3("Iskra PDF"))
                    .push(button::suggested("Open a PDF").on_press(Msg::ShowOpen))
                    .into(),
            };
            return widget::container(inner).center(Length::Fill).into();
        };
        let s = self.scale();
        let mut col = Column::new().spacing(GAP).padding(GAP).align_x(Alignment::Center).width(Length::Fill);
        for (i, (w, h)) in d.sizes.iter().enumerate() {
            let (w, h) = (w * s, h * s);
            let page: Element<Msg> = match self.pages.get(&i) {
                Some(r) => widget::image(r.handle.clone()).content_fit(ContentFit::Fill).width(Length::Fixed(w)).height(Length::Fixed(h)).into(),
                None => widget::container(text::caption(format!("{}", i + 1)))
                    .center_x(Length::Fixed(w))
                    .center_y(Length::Fixed(h))
                    .class(cosmic::theme::Container::Card)
                    .into(),
            };
            col = col.push(page);
        }
        let pages = widget::scrollable(col).id(PAGES_ID.clone()).on_scroll(Msg::Scrolled).width(Length::Fill).height(Length::Fill);
        let mut row = Row::new();
        let side: Option<Element<Msg>> = match self.side {
            Side::None => None,
            Side::Thumbs => {
                let mut list = Column::new().spacing(8).padding(8).align_x(Alignment::Center).width(Length::Fill);
                for (i, (w, h)) in d.sizes.iter().enumerate() {
                    let th = h * THUMB_W / w.max(1.);
                    let img: Element<Msg> = match self.thumbs.get(&i) {
                        Some(h) => widget::image(h.clone()).width(Length::Fixed(THUMB_W)).height(Length::Fixed(th)).into(),
                        None => widget::container(text::caption("")).width(Length::Fixed(THUMB_W)).height(Length::Fixed(th)).class(cosmic::theme::Container::Card).into(),
                    };
                    let item = Column::new().spacing(2).align_x(Alignment::Center).push(img).push(text::caption(format!("{}", i + 1)));
                    list = list.push(button::custom(item).padding(4).class(cosmic::theme::Button::Image).selected(i == self.page).on_press(Msg::Goto(i)));
                }
                Some(widget::scrollable(list).id(widget::Id::new("side")).height(Length::Fill).into())
            }
            Side::Outline => {
                let mut list = Column::new().spacing(2).padding(8).width(Length::Fill);
                if d.outline.is_empty() {
                    list = list.push(text::caption("This document has no outline."));
                }
                for e in &d.outline {
                    let label = Row::new().push(widget::Space::new().width(Length::Fixed(e.depth as f32 * 12.))).push(text::body(e.title.clone()));
                    list = list.push(button::custom(label).width(Length::Fill).class(cosmic::theme::Button::MenuItem).on_press_maybe(e.page.map(Msg::Goto)));
                }
                Some(widget::scrollable(list).id(widget::Id::new("side")).height(Length::Fill).into())
            }
        };
        if let Some(sb) = side {
            row = row.push(widget::container(sb).width(Length::Fixed(SIDEBAR_W)).height(Length::Fill));
        }
        row = row.push(pages);
        // The page-text panel is part of the layout: an overlay would sit under the page images.
        if let Some((p, content)) = &self.text_view {
            let head = Row::new()
                .align_y(Alignment::Center)
                .push(text::title4(format!("Text of page {}", p + 1)).width(Length::Fill))
                .push(button::icon(icon::from_name("window-close-symbolic")).on_press(Msg::TextView(false)));
            let panel = Column::new()
                .spacing(8)
                .padding(12)
                .push(head)
                .push(text::caption("Select text and press Ctrl+C, or copy the whole page."))
                .push(text_editor(content).on_action(Msg::TextAction).height(Length::Fill).padding(8))
                .push(button::standard("Copy page text").on_press(Msg::Copy(Some(*p))));
            row = row.push(widget::container(panel).width(Length::Fixed(DRAWER_W)).height(Length::Fill).class(cosmic::theme::Container::Primary));
        }
        row.into()
    }
}
