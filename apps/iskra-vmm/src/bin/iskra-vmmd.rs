//! iskra-vmmd: runs Linux VMs for the desktop user.
//!
//! `/scheme/sys/vmm` is root only, so desktop apps cannot create VMs themselves. This service runs
//! as root (started by init) and accepts a fixed set of requests on a Unix socket that every user
//! may open, so "Chromium" in the panel works like any other app:
//!
//!     chromium [URL]      show the Chromium VM (one at a time); answers "started" or "running"
//!     status              how the driver VM is doing
//!     dev                 how the dev VM is doing
//!
//! **The driver VM** (driver_vm.rs) starts at once, before the desktop, and is kept running.
//!
//! **The dev VM** (Docker, docs/DEV-VM.md) is kept running in the same way, if there is enough
//! memory (`PREWARM_MIN_RAM`). It is a VM of its own, so that a web page that breaks out of
//! Chromium does not reach containers; Chromium's VM gets one port of it (8080).
//!
//! **Chromium's VM** starts with the first request. With /etc/iskra/prewarm it starts hidden, as
//! soon as the desktop is up, so that it opens at once; this keeps about 2.5 GB in use and needs
//! `PREWARM_MIN_RAM`. The desktop image has that file: both Linux VMs run from startup (the
//! owner's decision, 2026-12-01). It has not passed a long idle test yet (PLAN.md R-07).
//! Either way a request only shows its window, and closing the window hides it. A VM whose page stays blank ends itself (iskra-vmm-linux --watch-blank) and
//! is started again, at most `MAX_RESTARTS` times.
//!
//! The VM gets a 256 MiB disk image for its browser profile (/var/lib/iskra-vmm/chromium.img,
//! created on first use) and logs to /var/lib/iskra-vmm/chromium.log (root's directory: a log in
//! /tmp could be a symlink planted by a user, and root would truncate its target). Requests carry
//! no other arguments, so a user cannot pass anything else to the root VMM.

use iskra_vmm::driver_vm;
use std::{
    fs::{self, File, OpenOptions, Permissions},
    io::{self, BufRead, BufReader, Write},
    os::unix::{
        fs::PermissionsExt,
        net::{UnixListener, UnixStream},
    },
    process::{Child, Command, Stdio},
    sync::{Arc, Mutex},
    thread::{self, sleep},
    time::{Duration, Instant},
};

pub const SOCKET: &str = "/tmp/iskra-vmmd.sock";
const STATE: &str = "/var/lib/iskra-vmm";
const PROFILE_DISK: &str = "/var/lib/iskra-vmm/chromium.img";
const PROFILE_SIZE: u64 = 256 << 20;
const LOG: &str = "/var/lib/iskra-vmm/chromium.log";
/// Where iskra-vmm-linux takes requests to show its window.
const SHOW: &str = "/var/lib/iskra-vmm/chromium-show.sock";
const PREWARM: &str = "/etc/iskra/prewarm";
const PREWARM_MIN_RAM: u64 = 5 << 30;
const MAX_RESTARTS: u32 = 3;
const DEV_DELAY: Duration = Duration::from_secs(20);
const DEV_DATA_SIZE: u64 = 1 << 30;
/// iskra-vmm-linux's exit codes for a blank page, with its window hidden or shown.
const EXIT_BLANK_HIDDEN: i32 = 75;
const EXIT_BLANK_SHOWN: i32 = 76;

#[derive(Default)]
struct Chromium {
    vm: Option<(Child, Instant)>,
    /// Its window has been asked for since it started.
    shown: bool,
    /// The last request to show the window, kept open: on Redox the VMM cannot accept a
    /// connection that has already been closed, and the request would be lost.
    show_request: Option<UnixStream>,
    restarts: u32,
}

impl Chromium {
    fn running(&mut self) -> bool {
        self.vm.as_mut().is_some_and(|(c, _)| matches!(c.try_wait(), Ok(None)))
    }

    /// Starts the VM with its window hidden.
    fn start(&mut self, url: Option<&str>) -> io::Result<()> {
        fs::create_dir_all(STATE)?;
        if fs::metadata(PROFILE_DISK).is_err() {
            let f = OpenOptions::new().create(true).write(true).open(PROFILE_DISK)?;
            f.set_len(PROFILE_SIZE)?; // zeros: the guest formats it on first boot
        }
        // Gone before the VM makes its own, so `show` cannot reach a dead one.
        let _ = fs::remove_file(SHOW);
        let log = File::create(LOG)?;
        let mut cmd = Command::new("iskra-vmm-linux");
        cmd.args(["--chromium", "--disk", PROFILE_DISK, "--show-socket", SHOW, "--connect", driver_vm::DEV_CONNECT]);
        match url {
            // A real page may well be a single colour; only the start page is checked.
            Some(u) => drop(cmd.arg(format!("iskra.url={u}"))),
            None if self.restarts < MAX_RESTARTS => drop(cmd.arg("--watch-blank")),
            None => {}
        }
        let child = cmd.stdin(Stdio::null()).stdout(log.try_clone()?).stderr(log).spawn()?;
        self.vm = Some((child, Instant::now()));
        self.shown = false;
        Ok(())
    }

    fn show(&mut self) -> io::Result<()> {
        self.shown = true;
        let mut tries = 0;
        loop {
            match UnixStream::connect(SHOW) {
                Ok(conn) => {
                    self.show_request = Some(conn);
                    return Ok(());
                }
                // Just started: it makes its socket first, before it loads Linux.
                Err(_) if tries < 50 && self.running() => tries += 1,
                Err(e) => return Err(e),
            }
            sleep(Duration::from_millis(100));
        }
    }

