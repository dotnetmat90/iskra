//! Iskra Writer's window: menus, toolbar, the page view, side panels and dialogs.

mod files;
pub mod page;

use crate::doc::*;
use crate::doc::edit::{self, first_pos, last_pos};
use crate::io;
use crate::layout::{DocLayout, Engine};
use cosmic::app::{Core, Task, context_drawer};
use cosmic::iced::keyboard::{Key, Modifiers, key::Named};
use cosmic::iced::widget::scrollable::{AbsoluteOffset, Viewport};
use cosmic::iced::{Alignment, Border, Color, Length, Size, Subscription};
use cosmic::widget::menu::{self, KeyBind, key_bind::Modifier};
use cosmic::widget::{self, button, container, divider, text, text_input, tooltip};
use cosmic::{ApplicationExt, Element, surface};
use files::{Browser, Purpose};
use page::{Cache, Input, Overlay, PageView};
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;

static MENU_ID: LazyLock<widget::Id> = LazyLock::new(|| widget::Id::new("menu"));
static PAGE_ID: LazyLock<widget::Id> = LazyLock::new(|| widget::Id::new("pages"));
static SCROLL_ID: LazyLock<widget::Id> = LazyLock::new(|| widget::Id::new("scroll"));

const SIZES: [&str; 16] = ["8", "9", "10", "10.5", "11", "12", "14", "16", "18", "20", "24", "28", "32", "36", "48", "72"];
const PALETTE: [u32; 20] = [
    0x000000, 0x434343, 0x666666, 0x999999, 0xFFFFFF, 0xC00000, 0xFF0000, 0xFFC000, 0xFFFF00, 0x92D050, 0x00B050, 0x00B0F0, 0x0070C0, 0x002060, 0x7030A0, 0x7C3AED, 0xE11D48, 0x0EA5E9,
    0x16A34A, 0xF59E0B,
];
const HIGHLIGHTS: [u32; 8] = [0xFFFF00, 0x00FF00, 0x00FFFF, 0xFF00FF, 0x0000FF, 0xFF0000, 0xD3D3D3, 0xFFC000];
const PAPERS: [(&str, f32, f32); 5] = [("A4", 595.3, 841.9), ("A5", 419.5, 595.3), ("A3", 841.9, 1190.6), ("Letter", 612.0, 792.0), ("Legal", 612.0, 1008.0)];

pub fn run(path: Option<PathBuf>) -> cosmic::iced::Result {
    let settings = cosmic::app::Settings::default().size(Size::new(1180.0, 880.0)).exit_on_close(false);
    cosmic::app::run::<App>(settings, path)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    New,
    Open,
    Save,
    SaveAs,
    ExportPdf,
    ExportMd,
    ExportTxt,
    Info,
    Quit,
    Undo,
    Redo,
    Cut,
    Copy,
    Paste,
    PastePlain,
    SelectAll,
    Find,
    Replace,
    ZoomIn,
    ZoomOut,
    ZoomReset,
    Bold,
    Italic,
    Underline,
    Strike,
    Super,
    Sub,
    ClearFormat,
    Left,
    Center,
    Right,
    Justify,
    Bullets,
    Numbers,
    Indent,
    Outdent,
    Heading(u8),
    PageSetup,
    InsertTable,
    InsertImage,
    PageBreak,
    SectionBreak(bool),
    Footnote,
    Endnote,
    CrossRef,
    Comment,
    Link,
    PageNum,
    PageCount,
    Toc,
    Header,
    Footer,
    RowAbove,
    RowBelow,
    ColLeft,
    ColRight,
    DelRow,
    DelCol,
    DelTable,
    Merge,
    Split,
    Track,
    Spelling,
    Markup,
    Accept,
    Reject,
    AcceptAll,
    RejectAll,
    Review,
}

impl menu::Action for Action {
    type Message = Message;
    fn message(&self) -> Message {
        Message::Act(*self)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Panel {
    Find,
    Review,
    Page,
    Info,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pop {
    Color,
    Highlight,
}

/// What to do once unsaved changes are dealt with.
#[derive(Clone, Debug)]
pub enum Then {
    New,
    Open,
    OpenPath(PathBuf),
    Quit,
}

pub enum Dialog {
    Files(Browser),
    Table { rows: String, cols: String },
    Comment(String),
    Link(String),
    Footnote(String),
    Endnote(String),
    CrossRef,
    Reply(u32, String),
    Unsaved(Then),
    Recover(Vec<(PathBuf, Option<PathBuf>)>),
    Error(String),
    /// Spelling suggestions for the word at `sel`.
    Spell { sel: Sel, word: String, lang: String, suggestions: Vec<String> },
}

#[derive(Clone, Debug)]
pub enum Message {
    Act(Action),
    Input(Input),
    Key(Key, Option<cosmic::iced::keyboard::key::Physical>, Modifiers),
    Surface(surface::Action<Message>),
    Blink,
    Autosave,
    Scrolled(Viewport),
    Style(usize),
    Font(usize),
    Size(usize),
    Color(Option<u32>),
    Highlight(Option<u32>),
    Pop(Option<Pop>),
    Panel(Option<Panel>),
    FindText(String),
    ReplaceText(String),
    FindCase(bool),
    FindNext(bool),
    ReplaceOne,
    ReplaceAll,
    Files(files::Msg),
    Field(usize, String),
    DialogOk,
    DialogCancel,
    Discard,
    SaveThen,
    Recover(usize),
    Pasted(Option<Clip>),
    PastedText(Option<String>),
    Paper(usize),
    Landscape(bool),
    Margin(usize, String),
    Hyphenate(bool),
    Meta(usize, String),
    GoComment(usize),
    DelComment(u32),
    Reply(u32),
    Resolve(u32, bool),
    Close,
    Zoom(f32),
    SpellFix(String),
    /// Cross-reference to a body paragraph: (block, page number instead of text).
    CrossRef(usize, bool),
    SpellAdd,
    SpellToggle(bool),
}

pub const CLIP_MIME: &str = "application/x-iskra-writer";

/// Rich clipboard contents: our blocks (with their images), as HTML and as text.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Clip {
    pub blocks: Vec<Block>,
    pub media: HashMap<String, Vec<u8>>,
    #[serde(skip)]
    pub html: String,
    #[serde(skip)]
    pub text: String,
}

impl cosmic::iced::clipboard::mime::AsMimeTypes for Clip {
    fn available(&self) -> Cow<'static, [String]> {
        Cow::Owned(vec![CLIP_MIME.into(), "text/html".into(), "text/plain;charset=utf-8".into(), "text/plain".into(), "UTF8_STRING".into(), "STRING".into()])
    }
    fn as_bytes(&self, mime: &str) -> Option<Cow<'static, [u8]>> {
        Some(Cow::Owned(match mime {
            CLIP_MIME => serde_json::to_vec(self).ok()?,
            "text/html" => self.html.clone().into_bytes(),
            _ => self.text.clone().into_bytes(),
        }))
    }
}

impl cosmic::iced::clipboard::mime::AllowedMimeTypes for Clip {
    fn allowed() -> Cow<'static, [String]> {
        Cow::Owned(vec![CLIP_MIME.into()])
    }
}

impl TryFrom<(Vec<u8>, String)> for Clip {
    type Error = ();
    fn try_from((bytes, _mime): (Vec<u8>, String)) -> Result<Self, ()> {
        serde_json::from_slice(&bytes).map_err(|_| ())
    }
}

pub struct App {
    core: Core,
    pub ed: Editor,
    eng: Engine,
    layout: Arc<DocLayout>,
    laid: Option<u64>,
    cache: Mutex<Cache>,
    zoom: f32,
    path: Option<PathBuf>,
    /// This window's number among untitled documents (for its recovery file).
    untitled: u32,
    recovery: Option<PathBuf>,
    autosaved: u64,
    caret_on: bool,
    goal_x: Option<f32>,
    view_y: f32,
    view_h: f32,
    /// The story being edited: 0 is the body; headers and footers are edited in place.
    story: usize,
    panel: Option<Panel>,
    dialog: Option<Dialog>,
    pop: Option<Pop>,
    find: String,
    replace: String,
    case: bool,
    hits: Vec<Sel>,
    fonts: Vec<String>,
    styles: Vec<(Arc<str>, String)>,
    status: String,
    key_binds: HashMap<KeyBind, Action>,
    title: String,
    spell: crate::spell::Spell,
    spell_on: bool,
    /// Misspelled ranges per paragraph path, with the paragraph's revision they were found in.
    spell_cache: Mutex<HashMap<Vec<usize>, (u64, u64, Vec<(usize, usize)>)>>,
}

