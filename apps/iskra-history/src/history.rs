//! The history itself, free of Wayland and I/O so it can be tested: focus visits become entries
//! (flickers under FLICKER_MS don't), a Back/Forward cursor walks them, and `plan` decides how an
//! entry comes back (activate the open window, or relaunch with its saved state).

use serde::{Deserialize, Serialize};

/// Focus shorter than this is not an entry (alt-tab passing through, a dialog blinking).
pub const FLICKER_MS: u64 = 1000;

/// What we could find out about the process behind a window, to bring it back once it's closed.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct Saved {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pid: Option<u32>,
    /// The app's command line (from /proc, or the .desktop file's Exec when there's no pid).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub argv: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
    /// The open document or folder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// For terminals: what was running in the shell.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct Entry {
    pub id: u64,
    /// Milliseconds since the epoch: when this visit began, and when it was last seen focused.
    pub time: u64,
    pub until: u64,
    pub app_id: String,
    pub title: String,
    #[serde(default)]
    pub workspace: String,
    #[serde(default)]
    pub maximized: bool,
    #[serde(default)]
    pub fullscreen: bool,
    /// The compositor's identifier of the window (ext-foreign-toplevel), while it may be open.
    #[serde(default)]
    pub window: String,
    #[serde(default)]
    pub saved: Saved,
    #[serde(default)]
    pub thumb: bool,
}

impl Entry {
    fn key(&self) -> String {
        if self.window.is_empty() { format!("#{}", self.id) } else { self.window.clone() }
    }
}

/// The focused window, as the daemon sees it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Focus {
    pub window: String,
    pub app_id: String,
    pub title: String,
    pub workspace: String,
    pub maximized: bool,
    pub fullscreen: bool,
}

#[derive(Debug, PartialEq)]
pub enum Plan {
    Activate(String),
    Launch { argv: Vec<String>, cwd: Option<String> },
    Cannot(String),
}

pub struct History {
    pub entries: Vec<Entry>,
    pub paused: bool,
    pub deny: Vec<String>,
    pub max: usize,
    next: u64,
    pending: Option<(Focus, u64)>,
    /// Where Back/Forward stand; None is "now" (the newest entry).
    cursor: Option<usize>,
    /// The window a Back/Forward/restore is bringing up: its focus moves the cursor, not the history.
    expect: Option<String>,
    /// The window that has focus now, recorded or not.
    focused: String,
}

pub const DEFAULT_DENY: &str = "# Windows Iskra History never records: one pattern per line, matched (ignoring case)\n\
# against the app id or the window title.\nkeepassxc\nbitwarden\n1password\nseahorse\nsecrets\nIncognito\nPrivate Browsing\nInPrivate\n";

impl History {
    pub fn new(entries: Vec<Entry>, max: usize) -> Self {
        let next = entries.iter().map(|e| e.id).max().unwrap_or(0) + 1;
        History { entries, paused: false, deny: parse_deny(DEFAULT_DENY), max, next, pending: None, cursor: None, expect: None, focused: String::new() }
    }

    pub fn denied(&self, app_id: &str, title: &str) -> bool {
        let (a, t) = (app_id.to_lowercase(), title.to_lowercase());
        app_id.starts_with("iskra-") || self.deny.iter().any(|d| a.contains(d) || t.contains(d))
    }

    /// Focus moved (None: nothing, or something we don't record, has it). Returns the ids of
    /// entries this committed or evicted: (committed, evicted).
    pub fn focus(&mut self, now: u64, f: Option<Focus>) -> (Option<u64>, Vec<u64>) {
        let done = self.tick(now);
        self.pending = None;
        let focused = std::mem::take(&mut self.focused);
        if let Some(e) = self.entries.last_mut().filter(|e| e.window == focused) {
            e.until = now;
        }
        let Some(f) = f else { return done };
        self.focused = f.window.clone();
        if self.paused || self.denied(&f.app_id, &f.title) {
            return done;
        }
        if self.expect.as_deref() == Some(f.window.as_str()) {
            self.expect = None;
            if let Some(e) = self.cursor.and_then(|c| self.entries.get_mut(c)) {
                e.title = f.title;
            }
            return done;
        }
        self.expect = None;
        self.cursor = None;
        match self.entries.last_mut() {
            // Back to where we were after a flicker: the same visit goes on.
            Some(e) if e.window == f.window => {
                e.until = now;
                e.title = f.title;
                return (done.0.or(Some(e.id)), done.1);
            }
            _ => self.pending = Some((f, now)),
        }
        done
    }

    /// Commits the pending focus once it has lasted FLICKER_MS.
    pub fn tick(&mut self, now: u64) -> (Option<u64>, Vec<u64>) {
        let Some((f, since)) = self.pending.take_if(|(_, since)| now.saturating_sub(*since) >= FLICKER_MS) else {
            return (None, vec![]);
        };
        if let Some(e) = self.entries.last_mut().filter(|e| e.window == f.window) {
            e.until = now;
            e.title = f.title;
            return (Some(e.id), vec![]);
        }
        let id = self.next;
        self.next += 1;
        self.entries.push(Entry {
            id,
            time: since,
            until: now,
            app_id: f.app_id,
            title: f.title,
            workspace: f.workspace,
            maximized: f.maximized,
            fullscreen: f.fullscreen,
            window: f.window,
            ..Default::default()
        });
        let excess = self.entries.len().saturating_sub(self.max);
        let evicted = self.entries.drain(..excess).map(|e| e.id).collect();
        (Some(id), evicted)
    }

