//! The launcher's search, as KDE's KRunner does it (written here, no KDE code): one query, results
//! from several sources ("runners"), best first. Shared with iskra-agent (`search` tool), which
//! includes this file, so it uses only std.

/// Where a result comes from; the launcher groups the rows by it, in this order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Source {
    Calculator,
    App,
    Window,
    Action,
    Setting,
    File,
    Command,
    Web,
    Ai,
}

impl Source {
    pub fn label(self) -> &'static str {
        match self {
            Source::Calculator => "Calculator",
            Source::App => "Applications",
            Source::Window => "Windows",
            Source::Action => "System",
            Source::Setting => "Settings",
            Source::File => "Files",
            Source::Command => "Command",
            Source::Web => "Web",
            Source::Ai => "AI",
        }
    }
}

/// What choosing a result does.
#[derive(Debug, Clone, PartialEq)]
pub enum Run {
    /// Start a command line (an app's Exec).
    Launch(String),
    /// Focus a window.
    Activate(u64),
    /// Open a URL, file or folder in its app.
    Open(String),
    /// Run through `sh -c`.
    Shell(String),
    /// Put text on the clipboard (a calculator's answer).
    Copy(String),
    /// logout, reboot, poweroff or screenshot.
    Session(&'static str),
    /// Send the query to the AI chat.
    Ask(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Hit {
    pub source: Source,
    pub title: String,
    pub subtitle: String,
    pub run: Run,
    /// Higher is better; only for ordering within a source.
    pub score: i32,
}

pub struct App<'a> {
    pub name: &'a str,
    pub exec: &'a str,
    pub keywords: &'a str,
}

pub struct Window<'a> {
    pub id: u64,
    pub app: &'a str,
    pub title: &'a str,
}

/// An action's or setting's search words, English and Polish: one of them, or for a query of
/// several words a phrase of them ("zrzut ekranu").
fn word_score(q: &str, words: &str) -> Option<i32> {
    let one = words.split(' ').filter_map(|w| score(q, w)).max().map(|s| s - 10);
    one.or_else(|| (q.contains(' ') && words.contains(q)).then_some(50))
}

/// How well `q` (lower case) matches `text`: a prefix best, then a word start, then anywhere,
/// then its letters in order (fuzzy). None: no match.
pub fn score(q: &str, text: &str) -> Option<i32> {
    let t = text.to_lowercase();
    if q.is_empty() {
        return None;
    }
    if t.starts_with(q) {
        return Some(100 - t.len().min(50) as i32);
    }
    if let Some(at) = t.find(q) {
        let word = t[..at].ends_with([' ', '-', '_', '.', '/']);
        return Some(if word { 80 } else { 60 } - at.min(30) as i32);
    }
    let mut chars = t.chars();
    q.chars().filter(|c| !c.is_whitespace()).all(|c| chars.any(|x| x == c)).then_some(20 - t.len().min(19) as i32)
}

pub const ACTIONS: [(&str, &str, &str); 5] = [
    ("Lock", "lock screen zablokuj blokada ekran", "lock"),
    ("Log out", "log out sign out logout wyloguj wylogowanie", "logout"),
    ("Restart", "restart reboot uruchom ponownie restartuj zrestartuj", "reboot"),
    ("Shut down", "shut down power off poweroff turn off wyłącz wylacz zamknij komputer", "poweroff"),
    ("Take a screenshot", "screenshot print screen capture zrzut ekranu zdjęcie", "screenshot"),
];

/// Settings pages, with words people search for: Iskra Settings' own, COSMIC Settings' for the rest.
pub const SETTINGS: [(&str, &str, &str); 16] = [
    ("Wi-Fi", "wifi wireless network internet bezprzewodowa sieć", "cosmic-settings wifi"),
    ("Network", "network ethernet vpn internet sieć siec", "cosmic-settings network"),
    ("Bluetooth", "bluetooth headphones słuchawki", "cosmic-settings bluetooth"),
    ("Sound", "sound audio volume speaker microphone dźwięk dzwiek głośność głośnik mikrofon", "cosmic-settings sound"),
    ("Displays", "display screen monitor resolution scale ekrany monitor rozdzielczość skala", "cosmic-settings displays"),
    ("Appearance", "appearance theme dark light colour color accent wygląd motyw ciemny jasny kolor", "iskra-settings appearance"),
    ("Wallpaper", "wallpaper background tapeta tło", "cosmic-settings wallpaper"),
    ("Keyboard", "keyboard layout language shortcuts klawiatura układ język skróty", "cosmic-settings keyboard"),
    ("Mouse", "mouse pointer cursor mysz wskaźnik kursor", "cosmic-settings mouse"),
    ("Power", "power battery suspend sleep zasilanie bateria uśpienie", "cosmic-settings power"),
    ("Users", "users accounts password użytkownicy konta hasło", "cosmic-settings users"),
    ("Date and time", "date time clock timezone data godzina czas zegar strefa", "cosmic-settings date-time"),
    ("About", "about system version o systemie wersja", "cosmic-settings about"),
    ("History and privacy", "history privacy pause delete historia prywatność wstrzymaj usuń", "iskra-settings history"),
    ("Drivers", "drivers gpu graphics nvidia amd intel sterowniki grafika", "iskra-settings drivers"),
    ("Updates and snapshots", "updates update upgrade snapshots rollback aktualizacje aktualizacja migawki przywracanie", "iskra-settings updates"),
];

/// Everything the query finds. `files` are paths to match by name (recent files and names under
/// the home folder); `settings`: COSMIC Settings is installed (Linux).
pub fn search(query: &str, apps: &[App], windows: &[Window], files: &[String], settings: bool) -> Vec<Hit> {
    let raw = query.trim();
    let q = raw.to_lowercase();
    let mut hits = Vec::new();
    if q.is_empty() {
        return hits;
    }
    let hit = |source, title: &str, subtitle: &str, run, score| Hit { source, title: title.into(), subtitle: subtitle.into(), run, score };

    // "> command": the shell, and nothing else.
    if let Some(cmd) = raw.strip_prefix('>') {
        let cmd = cmd.trim();
        if !cmd.is_empty() {
            hits.push(hit(Source::Command, cmd, "Run in the shell", Run::Shell(cmd.into()), 0));
        }
        return hits;
    }
    if let Some(answer) = calculate(raw) {
        hits.push(hit(Source::Calculator, &format!("= {answer}"), "Copy the answer", Run::Copy(answer), 0));
    }
    for a in apps {
        let s = score(&q, a.name).or_else(|| a.keywords.split(';').filter_map(|k| score(&q, k)).max().map(|s| s - 30));
        if let Some(s) = s {
            hits.push(hit(Source::App, a.name, "Application", Run::Launch(a.exec.into()), s));
        }
    }
    for w in windows {
        if let Some(s) = score(&q, w.title).max(score(&q, w.app)) {
            hits.push(hit(Source::Window, w.title, &format!("Switch to {}", w.app), Run::Activate(w.id), s));
        }
    }
    if q.len() >= 2 {
        for (name, words, what) in ACTIONS {
            let s = score(&q, name).or_else(|| word_score(&q, words));
            if let Some(s) = s {
                hits.push(hit(Source::Action, name, "Session", Run::Session(what), s));
            }
        }
        if settings {
            for (name, words, page) in SETTINGS {
                let s = score(&q, name).or_else(|| word_score(&q, words));
                if let Some(s) = s {
                    hits.push(hit(Source::Setting, name, "Settings", Run::Launch(page.to_string()), s));
                }
            }
        }
    }
    if q.len() >= 3 {
        for path in files {
            let name = path.rsplit('/').next().unwrap_or(path);
            // Files by name only, not fuzzy: too many would match.
            if let Some(at) = name.to_lowercase().find(&q) {
                hits.push(hit(Source::File, name, path, Run::Open(path.clone()), 60 - at.min(30) as i32 - name.len().min(30) as i32));
            }
        }
    }
    if let Some(url) = as_url(raw) {
        hits.push(hit(Source::Web, &url, "Open in the browser", Run::Open(url.clone()), 0));
    } else if q.len() >= 2 {
        let url = format!("https://duckduckgo.com/?q={}", encode(raw));
        hits.push(hit(Source::Web, &format!("Search the web for “{raw}”"), "DuckDuckGo", Run::Open(url), 0));
    }
    hits.push(hit(Source::Ai, &format!("Ask AI: {raw}"), "In the AI panel", Run::Ask(raw.into()), 0));

    hits.sort_by(|a, b| a.source.cmp(&b.source).then(b.score.cmp(&a.score)).then(a.title.cmp(&b.title)));
    // ponytail: at most 6 per source; scrolling through more is slower than typing more.
    let mut kept: Vec<Hit> = Vec::new();
    for h in hits {
        if kept.iter().filter(|k| k.source == h.source).count() < 6 {
            kept.push(h);
        }
    }
    kept
}

/// The row Enter runs: an app, window, action or setting that matches well, else the first row.
pub fn best(hits: &[Hit]) -> usize {
    let good = |h: &Hit| h.score >= 50 && matches!(h.source, Source::App | Source::Window | Source::Action | Source::Setting);
    hits.iter().position(|h| h.source == Source::Calculator).or_else(|| {
        let top = hits.iter().enumerate().filter(|(_, h)| good(h)).max_by_key(|(i, h)| (h.score, -(*i as i32)));
        top.map(|(i, _)| i)
    })
    .unwrap_or(0)
}

/// "example.org", "http://…", "localhost:8080/x" → a URL to open.
fn as_url(s: &str) -> Option<String> {
    if s.contains(char::is_whitespace) {
        return None;
    }
    if s.starts_with("http://") || s.starts_with("https://") || s.starts_with("file://") {
        return Some(s.into());
    }
    let host = s.split(['/', '?', '#']).next()?;
    let tld = host.rsplit('.').next()?;
    let looks = host.contains('.') && tld.len() >= 2 && tld.chars().all(|c| c.is_ascii_alphabetic()) && !host.starts_with('.');
    (looks || host.starts_with("localhost")).then(|| format!("https://{s}"))
}

fn encode(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
            b' ' => "+".into(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// Arithmetic ("2*21", "=(1+2)^3", "15% of 80") or a unit conversion ("10 km in mi", "100 f to c").
pub fn calculate(s: &str) -> Option<String> {
    let s = s.trim().trim_start_matches('=').trim_end_matches('=').trim();
    if let Some(v) = convert(s) {
        return Some(v);
    }
    let s = s.replace(',', ".").replace("% of ", "/100*");
    // Only what looks like a sum, so that a plain number or a word is not a "result".
    if !s.chars().any(|c| "+-*/^%(".contains(c)) || !s.chars().any(|c| c.is_ascii_digit()) {
        return None;
    }
    let mut p = Parser { s: s.as_bytes(), i: 0 };
    let v = p.expr()?;
    p.space();
    (p.i == p.s.len() && v.is_finite()).then(|| number(v))
}

fn number(v: f64) -> String {
    let r = (v * 1e10).round() / 1e10;
    if r.fract() == 0.0 && r.abs() < 1e15 { format!("{}", r as i64) } else { format!("{r}") }
}

struct Parser<'a> {
    s: &'a [u8],
    i: usize,
}

impl Parser<'_> {
    fn space(&mut self) {
        while self.s.get(self.i) == Some(&b' ') {
            self.i += 1;
        }
    }
    fn eat(&mut self, c: u8) -> bool {
        self.space();
        let yes = self.s.get(self.i) == Some(&c);
        self.i += yes as usize;
        yes
    }
    fn expr(&mut self) -> Option<f64> {
        let mut v = self.term()?;
        loop {
            if self.eat(b'+') {
                v += self.term()?;
            } else if self.eat(b'-') {
                v -= self.term()?;
            } else {
                return Some(v);
            }
        }
    }
    fn term(&mut self) -> Option<f64> {
        let mut v = self.power()?;
        loop {
            if self.eat(b'*') || self.eat(b'x') {
                v *= self.power()?;
            } else if self.eat(b'/') {
                v /= self.power()?;
            } else if self.eat(b'%') {
                v %= self.power()?;
            } else {
                return Some(v);
            }
        }
    }
    fn power(&mut self) -> Option<f64> {
        let base = self.unary()?;
        if self.eat(b'^') { Some(base.powf(self.power()?)) } else { Some(base) }
    }
    fn unary(&mut self) -> Option<f64> {
        if self.eat(b'-') {
            return Some(-self.unary()?);
        }
        if self.eat(b'(') {
            let v = self.expr()?;
            return self.eat(b')').then_some(v);
        }
        self.space();
        let start = self.i;
        while self.s.get(self.i).is_some_and(|c| c.is_ascii_digit() || *c == b'.') {
            self.i += 1;
        }
        std::str::from_utf8(&self.s[start..self.i]).ok()?.parse().ok()
    }
}

/// Units by kind, in a base unit each (metre, kilogram, litre, second; °C apart).
const UNITS: [(&str, &str, f64); 22] = [
    ("km", "length", 1000.0), ("m", "length", 1.0), ("cm", "length", 0.01), ("mm", "length", 0.001),
    ("mi", "length", 1609.344), ("ft", "length", 0.3048), ("in", "length", 0.0254), ("yd", "length", 0.9144),
    ("kg", "mass", 1.0), ("g", "mass", 0.001), ("lb", "mass", 0.453_592_37), ("oz", "mass", 0.028_349_523),
    ("l", "volume", 1.0), ("ml", "volume", 0.001), ("gal", "volume", 3.785_411_784),
    ("s", "time", 1.0), ("min", "time", 60.0), ("h", "time", 3600.0), ("d", "time", 86400.0),
    ("c", "temp", 0.0), ("f", "temp", 0.0), ("k", "temp", 0.0),
];

fn convert(s: &str) -> Option<String> {
    let lower = s.to_lowercase();
    let (from, to) = lower.split_once(" in ").or_else(|| lower.split_once(" to "))?;
    let from = from.trim();
    let split = from.find(|c: char| c.is_alphabetic() || c == '°')?;
    let value: f64 = from[..split].trim().replace(',', ".").parse().ok()?;
    let unit = |u: &str| {
        let u = u.trim().trim_start_matches('°');
        UNITS.iter().find(|(n, _, _)| *n == u)
    };
    let (a, b) = (unit(&from[split..])?, unit(to)?);
    if a.1 != b.1 {
        return None;
    }
    let v = if a.1 == "temp" {
        let c = match a.0 { "f" => (value - 32.0) * 5.0 / 9.0, "k" => value - 273.15, _ => value };
        match b.0 { "f" => c * 9.0 / 5.0 + 32.0, "k" => c + 273.15, _ => c }
    } else {
        value * a.2 / b.2
    };
    let unit = if b.1 == "temp" { format!("°{}", b.0.to_uppercase()) } else { b.0.to_string() };
    Some(format!("{} {unit}", number((v * 1e4).round() / 1e4)))
}

/// Names to search: recent files first, then the home folder (3 levels, no hidden folders).
pub fn files(home: &std::path::Path) -> Vec<String> {
    let mut out = Vec::new();
    if let Ok(xbel) = std::fs::read_to_string(home.join(".local/share/recently-used.xbel")) {
        for part in xbel.split("href=\"file://").skip(1) {
            let path = part.split('"').next().unwrap_or_default();
            let path = decode(path);
            if !out.contains(&path) {
                out.push(path);
            }
        }
        out.reverse(); // the newest are last in the file
    }
    let mut dirs = vec![(home.to_path_buf(), 0)];
    // ponytail: a walk each time the launcher opens, capped; an index if homes get large.
    while let Some((dir, depth)) = dirs.pop() {
        for e in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let name = e.file_name();
            if name.to_string_lossy().starts_with('.') || out.len() >= 5000 {
                continue;
            }
            let path = e.path();
            if e.file_type().is_ok_and(|t| t.is_dir()) && depth < 3 {
                dirs.push((path.clone(), depth + 1));
            }
            let path = path.to_string_lossy().into_owned();
            if !out.contains(&path) {
                out.push(path);
            }
        }
    }
    out
}