fn key_binds() -> HashMap<KeyBind, Action> {
    let mut m = HashMap::new();
    let mut b = |mods: &[Modifier], k: &str, a: Action| {
        m.insert(KeyBind { modifiers: mods.to_vec(), key: Key::Character(k.into()) }, a);
    };
    use Action::*;
    use Modifier::{Alt, Ctrl, Shift};
    b(&[Ctrl], "n", New);
    b(&[Ctrl], "o", Open);
    b(&[Ctrl], "s", Save);
    b(&[Ctrl, Shift], "S", SaveAs);
    b(&[Ctrl], "p", ExportPdf);
    b(&[Ctrl], "q", Quit);
    b(&[Ctrl], "z", Undo);
    b(&[Ctrl, Shift], "Z", Redo);
    b(&[Ctrl], "y", Redo);
    b(&[Ctrl], "x", Cut);
    b(&[Ctrl], "c", Copy);
    b(&[Ctrl], "v", Paste);
    b(&[Ctrl, Shift], "V", PastePlain);
    b(&[Ctrl], "a", SelectAll);
    b(&[Ctrl], "f", Find);
    b(&[Ctrl], "h", Replace);
    b(&[Ctrl], "=", ZoomIn);
    b(&[Ctrl], "+", ZoomIn);
    b(&[Ctrl], "-", ZoomOut);
    b(&[Ctrl], "0", ZoomReset);
    b(&[Ctrl], "b", Bold);
    b(&[Ctrl], "i", Italic);
    b(&[Ctrl], "u", Underline);
    b(&[Ctrl], ".", Super);
    b(&[Ctrl], ",", Sub);
    b(&[Ctrl], "\\", ClearFormat);
    b(&[Ctrl], "l", Left);
    b(&[Ctrl], "e", Center);
    b(&[Ctrl], "r", Right);
    b(&[Ctrl], "j", Justify);
    b(&[Ctrl, Shift], "L", Bullets);
    b(&[Ctrl], "m", Indent);
    b(&[Ctrl, Shift], "M", Outdent);
    b(&[Ctrl, Alt], "0", Heading(0));
    b(&[Ctrl, Alt], "1", Heading(1));
    b(&[Ctrl, Alt], "2", Heading(2));
    b(&[Ctrl, Alt], "3", Heading(3));
    b(&[Ctrl], "k", Link);
    b(&[Ctrl, Alt], "m", Comment);
    b(&[Ctrl, Alt], "f", Footnote);
    b(&[Ctrl, Alt], "d", Endnote);
    b(&[Ctrl, Shift], "E", Track);
    m
}

fn rgb(c: u32) -> Color {
    Color::from_rgb8((c >> 16) as u8, (c >> 8) as u8, c as u8)
}

fn swatch<'a>(c: Option<u32>, msg: Message) -> Element<'a, Message> {
    let fill = c.map(rgb);
    let inner = container(widget::space::horizontal().width(Length::Fixed(18.0)).height(Length::Fixed(18.0))).class(cosmic::theme::Container::custom(move |_| container::Style {
        background: fill.map(Into::into),
        border: Border { radius: 3.0.into(), width: 1.0, color: Color::from_rgba(0.0, 0.0, 0.0, 0.3) },
        ..Default::default()
    }));
    button::custom(inner).padding(3).class(cosmic::theme::Button::Icon).on_press(msg).into()
}

fn tip<'a>(content: impl Into<Element<'a, Message>>, label: &'a str) -> Element<'a, Message> {
    tooltip(content, text::body(label), tooltip::Position::Bottom).into()
}

fn icon_btn<'a>(name: &'static str, label: &'a str, on: bool, msg: Message) -> Element<'a, Message> {
    tip(button::icon(widget::icon::from_name(name)).selected(on).on_press(msg), label)
}

fn letter_btn<'a>(l: &'static str, label: &'a str, on: bool, msg: Message, font: cosmic::iced::Font) -> Element<'a, Message> {
    let t = text(l).font(font).size(15).width(Length::Fixed(18.0)).align_x(Alignment::Center);
    tip(button::custom(t).padding([4, 6]).class(if on { cosmic::theme::Button::Suggested } else { cosmic::theme::Button::Icon }).on_press(msg), label)
}

