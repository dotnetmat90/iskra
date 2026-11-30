//! Iskra's own icons (MIT, drawn for Iskra): colour app icons and white symbols, as SVG.

/// A 48 px rounded-square app icon: a gradient and a white glyph.
fn app(top: &str, bottom: &str, glyph: &str) -> Vec<u8> {
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 48 48"><defs><linearGradient id="g" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="{top}"/><stop offset="1" stop-color="{bottom}"/></linearGradient></defs><rect x="3" y="3" width="42" height="42" rx="11" fill="url(#g)"/><rect x="3.5" y="3.5" width="41" height="41" rx="10.5" fill="none" stroke="#fff" stroke-opacity=".18"/><g fill="none" stroke="#fff" stroke-width="3" stroke-linecap="round" stroke-linejoin="round">{glyph}</g></svg>"##
    )
    .into_bytes()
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
        app("#4a5060", "#23262e", r#"<path d="M13 17l7 7-7 7M24 31h11"/>"#)
    } else if has(&["chrom", "browser", "netsurf", "web", "linux vm"]) {
        app("#ff8a4c", "#e0491f", r#"<circle cx="24" cy="24" r="12"/><path d="M12 24h24M24 12c7 7 7 17 0 24M24 12c-7 7-7 17 0 24"/>"#)
    } else if has(&["setting"]) {
        app("#8d97a5", "#545d6b", r#"<path d="M12 17h13M33 17h3M12 31h3M23 31h13"/><circle cx="29" cy="17" r="4"/><circle cx="19" cy="31" r="4"/>"#)
    } else if has(&["file"]) {
        app("#5cc4f5", "#2186c4", r#"<path d="M12 33V16h8l4 4h12v13z"/>"#)
    } else if has(&["edit", "text"]) {
        app("#52d68f", "#219a58", r#"<path d="M14 15h20M14 22h20M14 29h12"/>"#)
    } else if has(&["calc"]) {
        app("#f7c752", "#d58c14", r#"<path d="M14 18h8M18 14v8M28 18h7M15 29l6 6M21 29l-6 6M28 30h7M28 34h7"/>"#)
    } else {
        app("#9a7cf8", "#6543cf", r#"<rect x="13" y="13" width="9" height="9" rx="2"/><rect x="26" y="13" width="9" height="9" rx="2"/><rect x="13" y="26" width="9" height="9" rx="2"/><rect x="26" y="26" width="9" height="9" rx="2"/>"#)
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
