//! The UI language. English text is the key; `tr` gives the Polish text when `LC_ALL`, else
//! `LC_MESSAGES`, else `LANG` starts with `pl`, and the English text otherwise. Agent tools and
//! logs stay English. A test scans the sources for every `tr("…")` / `trf("…")` key.

use std::collections::HashMap;
use std::sync::LazyLock;

pub fn polish() -> bool {
    static PL: LazyLock<bool> = LazyLock::new(|| ["LC_ALL", "LC_MESSAGES", "LANG"].iter().filter_map(|v| std::env::var(v).ok()).find(|v| !v.is_empty()).is_some_and(|v| v.to_lowercase().starts_with("pl")));
    *PL
}

static TABLE: LazyLock<HashMap<&'static str, &'static str>> = LazyLock::new(|| PL.iter().copied().collect());

pub fn tr(s: &'static str) -> &'static str {
    if polish() { TABLE.get(s).copied().unwrap_or(s) } else { s }
}

/// `tr` for a value made elsewhere (iskra-snap's kinds): unknown ones stay as they are.
pub fn tr_any(s: &str) -> &str {
    if polish() { TABLE.get(s).copied().unwrap_or(s) } else { s }
}

pub const PL: &[(&str, &str)] = &[
    ("Settings", "Ustawienia"),
    ("Appearance", "Wygląd"),
    ("History and privacy", "Historia i prywatność"),
    ("Drivers", "Sterowniki"),
    ("Updates and snapshots", "Aktualizacje i migawki"),
    ("AI", "AI"),
    ("About", "O systemie"),
    ("Deleted the last hour of history.", "Usunięto ostatnią godzinę historii."),
    ("Snapshot taken.", "Zrobiono migawkę."),
    ("Up to date.", "System jest aktualny."),
    ("Look", "Motyw"),
    ("Dark", "Ciemny"),
    ("Light", "Jasny"),
    ("Follow time of day", "Zależnie od pory dnia"),
    ("Light from 7:00, dark from 19:00", "Jasny od 7:00, ciemny od 19:00"),
    ("Display", "Ekran"),
    ("Scale", "Skalowanie"),
    ("No display found", "Nie znaleziono ekranu"),
    ("Recording", "Zapisywanie"),
    ("Remember my windows", "Zapamiętuj moje okna"),
    ("History keeps a picture and the state of each window you use, on this computer only.", "Historia zapisuje obraz i stan każdego używanego okna, tylko na tym komputerze."),
    ("Status", "Stan"),
    ("Paused", "Wstrzymane"),
    ("Delete the last hour", "Usuń ostatnią godzinę"),
    ("Delete", "Usuń"),
    ("Open History", "Otwórz Historię"),
    ("Open", "Otwórz"),
    ("Graphics", "Grafika"),
    ("Graphics drivers", "Sterowniki grafiki"),
    ("Which driver your GPU uses: NVIDIA's or the open-source one.", "Którego sterownika używa karta graficzna: firmy NVIDIA czy otwartego."),
    ("Open Drivers", "Otwórz Sterowniki"),
    ("Working…", "Pracuję…"),
    ("Updates", "Aktualizacje"),
    ("Update the system", "Zaktualizuj system"),
    ("A snapshot is taken first, so an update can be rolled back from the boot menu.", "Najpierw powstaje migawka, więc aktualizację można cofnąć z menu startowego."),
    ("Update now", "Zaktualizuj teraz"),
    ("Snapshot now", "Migawka teraz"),
    ("Keep the system as it is now.", "Zachowaj system w obecnym stanie."),
    ("Take snapshot", "Zrób migawkę"),
    ("Snapshots", "Migawki"),
    ("No snapshots yet", "Nie ma jeszcze migawek"),
    ("Not authorized.", "Brak uprawnień."),
    ("Stopped.", "Przerwano."),
    ("More settings", "Więcej ustawień"),
    ("Displays, Wi-Fi, Bluetooth, sound, keyboard, users", "Ekrany, Wi-Fi, Bluetooth, dźwięk, klawiatura, użytkownicy"),
    ("manual", "ręczna"),
    ("home", "pliki domowe"),
    ("pre-update", "przed aktualizacją"),
    ("rollback", "przed przywróceniem"),
    ("hourly", "co godzinę"),
    ("snapshot now", "migawka ręczna"),
    ("as installed", "po instalacji"),
    ("from Settings", "z Ustawień"),
    ("Version", "Wersja"),
    ("MIT licence", "Licencja MIT"),
    ("Support Iskra", "Wesprzyj Iskrę"),
    ("Pay what you want", "Zapłać, ile chcesz"),
    ("Iskra is free. If it is useful to you, $10, $20 or $30 helps it continue.", "Iskra jest darmowa. Jeśli ci się przydaje, 10, 20 lub 30 dolarów pomaga jej się rozwijać."),
    ("Donate", "Wesprzyj"),
    ("A monthly sponsorship.", "Wsparcie co miesiąc."),
    ("Sponsor", "Sponsoruj"),
];

#[cfg(test)]
mod tests {
    use super::*;

    /// Every `tr("…")` / `trf("…")` key in the sources has a Polish entry.
    #[test]
    fn every_key_has_a_polish_text() {
        fn walk(dir: &std::path::Path, out: &mut Vec<String>) {
            for e in std::fs::read_dir(dir).unwrap().flatten() {
                let p = e.path();
                if p.is_dir() {
                    walk(&p, out);
                } else if p.extension().is_some_and(|x| x == "rs") && !p.ends_with("i18n.rs") {
                    let src = std::fs::read_to_string(&p).unwrap();
                    for pre in ["tr(\"", "trf(\""] {
                        for (i, _) in src.match_indices(pre) {
                            if i > 0 && (src.as_bytes()[i - 1].is_ascii_alphanumeric() || src.as_bytes()[i - 1] == b'_') {
                                continue; // fn names like `str(`
                            }
                            let mut s = String::new();
                            let mut it = src[i + pre.len()..].chars();
                            while let Some(c) = it.next() {
                                match c {
                                    '\\' => s.extend(it.next().map(|n| if n == 'n' { '\n' } else { n })),
                                    '"' => break,
                                    c => s.push(c),
                                }
                            }
                            out.push(s);
                        }
                    }
                }
            }
        }
        let mut want = vec![];
        walk(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut want);
        assert!(want.len() > 10, "the scan found only {} keys", want.len());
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
