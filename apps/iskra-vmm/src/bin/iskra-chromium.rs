//! iskra-chromium: open Chromium (a Linux VM on Iskra's hypervisor) from the desktop.
//! Asks iskra-vmmd to start it; the "Chromium" window appears when Linux has booted (~20 s).
//!
//!     iskra-chromium [URL]

use std::{
    io::{BufRead, BufReader, Write},
    os::unix::net::UnixStream,
};

const SOCKET: &str = "/tmp/iskra-vmmd.sock";

fn main() {
    let url = std::env::args().nth(1);
    let mut s = match UnixStream::connect(SOCKET) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("iskra-chromium: the VM service is not running ({SOCKET}: {e})");
            std::process::exit(1);
        }
    };
    let req = match &url {
        Some(u) => format!("chromium {u}\n"),
        None => "chromium\n".to_string(),
    };
    if s.write_all(req.as_bytes()).is_err() {
        std::process::exit(1);
    }
    let mut reply = String::new();
    let _ = BufReader::new(&s).read_line(&mut reply);
    let reply = reply.trim();
    println!("{}", match reply {
        "started" => "Chromium is starting (the window opens in about 20 seconds)",
        "running" => "Chromium is already running",
        other => other,
    });
    if reply.starts_with("error") {
        std::process::exit(1);
    }
}
