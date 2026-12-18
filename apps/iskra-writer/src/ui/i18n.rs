//! The UI language. English text is the key; `tr` gives the Polish text when `LANG` (or
//! `LC_ALL`, `LC_MESSAGES`) starts with `pl`, and the English text otherwise.
//!
//! Agent tools (`writer_action`) keep calling actions by their English label, so only what the
//! window shows goes through `tr`. Strings with a value use `{}`: `trf("Exported {}", &[path])`.
//! A test scans `src/ui/*.rs` for every `tr("…")` and `trf("…")` key and checks it has an entry.

use std::collections::HashMap;
use std::sync::LazyLock;

/// True when the UI is in Polish.
pub fn polish() -> bool {
    static PL: LazyLock<bool> = LazyLock::new(|| {
        ["LC_ALL", "LC_MESSAGES", "LANG"].iter().filter_map(|v| std::env::var(v).ok()).find(|v| !v.is_empty()).is_some_and(|v| v.to_lowercase().starts_with("pl"))
    });
    *PL
}

static TABLE: LazyLock<HashMap<&'static str, &'static str>> = LazyLock::new(|| PL.iter().copied().collect());

/// The text in the UI language.
pub fn tr(s: &'static str) -> &'static str {
    if polish() { TABLE.get(s).copied().unwrap_or(s) } else { s }
}

/// `tr` for a name from a document (a built-in style): unknown ones stay as they are.
pub fn tr_any(s: &str) -> &str {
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
    // Actions (ribbon, menus, tooltips)
    ("New", "Nowy"),
    ("Open", "Otwórz"),
    ("Save", "Zapisz"),
    ("Save as", "Zapisz jako"),
    ("Export PDF", "Eksportuj do PDF"),
    ("Export Markdown", "Eksportuj do Markdown"),
    ("Export plain text", "Eksportuj jako zwykły tekst"),
    ("Properties", "Właściwości"),
    ("Quit", "Zakończ"),
    ("Undo", "Cofnij"),
    ("Redo", "Ponów"),
    ("Cut", "Wytnij"),
    ("Copy", "Kopiuj"),
    ("Paste", "Wklej"),
    ("Paste as plain text", "Wklej jako zwykły tekst"),
    ("Select all", "Zaznacz wszystko"),
    ("Find", "Znajdź"),
    ("Replace", "Zamień"),
    ("Zoom in", "Powiększ"),
    ("Zoom out", "Pomniejsz"),
    ("Actual size", "Rozmiar rzeczywisty"),
    ("Bold", "Pogrubienie"),
    ("Italic", "Kursywa"),
    ("Underline", "Podkreślenie"),
    ("Strikethrough", "Przekreślenie"),
    ("Superscript", "Indeks górny"),
    ("Subscript", "Indeks dolny"),
    ("Clear formatting", "Wyczyść formatowanie"),
    ("Align left", "Do lewej"),
    ("Centre", "Do środka"),
    ("Align right", "Do prawej"),
    ("Justify", "Wyjustuj"),
    ("Bullets", "Punktory"),
    ("Numbering", "Numerowanie"),
    ("Increase indent", "Zwiększ wcięcie"),
    ("Decrease indent", "Zmniejsz wcięcie"),
    ("Normal", "Normalny"),
    ("Heading 1", "Nagłówek 1"),
    ("Heading 2", "Nagłówek 2"),
    ("Heading 3", "Nagłówek 3"),
    ("Page setup", "Układ strony"),
    ("Table", "Tabela"),
    ("Image", "Obraz"),
    ("Page break", "Podział strony"),
    ("Section break (next page)", "Podział sekcji (następna strona)"),
    ("Section break (continuous)", "Podział sekcji (ciągły)"),
    ("Footnote", "Przypis dolny"),
    ("Endnote", "Przypis końcowy"),
    ("Cross-reference", "Odwołanie"),
    ("Comment", "Komentarz"),
    ("Link", "Łącze"),
    ("Page number", "Numer strony"),
    ("Page count", "Liczba stron"),
    ("Table of contents", "Spis treści"),
    ("Header", "Nagłówek strony"),
    ("Footer", "Stopka"),
    ("Row above", "Wiersz powyżej"),
    ("Row below", "Wiersz poniżej"),
    ("Column left", "Kolumna z lewej"),
    ("Column right", "Kolumna z prawej"),
    ("Delete row", "Usuń wiersz"),
    ("Delete column", "Usuń kolumnę"),
    ("Delete table", "Usuń tabelę"),
    ("Merge cells", "Scal komórki"),
    ("Split cell", "Podziel komórkę"),
    ("Track changes", "Śledź zmiany"),
    ("Check spelling", "Sprawdź pisownię"),
    ("Show markup", "Pokaż zmiany"),
    ("Accept", "Zaakceptuj"),
    ("Reject", "Odrzuć"),
    ("Accept all", "Zaakceptuj wszystko"),
    ("Reject all", "Odrzuć wszystko"),
    ("Comments and changes", "Komentarze i zmiany"),
    ("Ask Iskra", "Zapytaj Iskrę"),
    ("Share", "Udostępnij"),
    ("New from template", "Nowy z szablonu"),
    ("Save as template", "Zapisz jako szablon"),
    ("Format painter", "Malarz formatów"),
    ("Change case", "Zmień wielkość liter"),
    ("Line spacing", "Odstępy między wierszami"),
    ("Symbol", "Symbol"),
    ("Text box", "Pole tekstowe"),
    ("Rectangle", "Prostokąt"),
    ("Ellipse", "Elipsa"),
    ("Equation", "Równanie"),
    ("Wrap text", "Zawijanie tekstu"),
    ("Wrap: in line with text", "Zawijanie: w tekście"),
    ("Wrap: square", "Zawijanie: kwadrat"),
    ("Wrap: tight", "Zawijanie: dopasowane"),
    ("Wrap: top and bottom", "Zawijanie: góra i dół"),
    // Tabs and AI chips
    ("Home", "Narzędzia główne"),
    ("Insert", "Wstawianie"),
    ("Layout", "Układ"),
    ("Review", "Recenzja"),
    ("View", "Widok"),
    ("Rewrite clearer", "Napisz jaśniej"),
    ("Shorten", "Skróć"),
    ("Translate", "Przetłumacz"),
    ("Fill the table", "Wypełnij tabelę"),
    // Ribbon groups
    ("Clipboard", "Schowek"),
    ("Font", "Czcionka"),
    ("Paragraph", "Akapit"),
    ("Styles", "Style"),
    ("Editing", "Edycja"),
    ("Pages", "Strony"),
    ("Tables", "Tabele"),
    ("Illustrations", "Ilustracje"),
    ("Links", "Łącza"),
    ("Comments", "Komentarze"),
    ("Header & footer", "Nagłówek i stopka"),
    ("References", "Odwołania"),
    ("Symbols", "Symbole"),
    ("Page", "Strona"),
    ("Breaks", "Podziały"),
    ("Proofing", "Sprawdzanie"),
    ("Tracking", "Śledzenie"),
    ("Changes", "Zmiany"),
    ("Zoom", "Powiększenie"),
    ("Show", "Pokaż"),
    ("Text colour", "Kolor tekstu"),
    ("Highlight", "Wyróżnienie"),
    ("No highlight", "Bez wyróżnienia"),
    ("Automatic", "Automatycznie"),
    ("Ruler", "Linijka"),
    // Menus
    ("File", "Plik"),
    ("Edit", "Edycja"),
    ("New from template…", "Nowy z szablonu…"),
    ("Open…", "Otwórz…"),
    ("Save as…", "Zapisz jako…"),
    ("Export", "Eksportuj"),
    ("PDF…", "PDF…"),
    ("Markdown…", "Markdown…"),
    ("Plain text…", "Zwykły tekst…"),
    ("Find…", "Znajdź…"),
    ("Replace…", "Zamień…"),
    // Languages
    ("Polish", "polski"),
    ("English (UK)", "angielski (UK)"),
    ("English (US)", "angielski (USA)"),
    ("German", "niemiecki"),
    ("French", "francuski"),
    ("Spanish", "hiszpański"),
    ("Czech", "czeski"),
    ("Slovak", "słowacki"),
    ("Ukrainian", "ukraiński"),
    ("Russian", "rosyjski"),
    ("Italian", "włoski"),
    // Status bar and title
    ("Untitled", "Bez tytułu"),
    ("Saved", "Zapisano"),
    ("Unsaved edits kept", "Niezapisane zmiany zachowane"),
    ("Page {} of {}", "Strona {} z {}"),
    ("{} words", "Wyrazów: {}"),
    ("{} words ({} selected)", "Wyrazów: {} (zaznaczono {})"),
    ("Track changes: on", "Śledzenie zmian: włączone"),
    ("Track changes: off", "Śledzenie zmian: wyłączone"),
    ("Editing header (Esc to leave)", "Edycja nagłówka (Esc kończy)"),
    ("Editing footer (Esc to leave)", "Edycja stopki (Esc kończy)"),
    ("Editing text box (Esc to leave)", "Edycja pola tekstowego (Esc kończy)"),
    ("Close   Esc", "Zamknij   Esc"),
    ("Close panel   Esc", "Zamknij panel   Esc"),
    // Statuses
    ("Exported {}", "Wyeksportowano {}"),
    ("Saved {}", "Zapisano {}"),
    ("New document from “{}”", "Nowy dokument z „{}”"),
    ("New document from {}", "Nowy dokument z {}"),
    ("Could not open {}: {}", "Nie można otworzyć {}: {}"),
    ("Opened {}", "Otwarto {}"),
    ("Tracking changes", "Śledzenie zmian włączone"),
    ("Not tracking changes", "Śledzenie zmian wyłączone"),
    ("Saved as template {}", "Zapisano jako szablon {}"),
    ("Could not save the template: {}", "Nie można zapisać szablonu: {}"),
    ("Select text to paint the formatting on", "Zaznacz tekst, na który skopiować formatowanie"),
    ("Not found", "Nie znaleziono"),
    ("Autosave failed: {}", "Autozapis nie powiódł się: {}"),
    ("Replaced {}", "Zamieniono: {}"),
    ("Recovered: save to keep it", "Odzyskano: zapisz, aby zachować"),
    ("Invalid regular expression: {}", "Nieprawidłowe wyrażenie regularne: {}"),
    // Find and replace
    ("Find and replace", "Znajdź i zamień"),
    ("Replace with", "Zamień na"),
    ("Match case", "Uwzględnij wielkość liter"),
    ("Whole word", "Całe wyrazy"),
    ("Regular expression", "Wyrażenie regularne"),
    ("1 match", "1 trafienie"),
    ("{} matches", "Trafień: {}"),
    ("Previous", "Poprzedni"),
    ("Next", "Następny"),
    ("Replace all", "Zamień wszystko"),
    // Review panel
    ("No comments. Select text and press Ctrl+Alt+M to add one.", "Brak komentarzy. Zaznacz tekst i naciśnij Ctrl+Alt+M, aby dodać."),
    ("  ·  resolved", "  ·  rozwiązany"),
    ("Reply", "Odpowiedz"),
    ("Reopen", "Otwórz ponownie"),
    ("Resolve", "Rozwiąż"),
    ("Delete", "Usuń"),
    // Page setup and properties
    ("Paper", "Papier"),
    ("Landscape", "Orientacja pozioma"),
    ("Top margin (cm)", "Margines górny (cm)"),
    ("Right margin (cm)", "Margines prawy (cm)"),
    ("Bottom margin (cm)", "Margines dolny (cm)"),
    ("Left margin (cm)", "Margines lewy (cm)"),
    ("Hyphenation", "Dzielenie wyrazów"),
    ("Edit header", "Edytuj nagłówek"),
    ("Edit footer", "Edytuj stopkę"),
    ("Title", "Tytuł"),
    ("Author", "Autor"),
    ("Subject", "Temat"),
    ("Keywords", "Słowa kluczowe"),
    ("Pages: {}\nWords: {}\nCharacters: {}\nParagraphs: {}", "Strony: {}\nWyrazy: {}\nZnaki: {}\nAkapity: {}"),
    // Dialogs
    ("Cancel", "Anuluj"),
    ("OK", "OK"),
    ("Insert table", "Wstaw tabelę"),
    ("Rows", "Wiersze"),
    ("Columns", "Kolumny"),
    ("New comment", "Nowy komentarz"),
    ("Add", "Dodaj"),
    ("Footnote text", "Tekst przypisu dolnego"),
    ("Endnote text", "Tekst przypisu końcowego"),
    ("Address for the selected text (empty removes the link).", "Adres dla zaznaczonego tekstu (puste usuwa łącze)."),
    ("Apply", "Zastosuj"),
    ("Save changes to “{}”?", "Zapisać zmiany w „{}”?"),
    ("Your changes will be lost if you don't save them.", "Zmiany zostaną utracone, jeśli ich nie zapiszesz."),
    ("Don't save", "Nie zapisuj"),
    ("Recover “{}”", "Odzyskaj „{}”"),
    ("Recover documents", "Odzyskaj dokumenty"),
    ("Iskra Writer closed before these documents were saved.", "Iskra Writer zamknął się, zanim zapisano te dokumenty."),
    ("Discard all", "Odrzuć wszystko"),
    ("Later", "Później"),
    ("No suggestions", "Brak podpowiedzi"),
    ("Add to dictionary", "Dodaj do słownika"),
    ("Text", "Tekst"),
    ("No headings to refer to.", "Brak nagłówków, do których można się odwołać."),
    ("Insert a heading's text or its page number. It stays current as the document changes.", "Wstaw tekst nagłówka lub numer jego strony. Aktualizuje się wraz ze zmianami w dokumencie."),
    ("Something went wrong", "Coś poszło nie tak"),
    // Panels
    ("Iskra", "Iskra"),
    ("the paragraph at the caret", "akapit z kursorem"),
    ("the selected text", "zaznaczony tekst"),
    ("Works on {}.", "Działa na: {}."),
    ("Thinking…", "Myślę…"),
    ("Ask Iskra about this document", "Zapytaj Iskrę o ten dokument"),
    // Templates
    ("My templates", "Moje szablony"),
    ("No templates of your own yet", "Nie masz jeszcze własnych szablonów"),
    ("Save a document with File › Save as template; it appears here (from {}). Word .dotx files there show up too.", "Zapisz dokument przez Plik › Zapisz jako szablon; pojawi się tutaj (z {}). Pliki .dotx programu Word też tu trafią."),
    ("New document", "Nowy dokument"),
    // File chooser
    ("Export as PDF", "Eksportuj do PDF"),
    ("Export as Markdown", "Eksportuj do Markdown"),
    ("Export as plain text", "Eksportuj jako zwykły tekst"),
    ("Insert image", "Wstaw obraz"),
    ("Open PDF", "Otwórz PDF"),
    ("Save PDF as", "Zapisz PDF jako"),
    ("Up", "W górę"),
    ("Home folder", "Katalog domowy"),
    ("File name", "Nazwa pliku"),
    // Template gallery and built-in style names
    ("Blank", "Puste"),
    ("Letters", "Listy"),
    ("CV", "CV"),
    ("Reports", "Raporty"),
    ("Business", "Firmowe"),
    ("School", "Szkolne"),
    ("Design", "Ozdobne"),
    ("Blank document", "Pusty dokument"),
    ("An empty A4 page.", "Pusta strona A4."),
    ("Letter (formal)", "List (oficjalny)"),
    ("A formal business letter with sender, recipient and subject line.", "Oficjalny list z nadawcą, odbiorcą i tematem."),
    ("Cover letter", "List motywacyjny"),
    ("A job application letter with a name banner and contact line.", "List do podania o pracę z nagłówkiem z nazwiskiem i danymi kontaktowymi."),
    ("CV — modern", "CV — nowoczesne"),
    ("Two-column CV with a tinted sidebar for contact details and skills.", "Dwukolumnowe CV z kolorowym paskiem na kontakt i umiejętności."),
    ("CV — classic", "CV — klasyczne"),
    ("A traditional one-column serif CV with dates aligned right.", "Tradycyjne jednokolumnowe CV z datami po prawej."),
    ("Report", "Raport"),
    ("Title page, headings, a data table and page numbers.", "Strona tytułowa, nagłówki, tabela z danymi i numery stron."),
    ("Newsletter", "Biuletyn"),
    ("A masthead, lead story and two columns of short items.", "Winieta, główny artykuł i dwie kolumny krótkich wiadomości."),
    ("Meeting notes", "Notatki ze spotkania"),
    ("Details, attendees, decisions and an action-item table.", "Szczegóły, uczestnicy, decyzje i tabela zadań."),
    ("Agenda", "Plan spotkania"),
    ("A timed meeting agenda with leads for each item.", "Plan spotkania z godzinami i osobami prowadzącymi."),
    ("Memo", "Notatka służbowa"),
    ("An internal memo with To / From / Date / Subject fields.", "Notatka wewnętrzna z polami Do / Od / Data / Temat."),
    ("Invoice", "Faktura"),
    ("An invoice with line items, VAT and totals.", "Faktura z pozycjami, VAT i sumami."),
    ("Quote / estimate", "Oferta / wycena"),
    ("A price quote with scope, line items, totals and terms.", "Wycena z zakresem prac, pozycjami, sumami i warunkami."),
    ("Essay", "Esej"),
    ("Double-spaced essay with a running header and references.", "Esej z podwójnym odstępem, nagłówkiem strony i bibliografią."),
    ("Thesis title page", "Strona tytułowa pracy"),
    ("A university thesis title page followed by an abstract page.", "Strona tytułowa pracy dyplomowej i strona ze streszczeniem."),
    ("Certificate", "Dyplom"),
    ("A landscape certificate with a framed, centred layout.", "Poziomy dyplom w ramce, wyśrodkowany."),
    ("Subtitle", "Podtytuł"),
    ("Quote", "Cytat"),
];

#[cfg(test)]
mod tests {
    use super::*;

    /// Every string literal inside a `tr(…)` or `trf(…)` call of the UI sources.
    fn keys(src: &str) -> Vec<String> {
        let b = src.as_bytes();
        let mut out = Vec::new();
        let mut i = 0;
        while i < b.len() {
            let call = (b[i..].starts_with(b"tr(") || b[i..].starts_with(b"trf(")) && (i == 0 || !(b[i - 1].is_ascii_alphanumeric() || b[i - 1] == b'_'));
            if !call {
                i += 1;
                continue;
            }
            let (mut j, mut depth) = (i + b[i..].iter().position(|&c| c == b'(').unwrap(), 0);
            while j < b.len() {
                match b[j] {
                    b'(' => depth += 1,
                    b')' => {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                    }
                    b'"' => {
                        let mut s = String::new();
                        j += 1;
                        while b[j] != b'"' {
                            if b[j] == b'\\' {
                                j += 1;
                                s.push(match b[j] { b'n' => '\n', c => c as char });
                            } else {
                                let c = src.get(j..).and_then(|t| t.chars().next()).unwrap();
                                s.push(c);
                                j += c.len_utf8() - 1;
                            }
                            j += 1;
                        }
                        out.push(s);
                    }
                    _ => {}
                }
                j += 1;
            }
            i = j;
        }
        out
    }

    #[test]
    fn every_ui_string_has_a_polish_entry() {
        let mut want: Vec<String> = Vec::new();
        for src in [include_str!("mod.rs"), include_str!("chrome.rs"), include_str!("files.rs"), include_str!("page.rs")] {
            want.extend(keys(src));
        }
        want.extend(super::super::chrome::actions().map(|(_, l)| l.to_string()));
        want.extend(super::super::chrome::AI_CHIPS.iter().map(|s| s.to_string()));
        want.extend(crate::templates::CATEGORIES.iter().map(|s| s.to_string()));
        want.extend(crate::templates::all().iter().flat_map(|t| [t.name.to_string(), t.description.to_string()]));
        assert!(want.len() > 150, "the scan found only {} keys", want.len());
        let missing: Vec<_> = want.iter().filter(|k| !k.is_empty() && !PL.iter().any(|(e, _)| e == k)).collect();
        assert!(missing.is_empty(), "no Polish entry for: {missing:?}");
    }

    #[test]
    fn the_table_is_clean() {
        let mut seen = std::collections::HashSet::new();
        for (e, p) in PL {
            assert!(seen.insert(*e), "{e:?} twice");
            assert_eq!(e.matches("{}").count(), p.matches("{}").count(), "placeholders differ in {e:?}");
            assert!(!p.is_empty());
        }
    }

    #[test]
    fn trf_fills_the_placeholders_in_order() {
        assert_eq!(trf("Page {} of {}", &["2", "9"]), if polish() { "Strona 2 z 9" } else { "Page 2 of 9" });
    }
}
