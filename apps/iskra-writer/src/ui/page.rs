//! The page area: pages as images (rasterized by our renderer, so the screen matches the PDF),
//! with the selection, caret, find hits and spelling marks drawn over them. Clicks and keys go
//! out as [`Input`] for the app to turn into edits.

use crate::layout::{DocLayout, Item};
use crate::render::raster::{self, Raster};
use cosmic::Renderer;
use cosmic::iced::core::{
    Border, Shell,
    clipboard::Clipboard,
    image,
    input_method::{Event as ImeEvent, InputMethod, Purpose},
    keyboard::{Key, key::Named},
    layout::{self, Layout},
    renderer::{self, Quad, Renderer as _},
    widget::{self, Widget, operation, tree},
    window::Event as WindowEvent,
};
use cosmic::iced::{Color, Element, Length, Point, Rectangle, Size, event::Event, keyboard::Event as KeyEvent, keyboard::Modifiers, mouse};
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::{Arc, Mutex};
use std::time::Instant;

/// Points to logical pixels at 100 %: 96 dpi.
pub const PX: f32 = 96.0 / 72.0;
pub const GAP: f32 = 24.0;

#[derive(Clone, Debug)]
pub enum Input {
    /// A press at page coordinates (points); `count` 1, 2 or 3 for single/double/triple click.
    Press { page: usize, x: f32, y: f32, count: u8, shift: bool },
    Drag { page: usize, x: f32, y: f32 },
    Release,
    Context { page: usize, x: f32, y: f32 },
    Key { key: Named, mods: Modifiers },
    Text(String),
}

/// Rendered pages, kept between frames: a page is redrawn only when what is on it changed.
#[derive(Default)]
pub struct Cache {
    pub raster: Raster,
    /// By page: its signature, its image, and the image before it. iced uploads a new image on a
    /// worker thread and skips it until then, so the old one is drawn under it meanwhile; without
    /// it the page blinks white at each key.
    pages: HashMap<usize, (u64, image::Handle, Option<image::Handle>)>,
}

impl Cache {
    pub fn clear(&mut self) {
        self.pages.clear();
        self.raster.forget_images();
    }
}

/// What a page shows, as a hash (paragraph layouts are shared Arcs, so unchanged paragraphs keep
/// their pointers).
fn signature(layout: &DocLayout, page: usize, scale: f32) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    scale.to_bits().hash(&mut h);
    let p = &layout.pages[page];
    p.setup.width.to_bits().hash(&mut h);
    p.setup.height.to_bits().hash(&mut h);
    for it in &p.items {
        match it {
            Item::Line { para, line, x, y, .. } => {
                (Arc::as_ptr(para) as usize, *line, x.to_bits(), y.to_bits()).hash(&mut h);
            }
            Item::Rect { x, y, w, h: hh, color } => (1u8, x.to_bits(), y.to_bits(), w.to_bits(), hh.to_bits(), *color).hash(&mut h),
            Item::Rule { x1, y1, x2, y2, w, color } => (2u8, x1.to_bits(), y1.to_bits(), x2.to_bits(), y2.to_bits(), w.to_bits(), *color).hash(&mut h),
            Item::Image { media, x, y, w, h: hh, .. } => (3u8, media.as_ref(), x.to_bits(), y.to_bits(), w.to_bits(), hh.to_bits()).hash(&mut h),
            Item::Shape { x, y, w, h: hh, ellipse, fill, line } => (5u8, x.to_bits(), y.to_bits(), w.to_bits(), hh.to_bits(), *ellipse, *fill, line.map(|b| (b.width.to_bits(), b.color))).hash(&mut h),
            Item::Glyphs { glyphs, x, y } => (4u8, Arc::as_ptr(glyphs) as usize, x.to_bits(), y.to_bits()).hash(&mut h),
        }
    }
    h.finish()
}

pub struct Overlay {
    /// (page, x, y, w, h) in points.
    pub selection: Vec<(usize, f32, f32, f32, f32)>,
    pub hits: Vec<(usize, f32, f32, f32, f32)>,
    /// Spelling: (page, x, baseline y, w).
    pub squiggles: Vec<(usize, f32, f32, f32)>,
    /// (page, x, y, h).
    pub caret: Option<(usize, f32, f32, f32)>,
    pub caret_on: bool,
    pub accent: Color,
}

