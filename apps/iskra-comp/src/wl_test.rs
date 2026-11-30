//! iskra-wl-test: a bare Wayland client (wl_shm + xdg-shell, no toolkit). It draws an animated
//! gradient and logs each step and input event, so the last line shows where a failure is.

use std::fs::{File, OpenOptions};
use std::os::fd::AsFd;

use wayland_client::protocol::{
    wl_buffer, wl_callback, wl_compositor, wl_keyboard, wl_pointer, wl_registry, wl_seat, wl_shm,
    wl_shm_pool, wl_surface,
};
use wayland_client::{delegate_noop, Connection, Dispatch, QueueHandle, WEnum};
use wayland_protocols::xdg::shell::client::{xdg_surface, xdg_toplevel, xdg_wm_base};

const W: i32 = 480;
const H: i32 = 300;

#[derive(Default)]
struct App {
    compositor: Option<wl_compositor::WlCompositor>,
    shm: Option<wl_shm::WlShm>,
    wm: Option<xdg_wm_base::XdgWmBase>,
    surface: Option<wl_surface::WlSurface>,
    /// Shared with the compositor. Filled through mmap like real toolkits do: on Redox, write()
    /// to /scheme/shm can shrink the object (ipcd, MmapGuard::grow_to) and break its mappings.
    map: Option<memmap2::MmapMut>,
    buffers: Vec<wl_buffer::WlBuffer>,
    frame: u32,
    running: bool,
}

impl App {
    /// Two buffers in one pool, drawn in turn (the compositor may still be reading the other).
    fn draw(&mut self, qh: &QueueHandle<Self>) {
        let n = self.frame as usize % 2;
        let size = (W * H * 4) as usize;
        let px = &mut self.map.as_mut().unwrap()[n * size..(n + 1) * size];
        for (i, p) in px.chunks_exact_mut(4).enumerate() {
            let (x, y) = (i as i32 % W, i as i32 / W);
            let r = ((x + self.frame as i32 * 2) % 256) as u32;
            let g = (y * 255 / H) as u32;
            p.copy_from_slice(&(0xff00_0000 | r << 16 | g << 8 | 0xc0u32).to_ne_bytes());
        }
        let surface = self.surface.as_ref().unwrap();
        surface.attach(Some(&self.buffers[n]), 0, 0);
        surface.damage_buffer(0, 0, W, H);
        surface.frame(qh, ());
        surface.commit();
        self.frame += 1;
        if self.frame == 1 || self.frame % 300 == 0 {
            eprintln!("wl-test: committed frame {}", self.frame);
        }
    }
}

impl Dispatch<wl_registry::WlRegistry, ()> for App {
    fn event(
        app: &mut Self, reg: &wl_registry::WlRegistry, event: wl_registry::Event, _: &(),
        _: &Connection, qh: &QueueHandle<Self>,
    ) {
        if let wl_registry::Event::Global { name, interface, .. } = event {
            match interface.as_str() {
                "wl_compositor" => app.compositor = Some(reg.bind(name, 4, qh, ())),
                "wl_shm" => app.shm = Some(reg.bind(name, 1, qh, ())),
                "xdg_wm_base" => app.wm = Some(reg.bind(name, 1, qh, ())),
                "wl_seat" => {
                    reg.bind::<wl_seat::WlSeat, _, _>(name, 1, qh, ());
                }
                _ => {}
            }
        }
    }
}

impl Dispatch<xdg_wm_base::XdgWmBase, ()> for App {
    fn event(
        _: &mut Self, wm: &xdg_wm_base::XdgWmBase, event: xdg_wm_base::Event, _: &(),
        _: &Connection, _: &QueueHandle<Self>,
    ) {
        if let xdg_wm_base::Event::Ping { serial } = event {
            wm.pong(serial);
        }
    }
}

impl Dispatch<xdg_surface::XdgSurface, ()> for App {
    fn event(
        app: &mut Self, xs: &xdg_surface::XdgSurface, event: xdg_surface::Event, _: &(),
        _: &Connection, qh: &QueueHandle<Self>,
    ) {
        if let xdg_surface::Event::Configure { serial } = event {
            xs.ack_configure(serial);
            if app.frame == 0 {
                eprintln!("wl-test: configured");
                app.draw(qh);
            }
        }
    }
}

