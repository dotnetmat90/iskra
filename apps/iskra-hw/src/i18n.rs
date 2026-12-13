//! The UI language. English text is the key; `tr` gives the Polish text when the locale starts
//! with `pl`, and the English text otherwise. A test scans `src/gui.rs` for every `tr("…")` key
//! and checks it has an entry.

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
    ("Drivers", "Sterowniki"),
    ("Graphics", "Grafika"),
    (" · runs the desktop", " · wyświetla pulpit"),
    (" · for apps you choose", " · dla wybranych aplikacji"),
    ("Driver in use: {}{}", "Używany sterownik: {}{}"),
    ("none", "brak"),
    ("Other", "Inny"),
    ("NVIDIA driver (nvidia-open, proprietary)", "Sterownik NVIDIA (nvidia-open, własnościowy)"),
    ("Recommended. Best performance and power saving, CUDA and NVENC. Graphics libraries by NVIDIA.", "Zalecany. Najlepsza wydajność i oszczędzanie energii, CUDA i NVENC. Biblioteki graficzne od NVIDIA."),
    ("Not available: NVIDIA's current driver supports GeForce GTX 16xx / RTX 20xx (Turing) and newer.", "Niedostępny: obecny sterownik NVIDIA obsługuje karty GeForce GTX 16xx / RTX 20xx (Turing) i nowsze."),
    ("Open-source driver (Nouveau + NVK, Mesa)", "Otwarty sterownik (Nouveau + NVK, Mesa)"),
    ("Fully open. Slower on older cards; no CUDA.", "W pełni otwarty. Wolniejszy na starszych kartach; bez CUDA."),
    ("Applying…", "Stosowanie…"),
    ("Apply changes", "Zastosuj zmiany"),
    ("AMD and Intel graphics use the open-source Mesa drivers, which are built in. There is nothing to choose.", "Karty graficzne AMD i Intel korzystają z wbudowanych, otwartych sterowników Mesa. Nie trzeba niczego wybierać."),
    ("Done. Restart to use the new driver.", "Gotowe. Uruchom ponownie, aby użyć nowego sterownika."),
    ("Restart now", "Uruchom ponownie"),
    ("Done. Nothing else to do.", "Gotowe. Nie trzeba nic więcej robić."),
    ("To run an app on the discrete GPU, right-click it in the taskbar: \"Run on discrete GPU\".", "Aby uruchomić aplikację na dedykowanej karcie graficznej, kliknij ją prawym przyciskiem na pasku zadań: „Uruchom na mocnym GPU”."),
    ("Cancelled.", "Anulowano."),
    ("Not authorized.", "Brak uprawnień."),
    ("The change was interrupted.", "Zmiana została przerwana."),
    ("Could not change the driver: {}", "Nie udało się zmienić sterownika: {}"),
    ("Offline? Connect to the internet, run `sudo pacman -Syu` and try again.\n{}", "Brak internetu? Połącz się z siecią, uruchom `sudo pacman -Syu` i spróbuj ponownie.\n{}"),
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
        let want = keys(include_str!("gui.rs"));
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
