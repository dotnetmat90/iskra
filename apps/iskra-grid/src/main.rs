//! Iskra Grid: a spreadsheet. `iskra-grid [FILE]`. AI agents drive it through
//! $XDG_RUNTIME_DIR/iskra-grid.sock (ipc.rs), which iskra-agent's grid_* tools will use (T5.10).
//!
//!   iskra-grid shot OUT.png [rows N] [row R] [size WxH]   a screenshot without a window
//!   iskra-grid bench-scroll [rows N] [frames N]           PageDown through a big sheet
//!   iskra-grid demo [ROWS]                                the window, with ROWS rows of numbers

mod cf;
mod chart;
mod print;
mod templates;
#[cfg(test)]
#[path = "../../iskra-pdf/src/render.rs"]
#[allow(dead_code)]
mod pdfread;
mod cli;
mod data;
mod clipboard;
mod format;
mod io;
#[allow(dead_code)]
#[path = "../../iskra-writer/src/ui/files.rs"]
mod files;
mod formula;
mod i18n;
#[path = "../../iskra-photos/src/ipc.rs"]
mod ipc;
mod layout;
mod model;
mod nav;
mod numfmt;
mod render;
#[path = "../../iskra-photos/src/style.rs"]
mod style;
mod ui;

use cosmic::app::{Core, Task};
use cosmic::iced::keyboard::{Key, Modifiers, key::Named};
use cosmic::iced::{Alignment, Length, Subscription};
use cosmic::widget::{self, text_input};
use cosmic::{Application, ApplicationExt, Element, executor};
use format::Locale;
use i18n::{tr, trf};
use model::{Doc, Input, MAX_COLS, MAX_ROWS, Op, Pos, Range, Sheet, Value, parse_input};
use nav::Dir;
use serde_json::{Value as Json, json};
use std::sync::LazyLock;
use style::Kind;
use ui::grid::{Event, GridView};

static GRID_ID: LazyLock<widget::Id> = LazyLock::new(|| widget::Id::new("grid"));
static BAR_ID: LazyLock<widget::Id> = LazyLock::new(|| widget::Id::new("bar"));

// Lucide (ISC) icons that style.rs does not have yet.
const BOLD: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#000" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M6 12h9a4 4 0 0 1 0 8H7a1 1 0 0 1-1-1V5a1 1 0 0 1 1-1h7a4 4 0 0 1 0 8"/></svg>"##;
const ITALIC: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#000" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><line x1="19" x2="10" y1="4" y2="4"/><line x1="14" x2="5" y1="20" y2="20"/><line x1="15" x2="9" y1="4" y2="20"/></svg>"##;
const SORT_ASC: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#000" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="m3 8 4-4 4 4"/><path d="M7 4v16"/><path d="M11 12h4"/><path d="M11 16h7"/><path d="M11 20h10"/></svg>"##;
const SORT_DESC: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#000" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="m3 16 4 4 4-4"/><path d="M7 20V4"/><path d="M11 4h10"/><path d="M11 8h7"/><path d="M11 12h4"/></svg>"##;
const FILTER: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#000" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M22 3H2l8 9.46V19l4 2v-8.54z"/></svg>"##;
const FREEZE_ROW: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#000" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><rect x="3" y="3" width="18" height="18" rx="2"/><path d="M3 9h18"/></svg>"##;
const FREEZE_COL: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#000" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><rect x="3" y="3" width="18" height="18" rx="2"/><path d="M9 3v18"/></svg>"##;
const ERASER: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#000" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="m7 21-4.3-4.3c-1-1-1-2.5 0-3.4l9.6-9.6c1-1 2.5-1 3.4 0l5.6 5.6c1 1 1 2.5 0 3.4L13 21"/><path d="M22 21H7"/><path d="m5 11 9 9"/></svg>"##;

fn main() -> cosmic::iced::Result {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("shot") => done(cli::shot(&args[1..])),
        Some("bench-scroll") => done(cli::bench_scroll(&args[1..])),
        Some("convert") => done(cli::convert(&args[1..])),
        Some("roundtrip") => done(cli::roundtrip(&args[1..])),
        Some("pdf") => done(cli::pdf(&args[1..])),
        Some("open-bench") => done(cli::open_bench(&args[1..])),
        Some("template") => done(cli::template(&args[1..])),
        Some("-h" | "--help") => {
            eprintln!("usage: iskra-grid [FILE]\n       iskra-grid shot OUT.png [rows N] [row R] [size WxH]\n       iskra-grid bench-scroll [rows N] [frames N]\n       iskra-grid demo [ROWS]\n       iskra-grid convert IN OUT\n       iskra-grid roundtrip FILE.xlsx...\n       iskra-grid pdf IN OUT.pdf\n       iskra-grid template budget|invoice|timesheet|gradebook OUT.(xlsx|ods|csv|pdf)");
            Ok(())
        }
        _ => {
            let template = args.iter().position(|a| a == "--template").and_then(|i| args.get(i + 1)).cloned();
            let flags = Flags { template, demo: (args.first().map(String::as_str) == Some("demo")).then(|| args.get(1).and_then(|v| v.parse().ok()).unwrap_or(1_000_000)), file: args.first().filter(|a| !a.starts_with('-') && *a != "demo").map(|a| ipc::expand(a)) };
            cosmic::app::run::<App>(style::settings(1180., 780.), flags)
        }
    }
}

fn done(r: Result<(), String>) -> cosmic::iced::Result {
    if let Err(e) = r {
        eprintln!("iskra-grid: {e}");
        std::process::exit(1);
    }
    Ok(())
}

