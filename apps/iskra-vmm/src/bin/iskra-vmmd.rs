//! iskra-vmmd: starts Linux VMs for the desktop user.
//!
//! `/scheme/sys/vmm` is root only, so desktop apps cannot create VMs themselves. This service runs
//! as root (started by init) and accepts a fixed set of requests on a Unix socket that every user
//! may open, so "Chromium" in the panel works like any other app:
//!
//!     chromium [URL]      start the Chromium VM (one at a time); answers "started" or "running"
//!
//! The VM gets a 256 MiB disk image for its browser profile (/var/lib/iskra-vmm/chromium.img,
//! created on first use) and logs to /var/lib/iskra-vmm/chromium.log (root's directory: a log in
//! /tmp could be a symlink planted by a user, and root would truncate its target). Requests carry no other arguments,
//! so a user cannot pass anything else to the root VMM.

use std::{
    fs::{self, File, OpenOptions, Permissions},
    io::{BufRead, BufReader, Write},
    os::unix::{fs::PermissionsExt, net::UnixListener},
    process::{Child, Command, Stdio},
};

pub const SOCKET: &str = "/tmp/iskra-vmmd.sock";
const STATE: &str = "/var/lib/iskra-vmm";
const PROFILE_DISK: &str = "/var/lib/iskra-vmm/chromium.img";
const PROFILE_SIZE: u64 = 256 << 20;
const LOG: &str = "/var/lib/iskra-vmm/chromium.log";

fn main() -> std::io::Result<()> {
    let _ = fs::remove_file(SOCKET);
    let listener = UnixListener::bind(SOCKET)?;
    fs::set_permissions(SOCKET, Permissions::from_mode(0o666))?;
    eprintln!("iskra-vmmd: listening on {SOCKET}");
    let mut vm: Option<Child> = None;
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
                if vm.as_mut().is_some_and(|c| matches!(c.try_wait(), Ok(None))) {
                    "running".to_string()
                } else {
                    match start_chromium(url) {
                        Ok(c) => {
                            vm = Some(c);
                            "started".to_string()
                        }
                        Err(e) => format!("error {e}"),
                    }
                }
            }
            _ => "error unknown request".to_string(),
        };
        let _ = writeln!(conn, "{reply}");
    }
    Ok(())
}

fn valid_url(u: &str) -> bool {
    (u.starts_with("http://") || u.starts_with("https://")) && u.len() < 2048 && u.bytes().all(|b| b > b' ' && b < 0x7F)
}

fn start_chromium(url: Option<&str>) -> std::io::Result<Child> {
    fs::create_dir_all(STATE)?;
    if fs::metadata(PROFILE_DISK).is_err() {
        let f = OpenOptions::new().create(true).write(true).open(PROFILE_DISK)?;
        f.set_len(PROFILE_SIZE)?; // zeros: the guest formats it on first boot
    }
    let log = File::create(LOG)?;
    let mut cmd = Command::new("iskra-vmm-linux");
    cmd.args(["--chromium", "--disk", PROFILE_DISK]);
    if let Some(u) = url {
        cmd.arg(format!("iskra.url={u}"));
    }
    cmd.stdin(Stdio::null()).stdout(log.try_clone()?).stderr(log).spawn()
}
