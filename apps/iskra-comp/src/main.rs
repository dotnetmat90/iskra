//! iskra-comp: Iskra's Wayland compositor (docs/DESKTOP-WAYLAND.md), drawn on the CPU with pixman
//! (no EGL or Mesa).
//! handlers/, grabs/ and state.rs are adapted from Smithay's smallvil example
//! (MIT, LICENSE-smithay.txt).
//!
//! Usage: iskra-comp [--kms] [--uid UID] [command [args...] [-- command...]]
//!            runs each command (init has no quotes, so -- separates them) and starts it again
//!            when it exits; with --uid, that user may connect too (and no other but root)
//!        iskra-comp --bench                times the CPU effects
//! Runs in an Orbital window, or with --kms directly on the display (virtual terminal $VT).
#![allow(irrefutable_let_patterns)]

mod control;
mod decor;
mod effects;
mod grabs;
mod handlers;
mod input;
mod kms;
mod orbital;
mod output;
mod shell;
mod state;

use std::os::unix::fs::DirBuilderExt;

use smithay::reexports::{calloop::EventLoop, wayland_server::Display};
pub use state::Comp;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1).peekable();
    if args.next_if(|a| a == "--bench").is_some() {
        effects::bench();
        return Ok(());
    }
    let kms = args.next_if(|a| a == "--kms").is_some();
    let uid: Option<u32> = match args.next_if(|a| a == "--uid") {
        Some(_) => Some(args.next().ok_or("--uid needs a number")?.parse()?),
        None => None,
    };

    // Smithay puts its socket in XDG_RUNTIME_DIR; Redox sessions do not set one.
    if std::env::var_os("XDG_RUNTIME_DIR").is_none() {
        let dir = format!("/tmp/iskra-run-{}", std::process::id());
        std::env::set_var("XDG_RUNTIME_DIR", &dir);
    }
    let runtime = std::path::PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR").unwrap());
    // Made anew and private, so nothing another user left there is used.
    if let Err(err) = std::fs::remove_dir_all(&runtime) {
        if err.kind() != std::io::ErrorKind::NotFound {
            return Err(err.into());
        }
    }
    std::fs::DirBuilder::new().mode(0o700).create(&runtime)?;
    eprintln!("iskra-comp: XDG_RUNTIME_DIR={:?}", std::env::var_os("XDG_RUNTIME_DIR"));

    let mut event_loop: EventLoop<'static, Comp> = EventLoop::try_new()?;
    let display: Display<Comp> = Display::new()?;
    let mut state = Comp::new(&mut event_loop, display);
    let screen: Box<dyn output::Screen> = if kms {
        let vt = std::env::var("VT").unwrap_or_else(|_| "3".into());
        Box::new(kms::KmsScreen::open(&vt)?)
    } else {
        Box::new(orbital::OrbitalScreen::open()?)
    };
    state.absolute_input = kms;
    let mut frame = output::init(&mut event_loop, &mut state, screen)?;

    if let Err(err) = control::init(&event_loop.handle()) {
        eprintln!("iskra-comp: control socket: {err}");
    }
    std::env::set_var("WAYLAND_DISPLAY", &state.socket_name);
    eprintln!("iskra-comp: listening on {:?}", state.socket_name);

    if let Some(uid) = uid {
        // Wayland and control sockets, then the directory itself.
        for entry in std::fs::read_dir(&runtime)? {
            std::os::unix::fs::chown(entry?.path(), Some(uid), None)?;
        }
        std::os::unix::fs::chown(&runtime, Some(uid), None)?;
    }

    let args: Vec<String> = args.collect();
    for command in args.split(|a| a == "--").map(<[String]>::to_vec) {
        std::thread::spawn(move || keep_running(&command));
    }

    // Draws when something changed, and says how long nothing has to be done.
    while !state.quit {
        let wait = frame(&mut state);
        event_loop.dispatch(Some(wait), &mut state)?;
    }
    Ok(())
}

/// Runs a part of the session, and starts it again if it stops (a crash of the panel should not
/// cost the user their windows).
fn keep_running(command: &[String]) {
    let Some((program, args)) = command.split_first() else { return };
    loop {
        match std::process::Command::new(program).args(args).status() {
            Ok(status) => eprintln!("iskra-comp: {program}: {status}; starting it again"),
            Err(err) => return eprintln!("iskra-comp: cannot start {program}: {err}"),
        }
        std::thread::sleep(std::time::Duration::from_secs(2));
    }
}