impl App {
    fn doc_name(&self) -> String {
        self.path.as_ref().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "Untitled".into())
    }

    fn load(&mut self, doc: Document, path: Option<PathBuf>) {
        self.ed = Editor::new(doc);
        self.path = path;
        self.story = 0;
        self.laid = None;
        self.hits.clear();
        self.cache.lock().unwrap().clear();
        self.eng = Engine::new();
        if let Some(r) = self.recovery.take() {
            io::drop_recovery(&r);
        }
        self.autosaved = 0;
        self.refresh_styles();
        self.relayout();
    }

    fn refresh_styles(&mut self) {
        self.styles = self.ed.doc.set.styles.iter().filter(|s| s.quick && s.kind == StyleKind::Para).map(|s| (s.id.clone(), s.name.clone())).collect();
    }

    fn relayout(&mut self) {
        if self.laid == Some(self.ed.generation) {
            return;
        }
        let mut fsl = cosmic::iced::advanced::graphics::text::font_system().write().unwrap();
        let fs = fsl.raw();
        if self.fonts.is_empty() {
            self.fonts = self.eng.fonts.list(fs);
        }
        self.layout = Arc::new(self.eng.document(fs, &self.ed.doc));
        self.laid = Some(self.ed.generation);
        if self.ed.doc.set.styles.len() != self.styles.len() {
            self.refresh_styles();
        }
    }

    fn set_title(&mut self) -> Task<Message> {
        let t = format!("{}{} — Iskra Writer", if self.ed.modified() { "• " } else { "" }, self.doc_name());
        if t == self.title {
            return Task::none();
        }
        self.title = t.clone();
        match self.core.main_window_id() { Some(id) => self.set_window_title(t, id), None => Task::none() }
    }

    /// Scrolls so the caret is visible.
    fn reveal(&self) -> Task<Message> {
        let Some((pg, _x, y, h)) = self.layout.caret(&self.ed.sel.focus) else { return Task::none() };
        let (cy, ch) = PageView::<Message>::caret_y(&self.layout, self.zoom, pg, y, h);
        let margin = 40.0;
        let target = if cy < self.view_y + margin {
            cy - margin
        } else if cy + ch > self.view_y + self.view_h - margin && self.view_h > 0.0 {
            cy + ch - self.view_h + margin
        } else {
            return Task::none();
        };
        cosmic::iced::widget::scrollable::scroll_to(SCROLL_ID.clone(), AbsoluteOffset { x: None, y: Some(target.max(0.0)) })
    }

    fn move_to(&mut self, p: Pos, extend: bool) {
        if extend {
            self.ed.sel.focus = p;
        } else {
            self.ed.sel = Sel::caret(p);
        }
        self.ed.pending = None;
    }

    fn story_end(&self) -> Pos {
        let n = self.ed.doc.stories[self.story].blocks.len();
        last_pos(&self.ed.doc, &[self.story], n.saturating_sub(1))
    }

    fn on_key(&mut self, key: Named, mods: Modifiers) {
        let word = mods.control() || mods.alt() || mods.logo();
        let shift = mods.shift();
        let keep_goal = matches!(key, Named::ArrowUp | Named::ArrowDown | Named::PageUp | Named::PageDown);
        if !keep_goal {
            self.goal_x = None;
        }
        let focus = self.ed.sel.focus.clone();
        match key {
            Named::ArrowLeft | Named::ArrowRight => {
                let fwd = key == Named::ArrowRight;
                if !shift && !self.ed.sel.is_empty() {
                    let (a, b) = self.ed.sel.ordered();
                    self.move_to(if fwd { b } else { a }, false);
                } else if let Some(p) = if fwd { self.ed.next_pos(&focus, word) } else { self.ed.prev_pos(&focus, word) } {
                    self.move_to(p, shift);
                }
            }
            Named::ArrowUp | Named::ArrowDown | Named::PageUp | Named::PageDown => {
                let down = matches!(key, Named::ArrowDown | Named::PageDown);
                let x = *self.goal_x.get_or_insert_with(|| self.layout.caret(&focus).map(|c| c.1).unwrap_or(0.0));
                let steps = if matches!(key, Named::PageUp | Named::PageDown) { (self.view_h / (16.0 * self.zoom * page::PX)).max(1.0) as usize } else { 1 };
                let mut p = focus.clone();
                for _ in 0..steps {
                    match self.layout.vertical(&p, x, down) {
                        Some(n) if n.path[0] == self.story => p = n,
                        _ => {
                            if steps == 1 {
                                p = if down { self.story_end() } else { first_pos(&self.ed.doc, &[self.story], 0) };
                            }
                            break;
                        }
                    }
                }
                self.move_to(p, shift);
            }
            Named::Home | Named::End => {
                let end = key == Named::End;
                let p = if mods.control() || mods.logo() {
                    Some(if end { self.story_end() } else { first_pos(&self.ed.doc, &[self.story], 0) })
                } else {
                    self.layout.line_edge(&focus, end)
                };
                if let Some(p) = p {
                    self.move_to(p, shift);
                }
            }
            Named::Backspace | Named::Delete => self.ed.delete(key == Named::Delete, word),
            Named::Enter => {
                if mods.control() || mods.logo() {
                    self.ed.insert_page_break();
                } else if shift {
                    self.ed.insert_text(&LINE_BREAK.to_string());
                } else {
                    self.ed.enter();
                }
            }
            Named::Tab => {
                if let Some((t, r, c, _)) = self.ed.table_at().filter(|_| !mods.control()) {
                    let Some(Block::Table(tb)) = edit::container(&self.ed.doc, &t[..t.len() - 1]).get(t[t.len() - 1]) else { return };
                    let (rows, cells) = (tb.rows.len(), tb.rows[r].cells.len());
                    let (mut r2, mut c2) = (r as isize, c as isize + if shift { -1 } else { 1 });
                    if c2 >= cells as isize {
                        r2 += 1;
                        c2 = 0;
                    } else if c2 < 0 {
                        r2 -= 1;
                        c2 = r2.max(0) as isize;
                        if r2 >= 0 {
                            c2 = tb.rows[r2 as usize].cells.len() as isize - 1;
                        }
                    }
                    if r2 < 0 {
                        return;
                    }
                    if r2 as usize >= rows {
                        self.ed.table_insert_row(true);
                        c2 = 0;
                    }
                    let mut cont = t.clone();
                    cont.extend([r2 as usize, c2 as usize]);
                    let a = first_pos(&self.ed.doc, &cont, 0);
                    let n = edit::container(&self.ed.doc, &cont).len();
                    let b = last_pos(&self.ed.doc, &cont, n - 1);
                    self.ed.sel = Sel { anchor: a, focus: b };
                } else if self.ed.para(&focus).props.num.is_some_and(|n| n.0 != 0) && self.ed.list_level(if shift { -1 } else { 1 }) {
                } else if !shift {
                    self.ed.insert_text("\t");
                }
            }
            Named::Escape => {
                if self.story != 0 {
                    self.leave_story();
                } else {
                    self.hits.clear();
                    self.pop = None;
                }
            }
            _ => {}
        }
    }

    fn leave_story(&mut self) {
        self.story = 0;
        // Back to the start of the page shown.
        let page = self.current_page();
        let p = self.layout.hit(page, 0.0, 0.0, Some(0)).unwrap_or_else(|| first_pos(&self.ed.doc, &[0], 0));
        self.ed.sel = Sel::caret(p);
    }

    fn current_page(&self) -> usize {
        let mid = self.view_y + self.view_h / 3.0;
        (0..self.layout.pages.len()).rev().find(|&i| PageView::<Message>::page_top(&self.layout, self.zoom, i) <= mid).unwrap_or(0)
    }

    fn on_input(&mut self, i: Input) -> Task<Message> {
        self.pop = None;
        match i {
            Input::Press { page, x, y, count, shift } => {
                self.goal_x = None;
                if count == 2 {
                    // Double-click into (or out of) a header or footer.
                    if let Some(p) = self.layout.hit(page, x, y, None) {
                        let s = p.path[0];
                        let kind = self.ed.doc.stories[s].kind;
                        if s != self.story && matches!(kind, StoryKind::Header | StoryKind::Footer | StoryKind::Body) {
                            self.story = s;
                            self.ed.sel = Sel::caret(p);
                            return Task::none();
                        }
                    }
                }
                let Some(p) = self.layout.hit(page, x, y, Some(self.story)) else { return Task::none() };
                match count {
                    1 => self.move_to(p, shift),
                    2 => {
                        self.ed.sel = Sel::caret(p);
                        self.ed.select_word();
                    }
                    _ => {
                        self.ed.sel = Sel::caret(p);
                        self.ed.select_para();
                    }
                }
            }
            Input::Drag { page, x, y } => {
                if let Some(p) = self.layout.hit(page, x, y, Some(self.story)) {
                    self.ed.sel.focus = p;
                }
                return Task::none();
            }
            Input::Release => return Task::none(),
            Input::Context { page, x, y } => {
                // Right-click on a marked word: suggestions.
                let Some(p) = self.layout.hit(page, x, y, Some(self.story)) else { return Task::none() };
                let para = self.ed.para(&p);
                let marks = self.spell.para(&self.ed.doc, para);
                if let Some(&(a, b)) = marks.iter().find(|(a, b)| *a <= p.off && p.off <= *b) {
                    let word = para.text[a..b].to_string();
                    let (_, base) = self.ed.doc.resolve_para(para);
                    let lang = self.ed.doc.resolve_char(&base, &para.props_at(a)).lang.as_deref().unwrap_or("pl-PL").to_string();
                    let sel = Sel { anchor: Pos { path: p.path.clone(), off: a }, focus: Pos { path: p.path.clone(), off: b } };
                    self.ed.sel = sel.clone();
                    let suggestions = self.spell.suggest(&word, &lang);
                    self.dialog = Some(Dialog::Spell { sel, word, lang, suggestions });
                }
                return Task::none();
            }
            Input::Key { key, mods } => self.on_key(key, mods),
            Input::Text(t) => self.ed.insert_text(&t),
        }
        self.caret_on = true;
        self.after_edit()
    }

    fn after_edit(&mut self) -> Task<Message> {
        self.ed.clamp_sel();
        self.relayout();
        if !self.find.is_empty() && self.panel == Some(Panel::Find) {
            self.hits = self.ed.find(&self.find, self.case);
        }
        Task::batch([self.reveal(), self.set_title()])
    }

    fn clip(&self) -> Option<Clip> {
        if self.ed.sel.is_empty() {
            return None;
        }
        let blocks = self.ed.copy();
        let mut tmp = Document { stories: vec![Story { kind: StoryKind::Body, blocks: blocks.clone() }], set: self.ed.doc.set.clone(), ..Document::new() };
        tmp.set.sections.truncate(1);
        let mut media = HashMap::new();
        let mut collect = |p: &Para| {
            for r in &p.runs {
                if let Some(Inline::Image(img)) = &r.obj {
                    if let Some(b) = self.ed.doc.media.get(&img.media) {
                        media.insert(img.media.to_string(), b.as_ref().clone());
                    }
                }
            }
        };
        for b in &blocks {
            match b {
                Block::Para(p) => collect(p),
                Block::Table(t) => t.rows.iter().flat_map(|r| &r.cells).flat_map(|c| &c.blocks).filter_map(|b| b.para()).for_each(&mut collect),
            }
        }
        tmp.stories[0].blocks = blocks.clone();
        Some(Clip { html: io::text::html(&tmp), text: self.ed.selected_text(), blocks, media })
    }

    fn open_files(&mut self, purpose: Purpose) {
        let dir = self.path.as_ref().and_then(|p| p.parent()).map(|p| p.to_path_buf());
        let stem = self.path.as_ref().and_then(|p| p.file_stem()).map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "Untitled".into());
        let name = match purpose {
            Purpose::SaveAs => format!("{stem}.docx"),
            Purpose::ExportPdf => format!("{stem}.pdf"),
            Purpose::ExportMd => format!("{stem}.md"),
            Purpose::ExportTxt => format!("{stem}.txt"),
            _ => String::new(),
        };
        self.dialog = Some(Dialog::Files(Browser::new(purpose, dir, name)));
    }

    fn save_to(&mut self, path: PathBuf) -> Result<(), String> {
        match path.extension().and_then(|e| e.to_str()).map(|e| e.to_ascii_lowercase()).as_deref() {
            Some("pdf") => {
                self.relayout();
                let mut fsl = cosmic::iced::advanced::graphics::text::font_system().write().unwrap();
                let bytes = crate::render::pdf::export(fsl.raw(), &self.ed.doc, &self.layout)?;
                io::write_atomic(&path, &bytes)?;
                self.status = format!("Exported {}", path.display());
                return Ok(());
            }
            Some("md" | "txt") if self.path.is_some() => {
                // Exporting keeps the document's own file.
                io::save(&self.ed.doc, &path)?;
                self.status = format!("Exported {}", path.display());
                return Ok(());
            }
            _ => io::save(&self.ed.doc, &path)?,
        }
        self.path = Some(path);
        self.ed.saved_generation = self.ed.generation;
        if let Some(r) = self.recovery.take() {
            io::drop_recovery(&r);
        }
        self.status = format!("Saved {}", self.doc_name());
        Ok(())
    }

    fn save(&mut self) -> bool {
        match self.path.clone().filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("docx"))) {
            Some(p) => match self.save_to(p) {
                Ok(()) => true,
                Err(e) => {
                    self.dialog = Some(Dialog::Error(e));
                    false
                }
            },
            None => {
                self.open_files(Purpose::SaveAs);
                false
            }
        }
    }

    fn then(&mut self, t: Then) -> Task<Message> {
        match t {
            Then::New => {
                self.load(Document::new(), None);
                self.after_edit()
            }
            Then::Open => {
                self.open_files(Purpose::Open);
                Task::none()
            }
            Then::OpenPath(p) => self.open_path(p),
            Then::Quit => {
                if let Some(r) = self.recovery.take() {
                    io::drop_recovery(&r);
                }
                cosmic::iced::exit()
            }
        }
    }

    fn guard(&mut self, t: Then) -> Task<Message> {
        if self.ed.modified() {
            self.dialog = Some(Dialog::Unsaved(t));
            Task::none()
        } else {
            self.then(t)
        }
    }

    pub fn open_path(&mut self, p: PathBuf) -> Task<Message> {
        if p.extension().is_some_and(|e| e.eq_ignore_ascii_case("pdf")) {
            // PDFs open in the PDF editor (a separate window of this app).
            return match std::process::Command::new(std::env::current_exe().unwrap_or_else(|_| "iskra-writer".into())).arg("--pdf").arg(&p).spawn() {
                Ok(_) => Task::none(),
                Err(e) => {
                    self.dialog = Some(Dialog::Error(e.to_string()));
                    Task::none()
                }
            };
        }
        match io::open(&p) {
            Ok(d) => {
                let docx = p.extension().is_some_and(|e| e.eq_ignore_ascii_case("docx"));
                self.load(d, Some(p));
                if !docx {
                    // Markdown and text become a new .docx when saved.
                    self.path = self.path.take().map(|p| p.with_extension("docx"));
                    self.ed.saved_generation = u64::MAX;
                }
                self.status = format!("Opened {}", self.doc_name());
                self.after_edit()
            }
            Err(e) => {
                self.dialog = Some(Dialog::Error(format!("Could not open {}: {e}", p.display())));
                Task::none()
            }
        }
    }

    fn act(&mut self, a: Action) -> Task<Message> {
        use Action::*;
        self.pop = None;
        let ed = &mut self.ed;
        match a {
            New => return self.guard(Then::New),
            Open => return self.guard(Then::Open),
            Save => {
                self.save();
                return self.set_title();
            }
            SaveAs => self.open_files(Purpose::SaveAs),
            ExportPdf => self.open_files(Purpose::ExportPdf),
            ExportMd => self.open_files(Purpose::ExportMd),
            ExportTxt => self.open_files(Purpose::ExportTxt),
            Info => return self.show_panel(Panel::Info),
            Quit => return self.guard(Then::Quit),
            Undo => ed.undo(),
            Redo => ed.redo(),
            Copy | Cut => {
                let Some(c) = self.clip() else { return Task::none() };
                if a == Cut {
                    self.ed.delete_selection();
                }
                return Task::batch([cosmic::iced::clipboard::write_data(c), self.after_edit()]);
            }
            Paste => return cosmic::iced::clipboard::read_data::<Clip>().map(|c| cosmic::Action::App(Message::Pasted(c))),
            PastePlain => return cosmic::iced::clipboard::read().map(|t| cosmic::Action::App(Message::PastedText(t))),
            SelectAll => {
                let focus = self.story_end();
                self.ed.sel = Sel { anchor: first_pos(&self.ed.doc, &[self.story], 0), focus };
            }
            Find | Replace => return self.show_panel(Panel::Find),
            ZoomIn => self.zoom = (self.zoom * 1.1).min(4.0),
            ZoomOut => self.zoom = (self.zoom / 1.1).max(0.25),
            ZoomReset => self.zoom = 1.0,
            Bold => ed.toggle(|c| c.bold, |c, v| c.bold = v),
            Italic => ed.toggle(|c| c.italic, |c, v| c.italic = v),
            Underline => ed.toggle(|c| c.underline, |c, v| c.underline = v),
            Strike => ed.toggle(|c| c.strike, |c, v| c.strike = v),
            Super | Sub => {
                let v = if a == Super { 1 } else { -1 };
                let on = ed.caret_props().valign == Some(v);
                ed.set_char(move |c| c.valign = if on { None } else { Some(v) });
            }
            ClearFormat => ed.set_char(|c| {
                let (comment, rev, lang) = (c.comment, c.rev, c.lang.clone());
                *c = CharProps { comment, rev, lang, ..Default::default() };
            }),
            Left | Center | Right | Justify => {
                let al = match a {
                    Center => Align::Center,
                    Right => Align::Right,
                    Justify => Align::Justify,
                    _ => Align::Left,
                };
                ed.set_para(move |p| p.align = Some(al));
            }
            Bullets => ed.toggle_list(true),
            Numbers => ed.toggle_list(false),
            Indent | Outdent => {
                let d = if a == Indent { 1 } else { -1 };
                let listed = ed.para(&ed.sel.focus.clone()).props.num.is_some_and(|n| n.0 != 0);
                if !(listed && ed.list_level(d)) {
                    ed.indent(d as f32 * 36.0);
                }
            }
            Heading(n) => ed.set_style(&if n == 0 { ed.doc.set.normal.as_deref().unwrap_or("Normal").to_string() } else { format!("Heading{n}") }),
            PageSetup => return self.show_panel(Panel::Page),
            InsertTable => self.dialog = Some(Dialog::Table { rows: "3".into(), cols: "3".into() }),
            InsertImage => self.open_files(Purpose::Image),
            PageBreak => ed.insert_page_break(),
            SectionBreak(c) => ed.insert_section_break(c),
            Footnote => self.dialog = Some(Dialog::Footnote(String::new())),
            Endnote => self.dialog = Some(Dialog::Endnote(String::new())),
            CrossRef => self.dialog = Some(Dialog::CrossRef),
            Comment => self.dialog = Some(Dialog::Comment(String::new())),
            Link => self.dialog = Some(Dialog::Link(ed.caret_props().link.map(|l| l.to_string()).unwrap_or_default())),
            PageNum => ed.insert_obj(Inline::PageNum),
            PageCount => ed.insert_obj(Inline::PageCount),
            Toc => {
                let l = self.layout.clone();
                ed.insert_toc(&|p| l.page_of(p));
                // Page numbers settle after a second pass (the TOC itself takes room).
                self.relayout();
                let l = self.layout.clone();
                let ed = &mut self.ed;
                ed.undo();
                ed.insert_toc(&|p| l.page_of(p));
            }
            Header | Footer => {
                let block = if self.story == 0 { ed.sel.focus.path[1] } else { 0 };
                let s = ed.header_footer(a == Footer, block);
                self.story = s;
                self.ed.sel = Sel::caret(last_pos(&self.ed.doc, &[s], self.ed.doc.stories[s].blocks.len() - 1));
            }
            RowAbove | RowBelow => ed.table_insert_row(a == RowBelow),
            ColLeft | ColRight => ed.table_insert_col(a == ColRight),
            DelRow => ed.table_delete_row(),
            DelCol => ed.table_delete_col(),
            DelTable => ed.table_delete(),
            Merge => ed.table_merge(),
            Split => ed.table_split(),
            Track => {
                let on = !ed.doc.set.track_changes;
                ed.edit_settings(|s| s.track_changes = on);
                self.status = if on { "Tracking changes".into() } else { "Not tracking changes".into() };
            }
            Spelling => self.spell_on = !self.spell_on,
            Markup => {
                let on = !self.eng.markup();
                self.eng.set_markup(on);
                self.laid = None;
            }
            Accept | Reject => ed.review(a == Accept, false),
            AcceptAll | RejectAll => ed.review(a == AcceptAll, true),
            Review => return self.show_panel(Panel::Review),
        }
        self.caret_on = true;
        self.after_edit()
    }

    fn show_panel(&mut self, p: Panel) -> Task<Message> {
        self.panel = Some(p);
        self.core.window.show_context = true;
        if p == Panel::Find {
            if !self.ed.sel.is_empty() && !self.ed.selected_text().contains('\n') {
                self.find = self.ed.selected_text();
            }
            self.hits = self.ed.find(&self.find, self.case);
            return widget::text_input::focus(widget::Id::new("find"));
        }
        Task::none()
    }

    fn find_step(&mut self, forward: bool) -> Task<Message> {
        self.hits = self.ed.find(&self.find, self.case);
        if self.hits.is_empty() {
            self.status = "Not found".into();
            return Task::none();
        }
        let cur = self.ed.sel.ordered();
        let key = |s: &Sel| {
            let (a, _) = s.ordered();
            (a.path.clone(), a.off)
        };
        let here = (cur.0.path.clone(), cur.0.off);
        let next = if forward {
            self.hits.iter().find(|h| key(h) > here).or(self.hits.first())
        } else {
            self.hits.iter().rev().find(|h| key(h) < here).or(self.hits.last())
        };
        if let Some(h) = next.cloned() {
            if h.anchor.path[0] != self.story {
                self.story = h.anchor.path[0];
            }
            self.ed.sel = h;
        }
        self.reveal()
    }

    /// Spelling marks on the pages around the view (cached per paragraph revision).
    fn squiggles(&self) -> Vec<(usize, f32, f32, f32)> {
        if !self.spell_on {
            return Vec::new();
        }
        let cur = self.current_page();
        let near = cur.saturating_sub(1)..=cur + 2;
        let mut cache = self.spell_cache.lock().unwrap();
        let mut out = Vec::new();
        let caret = &self.ed.sel.focus;
        for (path, items) in &self.layout.index {
            if !items.iter().any(|(pg, _)| near.contains(pg)) {
                continue;
            }
            let Some(p) = edit::try_para(&self.ed.doc, path) else { continue };
            let g = self.spell.stamp();
            let marks = match cache.get(&path[..]) {
                Some((rev, st, m)) if *rev == p.rev && *st == g => m.clone(),
                _ => {
                    let m = self.spell.para(&self.ed.doc, p);
                    cache.insert(path.to_vec(), (p.rev, g, m.clone()));
                    m
                }
            };
            for (a, b) in marks {
                // Not the word being typed.
                if self.ed.sel.is_empty() && caret.path[..] == path[..] && caret.off == b {
                    continue;
                }
                let (pa, pb) = (Pos { path: path.to_vec(), off: a }, Pos { path: path.to_vec(), off: b });
                for (pg, x, y, w, h) in self.layout.selection_rects(&pa, &pb) {
                    out.push((pg, x, y + h - 2.0, w));
                }
            }
        }
        out
    }

    fn overlay(&self) -> Overlay {
        let l = &self.layout;
        let (a, b) = self.ed.sel.ordered();
        let selection = if self.ed.sel.is_empty() { Vec::new() } else { l.selection_rects(&a, &b) };
        let hits = if self.panel == Some(Panel::Find) && self.core.window.show_context {
            self.hits.iter().take(2000).flat_map(|h| {
                let (a, b) = h.ordered();
                l.selection_rects(&a, &b)
            }).collect()
        } else {
            Vec::new()
        };
        let accent: Color = self.core.system_theme().cosmic().accent_color().into();
        Overlay { selection, hits, squiggles: self.squiggles(), caret: l.caret(&self.ed.sel.focus), caret_on: self.caret_on && self.dialog.is_none(), accent }
    }

    fn toolbar(&self) -> Element<'_, Message> {
        let cp = self.ed.caret_props();
        let pp = {
            let p = self.ed.para(&self.ed.sel.focus);
            self.ed.doc.resolve_para(p).0
        };
        let style_id = self.ed.para(&self.ed.sel.focus).props.style.clone().or_else(|| self.ed.doc.set.normal.clone()).unwrap_or_else(|| "Normal".into());
        let style_names: Vec<String> = self.styles.iter().map(|s| s.1.clone()).collect();
        let style_sel = self.styles.iter().position(|s| s.0 == style_id);
        let font = cp.font.as_deref().unwrap_or("Inter").to_string();
        let font_sel = self.fonts.iter().position(|f| f.eq_ignore_ascii_case(&font));
        let size = cp.size.unwrap_or(11.0);
        let size_sel = SIZES.iter().position(|s| s.parse::<f32>().ok() == Some(size));
        let bold = cosmic::iced::Font { weight: cosmic::iced::font::Weight::Bold, ..cosmic::iced::Font::DEFAULT };
        let italic = cosmic::iced::Font { style: cosmic::iced::font::Style::Italic, ..cosmic::iced::Font::DEFAULT };
        let al = pp.align.unwrap_or_default();
        let listed = pp.num.filter(|n| n.0 != 0).map(|(id, lvl)| self.ed.doc.num_level(id, lvl).is_none_or(|l| l.format == NumFormat::Bullet));
        // "A" in the text's colour; automatic (black) shows in the theme's own text colour.
        let a = text("A").size(15).width(Length::Fixed(18.0)).align_x(Alignment::Center);
        let a = match cp.color.filter(|c| *c != 0) {
            Some(c) => a.class(cosmic::theme::Text::Color(rgb(c))),
            None => a,
        };
        let color_pop = widget::popover(tip(button::custom(a).padding([4, 6]).class(cosmic::theme::Button::Icon).on_press(Message::Pop(Some(Pop::Color))), "Text colour"));
        let color_pop = if self.pop == Some(Pop::Color) { color_pop.popup(self.palette(false)).on_close(Message::Pop(None)) } else { color_pop };
        let hl = widget::popover(tip(button::icon(widget::icon::from_name("text-highlight-symbolic")).on_press(Message::Pop(Some(Pop::Highlight))), "Highlight"));
        let hl = if self.pop == Some(Pop::Highlight) { hl.popup(self.palette(true)).on_close(Message::Pop(None)) } else { hl };
        let bar = widget::Row::new()
            .spacing(4)
            .padding([4, 8])
            .align_y(Alignment::Center)
            .push(icon_btn("edit-undo-symbolic", "Undo (Ctrl+Z)", false, Message::Act(Action::Undo)))
            .push(icon_btn("edit-redo-symbolic", "Redo (Ctrl+Shift+Z)", false, Message::Act(Action::Redo)))
            .push(divider::vertical::default().height(Length::Fixed(24.0)))
            .push(widget::dropdown(style_names, style_sel, Message::Style).width(Length::Fixed(130.0)))
            .push(widget::dropdown(self.fonts.clone(), font_sel, Message::Font).width(Length::Fixed(150.0)))
            .push(widget::dropdown(&SIZES[..], size_sel, Message::Size).width(Length::Fixed(64.0)))
            .push(divider::vertical::default().height(Length::Fixed(24.0)))
            .push(letter_btn("B", "Bold (Ctrl+B)", cp.bold == Some(true), Message::Act(Action::Bold), bold))
            .push(letter_btn("I", "Italic (Ctrl+I)", cp.italic == Some(true), Message::Act(Action::Italic), italic))
            .push(icon_btn("format-text-underline-symbolic", "Underline (Ctrl+U)", cp.underline == Some(true), Message::Act(Action::Underline)))
            .push(icon_btn("format-text-strikethrough-symbolic", "Strikethrough", cp.strike == Some(true), Message::Act(Action::Strike)))
            .push(color_pop)
            .push(hl)
            .push(divider::vertical::default().height(Length::Fixed(24.0)))
            .push(icon_btn("format-justify-left-symbolic", "Align left (Ctrl+L)", al == Align::Left, Message::Act(Action::Left)))
            .push(icon_btn("format-justify-center-symbolic", "Centre (Ctrl+E)", al == Align::Center, Message::Act(Action::Center)))
            .push(icon_btn("format-justify-right-symbolic", "Align right (Ctrl+R)", al == Align::Right, Message::Act(Action::Right)))
            .push(icon_btn("format-justify-fill-symbolic", "Justify (Ctrl+J)", al == Align::Justify, Message::Act(Action::Justify)))
            .push(divider::vertical::default().height(Length::Fixed(24.0)))
            .push(letter_btn("•", "Bullets (Ctrl+Shift+L)", listed == Some(true), Message::Act(Action::Bullets), cosmic::iced::Font::DEFAULT))
            .push(letter_btn("1.", "Numbering", listed == Some(false), Message::Act(Action::Numbers), cosmic::iced::Font::DEFAULT))
            .push(icon_btn("format-indent-less-symbolic", "Decrease indent", false, Message::Act(Action::Outdent)))
            .push(icon_btn("format-indent-more-symbolic", "Increase indent", false, Message::Act(Action::Indent)))
            .push(divider::vertical::default().height(Length::Fixed(24.0)))
            .push(icon_btn("insert-image-symbolic", "Insert image", false, Message::Act(Action::InsertImage)))
            .push(icon_btn("x-office-spreadsheet-symbolic", "Insert table", false, Message::Act(Action::InsertTable)))
            .push(icon_btn("insert-link-symbolic", "Link (Ctrl+K)", false, Message::Act(Action::Link)))
            .push(icon_btn("chat-symbolic", "Comment (Ctrl+Alt+M)", false, Message::Act(Action::Comment)))
            .push(widget::space::horizontal())
            .push(icon_btn("edit-find-symbolic", "Find and replace (Ctrl+F)", self.panel == Some(Panel::Find) && self.core.window.show_context, Message::Act(Action::Find)));
        bar.into()
    }

    fn palette(&self, highlight: bool) -> Element<'_, Message> {
        let mut g = widget::Column::new().spacing(4).padding(8);
        let colors: &[u32] = if highlight { &HIGHLIGHTS } else { &PALETTE };
        for chunk in colors.chunks(5) {
            let mut r = widget::Row::new().spacing(4);
            for &c in chunk {
                r = r.push(swatch(Some(c), if highlight { Message::Highlight(Some(c)) } else { Message::Color(Some(c)) }));
            }
            g = g.push(r);
        }
        g = g.push(button::text(if highlight { "No highlight" } else { "Automatic" }).on_press(if highlight { Message::Highlight(None) } else { Message::Color(None) }));
        container(g).class(cosmic::theme::Container::Card).into()
    }

    fn status_bar(&self) -> Element<'_, Message> {
        let (words, chars) = self.ed.doc.word_count();
        let page = self.layout.caret(&self.ed.sel.focus).map(|c| c.0).unwrap_or_else(|| self.current_page());
        let where_ = match self.ed.doc.stories.get(self.story).map(|s| s.kind) {
            Some(StoryKind::Header) => "Editing header (Esc to leave)   ",
            Some(StoryKind::Footer) => "Editing footer (Esc to leave)   ",
            _ => "",
        };
        let sel_words = if self.ed.sel.is_empty() { String::new() } else { format!(" ({} selected)", self.ed.selected_text().split_whitespace().count()) };
        widget::Row::new()
            .spacing(16)
            .padding([2, 12])
            .align_y(Alignment::Center)
            .push(text::caption(format!("Page {} of {}", page + 1, self.layout.pages.len().max(1))))
            .push(text::caption(format!("{words} words{sel_words}, {chars} characters")))
            .push(text::caption(if self.ed.doc.set.track_changes { "Track changes: on" } else { "" }))
            .push(text::caption(where_))
            .push(text::caption(self.status.clone()).width(Length::Fill))
            .push(button::icon(widget::icon::from_name("zoom-out-symbolic")).on_press(Message::Act(Action::ZoomOut)))
            .push(button::text(format!("{:.0} %", self.zoom * 100.0)).on_press(Message::Act(Action::ZoomReset)))
            .push(button::icon(widget::icon::from_name("zoom-in-symbolic")).on_press(Message::Act(Action::ZoomIn)))
            .into()
    }

    fn find_panel(&self) -> Element<'_, Message> {
        let n = self.hits.len();
        widget::Column::new()
            .spacing(12)
            .push(text_input("Find", &self.find).id(widget::Id::new("find")).on_input(Message::FindText).on_submit(|_| Message::FindNext(true)))
            .push(text_input("Replace with", &self.replace).on_input(Message::ReplaceText).on_submit(|_| Message::ReplaceOne))
            .push(widget::checkbox(self.case).label("Match case").on_toggle(Message::FindCase))
            .push(text::caption(if self.find.is_empty() { String::new() } else if n == 1 { "1 match".into() } else { format!("{n} matches") }))
            .push(widget::Row::new().spacing(8).push(button::standard("Previous").on_press(Message::FindNext(false))).push(button::suggested("Next").on_press(Message::FindNext(true))))
            .push(widget::Row::new().spacing(8).push(button::standard("Replace").on_press(Message::ReplaceOne)).push(button::standard("Replace all").on_press(Message::ReplaceAll)))
            .into()
    }

    fn story_text(&self, s: usize) -> String {
        self.ed.doc.stories.get(s).map(|st| st.blocks.iter().filter_map(|b| b.para()).map(|p| p.plain()).collect::<Vec<_>>().join("\n")).unwrap_or_default()
    }

    fn review_panel(&self) -> Element<'_, Message> {
        let d = &self.ed.doc;
        let mut col = widget::Column::new().spacing(12);
        col = col.push(widget::settings::item("Track changes", widget::toggler(d.set.track_changes).on_toggle(|_| Message::Act(Action::Track))));
        col = col.push(
            widget::Row::new()
                .spacing(8)
                .push(button::standard("Accept").on_press(Message::Act(Action::Accept)))
                .push(button::standard("Reject").on_press(Message::Act(Action::Reject))),
        );
        col = col.push(widget::Row::new().spacing(8).push(button::standard("Accept all").on_press(Message::Act(Action::AcceptAll))).push(button::standard("Reject all").on_press(Message::Act(Action::RejectAll))));
        col = col.push(widget::settings::item("Show markup", widget::toggler(self.eng.markup()).on_toggle(|_| Message::Act(Action::Markup))));
        col = col.push(divider::horizontal::default());
        // Comments still anchored somewhere in the text.
        let mut used = std::collections::BTreeSet::new();
        for s in 0..d.stories.len() {
            for (_, p) in d.paras(s) {
                for r in &p.runs {
                    if r.props.comment != 0 {
                        used.insert(r.props.comment);
                    }
                }
            }
        }
        if used.is_empty() {
            col = col.push(text::body("No comments. Select text and press Ctrl+Alt+M to add one."));
        }
        for id in used {
            let Some(c) = d.set.comments.get(id as usize - 1) else { continue };
            let head = format!("{}  ·  {}{}", c.author, c.date.get(..10).unwrap_or(&c.date), if c.resolved { "  ·  resolved" } else { "" });
            let mut card = widget::Column::new().spacing(4).push(text::heading(head)).push(text::body(self.story_text(c.story)));
            // Replies, oldest first.
            for r in d.set.comments.iter().filter(|r| r.parent == id) {
                card = card.push(
                    container(widget::Column::new().spacing(2).push(text::caption(format!("{}  ·  {}", r.author, r.date.get(..10).unwrap_or(&r.date)))).push(text::body(self.story_text(r.story))))
                        .padding([4, 0, 0, 16]),
                );
            }
            let card = card.push(
                widget::Row::new()
                    .spacing(8)
                    .push(button::text("Show").on_press(Message::GoComment(id as usize)))
                    .push(button::text("Reply").on_press(Message::Reply(id)))
                    .push(button::text(if c.resolved { "Reopen" } else { "Resolve" }).on_press(Message::Resolve(id, !c.resolved)))
                    .push(button::text("Delete").on_press(Message::DelComment(id))),
            );
            col = col.push(container(card).padding(10).width(Length::Fill).class(cosmic::theme::Container::Card));
        }
        col.into()
    }

    fn page_panel(&self) -> Element<'_, Message> {
        let sec = self.ed.doc.section_of(if self.story == 0 { self.ed.sel.focus.path[1] } else { 0 });
        let pg = &sec.page;
        let (w, h) = (pg.width.min(pg.height), pg.width.max(pg.height));
        let paper = PAPERS.iter().position(|p| (p.1 - w).abs() < 2.0 && (p.2 - h).abs() < 2.0);
        let names: Vec<String> = PAPERS.iter().map(|p| p.0.to_string()).collect();
        let cm = |v: f32| format!("{:.2}", v / 72.0 * 2.54);
        let mut col = widget::Column::new()
            .spacing(12)
            .push(widget::settings::item("Paper", widget::dropdown(names, paper, Message::Paper)))
            .push(widget::settings::item("Landscape", widget::toggler(pg.landscape()).on_toggle(Message::Landscape)));
        for (i, l) in ["Top margin (cm)", "Right margin (cm)", "Bottom margin (cm)", "Left margin (cm)"].iter().enumerate() {
            col = col.push(widget::settings::item(*l, text_input("", cm(pg.margin[i])).width(Length::Fixed(90.0)).on_input(move |s| Message::Margin(i, s))));
        }
        col = col
            .push(widget::settings::item("Hyphenation", widget::toggler(self.ed.doc.set.hyphenate).on_toggle(Message::Hyphenate)))
            .push(widget::Row::new().spacing(8).push(button::standard("Edit header").on_press(Message::Act(Action::Header))).push(button::standard("Edit footer").on_press(Message::Act(Action::Footer))));
        col.into()
    }

    fn info_panel(&self) -> Element<'_, Message> {
        let m = &self.ed.doc.set.meta;
        let (words, chars) = self.ed.doc.word_count();
        let paras = self.ed.doc.paras(0).len();
        widget::Column::new()
            .spacing(12)
            .push(text::caption("Title"))
            .push(text_input("", m.title.clone()).on_input(|s| Message::Meta(0, s)))
            .push(text::caption("Author"))
            .push(text_input("", m.author.clone()).on_input(|s| Message::Meta(1, s)))
            .push(text::caption("Subject"))
            .push(text_input("", m.subject.clone()).on_input(|s| Message::Meta(2, s)))
            .push(text::caption("Keywords"))
            .push(text_input("", m.keywords.clone()).on_input(|s| Message::Meta(3, s)))
            .push(divider::horizontal::default())
            .push(text::body(format!("Pages: {}\nWords: {words}\nCharacters: {chars}\nParagraphs: {paras}", self.layout.pages.len())))
            .into()
    }

    fn set_page(&mut self, f: impl Fn(&mut PageSetup)) {
        let block = if self.story == 0 { self.ed.sel.focus.path[1] } else { 0 };
        let si = self.ed.doc.set.sections.iter().position(|s| block <= s.end).unwrap_or(self.ed.doc.set.sections.len() - 1);
        self.ed.edit_settings(|s| f(&mut s.sections[si].page));
    }
}

