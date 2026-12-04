//! Real blur behind the panel's glass on Linux (cosmic-comp's ext-background-effect-v1). iced's
//! layer surfaces can't ask for it themselves (set_blur is a TODO there), so this asks on iced's
//! own Wayland connection, with a queue of its own, for each surface's rounded rectangle.
//! On Redox, iskra-comp blurs by the surface's namespace instead.

use std::collections::HashMap;
use std::sync::Mutex;

use iced::window::Id;
use raw_window_handle::RawWindowHandle;
use wayland_backend::client::{Backend, ObjectId};
use wayland_client::globals::{registry_queue_init, GlobalListContents};
use wayland_client::protocol::{wl_compositor::WlCompositor, wl_region::WlRegion, wl_registry::WlRegistry, wl_surface::WlSurface};
use wayland_client::{delegate_noop, Connection, Dispatch, EventQueue, Proxy, QueueHandle};
use wayland_protocols::ext::background_effect::v1::client::ext_background_effect_manager_v1::ExtBackgroundEffectManagerV1 as Manager;
use wayland_protocols::ext::background_effect::v1::client::ext_background_effect_surface_v1::ExtBackgroundEffectSurfaceV1 as Effect;

struct State;

impl Dispatch<WlRegistry, GlobalListContents> for State {
    fn event(_: &mut Self, _: &WlRegistry, _: <WlRegistry as Proxy>::Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<Self>) {}
}
delegate_noop!(State: WlCompositor);
delegate_noop!(State: WlRegion);
delegate_noop!(State: ignore Manager);
delegate_noop!(State: Effect);

struct Blur {
    conn: Connection,
    queue: EventQueue<State>,
    compositor: WlCompositor,
    manager: Manager,
    /// One per surface (a second one is a protocol error), by iced's id.
    effects: HashMap<Id, Effect>,
}

/// None once tried and the compositor can't blur.
static BLUR: Mutex<Option<Option<Blur>>> = Mutex::new(None);

fn connect(display: *mut std::ffi::c_void) -> Option<Blur> {
    let conn = Connection::from_backend(unsafe { Backend::from_foreign_display(display.cast()) });
    let (globals, queue) = registry_queue_init::<State>(&conn).ok()?;
    let qh = queue.handle();
    let compositor = globals.bind(&qh, 1..=6, ()).ok()?;
    let manager = globals.bind(&qh, 1..=1, ()).ok()?;
    Some(Blur { conn, queue, compositor, manager, effects: HashMap::new() })
}

// wayland-sys loads libwayland-client at run time; this one function is linked directly.
#[link(name = "wayland-client")]
extern "C" {
    /// libwayland-client 1.23 and later.
    fn wl_proxy_get_display(proxy: *mut std::ffi::c_void) -> *mut std::ffi::c_void;
}

/// Blurs what is behind the surface `id`, a `w`×`h` rectangle with corners of radius `r`.
pub fn set(id: Id, handle: raw_window_handle::WindowHandle<'_>, w: i32, h: i32, r: i32) {
    let RawWindowHandle::Wayland(window) = handle.as_raw() else { return };
    let mut guard = BLUR.lock().unwrap();
    let display = || unsafe { wl_proxy_get_display(window.surface.as_ptr()) };
    let Some(blur) = guard.get_or_insert_with(|| connect(display())) else { return };
    let Ok(surface_id) = (unsafe { ObjectId::from_ptr(WlSurface::interface(), window.surface.as_ptr().cast()) }) else {
        return;
    };
    let Ok(surface) = WlSurface::from_id(&blur.conn, surface_id) else { return };
    let qh = blur.queue.handle();
    let effect = blur.effects.entry(id).or_insert_with(|| blur.manager.get_background_effect(&surface, &qh, ()));
    let region = blur.compositor.create_region(&qh, ());
    for (x, y, w, h) in rounded(w, h, r) {
        region.add(x, y, w, h);
    }
    // Takes effect with iced's next commit of the surface.
    effect.set_blur_region(Some(&region));
    region.destroy();
    let _ = blur.queue.dispatch_pending(&mut State);
    let _ = blur.conn.flush();
}

/// Before the surface `id` is destroyed: its effect must go first.
pub fn forget(id: Id) {
    if let Some(Some(blur)) = BLUR.lock().unwrap().as_mut() {
        if let Some(effect) = blur.effects.remove(&id) {
            effect.destroy();
            let _ = blur.conn.flush();
        }
    }
}

/// A rounded rectangle as rows of rectangles (x, y, w, h): the middle, then one row per pixel
/// of the top and bottom corners.
fn rounded(w: i32, h: i32, r: i32) -> Vec<(i32, i32, i32, i32)> {
    let r = r.min(w / 2).min(h / 2).max(0);
    let mut rows = vec![(0, r, w, h - 2 * r)];
    for y in 0..r {
        let dy = (r - y) as f32 - 0.5;
        let inset = r - ((r * r) as f32 - dy * dy).max(0.0).sqrt().round() as i32;
        rows.push((inset, y, w - 2 * inset, 1));
        rows.push((inset, h - 1 - y, w - 2 * inset, 1));
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::rounded;

    #[test]
    fn corners_are_cut() {
        assert_eq!(rounded(100, 40, 0), vec![(0, 0, 100, 40)]);
        let rows = rounded(100, 40, 10);
        let area: i32 = rows.iter().map(|r| r.2 * r.3).sum();
        // A full rectangle less about (4 - π)·r² for the four corners.
        assert!((area - (4000 - 86)).abs() < 12, "{area}");
        assert!(rows.iter().all(|&(x, y, w, h)| x >= 0 && y >= 0 && x + w <= 100 && y + h <= 40));
        // The top row of a radius-10 corner: 10 - √(10² - 9.5²) ≈ 7 in.
        assert_eq!(rows.iter().find(|r| r.1 == 0).unwrap().0, 7, "the top row starts inside the corner");
    }
}
