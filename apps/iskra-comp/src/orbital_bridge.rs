//! iskra-orbital: runs Orbital apps on Wayland, unchanged (as XWayland does for X11). It serves
//! /scheme/orbital, the interface orbclient uses, and shows each Orbital window as a Wayland
//! toplevel. Apps draw into memory we map to them; on sync it is copied to a wl_shm buffer.
//!
//! Not supported: the window list (the panel uses iskra-comp's socket), drag and drop, pointer
//! grabs, relative pointers, and window positions (the compositor places windows). The clipboard
//! is shared between Orbital apps only.

use std::collections::{HashMap, VecDeque};
use std::fs::OpenOptions;
use std::io::Write;
use std::os::fd::{AsFd, AsRawFd};

use event::{user_data, EventFlags as QueueFlags, EventQueue};
use memmap2::{MmapMut, MmapOptions};
use orbclient::{
    ButtonEvent, Event, FocusEvent, KeyEvent, MouseEvent, QuitEvent, ResizeEvent, ScrollEvent, TextInputEvent,
};
use redox_scheme::{
    scheme::{register_scheme_inner, IntoTag, Op, OpRead, SchemeState, SchemeSync},
    CallerCtx, OpenResult, RequestKind, Response, SignalBehavior, Socket,
};
use syscall::{
    data::StdFsCallMeta,
    flag::{CallFlags, EventFlags, MapFlags, MunmapFlags, StdFsCallKind},
    schemev2::NewFdFlags,
    Error, Result, EACCES, EAGAIN, EBADF, ECANCELED, EEXIST, EINVAL, ENODEV, EOPNOTSUPP, EVENT_READ, EWOULDBLOCK,
};
use wayland_client::protocol::{
    wl_buffer, wl_compositor, wl_keyboard, wl_output, wl_pointer, wl_registry, wl_seat, wl_shm, wl_shm_pool,
    wl_surface,
};
use wayland_client::{delegate_noop, Connection, Dispatch, Proxy, QueueHandle, WEnum};
use wayland_protocols::xdg::{
    decoration::zv1::client::{zxdg_decoration_manager_v1, zxdg_toplevel_decoration_v1},
    shell::client::{xdg_surface, xdg_toplevel, xdg_wm_base},
};
use xkbcommon::xkb;

const PAGE: usize = 4096;
/// Largest window side: a limit on what one app can make us allocate.
const MAX_SIDE: u32 = 8192;

/// Linux key codes to Orbital's scancodes (the reverse of input.rs's linux_key).
fn orbital_key(code: u32) -> Option<u8> {
    Some(match code {
        102 => orbclient::K_HOME,
        103 => orbclient::K_UP,
        104 => orbclient::K_PGUP,
        105 => orbclient::K_LEFT,
        106 => orbclient::K_RIGHT,
        107 => orbclient::K_END,
        108 => orbclient::K_DOWN,
        109 => orbclient::K_PGDN,
        110 => orbclient::K_INS,
        111 => orbclient::K_DEL,
        125 => orbclient::K_LEFT_SUPER,
        126 => orbclient::K_RIGHT_SUPER,
        127 => orbclient::K_APP,
        100 => orbclient::K_ALT_GR,
        87 => orbclient::K_F11,
        88 => orbclient::K_F12,
        1..=0x46 => code as u8,
        _ => return None,
    })
}

/// One of a window's two shared buffers.
struct Shm {
    buffer: wl_buffer::WlBuffer,
    map: MmapMut,
    busy: bool,
}

struct Window {
    flags: String,
    title: String,
    w: u32,
    h: u32,
    /// The app's view of the window: w * h pixels, rounded up to whole pages.
    pixels: MmapMut,
    buffers: Vec<Shm>,
    surface: wl_surface::WlSurface,
    xdg: xdg_surface::XdgSurface,
    toplevel: xdg_toplevel::XdgToplevel,
    decoration: Option<zxdg_toplevel_decoration_v1::ZxdgToplevelDecorationV1>,
    configured: bool,
    /// The app drew something that is not on the screen yet.
    dirty: bool,
    wanted: Option<(u32, u32)>,
    asynchronous: bool,
    notified: bool,
    events: VecDeque<Event>,
}

impl Window {
    fn has(&self, flag: char) -> bool {
        self.flags.contains(flag)
    }

    fn fix_size(&self) {
        if !self.has('r') {
            self.toplevel.set_min_size(self.w as i32, self.h as i32);
            self.toplevel.set_max_size(self.w as i32, self.h as i32);
        }
    }
}