pub struct PageView<'a, M> {
    pub layout: &'a DocLayout,
    pub media: &'a HashMap<Arc<str>, Arc<Vec<u8>>>,
    pub cache: &'a Mutex<Cache>,
    pub zoom: f32,
    pub overlay: Overlay,
    /// Draw blank pages (images go above in-window dialogs, so they are left out while one is open).
    pub hide: bool,
    pub on_input: Box<dyn Fn(Input) -> M + 'a>,
    pub id: widget::Id,
}

#[derive(Default)]
pub struct State {
    focused: bool,
    dragging: bool,
    last_click: Option<(Instant, Point, u8)>,
    mods: Modifiers,
    caret_px: Option<Rectangle>,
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

impl<'a, M> PageView<'a, M> {
    fn scale(&self) -> f32 {
        self.zoom * PX
    }
    fn width(&self) -> f32 {
        self.layout.pages.iter().map(|p| p.setup.width).fold(0.0, f32::max) * self.scale() + 2.0 * GAP
    }
    fn height(&self) -> f32 {
        self.layout.pages.iter().map(|p| p.setup.height * self.scale() + GAP).sum::<f32>() + GAP
    }
    /// Top-left of each page inside the widget.
    fn origins(&self, bounds: Rectangle) -> Vec<Point> {
        let s = self.scale();
        let mut y = bounds.y + GAP;
        self.layout
            .pages
            .iter()
            .map(|p| {
                let w = p.setup.width * s;
                let pt = Point::new(bounds.x + ((bounds.width - w) / 2.0).max(GAP), y);
                y += p.setup.height * s + GAP;
                pt
            })
            .collect()
    }
    /// Page coordinates (points) under a window point: the nearest page.
    fn to_page(&self, bounds: Rectangle, p: Point) -> Option<(usize, f32, f32)> {
        let s = self.scale();
        let origins = self.origins(bounds);
        let mut best = None;
        for (i, o) in origins.iter().enumerate() {
            let h = self.layout.pages[i].setup.height * s;
            let d = if p.y < o.y { o.y - p.y } else if p.y > o.y + h { p.y - o.y - h } else { 0.0 };
            if best.is_none_or(|(_, bd)| d < bd) {
                best = Some((i, d));
            }
        }
        let (i, _) = best?;
        let o = origins[i];
        Some((i, (p.x - o.x) / s, (p.y - o.y) / s))
    }

    /// Where the caret is inside the widget (for scrolling it into view): y and height, logical.
    pub fn caret_y(layout: &DocLayout, zoom: f32, page: usize, y: f32, h: f32) -> (f32, f32) {
        let s = zoom * PX;
        let top: f32 = GAP + layout.pages[..page].iter().map(|p| p.setup.height * s + GAP).sum::<f32>();
        (top + y * s, h * s)
    }

