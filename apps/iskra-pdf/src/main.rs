//! Iskra PDF: a PDF viewer. `iskra-pdf [FILE]`. Rendering is in render.rs (the iskra_pdf
//! library); AI agents drive the app through $XDG_RUNTIME_DIR/iskra-pdf.sock (pdf_* tools).

#[path = "../../iskra-photos/src/ai.rs"]
mod ai;
#[path = "../../iskra-photos/src/chooser.rs"]
mod chooser;
#[path = "../../iskra-photos/src/ipc.rs"]
mod ipc;
#[path = "../../iskra-photos/src/style.rs"]
mod style;
mod annot;
mod i18n;

use i18n::{count, tr, tr_err, trf};

use chooser::{Chooser, Pick};
use cosmic::app::{Core, Task};
use cosmic::iced::keyboard::{Key, Modifiers, key::Named};
use cosmic::iced::widget::scrollable::{AbsoluteOffset, Viewport};
use cosmic::iced::widget::{Column, Row, text_editor};
use cosmic::iced::{Alignment, ContentFit, Length, Point, Size, Subscription};
use annot::{Annot, Mark};
use cosmic::widget::{self, button, image::Handle, text};
use style::Kind;
use cosmic::{Application, ApplicationExt, Element, executor};
use iskra_pdf::{Char, Doc};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock};

const GAP: f32 = 12.;
const THUMB_W: f32 = 120.;
const SIDEBAR_W: f32 = 168.;
const RIGHT_W: f32 = 280.;
static PAGES_ID: LazyLock<widget::Id> = LazyLock::new(|| widget::Id::new("pages"));
static SEARCH_ID: LazyLock<widget::Id> = LazyLock::new(|| widget::Id::new("search"));

