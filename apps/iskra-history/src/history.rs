//! The history itself, free of Wayland and I/O so it can be tested: focus visits become entries
//! (flickers under FLICKER_MS don't), a Back/Forward cursor walks them, and `plan` decides how an
//! entry comes back (activate the open window, or relaunch with its saved state).

use std::collections::{BTreeSet, HashSet};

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
    pub fn key(&self) -> String {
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
    /// Entries changed, and ids removed, since the last `take_changes` (what the store must write).
    touched: BTreeSet<u64>,
    gone: Vec<u64>,
}

/// How long and how much History keeps (~/.config/iskra/history.toml); 0 is no limit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Retention {
    pub days: u64,
    pub max_mb: u64,
}

impl Default for Retention {
    fn default() -> Self {
        Retention { days: 90, max_mb: 500 }
    }
}

pub const DEFAULT_RETENTION: &str = "# How much Iskra History keeps. Older entries, and the oldest ones once the\n\
# thumbnails and log together pass max_mb, are forgotten. 0 means no limit.\ndays = 90\nmax_mb = 500\n";

impl Retention {
    /// `key = number` lines; anything else is ignored.
    pub fn parse(text: &str) -> Retention {
        let mut r = Retention::default();
        for line in text.lines() {
            let Some((k, v)) = line.split_once('=') else { continue };
            let Ok(v) = v.trim().parse::<u64>() else { continue };
            match k.trim() {
                "days" => r.days = v,
                "max_mb" => r.max_mb = v,
                _ => {}
            }
        }
        r
    }
}

pub const DEFAULT_DENY: &str = "# Windows Iskra History never records: one pattern per line, matched (ignoring case)\n\
# against the app id or the window title.\nkeepassxc\nbitwarden\n1password\nseahorse\nsecrets\nIncognito\nPrivate Browsing\nInPrivate\n";

