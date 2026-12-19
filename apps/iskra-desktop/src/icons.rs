//! Icons, as SVG: Iskra's apps from hicolor (DESIGN.md, App icons), other apps from the Iskra icon
//! theme (Papirus, linux/build-image.sh), Iskra's own drawings for the rest (MIT), and white
//! symbols: from Lucide (ISC, icons/LICENSE-lucide), and Iskra's own in its style (wifi, bluetooth,
//! moon, bell-off, sun; MIT).

/// A 48 px app icon: a soft shadow, a rounded tile with light from above, and `art` on it.
/// `defs` are more gradients for the art.
fn app(top: &str, bottom: &str, defs: &str, art: &str) -> Vec<u8> {
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 48 48"><defs><linearGradient id="g" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="{top}"/><stop offset="1" stop-color="{bottom}"/></linearGradient><linearGradient id="gl" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#fff" stop-opacity=".12"/><stop offset="1" stop-color="#fff" stop-opacity="0"/></linearGradient><linearGradient id="rim" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#fff" stop-opacity=".28"/><stop offset=".5" stop-color="#fff" stop-opacity=".04"/><stop offset="1" stop-color="#000" stop-opacity=".12"/></linearGradient>{defs}</defs><rect x="3" y="3" width="42" height="42" rx="11" fill="url(#g)"/><path d="M14 3h20a11 11 0 0111 11v6c-12 5-30 5-42 0v-6A11 11 0 0114 3z" fill="url(#gl)"/>{art}<rect x="3.500" y="3.500" width="41" height="41" rx="10.500" fill="none" stroke="url(#rim)"/></svg>"##
    )
    .into_bytes()
}

/// A vertical gradient for `app`'s `defs`.
fn fade(id: &str, top: &str, bottom: &str) -> String {
    format!(
        r##"<linearGradient id="{id}" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="{top}"/><stop offset="1" stop-color="{bottom}"/></linearGradient>"##
    )
}

/// A Lucide icon in white, its lines a little thinner.
fn symbol(svg: &str) -> Vec<u8> {
    svg.replace("currentColor", "#fff").replace(r#"stroke-width="2""#, r#"stroke-width="1.8""#).into_bytes()
}

/// A Lucide icon in one colour (the top bar's History indicator: ember while recording, grey
/// with a slash while paused, so the state never rests on colour alone).
fn colored(svg: &str, color: &str) -> Vec<u8> {
    svg.replace("currentColor", color).replace(r#"stroke-width="2""#, r#"stroke-width="1.8""#).into_bytes()
}

pub fn history_on() -> Vec<u8> {
    colored(include_str!("../icons/history.svg"), "#ff7a2f")
}

pub fn history_off() -> Vec<u8> {
    colored(include_str!("../icons/history-off.svg"), "#a3a7b0")
}

pub fn battery_low() -> Vec<u8> {
    colored(include_str!("../icons/battery.svg"), "#FFB4A8")
}

/// What an app is, from its name, app id or window title.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Files,
    Terminal,
    Web,
    Editor,
    Settings,
    Other,
}

pub fn kind(name: &str) -> Kind {
    let n = name.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| n.contains(w));
    if has(&["term", "console", ": /", "foot"]) {
        Kind::Terminal
    } else if has(&["chrom", "browser", "netsurf", "linux vm"]) {
        Kind::Web
    } else if has(&["setting"]) {
        Kind::Settings
    } else if has(&["file"]) {
        Kind::Files
    } else if has(&["edit"]) {
        // ponytail: not "writer": apps() keeps one app per main kind, so Iskra Writer would vanish.
        Kind::Editor
    } else {
        Kind::Other
    }
}

/// The icon for an app: Iskra's own by its .desktop file's `Icon`, else from its name.
pub fn for_app(name: &str, icon: &str) -> Vec<u8> {
    if icon.starts_with("org.iskra.") {
        if let Ok(own) = std::fs::read(format!("/usr/share/icons/hicolor/scalable/apps/{icon}.svg")) {
            return own;
        }
    }
    let themed = match kind(name) {
        Kind::Files => "system-file-manager",
        Kind::Terminal => "utilities-terminal",
        Kind::Web => "chromium",
        Kind::Editor => "accessories-text-editor",
        Kind::Settings => "preferences-system",
        Kind::Other if name.to_lowercase().contains("view") => "image-viewer",
        Kind::Other if name.to_lowercase().contains("calc") => "accessories-calculator",
        Kind::Other => "",
    };
    std::fs::read(format!("/usr/share/icons/Iskra/64/apps/{themed}.svg")).unwrap_or_else(|_| drawn(name))
}

