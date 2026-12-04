//! The output. Two passes into persistent pixman buffers:
//!  1. `scene`: wallpaper, windows with decorations, lower layers (damage-tracked);
//!  2. `frame`: a copy of the changed part of `scene`, frosted behind Iskra's own panels, with the
//!     upper layers drawn on top. Glass is only blurred again when the scene behind it changed.
//! A `Screen` (an Orbital window, or the display itself) then shows the changed part of `frame`.

use std::cell::RefCell;
use std::collections::HashMap;
use std::os::fd::{BorrowedFd, RawFd};
use std::time::{Duration, Instant};

use orbclient::Event;
use smithay::{
    backend::{
        allocator::Fourcc,
        renderer::{
            damage::OutputDamageTracker,
            element::{
                memory::{MemoryRenderBuffer, MemoryRenderBufferRenderElement},
                render_elements,
                surface::WaylandSurfaceRenderElement,
                utils::CropRenderElement,
                AsRenderElements, Element, Kind,
            },
            pixman::PixmanRenderer,
            utils::draw_render_elements,
            Bind, Frame, Offscreen, Renderer,
        },
    },
    desktop::{layer_map_for_output, Window},
    output::{Mode, Output, PhysicalProperties, Subpixel},
    reexports::{
        calloop::{generic::Generic, EventLoop, Interest, Mode as Trigger, PostAction},
        pixman::Image,
    },
    utils::{Logical, Physical, Point, Rectangle, Scale, Transform},
    wayland::shell::wlr_layer::Layer,
};

use crate::{
    decor::{self, sd_rrect, Pointer, TitleKey, TITLE_H},
    effects,
    shell::{names, win, win_mut, WinState},
    Comp,
};

pub type Rect = Rectangle<i32, Physical>;

const FRAME: Duration = Duration::from_micros(16_667);
const ANIMATION: f32 = 0.18;
/// The longest wait while nothing changes. Input and clients wake the loop; this bounds the delay
/// if Redox loses such an event.
const IDLE: Duration = Duration::from_millis(50);
/// Frames drawn after the last change, so late state (focus, frame callbacks) is never left out.
const SETTLE: u8 = 3;

pub trait Screen {
    fn size(&self) -> (i32, i32);
    /// Pending input. The second value is true when the whole screen must be redrawn.
    fn events(&mut self) -> (Vec<Event>, bool);
    /// Readable when there is input; None: the loop has to poll. Valid as long as the screen is.
    fn input_fd(&self) -> Option<RawFd> {
        None
    }
    /// Shows `damage` (if any) of the frame `src`, which is `stride` pixels wide, and the pointer.
    fn present(&mut self, src: &[u32], stride: usize, damage: Option<Rect>, pointer: (i32, i32), shape: Pointer) -> bool;
}

render_elements! {
    SceneElement<=PixmanRenderer>;
    Surface=WaylandSurfaceRenderElement<PixmanRenderer>,
    Cropped=CropRenderElement<WaylandSurfaceRenderElement<PixmanRenderer>>,
    Memory=MemoryRenderBufferRenderElement<PixmanRenderer>,
}

/// A frosted area: behind an Iskra panel.
#[derive(Clone, Copy, PartialEq)]
struct Glass {
    rect: Rect,
    radius: f32,
    alpha: f32,
}

/// 0..=1 progress of an animation that began at `start`, easing out.
fn progress(start: Instant) -> f32 {
    let t = (start.elapsed().as_secs_f32() / ANIMATION).min(1.0);
    1.0 - (1.0 - t).powi(3)
}

type Buffer = Image<'static, 'static>;

/// The pixels of one of our buffers.
fn pixels(buffer: &mut Buffer, h: i32) -> (&mut [u32], usize) {
    let stride = buffer.stride() / 4;
    // SAFETY: the buffer is h * stride pixels, owned by the Image we hold mutably.
    let px = unsafe { std::slice::from_raw_parts_mut(buffer.data() as *mut u32, stride * h as usize) };
    (px, stride)
}