impl History {
    pub fn new(entries: Vec<Entry>, max: usize) -> Self {
        let next = entries.iter().map(|e| e.id).max().unwrap_or(0) + 1;
        History { entries, paused: false, deny: parse_deny(DEFAULT_DENY), max, next, pending: None, cursor: None, expect: None, focused: String::new(), touched: BTreeSet::new(), gone: vec![] }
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
            let id = e.id;
            self.touched.insert(id);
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
                let id = e.id;
                self.touched.insert(id);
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
                self.touched.insert(e.id);
                return (done.0.or(Some(e.id)), done.1);
            }
            _ => self.pending = Some((f, now)),
        }
        done
    }

    /// When the pending focus will have lasted FLICKER_MS (ms since the epoch), if there is one.
    pub fn next_commit(&self) -> Option<u64> {
        self.pending.as_ref().map(|(_, since)| since + FLICKER_MS)
    }

    /// Commits the pending focus once it has lasted FLICKER_MS.
    pub fn tick(&mut self, now: u64) -> (Option<u64>, Vec<u64>) {
        let Some((f, since)) = self.pending.take_if(|(_, since)| now.saturating_sub(*since) >= FLICKER_MS) else {
            return (None, vec![]);
        };
        if let Some(e) = self.entries.last_mut().filter(|e| e.window == f.window) {
            e.until = now;
            e.title = f.title;
            self.touched.insert(e.id);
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
        self.touched.insert(id);
        let excess = self.entries.len().saturating_sub(self.max);
        (Some(id), self.drain_front(excess))
    }

    /// Forgets the `n` oldest entries; returns their ids.
    fn drain_front(&mut self, n: usize) -> Vec<u64> {
        let ids: Vec<u64> = self.entries.drain(..n).map(|e| e.id).collect();
        for id in &ids {
            self.touched.remove(id);
        }
        self.gone.extend(&ids);
        self.cursor = self.cursor.and_then(|c| c.checked_sub(n));
        ids
    }

    /// Drops what the retention rules no longer keep: entries last seen more than `days` ago, then
    /// the oldest until the thumbnails (`size_of(id)` bytes each) and `fixed` bytes of log fit in
    /// `max_mb`. Returns the ids dropped, for their thumbnails.
    pub fn prune(&mut self, now: u64, r: &Retention, fixed: u64, size_of: impl Fn(u64) -> u64) -> Vec<u64> {
        let mut n = 0;
        if r.days > 0 {
            let cutoff = now.saturating_sub(r.days * 86_400_000);
            n = self.entries.iter().take_while(|e| e.until < cutoff).count();
        }
        if r.max_mb > 0 {
            let cap = r.max_mb * 1_000_000;
            let mut total = fixed + self.entries[n..].iter().map(|e| size_of(e.id)).sum::<u64>();
            while total > cap && n < self.entries.len() {
                total -= size_of(self.entries[n].id);
                n += 1;
            }
        }
        self.drain_front(n)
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
            self.touched.insert(e.id);
        }
    }

    /// Entries are in id order, so this is a binary search.
    pub fn get(&self, id: u64) -> Option<&Entry> {
        self.entries.binary_search_by_key(&id, |e| e.id).ok().map(|i| &self.entries[i])
    }

    /// For a change: the entry counts as changed (the store writes it).
    pub fn get_mut(&mut self, id: u64) -> Option<&mut Entry> {
        let i = self.entries.binary_search_by_key(&id, |e| e.id).ok()?;
        self.touched.insert(id);
        Some(&mut self.entries[i])
    }

    /// Does this window have focus now?
    pub fn is_focused(&self, window: &str) -> bool {
        self.focused == window
    }

    pub fn dirty(&self) -> bool {
        !self.touched.is_empty() || !self.gone.is_empty()
    }

    /// The entries changed and the ids removed since the last call.
    pub fn take_changes(&mut self) -> (Vec<Entry>, Vec<u64>) {
        let touched = std::mem::take(&mut self.touched);
        let changed = touched.iter().filter_map(|id| self.get(*id).cloned()).collect();
        (changed, std::mem::take(&mut self.gone))
    }

    /// Removes the entries seen between `from` and `to` (ms); returns their ids.
    pub fn delete_range(&mut self, from: u64, to: u64) -> Vec<u64> {
        let ids: Vec<u64> = self.entries.iter().filter(|e| e.until >= from && e.time <= to).map(|e| e.id).collect();
        for id in &ids {
            self.delete(*id);
        }
        ids
    }

    pub fn delete(&mut self, id: u64) -> bool {
        let Some(i) = self.entries.iter().position(|e| e.id == id) else { return false };
        self.entries.remove(i);
        self.touched.remove(&id);
        self.gone.push(id);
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

    /// Newest first, filtered: since (ms), app (substring of app_id), query (title or app); only
    /// entries before id `before`, at most `limit`. Stops reading as soon as it has them.
    pub fn list(&self, since: u64, app: &str, query: &str, before: u64, limit: usize) -> Vec<&Entry> {
        let (app, q) = (app.to_lowercase(), query.to_lowercase());
        self.entries
            .iter()
            .rev()
            .filter(|e| e.id < before && e.until >= since)
            .filter(|e| app.is_empty() || e.app_id.to_lowercase().contains(&app))
            .filter(|e| q.is_empty() || e.title.to_lowercase().contains(&q) || e.app_id.to_lowercase().contains(&q))
            .take(limit)
            .collect()
    }
}

/// The window's subject from its title: "notes.txt — COSMIC Text Editor" -> "notes.txt"; a
/// leading "*"/"●" (unsaved) goes.
pub fn title_name(title: &str) -> &str {
    let t = [" — ", " – ", " - "].iter().filter_map(|sep| title.split_once(sep).map(|(a, _)| a)).next().unwrap_or(title);
    t.trim_start_matches(['*', '●', ' ']).trim()
}

/// The timeline's colour for an app: writing, research or media.
pub fn category(app_id: &str) -> &'static str {
    match kind(app_id) {
        "editor" | "writer" | "terminal" => "writing",
        "player" | "photos" => "media",
        _ => "research",
    }
}

/// Entries of one category in a row, with gaps under this, are one moment.
pub const MOMENT_GAP_MS: u64 = 10 * 60_000;

/// A stretch of one kind of work: what the timeline shows as one span.
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Moment {
    /// Its first entry's id.
    pub id: u64,
    pub start: u64,
    pub end: u64,
    pub category: &'static str,
    /// "Writing notes.txt", from the window it spent the most time in.
    pub label: String,
    /// All its entries, in time order.
    pub entries: Vec<u64>,
    /// One entry per window (its newest), the longest-used window first.
    pub windows: Vec<u64>,
}

fn verb(app_id: &str) -> &'static str {
    match kind(app_id) {
        "terminal" => "Working in",
        "editor" | "writer" => "Writing",
        "browser" | "pdf" => "Reading",
        "files" => "Browsing",
        "player" => "Watching",
        "photos" => "Looking at",
        _ => "Using",
    }
}