#[derive(Clone, Default)]
struct Flags {
    demo: Option<u32>,
    file: Option<std::path::PathBuf>,
    /// A template id to start from (`--template budget`).
    template: Option<String>,
}

/// Where one sheet is scrolled and what is selected in it.
#[derive(Clone, Copy)]
struct SheetView {
    scroll: (f64, f64),
    /// The active cell, and the opposite corner of the selection.
    anchor: Pos,
    cursor: Pos,
}

impl SheetView {
    fn new() -> SheetView {
        SheetView { scroll: (0.0, 0.0), anchor: Pos::default(), cursor: Pos::default() }
    }
    fn sel(&self) -> Range {
        Range::new(self.anchor, self.cursor)
    }
}

struct Edit {
    text: String,
    /// In chars.
    caret: usize,
}

struct App {
    core: Core,
    doc: Doc,
    sheet: usize,
    views: Vec<SheetView>,
    /// The grid widget's size.
    size: (f32, f32),
    edit: Option<Edit>,
    loc: Locale,
    /// A header edge being dragged: (column?, index, the size before).
    resizing: Option<(bool, u32, Option<f64>)>,
    rename: Option<String>,
    /// What is typed in the name box, until Enter.
    goto: Option<String>,
    names: Vec<String>,
    /// What is typed in the filter bar for the active column.
    filter_input: String,
    /// The file the document came from or was last saved to.
    path: Option<std::path::PathBuf>,
    /// The Open / Save as chooser (Writer's, shared).
    dialog: Option<files::Browser>,
}

#[derive(Clone, Debug)]
enum Msg {
    SortAsc,
    SortDesc,
    ToggleFilter,
    FilterInput(String),
    FilterSubmit,
    FreezeRow,
    FreezeCol,
    Grid(Event),
    Agent(ipc::Req),
    Files(files::Msg),
    Undo,
    Redo,
    Bold,
    Italic,
    Underline,
    Clear,
    AddSheet,
    DeleteSheet,
    RenameStart,
    RenameInput(String),
    RenameDone,
    SelectSheet(usize),
    Bar(String),
    BarSubmit,
    Goto(String),
    GotoSubmit,
}

impl App {
    fn sv(&self) -> &SheetView {
        &self.views[self.sheet]
    }
    fn sv_mut(&mut self) -> &mut SheetView {
        &mut self.views[self.sheet]
    }
    fn sheet(&self) -> &Sheet {
        &self.doc.wb.sheets[self.sheet]
    }
    fn area(&self) -> (f64, f64) {
        (((self.size.0 - render::HEADER_W).max(0.0)) as f64, ((self.size.1 - render::HEADER_H).max(0.0)) as f64)
    }

    /// The block of data the selection stands in: the selection itself when it is more than one
    /// cell, else everything from A1 to the last used cell.
    fn region(&self) -> Option<Range> {
        let sel = self.sv().sel();
        if !sel.is_one() {
            return Some(sel);
        }
        self.sheet().used().map(|u| Range::new(Pos::new(0, 0), u))
    }

    /// Sorts the region by the active column; the first row is a header when it is all text and
    /// the row under it is not.
    fn sort(&mut self, asc: bool) {
        let Some(r) = self.region() else { return };
        let s = self.sheet();
        let texts = |row: u32| (r.a.col..=r.b.col).filter(|&c| matches!(s.value(Pos::new(row, c)), Value::Text(_))).count();
        let width = (r.b.col - r.a.col + 1) as usize;
        let header = r.rows() > 1 && texts(r.a.row) == width && texts(r.a.row + 1) < width;
        let col = self.sv().anchor.col.clamp(r.a.col, r.b.col);
        if let Some(op) = data::sort(&self.doc, self.sheet, r, &[data::SortKey { col, asc }], header) {
            self.exec(vec![op]);
        }
    }

    fn sync(&mut self) {
        let n = self.doc.wb.sheets.len();
        self.views.resize(n, SheetView::new());
        self.sheet = self.sheet.min(n - 1);
        self.names = self.doc.wb.sheets.iter().map(|s| s.name.clone()).collect();
    }

    fn clamp_scroll(&mut self) {
        let (aw, ah) = self.area();
        let s = &self.doc.wb.sheets[self.sheet];
        let max = ((s.cols.total() - aw).max(0.0), (s.rows.total() - ah).max(0.0));
        let v = &mut self.views[self.sheet];
        v.scroll = (v.scroll.0.clamp(0.0, max.0), v.scroll.1.clamp(0.0, max.1));
    }

    fn scroll_by(&mut self, dx: f64, dy: f64) {
        let v = self.sv_mut();
        v.scroll.0 += dx;
        v.scroll.1 += dy;
        self.clamp_scroll();
    }

    /// Scrolls so that the cell is fully visible.
    fn reveal(&mut self, p: Pos) {
        let (aw, ah) = self.area();
        let s = &self.doc.wb.sheets[self.sheet];
        let (sx, sy) = self.views[self.sheet].scroll;
        // The scrolling part starts after the frozen rows and columns; a frozen cell is always in view.
        let (fw, fh) = render::frozen_px(s);
        let sx = if p.col < s.freeze.1 { sx } else { (s.cols.reveal(p.col, sx + fw, (aw - fw).max(1.0)) - fw).max(0.0) };
        let sy = if p.row < s.freeze.0 { sy } else { (s.rows.reveal(p.row, sy + fh, (ah - fh).max(1.0)) - fh).max(0.0) };
        self.views[self.sheet].scroll = (sx, sy);
        self.clamp_scroll();
    }