struct Painter {
    font: Option<fontdue::Font>,
    wallpaper: MemoryRenderBuffer,
    backdrop: MemoryRenderBuffer,
}

impl Painter {
    fn memory(
        &self, r: &mut PixmanRenderer, buffer: &MemoryRenderBuffer, at: (i32, i32), alpha: f32,
    ) -> Option<SceneElement> {
        let at = Point::<i32, Physical>::from(at).to_f64();
        MemoryRenderBufferRenderElement::from_buffer(r, at, buffer, Some(alpha), None, None, Kind::Unspecified)
            .map_err(|err| eprintln!("iskra-comp: decoration: {err}"))
            .ok()
            .map(SceneElement::from)
    }

    /// Front to back: the surface, its title bar, its shadow.
    fn window(&self, state: &Comp, r: &mut PixmanRenderer, window: &Window, active: bool, out: &mut Vec<SceneElement>) {
        let (Some(loc), Some(opened)) = (state.space.element_location(window), win(window).opened) else {
            return;
        };
        let geo = window.geometry();
        let alpha = progress(opened);
        let y = loc.y + ((1.0 - alpha) * 14.0) as i32; // rises into place
        let origin = Point::<i32, Physical>::from((loc.x - geo.loc.x, y - geo.loc.y));
        type Surface = WaylandSurfaceRenderElement<PixmanRenderer>;
        let scale = Scale::from(1.0);
        if win(window).ssd && win(window).snapped.is_none() {
            // Round bottom corners: the window in pieces, its last rows ever narrower. This needs
            // no buffer of its own, and damage tracking works as usual.
            let (x, w, bottom) = (loc.x, geo.size.w, y + geo.size.h);
            let body = Rect::new((x, y).into(), (w, geo.size.h).into());
            let rows = decor::corner_rows();
            let upper = Rect::new((x, y).into(), (w, (geo.size.h - decor::RADIUS as i32).max(0)).into());
            let cut = rows.iter().map(|(row, n, inset)| {
                Rect::new((x + inset, bottom - row - n).into(), ((w - 2 * inset).max(0), *n).into())
            });
            let cut: Vec<Rect> = std::iter::once(upper).chain(cut).collect();
            // Menus may reach outside the window: they stay whole, and in front.
            for e in window.render_elements::<Surface>(r, origin, scale, alpha) {
                if !body.contains_rect(e.geometry(scale)) {
                    out.push(e.into());
                }
            }
            for area in cut {
                for e in window.render_elements::<Surface>(r, origin, scale, alpha) {
                    if body.contains_rect(e.geometry(scale)) {
                        out.extend(CropRenderElement::from_element(e, scale, area).map(SceneElement::from));
                    }
                }
            }
        } else {
            out.extend(window.render_elements::<SceneElement>(r, origin, scale, alpha));
        }

        let mut st = win_mut(window);
        if !st.ssd {
            // It draws its own title bar (COSMIC apps). Those get our shadow, unless they bring
            // one (then their geometry is inset) or fill the screen (the login screen).
            let plain = geo.loc == (0, 0).into() && geo.size.w.min(geo.size.h) > 4 * decor::RADIUS as i32;
            if !plain || (geo.size.w, geo.size.h) == state.screen {
                return;
            }
            let round = st.snapped.is_none();
            self.behind(r, (loc.x, y, geo.size.w, geo.size.h), round, state.screen, alpha, out);
            if round {
                self.shadow(r, &mut st, (geo.size.w, geo.size.h, active), (loc.x, y), alpha, out);
            }
            return;
        }
        let key = TitleKey {
            w: geo.size.w,
            title: names(window).0,
            active,
            maximized: st.maximized,
            hover: st.hover,
        };
        if st.title.as_ref().map(|(k, _)| k) != Some(&key) {
            let buffer = decor::title_bar(&key, self.font.as_ref());
            st.title = Some((key, buffer));
        }
        let top = y - TITLE_H;
        out.extend(self.memory(r, &st.title.as_ref().unwrap().1, (loc.x, top), alpha));
        if st.snapped.is_some() {
            return;
        }
        self.shadow(r, &mut st, (geo.size.w, geo.size.h + TITLE_H, active), (loc.x, top), alpha, out);
    }

