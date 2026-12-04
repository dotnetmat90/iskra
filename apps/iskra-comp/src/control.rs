//! Control socket for the shell: $XDG_RUNTIME_DIR/iskra-comp.sock, mode 0600. (Smithay's
//! foreign-toplevel protocol can list windows but not focus, minimise or close them.)
//!
//! Requests are lines; every reply ends with an empty line.
//!   list            "super <n>" (n grows with each tap of Super), "screen <w> <h>",
//!                   "panel-settings <n>" (grows with each request for them), then a line per window:
//!                   id, active (0/1), minimised (0/1), app id, title, separated by tabs
//!   wait <n>        the same list after a line "gen <n>", once its number is not <n> any more
//!   activate <id>   focus and show      minimize <id>      close <id>
//!   wallpaper <path>   shows that picture (one that everyone, or a normal user, owns or may read)
//!   panel-settings  has the shell open the panel's settings
//!   quit            ends the compositor, and with it the session; iskra-keep starts a new one

use std::{
    io::{BufRead, BufReader, Write},
    os::unix::{
        fs::{MetadataExt, PermissionsExt},
        net::{UnixListener, UnixStream},
    },
    sync::mpsc,
    thread,
};

use smithay::reexports::calloop::{
    channel::{self, Event},
    LoopHandle,
};

use crate::{
    shell::{names, win},
    Comp,
};

type Request = (String, mpsc::Sender<String>);

pub fn init(handle: &LoopHandle<'static, Comp>) -> Result<(), Box<dyn std::error::Error>> {
    let path = std::path::Path::new(&std::env::var("XDG_RUNTIME_DIR")?).join("iskra-comp.sock");
    let _ = std::fs::remove_file(&path);
    let listener = UnixListener::bind(&path)?;
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
    std::env::set_var("ISKRA_COMP_SOCKET", &path);

    let (tx, rx) = channel::channel::<Request>();
    // Blocking I/O stays on these threads; requests run on the compositor's.
    thread::spawn(move || {
        for conn in listener.incoming().flatten() {
            let tx = tx.clone();
            thread::spawn(move || serve(conn, tx));
        }
    });
    handle.insert_source(rx, |event, _, state| {
        if let Event::Msg((line, reply)) = event {
            state.dirty = true;
            match line.strip_prefix("wait ") {
                Some(seen) => {
                    state.waiters.push(reply);
                    if seen.parse() != Ok(state.list.0) {
                        state.list.1.clear(); // not seen yet: answer_waiters sends it
                    }
                }
                None => drop(reply.send(state.control(&line))),
            }
        }
    })?;
    Ok(())
}

fn serve(conn: UnixStream, tx: channel::Sender<Request>) {
    let Ok(mut out) = conn.try_clone() else { return };
    for line in BufReader::new(conn).lines() {
        let Ok(line) = line else { return };
        let (reply_tx, reply_rx) = mpsc::channel();
        if tx.send((line, reply_tx)).is_err() {
            return;
        }
        let Ok(reply) = reply_rx.recv() else { return };
        if out.write_all(format!("{reply}\n").as_bytes()).is_err() {
            return;
        }
    }
}

impl Comp {
    /// Called after each frame, so after every change.
    pub fn answer_waiters(&mut self) {
        if self.waiters.is_empty() {
            return;
        }
        let now = self.control("list");
        if now != self.list.1 {
            self.list = (self.list.0 + 1, now);
            for waiter in self.waiters.drain(..) {
                let _ = waiter.send(format!("gen {}\n{}", self.list.0, self.list.1));
            }
        }
    }

    fn control(&mut self, line: &str) -> String {
        let (cmd, arg) = line.split_once(' ').unwrap_or((line, ""));
        if cmd == "list" {
            let focused = self.focused_window();
            let mut windows: Vec<_> = self.all_windows().filter(|w| win(w).opened.is_some()).collect();
            windows.sort_by_key(|w| win(w).id); // the taskbar keeps its order
            let mut out = format!(
                "super {}\nscreen {} {}\npanel-settings {}\n",
                self.super_taps, self.screen.0, self.screen.1, self.panel_settings
            );
            for w in windows {
                let (title, app) = names(w);
                let clean = |s: String| s.replace(['\t', '\n', '\r'], " ");
                out += &format!(
                    "{}\t{}\t{}\t{}\t{}\n",
                    win(w).id,
                    (focused.as_ref() == Some(w)) as u8,
                    win(w).hidden_at.is_some() as u8,
                    clean(app),
                    clean(title)
                );
            }
            return out;
        }
        if cmd == "panel-settings" {
            self.panel_settings += 1;
            return String::new();
        }
        if cmd == "wallpaper" {
            // This process is root: only files that a normal user may read anyway.
            let allowed = std::fs::metadata(arg).is_ok_and(|m| m.is_file() && (m.mode() & 0o004 != 0 || m.uid() >= 1000));
            if allowed {
                self.new_wallpaper = Some(arg.to_string());
            }
            return String::new();
        }
        if cmd == "quit" {
            eprintln!("iskra-comp: the session ended");
            std::process::exit(0);
        }
        let window = arg.parse().ok().and_then(|id: u64| self.all_windows().find(|w| win(w).id == id).cloned());
        if let Some(window) = window {
            match cmd {
                "activate" => self.focus_window(Some(&window)),
                "minimize" => self.minimize(&window),
                "close" => window.toplevel().unwrap().send_close(),
                _ => {}
            }
        }
        String::new()
    }
}
