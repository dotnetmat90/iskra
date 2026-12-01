//! Iskra's own icons (MIT, drawn for Iskra): illustrated app icons and white symbols, as SVG.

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

fn symbol(body: &str) -> Vec<u8> {
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#fff" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">{body}</svg>"##
    )
    .into_bytes()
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
    if has(&["term", "console", ": /"]) {
        Kind::Terminal
    } else if has(&["chrom", "browser", "netsurf", "linux vm"]) {
        Kind::Web
    } else if has(&["setting"]) {
        Kind::Settings
    } else if has(&["file"]) {
        Kind::Files
    } else if has(&["edit"]) {
        Kind::Editor
    } else {
        Kind::Other
    }
}

/// The icon for an app, from its name and command.
pub fn for_app(name: &str) -> Vec<u8> {
    let n = name.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| n.contains(w));
    if has(&["term", "console", ": /"]) {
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
    } else if has(&["edit", "text"]) {
        // A page and a pencil.
        app("#4fd796", "#17875a", &(fade("a", "#ffffff", "#dfe9f2") + &fade("b", "#ffd86b", "#f2a33a")), r##"<rect x="12" y="11" width="22" height="28" rx="3" fill="#000" fill-opacity=".22"/><rect x="12" y="10" width="22" height="28" rx="3" fill="url(#a)"/><path d="M16 16h14M16 20.500h14M16 25h10M16 29.500h7" stroke="#8fa3b8" stroke-width="1.700" stroke-linecap="round"/><g transform="rotate(45 32 29)"><rect x="29.500" y="16" width="5" height="17" fill="url(#b)"/><path d="M29.500 33h5l-2.500 5z" fill="#f6d9b0"/><path d="M31 36h2l-1 2z" fill="#333a46"/><rect x="29.500" y="13" width="5" height="3.500" rx="1" fill="#f0717f"/></g>"##)
    } else if has(&["calc"]) {
        app("#f9cf62", "#cf8212", &fade("a", "#39414f", "#1f242e"), r##"<rect x="13" y="11" width="22" height="28" rx="4" fill="#000" fill-opacity=".25"/><rect x="13" y="10" width="22" height="28" rx="4" fill="url(#a)"/><rect x="16" y="13" width="16" height="6" rx="1.500" fill="#bfe8d0"/><g fill="#dfe5ee"><rect x="16" y="22" width="4" height="4" rx="1"/><rect x="22" y="22" width="4" height="4" rx="1"/><rect x="16" y="28" width="4" height="4" rx="1"/><rect x="22" y="28" width="4" height="4" rx="1"/></g><rect x="28" y="22" width="4" height="10" rx="1" fill="#ff9d42"/>"##)
    } else {
        app("#8d78f5", "#4c36b0", "", r##"<g stroke="#000" stroke-opacity=".15"><rect x="12" y="12" width="11" height="11" rx="3" fill="#6fd0ff"/><rect x="25" y="12" width="11" height="11" rx="3" fill="#ffd166"/><rect x="12" y="25" width="11" height="11" rx="3" fill="#ff8fa3"/><rect x="25" y="25" width="11" height="11" rx="3" fill="#7ce0a3"/></g>"##)
    }
}

/// The spark: Iskra's mark, on the launcher button.
pub fn spark() -> Vec<u8> {
    br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><defs><linearGradient id="s" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="#6fd0ff"/><stop offset="1" stop-color="#8b5cf6"/></linearGradient></defs><path fill="url(#s)" d="M12 1.5c.9 6.2 3.3 9.6 10.5 10.5C15.300 12.900 12.900 16.300 12 22.500 11.100 16.300 8.700 12.900 1.500 12 8.700 11.100 11.100 7.700 12 1.500z"/></svg>"##.to_vec()
}

pub fn volume() -> Vec<u8> {
    symbol(r#"<path d="M4 9.500v5h3.500L12 18.500v-13L7.500 9.500zM15.500 9a4.200 4.200 0 010 6M18 6.500a7.800 7.800 0 010 11"/>"#)
}

pub fn network() -> Vec<u8> {
    symbol(r#"<rect x="9" y="3.500" width="6" height="5" rx="1"/><rect x="3" y="15.500" width="6" height="5" rx="1"/><rect x="15" y="15.500" width="6" height="5" rx="1"/><path d="M12 8.500V12M6 15.500V12h12v3.500"/>"#)
}

pub fn power() -> Vec<u8> {
    symbol(r#"<path d="M12 3.500V11M7.500 6.500a7.500 7.500 0 109 0"/>"#)
}

pub fn logout() -> Vec<u8> {
    symbol(r#"<path d="M10 4H5v16h5M14 8l4 4-4 4M18 12H9"/>"#)
}

pub fn restart() -> Vec<u8> {
    symbol(r#"<path d="M19.500 12a7.500 7.500 0 11-2.200-5.300L19.500 9M19.500 4v5h-5"/>"#)
}

pub fn close() -> Vec<u8> {
    symbol(r#"<path d="M7 7l10 10M17 7L7 17"/>"#)
}

pub fn minimize() -> Vec<u8> {
    symbol(r#"<path d="M6 12h12"/>"#)
}

pub fn add() -> Vec<u8> {
    symbol(r#"<path d="M12 6v12M6 12h12"/>"#)
}

pub fn window() -> Vec<u8> {
    symbol(r#"<rect x="4" y="5" width="16" height="14" rx="2"/><path d="M4 9h16"/>"#)
}

pub fn desktop() -> Vec<u8> {
    symbol(r#"<rect x="3" y="4.500" width="18" height="12" rx="2"/><path d="M9 20h6M12 16.500V20"/>"#)
}

pub fn star() -> Vec<u8> {
    symbol(r#"<path d="M12 4l2.500 5.100 5.600.8-4 4 .9 5.600-5-2.600-5 2.600.9-5.600-4-4 5.600-.8z"/>"#)
}

pub fn grid() -> Vec<u8> {
    symbol(r#"<rect x="4" y="4" width="6.500" height="6.500" rx="1.500"/><rect x="13.500" y="4" width="6.500" height="6.500" rx="1.500"/><rect x="4" y="13.500" width="6.500" height="6.500" rx="1.500"/><rect x="13.500" y="13.500" width="6.500" height="6.500" rx="1.500"/>"#)
}

pub fn globe() -> Vec<u8> {
    symbol(r#"<circle cx="12" cy="12" r="8"/><path d="M4 12h16M12 4c4.500 5 4.500 11 0 16M12 4c-4.500 5-4.500 11 0 16"/>"#)
}

pub fn tools() -> Vec<u8> {
    symbol(r#"<path d="M5 19l8-8M14.500 4.500a4.500 4.500 0 00-1.500 6 4.500 4.500 0 006.500-1.500l-3 .5-1.500-1.500z"/>"#)
}

pub fn sliders() -> Vec<u8> {
    symbol(r#"<path d="M4 8h9M17 8h3M4 16h3M11 16h9"/><circle cx="15" cy="8" r="2"/><circle cx="9" cy="16" r="2"/>"#)
}

pub fn user() -> Vec<u8> {
    symbol(r#"<circle cx="12" cy="8.500" r="3.800"/><path d="M4.500 20c.8-4 3.700-6 7.500-6s6.700 2 7.500 6"/>"#)
}

pub fn cpu() -> Vec<u8> {
    symbol(r#"<rect x="6.500" y="6.500" width="11" height="11" rx="2"/><path d="M10 10h4v4h-4zM9.500 3.500v3M14.500 3.500v3M9.500 17.500v3M14.500 17.500v3M3.500 9.500h3M3.500 14.500h3M17.500 9.500h3M17.500 14.500h3"/>"#)
}

pub fn memory() -> Vec<u8> {
    symbol(r#"<rect x="3" y="7" width="18" height="9" rx="1.500"/><path d="M7 10v3M10.500 10v3M14 10v3M17.500 10v3M6 16v2.500M10 16v2.500M14 16v2.500M18 16v2.500"/>"#)
}

pub fn trash() -> Vec<u8> {
    symbol(r#"<path d="M5 7h14M9.500 7V4.500h5V7M6.500 7l.8 12.500h9.400L17.500 7M10.300 10.500v5.500M13.700 10.500v5.500"/>"#)
}