    /// A window's title or state changed: the newest entry for it follows.
    pub fn update(&mut self, f: &Focus) {
        if let Some((p, _)) = self.pending.as_mut().filter(|(p, _)| p.window == f.window) {
            *p = f.clone();
        }
        let denied = self.denied(&f.app_id, &f.title);
        if let Some(e) = self.entries.iter_mut().rev().find(|e| e.window == f.window) {
            if !denied {
                e.title = f.title.clone();
            }
            e.workspace = f.workspace.clone();
            e.maximized = f.maximized;
            e.fullscreen = f.fullscreen;
        }
    }

    pub fn get(&self, id: u64) -> Option<&Entry> {
        self.entries.iter().find(|e| e.id == id)
    }

    pub fn get_mut(&mut self, id: u64) -> Option<&mut Entry> {
        self.entries.iter_mut().find(|e| e.id == id)
    }

    pub fn delete(&mut self, id: u64) -> bool {
        let Some(i) = self.entries.iter().position(|e| e.id == id) else { return false };
        self.entries.remove(i);
        self.cursor = match self.cursor {
            Some(c) if c > i => Some(c - 1),
            Some(c) if c == i => None,
            c => c,
        };
        true
    }

    /// Back (-1) or Forward (+1): the next entry that is a different window from where we stand.
    pub fn step(&mut self, now: u64, dir: isize) -> Option<Entry> {
        self.tick(now);
        let len = self.entries.len();
        let here = self.cursor.unwrap_or(len.checked_sub(1)?);
        let key = self.entries[here].key();
        let mut i = here as isize;
        loop {
            i += dir;
            if i < 0 || i >= len as isize {
                return None;
            }
            if self.entries[i as usize].key() != key {
                break;
            }
        }
        self.cursor = Some(i as usize);
        self.pending = None;
        let e = self.entries[i as usize].clone();
        self.expect = Some(e.window.clone());
        Some(e)
    }

    /// A restore (from the timeline or an agent) is about to bring up this entry.
    pub fn going_to(&mut self, id: u64) {
        self.cursor = self.entries.iter().position(|e| e.id == id);
        self.expect = self.get(id).map(|e| e.window.clone());
    }

    /// A relaunched entry got its new window.
    pub fn relaunched(&mut self, id: u64, window: &str) {
        if let Some(e) = self.get_mut(id) {
            e.window = window.to_string();
        }
        if self.cursor.is_some_and(|c| self.entries[c].id == id) {
            self.expect = Some(window.to_string());
        }
    }

    /// Newest first, filtered: since (ms), app (substring of app_id), query (title or app).
    pub fn list(&self, since: u64, app: &str, query: &str) -> Vec<&Entry> {
        let (app, q) = (app.to_lowercase(), query.to_lowercase());
        self.entries
            .iter()
            .rev()
            .filter(|e| e.until >= since)
            .filter(|e| e.app_id.to_lowercase().contains(&app))
            .filter(|e| q.is_empty() || e.title.to_lowercase().contains(&q) || e.app_id.to_lowercase().contains(&q))
            .collect()
    }
}

pub fn parse_deny(text: &str) -> Vec<String> {
    text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')).map(str::to_lowercase).collect()
}

/// What kind of app this is, from its app id (COSMIC's are reverse-DNS, e.g. com.system76.CosmicTerm).
pub fn kind(app_id: &str) -> &'static str {
    let a = app_id.to_lowercase().replace(['-', '_'], "");
    if a.contains("cosmicterm") || a.ends_with("terminal") || a.contains("alacritty") || a.contains("foot") || a.contains("kitty") {
        "terminal"
    } else if a.contains("cosmicedit") || a.contains("texteditor") {
        "editor"
    } else if a.contains("cosmicfiles") || a.contains("nautilus") || a.contains("thunar") {
        "files"
    } else if a.contains("chromium") || a.contains("chrome") || a.contains("firefox") || a.contains("brave") {
        "browser"
    } else {
        "app"
    }
}