#[derive(Clone, Copy)]
enum Handle {
    Root,
    Display,
    Window(usize),
    Clipboard,
}

struct Bridge {
    qh: QueueHandle<Bridge>,
    compositor: Option<wl_compositor::WlCompositor>,
    shm: Option<wl_shm::WlShm>,
    wm: Option<xdg_wm_base::XdgWmBase>,
    decorations: Option<zxdg_decoration_manager_v1::ZxdgDecorationManagerV1>,
    screen: (u32, u32),

    handles: HashMap<usize, Handle>,
    windows: HashMap<usize, Window>,
    next_id: usize,
    delayed: VecDeque<(CallerCtx, OpRead)>,
    clipboard: Vec<u8>,

    keyboard_focus: Option<usize>,
    pointer_focus: Option<usize>,
    buttons: [bool; 3],
    seat: Option<wl_seat::WlSeat>,
    /// The serial of the last button press.
    press: u32,
    xkb: xkb::Context,
    keys: Option<xkb::State>,
}

fn pixel_map(w: u32, h: u32) -> Result<MmapMut> {
    if w > MAX_SIDE || h > MAX_SIDE {
        return Err(Error::new(EINVAL));
    }
    let len = (w as usize * h as usize * 4).max(1).next_multiple_of(PAGE);
    MmapMut::map_anon(len).map_err(|_| Error::new(syscall::ENOMEM))
}

impl Bridge {
    fn id(&mut self, handle: Handle) -> usize {
        let id = self.next_id;
        self.next_id += 1;
        self.handles.insert(id, handle);
        id
    }

    fn window(&mut self, id: usize) -> Result<&mut Window> {
        match self.handles.get(&id) {
            Some(Handle::Window(w)) => self.windows.get_mut(w).ok_or(Error::new(EBADF)),
            _ => Err(Error::new(EBADF)),
        }
    }

    fn send(&mut self, window: Option<usize>, event: Event) {
        if let Some(w) = window.and_then(|w| self.windows.get_mut(&w)) {
            w.events.push_back(event);
        }
    }

    fn open_window(&mut self, flags: String, w: u32, h: u32, title: String) -> Result<usize> {
        let (Some(compositor), Some(wm)) = (&self.compositor, &self.wm) else {
            return Err(Error::new(EOPNOTSUPP));
        };
        let pixels = pixel_map(w, h)?;
        let id = self.next_id; // the handle and its window share an id
        let surface = compositor.create_surface(&self.qh, id);
        let xdg = wm.get_xdg_surface(&surface, &self.qh, id);
        let toplevel = xdg.get_toplevel(&self.qh, id);
        toplevel.set_title(title.clone());
        let decoration = self.decorations.as_ref().filter(|_| !flags.contains('l')).map(|d| {
            let decoration = d.get_toplevel_decoration(&toplevel, &self.qh, ());
            decoration.set_mode(zxdg_toplevel_decoration_v1::Mode::ServerSide);
            decoration
        });
        let window = Window {
            asynchronous: flags.contains('a'),
            flags,
            title,
            w,
            h,
            pixels,
            buffers: Vec::new(),
            surface,
            xdg,
            toplevel,
            decoration,
            configured: false,
            dirty: true,
            wanted: None,
            notified: false,
            events: VecDeque::new(),
        };
        window.fix_size();
        window.surface.commit();
        self.windows.insert(id, window);
        Ok(self.id(Handle::Window(id)))
    }