    fn select(&mut self, anchor: Pos, cursor: Pos) {
        let v = self.sv_mut();
        v.anchor = anchor;
        v.cursor = cursor;
    }

    /// Moves the active cell (or, with Shift, the free corner of the selection).
    fn go(&mut self, d: Dir, ctrl: bool, shift: bool) {
        let v = *self.sv();
        let from = if shift { v.cursor } else { v.anchor };
        let to = if ctrl { nav::data_edge(self.sheet(), from, d) } else { nav::step(from, d) };
        if shift {
            self.sv_mut().cursor = to;
        } else {
            self.select(to, to);
        }
        self.reveal(to);
    }

    fn page(&mut self, down: bool, shift: bool) {
        let rows = ((self.area().1 / self.sheet().rows.default).floor() as u32).max(1);
        let v = *self.sv();
        let from = if shift { v.cursor } else { v.anchor };
        let to = Pos::new(if down { (from.row + rows).min(MAX_ROWS - 1) } else { from.row.saturating_sub(rows) }, from.col);
        if shift {
            self.sv_mut().cursor = to;
        } else {
            self.select(to, to);
        }
        // The view moves by the same distance, so the cursor keeps its place on the screen.
        let dy = self.sheet().rows.pos(to.row) - self.sheet().rows.pos(from.row);
        self.scroll_by(0.0, dy);
        self.reveal(to);
    }

    /// What editing the cell starts with: the formula, or the value as typed.
    fn raw(&self, p: Pos) -> String {
        let s = self.sheet();
        if let Some(f) = s.formula(p) {
            return format!("={}", f.src);
        }
        match s.value(p) {
            Value::Num(n) => {
                let t = format::general(*n, 16);
                if self.loc.decimal == ',' { t.replace('.', ",") } else { t }
            }
            v => format::display(v, &Default::default(), &self.loc),
        }
    }

    fn start_edit(&mut self, text: String) {
        let caret = text.chars().count();
        self.edit = Some(Edit { text, caret });
    }

    fn exec(&mut self, ops: Vec<Op>) {
        let touched = self.doc.exec(ops);
        self.sync();
        let _ = touched;
    }

    /// Puts the edit in the cell. Returns false when there was none.
    fn commit(&mut self) -> bool {
        let Some(e) = self.edit.take() else { return false };
        let p = self.sv().anchor;
        let input = parse_input(&e.text, self.loc.decimal);
        if let Some(op) = self.doc.set_input(self.sheet, p, input) {
            self.exec(vec![op]);
        }
        true
    }

    fn restyle(&mut self, f: impl Fn(&mut model::Style)) {
        let sel = self.sv().sel();
        if let Some(op) = self.doc.restyle(self.sheet, sel, f) {
            self.exec(vec![op]);
        }
    }

    fn toggle(&mut self, get: fn(&model::Style) -> bool, set: fn(&mut model::Style, bool)) {
        let p = self.sv().anchor;
        let on = self.sheet().get(p).is_some_and(|c| get(self.doc.wb.styles.get(c.style)));
        self.restyle(move |s| set(s, !on));
    }

    fn undo(&mut self, redo: bool) {
        let t = if redo { self.doc.redo() } else { self.doc.undo() };
        self.edit = None;
        self.sync();
        if let Some((sheet, p)) = t.and_then(|t| t.first().copied()) {
            self.sheet = sheet.min(self.views.len() - 1);
            self.select(p, p);
            self.reveal(p);
        }
    }

    fn add_sheet(&mut self) {
        let wb = &self.doc.wb;
        let n = (1..).find(|n| !wb.sheets.iter().any(|s| s.name == trf("Sheet{}", &[&n.to_string()]))).unwrap();
        let at = self.doc.wb.sheets.len();
        self.exec(vec![Op::AddSheet { at, sheet: Box::new(Sheet::new(trf("Sheet{}", &[&n.to_string()]))) }]);
        self.sheet = at;
    }

    fn delete_sheet(&mut self) {
        if self.doc.wb.sheets.len() < 2 {
            return;
        }
        let at = self.sheet;
        let sheet = Box::new(self.doc.wb.sheets[at].clone());
        self.exec(vec![Op::RemoveSheet { at, sheet }]);
    }

