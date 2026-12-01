//! Window management: placement, title bars, focus, minimise, maximise and tiling.

use std::cell::{Ref, RefCell, RefMut};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

use smithay::{
    backend::renderer::element::memory::MemoryRenderBuffer,
    desktop::{layer_map_for_output, Window, WindowSurfaceType},
    reexports::{
        wayland_protocols::xdg::shell::server::xdg_toplevel::State,
        wayland_server::protocol::wl_surface::WlSurface,
    },
    utils::{IsAlive, Logical, Point, Rectangle, Size, SERIAL_COUNTER},
    wayland::{
        compositor::with_states,
        shell::xdg::{SurfaceCachedState, ToplevelSurface, XdgToplevelSurfaceData},
    },
};

use crate::{
    decor::{button_at, Button, Pointer, TitleKey, TITLE_H},
    grabs::resize_grab::ResizeEdge,
    Comp,
};

pub type LRect = Rectangle<i32, Logical>;

/// How far outside a window its edges can be grabbed, and how long its corners are.
const GRIP: i32 = 8;
const CORNER: i32 = 22;

pub struct WinState {
    pub id: u64,
    /// The client lets us draw the title bar.
    pub ssd: bool,
    /// When it was first placed on the screen (for the opening animation).
    pub opened: Option<Instant>,
    /// Where it was before being maximised, tiled or minimised.
    pub restore: Option<LRect>,
    pub hidden_at: Option<Point<i32, Logical>>,
    /// Maximised or tiled to this area (title bar included).
    pub snapped: Option<LRect>,
    pub maximized: bool,
    pub hover: Option<Button>,
    pub title: Option<(TitleKey, MemoryRenderBuffer)>,
    pub shadow: Option<((i32, i32, bool), Vec<((i32, i32), MemoryRenderBuffer)>)>,
}

fn cell(window: &Window) -> &RefCell<WinState> {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    window.user_data().insert_if_missing(|| {
        RefCell::new(WinState {
            id: NEXT.fetch_add(1, Ordering::Relaxed),
            ssd: false,
            opened: None,
            restore: None,
            hidden_at: None,
            snapped: None,
            maximized: false,
            hover: None,
            title: None,
            shadow: None,
        })
    });
    window.user_data().get().unwrap()
}

pub fn win(window: &Window) -> Ref<'_, WinState> {
    cell(window).borrow()
}

pub fn win_mut(window: &Window) -> RefMut<'_, WinState> {
    cell(window).borrow_mut()
}

/// (title, app id)
pub fn names(window: &Window) -> (String, String) {
    with_states(window.toplevel().unwrap().wl_surface(), |states| {
        let data = states.data_map.get::<XdgToplevelSurfaceData>().unwrap().lock().unwrap();
        (data.title.clone().unwrap_or_default(), data.app_id.clone().unwrap_or_default())
    })
}

fn title_h(window: &Window) -> i32 {
    if win(window).ssd { TITLE_H } else { 0 }
}

/// What is under the pointer among the windows.
pub enum Hit {
    Surface(Window, WlSurface, Point<f64, Logical>),
    Title(Window, Option<Button>),
    Edge(Window, ResizeEdge),
}

fn pointer_for(edges: ResizeEdge) -> Pointer {
    let (x, y) = (ResizeEdge::LEFT | ResizeEdge::RIGHT, ResizeEdge::TOP | ResizeEdge::BOTTOM);
    match (edges.intersects(x), edges.intersects(y)) {
        (true, false) => Pointer::Horizontal,
        (false, true) => Pointer::Vertical,
        _ if edges == ResizeEdge::TOP_LEFT || edges == ResizeEdge::BOTTOM_RIGHT => Pointer::Diagonal,
        _ => Pointer::Antidiagonal,
    }
}

/// The app does not want its window resized.
fn fixed_size(window: &Window) -> bool {
    with_states(window.toplevel().unwrap().wl_surface(), |states| {
        let mut cached = states.cached_state.get::<SurfaceCachedState>();
        let (min, max) = (cached.current().min_size, cached.current().max_size);
        max.w > 0 && max.h > 0 && min == max
    })
}

