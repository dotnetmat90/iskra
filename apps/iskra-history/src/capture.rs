//! Window thumbnails through ext-image-copy-capture (from apps/iskra-agent/src/capture.rs): one
//! window, found by its ext-foreign-toplevel identifier, into shared memory, shrunk, as JPEG
//! (a lossless PNG or WebP of a text-heavy page is 3-10 times bigger; both codecs are pure Rust).
//! One short connection per shot.

use std::os::fd::AsFd;

use wayland_client::globals::{registry_queue_init, GlobalListContents};
use wayland_client::protocol::{wl_buffer, wl_registry, wl_shm, wl_shm_pool};
use wayland_client::{delegate_noop, event_created_child, Connection, Dispatch, QueueHandle, WEnum};
use wayland_protocols::ext::foreign_toplevel_list::v1::client::{
    ext_foreign_toplevel_handle_v1 as eth, ext_foreign_toplevel_list_v1 as etl,
};
use wayland_protocols::ext::image_capture_source::v1::client::{
    ext_foreign_toplevel_image_capture_source_manager_v1 as tsrc, ext_image_capture_source_v1 as src,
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

/// A JPEG of the window, at most `max_w` x `max_h`.
pub fn thumbnail(identifier: &str, max_w: u32, max_h: u32) -> Result<Vec<u8>, String> {
    let err = |e: &dyn std::fmt::Display| e.to_string();
    let conn = Connection::connect_to_env().map_err(|e| err(&e))?;
    let (globals, mut queue) = registry_queue_init::<State>(&conn).map_err(|e| err(&e))?;
    let qh = queue.handle();
    let mut state = State::default();
    let shm: wl_shm::WlShm = globals.bind(&qh, 1..=1, ()).map_err(|e| err(&e))?;
    let manager: cap::ExtImageCopyCaptureManagerV1 = globals.bind(&qh, 1..=1, ()).map_err(|e| err(&e))?;
    let _list: etl::ExtForeignToplevelListV1 = globals.bind(&qh, 1..=1, ()).map_err(|e| err(&e))?;
    let m: tsrc::ExtForeignToplevelImageCaptureSourceManagerV1 = globals.bind(&qh, 1..=1, ()).map_err(|e| err(&e))?;
    // Two roundtrips: the list, then each window's identifier.
    queue.roundtrip(&mut state).map_err(|e| err(&e))?;
    queue.roundtrip(&mut state).map_err(|e| err(&e))?;
    let handle = state
        .toplevels
        .iter()
        .find(|(_, id)| id == identifier)
        .map(|(h, _)| h.clone())
        .ok_or("that window is gone")?;
    let source = m.create_source(&handle, &qh, ());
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
    f.destroy();
    session.destroy();
    buffer.destroy();
    pool.destroy();
    // (A|X)RGB8888 is B G R A in memory, (A|X)BGR8888 is R G B A.
    let bgr = matches!(fmt, wl_shm::Format::Xrgb8888 | wl_shm::Format::Argb8888);
    let (tw, th, rgb) = shrink(&pixels, w, h, max_w, max_h, bgr);
    let mut jpeg = Vec::new();
    jpeg_encoder::Encoder::new(&mut jpeg, JPEG_QUALITY).encode(&rgb, tw as u16, th as u16, jpeg_encoder::ColorType::Rgb).map_err(|e| err(&e))?;
    Ok(jpeg)
}

const JPEG_QUALITY: u8 = 70;

/// A thumbnail file (JPEG, or the PNG older versions wrote) as a pixmap.
pub fn load(path: &str) -> Option<tiny_skia::Pixmap> {
    if path.ends_with(".png") {
        return tiny_skia::Pixmap::load_png(path).ok();
    }
    let bytes = std::fs::read(path).ok()?;
    let mut dec = zune_jpeg::JpegDecoder::new(&bytes);
    let rgb = dec.decode().ok()?;
    let (w, h) = dec.dimensions()?;
    let mut pix = tiny_skia::Pixmap::new(w as u32, h as u32)?;
    for (dst, src) in pix.data_mut().chunks_exact_mut(4).zip(rgb.chunks_exact(3)) {
        dst.copy_from_slice(&[src[0], src[1], src[2], 255]);
    }
    Some(pix)
}

/// Box-filter downscale (each output pixel is the mean of the block it covers) of 32-bit pixels
/// (alpha ignored) into packed RGB: (width, height, bytes).
fn shrink(px: &[u8], w: u32, h: u32, max_w: u32, max_h: u32, bgr: bool) -> (u32, u32, Vec<u8>) {
    let s = (max_w as f32 / w as f32).min(max_h as f32 / h as f32).min(1.0);
    let (tw, th) = (((w as f32 * s) as u32).max(1), ((h as f32 * s) as u32).max(1));
    let mut out = vec![0u8; (tw * th * 3) as usize];
    let (r, b) = if bgr { (2, 0) } else { (0, 2) };
    for ty in 0..th {
        let (y0, y1) = (ty * h / th, ((ty + 1) * h / th).max(ty * h / th + 1));
        for tx in 0..tw {
            let (x0, x1) = (tx * w / tw, ((tx + 1) * w / tw).max(tx * w / tw + 1));
            let mut sum = [0u32; 3];
            for y in y0..y1 {
                for x in x0..x1 {
                    let i = ((y * w + x) * 4) as usize;
                    sum[0] += px[i + r] as u32;
                    sum[1] += px[i + 1] as u32;
                    sum[2] += px[i + b] as u32;
                }
            }
            let n = (y1 - y0) * (x1 - x0);
            let o = ((ty * tw + tx) * 3) as usize;
            for c in 0..3 {
                out[o + c] = (sum[c] / n) as u8;
            }
        }
    }
    (tw, th, out)
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for State {
    fn event(_: &mut Self, _: &wl_registry::WlRegistry, _: wl_registry::Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<Self>) {}
}

delegate_noop!(State: ignore wl_shm::WlShm);
delegate_noop!(State: wl_shm_pool::WlShmPool);
delegate_noop!(State: ignore wl_buffer::WlBuffer);
delegate_noop!(State: cap::ExtImageCopyCaptureManagerV1);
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