    fn key(&mut self, key: Key, m: Modifiers) -> Task<Msg> {
        let (ctrl, shift) = (m.control() || m.logo(), m.shift());
        if self.edit.is_some() {
            let e = self.edit.as_mut().unwrap();
            let n = e.text.chars().count();
            let byte = |t: &str, i: usize| t.char_indices().nth(i).map_or(t.len(), |(b, _)| b);
            match &key {
                Key::Named(Named::Enter) => {
                    self.commit();
                    self.go(if shift { Dir::Up } else { Dir::Down }, false, false);
                }
                Key::Named(Named::Tab) => {
                    self.commit();
                    self.go(if shift { Dir::Left } else { Dir::Right }, false, false);
                }
                Key::Named(Named::ArrowUp) => {
                    self.commit();
                    self.go(Dir::Up, false, false);
                }
                Key::Named(Named::ArrowDown) => {
                    self.commit();
                    self.go(Dir::Down, false, false);
                }
                Key::Named(Named::ArrowLeft) => e.caret = e.caret.saturating_sub(1),
                Key::Named(Named::ArrowRight) => e.caret = (e.caret + 1).min(n),
                Key::Named(Named::Home) => e.caret = 0,
                Key::Named(Named::End) => e.caret = n,
                Key::Named(Named::Backspace) if e.caret > 0 => {
                    let b = byte(&e.text, e.caret - 1);
                    e.text.remove(b);
                    e.caret -= 1;
                }
                Key::Named(Named::Delete) if e.caret < n => {
                    let b = byte(&e.text, e.caret);
                    e.text.remove(b);
                }
                _ => {}
            }
            return Task::none();
        }
        match &key {
            Key::Named(n) => match n {
                Named::ArrowUp => self.go(Dir::Up, ctrl, shift),
                Named::ArrowDown => self.go(Dir::Down, ctrl, shift),
                Named::ArrowLeft => self.go(Dir::Left, ctrl, shift),
                Named::ArrowRight => self.go(Dir::Right, ctrl, shift),
                Named::PageDown => self.page(true, shift),
                Named::PageUp => self.page(false, shift),
                Named::Enter => self.go(if shift { Dir::Up } else { Dir::Down }, false, false),
                Named::Tab => self.go(if shift { Dir::Left } else { Dir::Right }, false, false),
                Named::Home => {
                    let a = self.sv().anchor;
                    let to = if ctrl { Pos::default() } else { Pos::new(a.row, 0) };
                    self.select(to, to);
                    self.reveal(to);
                    let y = self.sv().scroll.1;
                    if !ctrl {
                        self.sv_mut().scroll = (0.0, y);
                    }
                }
                Named::End if ctrl => {
                    let to = self.sheet().used().unwrap_or_default();
                    self.select(to, to);
                    self.reveal(to);
                }
                Named::Delete | Named::Backspace => {
                    let sel = self.sv().sel();
                    if let Some(op) = self.doc.clear(self.sheet, sel) {
                        self.exec(vec![op]);
                    }
                }
                Named::F2 => {
                    let t = self.raw(self.sv().anchor);
                    self.start_edit(t);
                }
                _ => {}
            },
            Key::Character(c) if ctrl => match (c.to_lowercase().as_str(), shift) {
                ("z", false) => self.undo(false),
                ("y", _) | ("z", true) => self.undo(true),
                ("b", _) => return self.update(Msg::Bold),
                ("i", _) => return self.update(Msg::Italic),
                ("u", _) => return self.update(Msg::Underline),
                ("a", _) => {
                    self.select(Pos::default(), Pos::new(MAX_ROWS - 1, MAX_COLS - 1));
                }
                ("s", false) => {
                    if let Err(e) = self.save() {
                        eprintln!("iskra-grid: {e}");
                    }
                    return self.set_title();
                }
                ("s", true) => self.choose(files::Purpose::SaveSheet),
                ("o", _) => self.choose(files::Purpose::OpenSheet),
                _ => {}
            },
            _ => {}
        }
        Task::none()
    }

    fn grid(&mut self, e: Event) -> Task<Msg> {
        match e {
            Event::Scroll(dx, dy) => self.scroll_by(dx, dy),
            Event::Size(w, h) => {
                self.size = (w, h);
                self.clamp_scroll();
            }
            Event::Press { pos, shift, .. } => {
                self.commit();
                if shift {
                    self.sv_mut().cursor = pos;
                } else {
                    self.select(pos, pos);
                }
            }
            Event::Drag(pos) => self.sv_mut().cursor = pos,
            Event::Double(pos) => {
                self.commit();
                self.select(pos, pos);
                let t = self.raw(pos);
                self.start_edit(t);
            }
            Event::Header { col, row, shift } => {
                self.commit();
                let (a, c) = match (col, row) {
                    (Some(c), _) => (Pos::new(0, c), Pos::new(MAX_ROWS - 1, c)),
                    (_, Some(r)) => (Pos::new(r, 0), Pos::new(r, MAX_COLS - 1)),
                    _ => (Pos::default(), Pos::new(MAX_ROWS - 1, MAX_COLS - 1)),
                };
                if shift {
                    let v = *self.sv();
                    let r = Range::new(v.anchor, c);
                    self.select(v.anchor, if col.is_some() { Pos::new(MAX_ROWS - 1, r.b.col.max(c.col)) } else { c });
                } else {
                    self.select(a, c);
                }
            }
            Event::HeaderDrag { col, row } => {
                let a = self.sv().anchor;
                let c = match (col, row) {
                    (Some(c), _) => Pos::new(MAX_ROWS - 1, c),
                    (_, Some(r)) => Pos::new(r, MAX_COLS - 1),
                    _ => return Task::none(),
                };
                self.sv_mut().cursor = c;
                let _ = a;
            }
            Event::Release => {}
            Event::Resize { col, index, size, done } => {
                let sheet = self.sheet;
                let s = &mut self.doc.wb.sheets[sheet];
                let axis = if col { &mut s.cols } else { &mut s.rows };
                let (_, _, before) = *self.resizing.get_or_insert((col, index, axis.custom(index)));
                axis.set(index, Some(size.round()));
                if done {
                    // One undo step for the whole drag: put the old size back, then apply the op.
                    axis.set(index, before);
                    self.resizing = None;
                    self.exec(vec![Op::Size { sheet, col, index, before, after: Some(size.round()) }]);
                }
            }
            Event::Key(k, m) => return self.key(k, m),
            Event::Text(t) => {
                if let Some(e) = &mut self.edit {
                    let b = e.text.char_indices().nth(e.caret).map_or(e.text.len(), |(b, _)| b);
                    e.text.insert_str(b, &t);
                    e.caret += t.chars().count();
                } else {
                    self.start_edit(t);
                }
            }
        }
        Task::none()
    }