fn decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match (b[i], s.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok())) {
            (b'%', Some(v)) => {
                out.push(v);
                i += 3;
            }
            (c, _) => {
                out.push(c);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calculator_and_units() {
        assert_eq!(calculate("2*21").as_deref(), Some("42"));
        assert_eq!(calculate("=(1+2)^2 / 4").as_deref(), Some("2.25"));
        assert_eq!(calculate("15% of 80").as_deref(), Some("12"));
        assert_eq!(calculate("-3 + 1").as_deref(), Some("-2"));
        assert_eq!(calculate("10 km in mi").as_deref(), Some("6.2137 mi"));
        assert_eq!(calculate("100 f to c").as_deref(), Some("37.7778 °C"));
        assert_eq!(calculate("42"), None);
        assert_eq!(calculate("firefox"), None);
        assert_eq!(calculate("2 +"), None);
    }

    #[test]
    fn results_in_order() {
        let apps = [
            App { name: "Files", exec: "cosmic-files", keywords: "folder;manager;" },
            App { name: "Chromium", exec: "chromium", keywords: "browser;web;" },
        ];
        let windows = [Window { id: 7, app: "chromium", title: "Iskra docs" }];
        let hits = search("brow", &apps, &windows, &[], true);
        assert_eq!(hits[0].run, Run::Launch("chromium".into()), "{hits:?}");
        assert_eq!(hits.last().unwrap().source, Source::Ai);

        let hits = search("rest", &apps, &[], &[], true);
        assert!(hits.iter().any(|h| h.run == Run::Session("reboot")));
        assert_eq!(hits[best(&hits)].run, Run::Session("reboot"));

        let hits = search("docs", &apps, &windows, &["/home/u/docs.txt".into()], false);
        assert_eq!(hits[0].run, Run::Activate(7));
        assert!(hits.iter().any(|h| h.run == Run::Open("/home/u/docs.txt".into())));

        let hits = search("example.org", &apps, &[], &[], false);
        assert!(hits.iter().any(|h| h.run == Run::Open("https://example.org".into())));
        let hits = search("> ls -la", &apps, &[], &[], false);
        assert_eq!(hits, vec![Hit { source: Source::Command, title: "ls -la".into(), subtitle: "Run in the shell".into(), run: Run::Shell("ls -la".into()), score: 0 }]);
        let hits = search("wifi", &apps, &[], &[], true);
        assert_eq!(hits[best(&hits)].run, Run::Launch("cosmic-settings wifi".into()));
        assert_eq!(decode("a%20b"), "a b");
        for (typed, run) in [("zrzut ekranu", "screenshot"), ("wyłącz", "poweroff")] {
            let hits = search(typed, &apps, &[], &[], true);
            assert_eq!(hits[best(&hits)].run, Run::Session(run), "{typed}");
        }
    }
}
