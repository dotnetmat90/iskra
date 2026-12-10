//! The UI language. English text is the key; `tr` gives the Polish text when `LANG` (or
//! `LC_ALL`, `LC_MESSAGES`) starts with `pl`, and the English text otherwise. A test scans
//! `src/ui/*.rs` and `src/render.rs` for every `tr("…")` key and checks it has an entry.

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
    ("Open", "Otwórz"),
    ("Save", "Zapisz"),
    ("Present", "Pokaż"),
    ("Present on", "Pokaż na ekranie"),
    ("Screen", "Ekran"),
    ("No screen to present on.", "Brak ekranu do pokazu."),
    ("End of the presentation", "Koniec prezentacji"),
    ("Next", "Następny"),
    ("No notes for this slide.", "Brak notatek do tego slajdu."),
    ("Export PDF", "Eksportuj do PDF"),
    ("Saved {}", "Zapisano {}"),
    ("Could not save: {}", "Nie udało się zapisać: {}"),
    ("Exported {}", "Wyeksportowano {}"),
    ("Could not export: {}", "Nie udało się wyeksportować: {}"),
    ("New", "Nowa"),
    ("Undo", "Cofnij"),
    ("Redo", "Ponów"),
    ("Add slide", "Dodaj slajd"),
    ("Duplicate slide", "Powiel slajd"),
    ("Delete slide", "Usuń slajd"),
    ("Text box", "Pole tekstowe"),
    ("Picture", "Obraz"),
    ("Rectangle", "Prostokąt"),
    ("Rounded rectangle", "Zaokrąglony prostokąt"),
    ("Ellipse", "Elipsa"),
    ("Line", "Linia"),
    ("Arrow", "Strzałka"),
    ("Edit", "Edycja"),
    ("Sorter", "Sortownik"),
    ("Slide size", "Rozmiar slajdu"),
    ("Widescreen 16:9", "Panoramiczny 16:9"),
    ("Standard 4:3", "Standardowy 4:3"),
    ("Layouts", "Układy"),
    ("Text", "Tekst"),
    ("Notes", "Notatki"),
    ("Delete", "Usuń"),
    ("Send to back", "Na spód"),
    ("Bring to front", "Na wierzch"),
    ("Slide {} of {}", "Slajd {} z {}"),
    ("edits not saved", "zmiany niezapisane"),
    ("Click to add a title", "Kliknij, aby dodać tytuł"),
    ("Click to add a subtitle", "Kliknij, aby dodać podtytuł"),
    ("Click to add text", "Kliknij, aby dodać tekst"),
    ("Open a presentation", "Otwórz prezentację"),
    ("This slide could not be read; it is kept as it is.", "Tego slajdu nie udało się odczytać; zostaje bez zmian."),
    ("Select a shape to edit its text.", "Zaznacz kształt, aby edytować jego tekst."),
    ("Add notes for the presenter", "Dodaj notatki prelegenta"),
    ("Slide size changed", "Zmieniono rozmiar slajdu"),
    ("Could not open: {}", "Nie można otworzyć: {}"),
    ("Title Slide", "Slajd tytułowy"),
    ("Title and Content", "Tytuł i zawartość"),
    ("Section Header", "Nagłówek sekcji"),
    ("Two Content", "Dwie zawartości"),
    ("Title Only", "Tylko tytuł"),
    ("Blank", "Pusty"),
    ("Move slide earlier", "Przesuń slajd wcześniej"),
    ("Move slide later", "Przesuń slajd później"),
    ("Drag a slide to move it", "Przeciągnij slajd, aby go przenieść"),
    ("Slide {}", "Slajd {}"),
    ("Cancel", "Anuluj"),
    ("Untitled", "Bez tytułu"),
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
        for src in [include_str!("ui/mod.rs"), include_str!("ui/present.rs"), include_str!("render.rs")] {
            want.extend(keys(src));
        }
        want.extend(crate::themes::layout_names().iter().map(|s| s.to_string()));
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
