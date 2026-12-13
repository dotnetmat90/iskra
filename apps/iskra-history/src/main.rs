//! iskra-history: a history of the windows you worked in, with Back/Forward and restore.
//!
//!   iskra-history daemon             records; serves $XDG_RUNTIME_DIR/iskra-history.sock (JSON lines,
//!                                    {"tool": ..., "params": {...}} like iskra-agent)
//!   iskra-history show               the timeline overlay
//!   iskra-history back | forward     one step through the focus history
//!   iskra-history <tool> [k=v ...]   history_list, history_restore id=, history_delete id=, history_pause on=
//!
//! State: ~/.local/state/iskra/history/ (history.json, thumbs/, paused);
//! privacy deny list: ~/.config/iskra/history-deny. See docs/LINUX-HISTORY.md.

mod capture;
mod gen;
mod history;
mod i18n;
mod overlay;
mod probe;
mod store;
mod wl;

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use history::{Entry, Focus, History, Plan, Retention};
use store::Store;
use serde_json::{json, Map, Value};

/// A bound for a runaway; what the history keeps is decided by the retention rules.
const MAX_ENTRIES: usize = 200_000;
/// Thumbnails: at most this size (JPEG), taken once a window has kept focus for THUMB_AFTER_MS.
const THUMB: (u32, u32) = (320, 200);
const THUMB_AFTER_MS: u64 = 3_000;
/// Changes reach the disk at most this often (and at once on delete, pause and exit).
const SAVE_EVERY_MS: u64 = 10_000;

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

/// One answer from the AI, through iskra-agent's ai_ask (the user's own key; no network code
/// here). Err holds what to show instead.
pub fn ask_ai(prompt: &str) -> Result<String, String> {
    let out = std::process::Command::new("iskra-agent")
        .args(["ai_ask", &format!("prompt={prompt}")])
        .output()
        .map_err(|e| format!("iskra-agent: {e}"))?;
    let v: Value = serde_json::from_slice(&out.stdout).unwrap_or(Value::Null);
    match v["text"].as_str() {
        Some(t) => Ok(t.trim().to_string()),
        None => Err(i18n::tr("The AI could not answer. Set it up in the Hub's ask bar first.").into()),
    }
}

fn home() -> PathBuf {
    PathBuf::from(std::env::var_os("HOME").unwrap_or_else(|| "/".into()))
}

fn runtime() -> PathBuf {
    PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR").unwrap_or_else(|| "/tmp".into()))
}

pub fn state_dir() -> PathBuf {
    std::env::var_os("XDG_STATE_HOME").map(PathBuf::from).unwrap_or_else(|| home().join(".local/state")).join("iskra/history")
}

fn retention_file() -> PathBuf {
    std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).unwrap_or_else(|| home().join(".config")).join("iskra/history.toml")
}

fn load_retention() -> Retention {
    let f = retention_file();
    if !f.exists() {
        let _ = std::fs::create_dir_all(f.parent().unwrap());
        let _ = std::fs::write(&f, history::DEFAULT_RETENTION);
    }
    std::fs::read_to_string(&f).map_or_else(|_| Retention::default(), |t| Retention::parse(&t))
}

fn deny_file() -> PathBuf {
    std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).unwrap_or_else(|| home().join(".config")).join("iskra/history-deny")
}

pub fn thumb_path(id: u64) -> PathBuf {
    state_dir().join(format!("thumbs/{id}.jpg"))
}

/// The thumbnail file of an entry: the JPEG, or the PNG an older version wrote.
pub fn thumb_file(id: u64) -> PathBuf {
    let jpg = thumb_path(id);
    if jpg.exists() { jpg } else { jpg.with_extension("png") }
}

fn remove_thumb(id: u64) {
    let p = thumb_path(id);
    let _ = std::fs::remove_file(p.with_extension("png"));
    let _ = std::fs::remove_file(p);
}