/// The moments of these entries (in time order).
pub fn moments(entries: &[Entry]) -> Vec<Moment> {
    let mut groups: Vec<Vec<&Entry>> = vec![];
    for e in entries {
        match groups.last_mut() {
            Some(g) if category(&g[0].app_id) == category(&e.app_id) && e.time.saturating_sub(g.last().unwrap().until) < MOMENT_GAP_MS => g.push(e),
            _ => groups.push(vec![e]),
        }
    }
    groups
        .into_iter()
        .map(|g| {
            // Time per window, longest first; each window stands for its newest entry.
            let mut per: Vec<(String, u64, &Entry)> = vec![];
            for e in &g {
                let used = e.until.saturating_sub(e.time);
                match per.iter_mut().find(|(k, ..)| *k == e.key()) {
                    Some(w) => {
                        w.1 += used;
                        w.2 = e;
                    }
                    None => per.push((e.key(), used, e)),
                }
            }
            per.sort_by(|a, b| b.1.cmp(&a.1));
            let main = per[0].2;
            let subject = title_name(&main.title);
            let subject = if subject.is_empty() { main.app_id.rsplit('.').next().unwrap_or("") } else { subject };
            Moment {
                id: g[0].id,
                start: g[0].time,
                end: g.iter().map(|e| e.until).max().unwrap_or(g[0].until),
                category: category(&g[0].app_id),
                label: format!("{} {subject}", verb(&main.app_id)),
                entries: g.iter().map(|e| e.id).collect(),
                windows: per.iter().map(|w| w.2.id).collect(),
            }
        })
        .collect()
}