    /// Top of a page inside the widget.
    pub fn page_top(layout: &DocLayout, zoom: f32, page: usize) -> f32 {
        GAP + layout.pages[..page.min(layout.pages.len())].iter().map(|p| p.setup.height * zoom * PX + GAP).sum::<f32>()
    }
}

impl<'a, M: Clone> Widget<M, cosmic::Theme, Renderer> for PageView<'a, M> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }
    fn state(&self) -> tree::State {
        tree::State::new(State { focused: true, ..Default::default() })
    }
    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fixed(self.height()))
    }
    fn layout(&mut self, _tree: &mut widget::Tree, _r: &Renderer, limits: &layout::Limits) -> layout::Node {
        let w = limits.max().width.max(self.width());
        layout::Node::new(Size::new(w, self.height()))
    }
    fn operate(&mut self, tree: &mut widget::Tree, layout: Layout<'_>, _r: &Renderer, op: &mut dyn widget::Operation) {
        let state = tree.state.downcast_mut::<State>();
        op.focusable(Some(&self.id), layout.bounds(), state);
    }
    fn mouse_interaction(&self, _t: &widget::Tree, layout: Layout<'_>, cursor: mouse::Cursor, _v: &Rectangle, _r: &Renderer) -> mouse::Interaction {
        if cursor.is_over(layout.bounds()) { mouse::Interaction::Text } else { mouse::Interaction::default() }
    }

    fn draw(&self, _tree: &widget::Tree, renderer: &mut Renderer, _theme: &cosmic::Theme, style: &renderer::Style, layout: Layout<'_>, _cursor: mouse::Cursor, viewport: &Rectangle) {
        let bounds = layout.bounds();
        let s = self.scale();
        let sf = style.scale_factor as f32;
        let origins = self.origins(bounds);
        let mut cache = self.cache.lock().unwrap();
        for (i, o) in origins.iter().enumerate() {
            let page = &self.layout.pages[i];
            let rect = Rectangle::new(*o, Size::new(page.setup.width * s, page.setup.height * s));
            if !rect.intersects(viewport) {
                continue;
            }
            // Shadow, then the page image.
            renderer.fill_quad(Quad { bounds: Rectangle::new(Point::new(rect.x + 1.0, rect.y + 2.0), rect.size()), border: Border { radius: 2.0.into(), ..Default::default() }, ..Default::default() }, Color::from_rgba(0.0, 0.0, 0.0, 0.18));
            if self.hide {
                // Just the page outline: dialogs stay readable over it.
                renderer.fill_quad(Quad { bounds: rect, border: Border { width: 1.0, color: Color::from_rgba(0.5, 0.5, 0.5, 0.5), radius: 2.0.into() }, ..Default::default() }, Color::TRANSPARENT);
                continue;
            }
            let px_scale = s * sf;
            let sig = signature(self.layout, i, px_scale);
            let (handle, under) = match cache.pages.get(&i) {
                Some((sg, h, under)) if *sg == sig => (h.clone(), under.clone()),
                old => {
                    // ponytail: the old image stays under the new one until the page changes again.
                    let under = old.map(|(_, h, _)| h.clone());
                    let mut fsl = cosmic::iced::advanced::graphics::text::font_system().write().unwrap();
                    let fs = fsl.raw();
                    let t = Instant::now();
                    let pm = cache.raster.page(fs, self.media, page, px_scale);
                    drop(fsl);
                    if super::timing() {
                        eprintln!("raster page {} at {px_scale}: {:?}", i + 1, t.elapsed());
                    }
                    match pm {
                        Some(pm) => {
                            let h = image::Handle::from_rgba(pm.width(), pm.height(), raster::rgba(&pm));
                            cache.pages.insert(i, (sig, h.clone(), under.clone()));
                            (h, under)
                        }
                        None => continue,
                    }
                }
            };
            for handle in under.into_iter().chain([handle]) {
                image::Renderer::draw_image(
                    renderer,
                    image::Image { handle, filter_method: image::FilterMethod::Linear, rotation: cosmic::iced::Radians(0.0), border_radius: [0.0; 4].into(), opacity: 1.0, snap: true },
                    rect,
                    rect,
                );
            }
        }
        // Drop pages far from view so memory stays small.
        let visible: Vec<usize> = origins.iter().enumerate().filter(|(i, o)| {
            let p = &self.layout.pages[*i];
            let r = Rectangle::new(**o, Size::new(p.setup.width * s, p.setup.height * s));
            r.y < viewport.y + viewport.height * 3.0 && r.y + r.height > viewport.y - viewport.height * 2.0
        }).map(|(i, _)| i).collect();
        cache.pages.retain(|k, _| visible.contains(k));
        drop(cache);

        if self.hide {
            return;
        }
        // Overlays in a layer of their own: in one layer iced draws images above quads.
        renderer.with_layer(*viewport, |renderer| {
        let ov = &self.overlay;
        let at = |page: usize, x: f32, y: f32| origins.get(page).map(|o| Point::new(o.x + x * s, o.y + y * s));
        for &(pg, x, y, w, h) in &ov.hits {
            if let Some(p) = at(pg, x, y) {
                renderer.fill_quad(Quad { bounds: Rectangle::new(p, Size::new(w * s, h * s)), ..Default::default() }, Color::from_rgba(1.0, 0.8, 0.0, 0.35));
            }
        }
        for &(pg, x, y, w, h) in &ov.selection {
            if let Some(p) = at(pg, x, y) {
                let mut c = ov.accent;
                c.a = 0.3;
                renderer.fill_quad(Quad { bounds: Rectangle::new(p, Size::new(w * s, h * s)), ..Default::default() }, c);
            }
        }
        for &(pg, x, y, w) in &ov.squiggles {
            if let Some(p) = at(pg, x, y) {
                // A dotted red line under the word.
                let mut dx = 0.0;
                let step = 2.0f32.max(s * 1.5);
                while dx < w * s {
                    let up = ((dx / step) as i32 % 2) as f32;
                    renderer.fill_quad(Quad { bounds: Rectangle::new(Point::new(p.x + dx, p.y + 1.0 + up), Size::new(step, 1.2)), ..Default::default() }, Color::from_rgb(0.86, 0.15, 0.15));
                    dx += step;
                }
            }
        }
        if let (Some((pg, x, y, h)), true) = (ov.caret, ov.caret_on) {
            if let Some(p) = at(pg, x, y) {
                renderer.fill_quad(Quad { bounds: Rectangle::new(Point::new(p.x - 0.5, p.y), Size::new(1.6, h * s)), ..Default::default() }, Color::BLACK);
            }
        }
        });
    }

    fn update(&mut self, tree: &mut widget::Tree, event: &Event, layout: Layout<'_>, cursor: mouse::Cursor, _r: &Renderer, _c: &mut dyn Clipboard, shell: &mut Shell<'_, M>, _v: &Rectangle) {
        let state = tree.state.downcast_mut::<State>();
        let bounds = layout.bounds();
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(b)) => {
                let Some(p) = cursor.position_over(bounds) else {
                    state.focused = false;
                    return;
                };
                state.focused = true;
                let Some((page, x, y)) = self.to_page(bounds, p) else { return };
                if *b == mouse::Button::Right {
                    shell.publish((self.on_input)(Input::Context { page, x, y }));
                    shell.capture_event();
                    return;
                }
                if *b != mouse::Button::Left {
                    return;
                }
                let now = Instant::now();
                let count = match state.last_click {
                    Some((t, lp, c)) if now.duration_since(t).as_millis() < 450 && lp.distance(p) < 6.0 => c % 3 + 1,
                    _ => 1,
                };
                state.last_click = Some((now, p, count));
                state.dragging = true;
                shell.publish((self.on_input)(Input::Press { page, x, y, count, shift: state.mods.shift() }));
                shell.capture_event();
            }
            Event::Mouse(mouse::Event::CursorMoved { position }) if state.dragging => {
                if let Some((page, x, y)) = self.to_page(bounds, *position) {
                    shell.publish((self.on_input)(Input::Drag { page, x, y }));
                }
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) if state.dragging => {
                state.dragging = false;
                shell.publish((self.on_input)(Input::Release));
            }
            Event::Keyboard(KeyEvent::ModifiersChanged(m)) => state.mods = *m,
            Event::Keyboard(KeyEvent::KeyPressed { key, modifiers, text, .. }) if state.focused => {
                let cmd = modifiers.control() || modifiers.logo();
                match key {
                    Key::Named(n) => {
                        use Named::*;
                        let ours = matches!(n, ArrowLeft | ArrowRight | ArrowUp | ArrowDown | Home | End | PageUp | PageDown | Backspace | Delete | Enter | Tab | Escape);
                        if ours && !(cmd && matches!(n, Tab)) {
                            shell.publish((self.on_input)(Input::Key { key: *n, mods: *modifiers }));
                            shell.capture_event();
                            return;
                        }
                    }
                    _ => {}
                }
                // Typed text (AltGr+a gives "ą": Alt alone does not type).
                if !cmd {
                    if let Some(t) = text {
                        let t: String = t.chars().filter(|c| !c.is_control()).collect();
                        if !t.is_empty() {
                            shell.publish((self.on_input)(Input::Text(t)));
                            shell.capture_event();
                        }
                    }
                }
            }
            Event::InputMethod(ImeEvent::Commit(t)) if state.focused => {
                shell.publish((self.on_input)(Input::Text(t.clone())));
                shell.capture_event();
            }
            Event::Window(WindowEvent::RedrawRequested(_)) if state.focused => {
                let s = self.scale();
                let origins = self.origins(bounds);
                state.caret_px = self.overlay.caret.and_then(|(pg, x, y, h)| origins.get(pg).map(|o| Rectangle::new(Point::new(o.x + x * s, o.y + y * s), Size::new(1.0, h * s))));
                if let Some(r) = state.caret_px {
                    shell.request_input_method(&InputMethod::Enabled { cursor: r, purpose: Purpose::Normal, preedit: None::<cosmic::iced::core::input_method::Preedit<&str>> });
                }
            }
            _ => {}
        }
    }
}

impl<'a, M: Clone + 'a> From<PageView<'a, M>> for Element<'a, M, cosmic::Theme, Renderer> {
    fn from(v: PageView<'a, M>) -> Self {
        Element::new(v)
    }
}