impl cosmic::Application for App {
    type Executor = cosmic::executor::Default;
    type Flags = Option<PathBuf>;
    type Message = Message;
    const APP_ID: &'static str = "org.iskra.Writer";

    fn core(&self) -> &Core {
        &self.core
    }
    fn core_mut(&mut self) -> &mut Core {
        &mut self.core
    }

    fn init(core: Core, path: Option<PathBuf>) -> (Self, Task<Message>) {
        static UNTITLED: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let mut app = App {
            core,
            ed: Editor::new(Document::new()),
            eng: Engine::new(),
            layout: Arc::new(DocLayout::default()),
            laid: None,
            cache: Mutex::new(Cache::default()),
            zoom: 1.0,
            path: None,
            untitled: std::process::id() + UNTITLED.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            recovery: None,
            autosaved: 0,
            caret_on: true,
            goal_x: None,
            view_y: 0.0,
            view_h: 800.0,
            story: 0,
            panel: None,
            dialog: None,
            pop: None,
            find: String::new(),
            replace: String::new(),
            case: false,
            hits: Vec::new(),
            fonts: Vec::new(),
            styles: Vec::new(),
            status: String::new(),
            key_binds: key_binds(),
            title: String::new(),
            spell: crate::spell::Spell::new(|| {}),
            spell_on: true,
            spell_cache: Mutex::new(HashMap::new()),
        };
        app.refresh_styles();
        app.relayout();
        let mut tasks = vec![app.set_title(), widget::text_input::focus(PAGE_ID.clone())];
        // Files left over from a crash come first.
        let rec = io::recoverable();
        if let Some(p) = path {
            tasks.push(app.open_path(p));
        }
        if !rec.is_empty() {
            app.dialog = Some(Dialog::Recover(rec));
        }
        (app, Task::batch(tasks))
    }

