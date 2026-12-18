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

/// An error from the library or the file system: a known message, or a known "what: why" start.
pub fn tr_err(e: &str) -> String {
    let known = |s: &str| if polish() { TABLE.get(s).map(|p| p.to_string()) } else { None };
    known(e).or_else(|| e.split_once(": ").and_then(|(what, why)| Some(format!("{}: {why}", known(what)?)))).unwrap_or_else(|| e.into())
}

/// Polish has three forms: 1 "strona", 2–4 "strony" (not 12–14), the rest "stron".
pub fn plural(n: usize, one: &'static str, few: &'static str, many: &'static str) -> &'static str {
    match (n, n % 10, n % 100) {
        (1, _, _) => one,
        (_, 2..=4, r) if !(12..=14).contains(&r) => few,
        _ => many,
    }
}

/// "1 page", "5 pages", "22 strony".
pub fn count(n: usize, en: [&'static str; 2], pl: [&'static str; 3]) -> String {
    let word = if polish() { plural(n, pl[0], pl[1], pl[2]) } else { en[usize::from(n != 1)] };
    format!("{n} {word}")
}

pub const PL: &[(&str, &str)] = &[
    ("Error", "Błąd"),
    ("Open a PDF", "Otwórz plik PDF"),
    ("Open a PDF (Ctrl+O)", "Otwórz plik PDF (Ctrl+O)"),
    ("No PDF open", "Nie otwarto żadnego pliku PDF"),
    ("Opening…", "Otwieranie…"),
    ("Print to file", "Drukuj do pliku"),
    ("Saves the document as a PDF file.", "Zapisuje dokument jako plik PDF."),
    ("File", "Plik"),
    ("Save", "Zapisz"),
    ("Cancel", "Anuluj"),
    ("Note on page {}", "Notatka na stronie {}"),
    ("Write a note", "Napisz notatkę"),
    ("Add note", "Dodaj notatkę"),
    ("Cannot open {}: {}", "Nie można otworzyć {}: {}"),
    ("Not saved yet: Save (Ctrl+S) writes your marks into the PDF", "Jeszcze nie zapisano: Zapisz (Ctrl+S) zapisuje Twoje zaznaczenia w pliku PDF"),
    ("No text there to highlight", "Nie ma tu tekstu do zakreślenia"),
    ("Saved {} into the PDF", "Zapisano w pliku PDF: {}"),
    ("Opening the text in Iskra Writer…", "Otwieranie tekstu w Iskra Writer…"),
    ("Summary", "Podsumowanie"),
    ("Add your AI key in Settings › AI", "Dodaj klucz AI w Ustawienia › AI"),
    ("This PDF has no text to summarize (it may be scanned images).", "W tym pliku PDF nie ma tekstu do podsumowania (to mogą być skany)."),
    ("Copied the text of page {}", "Skopiowano tekst strony {}"),
    ("Saved {}", "Zapisano {}"),
    ("{} matches for “{}”", "Dla „{}” trafień: {}"),
    ("Fit", "Dopasuj"),
    ("Fit page", "Dopasuj stronę"),
    ("Fit width (Ctrl+0)", "Dopasuj szerokość (Ctrl+0)"),
    ("Find (Ctrl+F)", "Znajdź (Ctrl+F)"),
    ("Zoom out (Ctrl+-)", "Pomniejsz (Ctrl+-)"),
    ("Zoom in (Ctrl+=)", "Powiększ (Ctrl+=)"),
    ("Highlight", "Zakreśl"),
    ("Drag over text to highlight it (H)", "Przeciągnij po tekście, aby go zakreślić (H)"),
    ("Note", "Notatka"),
    ("Click on a page to add a note (N)", "Kliknij na stronie, aby dodać notatkę (N)"),
    ("Sign", "Podpisz"),
    ("Draw your signature on a page", "Narysuj swój podpis na stronie"),
    ("Edit in Writer", "Edytuj w Writerze"),
    ("Open the text in Iskra Writer", "Otwórz tekst w Iskra Writer"),
    ("Summarize", "Podsumuj"),
    ("Summarize the document with AI", "Podsumuj dokument za pomocą AI"),
    ("Undo the last mark (Ctrl+Z)", "Cofnij ostatnie zaznaczenie (Ctrl+Z)"),
    ("Write the marks into the PDF (Ctrl+S)", "Zapisz zaznaczenia w pliku PDF (Ctrl+S)"),
    ("Dark pages (D)", "Ciemne strony (D)"),
    ("Print to file (Ctrl+P)", "Drukuj do pliku (Ctrl+P)"),
    ("Pages (F9)", "Strony (F9)"),
    ("Outline and notes", "Spis treści i notatki"),
    ("Page {} of {}", "Strona {} z {}"),
    (" · match {} of {}", " · trafienie {} z {}"),
    (" · working…", " · pracuję…"),
    (" · drag over text to highlight it, Esc to stop", " · przeciągnij po tekście, aby go zakreślić, Esc kończy"),
    (" · click where the note goes, Esc to stop", " · kliknij, gdzie ma być notatka, Esc kończy"),
    (" · draw your signature with the mouse or pen, Esc to stop", " · narysuj podpis myszą lub rysikiem, Esc kończy"),
    ("Text of page {}", "Tekst strony {}"),
    ("Close (Esc)", "Zamknij (Esc)"),
    ("Select text and press Ctrl+C, or copy the whole page.", "Zaznacz tekst i naciśnij Ctrl+C albo skopiuj całą stronę."),
    ("Copy page text", "Kopiuj tekst strony"),
    ("Outline", "Spis treści"),
    ("Page text, to select and copy (T)", "Tekst strony do zaznaczania i kopiowania (T)"),
    ("This document has no outline.", "Ten dokument nie ma spisu treści."),
    ("Your marks", "Twoje zaznaczenia"),
    ("Highlighted", "Zakreślenie"),
    ("Signature", "Podpis"),
    ("p. {}", "s. {}"),
    (" · new", " · nowe"),
    ("Summarize this document", "Podsumuj ten dokument"),
    ("(from PDF)", "(z PDF)"),
    ("Document", "Dokument"),
    ("the PDF could not be read", "nie udało się odczytać pliku PDF"),
    ("the PDF is encrypted with a password", "plik PDF jest zaszyfrowany hasłem"),
    ("not a valid PDF", "to nie jest prawidłowy plik PDF"),
    ("cannot read the PDF to save into it", "nie można odczytać pliku PDF, aby w nim zapisać"),
    ("the PDF is encrypted; marks cannot be saved into it", "plik PDF jest zaszyfrowany; nie można w nim zapisać zaznaczeń"),
    ("that is the open file", "to jest otwarty plik"),
    ("cannot write a text copy next to the PDF or in ~/Documents", "nie można zapisać kopii tekstowej obok pliku PDF ani w ~/Documents"),
    ("cannot start Iskra Writer", "nie można uruchomić Iskra Writer"),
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

    #[test]
    fn polish_plurals() {
        for (n, w) in [(0, "c"), (1, "a"), (2, "b"), (4, "b"), (5, "c"), (12, "c"), (14, "c"), (21, "c"), (22, "b"), (112, "c")] {
            assert_eq!(plural(n, "a", "b", "c"), w, "{n}");
        }
    }
}
