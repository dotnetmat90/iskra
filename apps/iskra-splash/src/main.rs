//! iskra-splash: Iskra's boot splash on Linux, as on Redox: the breathing spark with its particles
//! on black. systemd starts it early (iskra-splash.service); it draws on the framebuffer
//! (/dev/fb0) until a Wayland session is up (cosmic-comp then owns the screen), or for 90 s.
//! Only std: nothing to load before it can draw.

mod spark;

use std::fs::{File, OpenOptions};
use std::os::unix::fs::FileExt;
use std::time::{Duration, Instant};

const FRAME: Duration = Duration::from_millis(33);
const LONGEST: Duration = Duration::from_secs(90);

fn sys(name: &str) -> Option<String> {
    std::fs::read_to_string(format!("/sys/class/graphics/fb0/{name}")).ok().map(|s| s.trim().to_string())
}

/// A session's compositor has its socket in /run/user/<uid>/.
fn session_up() -> bool {
    std::fs::read_dir("/run/user").into_iter().flatten().flatten().any(|user| {
        std::fs::read_dir(user.path())
            .into_iter()
            .flatten()
            .flatten()
            .any(|f| f.file_name().to_string_lossy().starts_with("wayland-") && !f.file_name().to_string_lossy().ends_with(".lock"))
    })
}

fn main() {
    let start = Instant::now();
    // The GPU's driver may come up after us.
    let fb = loop {
        match OpenOptions::new().write(true).open("/dev/fb0") {
            Ok(fb) => break fb,
            Err(_) if start.elapsed() < Duration::from_secs(10) => std::thread::sleep(Duration::from_millis(50)),
            Err(e) => return eprintln!("iskra-splash: /dev/fb0: {e}"),
        }
    };
    let size = sys("virtual_size").unwrap_or_default();
    let (Some((w, h)), Some(stride), Some(bpp)) = (
        size.split_once(',').and_then(|(w, h)| Some((w.parse::<usize>().ok()?, h.parse::<usize>().ok()?))),
        sys("stride").and_then(|s| s.parse::<usize>().ok()),
        sys("bits_per_pixel"),
    ) else {
        return eprintln!("iskra-splash: no framebuffer geometry");
    };
    if bpp != "32" {
        return eprintln!("iskra-splash: {bpp} bits per pixel, only 32 is drawn");
    }
    let stride = stride / 4;
    let mut buf = vec![0u32; stride * h];
    spark::full(&mut buf, stride, w, h, 0.0, true);
    show(&fb, &buf, stride, (0, 0, w, h));
    while start.elapsed() < LONGEST && !session_up() {
        std::thread::sleep(FRAME);
        let t = start.elapsed().as_secs_f32();
        let (x0, y0, x1, y1) = spark::frame(&mut buf, stride, w, h, t, true);
        show(&fb, &buf, stride, (x0 as usize, y0 as usize, x1 as usize, y1 as usize));
    }
    // Black, so that no spark is left behind if the compositor shows the console's buffer.
    buf.fill(0xFF00_0000);
    show(&fb, &buf, stride, (0, 0, w, h));
}

/// Writes the rows of a box to the framebuffer.
fn show(fb: &File, buf: &[u32], stride: usize, (x0, y0, x1, y1): (usize, usize, usize, usize)) {
    for y in y0..y1 {
        let row = &buf[y * stride + x0..y * stride + x1];
        let bytes: Vec<u8> = row.iter().flat_map(|p| p.to_le_bytes()).collect();
        let _ = fb.write_all_at(&bytes, ((y * stride + x0) * 4) as u64);
    }
}