    fn header_start(&self) -> Vec<Element<'_, Message>> {
        use menu::Item as I;
        let b = |l: &'static str, a: Action| I::Button(l, None, a);
        let in_table = self.ed.table_at().is_some();
        let tb = |l: &'static str, a: Action| if in_table { I::Button(l, None, a) } else { I::ButtonDisabled(l, None, a) };
        vec![
            widget::responsive_menu_bar()
                .item_height(menu::ItemHeight::Dynamic(36))
                .item_width(menu::ItemWidth::Uniform(280))
                .spacing(4.0)
                .into_element(
                    &self.core,
                    &self.key_binds,
                    MENU_ID.clone(),
                    Message::Surface,
                    vec![
                        (
                            "File",
                            vec![
                                b("New", Action::New),
                                b("Open…", Action::Open),
                                I::Divider,
                                b("Save", Action::Save),
                                b("Save as…", Action::SaveAs),
                                I::Folder("Export", vec![b("PDF…", Action::ExportPdf), b("Markdown…", Action::ExportMd), b("Plain text…", Action::ExportTxt)]),
                                I::Divider,
                                b("Properties", Action::Info),
                                I::Divider,
                                b("Quit", Action::Quit),
                            ],
                        ),
                        (
                            "Edit",
                            vec![
                                b("Undo", Action::Undo),
                                b("Redo", Action::Redo),
                                I::Divider,
                                b("Cut", Action::Cut),
                                b("Copy", Action::Copy),
                                b("Paste", Action::Paste),
                                b("Paste as plain text", Action::PastePlain),
                                b("Select all", Action::SelectAll),
                                I::Divider,
                                b("Find…", Action::Find),
                                b("Replace…", Action::Replace),
                            ],
                        ),
                        (
                            "View",
                            vec![
                                b("Zoom in", Action::ZoomIn),
                                b("Zoom out", Action::ZoomOut),
                                b("Actual size", Action::ZoomReset),
                                I::Divider,
                                b("Comments and changes", Action::Review),
                            ],
                        ),
                        (
                            "Insert",
                            vec![
                                b("Table…", Action::InsertTable),
                                b("Image…", Action::InsertImage),
                                b("Link…", Action::Link),
                                I::Divider,
                                b("Page break", Action::PageBreak),
                                b("Section break (next page)", Action::SectionBreak(false)),
                                b("Section break (continuous)", Action::SectionBreak(true)),
                                b("Footnote…", Action::Footnote),
                                b("Endnote…", Action::Endnote),
                                b("Cross-reference…", Action::CrossRef),
                                b("Comment…", Action::Comment),
                                I::Divider,
                                b("Page number", Action::PageNum),
                                b("Page count", Action::PageCount),
                                b("Table of contents", Action::Toc),
                                I::Divider,
                                b("Header", Action::Header),
                                b("Footer", Action::Footer),
                            ],
                        ),
                        (
                            "Format",
                            vec![
                                b("Bold", Action::Bold),
                                b("Italic", Action::Italic),
                                b("Underline", Action::Underline),
                                b("Strikethrough", Action::Strike),
                                b("Superscript", Action::Super),
                                b("Subscript", Action::Sub),
                                b("Clear formatting", Action::ClearFormat),
                                I::Divider,
                                I::Folder(
                                    "Style",
                                    vec![b("Normal", Action::Heading(0)), b("Heading 1", Action::Heading(1)), b("Heading 2", Action::Heading(2)), b("Heading 3", Action::Heading(3))],
                                ),
                                I::Folder("Align", vec![b("Left", Action::Left), b("Centre", Action::Center), b("Right", Action::Right), b("Justify", Action::Justify)]),
                                b("Bullets", Action::Bullets),
                                b("Numbering", Action::Numbers),
                                b("Increase indent", Action::Indent),
                                b("Decrease indent", Action::Outdent),
                                I::Divider,
                                b("Page setup…", Action::PageSetup),
                            ],
                        ),
                        (
                            "Table",
                            vec![
                                b("Insert table…", Action::InsertTable),
                                I::Divider,
                                tb("Row above", Action::RowAbove),
                                tb("Row below", Action::RowBelow),
                                tb("Column left", Action::ColLeft),
                                tb("Column right", Action::ColRight),
                                I::Divider,
                                tb("Merge cells", Action::Merge),
                                tb("Split cell", Action::Split),
                                I::Divider,
                                tb("Delete row", Action::DelRow),
                                tb("Delete column", Action::DelCol),
                                tb("Delete table", Action::DelTable),
                            ],
                        ),
                        (
                            "Review",
                            vec![
                                I::CheckBox("Check spelling", None, self.spell_on, Action::Spelling),
                                I::CheckBox("Track changes", None, self.ed.doc.set.track_changes, Action::Track),
                                I::CheckBox("Show markup", None, self.eng.markup(), Action::Markup),
                                b("Accept change", Action::Accept),
                                b("Reject change", Action::Reject),
                                b("Accept all", Action::AcceptAll),
                                b("Reject all", Action::RejectAll),
                                I::Divider,
                                b("New comment…", Action::Comment),
                                b("Comments and changes", Action::Review),
                            ],
                        ),
                    ],
                ),
        ]
    }

    fn context_drawer(&self) -> Option<context_drawer::ContextDrawer<'_, Message>> {
        if !self.core.window.show_context {
            return None;
        }
        let (title, content) = match self.panel? {
            Panel::Find => ("Find and replace", self.find_panel()),
            Panel::Review => ("Comments and changes", self.review_panel()),
            Panel::Page => ("Page setup", self.page_panel()),
            Panel::Info => ("Properties", self.info_panel()),
        };
        Some(context_drawer::context_drawer(content, Message::Panel(None)).title(title))
    }

    fn dialog(&self) -> Option<Element<'_, Message>> {
        let d = self.dialog.as_ref()?;
        let ok = |l: &'static str| button::suggested(l).on_press(Message::DialogOk);
        let cancel = button::standard("Cancel").on_press(Message::DialogCancel);
        let field = |i: usize, label: &'static str, v: &str| text_input(label, v.to_string()).on_input(move |s| Message::Field(i, s)).on_submit(|_| Message::DialogOk);
        Some(match d {
            Dialog::Files(b) => b.view(Message::Files),
            Dialog::Table { rows, cols } => widget::dialog()
                .title("Insert table")
                .control(widget::Row::new().spacing(12).push(widget::Column::new().push(text::caption("Rows")).push(field(0, "Rows", rows))).push(widget::Column::new().push(text::caption("Columns")).push(field(1, "Columns", cols))))
                .primary_action(ok("Insert"))
                .secondary_action(cancel)
                .into(),
            Dialog::Comment(t) => widget::dialog().title("New comment").control(field(0, "Comment", t)).primary_action(ok("Add")).secondary_action(cancel).into(),
            Dialog::Footnote(t) => widget::dialog().title("Footnote").control(field(0, "Footnote text", t)).primary_action(ok("Insert")).secondary_action(cancel).into(),
            Dialog::Reply(_, t) => widget::dialog().title("Reply").control(field(0, "Reply", t)).primary_action(ok("Reply")).secondary_action(cancel).into(),
            Dialog::Endnote(t) => widget::dialog().title("Endnote").control(field(0, "Endnote text", t)).primary_action(ok("Insert")).secondary_action(cancel).into(),
            Dialog::Link(t) => widget::dialog()
                .title("Link")
                .body("Address for the selected text (empty removes the link).")
                .control(field(0, "https://", t))
                .primary_action(ok("Apply"))
                .secondary_action(cancel)
                .into(),
            Dialog::Unsaved(_) => widget::dialog()
                .title(format!("Save changes to “{}”?", self.doc_name()))
                .body("Your changes will be lost if you don't save them.")
                .primary_action(button::suggested("Save").on_press(Message::SaveThen))
                .secondary_action(cancel)
                .tertiary_action(button::destructive("Don't save").on_press(Message::Discard))
                .into(),
            Dialog::Recover(files) => {
                let mut col = widget::Column::new().spacing(8);
                for (i, (f, orig)) in files.iter().enumerate() {
                    let name = orig.as_ref().unwrap_or(f).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    col = col.push(button::text(format!("Recover “{name}”")).on_press(Message::Recover(i)));
                }
                widget::dialog()
                    .title("Recover documents")
                    .body("Iskra Writer closed before these documents were saved.")
                    .control(col)
                    .primary_action(button::standard("Discard all").on_press(Message::Discard))
                    .secondary_action(button::standard("Later").on_press(Message::DialogCancel))
                    .into()
            }
            Dialog::Spell { word, suggestions, .. } => {
                let mut col = widget::Column::new().spacing(4);
                if suggestions.is_empty() {
                    col = col.push(text::body("No suggestions"));
                }
                for s in suggestions {
                    col = col.push(button::text(s.clone()).on_press(Message::SpellFix(s.clone())));
                }
                widget::dialog()
                    .title(format!("“{word}”"))
                    .control(col)
                    .primary_action(button::standard("Add to dictionary").on_press(Message::SpellAdd))
                    .secondary_action(cancel)
                    .into()
            }
            Dialog::CrossRef => {
                // Headings (and other bookmarked paragraphs) of the body.
                let mut col = widget::Column::new().spacing(4);
                let mut any = false;
                for (i, b) in self.ed.doc.body().iter().enumerate() {
                    let Some(p) = b.para() else { continue };
                    let marked = p.runs.iter().any(|r| matches!(r.obj, Some(Inline::Bookmark(_))));
                    let lvl = self.ed.doc.resolve_para(p).0.outline;
                    if lvl.is_none() && !marked {
                        continue;
                    }
                    let t: String = p.plain().trim().chars().filter(|c| *c != '\u{FFFC}').take(48).collect();
                    if t.is_empty() {
                        continue;
                    }
                    any = true;
                    let indent = "    ".repeat(lvl.unwrap_or(0).min(4) as usize);
                    col = col.push(
                        widget::Row::new()
                            .spacing(8)
                            .align_y(cosmic::iced::Alignment::Center)
                            .push(widget::text(format!("{indent}{t}")).width(cosmic::iced::Length::Fill))
                            .push(button::text("Text").on_press(Message::CrossRef(i, false)))
                            .push(button::text("Page").on_press(Message::CrossRef(i, true))),
                    );
                }
                if !any {
                    col = col.push(text::body("No headings to refer to."));
                }
                widget::dialog()
                    .title("Cross-reference")
                    .body("Insert a heading's text or its page number. It stays current as the document changes.")
                    .control(widget::scrollable(col).height(cosmic::iced::Length::Fixed(320.0)))
                    .secondary_action(cancel)
                    .into()
            }
            Dialog::Error(e) => widget::dialog().title("Something went wrong").body(e.clone()).primary_action(button::suggested("OK").on_press(Message::DialogCancel)).into(),
        })
    }

    fn footer(&self) -> Option<Element<'_, Message>> {
        Some(self.status_bar())
    }

    /// Only the main window's close quits (menus and popups are windows too).
    fn on_close_requested(&self, id: cosmic::iced::window::Id) -> Option<Message> {
        (self.core.main_window_id() == Some(id)).then_some(Message::Close)
    }

    fn on_escape(&mut self) -> Task<Message> {
        if self.dialog.is_some() {
            self.dialog = None;
        } else if self.pop.is_some() {
            self.pop = None;
        } else if self.core.window.show_context {
            self.core.window.show_context = false;
            self.hits.clear();
        } else if self.story != 0 {
            self.leave_story();
        }
        Task::none()
    }

    fn subscription(&self) -> Subscription<Message> {
        use cosmic::iced::event::{self, Event, Status};
        use cosmic::iced::keyboard::Event as K;
        Subscription::batch([
            cosmic::iced::time::every(Duration::from_millis(530)).map(|_| Message::Blink),
            cosmic::iced::time::every(Duration::from_secs(20)).map(|_| Message::Autosave),
            event::listen_with(|e, status, _| match e {
                Event::Keyboard(K::KeyPressed { key, physical_key, modifiers, .. }) if status == Status::Ignored => Some(Message::Key(key, Some(physical_key), modifiers)),
                _ => None,
            }),
        ])
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Act(a) => return self.act(a),
            Message::Input(i) => return self.on_input(i),
            Message::Key(key, phys, mods) => {
                if self.dialog.is_some() {
                    return Task::none();
                }
                // Cmd on a Mac keyboard works as Ctrl.
                let mut m = mods;
                if m.logo() {
                    m.insert(Modifiers::CTRL);
                    m.remove(Modifiers::LOGO);
                }
                let hit = self.key_binds.iter().find(|(kb, _)| kb.matches(m, &key, phys.as_ref())).map(|(_, a)| *a);
                if let Some(a) = hit {
                    return self.act(a);
                }
            }
            Message::Surface(a) => return cosmic::task::message(cosmic::Action::Surface(a)),
            Message::Blink => {
                self.caret_on = !self.caret_on;
            }
            Message::Autosave => {
                if self.ed.modified() && self.ed.generation != self.autosaved {
                    match io::write_recovery(&self.ed.doc, self.path.as_deref(), self.untitled) {
                        Ok(p) => {
                            self.recovery = Some(p);
                            self.autosaved = self.ed.generation;
                        }
                        Err(e) => self.status = format!("Autosave failed: {e}"),
                    }
                }
            }
            Message::Scrolled(v) => {
                self.view_y = v.absolute_offset().y;
                self.view_h = v.bounds().height;
            }
            Message::Style(i) => {
                if let Some((id, _)) = self.styles.get(i).cloned() {
                    self.ed.set_style(&id);
                    return self.after_edit();
                }
            }
            Message::Font(i) => {
                if let Some(f) = self.fonts.get(i) {
                    let f: Arc<str> = f.as_str().into();
                    self.ed.set_char(move |c| c.font = Some(f.clone()));
                    return self.after_edit();
                }
            }
            Message::Size(i) => {
                let z: f32 = SIZES[i].parse().unwrap_or(11.0);
                self.ed.set_char(move |c| c.size = Some(z));
                return self.after_edit();
            }
            Message::Color(c) => {
                self.pop = None;
                self.ed.set_char(move |p| p.color = c);
                return self.after_edit();
            }
            Message::Highlight(c) => {
                self.pop = None;
                self.ed.set_char(move |p| p.highlight = c);
                return self.after_edit();
            }
            Message::Pop(p) => self.pop = p,
            Message::Panel(p) => {
                match p {
                    Some(p) => return self.show_panel(p),
                    None => self.core.window.show_context = false,
                }
                self.hits.clear();
            }
            Message::FindText(t) => {
                self.find = t;
                self.hits = if self.find.is_empty() { Vec::new() } else { self.ed.find(&self.find, self.case) };
            }
            Message::ReplaceText(t) => self.replace = t,
            Message::FindCase(c) => {
                self.case = c;
                self.hits = self.ed.find(&self.find, self.case);
            }
            Message::FindNext(fwd) => return self.find_step(fwd),
            Message::ReplaceOne => {
                let cur = self.ed.selected_text();
                let matches = if self.case { cur == self.find } else { cur.to_lowercase() == self.find.to_lowercase() };
                if matches && !self.find.is_empty() {
                    let r = self.replace.clone();
                    self.ed.insert_text(&r);
                    self.relayout();
                }
                return self.find_step(true);
            }
            Message::ReplaceAll => {
                let n = self.ed.replace_all(&self.find.clone(), &self.replace.clone(), self.case);
                self.status = format!("Replaced {n}");
                return self.after_edit();
            }
            Message::Files(m) => {
                let Some(Dialog::Files(b)) = &mut self.dialog else { return Task::none() };
                let purpose = b.purpose;
                match b.update(m) {
                    files::Outcome::None => {}
                    files::Outcome::Cancel => self.dialog = None,
                    files::Outcome::Chosen(p) => {
                        self.dialog = None;
                        match purpose {
                            Purpose::Open | Purpose::OpenPdf => return self.open_path(p),
                            Purpose::Image => match std::fs::read(&p) {
                                Ok(bytes) => {
                                    let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "image.png".into());
                                    if let Err(e) = self.ed.insert_image(&name, bytes) {
                                        self.dialog = Some(Dialog::Error(e));
                                    }
                                    return self.after_edit();
                                }
                                Err(e) => self.dialog = Some(Dialog::Error(e.to_string())),
                            },
                            _ => {
                                if let Err(e) = self.save_to(p) {
                                    self.dialog = Some(Dialog::Error(e));
                                }
                                return self.set_title();
                            }
                        }
                    }
                }
            }
            Message::Field(i, s) => match &mut self.dialog {
                Some(Dialog::Table { rows, cols }) => *if i == 0 { rows } else { cols } = s,
                Some(Dialog::Comment(t) | Dialog::Link(t) | Dialog::Footnote(t) | Dialog::Endnote(t) | Dialog::Reply(_, t)) => *t = s,
                _ => {}
            },
            Message::DialogOk => {
                match self.dialog.take() {
                    Some(Dialog::Table { rows, cols }) => {
                        let (r, c) = (rows.trim().parse().unwrap_or(3usize).clamp(1, 200), cols.trim().parse().unwrap_or(3usize).clamp(1, 40));
                        self.ed.insert_table(r, c);
                    }
                    Some(Dialog::Comment(t)) if !t.trim().is_empty() => {
                        if self.ed.sel.is_empty() {
                            self.ed.select_word();
                        }
                        self.ed.add_comment(t.trim());
                        self.panel = Some(Panel::Review);
                        self.core.window.show_context = true;
                    }
                    Some(Dialog::Footnote(t)) => self.ed.insert_footnote(t.trim()),
                    Some(Dialog::Endnote(t)) => self.ed.insert_note(t.trim(), true),
                    Some(Dialog::Reply(id, t)) if !t.trim().is_empty() => self.ed.reply_comment(id, t.trim()),
                    Some(Dialog::Link(t)) => {
                        let t = t.trim().to_string();
                        if self.ed.sel.is_empty() && !t.is_empty() {
                            self.ed.insert_text(&t);
                            let end = self.ed.sel.focus.clone();
                            self.ed.sel = Sel { anchor: Pos { path: end.path.clone(), off: end.off - t.len() }, focus: end };
                        }
                        let link: Option<Arc<str>> = (!t.is_empty()).then(|| t.as_str().into());
                        self.ed.set_char(move |c| {
                            c.link = link.clone();
                            c.style = link.as_ref().map(|_| "Hyperlink".into());
                        });
                    }
                    other => self.dialog = other,
                }
                return self.after_edit();
            }
            Message::DialogCancel => self.dialog = None,
            Message::Discard => match self.dialog.take() {
                Some(Dialog::Unsaved(t)) => {
                    self.ed.saved_generation = self.ed.generation;
                    return self.then(t);
                }
                Some(Dialog::Recover(files)) => files.iter().for_each(|(f, _)| io::drop_recovery(f)),
                _ => {}
            },
            Message::SaveThen => {
                if let Some(Dialog::Unsaved(t)) = self.dialog.take() {
                    if self.save() {
                        return self.then(t);
                    }
                    // Save as… is open: the pending step is dropped (the user saves, then repeats it).
                }
            }
            Message::Recover(i) => {
                if let Some(Dialog::Recover(mut files)) = self.dialog.take() {
                    let (f, orig) = files.remove(i);
                    match io::docx::read(&std::fs::read(&f).unwrap_or_default()) {
                        Ok(d) => {
                            self.load(d, orig);
                            self.ed.saved_generation = u64::MAX;
                            // Keep the recovery file until the document is saved.
                            self.recovery = Some(f);
                            self.status = "Recovered: save to keep it".into();
                        }
                        Err(e) => self.dialog = Some(Dialog::Error(e)),
                    }
                    if !files.is_empty() && self.dialog.is_none() {
                        self.dialog = Some(Dialog::Recover(files));
                    }
                    return self.after_edit();
                }
            }
            Message::Pasted(Some(c)) => {
                for (k, v) in c.media {
                    self.ed.doc.media.entry(k.as_str().into()).or_insert_with(|| Arc::new(v));
                }
                self.ed.paste(c.blocks);
                return self.after_edit();
            }
            Message::Pasted(None) => return cosmic::iced::clipboard::read().map(|t| cosmic::Action::App(Message::PastedText(t))),
            Message::PastedText(Some(t)) => {
                self.ed.insert_text(&t.replace("\r\n", "\n"));
                return self.after_edit();
            }
            Message::PastedText(None) => {}
            Message::Paper(i) => {
                let (_, w, h) = PAPERS[i];
                self.set_page(|p| {
                    let land = p.landscape();
                    (p.width, p.height) = if land { (h, w) } else { (w, h) };
                });
                return self.after_edit();
            }
            Message::Landscape(on) => {
                self.set_page(|p| {
                    if p.landscape() != on {
                        std::mem::swap(&mut p.width, &mut p.height);
                    }
                });
                return self.after_edit();
            }
            Message::Margin(i, s) => {
                if let Ok(v) = s.trim().replace(',', ".").parse::<f32>() {
                    if (0.0..20.0).contains(&v) {
                        self.set_page(|p| p.margin[i] = v / 2.54 * 72.0);
                        return self.after_edit();
                    }
                }
            }
            Message::Hyphenate(on) => {
                self.ed.edit_settings(|s| s.hyphenate = on);
                return self.after_edit();
            }
            Message::Meta(i, s) => {
                self.ed.edit_settings(|set| {
                    let m = &mut set.meta;
                    *[&mut m.title, &mut m.author, &mut m.subject, &mut m.keywords][i] = s;
                });
                return self.set_title();
            }
            Message::GoComment(id) => {
                for s in 0..self.ed.doc.stories.len() {
                    let found = self.ed.doc.paras(s).into_iter().find_map(|(path, p)| p.spans().find(|(_, r)| r.props.comment as usize == id).map(|(o, r)| (path, o, o + r.len)));
                    if let Some((path, a, b)) = found {
                        self.story = s;
                        self.ed.sel = Sel { anchor: Pos { path: path.clone(), off: a }, focus: Pos { path, off: b } };
                        return self.reveal();
                    }
                }
            }
            Message::Reply(id) => self.dialog = Some(Dialog::Reply(id, String::new())),
            Message::Resolve(id, on) => {
                self.ed.resolve_comment(id, on);
                return self.after_edit();
            }
            Message::DelComment(id) => {
                self.ed.delete_comment(id);
                return self.after_edit();
            }
            Message::Close => return self.guard(Then::Quit),
            Message::Zoom(z) => self.zoom = z,
            Message::CrossRef(block, page) => {
                self.dialog = None;
                self.ed.insert_cross_ref(block, page);
                return self.after_edit();
            }
            Message::SpellFix(w) => {
                if let Some(Dialog::Spell { sel, .. }) = self.dialog.take() {
                    self.ed.sel = sel;
                    self.ed.insert_text(&w);
                    return self.after_edit();
                }
            }
            Message::SpellAdd => {
                if let Some(Dialog::Spell { word, .. }) = self.dialog.take() {
                    self.spell.add_word(&word);
                }
            }
            Message::SpellToggle(on) => self.spell_on = on,
        }
        Task::none()
    }

    fn view(&self) -> Element<'_, Message> {
        let pages = PageView { layout: &self.layout, media: &self.ed.doc.media, cache: &self.cache, zoom: self.zoom, overlay: self.overlay(), hide: self.dialog.is_some(), on_input: Box::new(Message::Input), id: PAGE_ID.clone() };
        let area = widget::scrollable(Element::from(pages)).id(SCROLL_ID.clone()).on_scroll(Message::Scrolled).width(Length::Fill).height(Length::Fill);
        let bg = container(area).width(Length::Fill).height(Length::Fill).class(cosmic::theme::Container::custom(|t| container::Style {
            background: Some(Color::from(t.cosmic().bg_component_color()).into()),
            ..Default::default()
        }));
        widget::Column::new().push(self.toolbar()).push(divider::horizontal::default()).push(bg).into()
    }
}