    /// Copies what the app drew into a free buffer and shows it. With no free buffer, the window
    /// stays dirty and the next release does it.
    fn show(&mut self, id: usize) {
        let (Some(shm), Some(win)) = (&self.shm, self.windows.get_mut(&id)) else { return };
        if !win.configured || !win.dirty || win.w == 0 || win.h == 0 {
            return;
        }
        let (w, h) = (win.w as i32, win.h as i32);
        let len = (w as usize) * (h as usize) * 4;
        if win.buffers.is_empty() {
            let format = if win.has('t') { wl_shm::Format::Argb8888 } else { wl_shm::Format::Xrgb8888 };
            for n in 0..2 {
                match shm_map(&format!("iskra-orbital-{}-{id}-{n}", std::process::id()), len) {
                    Ok((file, map)) => {
                        let pool = shm.create_pool(file.as_fd(), len as i32, &self.qh, ());
                        let buffer = pool.create_buffer(0, w, h, w * 4, format, &self.qh, id);
                        pool.destroy();
                        win.buffers.push(Shm { buffer, map, busy: false });
                    }
                    Err(err) => eprintln!("iskra-orbital: shared memory: {err}"),
                }
            }
        }
        let transparent = win.has('t');
        let Some(target) = win.buffers.iter_mut().find(|b| !b.busy) else { return };
        if transparent {
            // Orbital's alpha is straight, Wayland's is premultiplied.
            for (d, s) in target.map.chunks_exact_mut(4).zip(win.pixels[..len].chunks_exact(4)) {
                let a = s[3] as u32;
                for i in 0..3 {
                    d[i] = (s[i] as u32 * a / 255) as u8;
                }
                d[3] = s[3];
            }
        } else {
            target.map[..len].copy_from_slice(&win.pixels[..len]);
        }
        target.busy = true;
        win.surface.attach(Some(&target.buffer), 0, 0);
        win.surface.damage_buffer(0, 0, w, h);
        win.surface.commit();
        win.dirty = false;
    }

    fn resize(&mut self, id: usize, w: u32, h: u32) -> Result<()> {
        let win = self.window(id)?;
        if (w, h) != (win.w, win.h) {
            win.pixels = pixel_map(w, h)?;
            (win.w, win.h) = (w, h);
            // Destroying a buffer the compositor still shows is allowed; its memory stays mapped there.
            win.buffers.drain(..).for_each(|b| b.buffer.destroy());
            win.fix_size();
        }
        Ok(())
    }

    fn command(&mut self, id: usize, msg: &str) -> Result<()> {
        let (kind, data) = msg.split_once(',').unwrap_or((msg, ""));
        let mut numbers = data.split(',').map(|n| n.parse::<u32>().ok());
        match kind {
            "A" => self.window(id)?.asynchronous = data == "1",
            "S" => {
                let win = self.window(id)?;
                let (w, h) = (win.w, win.h);
                let w = numbers.next().flatten().unwrap_or(w);
                let h = numbers.next().flatten().unwrap_or(h);
                self.resize(id, w, h)?;
            }
            "T" => {
                let win = self.window(id)?;
                win.title = data.to_string();
                win.toplevel.set_title(win.title.clone());
            }
            "Y" => {
                self.window(id)?.dirty = true;
                self.show(id);
            }
            "F" => {
                let (flag, on) = data.split_once(',').unwrap_or((data, "1"));
                let win = self.window(id)?;
                match (flag, on == "1") {
                    ("m", true) => win.toplevel.set_maximized(),
                    ("m", false) => win.toplevel.unset_maximized(),
                    ("M", true) => win.toplevel.set_fullscreen(None),
                    ("M", false) => win.toplevel.unset_fullscreen(),
                    (f, true) if !win.flags.contains(f) => win.flags.push_str(f),
                    (f, false) => win.flags = win.flags.replace(f, ""),
                    _ => {}
                }
            }
            // Move ("D") or resize ("D,T,L" and so on) with the button that is being held.
            "D" => {
                let mut edges = 0;
                for side in data.split(',') {
                    edges |= match side {
                        "T" => 1,
                        "B" => 2,
                        "L" => 4,
                        "R" => 8,
                        _ => 0,
                    };
                }
                let press = self.press;
                let Some(seat) = self.seat.clone() else { return Ok(()) };
                let win = self.window(id)?;
                match xdg_toplevel::ResizeEdge::try_from(edges) {
                    Ok(xdg_toplevel::ResizeEdge::None) | Err(_) => win.toplevel._move(&seat, press),
                    Ok(edge) => win.toplevel.resize(&seat, press, edge),
                }
                // The compositor takes the pointer, so the app would never see the release.
                self.buttons = [false; 3];
                let up = ButtonEvent { left: false, middle: false, right: false };
                self.send(Some(id), up.to_event());
            }
            // Positions, pointer modes: accepted, not supported (see the top).
            "P" | "M" | "N" => {
                self.window(id)?;
            }
            _ => return Err(Error::new(EINVAL)),
        }
        Ok(())
    }

