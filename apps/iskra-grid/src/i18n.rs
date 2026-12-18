//! The UI language. English text is the key; `tr` gives the Polish text when `LANG` (or
//! `LC_ALL`, `LC_MESSAGES`) starts with `pl`, and the English text otherwise. Agent tools keep
//! using the English labels. A test scans the sources for every `tr("…")` and checks it has a
//! Polish entry.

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

pub const PL: &[(&str, &str)] = &[
    ("Up", "W górę"),
    ("Home folder", "Folder domowy"),
    ("File name", "Nazwa pliku"),
    ("Save", "Zapisz"),
    ("Cancel", "Anuluj"),
    ("Open", "Otwórz"),
    ("Save as", "Zapisz jako"),
    ("Household budget", "Budżet domowy"),
    ("Invoice", "Faktura"),
    ("Timesheet", "Karta czasu pracy"),
    ("Grade book", "Dziennik ocen"),
    ("Category", "Kategoria"),
    ("Planned", "Planowane"),
    ("Actual", "Rzeczywiste"),
    ("Difference", "Różnica"),
    ("Income", "Przychody"),
    ("Salary", "Wynagrodzenie"),
    ("Other income", "Inne przychody"),
    ("Total income", "Suma przychodów"),
    ("Expenses", "Wydatki"),
    ("Rent", "Czynsz"),
    ("Utilities", "Media"),
    ("Food", "Jedzenie"),
    ("Transport", "Transport"),
    ("Insurance", "Ubezpieczenia"),
    ("Leisure", "Rozrywka"),
    ("Total expenses", "Suma wydatków"),
    ("Balance", "Saldo"),
    ("Invoice number", "Numer faktury"),
    ("Date", "Data"),
    ("Bill to", "Nabywca"),
    ("Description", "Opis"),
    ("Quantity", "Ilość"),
    ("Unit price", "Cena jednostkowa"),
    ("Amount", "Kwota"),
    ("Consulting", "Doradztwo"),
    ("Design work", "Prace projektowe"),
    ("Hosting", "Hosting"),
    ("Subtotal", "Suma częściowa"),
    ("VAT rate", "Stawka VAT"),
    ("VAT", "VAT"),
    ("Total due", "Do zapłaty"),
    ("Employee", "Pracownik"),
    ("Week", "Tydzień"),
    ("Day", "Dzień"),
    ("From", "Od"),
    ("To", "Do"),
    ("Break (h)", "Przerwa (godz.)"),
    ("Hours", "Godziny"),
    ("Monday", "Poniedziałek"),
    ("Tuesday", "Wtorek"),
    ("Wednesday", "Środa"),
    ("Thursday", "Czwartek"),
    ("Friday", "Piątek"),
    ("Saturday", "Sobota"),
    ("Sunday", "Niedziela"),
    ("Total hours", "Suma godzin"),
    ("Rate per hour", "Stawka godzinowa"),
    ("Pay", "Wypłata"),
    ("Student", "Uczeń"),
    ("Homework", "Prace domowe"),
    ("Midterm", "Sprawdzian"),
    ("Final exam", "Egzamin końcowy"),
    ("Total", "Razem"),
    ("Grade", "Ocena"),
    ("Weight", "Waga"),
    ("Class average", "Średnia klasy"),
    ("Chart not shown", "Wykres nie jest wyświetlany"),
    ("Iskra Grid", "Iskra Grid"),
    ("Undo", "Cofnij"),
    ("Redo", "Ponów"),
    ("Bold", "Pogrubienie"),
    ("Italic", "Kursywa"),
    ("Underline", "Podkreślenie"),
    ("Clear cells", "Wyczyść komórki"),
    ("Add sheet", "Dodaj arkusz"),
    ("Rename sheet", "Zmień nazwę arkusza"),
    ("Delete sheet", "Usuń arkusz"),
    ("Cell", "Komórka"),
    ("Type a value or a formula", "Wpisz wartość lub formułę"),
    ("Sheet name", "Nazwa arkusza"),
    ("Sheet{}", "Arkusz{}"),
    ("Series{}", "Seria{}"),
    ("Sum {}", "Suma {}"),
    ("Average {}", "Średnia {}"),
    ("Count {}", "Liczba {}"),
    ("Select all", "Zaznacz wszystko"),
    ("Sort A to Z", "Sortuj od A do Z"),
    ("Sort Z to A", "Sortuj od Z do A"),
    ("Filter", "Filtr"),
    ("Filter {}", "Filtr {}"),
    ("Freeze top row", "Zablokuj górny wiersz"),
    ("Freeze first column", "Zablokuj pierwszą kolumnę"),
    ("Filter this column: text, >5 or <5", "Filtruj kolumnę: tekst, >5 lub <5"),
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
                            if i > 0 && src.as_bytes()[i - 1].is_ascii_alphanumeric() {
                                continue; // fn names like `str(`
                            }
                            let rest = &src[i + pre.len()..];
                            if let Some(end) = rest.find('"') {
                                out.push(rest[..end].to_string());
                            }
                        }
                    }
                }
            }
        }
        let mut want = vec![];
        walk(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut want);
        assert!(want.len() > 8, "the scan found only {} keys", want.len());
        let missing: Vec<_> = want.iter().filter(|k| !PL.iter().any(|(e, _)| e == k)).collect();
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
}