/// The tools for AI agents: name, description, JSON Schema properties, required.
pub fn tools() -> Vec<(&'static str, &'static str, Value, Vec<&'static str>)> {
    let int = |d: &str| json!({"type": "integer", "description": d});
    let s = |d: &str| json!({"type": "string", "description": d});
    vec![
        ("history_list", "The user's window history, newest first: id, time and until (ms since epoch), app_id, title, workspace, open (still open), saved (pid, argv, cwd, file, url, command) and thumb (PNG path).",
            json!({"since": int("Only entries seen since this time (ms since epoch)"), "app": s("Only this app (substring of app_id)"), "query": s("Search titles and app ids"), "limit": int("At most this many, default 50"), "before": int("Only entries older than this entry id (to page back through a long history)")}), vec![]),
        ("history_back", "Go back to the previous window in the history (activates it, or reopens it with its file, folder, URL or directory).", json!({}), vec![]),
        ("history_forward", "Go forward again after history_back.", json!({}), vec![]),
        ("history_restore", "Bring back one history entry by id (activate its window, or relaunch the app with its saved state), or every window of a moment.", json!({"id": int("Entry id from history_list"), "moment": int("Moment id (an entry's moment in history_list)")}), vec![]),
        ("history_search", "Search the history: like history_list, with query matched against titles and app ids.", json!({"query": s("Words to find"), "since": int("Only entries seen since this time (ms since epoch)"), "limit": int("At most this many, default 50")}), vec!["query"]),
        ("history_delete", "Remove one entry by id, or every entry seen between from and to (ms since epoch), with thumbnails.", json!({"id": int("Entry id"), "from": int("Start of a time range"), "to": int("End of a time range")}), vec![]),
        ("history_pause", "Pause (on=true) or resume (on=false) recording; without on, says whether it is paused.", json!({"on": {"type": "boolean"}}), vec![]),
        ("history_resume", "Resume recording (the same as history_pause with on=false).", json!({}), vec![]),
        ("history_state", "Whether recording is paused: {\"paused\": bool}. Cheap; the daemon's paused file is the one source of truth.", json!({}), vec![]),
    ]
}

struct Launch {
    entry: u64,
    app_id: String,
    deadline: u64,
}

struct Daemon {
    wl: Arc<wl::Shared>,
    h: Mutex<History>,
    launches: Mutex<Vec<Launch>>,
    store: Mutex<Store>,
    /// Per open window: its title and state when its last thumbnail was taken, and whose it was.
    thumbs: Mutex<HashMap<String, ((String, bool, bool), u64)>>,
    /// Shots waiting for their window to keep focus: (when, entry id).
    due: Mutex<Vec<(u64, u64)>>,
    /// When the oldest unsaved change was made (0: nothing waiting).
    dirty_at: AtomicU64,
    /// Wakes the ticker when something it waits for may have changed.
    wake: (Mutex<bool>, Condvar),
}