/// How to bring an entry back. `open(window, app_id)` says whether that window is still open.
pub fn plan(e: &Entry, open: impl Fn(&str, &str) -> bool) -> Plan {
    if !e.window.is_empty() && open(&e.window, &e.app_id) {
        return Plan::Activate(e.window.clone());
    }
    let s = &e.saved;
    let exe = s.argv.first().cloned().or_else(|| {
        Some(match kind(&e.app_id) {
            "terminal" => "cosmic-term",
            "editor" => "cosmic-edit",
            "files" => "cosmic-files",
            "browser" if e.app_id.contains("chromium") => "chromium",
            _ => return None,
        }.to_string())
    });
    let Some(exe) = exe else { return Plan::Cannot(format!("nothing known to start {}", e.app_id)) };
    let argv = match (kind(&e.app_id), &s.file, &s.url) {
        ("terminal", ..) => vec![exe],
        ("editor" | "files", Some(f), _) => vec![exe, f.clone()],
        ("browser", _, Some(u)) => vec![exe, "--new-window".into(), u.clone()],
        ("browser", ..) => vec![exe, "--new-window".into()],
        _ if !s.argv.is_empty() => s.argv.clone(),
        _ => vec![exe],
    };
    Plan::Launch { argv, cwd: s.cwd.clone() }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn f(w: &str) -> Option<Focus> {
        Some(Focus { window: w.into(), app_id: format!("app.{w}"), title: format!("title {w}"), ..Default::default() })
    }

    fn windows(h: &History) -> Vec<&str> {
        h.entries.iter().map(|e| e.window.as_str()).collect()
    }

    #[test]
    fn flickers_collapse() {
        let mut h = History::new(vec![], 100);
        h.focus(0, f("a"));
        h.focus(5_000, f("b"));
        h.focus(5_300, f("c")); // b was a flicker
        h.focus(5_600, f("a")); // so was c; a goes on... but a's visit was committed, b/c never were
        h.tick(9_000);
        assert_eq!(windows(&h), ["a"]);
        h.focus(10_000, f("b"));
        h.tick(11_500);
        assert_eq!(windows(&h), ["a", "b"]);
    }

    #[test]
    fn deny_list() {
        let mut h = History::new(vec![], 100);
        let mut x = f("k").unwrap();
        x.app_id = "org.keepassxc.KeePassXC".into();
        h.focus(0, Some(x));
        let mut y = f("c").unwrap();
        y.title = "New Tab - Chromium (Incognito)".into();
        h.focus(2_000, Some(y));
        h.tick(4_000);
        assert!(h.entries.is_empty());
    }

    #[test]
    fn back_and_forward() {
        let mut h = History::new(vec![], 100);
        for (i, w) in ["a", "b", "c"].iter().enumerate() {
            h.focus(i as u64 * 2_000, f(w));
        }
        h.tick(10_000);
        assert_eq!(h.step(10_000, -1).unwrap().window, "b");
        h.focus(10_100, f("b")); // our own activation: not a new entry
        assert_eq!(h.step(10_200, -1).unwrap().window, "a");
        assert!(h.step(10_300, -1).is_none());
        assert_eq!(h.step(10_400, 1).unwrap().window, "b");
        assert_eq!(h.step(10_500, 1).unwrap().window, "c");
        assert!(h.step(10_600, 1).is_none());
        assert_eq!(windows(&h), ["a", "b", "c"]);
        // The user goes somewhere themselves: a new entry, and we stand at "now" again.
        h.step(11_000, -1);
        h.focus(11_100, f("d"));
        h.tick(13_000);
        assert_eq!(windows(&h), ["a", "b", "c", "d"]);
        assert_eq!(h.step(13_000, -1).unwrap().window, "c");
    }

    #[test]
    fn bounded_and_delete() {
        let mut h = History::new(vec![], 2);
        let mut evicted = vec![];
        for (i, w) in ["a", "b", "c"].iter().enumerate() {
            evicted.extend(h.focus(i as u64 * 2_000, f(w)).1);
        }
        evicted.extend(h.tick(10_000).1);
        assert_eq!(windows(&h), ["b", "c"]);
        assert_eq!(evicted, [1]);
        assert!(h.delete(2));
        assert_eq!(windows(&h), ["c"]);
    }

    #[test]
    fn restore_plans() {
        let mut e = Entry { window: "w1".into(), app_id: "com.system76.CosmicEdit".into(), ..Default::default() };
        e.saved.file = Some("/home/iskra/notes.txt".into());
        assert_eq!(plan(&e, |w, _| w == "w1"), Plan::Activate("w1".into()));
        assert_eq!(plan(&e, |_, _| false), Plan::Launch { argv: vec!["cosmic-edit".into(), "/home/iskra/notes.txt".into()], cwd: None });
        e.app_id = "com.system76.CosmicTerm".into();
        e.saved = Saved { argv: vec!["/usr/bin/cosmic-term".into()], cwd: Some("/tmp".into()), ..Default::default() };
        assert_eq!(plan(&e, |_, _| false), Plan::Launch { argv: vec!["/usr/bin/cosmic-term".into()], cwd: Some("/tmp".into()) });
        e.app_id = "chromium".into();
        e.saved = Saved { url: Some("https://example.org/".into()), ..Default::default() };
        assert_eq!(plan(&e, |_, _| false), Plan::Launch { argv: vec!["chromium".into(), "--new-window".into(), "https://example.org/".into()], cwd: None });
        e.app_id = "org.unknown.App".into();
        e.saved = Saved::default();
        assert!(matches!(plan(&e, |_, _| false), Plan::Cannot(_)));
    }
}