    /// Count, sum and average of the numbers in the selection, for the status bar.
    fn stats(&self) -> Option<(usize, f64)> {
        let sel = self.sv().sel();
        if sel.is_one() {
            return None;
        }
        let (mut n, mut sum) = (0, 0.0);
        for (_, c) in self.sheet().range(sel).take(500_000) {
            if let Value::Num(v) = c.value {
                n += 1;
                sum += v;
            }
        }
        (n > 0).then_some((n, sum))
    }

    /// Replaces the document with a file (xlsx, xls, ods, csv).
    fn open_path(&mut self, p: &std::path::Path) -> Result<(), String> {
        self.doc = Doc::new();
        self.doc.wb = io::open(p)?;
        self.reset_views();
        self.path = Some(p.to_path_buf());
        Ok(())
    }

    fn open_template(&mut self, id: &str) -> Result<(), String> {
        self.doc = Doc::new();
        self.doc.wb = templates::build(id).ok_or("no such template (budget, invoice, timesheet, gradebook)")?;
        self.reset_views();
        self.path = None;
        Ok(())
    }

    /// Shows the Open or Save as chooser.
    fn choose(&mut self, purpose: files::Purpose) {
        self.commit();
        let dir = self.path.as_ref().and_then(|p| p.parent().map(|d| d.to_path_buf()));
        let name = match (&self.path, purpose) {
            (Some(p), files::Purpose::SaveSheet) => p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
            (None, files::Purpose::SaveSheet) => format!("{}.xlsx", self.doc.wb.sheets[0].name),
            _ => String::new(),
        };
        self.dialog = Some(files::Browser::new(purpose, dir, name));
    }

    fn reset_views(&mut self) {
        self.views = vec![SheetView::new(); self.doc.wb.sheets.len()];
        self.sheet = 0;
        self.edit = None;
        self.filter_input.clear();
        self.sync();
    }

    /// The file to write: where it came from, else a new one in ~/Documents.
    fn target(&self, ext: &str) -> std::path::PathBuf {
        let base = match &self.path {
            Some(p) => p.with_extension(ext),
            None => {
                let dir = std::path::PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join("Documents");
                let name = self.doc.wb.sheets[0].name.replace(['/', '\\'], "-");
                (0..).map(|n| dir.join(if n == 0 { format!("{name}.{ext}") } else { format!("{name} {n}.{ext}") })).find(|p| !p.exists()).unwrap()
            }
        };
        base
    }

    fn save(&mut self) -> Result<std::path::PathBuf, String> {
        self.commit();
        let p = match &self.path {
            Some(p) if matches!(p.extension().and_then(|e| e.to_str()), Some("xlsx" | "ods" | "csv")) => p.clone(),
            _ => self.target("xlsx"),
        };
        if let Some(d) = p.parent() {
            std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
        }
        io::save(&self.doc.wb, &p)?;
        self.doc.dirty = false;
        self.path = Some(p.clone());
        Ok(p)
    }

    fn export_pdf(&mut self) -> Result<std::path::PathBuf, String> {
        let p = self.target("pdf");
        let mut fs = cosmic_text::FontSystem::new();
        let bytes = print::pdf(&self.doc.wb, &self.loc, &mut fs)?;
        iskra_office_core::files::write_atomic(&p, &bytes)?;
        Ok(p)
    }

    fn set_title(&mut self) -> Task<Msg> {
        let title = match &self.path {
            Some(p) => format!("{} \u{2014} {}", p.file_name().and_then(|n| n.to_str()).unwrap_or(""), tr("Iskra Grid")),
            None => tr("Iskra Grid").to_string(),
        };
        match self.core.main_window_id() {
            Some(id) => self.set_window_title(title, id),
            None => Task::none(),
        }
    }

    fn state(&self) -> Json {
        let v = self.sv();
        json!({
            "sheet": self.sheet().name, "sheets": self.names, "active": v.anchor.a1(), "selection": v.sel().a1(),
            "editing": self.edit.as_ref().map(|e| e.text.clone()), "used": self.sheet().used().map(|p| p.a1()),
            "path": self.path.as_ref().map(|p| p.display().to_string()), "cells": self.sheet().len(), "scroll_row": self.sheet().rows.at(v.scroll.1) + 1,
            "can_undo": self.doc.can_undo(), "can_redo": self.doc.can_redo(), "unsaved": self.doc.dirty,
        })
    }