    fn key(&mut self, code: u32, pressed: bool) {
        let focus = self.keyboard_focus;
        // A key sends text (`character`), or with Ctrl, Alt or Super only its own character
        // (`typed`) for shortcuts. Never both: winit apps would enter it twice.
        let (mut typed, mut character) = ('\0', '\0');
        if let Some(keys) = &self.keys {
            let keycode = xkb::Keycode::new(code + 8);
            let on = |m| keys.mod_name_is_active(m, xkb::STATE_MODS_EFFECTIVE);
            if on(xkb::MOD_NAME_CTRL) || on(xkb::MOD_NAME_ALT) || on(xkb::MOD_NAME_LOGO) {
                typed = char::from_u32(xkb::keysym_to_utf32(keys.key_get_one_sym(keycode)))
                    .filter(|c| !c.is_control())
                    .unwrap_or('\0');
            } else {
                character = char::from_u32(keys.key_get_utf32(keycode)).unwrap_or('\0');
            }
        }
        // Text first, like Orbital.
        if pressed && character != '\0' {
            self.send(focus, TextInputEvent { character }.to_event());
        }
        if let Some(scancode) = orbital_key(code) {
            self.send(focus, KeyEvent { character: typed, scancode, pressed }.to_event());
        }
    }
}

fn shm_map(name: &str, len: usize) -> std::io::Result<(std::fs::File, MmapMut)> {
    let path = format!("/scheme/shm/{name}");
    let file = OpenOptions::new().read(true).write(true).create(true).truncate(false).open(&path)?;
    // Both ends have it open; the name can go, and the memory goes when they close it.
    let _ = std::fs::remove_file(&path);
    file.set_len(len as u64)?;
    // SAFETY: only we write to it, and nothing resizes it.
    let map = unsafe { MmapOptions::new().len(len).map_mut(&file)? };
    Ok((file, map))
}

// ---- the Orbital side ----

impl SchemeSync for Bridge {
    fn scheme_root(&mut self) -> Result<usize> {
        Ok(self.id(Handle::Root))
    }

    fn openat(&mut self, dir: usize, path: &str, _flags: usize, _fcntl: u32, _ctx: &CallerCtx) -> Result<OpenResult> {
        if !matches!(self.handles.get(&dir), Some(Handle::Root)) {
            return Err(Error::new(EACCES));
        }
        let number = if let Some(display) = path.strip_prefix("99.") {
            if display != "0" {
                return Err(Error::new(EINVAL));
            }
            self.id(Handle::Display)
        } else {
            // [flags/]x/y/w/h/title, where the title may contain slashes
            let first = path.chars().next().unwrap_or('\0');
            let (flags, rest) = match first.is_ascii_digit() || first == '-' {
                true => ("", path),
                false => path.split_once('/').unwrap_or((path, "")),
            };
            let mut parts = rest.splitn(5, '/').skip(2);
            let w = parts.next().and_then(|n| n.parse().ok()).unwrap_or(0);
            let h = parts.next().and_then(|n| n.parse().ok()).unwrap_or(0);
            let title = parts.next().unwrap_or("").to_string();
            self.open_window(flags.to_string(), w, h, title)?
        };
        Ok(OpenResult::ThisScheme { number, flags: NewFdFlags::empty() })
    }

    fn dup(&mut self, id: usize, buf: &[u8], _ctx: &CallerCtx) -> Result<OpenResult> {
        self.window(id)?;
        if buf != b"clipboard" {
            return Err(Error::new(EINVAL));
        }
        let number = self.id(Handle::Clipboard);
        Ok(OpenResult::ThisScheme { number, flags: NewFdFlags::POSITIONED })
    }

    fn read(&mut self, id: usize, buf: &mut [u8], offset: u64, _flags: u32, _ctx: &CallerCtx) -> Result<usize> {
        if let Some(Handle::Clipboard) = self.handles.get(&id) {
            let from = &self.clipboard[(offset as usize).min(self.clipboard.len())..];
            let n = from.len().min(buf.len());
            buf[..n].copy_from_slice(&from[..n]);
            return Ok(n);
        }
        let win = self.window(id)?;
        let mut n = 0;
        for out in buf.chunks_exact_mut(std::mem::size_of::<Event>()) {
            let Some(event) = win.events.pop_front() else { break };
            // SAFETY: Event is a plain repr(C) struct of integers without padding.
            out.copy_from_slice(unsafe {
                std::slice::from_raw_parts((&event as *const Event).cast::<u8>(), std::mem::size_of::<Event>())
            });
            n += out.len();
        }
        Ok(n)
    }

