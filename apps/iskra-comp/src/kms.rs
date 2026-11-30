//! Direct mode: the display and input of our own virtual terminal, without Orbital. Uses Redox's
//! DRM interface (virtio-gpud, vesad, ...), which has no page flips or vblank: one dumb buffer
//! plus DIRTYFB, set up the way Orbital's compositor/display.rs does it.

use std::{io, os::fd::AsRawFd, process::Command};

use drm::buffer::{Buffer as _, DrmFourcc};
use drm::control::{connector::State, framebuffer, ClipRect, Device as _};
use graphics_ipc::{CpuBackedBuffer, DrmHandle};
use inputd::{ConsumerHandle, ConsumerHandleEvent};
use orbclient::Event;

use crate::output::{Rect, Screen};

pub struct KmsScreen {
    input: ConsumerHandle,
    drm: DrmHandle,
    fb: framebuffer::Handle,
    buffer: CpuBackedBuffer,
    size: (i32, i32),
    pointer: Option<(i32, i32)>,
}

impl KmsScreen {
    /// Takes a new virtual terminal and switches to it. `fallback_vt` is only used if inputd does
    /// not say which one it is: numbers are given out in order and never used again, so after a
    /// restart (or if services start in another order) it is not the same one.
    pub fn open(fallback_vt: &str) -> io::Result<Self> {
        let input = ConsumerHandle::new_vt()?;
        let drm = DrmHandle::from_file(input.open_display()?)?;
        let resources = drm.resource_handles()?;

        // ponytail: first connected display only.
        let mut found = None;
        for &handle in resources.connectors() {
            let info = drm.get_connector(handle, true)?;
            if info.state() == State::Connected && !info.modes().is_empty() {
                found = Some((handle, info));
                break;
            }
        }
        let (connector, info) = found.ok_or_else(|| io::Error::other("no connected display"))?;
        let mode = info.modes()[0];
        let encoder = *info.encoders().first().ok_or_else(|| io::Error::other("no encoder"))?;
        let crtc = *resources
            .filter_crtcs(drm.get_encoder(encoder)?.possible_crtcs())
            .first()
            .ok_or_else(|| io::Error::other("no CRTC"))?;

        let (w, h) = mode.size();
        let buffer = CpuBackedBuffer::new(&drm, (w.into(), h.into()), DrmFourcc::Argb8888, 32)?;
        let fb = drm.add_framebuffer(buffer.buffer(), 32, 32)?;
        drm.set_crtc(crtc, Some(fb), (0, 0), &[connector], Some(mode))?;

        let vt = own_vt(&input).unwrap_or_else(|| {
            eprintln!("iskra-comp: inputd did not give this VT's number, using {fallback_vt}");
            fallback_vt.to_string()
        });
        let status = Command::new("inputd").arg("-A").arg(&vt).status()?;
        if !status.success() {
            eprintln!("iskra-comp: inputd -A {vt}: {status}");
        }
        eprintln!("iskra-comp: display ready on VT {vt}, shadow buffer: {}", buffer.has_shadow_buf());
        Ok(Self { input, drm, fb, buffer, size: (w.into(), h.into()), pointer: None })
    }
}

/// The number of the virtual terminal behind `input`: its path is "<display>/<number>".
fn own_vt(input: &ConsumerHandle) -> Option<String> {
    let mut buf = [0u8; 256];
    let len = libredox::call::fpath(input.event_handle().as_raw_fd() as usize, &mut buf).ok()?;
    let vt = std::str::from_utf8(buf.get(..len)?).ok()?.rsplit('/').next()?;
    vt.parse::<u32>().ok().map(|n| n.to_string())
}

impl Screen for KmsScreen {
    fn size(&self) -> (i32, i32) {
        self.size
    }

    fn events(&mut self) -> (Vec<Event>, bool) {
        let (mut out, mut redraw) = (Vec::new(), false);
        let mut buf = [Event::new(); 16];
        loop {
            match self.input.read_events(&mut buf) {
                Ok(ConsumerHandleEvent::Events(&[])) => break,
                Ok(ConsumerHandleEvent::Events(events)) => out.extend_from_slice(events),
                Ok(ConsumerHandleEvent::Handoff) => {
                    redraw = true;
                    break;
                }
                Err(err) if err.kind() == io::ErrorKind::WouldBlock => break,
                Err(err) => {
                    eprintln!("iskra-comp: input: {err}");
                    break;
                }
            }
        }
        (out, redraw)
    }

    fn present(&mut self, src: &[u32], stride: usize, damage: Option<Rect>, pointer: (i32, i32)) -> bool {
        let cursor_rect = |(x, y): (i32, i32)| Rect::new((x, y).into(), (CURSOR_W, CURSOR_H).into());
        let mut area = damage;
        let mut add = |r: Rect| area = Some(area.map_or(r, |a| a.merge(r)));
        if damage.is_some() || self.pointer != Some(pointer) {
            // Always repaint both pointer positions: the copy below erases the old one.
            self.pointer.into_iter().for_each(|p| add(cursor_rect(p)));
            add(cursor_rect(pointer));
        }
        self.pointer = Some(pointer);
        let screen = Rect::from_size(self.size.into());
        let Some(area) = area.and_then(|a| a.intersection(screen)) else { return false };
        if area.size.w == 0 || area.size.h == 0 {
            return false;
        }

        let (x, y) = (area.loc.x as usize, area.loc.y as usize);
        let (w, h) = (area.size.w as usize, area.size.h as usize);
        let pitch = self.buffer.buffer().pitch() as usize / 4;
        let dst = self.buffer.shadow_buf();
        // SAFETY: dumb buffers and their shadow are page/word aligned 32-bit pixels.
        let dst = unsafe { std::slice::from_raw_parts_mut(dst.as_mut_ptr() as *mut u32, dst.len() / 4) };
        for row in y..y + h {
            dst[row * pitch + x..][..w].copy_from_slice(&src[row * stride + x..][..w]);
        }
        draw_cursor(dst, pitch, self.size, pointer);

        self.buffer.sync_rect(x as u32, y as u32, w as u32, h as u32);
        let clip = ClipRect::new(x as u16, y as u16, (x + w) as u16, (y + h) as u16);
        if let Err(err) = self.drm.dirty_framebuffer(self.fb, &[clip]) {
            eprintln!("iskra-comp: present: {err}");
        }
        true
    }
}

const CURSOR_W: i32 = 12;
const CURSOR_H: i32 = 18;

/// A plain arrow: white with a dark edge. Themed cursors come with the shell.
fn draw_cursor(dst: &mut [u32], pitch: usize, (w, h): (i32, i32), (px, py): (i32, i32)) {
    for y in 0..CURSOR_H {
        let right = if y < 12 { y } else { (17 - y) * 2 };
        for x in 0..=right.min(CURSOR_W - 1) {
            let (sx, sy) = (px + x, py + y);
            if (0..w).contains(&sx) && (0..h).contains(&sy) {
                let edge = x == 0 || x == right || y == CURSOR_H - 1;
                dst[sy as usize * pitch + sx as usize] = if edge { 0xff10_1218 } else { 0xffff_ffff };
            }
        }
    }
}