    /// The blurred wallpaper behind a window, which shows where the window is see-through.
    fn behind(
        &self, r: &mut PixmanRenderer, (x, y, w, h): (i32, i32, i32, i32), round: bool, screen: (i32, i32),
        alpha: f32, out: &mut Vec<SceneElement>,
    ) {
        let mut areas = Vec::new();
        if round {
            // Cut like the bottom corners of other windows.
            let radius = decor::RADIUS as i32;
            areas.push((x, y + radius, w, h - 2 * radius));
            for (row, n, inset) in decor::corner_rows() {
                areas.push((x + inset, y + row, w - 2 * inset, n));
                areas.push((x + inset, y + h - row - n, w - 2 * inset, n));
            }
        } else {
            areas.push((x, y, w, h));
        }
        let screen = Rect::from_size(screen.into());
        for (x, y, w, h) in areas {
            // The source must be inside the buffer.
            let Some(a) = Rect::new((x, y).into(), (w, h).into()).intersection(screen) else { continue };
            if a.size.w == 0 || a.size.h == 0 {
                continue;
            }
            let src = Rectangle::<i32, Logical>::new((a.loc.x, a.loc.y).into(), (a.size.w, a.size.h).into());
            let (at, size) = (a.loc.to_f64(), src.size);
            let part = MemoryRenderBufferRenderElement::from_buffer(
                r, at, &self.backdrop, Some(alpha), Some(src.to_f64()), Some(size), Kind::Unspecified,
            );
            match part {
                Ok(part) => out.push(part.into()),
                Err(err) => eprintln!("iskra-comp: backdrop: {err}"),
            }
        }
    }

    fn shadow(
        &self, r: &mut PixmanRenderer, st: &mut WinState, key: (i32, i32, bool), (left, top): (i32, i32),
        alpha: f32, out: &mut Vec<SceneElement>,
    ) {
        if st.shadow.as_ref().map(|(k, _)| k) != Some(&key) {
            st.shadow = Some((key, decor::shadow(key.0, key.1, key.2, None)));
        }
        for ((x, sy), strip) in &st.shadow.as_ref().unwrap().1 {
            out.extend(self.memory(r, strip, (left + x, top + sy), alpha));
        }
    }

    /// The shadows of the floating glass panels, on the windows behind them.
    fn panel_shadows(&self, output: &Output, r: &mut PixmanRenderer, out: &mut Vec<SceneElement>) {
        type Cache = RefCell<Option<((i32, i32), Vec<((i32, i32), MemoryRenderBuffer)>)>>;
        let map = layer_map_for_output(output);
        for which in [Layer::Overlay, Layer::Top] {
            for layer in map.layers_on(which).rev() {
                let Some(geo) = map.layer_geometry(layer) else { continue };
                let Some(radius) = glass_radius(layer.namespace()).filter(|r| *r > 0.0) else { continue };
                let size = (geo.size.w, geo.size.h);
                if size.0.min(size.1) < 2 * radius as i32 {
                    continue;
                }
                layer.user_data().insert_if_missing(Instant::now);
                let alpha = progress(*layer.user_data().get::<Instant>().unwrap());
                layer.user_data().insert_if_missing(|| Cache::new(None));
                let mut cache = layer.user_data().get::<Cache>().unwrap().borrow_mut();
                if cache.as_ref().map(|(s, _)| *s) != Some(size) {
                    *cache = Some((size, decor::shadow(size.0, size.1, true, Some(radius))));
                }
                for ((x, y), strip) in &cache.as_ref().unwrap().1 {
                    out.extend(self.memory(r, strip, (geo.loc.x + x, geo.loc.y + y), alpha));
                }
            }
        }
    }