    fn agent(&mut self, r: ipc::Req) -> Task<Msg> {
        let reply = match r.tool.as_str() {
            "grid_state" => Ok(self.state()),
            "grid_open" => {
                let opened = match (r.str("path"), r.str("template")) {
                    (Some(p), _) => self.open_path(&ipc::expand(p)),
                    (None, Some(t)) => self.open_template(t),
                    _ => Err("give a path, or a template (budget, invoice, timesheet, gradebook)".into()),
                };
                match opened {
                    Ok(()) => {
                        r.reply(Ok(self.state()));
                        return self.set_title();
                    }
                    Err(e) => Err(e),
                }
            }
            "grid_get" => self.agent_get(&r),
            "grid_set" => self.agent_set(&r),
            "grid_goto" | "grid_select" => {
                let target = r.str("range").or(r.str("cell")).unwrap_or("A1");
                match Range::parse(target) {
                    Some(rg) => {
                        self.commit();
                        self.select(rg.a, rg.b);
                        self.reveal(rg.b);
                        self.reveal(rg.a);
                        // "row": make this row the first one shown (1-based).
                        if let Some(row) = r.num("row") {
                            let row = (row as u32).clamp(1, MAX_ROWS) - 1;
                            let y = self.sheet().rows.pos(row);
                            self.sv_mut().scroll.1 = y;
                            self.clamp_scroll();
                        }
                        Ok(self.state())
                    }
                    None => Err(format!("{target:?} is not a cell or a range")),
                }
            }
            "grid_demo" => {
                let rows = r.num("rows").unwrap_or(1000.0) as u32;
                cli::demo(&mut self.doc.wb, self.sheet, rows.min(MAX_ROWS), r.num("cols").unwrap_or(10.0) as u32);
                Ok(self.state())
            }
            "grid_action" => {
                let a = r.str("action").unwrap_or("");
                let msg = match a {
                    "Undo" => Msg::Undo,
                    "Redo" => Msg::Redo,
                    "Bold" => Msg::Bold,
                    "Italic" => Msg::Italic,
                    "Underline" => Msg::Underline,
                    "Clear cells" => Msg::Clear,
                    "Add sheet" => Msg::AddSheet,
                    "Delete sheet" => Msg::DeleteSheet,
                    "Save" | "Export PDF" => {
                        let done = if a == "Save" { self.save() } else { self.export_pdf() };
                        r.reply(done.map(|p| json!({ "wrote": p.display().to_string(), "state": self.state() })));
                        return self.set_title();
                    }
                    _ => {
                        r.reply(Err(format!("unknown action {a:?}; use Undo, Redo, Bold, Italic, Underline, Clear cells, Add sheet, Delete sheet, Save, Export PDF")));
                        return Task::none();
                    }
                };
                let t = self.update(msg);
                r.reply(Ok(self.state()));
                return t;
            }
            t => Err(format!("unknown tool {t}")),
        };
        r.reply(reply);
        Task::none()
    }

    fn agent_get(&self, r: &ipc::Req) -> Result<Json, String> {
        let rg = Range::parse(r.str("range").ok_or("range is required, e.g. A1:C3")?).ok_or("bad range")?;
        let s = r.str("sheet").and_then(|n| self.doc.wb.sheets.iter().find(|s| s.name == n)).unwrap_or(self.sheet());
        if (rg.rows() as u64) * (rg.cols() as u64) > 20_000 {
            return Err("that is more than 20,000 cells; ask for a smaller range".into());
        }
        Ok(range_json(s, rg))
    }

    fn agent_set(&mut self, r: &ipc::Req) -> Result<Json, String> {
        let p = Pos::parse(r.str("cell").ok_or("cell is required, e.g. B2")?).ok_or("bad cell")?;
        let input = match r.params.get("value") {
            Some(Json::String(s)) => parse_input(s, '.'),
            Some(Json::Number(n)) => Input::Value(Value::Num(n.as_f64().unwrap_or(0.0)), None),
            Some(Json::Bool(b)) => Input::Value(Value::Bool(*b), None),
            Some(Json::Null) | None => Input::Empty,
            Some(_) => return Err("value must be a string, number or boolean".into()),
        };
        if let Some(op) = self.doc.set_input(self.sheet, p, input) {
            self.exec(vec![op]);
        }
        Ok(self.state())
    }
}

