//! The VMs that always run: the driver VM (docs/DRIVER-VM.md) and the dev VM (Docker,
//! docs/DEV-VM.md). They are started with the system, and started again whenever they stop or
//! stop answering.
//!
//! The guest prints its heartbeat on its serial console every few seconds. Its output is always
//! read here (a full pipe would stop the VMM and look like a hang) and kept in a log of limited
//! size. A guest that has not been heard from in time is killed.
//!
//! **The driver VM: no device is passed through yet.** Before one is, the kernel must be shown to block the
//! device's DMA when its VM goes away: until then, starting again could let it write into memory
//! that now belongs to something else. `run` therefore takes no `--pass`.

use std::{
    fs::{self, File},
    io::{self, BufRead, BufReader, Write},
    path::Path,
    process::{Command, Stdio},
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex,
    },
    thread::{self, sleep},
    time::{Duration, Instant},
};

const LOG_MAX: u64 = 256 << 10;

/// A VM to keep running.
pub struct Guest {
    /// "driver VM", for messages.
    pub name: &'static str,
    /// The file that turns it off.
    pub disabled: &'static str,
    /// Files it cannot do without.
    pub needs: &'static [&'static str],
    pub log: &'static str,
    /// What it prints every few seconds.
    pub heartbeat: &'static str,
    /// iskra-vmm-linux's arguments.
    pub args: &'static [&'static str],
}

const DRIVER_KERNEL: &str = "/usr/share/iskra-vmm/drivers/vmlinuz";
const DRIVER_INITRD: &str = "/usr/share/iskra-vmm/drivers/initramfs.img";

pub const DRIVERS: Guest = Guest {
    name: "driver VM",
    disabled: "/etc/iskra/no-driver-vm",
    needs: &[DRIVER_KERNEL, DRIVER_INITRD],
    log: "/var/log/iskra/driver-vm.log",
    heartbeat: "iskra-driver-vm: alive",
    args: &["--headless", "--no-net", "--cpus", "1", "--ram", "64", DRIVER_KERNEL, DRIVER_INITRD, "quiet"],
};

const DEV_KERNEL: &str = "/usr/share/iskra-vmm/vmlinuz";
const DEV_INITRD: &str = "/usr/share/iskra-vmm/dev/initramfs.img";
const DEV_SYSTEM: &str = "/usr/share/iskra-vmm/dev/system.sqfs";
/// Docker's images and containers. iskra-vmmd makes it.
pub const DEV_DATA: &str = "/var/lib/iskra-vmm/dev-data.img";

pub const DEV: Guest = Guest {
    name: "dev VM",
    disabled: "/etc/iskra/no-dev-vm",
    needs: &[DEV_KERNEL, DEV_INITRD, DEV_SYSTEM, DEV_DATA],
    log: "/var/log/iskra/dev-vm.log",
    heartbeat: "iskra-dev-vm: alive",
    // Port 8080 is the only way in, and only for the apps VM (iskra-vmmd's --connect).
    args: &[
        "--headless", "--cpus", "2", "--ram", "512", "--disk-ro", DEV_SYSTEM, "--disk", DEV_DATA, "--listen",
        concat!("8080=", "/var/lib/iskra-vmm/dev-8080.sock"), DEV_KERNEL, DEV_INITRD, "quiet",
    ],
};
/// For the apps VM: the dev VM's port 8080, as port 8080 of its gateway.
pub const DEV_CONNECT: &str = "8080=/var/lib/iskra-vmm/dev-8080.sock";

/// The first heartbeat may take this long (a cold start under nested virtualization is slow).
const BOOT_LIMIT: Duration = Duration::from_secs(120);
/// Later ones come every 5 s.
const SILENCE_LIMIT: Duration = Duration::from_secs(30);
const MAX_DELAY: Duration = Duration::from_secs(60);
/// After running this long, a failure counts as the first again.
const HEALTHY: Duration = Duration::from_secs(300);