impl Daemon {
    /// The retention rules: forget old entries and the oldest ones over the size cap, delete their
    /// thumbnails and any thumbnail no entry owns.
    fn prune(&self) {
        let r = load_retention();
        let size = |id: u64| std::fs::metadata(thumb_file(id)).map_or(0, |m| m.len());
        let fixed = self.store.lock().unwrap().size();
        let (dropped, kept) = {
            let mut h = self.h.lock().unwrap();
            let dropped = h.prune(now(), &r, fixed, size);
            (dropped, h.entries.iter().map(|e| e.id).collect::<std::collections::HashSet<u64>>())
        };
        for id in &dropped {
            remove_thumb(*id);
        }
        // Thumbnails left by a crash or an older version (a sweep that doesn't hold up the history).
        if let Ok(dir) = std::fs::read_dir(state_dir().join("thumbs")) {
            for f in dir.flatten() {
                let id = f.file_name().to_string_lossy().split('.').next().and_then(|n| n.parse::<u64>().ok());
                // An entry made while we looked is not in `kept`: only files older than a minute go.
                let old = f.metadata().and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().is_ok_and(|e| e > Duration::from_secs(60)));
                if old && id.is_none_or(|id| !kept.contains(&id)) {
                    let _ = std::fs::remove_file(f.path());
                }
            }
        }
        self.flush();
    }

    fn kick(&self) {
        *self.wake.0.lock().unwrap() = true;
        self.wake.1.notify_one();
    }

    /// Appends what changed to the log (and compacts it when it is mostly stale lines).
    fn flush(&self) {
        let mut h = self.h.lock().unwrap();
        let (changed, gone) = h.take_changes();
        let mut st = self.store.lock().unwrap();
        st.append(&changed.iter().collect::<Vec<_>>(), &gone);
        if st.wants_compact(h.entries.len()) {
            st.compact(&h.entries);
        }
        self.dirty_at.store(0, Ordering::Relaxed);
    }

    /// After a commit: the new entry and the one before it (just left, maybe changed) get their
    /// saved state, off the Wayland thread. The one just left gets a new thumbnail if it had focus
    /// for THUMB_AFTER_MS and changed since its last; the new one's waits for that much focus.
    fn committed(self: &Arc<Self>, (id, evicted): (Option<u64>, Vec<u64>)) {
        for e in evicted {
            remove_thumb(e);
        }
        let Some(id) = id else { return };
        let (prev, time) = {
            let h = self.h.lock().unwrap();
            let i = h.entries.binary_search_by_key(&id, |e| e.id).unwrap_or(0);
            (i.checked_sub(1).map(|p| h.entries[p].id), h.entries.get(i).map_or(0, |e| e.time))
        };
        {
            let mut due = self.due.lock().unwrap();
            if !due.iter().any(|d| d.1 == id) {
                due.push((time + THUMB_AFTER_MS, id));
            }
        }
        let d = self.clone();
        std::thread::spawn(move || {
            for id in prev.into_iter().chain([id]) {
                d.probe_entry(id);
            }
            if let Some(p) = prev {
                d.thumbnail(p, THUMB_AFTER_MS);
            }
            d.kick();
        });
    }

    /// The saved state of the window behind an entry.
    fn probe_entry(&self, id: u64) {
        let Some(e) = self.h.lock().unwrap().get(id).cloned() else { return };
        let open = self.wl.windows.lock().unwrap().iter().any(|w| w.identifier == e.window && w.app_id == e.app_id);
        if !open {
            return;
        }
        let saved = probe::probe(&e.app_id, &e.title);
        let mut h = self.h.lock().unwrap();
        if let Some(e) = h.get_mut(id) {
            // Keep what we knew when a probe finds less (the window's process went away).
            if saved.pid.is_some() || e.saved.argv.is_empty() {
                e.saved = saved;
            }
        }
    }

    /// A thumbnail for an entry, if its window is open and it had focus for `min_focus` ms. A window
    /// whose title and state are what they were at its last thumbnail gets a copy of that one.
    fn thumbnail(&self, id: u64, min_focus: u64) {
        let Some(e) = self.h.lock().unwrap().get(id).cloned() else { return };
        let open = self.wl.windows.lock().unwrap().iter().any(|w| w.identifier == e.window && w.app_id == e.app_id);
        if !open || self.h.lock().unwrap().paused || e.until.saturating_sub(e.time) < min_focus {
            return;
        }
        let key = (e.title.clone(), e.maximized, e.fullscreen);
        let last = self.thumbs.lock().unwrap().get(&e.window).cloned();
        if let Some((k, src)) = last.filter(|(k, _)| *k == key) {
            let _ = k;
            if src == id && e.thumb {
                return;
            }
            if std::fs::copy(thumb_file(src), thumb_path(id)).is_ok() {
                self.set_thumb(&e, key, id, id);
                return;
            }
        }
        let shot = capture::thumbnail(&e.window, THUMB.0, THUMB.1)
            .map_err(|err| eprintln!("iskra-history: thumbnail of {}: {err}", e.app_id))
            .ok()
            .is_some_and(|jpg| std::fs::write(thumb_path(id), jpg).is_ok());
        if shot {
            self.set_thumb(&e, key, id, id);
        }
    }

    fn set_thumb(&self, e: &Entry, key: (String, bool, bool), id: u64, src: u64) {
        self.thumbs.lock().unwrap().insert(e.window.clone(), (key, src));
        if let Some(e) = self.h.lock().unwrap().get_mut(id) {
            e.thumb = true;
        }
    }

    /// The window list changed (on the Wayland thread).
    fn changed(self: &Arc<Self>, old: &[wl::Win], new: &[wl::Win]) {
        let t = now();
        let focus = |w: &wl::Win| Focus {
            window: w.identifier.clone(),
            app_id: w.app_id.clone(),
            title: w.title.clone(),
            workspace: w.workspace.clone(),
            maximized: w.maximized,
            fullscreen: w.fullscreen,
        };
        for w in new.iter().filter(|w| !old.iter().any(|o| o.identifier == w.identifier)) {
            self.adopt(w);
        }
        self.thumbs.lock().unwrap().retain(|win, _| new.iter().any(|w| &w.identifier == win));
        let mut h = self.h.lock().unwrap();
        for w in new {
            if old.iter().any(|o| o.identifier == w.identifier && o != w) {
                h.update(&focus(w));
            }
        }
        let was = old.iter().find(|w| w.active).map(|w| &w.identifier);
        let is = new.iter().find(|w| w.active);
        if was != is.map(|w| &w.identifier) {
            let done = h.focus(t, is.map(focus));
            drop(h);
            self.committed(done);
        }
        self.kick();
    }

    /// A new window: is it one we relaunched? Then it takes the entry's place, workspace and state.
    fn adopt(&self, w: &wl::Win) {
        let t = now();
        let mut launches = self.launches.lock().unwrap();
        launches.retain(|l| l.deadline > t);
        let Some(i) = launches.iter().position(|l| l.app_id == w.app_id) else { return };
        let l = launches.remove(i);
        let mut h = self.h.lock().unwrap();
        h.relaunched(l.entry, &w.identifier);
        let Some(e) = h.get(l.entry).cloned() else { return };
        drop(h);
        let wl = self.wl.clone();
        let id = w.identifier.clone();
        // From another thread: we are inside the Wayland dispatch here.
        std::thread::spawn(move || {
            if !e.workspace.is_empty() {
                let _ = wl.move_to(&id, &e.workspace);
            }
            if e.fullscreen {
                let _ = wl.act(&id, "fullscreen");
            } else if e.maximized {
                let _ = wl.act(&id, "maximize");
            }
            let _ = wl.act(&id, "activate");
        });
    }

    /// Bring an entry back: activate its window, or relaunch it.
    fn bring(&self, e: &Entry) -> Result<Value, String> {
        let windows = self.wl.windows.lock().unwrap().clone();
        match history::plan(e, |w, a| windows.iter().any(|x| x.identifier == w && x.app_id == a)) {
            Plan::Activate(id) => {
                let w = windows.iter().find(|w| w.identifier == id).unwrap();
                if e.maximized && !w.maximized && !w.fullscreen {
                    self.wl.act(&id, "maximize")?;
                }
                self.wl.act(&id, "activate")?;
                Ok(json!({"id": e.id, "activated": e.title}))
            }
            Plan::Launch { argv, cwd } => {
                let mut cmd = Command::new(&argv[0]);
                cmd.args(&argv[1..]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).process_group(0);
                if let Some(c) = cwd.as_ref().filter(|c| Path::new(c).is_dir()) {
                    cmd.current_dir(c);
                }
                let mut child = cmd.spawn().map_err(|err| format!("{}: {err}", argv[0]))?;
                std::thread::spawn(move || child.wait());
                self.launches.lock().unwrap().push(Launch { entry: e.id, app_id: e.app_id.clone(), deadline: now() + 20_000 });
                Ok(json!({"id": e.id, "launched": argv, "cwd": cwd}))
            }
            Plan::Cannot(why) => Err(why),
        }
    }

    fn call(&self, name: &str, p: &Map<String, Value>) -> Result<Value, String> {
        let int = |k: &str| p.get(k).and_then(Value::as_u64);
        let st = |k: &str| p.get(k).and_then(Value::as_str).unwrap_or_default();
        match name {
            "history_list" | "history_search" => {
                let h = self.h.lock().unwrap();
                let windows = self.wl.windows.lock().unwrap().clone();
                let is_open = |w: &str, a: &str| windows.iter().any(|x| x.identifier == w && x.app_id == a);
                let page = h.list(int("since").unwrap_or(0), st("app"), st("query"), int("before").unwrap_or(u64::MAX), int("limit").unwrap_or(50) as usize);
                // Moments and closed windows are worked out over the stretch of history the page
                // covers (from its oldest entry to the newest), not over all of it.
                let from = page.last().and_then(|e| h.entries.binary_search_by_key(&e.id, |x| x.id).ok());
                let before = int("before").unwrap_or(u64::MAX);
                let hi = h.entries.partition_point(|e| e.id < before);
                let tail = from.map_or(&h.entries[..0], |from| &h.entries[from..hi.max(from)]);
                let moments = history::moments(tail);
                let moment_of: HashMap<u64, u64> = moments.iter().flat_map(|m| m.entries.iter().map(|e| (*e, m.id))).collect();
                let closed: Vec<u64> = history::closed(tail, is_open).into_iter().map(|e| e.id).collect();
                let list: Vec<Value> = page
                    .into_iter()
                    .map(|e| {
                        let open = is_open(&e.window, &e.app_id);
                        let mut v = json!({"id": e.id, "time": e.time, "until": e.until, "app_id": e.app_id, "title": e.title,
                                           "workspace": e.workspace, "maximized": e.maximized, "open": open, "saved": e.saved,
                                           "category": history::category(&e.app_id), "moment": moment_of.get(&e.id)});
                        if e.thumb {
                            v["thumb"] = json!(thumb_file(e.id));
                        }
                        v
                    })
                    .collect();
                Ok(json!({"paused": h.paused, "entries": list, "closed": closed}))
            }
            "history_back" | "history_forward" => {
                let dir = if name == "history_back" { -1 } else { 1 };
                let e = self.h.lock().unwrap().step(now(), dir);
                match e {
                    Some(e) => self.bring(&e),
                    None => Err(format!("nothing to go {}", if dir < 0 { "back to" } else { "forward to" })),
                }
            }
            // A whole moment: each of its windows, the longest-used last so it ends up in front.
            "history_restore" if p.contains_key("moment") => {
                let m = int("moment").ok_or("moment?")?;
                let wins = history::moments(&self.h.lock().unwrap().entries).into_iter().find(|x| x.id == m).ok_or(format!("no moment {m}"))?.windows;
                let mut done = vec![];
                for id in wins.iter().rev() {
                    let e = self.h.lock().unwrap().get(*id).cloned();
                    if let Some(e) = e {
                        done.push(self.bring(&e).unwrap_or_else(|err| json!({"id": id, "error": err})));
                    }
                }
                Ok(json!({"moment": m, "restored": done}))
            }
            "history_restore" => {
                let id = int("id").ok_or("id?")?;
                let e = self.h.lock().unwrap().get(id).cloned().ok_or(format!("no entry {id}"))?;
                self.h.lock().unwrap().going_to(id);
                self.bring(&e)
            }
            "history_delete" if p.contains_key("from") || p.contains_key("to") => {
                let mut h = self.h.lock().unwrap();
                let ids = h.delete_range(int("from").unwrap_or(0), int("to").unwrap_or(u64::MAX));
                for id in &ids {
                    remove_thumb(*id);
                }
                drop(h);
                self.flush();
                Ok(json!({"deleted": ids}))
            }
            "history_delete" => {
                let id = int("id").ok_or("id?")?;
                let mut h = self.h.lock().unwrap();
                if !h.delete(id) {
                    return Err(format!("no entry {id}"));
                }
                remove_thumb(id);
                drop(h);
                self.flush();
                Ok(json!({"deleted": id}))
            }
            "history_state" => Ok(json!({"paused": self.h.lock().unwrap().paused})),
            // The daemon is the only writer of the `paused` file; everyone else calls this.
            "history_pause" | "history_resume" => {
                let mut h = self.h.lock().unwrap();
                let on = if name == "history_resume" { Some(false) } else { p.get("on").and_then(Value::as_bool) };
                if let Some(on) = on {
                    h.paused = on;
                    h.focus(now(), None);
                    let flag = state_dir().join("paused");
                    let _ = if on { std::fs::write(flag, "") } else { std::fs::remove_file(flag) };
                    drop(h);
                    self.flush();
                    return Ok(json!({"paused": on}));
                }
                Ok(json!({"paused": h.paused}))
            }
            _ => Err(format!("unknown tool {name}")),
        }
    }
}