/// Which edges of `r` the point just outside it is at; None further away.
fn edges_at(r: LRect, at: Point<i32, Logical>) -> Option<ResizeEdge> {
    let outer = LRect::new((r.loc.x - GRIP, r.loc.y - GRIP).into(), (r.size.w + 2 * GRIP, r.size.h + 2 * GRIP).into());
    if !outer.contains(at) || r.contains(at) {
        return None;
    }
    let (x, y) = (at.x - r.loc.x, at.y - r.loc.y);
    let (w, h) = (r.size.w, r.size.h);
    let (beside, above) = (!(0..w).contains(&x), !(0..h).contains(&y));
    let mut edges = ResizeEdge::empty();
    edges.set(ResizeEdge::LEFT, x < 0 || above && x < CORNER);
    edges.set(ResizeEdge::RIGHT, x >= w || above && x >= w - CORNER);
    edges.set(ResizeEdge::TOP, y < 0 || beside && y < CORNER);
    edges.set(ResizeEdge::BOTTOM, y >= h || beside && y >= h - CORNER);
    Some(edges)
}

impl Comp {
    pub fn window_of(&self, toplevel: &ToplevelSurface) -> Option<Window> {
        self.all_windows().find(|w| w.toplevel() == Some(toplevel)).cloned()
    }

    /// Shown windows (back to front), then the minimised ones.
    pub fn all_windows(&self) -> impl Iterator<Item = &Window> {
        self.space.elements().chain(&self.minimized)
    }

    pub fn window_hit(&self, pos: Point<f64, Logical>) -> Option<Hit> {
        self.space.elements().rev().find_map(|window| {
            let loc = self.space.element_location(window)?;
            let geo = window.geometry();
            let origin = loc - geo.loc;
            if let Some((s, p)) = window.surface_under(pos - origin.to_f64(), WindowSurfaceType::ALL) {
                return Some(Hit::Surface(window.clone(), s, (p + origin).to_f64()));
            }
            let h = title_h(window);
            let bar = LRect::new((loc.x, loc.y - h).into(), (geo.size.w, h).into());
            let at = pos.to_i32_floor::<i32>();
            if h == 0 {
                return None; // it draws its own edges
            }
            if bar.contains(at) {
                let b = button_at(geo.size.w, at.x - bar.loc.x, at.y - bar.loc.y);
                return Some(Hit::Title(window.clone(), b));
            }
            if win(window).snapped.is_some() || fixed_size(window) {
                return None;
            }
            let all = LRect::new(bar.loc, (geo.size.w, geo.size.h + h).into());
            edges_at(all, at).map(|e| Hit::Edge(window.clone(), e))
        })
    }

    /// Screen area not reserved by panels.
    pub fn work_area(&self) -> LRect {
        let output = self.space.outputs().next().unwrap();
        layer_map_for_output(output).non_exclusive_zone()
    }

    /// Call on commit: gives a new window its place once its size is known.
    pub fn place_window(&mut self, window: &Window) {
        let size = window.geometry().size;
        if win(window).opened.is_some() || size.w == 0 || size.h == 0 {
            return;
        }
        if (size.w, size.h) == self.screen && !win(window).ssd {
            // Full screen without a title bar: the login screen.
            win_mut(window).opened = Some(Instant::now());
            self.space.map_element(window.clone(), (0, 0), true);
            return;
        }
        let (area, th) = (self.work_area(), title_h(window));
        // Never larger than the free space: the rest would be under the dock.
        let fits = Size::from((size.w.min(area.size.w - 2 * GRIP), size.h.min(area.size.h - th - 2 * GRIP)));
        let size = if fits == size || fixed_size(window) {
            size
        } else {
            let toplevel = window.toplevel().unwrap();
            toplevel.with_pending_state(|s| s.size = Some(fits));
            toplevel.send_pending_configure();
            fits
        };
        // Each further window a little lower and to the right.
        let step = self.space.elements().filter(|w| win(w).opened.is_some()).count() as i32 % 6 * 28;
        let x = area.loc.x + (area.size.w - size.w) / 2 + step;
        let y = area.loc.y + (area.size.h - size.h - th) / 2 + step;
        let max_x = area.loc.x + area.size.w - size.w;
        let max_y = area.loc.y + area.size.h - size.h;
        let loc = (x.min(max_x).max(area.loc.x), y.min(max_y - th).max(area.loc.y) + th);
        win_mut(window).opened = Some(Instant::now());
        self.space.map_element(window.clone(), loc, true);
    }

    pub fn focus_window(&mut self, window: Option<&Window>) {
        if let Some(w) = window {
            // Not in the `if let`: the borrow would last for its whole body, which borrows again.
            let hidden_at = win_mut(w).hidden_at.take();
            if let Some(at) = hidden_at {
                self.minimized.retain(|m| m != w);
                win_mut(w).opened = Some(Instant::now());
                self.space.map_element(w.clone(), at, true);
            }
            self.space.raise_element(w, true);
        }
        for w in self.space.elements() {
            w.set_activated(Some(w) == window);
            w.toplevel().unwrap().send_pending_configure();
        }
        let surface = window.map(|w| w.toplevel().unwrap().wl_surface().clone());
        let keyboard = self.seat.get_keyboard().unwrap();
        keyboard.set_focus(self, surface, SERIAL_COUNTER.next_serial());
    }

