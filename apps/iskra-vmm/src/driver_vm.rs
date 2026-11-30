//! The driver VM (docs/DRIVER-VM.md): started with the system, and started again whenever it
//! stops or stops answering.
//!
//! The guest prints `HEARTBEAT` on its serial console every few seconds. Its output is always
//! read here (a full pipe would stop the VMM and look like a hang) and kept in a log of limited
//! size. A guest that has not been heard from in time is killed.
//!
//! **No device is passed through yet.** Before one is, the kernel must be shown to block the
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

const KERNEL: &str = "/usr/share/iskra-vmm/drivers/vmlinuz";
const INITRD: &str = "/usr/share/iskra-vmm/drivers/initramfs.img";
const DISABLED: &str = "/etc/iskra/no-driver-vm";
const LOG: &str = "/var/log/iskra/driver-vm.log";
const LOG_MAX: u64 = 256 << 10;
const RAM_MIB: &str = "64";
const HEARTBEAT: &str = "iskra-driver-vm: alive";
/// The first heartbeat may take this long (a cold start under nested virtualization is slow).
const BOOT_LIMIT: Duration = Duration::from_secs(120);
/// Later ones come every 5 s.
const SILENCE_LIMIT: Duration = Duration::from_secs(30);
const MAX_DELAY: Duration = Duration::from_secs(60);
/// After running this long, a failure counts as the first again.
const HEALTHY: Duration = Duration::from_secs(300);

/// For the "status" request.
#[derive(Clone, Default)]
pub struct Status(Arc<Mutex<String>>, Arc<AtomicU64>);

impl Status {
    fn set(&self, s: impl Into<String>) {
        let s = s.into();
        eprintln!("iskra-vmmd: driver VM: {s}");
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

/// Keeps the driver VM running; returns only when there is none to run.
pub fn supervise(status: Status) {
    if Path::new(DISABLED).exists() {
        return status.set(format!("off ({DISABLED})"));
    }
    if !Path::new(KERNEL).exists() || !Path::new(INITRD).exists() {
        return status.set("not installed");
    }
    let mut delay = Duration::ZERO;
    loop {
        let began = Instant::now();
        let why = run(&status).unwrap_or_else(|e| format!("could not start: {e}"));
        delay = next_delay(delay, began.elapsed());
        status.1.fetch_add(1, Ordering::Relaxed);
        status.set(format!("{why}; ran {} s, starting again in {} s", began.elapsed().as_secs(), delay.as_secs()));
        sleep(delay);
    }
}

/// Runs the VM once; returns why it ended.
fn run(status: &Status) -> io::Result<String> {
    status.set("starting");
    let mut child = Command::new("iskra-vmm-linux")
        .args(["--headless", "--no-net", "--cpus", "1", "--ram", RAM_MIB, KERNEL, INITRD, "quiet"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let began = Instant::now();
    // Seconds since `began` of the last heartbeat, plus one; 0 before the first.
    let heard = Arc::new(AtomicU64::new(0));
    let log = Arc::new(Mutex::new(Log::open()));
    let (out, err) = (child.stdout.take(), child.stderr.take());
    let (l, h) = (log.clone(), heard.clone());
    let reader = thread::Builder::new().name("driver-vm-out".into()).spawn(move || {
        read_lines(out, |line| {
            if line.contains(HEARTBEAT) {
                h.store(began.elapsed().as_secs() + 1, Ordering::Relaxed);
            } else {
                l.lock().unwrap().line(line);
            }
        })
    });
    let reader2 = thread::Builder::new()
        .name("driver-vm-err".into())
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
    file: Option<File>,
    len: u64,
}

impl Log {
    fn open() -> Self {
        if let Some(dir) = Path::new(LOG).parent() {
            let _ = fs::create_dir_all(dir);
        }
        let _ = fs::rename(LOG, format!("{LOG}.old"));
        Log { file: File::create(LOG).ok(), len: 0 }
    }
    fn line(&mut self, line: &str) {
        if self.len > LOG_MAX {
            *self = Log::open();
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
        assert_eq!(lines.last().unwrap(), HEARTBEAT);
        assert_eq!(lines.iter().filter(|l| l.contains('x')).map(|l| l.len()).sum::<usize>(), 10_000);
    }
}