    fn write(&mut self, id: usize, buf: &[u8], offset: u64, _flags: u32, _ctx: &CallerCtx) -> Result<usize> {
        if let Some(Handle::Clipboard) = self.handles.get(&id) {
            let at = offset as usize;
            if at > self.clipboard.len() || at + buf.len() > 16 << 20 {
                return Err(Error::new(EINVAL));
            }
            self.clipboard.truncate(at);
            self.clipboard.extend_from_slice(buf);
            return Ok(buf.len());
        }
        let msg = std::str::from_utf8(buf).map_err(|_| Error::new(EINVAL))?;
        self.command(id, msg)?;
        Ok(buf.len())
    }

    fn fevent(&mut self, id: usize, _flags: EventFlags, _ctx: &CallerCtx) -> Result<EventFlags> {
        self.window(id)?.notified = false;
        Ok(EventFlags::empty())
    }

    fn fpath(&mut self, id: usize, mut buf: &mut [u8], _ctx: &CallerCtx) -> Result<usize> {
        let len = buf.len();
        let _ = match self.handles.get(&id) {
            Some(Handle::Display) => write!(buf, "orbital:99.0/{}/{}/1", self.screen.0, self.screen.1),
            _ => {
                let win = self.window(id)?;
                write!(buf, "{}/0/0/{}/{}/{}", win.flags, win.w, win.h, win.title)
            }
        };
        Ok(len - buf.len())
    }

    fn fsync(&mut self, id: usize, _ctx: &CallerCtx) -> Result<()> {
        self.window(id)?.dirty = true;
        self.show(id);
        Ok(())
    }

    fn mmap_prep(&mut self, id: usize, offset: u64, size: usize, _flags: MapFlags, _ctx: &CallerCtx) -> Result<usize> {
        let win = self.window(id)?;
        if offset != 0 || size > win.pixels.len() {
            return Err(Error::new(EINVAL));
        }
        Ok(win.pixels.as_mut_ptr() as usize)
    }

    fn munmap(&mut self, id: usize, _offset: u64, _size: usize, _flags: MunmapFlags, _ctx: &CallerCtx) -> Result<()> {
        self.window(id).map(|_| ())
    }
}

impl Bridge {
    fn on_close(&mut self, id: usize) {
        if let Some(Handle::Window(w)) = self.handles.remove(&id) {
            if let Some(win) = self.windows.remove(&w) {
                if let Some(decoration) = win.decoration {
                    decoration.destroy();
                }
                win.toplevel.destroy();
                win.xdg.destroy();
                win.surface.destroy();
                win.buffers.into_iter().for_each(|b| b.buffer.destroy());
            }
            self.keyboard_focus = self.keyboard_focus.filter(|f| *f != w);
            self.pointer_focus = self.pointer_focus.filter(|f| *f != w);
        }
    }

    /// Blocking reads wait here until their window has events.
    fn waits(&self, id: usize) -> bool {
        match self.handles.get(&id) {
            Some(Handle::Window(w)) => self.windows.get(w).is_some_and(|w| !w.asynchronous && w.events.is_empty()),
            _ => false,
        }
    }

    fn requests(&mut self, socket: &Socket, state: &mut SchemeState) -> Result<bool> {
        let mut batch = Vec::with_capacity(16);
        loop {
            match socket.read_requests(&mut batch, SignalBehavior::Restart) {
                Ok(()) => {}
                Err(err) if err.errno == EWOULDBLOCK || err.errno == EAGAIN => return Ok(true),
                Err(err) => return Err(err),
            }
            if batch.is_empty() {
                return Ok(false); // the scheme was removed
            }
            for request in batch.drain(..) {
                let call = match request.kind() {
                    RequestKind::Call(call) => call,
                    RequestKind::OnClose { id } => {
                        self.on_close(id);
                        continue;
                    }
                    RequestKind::Cancellation(c) => {
                        if let Some(i) = self.delayed.iter().position(|(_, op)| op.req_id() == c.id) {
                            let (_, op) = self.delayed.remove(i).unwrap();
                            socket.write_response(Response::err(ECANCELED, op), SignalBehavior::Restart)?;
                        }
                        continue;
                    }
                    _ => continue,
                };
                let ctx = call.caller();
                let response = match call.op() {
                    Ok(Op::Read(op)) if self.waits(op.fd) => {
                        self.delayed.push_back((ctx, op));
                        continue;
                    }
                    Ok(Op::Read(mut op)) => {
                        let result = self.read(op.fd, op.buf(), 0, 0, &ctx);
                        Response::new(result, op)
                    }
                    Ok(op) => op.handle_sync(ctx, self, state),
                    Err(call) => Response::err(EOPNOTSUPP, call),
                };
                socket.write_response(response, SignalBehavior::Restart)?;
            }
        }
    }