    pub fn focused_window(&self) -> Option<Window> {
        let focus = self.seat.get_keyboard().unwrap().current_focus()?;
        self.space.elements().find(|w| w.toplevel().unwrap().wl_surface() == &focus).cloned()
    }

    pub fn focus_front(&mut self) {
        let front = self.space.elements().next_back().cloned();
        self.focus_window(front.as_ref());
    }

    pub fn minimize(&mut self, window: &Window) {
        let Some(at) = self.space.element_location(window) else { return };
        win_mut(window).hidden_at = Some(at);
        self.space.unmap_elem(window);
        self.minimized.push(window.clone());
        self.focus_front();
    }

    pub fn toggle_maximized(&mut self, window: &Window) {
        if win(window).maximized {
            self.snap(window, None, false);
        } else {
            let area = self.work_area();
            self.snap(window, Some(area), true);
        }
    }

    /// Fills `area` (title bar included), or goes back to the old place with `None`.
    pub fn snap(&mut self, window: &Window, area: Option<LRect>, maximized: bool) {
        let Some(loc) = self.space.element_location(window) else { return };
        let toplevel = window.toplevel().unwrap();
        if fixed_size(window) {
            toplevel.send_pending_configure();
            return;
        }
        let th = title_h(window);
        let rect = {
            let mut st = win_mut(window);
            if area.is_some() && st.restore.is_none() {
                st.restore = Some(LRect::new(loc, window.geometry().size));
            }
            (st.snapped, st.maximized) = (area, maximized);
            match area {
                Some(a) => LRect::new((a.loc.x, a.loc.y + th).into(), (a.size.w, a.size.h - th).into()),
                None => match st.restore.take() {
                    Some(r) => r,
                    None => return,
                },
            }
        };
        toplevel.with_pending_state(|s| {
            if maximized {
                s.states.set(State::Maximized);
            } else {
                s.states.unset(State::Maximized);
            }
            s.size = Some(rect.size);
        });
        toplevel.send_pending_configure();
        self.space.map_element(window.clone(), rect.loc, true);
    }

    /// Fits maximised windows again if the panels changed the free space. True: it did.
    pub fn fit_maximized(&mut self) -> bool {
        let area = self.work_area();
        if self.fitted.replace(area) == Some(area) {
            return false;
        }
        let windows: Vec<Window> = self.space.elements().filter(|w| win(w).maximized).cloned().collect();
        let focused = self.focused_window();
        for window in &windows {
            self.snap(window, Some(area), true);
        }
        // `snap` raises the window: the focused one stays in front.
        if let Some(window) = focused.filter(|_| !windows.is_empty()) {
            self.space.raise_element(&window, true);
        }
        true
    }

    /// Tiles the window to the left or right half.
    pub fn tile(&mut self, window: &Window, right: bool) {
        let mut area = self.work_area();
        area.size.w /= 2;
        if right {
            area.loc.x += area.size.w;
        }
        self.snap(window, Some(area), false);
    }

    /// The pointer moved: updates which title bar button is lit.
    pub fn update_hover(&mut self, pos: Point<f64, Logical>) {
        let over_layer = self.layer_under(pos, &crate::input::TOP_LAYERS).is_some();
        let (mut hit, mut shape) = (None, Pointer::Arrow);
        match self.window_hit(pos) {
            Some(Hit::Title(w, b)) if !over_layer => hit = Some((w, b)),
            Some(Hit::Edge(_, e)) if !over_layer => shape = pointer_for(e),
            _ => {}
        }
        // While a window is being resized, the pointer keeps its arrows.
        if !self.seat.get_pointer().unwrap().is_grabbed() {
            self.pointer = shape;
        }
        for w in self.space.elements() {
            win_mut(w).hover = hit.as_ref().filter(|(h, _)| h == w).and_then(|(_, b)| *b);
        }
    }

    pub fn forget_dead_windows(&mut self) {
        self.minimized.retain(|w| w.alive());
        // The focused window closed: the next one takes over.
        let keyboard = self.seat.get_keyboard().unwrap();
        if keyboard.current_focus().is_none_or(|s| !s.alive()) && self.had_focus {
            self.focus_front();
        }
        self.had_focus = keyboard.current_focus().is_some();
    }
}