    /// Answers "chromium [URL]".
    fn open(&mut self, url: Option<&str>) -> io::Result<&'static str> {
        let mut reply = "running";
        if url.is_some() && !self.shown && self.running() {
            // Waiting in the background with the start page, which cannot be changed from here.
            if let Some((mut child, _)) = self.vm.take() {
                let _ = child.kill();
                let _ = child.wait();
            }
        }
        if !self.running() {
            self.start(url)?;
            reply = "started";
        }
        self.show()?;
        Ok(reply)
    }

    /// Starts the VM again after a blank page, or if it stopped after running for a while.
    fn supervise(&mut self) {
        let Some((child, since)) = self.vm.as_mut() else { return };
        let Ok(Some(status)) = child.try_wait() else { return };
        let ran = since.elapsed();
        self.vm = None;
        eprintln!("iskra-vmmd: the Chromium VM stopped after {} s: {status}", ran.as_secs());
        let code = status.code();
        let blank = matches!(code, Some(EXIT_BLANK_HIDDEN | EXIT_BLANK_SHOWN));
        // One that stops at once (no VT-x or SVM, say) would only do so again.
        if self.restarts >= MAX_RESTARTS || !(blank || ran > Duration::from_secs(60)) {
            return;
        }
        self.restarts += 1;
        let started = self.start(None);
        let result = if code == Some(EXIT_BLANK_SHOWN) { started.and_then(|()| self.show()) } else { started };
        if let Err(e) = result {
            eprintln!("iskra-vmmd: starting the Chromium VM again: {e}");
        }
    }
}

/// Total memory in bytes, if it can be told.
fn total_ram() -> Option<u64> {
    let fd = libredox::Fd::open("/scheme/memory", libredox::flag::O_PATH, 0).ok()?;
    let st = fd.statvfs().ok()?;
    Some(st.f_blocks as u64 * st.f_bsize as u64)
}

/// Starts the VM in the background once the desktop is up (the VM's screen is sized to it).
fn prewarm(chromium: &Mutex<Chromium>) {
    if fs::metadata(PREWARM).is_err() || total_ram().is_none_or(|ram| ram < PREWARM_MIN_RAM) {
        eprintln!("iskra-vmmd: Chromium starts with its first use (no {PREWARM}, or too little memory)");
        return;
    }
    for _ in 0..240 {
        if File::open("/scheme/orbital/99.0").is_ok() {
            let mut c = chromium.lock().unwrap();
            if !c.running() {
                if let Err(e) = c.start(None) {
                    eprintln!("iskra-vmmd: starting the Chromium VM: {e}");
                }
            }
            return;
        }
        sleep(Duration::from_millis(500));
    }
    eprintln!("iskra-vmmd: no desktop; Chromium not started in the background");
}

fn main() -> io::Result<()> {
    let _ = fs::remove_file(SOCKET);
    let listener = UnixListener::bind(SOCKET)?;
    fs::set_permissions(SOCKET, Permissions::from_mode(0o666))?;
    eprintln!("iskra-vmmd: listening on {SOCKET}");
    let drivers = driver_vm::Status::new(&driver_vm::DRIVERS);
    let d = drivers.clone();
    thread::Builder::new()
        .name("driver-vm".into())
        .spawn(move || driver_vm::supervise(&driver_vm::DRIVERS, d))?;
    let dev = driver_vm::Status::new(&driver_vm::DEV);
    let d = dev.clone();
    thread::Builder::new().name("dev-vm".into()).spawn(move || dev_vm(d))?;
    let chromium = Arc::new(Mutex::new(Chromium::default()));
    let c = chromium.clone();
    thread::Builder::new().name("chromium-vm".into()).spawn(move || {
        prewarm(&c);
        loop {
            sleep(Duration::from_secs(1));
            c.lock().unwrap().supervise();
        }
    })?;
    for conn in listener.incoming() {
        let Ok(mut conn) = conn else { continue };
        let mut line = String::new();
        if BufReader::new(&conn).read_line(&mut line).is_err() {
            continue;
        }
        let mut words = line.split_whitespace();
        let reply = match words.next() {
            Some("chromium") => {
                let url = words.next().filter(|u| valid_url(u));
                match chromium.lock().unwrap().open(url) {
                    Ok(reply) => reply.to_string(),
                    Err(e) => format!("error {e}"),
                }
            }
            Some("dev") => format!("dev VM: {}", dev.get()),
            Some("status") => format!("driver VM: {}", drivers.get()),
            _ => "error unknown request".to_string(),
        };
        let _ = writeln!(conn, "{reply}");
    }
    Ok(())
}

/// Keeps the dev VM running, once the desktop had time to start.
fn dev_vm(status: driver_vm::Status) {
    if total_ram().is_none_or(|ram| ram < PREWARM_MIN_RAM) {
        eprintln!("iskra-vmmd: no dev VM: too little memory");
        return;
    }
    sleep(DEV_DELAY);
    if fs::metadata(driver_vm::DEV_DATA).is_err() {
        let made = fs::create_dir_all(STATE)
            .and_then(|()| OpenOptions::new().create(true).write(true).open(driver_vm::DEV_DATA))
            .and_then(|f| f.set_len(DEV_DATA_SIZE)); // zeros: the guest formats it
        if let Err(e) = made {
            eprintln!("iskra-vmmd: the dev VM's data disk: {e}");
            let _ = fs::remove_file(driver_vm::DEV_DATA);
        }
    }
    driver_vm::supervise(&driver_vm::DEV, status);
}

fn valid_url(u: &str) -> bool {
    (u.starts_with("http://") || u.starts_with("https://")) && u.len() < 2048 && u.bytes().all(|b| b > b' ' && b < 0x7F)
}