/// For the "status" request.
#[derive(Clone, Default)]
pub struct Status(Arc<Mutex<String>>, Arc<AtomicU64>, &'static str);

impl Status {
    pub fn new(guest: &Guest) -> Self {
        Status(Default::default(), Default::default(), guest.name)
    }
    fn set(&self, s: impl Into<String>) {
        let s = s.into();
        eprintln!("iskra-vmmd: {}: {s}", self.2);
        *self.0.lock().unwrap() = s;
    }
    pub fn get(&self) -> String {
        format!("{} (restarts: {})", self.0.lock().unwrap(), self.1.load(Ordering::Relaxed))
    }
}

/// The delay before the next start, given how long the VM ran and the last delay.
fn next_delay(last: Duration, ran: Duration) -> Duration {
    if ran >= HEALTHY {
        Duration::from_secs(1)
    } else {
        (last * 2).clamp(Duration::from_secs(1), MAX_DELAY)
    }
}

/// Keeps the VM running; returns only when there is none to run.
pub fn supervise(guest: &Guest, status: Status) {
    if Path::new(guest.disabled).exists() {
        return status.set(format!("off ({})", guest.disabled));
    }
    if !guest.needs.iter().all(|f| Path::new(f).exists()) {
        return status.set("not installed");
    }
    let mut delay = Duration::ZERO;
    loop {
        let began = Instant::now();
        let why = run(guest, &status).unwrap_or_else(|e| format!("could not start: {e}"));
        delay = next_delay(delay, began.elapsed());
        status.1.fetch_add(1, Ordering::Relaxed);
        status.set(format!("{why}; ran {} s, starting again in {} s", began.elapsed().as_secs(), delay.as_secs()));
        sleep(delay);
    }
}

/// Runs the VM once; returns why it ended.
fn run(guest: &Guest, status: &Status) -> io::Result<String> {
    status.set("starting");
    let mut child = Command::new("iskra-vmm-linux")
        .args(guest.args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let began = Instant::now();
    // Seconds since `began` of the last heartbeat, plus one; 0 before the first.
    let heard = Arc::new(AtomicU64::new(0));
    let log = Arc::new(Mutex::new(Log::open(guest.log)));
    let heartbeat = guest.heartbeat;
    let (out, err) = (child.stdout.take(), child.stderr.take());
    let (l, h) = (log.clone(), heard.clone());
    let reader = thread::Builder::new().name("vm-out".into()).spawn(move || {
        read_lines(out, |line| {
            if line.contains(heartbeat) {
                h.store(began.elapsed().as_secs() + 1, Ordering::Relaxed);
            } else {
                l.lock().unwrap().line(line);
            }
        })
    });
    let reader2 = thread::Builder::new()
        .name("vm-err".into())
        .spawn(move || read_lines(err, |line| log.lock().unwrap().line(line)));
    // Without its readers the VM would stop on a full pipe.
    let mut why = reader.and(reader2).err().map(|e| format!("no reader thread: {e}"));
    let mut up = false;
    while why.is_none() {
        if let Some(s) = child.try_wait()? {
            return Ok(format!("stopped: {s}"));
        }
        let last = heard.load(Ordering::Relaxed);
        if last > 0 && !up {
            up = true;
            status.set(format!("up after {} s", last - 1));
        }
        let now = began.elapsed();
        if !up && now > BOOT_LIMIT {
            why = Some(format!("no heartbeat within {} s of starting", BOOT_LIMIT.as_secs()));
        } else if up && now.saturating_sub(Duration::from_secs(last - 1)) > SILENCE_LIMIT {
            why = Some(format!("no heartbeat for {} s", SILENCE_LIMIT.as_secs()));
        } else {
            sleep(Duration::from_secs(1));
        }
    }
    let _ = child.kill();
    let _ = child.wait();
    Ok(why.unwrap_or_default())
}

/// Reads until the end; a line longer than 4 KiB, or one that is not text, is still consumed.
fn read_lines(from: Option<impl io::Read>, mut each: impl FnMut(&str)) {
    let Some(from) = from else { return };
    let mut from = BufReader::new(from);
    let mut buf = Vec::new();
    loop {
        buf.clear();
        match io::Read::take(&mut from, 4096).read_until(b'\n', &mut buf) {
            Ok(0) => return,
            Ok(_) => each(String::from_utf8_lossy(&buf).trim_end()),
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(_) => return,
        }
    }
}

/// The VM's log; when it is full it becomes .old and a new one starts. Failing to log is fine.
struct Log {
    path: &'static str,
    file: Option<File>,
    len: u64,
}

impl Log {
    fn open(path: &'static str) -> Self {
        if let Some(dir) = Path::new(path).parent() {
            let _ = fs::create_dir_all(dir);
        }
        let _ = fs::rename(path, format!("{path}.old"));
        Log { path, file: File::create(path).ok(), len: 0 }
    }
    fn line(&mut self, line: &str) {
        if self.len > LOG_MAX {
            *self = Log::open(self.path);
        }
        if let Some(f) = &mut self.file {
            let _ = writeln!(f, "{line}");
            self.len += line.len() as u64 + 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delays_grow_and_reset() {
        let s = Duration::from_secs;
        assert_eq!(next_delay(s(0), s(3)), s(1));
        assert_eq!(next_delay(s(1), s(3)), s(2));
        assert_eq!(next_delay(s(40), s(3)), MAX_DELAY);
        assert_eq!(next_delay(MAX_DELAY, HEALTHY), s(1));
    }

    #[test]
    fn long_and_binary_lines_are_consumed() {
        let mut input = vec![b'x'; 10_000];
        input.extend(b"\n\xff\xfe\niskra-driver-vm: alive\n");
        let mut lines = Vec::new();
        read_lines(Some(&input[..]), |l| lines.push(l.to_string()));
        assert_eq!(lines.last().unwrap(), DRIVERS.heartbeat);
        assert_eq!(lines.iter().filter(|l| l.contains('x')).map(|l| l.len()).sum::<usize>(), 10_000);
    }
}
