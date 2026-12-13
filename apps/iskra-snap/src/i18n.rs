//! The UI language. English text is the key; `tr` gives the Polish text when the locale starts
//! with `pl`, and the English text otherwise. A test scans `src/main.rs` for every `tr("…")` key
//! and checks it has an entry.

use std::collections::HashMap;
use std::sync::LazyLock;

/// The boot menu is the whole PC's, so /etc/locale.conf decides; the caller's LC_ALL,
/// LC_MESSAGES or LANG only without it.
pub fn polish() -> bool {
    static PL: LazyLock<bool> = LazyLock::new(|| {
        const VARS: [&str; 3] = ["LC_ALL", "LC_MESSAGES", "LANG"];
        let conf = std::fs::read_to_string("/etc/locale.conf").unwrap_or_default();
        let system = VARS.iter().find_map(|k| conf.lines().find_map(|l| l.trim().strip_prefix(k)?.strip_prefix('=')).map(|v| v.trim_matches('"').to_string()));
        system
            .or_else(|| VARS.iter().filter_map(|v| std::env::var(v).ok()).find(|v| !v.is_empty()))
            .is_some_and(|v| v.to_lowercase().starts_with("pl"))
    });
    *PL
}

static TABLE: LazyLock<HashMap<&'static str, &'static str>> = LazyLock::new(|| PL.iter().copied().collect());

pub fn tr(s: &'static str) -> &'static str {
    if polish() { TABLE.get(s).copied().unwrap_or(s) } else { s }
}

/// `tr`, then each `{}` replaced by the next argument.
pub fn trf(s: &'static str, args: &[&str]) -> String {
    let mut out = String::new();
    let mut it = args.iter();
    for (i, part) in tr(s).split("{}").enumerate() {
        if i > 0 {
            out.push_str(it.next().copied().unwrap_or(""));
        }
        out.push_str(part);
    }
    out
}

pub const PL: &[(&str, &str)] = &[
    ("Snapshot {}, {}: {}", "Migawka {}, {}: {}"),
    ("snapshot now", "zrobiona teraz"),
    ("as installed", "po instalacji"),
    ("from Settings", "z aplikacji Ustawienia"),
    ("before rollback to {}", "przed powrotem do {}"),
];

#[cfg(test)]
mod tests {
    use super::*;

    /// Every `tr("…")` / `trf("…")` key in the UI sources, with `\"` unescaped.
    fn keys(src: &str) -> Vec<String> {
        let mut out = Vec::new();
        for pat in ["tr(\"", "trf(\""] {
            let mut rest = src;
            while let Some(i) = rest.find(pat) {
                // Not a longer name such as `str(` or `fn tr(`.
                let before = rest[..i].chars().last();
                rest = &rest[i + pat.len()..];
                if before.is_some_and(|c| c.is_alphanumeric() || c == '_') {
                    continue;
                }
                let mut s = String::new();
                let mut it = rest.chars();
                while let Some(c) = it.next() {
                    match c {
                        '\\' => {
                            if let Some(n) = it.next() {
                                s.push(if n == 'n' { '\n' } else { n });
                            }
                        }
                        '"' => break,
                        c => s.push(c),
                    }
                }
                out.push(s);
            }
        }
        out
    }

    #[test]
    fn every_ui_string_has_a_polish_entry() {
        let want = keys(include_str!("main.rs"));
        assert!(!want.is_empty(), "the scan found no keys");
        let missing: Vec<_> = want.iter().filter(|k| !PL.iter().any(|(e, _)| e == k)).collect();
        assert!(missing.is_empty(), "no Polish entry for: {missing:?}");
    }

    #[test]
    fn the_table_is_clean() {
        let mut seen = std::collections::HashSet::new();
        for (e, p) in PL {
            assert!(seen.insert(*e), "{e:?} twice");
            assert!(!p.is_empty());
            assert_eq!(e.matches("{}").count(), p.matches("{}").count(), "{e:?}: placeholders differ");
        }
    }
}
