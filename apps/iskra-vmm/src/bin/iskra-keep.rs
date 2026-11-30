//! iskra-keep: keeps one system service running, because Redox's init starts services but does
//! not start them again.
//!
//!     iskra-keep NAME PROGRAM [ARG...]
//!
//! When PROGRAM stops, for whatever reason, everything it left running in its process group is
//! killed (two compositors, or two VMs on one disk image, would break each other), and it starts
//! again: after 1 s, then 2, 4, ... up to 30 s, and after 1 s again once it has run for 5
//! minutes or ended normally (a logout). It never gives up.
//!
//! Output goes to /var/log/iskra/NAME.log (a file, not a pipe, so nothing blocks or breaks if
//! iskra-keep itself dies); the log before the last restart is kept as NAME.log.old.

use std::{
    fs::{self, File},
    io::{self, Write},
    os::unix::process::CommandExt,
    process::{Command, ExitCode, Stdio},
    thread::sleep,
    time::{Duration, Instant},
};

const LOGS: &str = "/var/log/iskra";
const MAX_DELAY: Duration = Duration::from_secs(30);
const HEALTHY: Duration = Duration::from_secs(300);

/// Runs PROGRAM once; returns how it ended and whether that was a normal exit (status 0).
fn run(name: &str, program: &str, args: &[String], note: &str) -> io::Result<(String, bool)> {
    fs::create_dir_all(LOGS)?;
    let path = format!("{LOGS}/{name}.log");
    let _ = fs::rename(&path, format!("{path}.old"));
    let mut log = File::create(&path)?;
    let _ = writeln!(log, "iskra-keep: {note}");
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(log.try_clone()?)
        .stderr(log.try_clone()?)
        .process_group(0)
        .spawn()?;
    let group = child.id() as usize;
    let status = child.wait()?;
    // The rest of the group; failing means there was nothing left.
    let _ = libredox::call::kill((group as isize).wrapping_neg() as usize, libredox::flag::SIGKILL as u32);
    let _ = writeln!(log, "iskra-keep: {program} stopped: {status}");
    Ok((status.to_string(), status.success()))
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [name, program, rest @ ..] = &args[..] else {
        eprintln!("usage: iskra-keep NAME PROGRAM [ARG...]");
        return ExitCode::from(2);
    };
    let mut delay = Duration::from_secs(1);
    let mut note = "first start".to_string();
    for start in 1u64.. {
        let began = Instant::now();
        let (result, ok) =
            run(name, program, rest, &note).unwrap_or_else(|e| (format!("could not run: {e}"), false));
        if ok || began.elapsed() >= HEALTHY {
            delay = Duration::from_secs(1);
        }
        note = format!("start {}, after {result} ({} s)", start + 1, began.elapsed().as_secs());
        eprintln!("iskra-keep: {name}: {result}; again in {} s", delay.as_secs());
        sleep(delay);
        delay = (delay * 2).min(MAX_DELAY);
    }
    ExitCode::SUCCESS
}