fn load_deny() -> Vec<String> {
    let f = deny_file();
    if !f.exists() {
        let _ = std::fs::create_dir_all(f.parent().unwrap());
        let _ = std::fs::write(&f, history::DEFAULT_DENY);
    }
    history::parse_deny(&std::fs::read_to_string(&f).unwrap_or_else(|_| history::DEFAULT_DENY.into()))
}

fn serve() {
    let dir = state_dir();
    std::fs::create_dir_all(dir.join("thumbs")).expect("state dir");
    let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700));
    // Block the stop signals in every thread (they inherit this); one thread waits for them below.
    let stop = unsafe {
        let mut set: libc::sigset_t = std::mem::zeroed();
        libc::sigemptyset(&mut set);
        for sig in [libc::SIGTERM, libc::SIGINT, libc::SIGHUP] {
            libc::sigaddset(&mut set, sig);
        }
        libc::pthread_sigmask(libc::SIG_BLOCK, &set, std::ptr::null_mut());
        set
    };
    let (entries, store) = Store::load(&dir);
    let mut h = History::new(entries, MAX_ENTRIES);
    h.deny = load_deny();
    h.paused = dir.join("paused").exists();
    let d = Arc::new(Daemon { wl: Arc::new(wl::Shared::default()), h: Mutex::new(h), launches: Mutex::new(vec![]), store: Mutex::new(store), thumbs: Mutex::new(HashMap::new()), due: Mutex::new(vec![]), dirty_at: AtomicU64::new(0), wake: (Mutex::new(false), Condvar::new()) });
    {
        let d2 = d.clone();
        let wl = d.wl.clone();
        std::thread::spawn(move || {
            if let Err(e) = wl::run(wl, Box::new(move |old, new| d2.changed(old, new))) {
                eprintln!("iskra-history: wayland: {e}");
                std::process::exit(1);
            }
        });
    }
    d.prune();
    {
        let d = d.clone();
        std::thread::spawn(move || {
            let mut sig = 0;
            unsafe { libc::sigwait(&stop, &mut sig) };
            d.flush();
            std::process::exit(0);
        });
    }
    // The ticker: commits a focus once it has lasted a second, saves changes, reloads the deny
    // list when edited. It sleeps until the next of those is due, or until a window change wakes it,
    // so an idle desktop costs nothing.
    {
        let d = d.clone();
        std::thread::spawn(move || {
            let mtime = |f: PathBuf| std::fs::metadata(f).and_then(|m| m.modified()).ok();
            let mut seen = mtime(deny_file());
            let mut seen_conf = mtime(retention_file());
            let mut next_prune = now() + 86_400_000;
            loop {
                let t = now();
                let due = {
                    let h = d.h.lock().unwrap();
                    let mut due = h.next_commit();
                    if let Some(shot) = d.due.lock().unwrap().iter().map(|s| s.0).min() {
                        due = Some(due.map_or(shot, |c| c.min(shot)));
                    }
                    if h.dirty() {
                        let first = match d.dirty_at.load(Ordering::Relaxed) {
                            0 => {
                                d.dirty_at.store(t, Ordering::Relaxed);
                                t
                            }
                            first => first,
                        };
                        due = Some(due.map_or(first + SAVE_EVERY_MS, |c| c.min(first + SAVE_EVERY_MS)));
                    }
                    due
                };
                // Nothing else due: wait for the daily retention pass.
                let due = due.map_or(next_prune, |at| at.min(next_prune));
                let wait = Duration::from_millis(due.saturating_sub(t));
                let (mut woken, _) = d.wake.1.wait_timeout_while(d.wake.0.lock().unwrap(), wait, |woken| !*woken).unwrap();
                *woken = false;
                drop(woken);
                if mtime(deny_file()) != seen {
                    seen = mtime(deny_file());
                    d.h.lock().unwrap().deny = load_deny();
                }
                // The retention rules apply once a day, and at once when they are edited.
                if now() >= next_prune || mtime(retention_file()) != seen_conf {
                    seen_conf = mtime(retention_file());
                    next_prune = now() + 86_400_000;
                    d.prune();
                }
                let done = d.h.lock().unwrap().tick(now());
                d.committed(done);
                // Shots whose window kept focus until now.
                let t = now();
                let ready: Vec<u64> = {
                    let mut due = d.due.lock().unwrap();
                    let ready = due.iter().filter(|s| s.0 <= t).map(|s| s.1).collect();
                    due.retain(|s| s.0 > t);
                    ready
                };
                for id in ready {
                    let focused = {
                        let h = d.h.lock().unwrap();
                        h.get(id).is_some_and(|e| h.is_focused(&e.window))
                    };
                    if focused {
                        let d = d.clone();
                        std::thread::spawn(move || {
                            d.thumbnail(id, 0);
                            d.kick();
                        });
                    }
                }
                let first = d.dirty_at.load(Ordering::Relaxed);
                if first != 0 && now().saturating_sub(first) >= SAVE_EVERY_MS {
                    d.flush();
                }
            }
        });
    }
    let path = runtime().join("iskra-history.sock");
    let _ = std::fs::remove_file(&path);
    let l = UnixListener::bind(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
    for conn in l.incoming().flatten() {
        let d = d.clone();
        std::thread::spawn(move || {
            let Ok(mut out) = conn.try_clone() else { return };
            for line in BufReader::new(conn).lines() {
                let Ok(line) = line else { return };
                let req: Value = serde_json::from_str(&line).unwrap_or_default();
                let params = req["params"].as_object().cloned().unwrap_or_default();
                let reply = match d.call(req["tool"].as_str().unwrap_or_default(), &params) {
                    Ok(v) => json!({"ok": v}),
                    Err(e) => json!({"error": e}),
                };
                if out.write_all(format!("{reply}\n").as_bytes()).is_err() {
                    return;
                }
            }
        });
    }
}

