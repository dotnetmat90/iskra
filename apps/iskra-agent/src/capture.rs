//! Screenshots through ext-image-copy-capture: the whole screen, or one window (found by its
//! ext-foreign-toplevel identifier), into shared memory, saved as PNG. One connection per shot.

use std::os::fd::AsFd;

use wayland_client::globals::{registry_queue_init, GlobalListContents};
use wayland_client::protocol::{wl_buffer, wl_output, wl_registry, wl_shm, wl_shm_pool};
use wayland_client::{delegate_noop, event_created_child, Connection, Dispatch, QueueHandle, WEnum};
use wayland_protocols::ext::foreign_toplevel_list::v1::client::{
    ext_foreign_toplevel_handle_v1 as eth, ext_foreign_toplevel_list_v1 as etl,
};
use wayland_protocols::ext::image_capture_source::v1::client::{
    ext_foreign_toplevel_image_capture_source_manager_v1 as tsrc, ext_image_capture_source_v1 as src,
    ext_output_image_capture_source_manager_v1 as osrc,
};
use wayland_protocols::ext::image_copy_capture::v1::client::{
    ext_image_copy_capture_frame_v1 as frame, ext_image_copy_capture_manager_v1 as cap,
    ext_image_copy_capture_session_v1 as session,
};

#[derive(Default)]
struct State {
    toplevels: Vec<(eth::ExtForeignToplevelHandleV1, String)>,
    listed: bool,
    size: Option<(u32, u32)>,
    formats: Vec<u32>,
    constraints_done: bool,
    ready: Option<bool>,
}

pub struct Shot {
    pub width: u32,
    pub height: u32,
    pub png: Vec<u8>,
}

/// `window`: the identifier of a window, or None for the whole screen. `fit`: shrink to this size.
pub fn shoot(window: Option<&str>, fit: Option<(u32, u32)>) -> Result<Shot, String> {
    let err = |e: &dyn std::fmt::Display| e.to_string();
    let conn = Connection::connect_to_env().map_err(|e| err(&e))?;
    let (globals, mut queue) = registry_queue_init::<State>(&conn).map_err(|e| err(&e))?;
    let qh = queue.handle();
    let mut state = State::default();
    let shm: wl_shm::WlShm = globals.bind(&qh, 1..=1, ()).map_err(|e| err(&e))?;
    let manager: cap::ExtImageCopyCaptureManagerV1 = globals.bind(&qh, 1..=1, ()).map_err(|e| err(&e))?;
    let source: src::ExtImageCaptureSourceV1 = match window {
        None => {
            let output: wl_output::WlOutput = globals.bind(&qh, 1..=4, ()).map_err(|e| err(&e))?;
            let m: osrc::ExtOutputImageCaptureSourceManagerV1 = globals.bind(&qh, 1..=1, ()).map_err(|e| err(&e))?;
            m.create_source(&output, &qh, ())
        }
        Some(identifier) => {
            let _list: etl::ExtForeignToplevelListV1 = globals.bind(&qh, 1..=1, ()).map_err(|e| err(&e))?;
            let m: tsrc::ExtForeignToplevelImageCaptureSourceManagerV1 =
                globals.bind(&qh, 1..=1, ()).map_err(|e| err(&e))?;
            // Two roundtrips: the list, then each window's identifier.
            queue.roundtrip(&mut state).map_err(|e| err(&e))?;
            queue.roundtrip(&mut state).map_err(|e| err(&e))?;
            let handle = state
                .toplevels
                .iter()
                .find(|(_, id)| id == identifier)
                .map(|(h, _)| h.clone())
                .ok_or("that window is gone")?;
            m.create_source(&handle, &qh, ())
        }
    };
    let session = manager.create_session(&source, cap::Options::empty(), &qh, ());
    while !state.constraints_done {
        queue.blocking_dispatch(&mut state).map_err(|e| err(&e))?;
    }
    let (w, h) = state.size.ok_or("no buffer size")?;
    // Formats we can turn into RGBA: (A|X)RGB8888 and (A|X)BGR8888 (little-endian).
    let fmt = [wl_shm::Format::Xrgb8888, wl_shm::Format::Argb8888, wl_shm::Format::Xbgr8888, wl_shm::Format::Abgr8888]
        .into_iter()
        .find(|f| state.formats.contains(&(*f as u32)))
        .ok_or("no 32-bit shared-memory format offered")?;
    let stride = w * 4;
    let len = (stride * h) as usize;
    let fd = rustix::fs::memfd_create("iskra-shot", rustix::fs::MemfdFlags::CLOEXEC).map_err(|e| err(&e))?;
    rustix::fs::ftruncate(&fd, len as u64).map_err(|e| err(&e))?;
    let pool = shm.create_pool(fd.as_fd(), len as i32, &qh, ());
    let buffer = pool.create_buffer(0, w as i32, h as i32, stride as i32, fmt, &qh, ());
    let f = session.create_frame(&qh, ());
    f.attach_buffer(&buffer);
    f.damage_buffer(0, 0, w as i32, h as i32);
    f.capture();
    while state.ready.is_none() {
        queue.blocking_dispatch(&mut state).map_err(|e| err(&e))?;
    }
    if state.ready != Some(true) {
        return Err("the compositor could not capture it".into());
    }
    let mut pixels = vec![0u8; len];
    rustix::io::pread(&fd, &mut pixels, 0).map_err(|e| err(&e))?;
    for px in pixels.chunks_exact_mut(4) {
        if matches!(fmt, wl_shm::Format::Xrgb8888 | wl_shm::Format::Argb8888) {
            px.swap(0, 2); // BGRA in memory -> RGBA
        }
        px[3] = 255;
    }
    f.destroy();
    session.destroy();
    buffer.destroy();
    pool.destroy();
    let (w, h, pixels) = match fit {
        Some((fw, fh)) if fw > 0 && fh > 0 && fw < w && fh < h => (fw, fh, shrink(&pixels, (w, h), (fw, fh))),
        _ => (w, h, pixels),
    };
    let mut png = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut png, w, h);
        enc.set_color(png::ColorType::Rgba);
        enc.set_compression(png::Compression::Fast);
        enc.write_header().and_then(|mut wr| wr.write_image_data(&pixels)).map_err(|e| err(&e))?;
    }
    Ok(Shot { width: w, height: h, png })
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for State {
    fn event(_: &mut Self, _: &wl_registry::WlRegistry, _: wl_registry::Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<Self>) {}
}

