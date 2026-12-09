//! The horizontal ruler above the page: the page, its margins, the indent markers of the
//! paragraph at the caret (first line, hanging, left, right) and its tab stops. Drag a marker to
//! change the indent, click on the ruler to add a tab stop, drag a tab stop off the ruler to
//! remove it. The change is made when the button is released, so one drag is one undo step.

use super::page::{GAP, PX};
use super::style;
use crate::doc::{TabKind, TabStop};
use cosmic::Renderer;
use cosmic::iced::core::{
    Border, Shell,
    clipboard::Clipboard,
    layout::{self, Layout},
    renderer::{self, Quad, Renderer as _},
    text::{self, Renderer as _},
    widget::{self, Widget, tree},
};
use cosmic::iced::{Color, Element, Length, Pixels, Point, Rectangle, Size, event::Event, mouse};

/// One centimetre in points.
pub const CM: f32 = 72.0 / 2.54;
pub const HEIGHT: f32 = 28.0;

/// The indents of a paragraph, in points; `first` is relative to `left`, as in the model.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Indents {
    pub left: f32,
    pub first: f32,
    pub right: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Marker {
    First,
    /// The lower triangle: the left indent, the first line stays where it is.
    Hanging,
    /// The box under it: the left indent and the first line move together.
    Left,
    Right,
    Tab(usize),
}

/// What the ruler asks the app to change.
#[derive(Clone, Debug, PartialEq)]
pub enum Edit {
    Indents(Indents),
    Tabs(Vec<TabStop>),
}

/// Positions are "points from the left margin" in the model and pixels in the widget.
#[derive(Clone, Copy, Debug)]
pub struct Geometry {
    /// Left edge of the page inside the widget, pixels.
    pub page_x: f32,
    pub scale: f32,
    pub margin_l: f32,
    pub text_w: f32,
}

impl Geometry {
    pub fn x(&self, pt: f32) -> f32 {
        self.page_x + (self.margin_l + pt) * self.scale
    }
    pub fn pt(&self, x: f32) -> f32 {
        (x - self.page_x) / self.scale - self.margin_l
    }
}

/// Positions snap to a millimetre.
pub fn snap(pt: f32) -> f32 {
    (pt / CM * 10.0).round() / 10.0 * CM
}

/// The indents after dragging `m` to `pt` points from the left margin.
pub fn drag(ind: Indents, m: Marker, pt: f32, text_w: f32) -> Indents {
    let pt = snap(pt);
    let first_abs = ind.left + ind.first;
    match m {
        Marker::First => Indents { first: pt.clamp(0.0, text_w) - ind.left, ..ind },
        Marker::Hanging => {
            let left = pt.clamp(0.0, text_w);
            Indents { left, first: first_abs - left, ..ind }
        }
        Marker::Left => Indents { left: pt.clamp(0.0, text_w), ..ind },
        Marker::Right => Indents { right: (text_w - pt).clamp(0.0, text_w), ..ind },
        Marker::Tab(_) => ind,
    }
}

/// The marker under a point (widget pixels, y from the ruler's top), tab stops first.
pub fn hit(g: &Geometry, ind: Indents, tabs: &[TabStop], x: f32, y: f32) -> Option<Marker> {
    let near = |pt: f32| (x - g.x(pt)).abs() <= 6.0;
    if y >= HEIGHT / 2.0 + 2.0 {
        if let Some(i) = tabs.iter().position(|t| near(t.pos)) {
            return Some(Marker::Tab(i));
        }
    }
    let first = ind.left + ind.first;
    if y < HEIGHT / 2.0 && near(first) {
        return Some(Marker::First);
    }
    if y >= HEIGHT / 2.0 && y < HEIGHT - 6.0 && near(ind.left) {
        return Some(Marker::Hanging);
    }
    if y >= HEIGHT - 8.0 && near(ind.left) {
        return Some(Marker::Left);
    }
    if y >= HEIGHT / 2.0 && near(g.text_w - ind.right) {
        return Some(Marker::Right);
    }
    None
}

fn next_kind(k: TabKind) -> TabKind {
    match k {
        TabKind::Left => TabKind::Center,
        TabKind::Center => TabKind::Right,
        TabKind::Right => TabKind::Decimal,
        TabKind::Decimal => TabKind::Left,
    }
}

pub struct Ruler<'a, M> {
    pub page_w: f32,
    pub margin_l: f32,
    pub margin_r: f32,
    pub zoom: f32,
    pub ind: Indents,
    pub tabs: Vec<TabStop>,
    pub on_edit: Box<dyn Fn(Edit) -> M + 'a>,
}