/// A range as `grid_get` answers: values and formulas, row by row.
fn range_json(s: &Sheet, rg: Range) -> Json {
    let cell = |p: Pos| match s.value(p) {
        Value::Empty => Json::Null,
        Value::Num(n) => json!(n),
        Value::Text(t) => json!(t.as_str()),
        Value::Bool(b) => json!(b),
        Value::Err(e) => json!(e.as_str()),
    };
    let rows = |f: &dyn Fn(Pos) -> Json| -> Vec<Json> { (rg.a.row..=rg.b.row).map(|row| Json::Array((rg.a.col..=rg.b.col).map(|col| f(Pos::new(row, col))).collect())).collect() };
    json!({ "range": rg.a1(), "sheet": s.name, "values": rows(&cell), "formulas": rows(&|p| s.formula(p).map_or(Json::Null, |f| json!(format!("={}", f.src)))) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grid_get_answers_values_and_formulas() {
        let wb = templates::build("invoice").unwrap();
        let j = range_json(&wb.sheets[0], Range::parse("A8:D8").unwrap());
        assert_eq!(j["values"][0], json!(["Consulting", 12.0, 150.0, 1800.0]));
        assert_eq!(j["formulas"][0][3], json!("=IF(B8=\"\",\"\",B8*C8)"));
        assert_eq!(j["sheet"], "Invoice");
    }
}

impl Application for App {
    type Executor = executor::Default;
    type Flags = Flags;
    type Message = Msg;
    const APP_ID: &'static str = "org.iskra.Grid";

    fn core(&self) -> &Core {
        &self.core
    }
    fn core_mut(&mut self) -> &mut Core {
        &mut self.core
    }

    fn init(core: Core, flags: Flags) -> (Self, Task<Msg>) {
        let mut app = App { core, doc: Doc::new(), sheet: 0, views: vec![SheetView::new()], size: (0.0, 0.0), edit: None, loc: Locale::from_env(), resizing: None, rename: None, goto: None, names: vec![], filter_input: String::new(), path: None, dialog: None };
        if let Some(rows) = flags.demo {
            cli::demo(&mut app.doc.wb, 0, rows.min(MAX_ROWS), 10);
        }
        if let Some(id) = &flags.template {
            if let Err(e) = app.open_template(id) {
                eprintln!("iskra-grid: {e}");
            }
        }
        if let Some(f) = &flags.file {
            if let Err(e) = app.open_path(f) {
                eprintln!("iskra-grid: {}: {e}", f.display());
            }
        }
        app.sync();
        let t = app.set_title();
        (app, Task::batch([t, widget::text_input::focus(GRID_ID.clone())]))
    }

    fn dialog(&self) -> Option<Element<'_, Msg>> {
        self.dialog.as_ref().map(|b| b.view(Msg::Files))
    }

    fn on_escape(&mut self) -> Task<Msg> {
        if self.dialog.take().is_some() {
            return widget::text_input::focus(GRID_ID.clone());
        }
        if self.edit.take().is_some() || self.rename.take().is_some() || self.goto.take().is_some() {
            return widget::text_input::focus(GRID_ID.clone());
        }
        Task::none()
    }

    fn subscription(&self) -> Subscription<Msg> {
        ipc::serve("iskra-grid").map(Msg::Agent)
    }

    fn update(&mut self, msg: Msg) -> Task<Msg> {
        match msg {
            Msg::Grid(e) => return self.grid(e),
            Msg::Agent(r) => return self.agent(r),
            Msg::Files(m) => {
                let Some(b) = &mut self.dialog else { return Task::none() };
                let purpose = b.purpose;
                match b.update(m) {
                    files::Outcome::None => {}
                    files::Outcome::Cancel => self.dialog = None,
                    files::Outcome::Chosen(p) => {
                        self.dialog = None;
                        let done = if purpose == files::Purpose::OpenSheet {
                            self.open_path(&p)
                        } else {
                            let old = self.path.replace(p);
                            self.save().map(|_| ()).inspect_err(|_| self.path = old)
                        };
                        if let Err(e) = done {
                            eprintln!("iskra-grid: {e}");
                        }
                        return Task::batch([self.set_title(), widget::text_input::focus(GRID_ID.clone())]);
                    }
                }
            }
            Msg::Undo => self.undo(false),
            Msg::Redo => self.undo(true),
            Msg::Bold => self.toggle(|s| s.bold, |s, v| s.bold = v),
            Msg::Italic => self.toggle(|s| s.italic, |s, v| s.italic = v),
            Msg::Underline => self.toggle(|s| s.underline, |s, v| s.underline = v),
            Msg::Clear => {
                let sel = self.sv().sel();
                if let Some(op) = self.doc.clear(self.sheet, sel) {
                    self.exec(vec![op]);
                }
            }
            Msg::SortAsc => self.sort(true),
            Msg::SortDesc => self.sort(false),
            Msg::ToggleFilter => {
                let region = self.region();
                let on = self.sheet().filter.is_some();
                data::set_filter(&mut self.doc.wb, self.sheet, if on { None } else { region }, &self.loc);
                self.filter_input.clear();
                self.doc.dirty = true;
            }
            Msg::FilterInput(t) => self.filter_input = t,
            Msg::FilterSubmit => {
                let col = self.sv().anchor.col;
                let t = self.filter_input.trim().to_string();
                let num = |x: &str| x.trim().replace(',', ".").parse::<f64>().ok();
                let rule = match (t.strip_prefix('>').and_then(num), t.strip_prefix('<').and_then(num)) {
                    _ if t.is_empty() => None,
                    (Some(n), _) => Some(data::Rule::Greater(n)),
                    (_, Some(n)) => Some(data::Rule::Less(n)),
                    _ => Some(data::Rule::Contains(t)),
                };
                data::set_rule(&mut self.doc.wb, self.sheet, col, rule, &self.loc);
                self.doc.dirty = true;
            }
            Msg::FreezeRow => {
                let f = &mut self.doc.wb.sheets[self.sheet].freeze;
                f.0 = u32::from(f.0 == 0);
                self.doc.dirty = true;
                self.clamp_scroll();
            }
            Msg::FreezeCol => {
                let f = &mut self.doc.wb.sheets[self.sheet].freeze;
                f.1 = u32::from(f.1 == 0);
                self.doc.dirty = true;
                self.clamp_scroll();
            }
            Msg::AddSheet => self.add_sheet(),
            Msg::DeleteSheet => self.delete_sheet(),
            Msg::RenameStart => {
                self.rename = Some(self.sheet().name.clone());
                return widget::text_input::focus(widget::Id::new("rename"));
            }
            Msg::RenameInput(s) => self.rename = Some(s),
            Msg::RenameDone => {
                if let Some(name) = self.rename.take().map(|n| n.trim().to_string()).filter(|n| !n.is_empty() && !self.names.contains(n)) {
                    let before = self.sheet().name.clone();
                    self.exec(vec![Op::Rename { sheet: self.sheet, before, after: name }]);
                }
                return widget::text_input::focus(GRID_ID.clone());
            }
            Msg::SelectSheet(i) => {
                self.commit();
                self.sheet = i.min(self.views.len() - 1);
                self.rename = None;
            }
            Msg::Bar(t) => match &mut self.edit {
                Some(e) => {
                    e.caret = t.chars().count();
                    e.text = t;
                }
                None => self.start_edit(t),
            },
            Msg::BarSubmit => {
                self.commit();
                self.go(Dir::Down, false, false);
                return widget::text_input::focus(GRID_ID.clone());
            }
            Msg::Goto(t) => self.goto = Some(t),
            Msg::GotoSubmit => {
                if let Some(rg) = self.goto.take().and_then(|t| Range::parse(&t)) {
                    self.commit();
                    self.select(rg.a, rg.b);
                    self.reveal(rg.b);
                    self.reveal(rg.a);
                }
                return widget::text_input::focus(GRID_ID.clone());
            }
        }
        Task::none()
    }

    fn view(&self) -> Element<'_, Msg> {
        let v = self.sv();
        let tool = |svg: &'static str, label: &'static str, msg: Msg, on: bool, enabled: bool| style::tool(svg, "", tr(label), if on { Kind::On } else { Kind::Quiet }, enabled.then_some(msg));
        let active_style = self.sheet().get(v.anchor).map(|c| self.doc.wb.styles.get(c.style).clone()).unwrap_or_default();
        let sep = || -> Element<'_, Msg> { widget::container(widget::Space::new()).width(Length::Fixed(1.0)).height(Length::Fixed(24.0)).class(style::surface(style::LINE, 0.0, None)).into() };
        let toolbar = style::toolbar(vec![
            tool(style::UNDO, "Undo", Msg::Undo, false, self.doc.can_undo()),
            tool(style::REDO, "Redo", Msg::Redo, false, self.doc.can_redo()),
            sep(),
            tool(BOLD, "Bold", Msg::Bold, active_style.bold, true),
            tool(ITALIC, "Italic", Msg::Italic, active_style.italic, true),
            tool(style::UNDERLINE, "Underline", Msg::Underline, active_style.underline, true),
            tool(ERASER, "Clear cells", Msg::Clear, false, true),
            sep(),
            tool(SORT_ASC, "Sort A to Z", Msg::SortAsc, false, true),
            tool(SORT_DESC, "Sort Z to A", Msg::SortDesc, false, true),
            tool(FILTER, "Filter", Msg::ToggleFilter, self.sheet().filter.is_some(), true),
            tool(FREEZE_ROW, "Freeze top row", Msg::FreezeRow, self.sheet().freeze.0 > 0, true),
            tool(FREEZE_COL, "Freeze first column", Msg::FreezeCol, self.sheet().freeze.1 > 0, true),
            sep(),
            tool(style::SIGN, "Rename sheet", Msg::RenameStart, false, true),
            tool(style::TRASH, "Delete sheet", Msg::DeleteSheet, false, self.doc.wb.sheets.len() > 1),
            style::fill(),
        ]);
        // The name box and the formula bar.
        let name = self.goto.clone().unwrap_or_else(|| if v.sel().is_one() { v.anchor.a1() } else { v.sel().a1() });
        let content = match &self.edit {
            Some(e) => e.text.clone(),
            None => self.raw(v.anchor),
        };
        let bar = widget::row::with_capacity(3)
            .push(text_input(tr("Cell"), name).on_input(Msg::Goto).on_submit(|_| Msg::GotoSubmit).width(Length::Fixed(96.0)).style(style::input(false)))
            .push(style::meta("fx"))
            .push(text_input(tr("Type a value or a formula"), content).id(BAR_ID.clone()).on_input(Msg::Bar).on_submit(|_| Msg::BarSubmit).width(Length::Fill).style(style::input(false)))
            .spacing(8)
            .align_y(Alignment::Center);
        let bar = widget::container(bar).padding([8, 12]).width(Length::Fill).class(style::surface(style::SURFACE_1, 0.0, None));
        let grid = GridView {
            sheet: self.sheet(),
            styles: &self.doc.wb.styles,
            loc: &self.loc,
            scroll: v.scroll,
            size: self.size,
            sel: v.sel(),
            active: v.anchor,
            edit: self.edit.as_ref().map(|e| (e.text.as_str(), e.caret)),
            id: GRID_ID.clone(),
            on: Box::new(Msg::Grid),
        };
        let mut stats = widget::row::with_capacity(3).spacing(16).align_y(Alignment::Center);
        if let Some((n, sum)) = self.stats() {
            let f = |x: f64| format::display(&Value::Num(x), &Default::default(), &self.loc);
            stats = stats.push(style::meta(trf("Average {}", &[&f(sum / n as f64)]))).push(style::meta(trf("Count {}", &[&n.to_string()]))).push(style::meta(trf("Sum {}", &[&f(sum)])));
        }
        let bottom = widget::row::with_capacity(2).push(ui::sheets::tabs(&self.names, self.sheet, self.rename.as_deref(), Msg::SelectSheet, Msg::RenameInput, Msg::RenameDone, Msg::AddSheet)).push(widget::container(stats).padding([0, 16]).center_y(Length::Fixed(44.0))).align_y(Alignment::Center);
        let mut col = widget::column::with_capacity(6).push(toolbar).push(bar);
        if self.sheet().filter.is_some() {
            let bar = widget::row::with_capacity(2)
                .push(style::meta(trf("Filter {}", &[&model::col_name(v.anchor.col)])))
                .push(text_input(tr("Filter this column: text, >5 or <5"), self.filter_input.clone()).on_input(Msg::FilterInput).on_submit(|_| Msg::FilterSubmit).width(Length::Fixed(280.0)).style(style::input(false)))
                .spacing(8)
                .align_y(Alignment::Center);
            col = col.push(widget::container(bar).padding([6, 12]).width(Length::Fill).class(style::surface(style::SURFACE_1, 0.0, None)));
        }
        col
            .push(style::hairline(false))
            .push(widget::container(Element::from(grid)).width(Length::Fill).height(Length::Fill))
            .push(widget::container(bottom).width(Length::Fill).class(style::surface(style::SURFACE_1, 0.0, Some(style::LINE))))
            .into()
    }
}