/// Closed windows, newest first, one per app and title. `open(window, app_id)` as for `plan`.
pub fn closed(entries: &[Entry], open: impl Fn(&str, &str) -> bool) -> Vec<&Entry> {
    // The (app, title) pairs that have a window open now: not "closed".
    let live: HashSet<(&str, &str)> =
        entries.iter().filter(|e| !e.window.is_empty() && open(&e.window, &e.app_id)).map(|e| (e.app_id.as_str(), e.title.as_str())).collect();
    let mut seen: HashSet<(&str, &str)> = HashSet::new();
    let mut out: Vec<&Entry> = vec![];
    for e in entries.iter().rev() {
        let key = (e.app_id.as_str(), e.title.as_str());
        let gone = e.window.is_empty() || !open(&e.window, &e.app_id);
        if gone && !live.contains(&key) && seen.insert(key) {
            out.push(e);
        }
    }
    out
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
    } else if a.contains("writer") || a.contains("libreoffice") {
        "writer"
    } else if a.contains("pdf") || a.contains("evince") || a.contains("papers") {
        "pdf"
    } else if a.contains("player") || a.contains("mpv") || a.contains("vlc") || a.contains("music") || a.contains("video") {
        "player"
    } else if a.contains("photos") || a.contains("image") || a.contains("loupe") {
        "photos"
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
        ("editor" | "files" | "writer" | "pdf" | "photos" | "player", Some(f), _) => vec![exe, f.clone()],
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
    fn retention_keeps_days_and_size() {
        let day = 86_400_000;
        let now = 200 * day;
        let es: Vec<Entry> = (1..=100).map(|i| at(i, "a", "t", (i + 100) * day, (i + 100) * day + 1000)).collect(); // days 101..200
        let thumb = |_| 10_000_000; // 10 MB each
        let mut h = History::new(es.clone(), 1000);
        // 90 days: entries seen from day 110 on survive (10..=100).
        assert_eq!(h.prune(now, &Retention { days: 90, max_mb: 0 }, 0, thumb).len(), 9);
        assert_eq!(h.entries.len(), 91);
        // 500 MB with 1 MB of log: 49 thumbnails fit, the oldest 42 go.
        assert_eq!(h.prune(now, &Retention { days: 0, max_mb: 500 }, 1_000_000, thumb).len(), 42);
        assert_eq!((h.entries.len(), h.entries[0].id), (49, 52));
        // Everything under both limits stays; the dropped ids are for the store.
        assert!(h.prune(now, &Retention::default(), 0, |_| 1).is_empty());
        let (_, gone) = h.take_changes();
        assert_eq!(gone.len(), 51);
        // No limits at all keeps everything.
        let mut all = History::new(es, 1000);
        assert!(all.prune(now, &Retention { days: 0, max_mb: 0 }, 0, thumb).is_empty());
        assert_eq!(Retention::parse("# c\ndays = 7\nmax_mb=20\nbogus\n"), Retention { days: 7, max_mb: 20 });
        assert_eq!(Retention::parse(DEFAULT_RETENTION), Retention::default());
    }

    #[test]
    fn changes_are_tracked_for_the_store() {
        let mut h = History::new(vec![], 2);
        assert!(!h.dirty());
        h.focus(0, f("a"));
        h.focus(2_000, f("b"));
        h.tick(4_000);
        let (changed, gone) = h.take_changes();
        assert_eq!(changed.iter().map(|e| e.window.as_str()).collect::<Vec<_>>(), ["a", "b"]);
        assert!(gone.is_empty() && !h.dirty());
        // Nothing happens: nothing to write.
        h.tick(9_000);
        assert!(!h.dirty());
        // A title change touches one entry; a third entry evicts the first and deletes show up.
        let mut x = Focus { window: "b".into(), app_id: "app.b".into(), title: "new".into(), ..Default::default() };
        h.update(&x);
        assert_eq!(h.take_changes().0.iter().map(|e| e.title.as_str()).collect::<Vec<_>>(), ["new"]);
        x.window = "c".into();
        h.focus(10_000, Some(x));
        h.tick(12_000);
        let (changed, gone) = h.take_changes();
        assert_eq!(gone, [1]);
        assert!(changed.iter().all(|e| e.id != 1));
        assert!(h.delete(2));
        assert_eq!(h.take_changes(), (vec![], vec![2]));
    }

    fn at(id: u64, app: &str, title: &str, time: u64, until: u64) -> Entry {
        Entry { id, app_id: app.into(), title: title.into(), time, until, window: format!("w{id}"), ..Default::default() }
    }

    #[test]
    fn moments_group_work() {
        let m = 60_000;
        let es = [
            at(1, "org.iskra.Writer", "Raport.docx — Iskra Writer", 0, 30 * m),
            at(2, "com.system76.CosmicTerm", "~/iskra — COSMIC Terminal", 30 * m, 32 * m),
            at(3, "chromium", "NLnet call - Chromium", 33 * m, 50 * m), // research begins
            at(4, "chromium", "PARP - Chromium", 50 * m, 55 * m),
            at(5, "org.iskra.Writer", "Raport.docx — Iskra Writer", 80 * m, 90 * m), // writing again
        ];
        let ms = moments(&es);
        assert_eq!(ms.iter().map(|m| (m.category, m.entries.len())).collect::<Vec<_>>(),
                   [("writing", 2), ("research", 2), ("writing", 1)]);
        assert_eq!(ms[0].label, "Writing Raport.docx");
        assert_eq!(ms[0].windows, [1, 2]);
        assert_eq!((ms[1].start, ms[1].end), (33 * m, 55 * m));
        assert_eq!(ms[1].label, "Reading NLnet call");
    }

    #[test]
    fn list_pages_newest_first() {
        let es: Vec<Entry> = (1..=10).map(|i| at(i, if i % 2 == 0 { "even" } else { "odd" }, &format!("t{i}"), i * 10, i * 10 + 5)).collect();
        let h = History::new(es, 100);
        let ids = |v: Vec<&Entry>| v.iter().map(|e| e.id).collect::<Vec<_>>();
        assert_eq!(ids(h.list(0, "", "", u64::MAX, 3)), [10, 9, 8]);
        assert_eq!(ids(h.list(0, "", "", 8, 3)), [7, 6, 5]);
        assert_eq!(ids(h.list(0, "even", "", u64::MAX, 100)), [10, 8, 6, 4, 2]);
        assert_eq!(ids(h.list(0, "", "T3", u64::MAX, 100)), [3]);
        assert_eq!(ids(h.list(80, "", "", u64::MAX, 100)), [10, 9, 8]);
    }

    #[test]
    fn closed_and_ranges() {
        let es = vec![at(1, "a", "A", 0, 10), at(2, "b", "B", 20, 30), at(3, "a", "A", 40, 50), at(4, "c", "C", 60, 70)];
        // w4 is open; A is closed (twice, listed once); B is closed.
        let c = closed(&es, |w, _| w == "w4");
        assert_eq!(c.iter().map(|e| e.id).collect::<Vec<_>>(), [3, 2]);
        let mut h = History::new(es, 100);
        assert_eq!(h.delete_range(15, 45), [2, 3]);
        assert_eq!(windows(&h), ["w1", "w4"]);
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
