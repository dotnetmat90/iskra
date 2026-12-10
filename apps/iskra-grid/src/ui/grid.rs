//! The grid widget: draws the visible cells (render.rs), turns mouse and keys into [`Event`]s for
//! the app. Scroll position, selection and the editor live in the app; the widget keeps only the
//! drag in progress. Set `ISKRA_FPS=1` to print the frame rate and the time spent drawing.

use crate::format::Locale;
use crate::model::{Pos, Range, Sheet, StyleTable};
use crate::render::{self, Al, HEADER_H, HEADER_W, Layer, Prim, Rc, View};
use crate::style;
use cosmic::Renderer;
use cosmic::iced::core::{
    Shell,
    clipboard::Clipboard,
    keyboard::{Key, key::Named},
    layout::{self, Layout},
    renderer::{self, Quad, Renderer as _},
    text::{self, Paragraph as _, Renderer as _},
    widget::{self, Widget, operation, tree},
    window::Event as WindowEvent,
};
use cosmic::iced::{Element, Length, Pixels, Point, Rectangle, Size, event::Event as IcedEvent, keyboard::Event as KeyEvent, keyboard::Modifiers, mouse};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// What the grid asks the app to do.
#[derive(Clone, Debug)]
pub enum Event {
    /// Scroll by this many px.
    Scroll(f64, f64),
    /// The widget's size changed.
    Size(f32, f32),
    Press { pos: Pos, shift: bool, ctrl: bool },
    Drag(Pos),
    Double(Pos),
    /// A click on a column letter or row number (both None: the corner, select all).
    Header { col: Option<u32>, row: Option<u32>, shift: bool },
    HeaderDrag { col: Option<u32>, row: Option<u32> },
    Release,
    /// Dragging the edge of a header; `done` on release.
    Resize { col: bool, index: u32, size: f64, done: bool },
    /// A navigation or editing key, or a Ctrl shortcut.
    Key(Key, Modifiers),
    /// Typed text.
    Text(String),
}

pub struct GridView<'a, M> {
    pub sheet: &'a Sheet,
    pub styles: &'a StyleTable,
    pub loc: &'a Locale,
    pub scroll: (f64, f64),
    /// The size the app knows (it is told when it changes).
    pub size: (f32, f32),
    pub sel: Range,
    pub active: Pos,
    pub edit: Option<(&'a str, usize)>,
    pub id: widget::Id,
    pub on: Box<dyn Fn(Event) -> M + 'a>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Drag {
    None,
    Cells,
    Cols,
    Rows,
    Resize { col: bool, index: u32, from: f32, size: f64 },
}

struct State {
    focused: bool,
    drag: Drag,
    last_click: Option<(Instant, Pos)>,
    mods: Modifiers,
    last_pos: Option<Pos>,
    resize_hover: Option<bool>,
}

impl operation::Focusable for State {
    fn is_focused(&self) -> bool {
        self.focused
    }
    fn focus(&mut self) {
        self.focused = true;
    }
    fn unfocus(&mut self) {
        self.focused = false;
    }
}

/// Frame statistics for `ISKRA_FPS=1`.
static FPS: Mutex<Option<(Instant, u32, Duration)>> = Mutex::new(None);

fn fps_frame(took: Duration) {
    if std::env::var_os("ISKRA_FPS").is_none() {
        return;
    }
    let mut g = FPS.lock().unwrap();
    let (t0, n, spent) = g.get_or_insert((Instant::now(), 0, Duration::ZERO));
    *n += 1;
    *spent += took;
    if t0.elapsed() >= Duration::from_secs(1) {
        eprintln!("iskra-grid: {:.0} fps, drawing {:.2} ms/frame", *n as f64 / t0.elapsed().as_secs_f64(), spent.as_secs_f64() * 1000.0 / *n as f64);
        *g = None;
    }
}

/// Whole pixels, so lines stay crisp: edges snap, sizes keep at least a pixel.
fn snap(r: Rc) -> Rc {
    let (x0, y0) = (r.x.round(), r.y.round());
    let (x1, y1) = ((r.x + r.w).round(), (r.y + r.h).round());
    Rc::new(x0, y0, if r.w >= 1.0 { (x1 - x0).max(1.0) } else { x1 - x0 }, if r.h >= 1.0 { (y1 - y0).max(1.0) } else { y1 - y0 })
}