impl Dispatch<xdg_toplevel::XdgToplevel, ()> for App {
    fn event(
        app: &mut Self, _: &xdg_toplevel::XdgToplevel, event: xdg_toplevel::Event, _: &(),
        _: &Connection, _: &QueueHandle<Self>,
    ) {
        if let xdg_toplevel::Event::Close = event {
            app.running = false;
        }
    }
}

impl Dispatch<wl_callback::WlCallback, ()> for App {
    fn event(
        app: &mut Self, _: &wl_callback::WlCallback, _: wl_callback::Event, _: &(),
        _: &Connection, qh: &QueueHandle<Self>,
    ) {
        app.draw(qh);
    }
}

impl Dispatch<wl_seat::WlSeat, ()> for App {
    fn event(
        _: &mut Self, seat: &wl_seat::WlSeat, event: wl_seat::Event, _: &(), _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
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

impl Dispatch<wl_pointer::WlPointer, ()> for App {
    fn event(
        _: &mut Self, _: &wl_pointer::WlPointer, event: wl_pointer::Event, _: &(),
        _: &Connection, _: &QueueHandle<Self>,
    ) {
        match event {
            wl_pointer::Event::Enter { .. } => eprintln!("wl-test: pointer entered"),
            wl_pointer::Event::Button { button, state, .. } => {
                eprintln!("wl-test: button {button:#x} {state:?}")
            }
            _ => {}
        }
    }
}

impl Dispatch<wl_keyboard::WlKeyboard, ()> for App {
    fn event(
        _: &mut Self, _: &wl_keyboard::WlKeyboard, event: wl_keyboard::Event, _: &(),
        _: &Connection, _: &QueueHandle<Self>,
    ) {
        match event {
            wl_keyboard::Event::Keymap { size, .. } => eprintln!("wl-test: keymap, {size} bytes"),
            wl_keyboard::Event::Key { key, state, .. } => eprintln!("wl-test: key {key} {state:?}"),
            _ => {}
        }
    }
}

delegate_noop!(App: wl_compositor::WlCompositor);
delegate_noop!(App: ignore wl_shm::WlShm);
delegate_noop!(App: wl_shm_pool::WlShmPool);
delegate_noop!(App: ignore wl_buffer::WlBuffer);
delegate_noop!(App: ignore wl_surface::WlSurface);

fn shm_file(len: u64) -> std::io::Result<File> {
    let dir = if cfg!(target_os = "redox") { "/scheme/shm" } else { "/dev/shm" };
    let path = format!("{dir}/iskra-wl-test-{}", std::process::id());
    let file = OpenOptions::new().read(true).write(true).create(true).open(path)?;
    file.set_len(len)?;
    Ok(file)
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    eprintln!("wl-test: WAYLAND_DISPLAY={:?}", std::env::var_os("WAYLAND_DISPLAY"));
    let conn = Connection::connect_to_env()?;
    eprintln!("wl-test: connected");
    let mut queue = conn.new_event_queue::<App>();
    let qh = queue.handle();
    conn.display().get_registry(&qh, ());
    let mut app = App { running: true, ..App::default() };
    queue.roundtrip(&mut app)?;
    eprintln!("wl-test: got the globals");

    let len = W * H * 4 * 2;
    let file = shm_file(len as u64)?;
    let pool = app.shm.as_ref().ok_or("no wl_shm")?.create_pool(file.as_fd(), len, &qh, ());
    for n in 0..2 {
        app.buffers.push(pool.create_buffer(n * W * H * 4, W, H, W * 4, wl_shm::Format::Xrgb8888, &qh, ()));
    }
    // SAFETY: nothing resizes the file; the compositor only reads it.
    app.map = Some(unsafe { memmap2::MmapMut::map_mut(&file)? });
    let surface = app.compositor.as_ref().ok_or("no wl_compositor")?.create_surface(&qh, ());
    let xs = app.wm.as_ref().ok_or("no xdg_wm_base")?.get_xdg_surface(&surface, &qh, ());
    let top = xs.get_toplevel(&qh, ());
    top.set_title("Wayland test".into());
    surface.commit();
    app.surface = Some(surface);
    eprintln!("wl-test: surface created");

    while app.running {
        queue.blocking_dispatch(&mut app)?;
    }
    Ok(())
}