    /// Answers waiting reads and tells apps that use event queues about new events.
    fn deliver(&mut self, socket: &Socket) -> Result<()> {
        for _ in 0..self.delayed.len() {
            let Some((ctx, mut op)) = self.delayed.pop_front() else { break };
            if self.waits(op.fd) {
                self.delayed.push_back((ctx, op));
            } else {
                let result = self.read(op.fd, op.buf(), 0, 0, &ctx);
                socket.write_response(Response::new(result, op), SignalBehavior::Restart)?;
            }
        }
        for (id, win) in &mut self.windows {
            if win.events.is_empty() {
                win.notified = false;
            } else if !win.notified || win.asynchronous {
                win.notified = true;
                let response = Response::post_fevent(*id, EVENT_READ.bits());
                socket.write_response(response, SignalBehavior::Restart)?;
            }
        }
        Ok(())
    }
}

// ---- the Wayland side ----

impl Dispatch<wl_registry::WlRegistry, ()> for Bridge {
    fn event(b: &mut Self, reg: &wl_registry::WlRegistry, event: wl_registry::Event, _: &(), _: &Connection, qh: &QueueHandle<Self>) {
        if let wl_registry::Event::Global { name, interface, .. } = event {
            match interface.as_str() {
                "wl_compositor" => b.compositor = Some(reg.bind(name, 4, qh, ())),
                "wl_shm" => b.shm = Some(reg.bind(name, 1, qh, ())),
                "xdg_wm_base" => b.wm = Some(reg.bind(name, 1, qh, ())),
                "zxdg_decoration_manager_v1" => b.decorations = Some(reg.bind(name, 1, qh, ())),
                "wl_output" => drop(reg.bind::<wl_output::WlOutput, _, _>(name, 1, qh, ())),
                "wl_seat" => b.seat = Some(reg.bind(name, 1, qh, ())),
                _ => {}
            }
        }
    }
}

impl Dispatch<wl_output::WlOutput, ()> for Bridge {
    fn event(b: &mut Self, _: &wl_output::WlOutput, event: wl_output::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let wl_output::Event::Mode { width, height, .. } = event {
            b.screen = (width as u32, height as u32);
        }
    }
}

impl Dispatch<xdg_wm_base::XdgWmBase, ()> for Bridge {
    fn event(_: &mut Self, wm: &xdg_wm_base::XdgWmBase, event: xdg_wm_base::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let xdg_wm_base::Event::Ping { serial } = event {
            wm.pong(serial);
        }
    }
}

impl Dispatch<xdg_toplevel::XdgToplevel, usize> for Bridge {
    fn event(b: &mut Self, _: &xdg_toplevel::XdgToplevel, event: xdg_toplevel::Event, id: &usize, _: &Connection, _: &QueueHandle<Self>) {
        match event {
            xdg_toplevel::Event::Configure { width, height, .. } if width > 0 && height > 0 => {
                if let Some(win) = b.windows.get_mut(id) {
                    win.wanted = Some((width as u32, height as u32));
                }
            }
            xdg_toplevel::Event::Close => b.send(Some(*id), QuitEvent.to_event()),
            _ => {}
        }
    }
}

impl Dispatch<xdg_surface::XdgSurface, usize> for Bridge {
    fn event(b: &mut Self, xdg: &xdg_surface::XdgSurface, event: xdg_surface::Event, id: &usize, _: &Connection, _: &QueueHandle<Self>) {
        let xdg_surface::Event::Configure { serial } = event else { return };
        xdg.ack_configure(serial);
        let Some(win) = b.windows.get_mut(id) else { return };
        win.configured = true;
        let wanted = win.wanted.take().filter(|s| *s != (win.w, win.h) && win.has('r'));
        match wanted {
            // The app resizes itself, then draws and syncs.
            Some((width, height)) => b.send(Some(*id), ResizeEvent { width, height }.to_event()),
            None if win.dirty => {}
            None => win.surface.commit(),
        }
        b.show(*id);
    }
}

impl Dispatch<wl_buffer::WlBuffer, usize> for Bridge {
    fn event(b: &mut Self, buffer: &wl_buffer::WlBuffer, event: wl_buffer::Event, id: &usize, _: &Connection, _: &QueueHandle<Self>) {
        if let wl_buffer::Event::Release = event {
            if let Some(win) = b.windows.get_mut(id) {
                win.buffers.iter_mut().filter(|s| s.buffer == *buffer).for_each(|s| s.busy = false);
            }
            b.show(*id);
        }
    }
}