struct Dragging {
    marker: Marker,
    ind: Indents,
    tabs: Vec<TabStop>,
    /// Away from the ruler: a tab stop dropped here is removed.
    off: bool,
}

#[derive(Default)]
struct State {
    drag: Option<Dragging>,
    /// The kind of the next tab stop added (the box at the left end).
    kind: Option<TabKind>,
    hover: Option<Marker>,
}

impl<'a, M> Ruler<'a, M> {
    fn geometry(&self, bounds: Rectangle) -> Geometry {
        let scale = self.zoom * PX;
        let w = self.page_w * scale;
        Geometry { page_x: bounds.x + ((bounds.width - w) / 2.0).max(GAP), scale, margin_l: self.margin_l, text_w: self.page_w - self.margin_l - self.margin_r }
    }
}

fn quad(r: &mut Renderer, x: f32, y: f32, w: f32, h: f32, c: Color) {
    r.fill_quad(Quad { bounds: Rectangle::new(Point::new(x, y), Size::new(w, h)), ..Default::default() }, c);
}

/// A triangle of 2 px rows, 11 px wide: pointing down (the first-line marker) or up.
fn triangle(r: &mut Renderer, cx: f32, y: f32, down: bool, c: Color) {
    for i in 0..6 {
        let w = if down { 11.0 - 2.0 * i as f32 } else { 1.0 + 2.0 * i as f32 };
        quad(r, (cx - w / 2.0).round(), y + 2.0 * i as f32, w, 2.0, c);
    }
}

fn tab_mark(r: &mut Renderer, x: f32, y: f32, k: TabKind, c: Color) {
    let x = x.round();
    match k {
        TabKind::Left => {
            quad(r, x - 1.0, y, 2.0, 9.0, c);
            quad(r, x - 1.0, y + 7.0, 7.0, 2.0, c);
        }
        TabKind::Right => {
            quad(r, x - 1.0, y, 2.0, 9.0, c);
            quad(r, x - 6.0, y + 7.0, 7.0, 2.0, c);
        }
        TabKind::Center => {
            quad(r, x - 1.0, y, 2.0, 9.0, c);
            quad(r, x - 5.0, y + 7.0, 11.0, 2.0, c);
        }
        TabKind::Decimal => {
            quad(r, x - 1.0, y, 2.0, 9.0, c);
            quad(r, x - 5.0, y + 7.0, 11.0, 2.0, c);
            quad(r, x + 3.0, y + 3.0, 2.0, 2.0, c);
        }
    }
}