impl<'a, M> GridView<'a, M> {
    /// A header edge under `p` (widget px): (is a column, index).
    fn edge(&self, p: Point) -> Option<(bool, u32)> {
        let s = self.sheet;
        if p.y < HEADER_H && p.x > HEADER_W {
            let sx = p.x as f64 - HEADER_W as f64;
            let c = render::col_at(s, self.scroll.0, sx);
            // The edge in the same coordinates as the point.
            let x = sx + if c < s.freeze.1 { 0.0 } else { self.scroll.0 };
            if (s.cols.pos(c + 1) - x).abs() <= 4.0 {
                return Some((true, c));
            }
            if c > 0 && (x - s.cols.pos(c)).abs() <= 4.0 {
                return Some((true, c - 1));
            }
        } else if p.x < HEADER_W && p.y > HEADER_H {
            let sy = p.y as f64 - HEADER_H as f64;
            let r = render::row_at(s, self.scroll.1, sy);
            let y = sy + if r < s.freeze.0 { 0.0 } else { self.scroll.1 };
            if (s.rows.pos(r + 1) - y).abs() <= 3.0 {
                return Some((false, r));
            }
            if r > 0 && (y - s.rows.pos(r)).abs() <= 3.0 {
                return Some((false, r - 1));
            }
        }
        None
    }

    /// The cell under `p`, with the point clamped into the cell area (for dragging past the edge).
    fn cell_clamped(&self, p: Point, b: Rectangle) -> Pos {
        let x = p.x.clamp(HEADER_W, (b.width - 1.0).max(HEADER_W));
        let y = p.y.clamp(HEADER_H, (b.height - 1.0).max(HEADER_H));
        render::hit(self.sheet, self.scroll, x, y).unwrap_or_default()
    }

    /// While dragging, how far the cursor is outside the cell area: scroll that way.
    fn autoscroll(&self, p: Point, b: Rectangle) -> (f64, f64) {
        let d = |v: f32, lo: f32, hi: f32| if v < lo { (v - lo) as f64 / 2.0 } else if v > hi { (v - hi) as f64 / 2.0 } else { 0.0 };
        (d(p.x, HEADER_W, b.width), d(p.y, HEADER_H, b.height))
    }

    fn view(&self, size: Size) -> View<'_> {
        View { sheet: self.sheet, styles: self.styles, loc: self.loc, scroll: self.scroll, size: (size.width, size.height), sel: self.sel, active: self.active, edit: self.edit.map(|(text, caret)| render::EditView { text, caret }) }
    }
}

fn font(bold: bool, italic: bool) -> cosmic::iced::Font {
    use cosmic::iced::font::{Style, Weight};
    cosmic::iced::Font { weight: if bold { Weight::Semibold } else { Weight::Normal }, style: if italic { Style::Italic } else { Style::Normal }, ..style::FONT }
}

fn text_of<C>(s: C, size: f32, bold: bool, italic: bool, bounds: Size, al: Al) -> text::Text<C> {
    text::Text {
        content: s,
        bounds,
        size: Pixels(size),
        line_height: text::LineHeight::Absolute(Pixels((size * 1.3).ceil())),
        font: font(bold, italic),
        align_x: match al {
            Al::Left => text::Alignment::Left,
            Al::Center => text::Alignment::Center,
            Al::Right => text::Alignment::Right,
        },
        align_y: cosmic::iced::alignment::Vertical::Top,
        shaping: text::Shaping::Advanced,
        wrapping: text::Wrapping::None,
        ellipsize: text::Ellipsize::None,
    }
}

fn measure(s: &str, size: f32, bold: bool, italic: bool) -> f32 {
    <Renderer as text::Renderer>::Paragraph::with_text(text_of(s, size, bold, italic, Size::INFINITE, Al::Left)).min_bounds().width
}