fn main() -> cosmic::iced::Result {
    let arg = std::env::args().nth(1).filter(|a| !a.starts_with('-')).map(|a| ipc::expand(&a));
    cosmic::app::run::<App>(style::settings(1280., 820.), arg)
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Zoom {
    Width,
    Page,
    /// Percent; 100% = 96 dpi.
    Pct(f32),
}

/// What a click or drag on a page does.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Tool {
    None,
    Highlight,
    Note,
    Sign,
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
    /// A new note: page, where, its text.
    Note(usize, [f32; 2], String),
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
    /// Page thumbnails on the left.
    left: bool,
    /// The outline panel on the right (the page-text panel takes its place when open).
    right: bool,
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
    /// The height of the page area, once the pages have been scrolled.
    view_h: Option<f32>,
    tool: Tool,
    /// Highlights, notes and signature strokes: the file's own and new ones.
    marks: Vec<Annot>,
    /// The pointer over a page (page, point in page points) and where a press began.
    ptr: Option<(usize, [f32; 2])>,
    down: Option<(usize, [f32; 2])>,
    /// The signature stroke being drawn.
    stroke: Vec<[f32; 2]>,
    page_chars: HashMap<usize, Arc<Vec<Char>>>,
    /// "Summarize": the AI's answer in the right panel, and an agent call waiting for it.
    ai: Option<ai::State>,
    ai_req: Option<ipc::Req>,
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
    Left(bool),
    Right(bool),
    Tool(Tool),
    Ptr(usize, Point),
    Down(usize),
    Up(usize),
    NoteText(String),
    AddNote,
    UndoMark,
    SaveMarks,
    MarksSaved(Result<PathBuf, String>),
    EditInWriter,
    Ai(&'static str),
    AiDone(u64, Result<ai::Answer, String>),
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
        let side = if self.left { SIDEBAR_W + 1. } else { 0. };
        let right = if self.right || self.text_view.is_some() { RIGHT_W + 1. } else { 0. };
        // ponytail: title bar + toolbar + status (~132 px) until the pages report their height.
        Size::new((self.win.width - side - right).max(200.), self.view_h.unwrap_or(self.win.height - 132.).max(200.))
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
            "thumbnails": self.left,
            "outline": self.right,
            "tool": format!("{:?}", self.tool).to_lowercase(),
            "marks": self.marks.len(),
            "unsaved_marks": self.marks.iter().filter(|m| !m.saved).count(),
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
        let notes: Vec<Annot> = self.marks.iter().filter(|m| m.page == i).cloned().collect();
        cosmic::task::future(async move {
            let h = ipc::blocking(move || {
                let (w, h, mut px) = d.render(i, s, dark)?;
                annot::draw(&mut px, w, h, s, &notes.iter().collect::<Vec<_>>(), dark);
                for (rects, current) in marks {
                    for r in rects {
                        tint(&mut px, w, h, r.map(|v| v * s), if current { [255, 150, 40] } else { [255, 190, 140] }, dark);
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
        if !self.left || self.thumbs_busy {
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
        self.note = if q.is_empty() { String::new() } else { trf("{} matches for “{}”", &[&q, &self.hits.len().to_string()]) };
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
        self.note = format!("{}: {}", tr("Error"), tr_err(&e));
    }

    /// The characters of page `i`, from the search cache or extracted now.
    fn chars_of(&mut self, i: usize) -> Arc<Vec<Char>> {
        if let Some(c) = self.texts.as_ref().and_then(|t| t.get(i)) {
            return Arc::new(c.clone());
        }
        let d = self.doc.clone();
        self.page_chars.entry(i).or_insert_with(|| Arc::new(d.map(|d| d.chars(i)).unwrap_or_default())).clone()
    }

    fn add_mark(&mut self, a: Annot) -> Msg {
        self.marks.push(a);
        self.note = tr("Not saved yet: Save (Ctrl+S) writes your marks into the PDF").into();
        self.hits_gen += 1;
        Msg::Tool(self.tool)
    }

    fn unsaved(&self) -> usize {
        self.marks.iter().filter(|m| !m.saved).count()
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
            "pdf_sidebar" => match r.str("mode") {
                Some("thumbnails") => Msg::Left(r.flag("on").unwrap_or(true)),
                Some("outline") => Msg::Right(r.flag("on").unwrap_or(true)),
                _ => {
                    self.left = false;
                    Msg::Right(false)
                }
            },
            "pdf_tool" => Msg::Tool(match r.str("tool") {
                Some("highlight") => Tool::Highlight,
                Some("note") => Tool::Note,
                Some("sign") => Tool::Sign,
                _ => Tool::None,
            }),
            "pdf_highlight" => {
                let i = r.num("page").map(|p| (p as usize).saturating_sub(1)).unwrap_or(self.page);
                let q = r.str("text").unwrap_or_default().to_string();
                let chars = self.chars_of(i);
                match (i < n, iskra_pdf::find(&chars, &q).into_iter().next()) {
                    (true, Some((rects, _))) if !q.trim().is_empty() => {
                        let boxes = annot::select(&chars, [rects[0][0] + 0.5, rects[0][1] + 0.5], {
                            let l = rects[rects.len() - 1];
                            [l[2] - 0.5, l[3] - 0.5]
                        });
                        self.add_mark(Annot { page: i, mark: Mark::Highlight(boxes), saved: false })
                    }
                    _ => {
                        r.reply(Err(format!("“{q}” is not on page {}", i + 1)));
                        return Task::none();
                    }
                }
            }
            "pdf_note" => {
                let i = r.num("page").map(|p| (p as usize).saturating_sub(1)).unwrap_or(self.page);
                let (x, y) = (r.num("x").unwrap_or(36.) as f32, r.num("y").unwrap_or(36.) as f32);
                if i >= n {
                    r.reply(Err(format!("the document has {n} pages")));
                    return Task::none();
                }
                self.add_mark(Annot { page: i, mark: Mark::Note([x, y], r.str("text").unwrap_or_default().to_string()), saved: false })
            }
            "pdf_marks" => {
                let v: Vec<Value> = self
                    .marks
                    .iter()
                    .map(|m| match &m.mark {
                        Mark::Note(at, t) => json!({"kind": "note", "page": m.page + 1, "x": at[0], "y": at[1], "text": t, "saved": m.saved}),
                        _ => json!({"kind": m.kind(), "page": m.page + 1, "saved": m.saved}),
                    })
                    .collect();
                r.reply(Ok(json!(v)));
                return Task::none();
            }
            "pdf_undo_mark" => Msg::UndoMark,
            "pdf_save" => {
                self.waiting = Some(r);
                return self.update(Msg::SaveMarks);
            }
            "pdf_edit_in_writer" => Msg::EditInWriter,
            "pdf_summarize" => {
                if let Some(old) = self.ai_req.replace(r) {
                    old.reply(Err("replaced by a newer AI request".into()));
                }
                return self.update(Msg::Ai("summarize"));
            }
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
            left: true,
            right: true,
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
            view_h: None,
            tool: Tool::None,
            marks: vec![],
            ptr: None,
            down: None,
            stroke: vec![],
            page_chars: HashMap::new(),
            ai: None,
            ai_req: None,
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

    fn dialog(&self) -> Option<Element<'_, Msg>> {
        match self.dialog.as_ref()? {
            Dialog::Open(c) => Some(c.view(tr("Open a PDF"), Msg::Pick)),
            Dialog::Print(p) => Some(
                widget::dialog()
                    .title(tr("Print to file"))
                    .body(tr("Saves the document as a PDF file."))
                    .control(widget::text_input(tr("File"), p.as_str()).on_input(Msg::PrintPath))
                    .primary_action(button::suggested(tr("Save")).on_press(Msg::Print(ipc::expand(p))))
                    .secondary_action(button::standard(tr("Cancel")).on_press(Msg::CloseDialog))
                    .into(),
            ),
            Dialog::Note(i, _, t) => Some(
                widget::dialog()
                    .title(trf("Note on page {}", &[&(i + 1).to_string()]))
                    .control(widget::text_input(tr("Write a note"), t.as_str()).on_input(Msg::NoteText).on_submit(|_| Msg::AddNote))
                    .primary_action(button::suggested(tr("Add note")).on_press_maybe((!t.trim().is_empty()).then_some(Msg::AddNote)))
                    .secondary_action(button::standard(tr("Cancel")).on_press(Msg::CloseDialog))
                    .into(),
            ),
        }
    }

    fn on_escape(&mut self) -> Task<Msg> {
        if self.dialog.is_some() {
            self.dialog = None;
        } else if self.tool != Tool::None {
            return self.update(Msg::Tool(Tool::None));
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
                self.page_chars.clear();
                self.tool = Tool::None;
                self.ai = None;
                match r {
                    Ok(d) => {
                        self.marks = annot::read(&d);
                        let n = self.path.as_deref().map(name).unwrap_or_default();
                        let title = match &d.title {
                            Some(t) => format!("{t} ({n}) — Iskra PDF"),
                            None => format!("{n} — Iskra PDF"),
                        };
                        let n = format!("{n} · {}", count(d.len(), ["page", "pages"], ["strona", "strony", "stron"]));
                        self.set_header_title(n);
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
                        self.error = Some(trf("Cannot open {}: {}", &[&self.path.as_deref().map(name).unwrap_or_default(), &tr_err(&e)]));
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
                self.view_h = Some(v.bounds().height);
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
            Msg::Left(on) => {
                let t = self.keep(|a| a.left = on);
                return Task::batch([t, self.thumbs_task()]);
            }
            Msg::Right(on) => {
                return self.keep(|a| {
                    a.right = on;
                    if on {
                        a.text_view = None;
                    }
                });
            }
            Msg::Tool(t) => {
                self.tool = if self.doc.is_some() { t } else { Tool::None };
                self.down = None;
                self.stroke.clear();
                return self.want();
            }
            Msg::Ptr(i, p) => {
                let s = self.scale();
                let pt = [p.x / s, p.y / s];
                self.ptr = Some((i, pt));
                // a signature stroke shows while it is drawn
                if self.tool == Tool::Sign
                    && self.down.is_some_and(|d| d.0 == i)
                    && let Some(last) = self.stroke.last().copied()
                {
                    self.stroke.push(pt);
                    if let Some(r) = self.pages.get_mut(&i)
                        && let Handle::Rgba { width, height, pixels, .. } = &r.handle
                    {
                        let (w, h) = (*width, *height);
                        let mut px = pixels.to_vec();
                        let ink = if self.dark { [229, 209, 145] } else { [26, 46, 110] };
                        annot::line(&mut px, w, h, [last[0] * r.scale, last[1] * r.scale], [pt[0] * r.scale, pt[1] * r.scale], (1.2 * r.scale).max(1.), ink);
                        r.handle = Handle::from_rgba(w, h, px);
                    }
                }
            }
            Msg::Down(i) => {
                self.down = self.ptr.filter(|p| p.0 == i);
                if self.tool == Tool::Sign {
                    self.stroke = self.down.map(|d| vec![d.1]).unwrap_or_default();
                }
            }
            Msg::Up(i) => {
                let (Some(start), Some(end)) = (self.down.take(), self.ptr.filter(|p| p.0 == i)) else { return Task::none() };
                let m = match self.tool {
                    Tool::Highlight if start.0 == i => {
                        let chars = self.chars_of(i);
                        let boxes = annot::select(&chars, start.1, end.1);
                        if boxes.is_empty() {
                            self.note = tr("No text there to highlight").into();
                            return Task::none();
                        }
                        self.add_mark(Annot { page: i, mark: Mark::Highlight(boxes), saved: false })
                    }
                    Tool::Note => {
                        self.dialog = Some(Dialog::Note(i, end.1, String::new()));
                        return Task::none();
                    }
                    Tool::Sign if self.stroke.len() > 1 => {
                        let stroke = std::mem::take(&mut self.stroke);
                        self.add_mark(Annot { page: i, mark: Mark::Ink(stroke), saved: false })
                    }
                    _ => return Task::none(),
                };
                return self.update(m);
            }
            Msg::NoteText(t) => {
                if let Some(Dialog::Note(_, _, s)) = &mut self.dialog {
                    *s = t;
                }
            }
            Msg::AddNote => {
                if let Some(Dialog::Note(i, at, t)) = self.dialog.take()
                    && !t.trim().is_empty()
                {
                    let m = self.add_mark(Annot { page: i, mark: Mark::Note(at, t), saved: false });
                    return self.update(m);
                }
            }
            Msg::UndoMark => {
                if let Some(k) = self.marks.iter().rposition(|m| !m.saved) {
                    self.marks.remove(k);
                    self.hits_gen += 1;
                    return self.want();
                }
            }
            Msg::SaveMarks => {
                let (Some(p), Some(d)) = (self.path.clone(), self.doc.clone()) else { return Task::none() };
                if self.unsaved() == 0 {
                    if let Some(w) = self.waiting.take() {
                        w.reply(Ok(json!({"saved": p, "marks": 0})));
                    }
                    return Task::none();
                }
                self.busy = true;
                let marks = self.marks.clone();
                return cosmic::task::future(async move { Msg::MarksSaved(ipc::blocking(move || annot::save(&p, &d, &marks)).await) });
            }
            Msg::MarksSaved(r) => {
                self.busy = false;
                let n = self.unsaved();
                match &r {
                    Ok(_) => {
                        self.marks.iter_mut().for_each(|m| m.saved = true);
                        self.note = trf("Saved {} into the PDF", &[&count(n, ["mark", "marks"], ["zaznaczenie", "zaznaczenia", "zaznaczeń"])]);
                    }
                    Err(e) => self.fail(e.clone()),
                }
                if let Some(w) = self.waiting.take() {
                    w.reply(r.map(|p| json!({"saved": p, "marks": n})));
                }
            }
            Msg::EditInWriter => {
                let (Some(p), Some(d)) = (self.path.clone(), self.doc.clone()) else { return Task::none() };
                let texts = self.texts.clone();
                self.note = tr("Opening the text in Iskra Writer…").into();
                return cosmic::task::future(async move {
                    let r = ipc::blocking(move || {
                        let pages: Vec<String> = (0..d.len())
                            .map(|i| texts.as_ref().and_then(|t| t.get(i)).map(|c| iskra_pdf::join(c).0).unwrap_or_else(|| d.text(i)))
                            .collect();
                        let out = writer_copy(&p, &paragraphs(&pages.join("\n\n")))?;
                        use std::os::unix::process::CommandExt;
                        std::process::Command::new("iskra-writer").arg(&out).process_group(0).spawn().map_err(|e| format!("cannot start Iskra Writer: {e}"))?;
                        Ok::<PathBuf, String>(out)
                    })
                    .await;
                    Msg::Printed(r)
                });
            }
            Msg::Ai(_) => {
                let Some(d) = self.doc.clone() else { return Task::none() };
                if matches!(self.ai, Some(ai::State::Asking(_))) {
                    return Task::none();
                }
                self.ai = Some(ai::State::Asking(tr("Summary")));
                let t = self.keep(|a| {
                    a.right = true;
                    a.text_view = None;
                });
                let (texts, seq) = (self.texts.clone(), self.seq);
                let ask = cosmic::task::future(async move {
                    let r = ipc::blocking(move || {
                        let text: String = (0..d.len())
                            .map(|i| format!("[Page {}]\n{}\n", i + 1, texts.as_ref().and_then(|t| t.get(i)).map(|c| iskra_pdf::join(c).0).unwrap_or_else(|| d.text(i))))
                            .collect();
                        if text.trim().len() < 40 {
                            return Err("This PDF has no text to summarize (it may be scanned images).".to_string());
                        }
                        ai::ask(
                            "Summarize this document for someone deciding whether to read it: one line on what it is, then 4 to 7 short points \
                             with page numbers where useful. Plain text, points start with \"• \". Answer in the document's language.",
                            Some(&text),
                            &[],
                            false,
                        )
                    })
                    .await;
                    Msg::AiDone(seq, r)
                });
                return Task::batch([t, ask]);
            }
            Msg::AiDone(seq, r) => {
                if seq != self.seq {
                    return Task::none();
                }
                self.ai = Some(match &r {
                    Ok(a) => ai::State::Done(tr("Summary"), a.text.clone()),
                    // The agent still gets the English in the reply below.
                    Err(e) => ai::State::Failed(tr("Summary"), if e == ai::NO_KEY { tr("Add your AI key in Settings › AI").into() } else if e.starts_with("This PDF has no text") { tr("This PDF has no text to summarize (it may be scanned images).").into() } else { e.clone() }),
                });
                if let Some(q) = self.ai_req.take() {
                    q.reply(r.map(|a| json!({"summary": a.text})));
                }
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
                self.note = trf("Copied the text of page {}", &[&(i + 1).to_string()]);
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
                    Ok(p) => self.note = trf("Saved {}", &[&p.display().to_string()]),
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
                    Key::Named(Named::F9) => Msg::Left(!self.left),
                    Key::Character("s") if ctrl => Msg::SaveMarks,
                    Key::Character("z") if ctrl => Msg::UndoMark,
                    Key::Character("h") if !ctrl => Msg::Tool(if self.tool == Tool::Highlight { Tool::None } else { Tool::Highlight }),
                    Key::Character("n") if !ctrl => Msg::Tool(if self.tool == Tool::Note { Tool::None } else { Tool::Note }),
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
        let d = self.doc.as_ref();
        let on = |m: Msg| d.is_some().then_some(m);
        let mode = |t: Tool| if self.tool == t { Kind::On } else { Kind::Quiet };
        let flip = |t: Tool| Msg::Tool(if self.tool == t { Tool::None } else { t });
        let zoom = if d.is_some() { if self.zoom == Zoom::Width { tr("Fit").to_string() } else { format!("{}%", self.percent()) } } else { String::new() };
        let mut tools = vec![
            style::tool(style::FOLDER, "", tr("Open a PDF (Ctrl+O)"), Kind::Quiet, Some(Msg::ShowOpen)),
            widget::search_input(tr("Find (Ctrl+F)"), self.query.as_str())
                .id(SEARCH_ID.clone())
                .width(Length::Fixed(200.))
                .on_input(Msg::Query)
                .on_submit(|_| Msg::Search)
                .into(),
            style::tool(style::ZOOM_OUT, "", tr("Zoom out (Ctrl+-)"), Kind::Quiet, on(Msg::ZoomStep(false))),
            cosmic::widget::tooltip(
                button::custom(widget::container(text(zoom).size(13)).center_x(Length::Fixed(44.)).center_y(Length::Fixed(44.)))
                    .padding(0)
                    .class(style::class(Kind::Quiet, 12.))
                    .on_press_maybe(on(Msg::Zoom(if self.zoom == Zoom::Width { Zoom::Page } else { Zoom::Width }))),
                text(if self.zoom == Zoom::Width { tr("Fit page") } else { tr("Fit width (Ctrl+0)") }).size(12),
                cosmic::widget::tooltip::Position::Bottom,
            )
            .into(),
            style::tool(style::ZOOM_IN, "", tr("Zoom in (Ctrl+=)"), Kind::Quiet, on(Msg::ZoomStep(true))),
            style::tool(style::HIGHLIGHT, tr("Highlight"), tr("Drag over text to highlight it (H)"), mode(Tool::Highlight), on(flip(Tool::Highlight))),
            style::tool(style::NOTE, tr("Note"), tr("Click on a page to add a note (N)"), mode(Tool::Note), on(flip(Tool::Note))),
            style::tool(style::SIGN, tr("Sign"), tr("Draw your signature on a page"), mode(Tool::Sign), on(flip(Tool::Sign))),
            style::tool(style::EDIT_DOC, tr("Edit in Writer"), tr("Open the text in Iskra Writer"), Kind::Quiet, on(Msg::EditInWriter)),
            style::tool(style::SPARKLES, tr("Summarize"), tr("Summarize the document with AI"), Kind::Ai, (d.is_some() && !matches!(self.ai, Some(ai::State::Asking(_)))).then_some(Msg::Ai("summarize"))),
            style::fill(),
        ];
        let n = self.unsaved();
        if n > 0 {
            tools.push(style::tool(style::UNDO, "", tr("Undo the last mark (Ctrl+Z)"), Kind::Quiet, Some(Msg::UndoMark)));
            tools.push(style::tool(style::SAVE, tr("Save"), tr("Write the marks into the PDF (Ctrl+S)"), Kind::Primary, (!self.busy).then_some(Msg::SaveMarks)));
        }
        tools.extend([
            style::tool(style::MOON, "", tr("Dark pages (D)"), if self.dark { Kind::On } else { Kind::Quiet }, on(Msg::Dark(!self.dark))),
            style::tool(style::PRINT, "", tr("Print to file (Ctrl+P)"), Kind::Quiet, on(Msg::ShowPrint)),
            style::tool(style::PANEL_LEFT, "", tr("Pages (F9)"), if self.left { Kind::On } else { Kind::Quiet }, on(Msg::Left(!self.left))),
            style::tool(style::PANEL_RIGHT, "", tr("Outline and notes"), if self.right || self.text_view.is_some() { Kind::On } else { Kind::Quiet }, on(Msg::Right(!(self.right || self.text_view.is_some())))),
        ]);
        let bar = style::toolbar(tools);
        let Some(d) = d else {
            let inner: Element<Msg> = match &self.error {
                Some(e) => style::body(e.clone()).into(),
                None if self.busy => style::meta(tr("Opening…")).into(),
                None => Column::new()
                    .spacing(16)
                    .align_x(Alignment::Center)
                    .push(style::icon(style::NOTE).size(56))
                    .push(style::title(tr("No PDF open")))
                    .push(style::tool(style::FOLDER, tr("Open a PDF"), "", Kind::Primary, Some(Msg::ShowOpen)))
                    .into(),
            };
            return Column::new().push(bar).push(widget::container(inner).center(Length::Fill).class(style::surface(style::BG, 0., None))).into();
        };
        let s = self.scale();
        let mut col = Column::new().spacing(GAP).padding(GAP).align_x(Alignment::Center).width(Length::Fill);
        for (i, (w, h)) in d.sizes.iter().enumerate() {
            let (w, h) = (w * s, h * s);
            let page: Element<Msg> = match self.pages.get(&i) {
                Some(r) => widget::image(r.handle.clone()).content_fit(ContentFit::Fill).width(Length::Fixed(w)).height(Length::Fixed(h)).into(),
                None => widget::container(style::meta(format!("{}", i + 1)))
                    .center_x(Length::Fixed(w))
                    .center_y(Length::Fixed(h))
                    .class(style::surface(if self.dark { style::SURFACE_3 } else { style::PAPER }, 0., None))
                    .into(),
            };
            let page = if self.tool == Tool::None {
                page
            } else {
                cosmic::iced::widget::mouse_area(page)
                    .interaction(cosmic::iced::mouse::Interaction::Crosshair)
                    .on_move(move |p| Msg::Ptr(i, p))
                    .on_press(Msg::Down(i))
                    .on_release(Msg::Up(i))
                    .into()
            };
            col = col.push(page);
        }
        let pages = widget::container(widget::scrollable(col).id(PAGES_ID.clone()).on_scroll(Msg::Scrolled).width(Length::Fill).height(Length::Fill))
            .width(Length::Fill)
            .height(Length::Fill)
            .class(style::surface(style::BG, 0., None));
        let mut status = trf("Page {} of {}", &[&(self.page + 1).to_string(), &d.len().to_string()]);
        if !self.hits.is_empty() {
            status += &trf(" · match {} of {}", &[&(self.hit + 1).to_string(), &self.hits.len().to_string()]);
        }
        if self.busy {
            status += tr(" · working…");
        }
        if !self.note.is_empty() {
            status += &format!(" · {}", self.note);
        }
        if self.tool != Tool::None {
            status += match self.tool {
                Tool::Highlight => tr(" · drag over text to highlight it, Esc to stop"),
                Tool::Note => tr(" · click where the note goes, Esc to stop"),
                _ => tr(" · draw your signature with the mouse or pen, Esc to stop"),
            };
        }
        let status = widget::container(text(status).size(12).class(cosmic::theme::Text::Color(if self.note.starts_with(tr("Error")) { style::DANGER } else { style::TEXT_3 })))
            .padding([6, 16])
            .width(Length::Fill)
            .class(style::surface(style::BG, 0., None));
        let mut row = Row::new();
        if self.left {
            let mut list = Column::new().spacing(12).padding([12, 0]).align_x(Alignment::Center).width(Length::Fill);
            for (i, (w, h)) in d.sizes.iter().enumerate() {
                let th = h * THUMB_W / w.max(1.);
                let img: Element<Msg> = match self.thumbs.get(&i) {
                    Some(h) => widget::image(h.clone()).width(Length::Fixed(THUMB_W)).height(Length::Fixed(th)).into(),
                    None => widget::container(widget::Space::new()).width(Length::Fixed(THUMB_W)).height(Length::Fixed(th)).class(style::surface(style::SURFACE_3, 0., None)).into(),
                };
                let sel = i == self.page;
                let b = button::custom(img).padding(2).class(cosmic::theme::Button::Custom {
                    active: Box::new(move |f, _| frame(sel, f, false)),
                    disabled: Box::new(move |_| frame(sel, false, false)),
                    hovered: Box::new(move |f, _| frame(sel, f, true)),
                    pressed: Box::new(move |f, _| frame(sel, f, true)),
                });
                let num = text(format!("{}", i + 1)).size(12).class(cosmic::theme::Text::Color(if sel { style::TINT_TEXT } else { style::TEXT_3 }));
                list = list.push(Column::new().spacing(4).align_x(Alignment::Center).push(b.on_press(Msg::Goto(i))).push(num));
            }
            row = row
                .push(widget::container(widget::scrollable(list).id(widget::Id::new("side"))).width(Length::Fixed(SIDEBAR_W)).height(Length::Fill).class(style::surface(style::SURFACE_1, 0., None)))
                .push(style::hairline(true));
        }
        row = row.push(Column::new().push(pages).push(status));
        if let Some((p, content)) = &self.text_view {
            let head = Row::new()
                .align_y(Alignment::Center)
                .push(style::title(trf("Text of page {}", &[&(p + 1).to_string()])).width(Length::Fill))
                .push(style::tool(style::CLOSE, "", tr("Close (Esc)"), Kind::Quiet, Some(Msg::TextView(false))));
            let panel = Column::new()
                .spacing(12)
                .padding(16)
                .push(head)
                .push(style::meta(tr("Select text and press Ctrl+C, or copy the whole page.")))
                .push(text_editor(content).on_action(Msg::TextAction).height(Length::Fill).padding(8))
                .push(style::tool(style::COPY, tr("Copy page text"), "", Kind::Secondary, Some(Msg::Copy(Some(*p)))));
            row = row.push(style::hairline(true)).push(widget::container(panel).width(Length::Fixed(RIGHT_W)).height(Length::Fill).class(style::surface(style::SURFACE_1, 0., None)));
        } else if self.right {
            row = row.push(style::hairline(true)).push(self.outline_panel(d));
        }
        Column::new().push(bar).push(row).into()
    }
}

/// The frame of a page thumbnail: a 2 px ember border on the current page.
fn frame(sel: bool, focus: bool, hover: bool) -> cosmic::widget::button::Style {
    cosmic::widget::button::Style {
        border_radius: 4.0.into(),
        border_width: 2.,
        border_color: if sel { style::EMBER } else if hover { style::LINE_STRONG } else { cosmic::iced::Color::TRANSPARENT },
        outline_width: if focus { 2. } else { 0. },
        outline_color: style::EMBER,
        ..cosmic::widget::button::Style::new()
    }
}

/// Lines joined into paragraphs: a paragraph ends after . ! ? or :, a line-end hyphen joins the word.
fn paragraphs(t: &str) -> String {
    let mut out = String::new();
    for line in t.lines().map(str::trim).filter(|l| !l.is_empty()) {
        if out.is_empty() || out.ends_with("\n\n") {
        } else if out.ends_with('-') {
            // ponytail: a real hyphen at a line end ("well-|known") is dropped too; rare in body text.
            out.pop();
        } else {
            out.push(' ');
        }
        out += line;
        if line.ends_with(['.', '!', '?', ':']) {
            out += "\n\n";
        }
    }
    out.trim_end().to_string() + "\n"
}

/// A new text file for Writer next to the PDF (or in ~/Documents), never over an existing one.
fn writer_copy(pdf: &Path, text: &str) -> Result<PathBuf, String> {
    let stem = pdf.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| tr("Document").into());
    let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join("Documents");
    for dir in [pdf.parent().map(Path::to_path_buf).unwrap_or_default(), home] {
        for n in 1..100 {
            let name = if n == 1 { format!("{stem} {}.txt", tr("(from PDF)")) } else { format!("{stem} {} {n}.txt", tr("(from PDF)")) };
            let f = dir.join(name);
            match std::fs::OpenOptions::new().write(true).create_new(true).open(&f) {
                Ok(mut h) => {
                    use std::io::Write;
                    return h.write_all(text.as_bytes()).map(|_| f).map_err(|e| e.to_string());
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(_) => break,
            }
        }
    }
    Err("cannot write a text copy next to the PDF or in ~/Documents".into())
}

impl App {
    /// The 280 px panel on the right: the outline (the current section marked) and the marks.
    fn outline_panel<'a>(&'a self, d: &'a Doc) -> Element<'a, Msg> {
        let mut c = Column::new().spacing(2).padding(16).width(Length::Fill);
        c = c.push(
            Row::new()
                .align_y(Alignment::Center)
                .push(style::title(tr("Outline")).width(Length::Fill))
                .push(style::tool(style::TEXT, "", tr("Page text, to select and copy (T)"), Kind::Quiet, Some(Msg::TextView(true)))),
        );
        c = c.push(widget::Space::new().height(8));
        if self.ai.is_some() {
            c = c.push(ai::view(self.ai.as_ref())).push(widget::Space::new().height(12));
        }
        // the current section: the last entry that starts on or before this page
        let cur = d.outline.iter().rposition(|e| e.page.is_some_and(|p| p <= self.page));
        if d.outline.is_empty() {
            c = c.push(style::meta(tr("This document has no outline.")));
        }
        for (k, e) in d.outline.iter().enumerate() {
            let label = Row::new()
                .spacing(8)
                .align_y(Alignment::Center)
                .push(widget::Space::new().width(Length::Fixed(e.depth as f32 * 12.)))
                .push(widget::container(text(e.title.clone()).size(13)).width(Length::Fill))
                .push(style::meta(e.page.map(|p| (p + 1).to_string()).unwrap_or_default()));
            c = c.push(style::row(label, Some(k) == cur, e.page.map(Msg::Goto)));
        }
        if !self.marks.is_empty() {
            let mut marks: Vec<&Annot> = self.marks.iter().collect();
            marks.sort_by(|a, b| (a.page, a.top()).partial_cmp(&(b.page, b.top())).unwrap_or(std::cmp::Ordering::Equal));
            c = c.push(widget::Space::new().height(12)).push(style::hairline(false)).push(widget::Space::new().height(12)).push(style::heading(tr("Your marks")));
            for m in marks {
                let (svg, what) = match &m.mark {
                    Mark::Highlight(_) => (style::HIGHLIGHT, tr("Highlighted").to_string()),
                    Mark::Note(_, t) => (style::NOTE, t.clone()),
                    Mark::Ink(_) => (style::SIGN, tr("Signature").to_string()),
                };
                let label = Row::new()
                    .spacing(8)
                    .align_y(Alignment::Center)
                    .push(style::icon(svg).size(16))
                    .push(widget::container(text(what).size(13)).width(Length::Fill))
                    .push(style::meta(format!("{}{}", trf("p. {}", &[&(m.page + 1).to_string()]), if m.saved { "" } else { tr(" · new") })));
                c = c.push(style::row(label, false, Some(Msg::Goto(m.page))));
            }
        }
        if self.ai.is_none() {
            c = c.push(widget::Space::new().height(12)).push(style::chip(tr("Summarize this document"), Kind::Ai, Some(Msg::Ai("summarize"))));
        }
        widget::container(widget::scrollable(c).id(widget::Id::new("outline")))
            .width(Length::Fixed(RIGHT_W))
            .height(Length::Fill)
            .class(style::surface(style::SURFACE_1, 0., None))
            .into()
    }
}

#[test]
fn makes_paragraphs() {
    assert_eq!(paragraphs("One two\nthree.\nFour fi-\nve:\n\nsix"), "One two three.\n\nFour five:\n\nsix\n");
}
