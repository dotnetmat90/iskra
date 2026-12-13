//! The UI language. English text is the key; `tr` gives the Polish text when `LC_ALL`,
//! `LC_MESSAGES` or `LANG` starts with `pl`, and the English text otherwise. A test scans
//! the sources for every `tr("…")` key and checks it has an entry.

use std::collections::HashMap;
use std::sync::LazyLock;

pub fn polish() -> bool {
    static PL: LazyLock<bool> = LazyLock::new(|| {
        ["LC_ALL", "LC_MESSAGES", "LANG"].iter().filter_map(|v| std::env::var(v).ok()).find(|v| !v.is_empty()).is_some_and(|v| v.to_lowercase().starts_with("pl"))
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
    ("The AI could not answer. Set it up in the Hub's ask bar first.", "AI nie odpowiedziało. Najpierw skonfiguruj je na pasku pytań w Hubie."),
    ("Just now", "Przed chwilą"),
    ("Today {}", "Dziś {}"),
    ("Yesterday {}", "Wczoraj {}"),
    ("Jan", "sty"),
    ("Feb", "lut"),
    ("Mar", "mar"),
    ("Apr", "kwi"),
    ("May", "maj"),
    ("Jun", "cze"),
    ("Jul", "lip"),
    ("Aug", "sie"),
    ("Sep", "wrz"),
    ("Oct", "paź"),
    ("Nov", "lis"),
    ("Dec", "gru"),
    ("Summarizing…", "Streszczam…"),
    ("History", "Historia"),
    ("Search your history", "Szukaj w historii"),
    ("Media", "Multimedia"),
    ("Research", "Czytanie"),
    ("Writing", "Pisanie"),
    ("Today", "Dziś"),
    ("Nothing here yet: the windows you use will show up here.", "Na razie pusto: tu pojawią się okna, z których korzystasz."),
    ("No match", "Brak wyników"),
    ("closed", "zamknięte"),
    ("This moment", "Ta chwila"),
    ("  ·  open", "  ·  otwarte"),
    ("Restore all ({})", "Przywróć wszystkie ({})"),
    ("Restore all", "Przywróć wszystkie"),
    ("Restore one", "Przywróć jedno"),
    ("Summarize this session", "Streść tę sesję"),
    ("Recently closed", "Ostatnio zamknięte"),
    ("Nothing closed yet", "Nic jeszcze nie zamknięto"),
    ("Privacy", "Prywatność"),
    ("Recording is paused.", "Zapisywanie jest wstrzymane."),
    ("Private windows and password apps are never recorded.", "Prywatne okna i menedżery haseł są pomijane."),
    ("Resume", "Wznów"),
    ("Pause", "Wstrzymaj"),
    ("Delete this hour", "Usuń tę godzinę"),
];

#[cfg(test)]
mod tests {
    use super::*;

    /// Every `tr("…")` / `trf("…")` key in the sources, with `\"` unescaped.
    fn keys(src: &str) -> Vec<String> {
        let mut out = Vec::new();
        for pat in ["tr(\"", "trf(\""] {
            let mut rest = src;
            while let Some(i) = rest.find(pat) {
                // Not a longer name such as `str(`.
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
                                s.push(n);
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
        let mut want = Vec::new();
        for src in [include_str!("main.rs"), include_str!("overlay.rs")] {
            want.extend(keys(src));
        }
        assert!(want.len() > 20, "the scan found only {} keys", want.len());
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