impl<'a, M: Clone> Widget<M, cosmic::Theme, Renderer> for Ruler<'a, M> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }
    fn state(&self) -> tree::State {
        tree::State::new(State::default())
    }
    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fixed(HEIGHT))
    }
    fn layout(&mut self, _t: &mut widget::Tree, _r: &Renderer, limits: &layout::Limits) -> layout::Node {
        layout::Node::new(Size::new(limits.max().width, HEIGHT))
    }
    fn mouse_interaction(&self, tree: &widget::Tree, layout: Layout<'_>, cursor: mouse::Cursor, _v: &Rectangle, _r: &Renderer) -> mouse::Interaction {
        let st = tree.state.downcast_ref::<State>();
        if st.drag.is_some() {
            mouse::Interaction::Grabbing
        } else if cursor.is_over(layout.bounds()) {
            if st.hover.is_some() { mouse::Interaction::Grab } else { mouse::Interaction::Pointer }
        } else {
            mouse::Interaction::default()
        }
    }

    fn draw(&self, tree: &widget::Tree, r: &mut Renderer, _theme: &cosmic::Theme, _style: &renderer::Style, layout: Layout<'_>, _cursor: mouse::Cursor, _v: &Rectangle) {
        let st = tree.state.downcast_ref::<State>();
        let b = layout.bounds();
        let g = self.geometry(b);
        let (ind, tabs) = st.drag.as_ref().map_or((self.ind, &self.tabs), |d| (d.ind, &d.tabs));
        // The strip: dark outside the page, the page tone outside the margins, paper between them.
        quad(r, b.x, b.y, b.width, b.height, style::SURFACE_1);
        let (px0, px1) = (g.page_x, g.page_x + self.page_w * g.scale);
        quad(r, px0, b.y + 6.0, px1 - px0, b.height - 12.0, style::SURFACE_3);
        quad(r, g.x(0.0), b.y + 6.0, g.text_w * g.scale, b.height - 12.0, style::PAPER);
        // Marks every millimetre, longer at 5 mm, a number at each centimetre. Left of the margin
        // the numbers count up as well, as Word's do.
        let mm = CM / 10.0 * g.scale;
        let n_left = ((g.margin_l / CM) * 10.0).floor() as i32;
        let n_right = ((g.text_w / CM) * 10.0).floor() as i32;
        let tick = |r: &mut Renderer, i: i32, bg_paper: bool| {
            let x = g.x(0.0) + i as f32 * mm;
            let (h, c) = if i % 10 == 0 { (8.0, style::INK) } else if i % 5 == 0 { (6.0, style::INK) } else { (3.0, if bg_paper { Color::from_rgb(0.55, 0.53, 0.5) } else { style::TEXT_3 }) };
            quad(r, x.round(), b.y + b.height / 2.0 - h / 2.0, 1.0, h, c);
        };
        for i in (-n_left..=n_right).filter(|i| i % 10 != 0 || *i == 0) {
            tick(r, i, i >= 0);
        }
        for i in (-n_left..=n_right).filter(|i| i % 10 == 0 && *i != 0) {
            let cm = (i / 10).abs();
            let x = g.x(0.0) + i as f32 * mm;
            let c = if i > 0 { style::INK } else { style::TEXT_2 };
            r.fill_text(
                text::Text { content: cm.to_string(), bounds: Size::new(24.0, 16.0), size: Pixels(12.0), line_height: text::LineHeight::Absolute(Pixels(16.0)), font: cosmic::iced::Font::DEFAULT, align_x: text::Alignment::Center, align_y: cosmic::iced::alignment::Vertical::Center, shaping: text::Shaping::Basic, wrapping: text::Wrapping::None, ellipsize: text::Ellipsize::None },
                Point::new(x - 12.0, b.y + b.height / 2.0 - 8.0),
                c,
                b,
            );
        }
        // Tab stops.
        for (i, t) in tabs.iter().enumerate() {
            let on = st.drag.as_ref().is_some_and(|d| d.marker == Marker::Tab(i)) || st.hover == Some(Marker::Tab(i));
            tab_mark(r, g.x(t.pos), b.y + b.height - 11.0, t.kind, if on { style::EMBER } else { style::INK });
        }
        // The tab kind box at the left end.
        let k = st.kind.unwrap_or(TabKind::Left);
        r.fill_quad(Quad { bounds: Rectangle::new(Point::new(b.x + 6.0, b.y + 3.0), Size::new(22.0, 22.0)), border: Border { radius: 4.0.into(), width: 1.0, color: style::LINE_STRONG }, ..Default::default() }, style::SURFACE_3);
        tab_mark(r, b.x + 17.0, b.y + 8.0, k, style::TEXT_1);
        // The indent markers: ember while grabbed.
        let col = |m: Marker| if st.drag.as_ref().is_some_and(|d| d.marker == m) || st.hover == Some(m) { style::EMBER } else { style::TEXT_1 };
        triangle(r, g.x(ind.left + ind.first), b.y + 1.0, true, col(Marker::First));
        triangle(r, g.x(ind.left), b.y + b.height / 2.0 + 1.0, false, col(Marker::Hanging));
        quad(r, (g.x(ind.left) - 5.0).round(), b.y + b.height - 7.0, 11.0, 5.0, col(Marker::Left));
        triangle(r, g.x(g.text_w - ind.right), b.y + b.height / 2.0 + 1.0, false, col(Marker::Right));
    }

    fn update(&mut self, tree: &mut widget::Tree, event: &Event, layout: Layout<'_>, cursor: mouse::Cursor, _r: &Renderer, _c: &mut dyn Clipboard, shell: &mut Shell<'_, M>, _v: &Rectangle) {
        let st = tree.state.downcast_mut::<State>();
        let b = layout.bounds();
        let g = self.geometry(b);
        match event {
            Event::Mouse(mouse::Event::CursorMoved { position }) => {
                if let Some(d) = &mut st.drag {
                    let pt = g.pt(position.x);
                    match d.marker {
                        Marker::Tab(i) => {
                            d.off = (position.y - b.y) < -14.0 || (position.y - b.y) > HEIGHT + 14.0;
                            if let Some(t) = d.tabs.get_mut(i) {
                                t.pos = snap(pt).clamp(0.0, g.text_w);
                            }
                        }
                        m => d.ind = drag(self.ind, m, pt, g.text_w),
                    }
                    shell.request_redraw();
                } else {
                    let over = cursor.position_over(b).and_then(|p| hit(&g, self.ind, &self.tabs, p.x, p.y - b.y));
                    if over != st.hover {
                        st.hover = over;
                        shell.request_redraw();
                    }
                }
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let Some(p) = cursor.position_over(b) else { return };
                shell.capture_event();
                if p.x < b.x + 30.0 {
                    st.kind = Some(next_kind(st.kind.unwrap_or(TabKind::Left)));
                    shell.request_redraw();
                    return;
                }
                let y = p.y - b.y;
                let mut tabs = self.tabs.clone();
                let marker = match hit(&g, self.ind, &tabs, p.x, y) {
                    Some(m) => m,
                    None => {
                        // A click on the strip inside the margins adds a tab stop there.
                        let pt = snap(g.pt(p.x));
                        if !(0.0..=g.text_w).contains(&pt) {
                            return;
                        }
                        tabs.push(TabStop { pos: pt, kind: st.kind.unwrap_or(TabKind::Left), leader: false });
                        tabs.sort_by(|a, b| a.pos.total_cmp(&b.pos));
                        Marker::Tab(tabs.iter().position(|t| t.pos == pt).unwrap_or(0))
                    }
                };
                st.drag = Some(Dragging { marker, ind: self.ind, tabs, off: false });
                shell.request_redraw();
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                if let Some(d) = st.drag.take() {
                    shell.capture_event();
                    match d.marker {
                        Marker::Tab(i) => {
                            let mut tabs = d.tabs;
                            if d.off && i < tabs.len() {
                                tabs.remove(i);
                            }
                            tabs.sort_by(|a, b| a.pos.total_cmp(&b.pos));
                            if tabs != self.tabs {
                                shell.publish((self.on_edit)(Edit::Tabs(tabs)));
                            }
                        }
                        _ => {
                            if d.ind != self.ind {
                                shell.publish((self.on_edit)(Edit::Indents(d.ind)));
                            }
                        }
                    }
                    shell.request_redraw();
                }
            }
            _ => {}
        }
    }
}