/// One call to the daemon.
pub fn call(tool: &str, params: Value) -> Result<Value, String> {
    let mut conn =
        UnixStream::connect(runtime().join("iskra-history.sock")).map_err(|e| format!("iskra-history daemon: {e}"))?;
    conn.write_all(format!("{}\n", json!({"tool": tool, "params": params})).as_bytes()).map_err(|e| e.to_string())?;
    let mut line = String::new();
    BufReader::new(conn).read_line(&mut line).map_err(|e| e.to_string())?;
    let reply: Value = serde_json::from_str(&line).map_err(|e| e.to_string())?;
    match reply.get("error") {
        Some(e) => Err(e.as_str().unwrap_or("error").to_string()),
        None => Ok(reply["ok"].clone()),
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let tool = match args.first().map(String::as_str) {
        Some("daemon") => return serve(),
        Some("show") => return overlay::run(),
        // Hidden: a made-up history for tools/vm/history-bench.sh (stop the daemon first).
        Some("gen-test-data") => return gen::run(&args[1..]),
        Some("tools") => {
            let list: Vec<Value> = tools()
                .into_iter()
                .map(|(n, d, props, req)| json!({"name": n, "description": d, "input_schema": {"type": "object", "properties": props, "required": req}}))
                .collect();
            return println!("{}", serde_json::to_string_pretty(&list).unwrap());
        }
        Some("back") => "history_back".to_string(),
        Some("forward") => "history_forward".to_string(),
        Some("list") => "history_list".to_string(),
        // Super+Shift+T: the window closed last comes back.
        Some("reopen") => {
            let list = call("history_list", json!({"limit": 200})).unwrap_or(Value::Null);
            if let Some(id) = list["closed"][0].as_u64() {
                let _ = call("history_restore", json!({"id": id}));
            }
            return;
        }
        Some(t) if t.starts_with("history_") => t.to_string(),
        Some(t) => format!("history_{t}"),
        None => {
            eprintln!("usage: iskra-history daemon | show | back | forward | list | reopen | tools | <tool> [key=value ...]");
            std::process::exit(2);
        }
    };
    let mut params = Map::new();
    for kv in &args[1..] {
        let (k, v) = kv.split_once('=').unwrap_or((kv, "true"));
        let v = serde_json::from_str::<Value>(v).ok().filter(|v| !v.is_string()).unwrap_or_else(|| json!(v));
        params.insert(k.to_string(), v);
    }
    match call(&tool, Value::Object(params)) {
        Ok(v) => println!("{}", serde_json::to_string_pretty(&v).unwrap()),
        Err(e) => {
            eprintln!("iskra-history: {e}");
            std::process::exit(1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Paused: 100 focus changes add no entry, write no thumbnail and leave the log alone.
    #[test]
    fn paused_records_nothing() {
        let dir = std::env::temp_dir().join(format!("iskra-history-paused-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::env::set_var("XDG_STATE_HOME", &dir);
        std::fs::create_dir_all(state_dir().join("thumbs")).unwrap();
        std::fs::write(state_dir().join("paused"), "").unwrap();
        let (entries, store) = Store::load(&state_dir());
        let mut h = History::new(entries, MAX_ENTRIES);
        h.paused = state_dir().join("paused").exists();
        assert!(h.paused);
        let d = Arc::new(Daemon {
            wl: Arc::new(wl::Shared::default()),
            h: Mutex::new(h),
            launches: Mutex::new(vec![]),
            store: Mutex::new(store),
            thumbs: Mutex::new(HashMap::new()),
            due: Mutex::new(vec![]),
            dirty_at: AtomicU64::new(0),
            wake: (Mutex::new(false), Condvar::new()),
        });
        let win = |n: usize, active: bool| wl::Win { identifier: format!("w{n}"), app_id: "app.x".into(), title: format!("t{n}"), active, ..Default::default() };
        let mut old = vec![win(0, true), win(1, false)];
        for i in 0..100 {
            let new = vec![win(0, i % 2 == 1), win(1, i % 2 == 0)];
            d.changed(&old, &new);
            old = new;
        }
        d.h.lock().unwrap().tick(now() + 10_000);
        d.flush();
        assert!(d.h.lock().unwrap().entries.is_empty());
        assert_eq!(std::fs::read_dir(state_dir().join("thumbs")).unwrap().count(), 0);
        assert!(!state_dir().join("history.jsonl").exists(), "the log is untouched");
        assert!(d.due.lock().unwrap().is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