impl Dispatch<wl_seat::WlSeat, ()> for Bridge {
    fn event(_: &mut Self, seat: &wl_seat::WlSeat, event: wl_seat::Event, _: &(), _: &Connection, qh: &QueueHandle<Self>) {
        if let wl_seat::Event::Capabilities { capabilities: WEnum::Value(caps) } = event {
            if caps.contains(wl_seat::Capability::Pointer) {
                seat.get_pointer(qh, ());
            }
            if caps.contains(wl_seat::Capability::Keyboard) {
                seat.get_keyboard(qh, ());
            }
        }
    }
}

impl Dispatch<wl_pointer::WlPointer, ()> for Bridge {
    fn event(b: &mut Self, _: &wl_pointer::WlPointer, event: wl_pointer::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        let focus = b.pointer_focus;
        let mouse = |x: f64, y: f64| MouseEvent { x: x as i32, y: y as i32 }.to_event();
        match event {
            wl_pointer::Event::Enter { surface, surface_x, surface_y, .. } => {
                b.pointer_focus = surface.data::<usize>().copied();
                b.send(b.pointer_focus, mouse(surface_x, surface_y));
            }
            wl_pointer::Event::Leave { .. } => {
                b.pointer_focus = None;
                b.buttons = [false; 3];
            }
            wl_pointer::Event::Motion { surface_x, surface_y, .. } => b.send(focus, mouse(surface_x, surface_y)),
            wl_pointer::Event::Button { serial, button, state, .. } => {
                if state == WEnum::Value(wl_pointer::ButtonState::Pressed) {
                    b.press = serial;
                }
                let i = match button {
                    0x110 => 0,
                    0x112 => 1,
                    0x111 => 2,
                    _ => return,
                };
                b.buttons[i] = state == WEnum::Value(wl_pointer::ButtonState::Pressed);
                let [left, middle, right] = b.buttons;
                b.send(focus, ButtonEvent { left, middle, right }.to_event());
            }
            wl_pointer::Event::Axis { axis, value, .. } => {
                // input.rs sends 15 per wheel step, with down positive; Orbital has up positive.
                let steps = (value / 15.0).round() as i32;
                let (x, y) = match axis {
                    WEnum::Value(wl_pointer::Axis::VerticalScroll) => (0, -steps),
                    _ => (steps, 0),
                };
                b.send(focus, ScrollEvent { x, y }.to_event());
            }
            _ => {}
        }
    }
}

impl Dispatch<wl_keyboard::WlKeyboard, ()> for Bridge {
    fn event(b: &mut Self, _: &wl_keyboard::WlKeyboard, event: wl_keyboard::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match event {
            wl_keyboard::Event::Keymap { fd, size, .. } => {
                // SAFETY: the compositor does not change or shrink the keymap it sent.
                let map = unsafe { MmapOptions::new().len(size as usize).map_copy_read_only(&fd) };
                let text = map.ok().map(|m| String::from_utf8_lossy(&m).trim_end_matches('\0').to_string());
                b.keys = text
                    .and_then(|t| {
                        xkb::Keymap::new_from_string(&b.xkb, t, xkb::KEYMAP_FORMAT_TEXT_V1, xkb::KEYMAP_COMPILE_NO_FLAGS)
                    })
                    .map(|k| xkb::State::new(&k));
                if b.keys.is_none() {
                    eprintln!("iskra-orbital: no keymap: apps get keys but no text");
                }
            }
            wl_keyboard::Event::Enter { surface, .. } => {
                b.keyboard_focus = surface.data::<usize>().copied();
                b.send(b.keyboard_focus, FocusEvent { focused: true }.to_event());
            }
            wl_keyboard::Event::Leave { .. } => {
                let old = b.keyboard_focus.take();
                b.send(old, FocusEvent { focused: false }.to_event());
            }
            wl_keyboard::Event::Modifiers { mods_depressed, mods_latched, mods_locked, group, .. } => {
                if let Some(keys) = &mut b.keys {
                    keys.update_mask(mods_depressed, mods_latched, mods_locked, 0, 0, group);
                }
            }
            wl_keyboard::Event::Key { key, state, .. } => {
                b.key(key, state == WEnum::Value(wl_keyboard::KeyState::Pressed));
            }
            _ => {}
        }
    }
}

