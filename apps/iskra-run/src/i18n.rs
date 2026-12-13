//! The UI language. English text is the key; `tr` gives the Polish text when the locale starts
//! with `pl`, and the English text otherwise. A test scans `src/ui.rs` for every `tr("…")` key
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
    ("Preparing {}…", "Przygotowywanie: {}…"),
    ("Installing {}… Follow the installer's window.", "Instalowanie: {}… Postępuj zgodnie z oknem instalatora."),
    ("{} is running.", "Uruchomiono: {}."),
    ("{} is ready, also in the launcher.", "Gotowe: {}. Jest też w menu aplikacji."),
    ("Starting…", "Uruchamianie…"),
    ("Saving…", "Zapisywanie…"),
    ("{} saved.", "Zapisano: {}."),
    ("Uninstalled.", "Odinstalowano."),
    ("Log: {}", "Dziennik: {}"),
    ("(empty)", "(pusty)"),
    ("--- last run ---", "--- ostatnie uruchomienie ---"),
    ("{}: setup", "{}: konfiguracja"),
    ("Windows version", "Wersja Windows"),
    ("Scaling (DPI)", "Skalowanie (DPI)"),
    ("Polish language", "Język polski"),
    ("In the launcher", "W menu aplikacji"),
    ("Save", "Zapisz"),
    ("Uninstall {}?", "Odinstalować {}?"),
    ("Its Windows folder (settings and files it saved there) and its launcher entries are deleted. This cannot be undone.", "Usunięte zostaną folder Windows tej aplikacji (ustawienia i zapisane w nim pliki) oraz jej wpisy w menu aplikacji. Tego nie można cofnąć."),
    ("Cancel", "Anuluj"),
    ("Uninstall", "Odinstaluj"),
    ("Something went wrong", "Coś poszło nie tak"),
    ("Back", "Wstecz"),
    ("Unknown (on this computer: {})", "Nieznane (na tym komputerze: {})"),
    ("File", "Plik"),
    ("Downloaded from", "Pobrano z"),
    ("Size", "Rozmiar"),
    ("Publisher (as the file says)", "Wydawca (według pliku)"),
    ("Name", "Nazwa"),
    ("App name", "Nazwa aplikacji"),
    ("Installer (uncheck for an app that runs as it is)", "Instalator (wyłącz, jeśli program działa bez instalacji)"),
    ("Add to launcher", "Dodaj do menu aplikacji"),
    ("Run", "Uruchom"),
    ("Install", "Zainstaluj"),
    ("Run a Windows program?", "Uruchomić program Windows?"),
    ("Only run programs you trust and that come from their maker's own site. It runs in its own Windows folder, apart from your other apps.", "Uruchamiaj tylko zaufane programy pobrane ze strony ich producenta. Program działa we własnym folderze Windows, oddzielnie od innych aplikacji."),
    ("Windows apps", "Programy Windows"),
    ("No Windows apps yet. Open an .exe or .msi file (double-click it in Files) to install or run it.", "Nie ma jeszcze programów Windows. Otwórz plik .exe lub .msi (kliknij go dwukrotnie w Plikach), aby go zainstalować lub uruchomić."),
    ("Runs as it is", "Działa bez instalacji"),
    ("Installed", "Zainstalowany"),
    ("Log", "Dziennik"),
    ("Set up", "Konfiguruj"),
    ("Copying the Wine folder failed.", "Nie udało się skopiować folderu Wine."),
    ("The installer made no shortcuts, so there is nothing to start (see the log).", "Instalator nie utworzył skrótów, więc nie ma czego uruchomić (zobacz dziennik)."),
    ("Cannot start Wine. Is it installed?\n{}", "Nie można uruchomić Wine. Czy jest zainstalowany?\n{}"),
    ("Creating the Wine folder failed. Details are in {}", "Nie udało się utworzyć folderu Wine. Szczegóły: {}"),
    ("Setting up Windows failed. Details are in {}", "Nie udało się skonfigurować Windows. Szczegóły: {}"),
    ("The installer failed. Details are in {}", "Instalator zakończył się błędem. Szczegóły: {}"),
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
        let want = keys(include_str!("ui.rs"));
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