impl<'a, M: Clone> Widget<M, cosmic::Theme, Renderer> for GridView<'a, M> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }
    fn state(&self) -> tree::State {
        tree::State::new(State { focused: true, drag: Drag::None, last_click: None, mods: Modifiers::default(), last_pos: None, resize_hover: None })
    }
    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fill)
    }
    fn layout(&mut self, _t: &mut widget::Tree, _r: &Renderer, limits: &layout::Limits) -> layout::Node {
        layout::Node::new(limits.max())
    }
    fn operate(&mut self, tree: &mut widget::Tree, layout: Layout<'_>, _r: &Renderer, op: &mut dyn widget::Operation) {
        let state = tree.state.downcast_mut::<State>();
        op.focusable(Some(&self.id), layout.bounds(), state);
    }
    fn mouse_interaction(&self, tree: &widget::Tree, layout: Layout<'_>, cursor: mouse::Cursor, _v: &Rectangle, _r: &Renderer) -> mouse::Interaction {
        let st = tree.state.downcast_ref::<State>();
        match (st.drag, st.resize_hover) {
            (Drag::Resize { col, .. }, _) | (Drag::None, Some(col)) => {
                return if col { mouse::Interaction::ResizingHorizontally } else { mouse::Interaction::ResizingVertically };
            }
            _ => {}
        }
        if cursor.is_over(layout.bounds()) { mouse::Interaction::Cell } else { mouse::Interaction::default() }
    }

    fn draw(&self, _tree: &widget::Tree, renderer: &mut Renderer, _theme: &cosmic::Theme, _style: &renderer::Style, layout: Layout<'_>, _cursor: mouse::Cursor, _v: &Rectangle) {
        let t0 = Instant::now();
        let b = layout.bounds();
        let layers: Vec<Layer> = render::frame(&self.view(b.size()), &mut |s, size, bold, italic| measure(s, size, bold, italic));
        let at = |r: Rc| Rectangle::new(Point::new(b.x + r.x, b.y + r.y), Size::new(r.w, r.h));
        for l in &layers {
            let clip = at(snap(l.clip));
            renderer.with_layer(clip, |r| {
                for p in &l.prims {
                    match p {
                        Prim::Rect { r: rc, c } => {
                            if let Some(rc) = snap(*rc).intersect(snap(l.clip)) {
                                r.fill_quad(Quad { bounds: at(rc), ..Default::default() }, *c);
                            }
                        }
                        Prim::Text { r: rc, clip: cl, s, c, bold, italic, size, al } => {
                            let Some(cl) = snap(*cl).intersect(snap(l.clip)) else { continue };
                            // Centred by hand: the line is as tall as text_of makes it, in the middle of `rc`.
                            let lh = (*size * 1.3).ceil();
                            let w = rc.w.max(1.0);
                            // The renderer takes the x of centred and right-aligned text as the anchor.
                            let anchor = match al { Al::Left => 0.0, Al::Center => w / 2.0, Al::Right => w };
                            r.fill_text(text_of(s.clone(), *size, *bold, *italic, Size::new(w, lh), *al), Point::new(b.x + rc.x + anchor, b.y + rc.y + (rc.h - lh) / 2.0), *c, at(cl));
                        }
                    }
                }
            });
        }
        fps_frame(t0.elapsed());
    }

    fn update(&mut self, tree: &mut widget::Tree, event: &IcedEvent, layout: Layout<'_>, cursor: mouse::Cursor, _r: &Renderer, _c: &mut dyn Clipboard, shell: &mut Shell<'_, M>, _v: &Rectangle) {
        let st = tree.state.downcast_mut::<State>();
        let b = layout.bounds();
        let rel = |p: Point| Point::new(p.x - b.x, p.y - b.y);
        match event {
            IcedEvent::Window(WindowEvent::RedrawRequested(_)) => {
                if (b.width - self.size.0).abs() > 0.5 || (b.height - self.size.1).abs() > 0.5 {
                    shell.publish((self.on)(Event::Size(b.width, b.height)));
                }
            }
            IcedEvent::Mouse(mouse::Event::WheelScrolled { delta }) if cursor.is_over(b) => {
                let (dx, dy) = match delta {
                    mouse::ScrollDelta::Lines { x, y } => (-*x as f64 * 60.0, -*y as f64 * 78.0),
                    mouse::ScrollDelta::Pixels { x, y } => (-*x as f64, -*y as f64),
                };
                // Shift turns the wheel sideways.
                let (dx, dy) = if st.mods.shift() && dx == 0.0 { (dy, 0.0) } else { (dx, dy) };
                shell.publish((self.on)(Event::Scroll(dx, dy)));
                shell.capture_event();
            }
            IcedEvent::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let Some(p) = cursor.position_over(b) else {
                    st.focused = false;
                    return;
                };
                st.focused = true;
                let p = rel(p);
                shell.capture_event();
                if let Some((col, index)) = self.edge(p) {
                    let sz = if col { self.sheet.cols.size(index) } else { self.sheet.rows.size(index) };
                    st.drag = Drag::Resize { col, index, from: if col { p.x } else { p.y }, size: sz };
                    return;
                }
                let shift = st.mods.shift();
                if p.x < HEADER_W && p.y < HEADER_H {
                    shell.publish((self.on)(Event::Header { col: None, row: None, shift }));
                } else if p.y < HEADER_H {
                    let c = render::col_at(self.sheet, self.scroll.0, p.x as f64 - HEADER_W as f64);
                    st.drag = Drag::Cols;
                    shell.publish((self.on)(Event::Header { col: Some(c), row: None, shift }));
                } else if p.x < HEADER_W {
                    let r = render::row_at(self.sheet, self.scroll.1, p.y as f64 - HEADER_H as f64);
                    st.drag = Drag::Rows;
                    shell.publish((self.on)(Event::Header { col: None, row: Some(r), shift }));
                } else if let Some(pos) = render::hit(self.sheet, self.scroll, p.x, p.y) {
                    let now = Instant::now();
                    let double = st.last_click.is_some_and(|(t, q)| q == pos && now.duration_since(t).as_millis() < 450);
                    st.last_click = if double { None } else { Some((now, pos)) };
                    st.drag = Drag::Cells;
                    st.last_pos = Some(pos);
                    let ev = if double { Event::Double(pos) } else { Event::Press { pos, shift, ctrl: st.mods.control() || st.mods.logo() } };
                    shell.publish((self.on)(ev));
                }
            }
            IcedEvent::Mouse(mouse::Event::CursorMoved { position }) => {
                let p = rel(*position);
                match st.drag {
                    Drag::None => {
                        let over = if b.contains(*position) { self.edge(p).map(|(c, _)| c) } else { None };
                        if over != st.resize_hover {
                            st.resize_hover = over;
                            shell.request_redraw();
                        }
                    }
                    Drag::Cells => {
                        let pos = self.cell_clamped(p, b);
                        let (dx, dy) = self.autoscroll(p, b);
                        if dx != 0.0 || dy != 0.0 {
                            shell.publish((self.on)(Event::Scroll(dx, dy)));
                        }
                        if st.last_pos != Some(pos) || dx != 0.0 || dy != 0.0 {
                            st.last_pos = Some(pos);
                            shell.publish((self.on)(Event::Drag(pos)));
                        }
                    }
                    Drag::Cols => {
                        let c = render::col_at(self.sheet, self.scroll.0, (p.x.max(HEADER_W) - HEADER_W) as f64);
                        shell.publish((self.on)(Event::HeaderDrag { col: Some(c), row: None }));
                    }
                    Drag::Rows => {
                        let r = render::row_at(self.sheet, self.scroll.1, (p.y.max(HEADER_H) - HEADER_H) as f64);
                        shell.publish((self.on)(Event::HeaderDrag { col: None, row: Some(r) }));
                    }
                    Drag::Resize { col, index, from, size } => {
                        let d = if col { p.x - from } else { p.y - from } as f64;
                        shell.publish((self.on)(Event::Resize { col, index, size: (size + d).max(8.0), done: false }));
                    }
                }
            }
            IcedEvent::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) if st.drag != Drag::None => {
                let d = std::mem::replace(&mut st.drag, Drag::None);
                match d {
                    Drag::Resize { col, index, from, size } => {
                        let now = cursor.position().map(|p| if col { p.x - b.x } else { p.y - b.y }).unwrap_or(from);
                        shell.publish((self.on)(Event::Resize { col, index, size: (size + (now - from) as f64).max(8.0), done: true }));
                    }
                    _ => shell.publish((self.on)(Event::Release)),
                }
            }
            IcedEvent::Keyboard(KeyEvent::ModifiersChanged(m)) => st.mods = *m,
            IcedEvent::Keyboard(KeyEvent::KeyPressed { key, modifiers, text, .. }) if st.focused => {
                let cmd = modifiers.control() || modifiers.logo();
                let named = matches!(key, Key::Named(n) if !matches!(n, Named::Escape | Named::Shift | Named::Control | Named::Alt | Named::Super | Named::Meta | Named::CapsLock));
                if named || (cmd && matches!(key, Key::Character(_))) {
                    shell.publish((self.on)(Event::Key(key.clone(), *modifiers)));
                    shell.capture_event();
                    return;
                }
                // Typed text (AltGr+a gives "ą": Alt alone does not type).
                if !cmd {
                    if let Some(t) = text {
                        let t: String = t.chars().filter(|c| !c.is_control()).collect();
                        if !t.is_empty() {
                            shell.publish((self.on)(Event::Text(t)));
                            shell.capture_event();
                        }
                    }
                }
            }
            _ => {}
        }
    }
}

impl<'a, M: Clone + 'a> From<GridView<'a, M>> for Element<'a, M, cosmic::Theme, Renderer> {
    fn from(v: GridView<'a, M>) -> Self {
        Element::new(v)
    }
}