/// Iskra's own drawing for an app.
fn drawn(name: &str) -> Vec<u8> {
    let n = name.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| n.contains(w));
    if has(&["term", "console", ": /", "foot"]) {
        // A terminal window with a prompt.
        app("#5a6275", "#262a35", &fade("a", "#1b2029", "#0c0f14"), r##"<rect x="9" y="12" width="30" height="25" rx="4" fill="#000" fill-opacity=".3"/><rect x="9" y="11" width="30" height="25" rx="4" fill="url(#a)"/><path d="M9 17v-2a4 4 0 014-4h22a4 4 0 014 4v2z" fill="#3a4252"/><circle cx="13" cy="14" r="1.200" fill="#ff6b6b"/><circle cx="17" cy="14" r="1.200" fill="#ffd166"/><circle cx="21" cy="14" r="1.200" fill="#4cd787"/><path d="M14 22l4.500 4-4.500 4" fill="none" stroke="#4cd787" stroke-width="2.400" stroke-linecap="round" stroke-linejoin="round"/><path d="M22 31h8" stroke="#e8edf5" stroke-width="2.400" stroke-linecap="round"/>"##)
    } else if has(&["chrom", "browser", "netsurf", "web", "linux vm"]) {
        // A globe, lit from the upper left.
        app("#ffa45c", "#dd4a1f", r##"<radialGradient id="a" cx=".35" cy=".3" r=".8"><stop offset="0" stop-color="#d6f3ff"/><stop offset=".45" stop-color="#4bb3f2"/><stop offset="1" stop-color="#1557a8"/></radialGradient>"##, r##"<circle cx="24" cy="25.500" r="14" fill="#000" fill-opacity=".25"/><circle cx="24" cy="24" r="14" fill="url(#a)"/><g fill="none" stroke="#fff" stroke-opacity=".75" stroke-width="1.300"><ellipse cx="24" cy="24" rx="6" ry="14"/><path d="M10 24h28M12.200 16.500c7 3.200 16.600 3.200 23.600 0M12.200 31.500c7-3.200 16.600-3.200 23.600 0M24 10v28"/></g><ellipse cx="19" cy="15.500" rx="6" ry="3" fill="#fff" fill-opacity=".4" transform="rotate(-28 19 15.500)"/>"##)
    } else if has(&["setting"]) {
        // A gear: its teeth are a dashed ring.
        app("#8f9bb0", "#465063", &fade("a", "#ffffff", "#c3cddb"), r##"<circle cx="24" cy="25.500" r="12.500" fill="#000" fill-opacity=".2"/><circle cx="24" cy="24" r="12" fill="none" stroke="url(#a)" stroke-width="5" stroke-dasharray="4.712 4.712"/><circle cx="24" cy="24" r="8" fill="none" stroke="url(#a)" stroke-width="5.500"/><circle cx="24" cy="24" r="5.200" fill="#3a4354"/><circle cx="24" cy="24" r="2.600" fill="#3daee9"/>"##)
    } else if has(&["file"]) {
        // A folder with a sheet of paper in it.
        app("#4a5f86", "#26344f", &(fade("a", "#2f9fe0", "#1b73b8") + &fade("b", "#8adcff", "#35a5e6")), r##"<path d="M9 35V15a3 3 0 013-3h8l3.500 4H36a3 3 0 013 3v16z" fill="#000" fill-opacity=".25" transform="translate(0 1.500)"/><path d="M9 34V14.500a3 3 0 013-3h8l3.500 3.500H36a3 3 0 013 3v16z" fill="url(#a)"/><rect x="13" y="17.500" width="22" height="14" rx="1.500" fill="#f5f9ff"/><path d="M16 20h12" stroke="#b5c4d8" stroke-width="1.200"/><rect x="8" y="22" width="32" height="15" rx="3" fill="url(#b)"/><path d="M10.500 22.600h27" stroke="#fff" stroke-opacity=".7"/>"##)
    } else if has(&["edit", "text", "writer"]) {
        // A page and a pencil.
        app("#4fd796", "#17875a", &(fade("a", "#ffffff", "#dfe9f2") + &fade("b", "#ffd86b", "#f2a33a")), r##"<rect x="12" y="11" width="22" height="28" rx="3" fill="#000" fill-opacity=".22"/><rect x="12" y="10" width="22" height="28" rx="3" fill="url(#a)"/><path d="M16 16h14M16 20.500h14M16 25h10M16 29.500h7" stroke="#8fa3b8" stroke-width="1.700" stroke-linecap="round"/><g transform="rotate(45 32 29)"><rect x="29.500" y="16" width="5" height="17" fill="url(#b)"/><path d="M29.500 33h5l-2.500 5z" fill="#f6d9b0"/><path d="M31 36h2l-1 2z" fill="#333a46"/><rect x="29.500" y="13" width="5" height="3.500" rx="1" fill="#f0717f"/></g>"##)
    } else if has(&["calc"]) {
        app("#f9cf62", "#cf8212", &fade("a", "#39414f", "#1f242e"), r##"<rect x="13" y="11" width="22" height="28" rx="4" fill="#000" fill-opacity=".25"/><rect x="13" y="10" width="22" height="28" rx="4" fill="url(#a)"/><rect x="16" y="13" width="16" height="6" rx="1.500" fill="#bfe8d0"/><g fill="#dfe5ee"><rect x="16" y="22" width="4" height="4" rx="1"/><rect x="22" y="22" width="4" height="4" rx="1"/><rect x="16" y="28" width="4" height="4" rx="1"/><rect x="22" y="28" width="4" height="4" rx="1"/></g><rect x="28" y="22" width="4" height="10" rx="1" fill="#ff9d42"/>"##)
    } else {
        app("#8d78f5", "#4c36b0", "", r##"<g stroke="#000" stroke-opacity=".15"><rect x="12" y="12" width="11" height="11" rx="3" fill="#6fd0ff"/><rect x="25" y="12" width="11" height="11" rx="3" fill="#ffd166"/><rect x="12" y="25" width="11" height="11" rx="3" fill="#ff8fa3"/><rect x="25" y="25" width="11" height="11" rx="3" fill="#7ce0a3"/></g>"##)
    }
}

/// The spark: Iskra's mark, in ember (DESIGN.md), on the spark button and in the Hub.
pub fn spark() -> Vec<u8> {
    br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><defs><linearGradient id="s" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="#ffb27f"/><stop offset="1" stop-color="#ff7a2f"/></linearGradient></defs><path fill="url(#s)" d="M12 1.5c.9 6.2 3.3 9.6 10.5 10.5C15.300 12.900 12.900 16.300 12 22.500 11.100 16.300 8.700 12.900 1.500 12 8.700 11.100 11.100 7.700 12 1.500z"/></svg>"##.to_vec()
}

macro_rules! symbols {
    ($($name:ident: $file:literal),* $(,)?) => {
        $(pub fn $name() -> Vec<u8> {
            symbol(include_str!(concat!("../icons/", $file, ".svg")))
        })*
    };
}

symbols! {
    volume: "volume-2",
    network: "network",
    power: "power",
    logout: "log-out",
    lock: "lock",
    restart: "rotate-cw",
    close: "x",
    minimize: "minus",
    add: "plus",
    window: "app-window",
    desktop: "monitor",
    globe: "globe",
    tools: "wrench",
    sliders: "sliders-horizontal",
    user: "user",
    sparkles: "sparkles",
    send: "send",
    wifi: "wifi",
    bluetooth: "bluetooth",
    moon: "moon",
    bell_off: "bell-off",
    sun: "sun",
    history: "history",
    battery: "battery",
    battery_charging: "battery-charging",
}

#[cfg(test)]
mod tests {
    #[test]
    fn history_indicator_never_rests_on_colour_alone() {
        let (on, off) = (String::from_utf8(super::history_on()).unwrap(), String::from_utf8(super::history_off()).unwrap());
        assert!(on.contains("#ff7a2f") && !on.contains("M3 21 21 3"));
        assert!(off.contains("#a3a7b0") && off.contains("M3 21 21 3"), "grey with a slash");
    }
}