    fn layer(
        &self, output: &Output, r: &mut PixmanRenderer, which: Layer, out: &mut Vec<SceneElement>,
        mut glass: Option<&mut Vec<Glass>>,
    ) {
        let map = layer_map_for_output(output);
        for layer in map.layers_on(which).rev() {
            let Some(geo) = map.layer_geometry(layer) else { continue };
            if geo.size.w == 0 || geo.size.h == 0 {
                continue;
            }
            layer.user_data().insert_if_missing(Instant::now);
            let alpha = progress(*layer.user_data().get::<Instant>().unwrap());
            let rect = geo.to_physical(1);
            out.extend(layer.render_elements::<SceneElement>(r, rect.loc, Scale::from(1.0), alpha));
            if let Some(glass) = glass.as_deref_mut() {
                let Some(radius) = glass_radius(layer.namespace()).filter(|_| blurred(layer.namespace())) else {
                    continue;
                };
                glass.push(Glass { rect, radius, alpha });
            }
        }
    }
}

/// The radii iskra-desktop gives its surfaces; None: not glass. Surfaces that the user can change
/// end in ":r<radius>", and in ":clear" if nothing is to be blurred behind them.
fn glass_radius(namespace: &str) -> Option<f32> {
    let mut parts = namespace.split(':');
    if !parts.next()?.starts_with("iskra-") {
        return None;
    }
    let radius = parts.next().and_then(|r| r.strip_prefix('r')).and_then(|r| r.parse::<f32>().ok());
    Some(radius.map_or(16.0, |r| r.clamp(0.0, 60.0)))
}

fn blurred(namespace: &str) -> bool {
    !namespace.ends_with(":clear")
}

/// Draws cached frost `src` (the size of `g.rect`) into `dst` within `area`, with round corners.
fn draw_glass(dst: &mut [u32], stride: usize, src: &[u32], g: &Glass, area: Rect) {
    let Some(a) = area.intersection(g.rect) else { return };
    let shape = (0.0, 0.0, g.rect.size.w as f32, g.rect.size.h as f32);
    for y in a.loc.y..a.loc.y + a.size.h {
        for x in a.loc.x..a.loc.x + a.size.w {
            let (gx, gy) = (x - g.rect.loc.x, y - g.rect.loc.y);
            let r = g.radius as i32;
            let corner = (gx < r || gx >= g.rect.size.w - r) && (gy < r || gy >= g.rect.size.h - r);
            let mut cov = g.alpha;
            if corner {
                cov *= (0.5 - sd_rrect(gx as f32 + 0.5, gy as f32 + 0.5, shape, g.radius)).clamp(0.0, 1.0);
            }
            let p = &mut dst[y as usize * stride + x as usize];
            let s = src[(gy * g.rect.size.w + gx) as usize];
            *p = 0xff00_0000 | effects::lerp8(*p, s, (cov * 256.0) as u32);
        }
    }
}