delegate_noop!(Bridge: wl_compositor::WlCompositor);
delegate_noop!(Bridge: ignore wl_shm::WlShm);
delegate_noop!(Bridge: wl_shm_pool::WlShmPool);
delegate_noop!(Bridge: zxdg_decoration_manager_v1::ZxdgDecorationManagerV1);
delegate_noop!(Bridge: ignore zxdg_toplevel_decoration_v1::ZxdgToplevelDecorationV1);

impl Dispatch<wl_surface::WlSurface, usize> for Bridge {
    fn event(_: &mut Self, _: &wl_surface::WlSurface, _: wl_surface::Event, _: &usize, _: &Connection, _: &QueueHandle<Self>) {}
}

/// Removes `path` ("/scheme/NAME") from our namespace if nothing serves it any more. Redox keeps
/// the name when the program behind it stops, and refuses to register it again, so without this
/// neither a crashed iskra-orbital nor the login screen would ever come back.
fn remove_dead_scheme(path: &str) -> bool {
    // A program that stopped gives ENODEV; anything else, even an error, came from a live one.
    match libredox::call::open(path, libredox::flag::O_PATH, 0) {
        Err(e) if e.errno() == ENODEV => {}
        Ok(fd) => {
            let _ = libredox::call::close(fd);
            return false;
        }
        Err(_) => return false,
    }
    // Not remove_file(): that opens the (dead) scheme first. This asks the namespace itself.
    let meta = StdFsCallMeta::new(StdFsCallKind::Unlinkat, 0, 0);
    let removed = libredox::call::getns()
        .and_then(|ns| libredox::call::call_wo(ns, path.as_bytes(), CallFlags::STD_FS, &meta));
    if let Err(e) = &removed {
        eprintln!("iskra-orbital: cannot remove {path}: {e}");
    }
    removed.is_ok()
}

fn main() -> std::result::Result<(), Box<dyn std::error::Error>> {
    let conn = Connection::connect_to_env()?;
    let mut queue = conn.new_event_queue::<Bridge>();
    let qh = queue.handle();
    conn.display().get_registry(&qh, ());
    let mut bridge = Bridge {
        qh,
        compositor: None,
        shm: None,
        wm: None,
        decorations: None,
        screen: (1280, 800),
        handles: HashMap::new(),
        windows: HashMap::new(),
        next_id: 1,
        delayed: VecDeque::new(),
        clipboard: Vec::new(),
        keyboard_focus: None,
        pointer_focus: None,
        buttons: [false; 3],
        seat: None,
        press: 0,
        xkb: xkb::Context::new(xkb::CONTEXT_NO_FLAGS),
        keys: None,
    };
    queue.roundtrip(&mut bridge)?; // the globals
    queue.roundtrip(&mut bridge)?; // the screen size and the keymap

    let mut socket = Socket::nonblock()?;
    let root = bridge.scheme_root()?;
    match register_scheme_inner(&mut socket, "orbital", root) {
        Err(e) if e.errno == EEXIST && remove_dead_scheme("/scheme/orbital") => {
            eprintln!("iskra-orbital: removed the name a stopped iskra-orbital left behind");
            // A new root: the failed try closes its handle, and our on_close then forgets the old one.
            let root = bridge.scheme_root()?;
            register_scheme_inner(&mut socket, "orbital", root)?;
        }
        other => other?,
    }
    eprintln!("iskra-orbital: serving /scheme/orbital, screen {:?}", bridge.screen);

    user_data! {
        enum Source {
            Scheme,
            Wayland,
        }
    }
    let events = EventQueue::<Source>::new()?;
    events.subscribe(socket.inner().raw(), Source::Scheme, QueueFlags::READ)?;
    let wayland_fd = conn.as_fd().as_raw_fd() as usize;
    events.subscribe(wayland_fd, Source::Wayland, QueueFlags::READ)?;

    let mut state = SchemeState::new();
    loop {
        // Both are edge-triggered: empty each one before waiting.
        loop {
            queue.dispatch_pending(&mut bridge)?;
            let Some(guard) = conn.prepare_read() else { continue };
            match guard.read() {
                Ok(0) => break,
                Ok(_) => {}
                Err(wayland_client::backend::WaylandError::Io(err)) if err.kind() == std::io::ErrorKind::WouldBlock => break,
                Err(err) => return Err(err.into()),
            }
        }
        queue.dispatch_pending(&mut bridge)?;
        if !bridge.requests(&socket, &mut state)? {
            return Ok(());
        }
        bridge.deliver(&socket)?;
        conn.flush()?;
        events.next_event()?;
    }
}