delegate_noop!(State: ignore wl_shm::WlShm);
delegate_noop!(State: ignore wl_output::WlOutput);
delegate_noop!(State: wl_shm_pool::WlShmPool);
delegate_noop!(State: ignore wl_buffer::WlBuffer);
delegate_noop!(State: cap::ExtImageCopyCaptureManagerV1);
delegate_noop!(State: osrc::ExtOutputImageCaptureSourceManagerV1);
delegate_noop!(State: tsrc::ExtForeignToplevelImageCaptureSourceManagerV1);
delegate_noop!(State: src::ExtImageCaptureSourceV1);

impl Dispatch<etl::ExtForeignToplevelListV1, ()> for State {
    fn event(state: &mut Self, _: &etl::ExtForeignToplevelListV1, event: etl::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match event {
            etl::Event::Toplevel { toplevel } => state.toplevels.push((toplevel, String::new())),
            etl::Event::Finished => state.listed = true,
            _ => {}
        }
    }
    event_created_child!(State, etl::ExtForeignToplevelListV1, [
        etl::EVT_TOPLEVEL_OPCODE => (eth::ExtForeignToplevelHandleV1, ()),
    ]);
}

impl Dispatch<eth::ExtForeignToplevelHandleV1, ()> for State {
    fn event(state: &mut Self, h: &eth::ExtForeignToplevelHandleV1, event: eth::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let eth::Event::Identifier { identifier } = event {
            if let Some(t) = state.toplevels.iter_mut().find(|(t, _)| t == h) {
                t.1 = identifier;
            }
        }
    }
}

impl Dispatch<session::ExtImageCopyCaptureSessionV1, ()> for State {
    fn event(state: &mut Self, _: &session::ExtImageCopyCaptureSessionV1, event: session::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match event {
            session::Event::BufferSize { width, height } => state.size = Some((width, height)),
            session::Event::ShmFormat { format: WEnum::Value(f) } => state.formats.push(f as u32),
            session::Event::Done => state.constraints_done = true,
            session::Event::Stopped => {
                state.constraints_done = true;
                state.ready = Some(false);
            }
            _ => {}
        }
    }
}

impl Dispatch<frame::ExtImageCopyCaptureFrameV1, ()> for State {
    fn event(state: &mut Self, _: &frame::ExtImageCopyCaptureFrameV1, event: frame::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match event {
            frame::Event::Ready => state.ready = Some(true),
            frame::Event::Failed { .. } => state.ready = Some(false),
            _ => {}
        }
    }
}

/// RGBA pixels averaged down from `from` to `to` (each a smaller or equal width and height).
fn shrink(pixels: &[u8], from: (u32, u32), to: (u32, u32)) -> Vec<u8> {
    let (w, h, tw, th) = (from.0 as usize, from.1 as usize, to.0 as usize, to.1 as usize);
    let mut out = Vec::with_capacity(tw * th * 4);
    for y in 0..th {
        let rows = y * h / th..(y + 1) * h / th;
        for x in 0..tw {
            let cols = x * w / tw..(x + 1) * w / tw;
            let n = (rows.len() * cols.len()) as u32;
            let mut sum = [0u32; 4];
            for r in rows.clone() {
                for c in cols.clone() {
                    for (s, p) in sum.iter_mut().zip(&pixels[(r * w + c) * 4..]) {
                        *s += *p as u32;
                    }
                }
            }
            out.extend(sum.map(|s| (s / n) as u8));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn shrinks_to_the_logical_size() {
        // 4×2 to 2×1: each output pixel is the average of its 2×2 block.
        let px = |v: u8| [v, v, v, 255];
        let from: Vec<u8> = [0, 100, 10, 10, 200, 100, 30, 30].into_iter().flat_map(px).collect();
        assert_eq!(super::shrink(&from, (4, 2), (2, 1)), [px(100), px(20)].concat());
    }
}