/// Returns the frame step: it reads input, draws if something changed, and says how long to wait
/// (for anything else that happens) before the next call.
pub fn init(
    event_loop: &mut EventLoop<'static, Comp>,
    state: &mut Comp,
    mut screen: Box<dyn Screen>,
) -> Result<impl FnMut(&mut Comp) -> Duration, Box<dyn std::error::Error>> {
    let (w, h) = screen.size();
    eprintln!("iskra-comp: output {w}x{h}");
    let mode = Mode { size: (w, h).into(), refresh: 60_000 };
    let output = Output::new(
        "iskra-0".into(),
        PhysicalProperties {
            size: (0, 0).into(),
            subpixel: Subpixel::Unknown,
            make: "Iskra".into(),
            model: "Display".into(),
            serial_number: "0".into(),
        },
    );
    let _global = output.create_global::<Comp>(&state.display_handle);
    output.change_current_state(Some(mode), Some(Transform::Normal), None, Some((0, 0).into()));
    output.set_preferred(mode);
    state.space.map_output(&output, (0, 0));
    state.screen = (w, h);

    let mut renderer = PixmanRenderer::new()?;
    let mut new_buffer = || Offscreen::<Buffer>::create_buffer(&mut renderer, Fourcc::Xrgb8888, (w, h).into());
    let (mut scene, mut frame_buf) = (new_buffer()?, new_buffer()?);
    let load = move |chosen: Option<&str>| {
        let wallpaper = effects::wallpaper(w, h, chosen);
        (effects::backdrop(&wallpaper).buffer(), wallpaper.buffer())
    };
    let (backdrop, wallpaper) = load(None);
    let mut painter = Painter { font: decor::load_font(), wallpaper, backdrop };
    let mut scene_tracker = OutputDamageTracker::from_output(&output);
    let mut top_tracker = OutputDamageTracker::from_output(&output);
    let mut frost: HashMap<(i32, i32, i32, i32), Vec<u32>> = HashMap::new();
    let mut last_glass: Vec<Glass> = Vec::new();
    let full = Rect::from_size((w, h).into());

    let mut age = 0;
    let mut deadline = Instant::now();
    let mut settle = SETTLE;
    let idle = match screen.input_fd() {
        Some(fd) => {
            // SAFETY: the screen moves into the frame step below, which main() keeps until the
            // process ends.
            let fd = unsafe { BorrowedFd::borrow_raw(fd) };
            // Only wakes the loop: the frame step reads the events.
            event_loop
                .handle()
                .insert_source(Generic::new(fd, Interest::READ, Trigger::Level), |_, _, _| Ok(PostAction::Continue))?;
            IDLE
        }
        None => FRAME,
    };
    let (mut frames, mut render, mut present, mut worst, mut report) =
        (0u32, Duration::ZERO, Duration::ZERO, Duration::ZERO, Instant::now());

    Ok(move |state: &mut Comp| {
        let (events, redraw) = screen.events();
        if redraw || !events.is_empty() {
            state.dirty = true;
        }
        for event in events {
            state.input_event(event.to_option());
        }
        if redraw {
            age = 0;
        }
        if std::mem::take(&mut state.dirty)
            || state.space.elements().any(|w| win(w).opened.is_some_and(|o| progress(o) < 1.0))
            || layer_map_for_output(&output)
                .layers()
                .any(|l| l.user_data().get::<Instant>().is_some_and(|o| progress(*o) < 1.0))
        {
            settle = SETTLE;
        }
        let start = Instant::now();
        // Redox's monotonic clock can step back: never wait for a deadline further than a frame.
        deadline = deadline.min(start + FRAME);
        if settle == 0 || start < deadline {
            let _ = state.display_handle.flush_clients();
            return if settle == 0 { idle } else { deadline.saturating_duration_since(start) };
        }
        settle -= 1;
        if let Some(chosen) = state.new_wallpaper.take() {
            (painter.backdrop, painter.wallpaper) = load(Some(&chosen));
            age = 0;
        }
        if state.fit_maximized() {
            settle = SETTLE;
        }

        // Pass 1: the scene.
        let focused = state.focused_window();
        let mut elements = Vec::new();
        painter.panel_shadows(&output, &mut renderer, &mut elements);
        for window in state.space.elements().rev() {
            painter.window(state, &mut renderer, window, focused.as_ref() == Some(window), &mut elements);
        }
        for layer in [Layer::Bottom, Layer::Background] {
            painter.layer(&output, &mut renderer, layer, &mut elements, None);
        }
        elements.extend(painter.memory(&mut renderer, &painter.wallpaper, (0, 0), 1.0));
        let scene_damage: Vec<Rect> = {
            let mut target = renderer.bind(&mut scene).expect("bind the scene buffer");
            match scene_tracker.render_output(&mut renderer, &mut target, age, &elements, [0.05, 0.07, 0.15, 1.0]) {
                Ok(result) => result.damage.cloned().unwrap_or_default(),
                Err(err) => {
                    eprintln!("iskra-comp: render: {err}");
                    Vec::new()
                }
            }
        };

        // Pass 2: glass and the upper layers.
        let (mut top, mut glass) = (Vec::new(), Vec::new());
        for layer in [Layer::Overlay, Layer::Top] {
            painter.layer(&output, &mut renderer, layer, &mut top, Some(&mut glass));
        }
        let mut changed = scene_damage.clone();
        if let Ok((Some(damage), _)) = top_tracker.damage_output(age, &top) {
            changed.extend(damage);
        }
        if glass != last_glass {
            changed.extend(glass.iter().chain(&last_glass).map(|g| g.rect));
        }
        let key = |r: &Rect| (r.loc.x, r.loc.y, r.size.w, r.size.h);
        frost.retain(|k, _| glass.iter().any(|g| key(&g.rect) == *k));
        for g in &glass {
            let stale = scene_damage.iter().any(|d| d.overlaps(g.rect));
            let Some(r) = g.rect.intersection(full).filter(|r| *r == g.rect) else { continue };
            if stale || !frost.contains_key(&key(&r)) {
                let (src, stride) = pixels(&mut scene, h);
                let area = (r.loc.x as usize, r.loc.y as usize, r.size.w as usize, r.size.h as usize);
                frost.insert(key(&r), effects::frost(src, stride, area, 0, 0));
                changed.push(r);
            }
        }
        last_glass = glass;
        age = 1;

        let damage = changed.into_iter().reduce(|a, b| a.merge(b)).and_then(|r| r.intersection(full));
        if let Some(area) = damage {
            let (src, stride) = pixels(&mut scene, h);
            let (dst, _) = pixels(&mut frame_buf, h);
            let (x, n) = (area.loc.x as usize, area.size.w as usize);
            for y in area.loc.y as usize..(area.loc.y + area.size.h) as usize {
                let row = y * stride + x..y * stride + x + n;
                dst[row.clone()].copy_from_slice(&src[row]);
            }
            // Back to front, like the layers.
            for g in last_glass.iter().rev() {
                if let Some(blurred) = frost.get(&key(&g.rect)) {
                    draw_glass(dst, stride, blurred, g, area);
                }
            }
            let drawn = (|| {
                let mut target = renderer.bind(&mut frame_buf)?;
                let mut frame = renderer.render(&mut target, (w, h).into(), Transform::Normal)?;
                draw_render_elements(&mut frame, 1.0, &top, &[area])?;
                frame.finish().map(|_| ())
            })();
            if let Err(err) = drawn {
                eprintln!("iskra-comp: layers: {err}");
            }
        }
        let rendered = start.elapsed();

        let pointer = state.seat.get_pointer().unwrap().current_location();
        let (src, stride) = pixels(&mut frame_buf, h);
        if screen.present(src, stride, damage, (pointer.x as i32, pointer.y as i32), state.pointer) {
            frames += 1;
            render += rendered;
            // Saturating: Redox's monotonic clock can step back, and statistics must not end the session.
            present += start.elapsed().saturating_sub(rendered);
            worst = worst.max(start.elapsed());
        }
        if report.elapsed() >= Duration::from_secs(5) {
            if frames > 0 {
                let ms = |d: Duration| d.as_secs_f32() * 1000.0;
                eprintln!(
                    "iskra-comp: {:.1} fps, render {:.2} ms, present {:.2} ms, worst frame {:.2} ms",
                    frames as f32 / report.elapsed().as_secs_f32(),
                    ms(render) / frames as f32,
                    ms(present) / frames as f32,
                    ms(worst)
                );
            }
            (frames, render, present, worst, report) =
                (0, Duration::ZERO, Duration::ZERO, Duration::ZERO, Instant::now());
        }

        let now = state.start_time.elapsed();
        for win in state.space.elements() {
            win.send_frame(&output, now, Some(Duration::ZERO), |_, _| Some(output.clone()));
        }
        for layer in layer_map_for_output(&output).layers() {
            layer.send_frame(&output, now, Some(Duration::ZERO), |_, _| Some(output.clone()));
        }
        state.space.refresh();
        layer_map_for_output(&output).cleanup();
        state.forget_dead_windows();
        state.popups.cleanup();
        let _ = state.display_handle.flush_clients();
        state.answer_waiters();
        // From the last deadline, not from now, so late wake-ups do not add up (unless it is long
        // past, after an idle time).
        deadline = if start < deadline + FRAME { deadline + FRAME } else { start + FRAME };
        deadline.saturating_duration_since(Instant::now())
    })
}