impl<'a, M: Clone + 'a> From<Ruler<'a, M>> for Element<'a, M, cosmic::Theme, Renderer> {
    fn from(v: Ruler<'a, M>) -> Self {
        Element::new(v)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn g() -> Geometry {
        Geometry { page_x: 120.0, scale: PX, margin_l: 70.9, text_w: 453.5 }
    }

    #[test]
    fn dragging_the_first_line_marker_by_a_centimetre() {
        let g = g();
        let ind = Indents { left: 0.0, first: 0.0, right: 0.0 };
        let from = g.x(0.0);
        let to = from + CM * g.scale; // 1 cm to the right
        let after = drag(ind, Marker::First, g.pt(to), g.text_w);
        assert!((after.first - CM).abs() < 0.01, "{after:?}");
        assert_eq!(after.left, 0.0);
        // The marker is found where it is drawn, and not elsewhere.
        assert_eq!(hit(&g, ind, &[], from, 3.0), Some(Marker::First));
        assert_eq!(hit(&g, ind, &[], from, HEIGHT - 12.0), Some(Marker::Hanging));
        assert_eq!(hit(&g, ind, &[], from + 40.0, 3.0), None);
    }

    #[test]
    fn hanging_keeps_the_first_line_and_left_moves_both() {
        let ind = Indents { left: 2.0 * CM, first: -CM, right: 0.0 };
        let h = drag(ind, Marker::Hanging, 3.0 * CM, 20.0 * CM);
        assert!((h.left + h.first - CM).abs() < 0.01, "first line stays at 1 cm: {h:?}");
        let l = drag(ind, Marker::Left, 3.0 * CM, 20.0 * CM);
        assert!((l.left + l.first - 2.0 * CM).abs() < 0.01, "both move: {l:?}");
        let r = drag(ind, Marker::Right, 19.0 * CM, 20.0 * CM);
        assert!((r.right - CM).abs() < 0.01);
    }

    #[test]
    fn tab_stops_are_found_and_kinds_cycle() {
        let g = g();
        let tabs = [TabStop { pos: 3.0 * CM, kind: TabKind::Left, leader: false }];
        let ind = Indents { left: 0.0, first: 0.0, right: 0.0 };
        assert_eq!(hit(&g, ind, &tabs, g.x(3.0 * CM) + 2.0, HEIGHT - 5.0), Some(Marker::Tab(0)));
        let mut k = TabKind::Left;
        for _ in 0..4 {
            k = next_kind(k);
        }
        assert_eq!(k, TabKind::Left);
    }
}
