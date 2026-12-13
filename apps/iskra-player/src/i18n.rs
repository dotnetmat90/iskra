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

/// Polish: 1 plik; 2-4, 22-24 … pliki; the rest plików.
pub fn plural(n: usize, one: &'static str, few: &'static str, many: &'static str) -> &'static str {
    match n {
        1 => one,
        _ if (2..=4).contains(&(n % 10)) && !(12..=14).contains(&(n % 100)) => few,
        _ => many,
    }
}

pub fn songs(n: usize) -> String {
    if polish() { format!("{n} {}", plural(n, "utwór", "utwory", "utworów")) } else { format!("{n} songs") }
}

pub const PL: &[(&str, &str)] = &[
    ("Iskra Player", "Iskra Odtwarzacz"),
    ("missing seconds", "brak liczby sekund"),
    ("no such track", "nie ma takiego utworu"),
    ("no such album", "nie ma takiego albumu"),
    ("Add to queue", "Dodaj do kolejki"),
    ("{} more — search to narrow the list", "Jeszcze {} — wyszukaj, aby zawęzić listę"),
    ("Albums · {}", "Albumy · {}"),
    ("Play", "Odtwórz"),
    ("Albums", "Albumy"),
    ("Queue", "Kolejka"),
    ("Queue · {}", "Kolejka · {}"),
    ("Search music", "Szukaj muzyki"),
    ("Artists", "Wykonawcy"),
    ("Songs", "Utwory"),
    ("Play something calm", "Zagraj coś spokojnego"),
    ("Scan ~/Music", "Przeskanuj ~/Music"),
    ("Read ~/Music again", "Wczytaj ~/Music ponownie"),
    ("Nothing playing", "Nic nie gra"),
    ("Shuffle", "Losowo"),
    ("Previous", "Poprzedni"),
    ("Pause (Space)", "Wstrzymaj (spacja)"),
    ("Play (Space)", "Odtwórz (spacja)"),
    ("Next", "Następny"),
    ("Repeat: off", "Powtarzanie: wyłączone"),
    ("Repeat: all", "Powtarzanie: wszystkie"),
    ("Repeat: one", "Powtarzanie: jeden"),
    ("The music library is empty.", "Biblioteka muzyki jest pusta."),
    ("Added {} to the queue", "Dodano {} do kolejki"),
    ("That track is playing; skip it instead", "Ten utwór właśnie gra; możesz go pominąć"),
    ("The AI found nothing that fits.", "AI nie znalazło nic pasującego."),
    ("Reading your music…", "Wczytywanie muzyki…"),
    ("No music yet. Put songs (MP3, FLAC, M4A, Ogg, WAV) in {}.", "Nie ma jeszcze muzyki. Umieść utwory (MP3, FLAC, M4A, Ogg, WAV) w {}."),
    ("No such album", "Nie ma takiego albumu"),
    ("The queue is empty. Play an album, or add songs with +.", "Kolejka jest pusta. Odtwórz album albo dodaj utwory przyciskiem +."),
    ("Remove from the queue", "Usuń z kolejki"),
    ("Unknown artist", "Nieznany wykonawca"),
    ("Unknown album", "Nieznany album"),
    ("cannot read: {}", "nie można odczytać: {}"),
    ("no audio track", "brak ścieżki dźwiękowej"),
    ("unknown sample rate", "nieznana częstotliwość próbkowania"),
    ("unsupported codec: {}", "nieobsługiwany kodek: {}"),
    ("no sound server (pipewire-pulse) found", "nie znaleziono serwera dźwięku (pipewire-pulse)"),
    ("sound server: {}", "serwer dźwięku: {}"),
    ("sound: {}", "dźwięk: {}"),
    ("seek: {}", "przewijanie: {}"),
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
        for src in [include_str!("main.rs"), include_str!("library.rs"), include_str!("audio.rs"), include_str!("mpris.rs")] {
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

    #[test]
    fn plurals() {
        for (n, want) in [(0, "c"), (1, "a"), (2, "b"), (4, "b"), (5, "c"), (12, "c"), (14, "c"), (21, "c"), (22, "b"), (112, "c")] {
            assert_eq!(plural(n, "a", "b", "c"), want, "{n}");
        }
    }
}
