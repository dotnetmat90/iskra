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

pub fn photos(n: usize) -> String {
    if polish() { format!("{n} {}", plural(n, "zdjęcie", "zdjęcia", "zdjęć")) } else { format!("{n} photos") }
}

pub fn similar(n: usize) -> String {
    if polish() {
        format!("{n} {}", plural(n, "podobne zdjęcie", "podobne zdjęcia", "podobnych zdjęć"))
    } else {
        format!("{n} similar photo{}", if n == 1 { "" } else { "s" })
    }
}

pub const PL: &[(&str, &str)] = &[
    ("Iskra Photos", "Iskra Zdjęcia"),
    ("{} · {} of {}", "{} · {} z {}"),
    ("Error: ", "Błąd: "),
    ("Open a picture", "Otwórz obraz"),
    ("No other app opens this kind of file.", "Żadna inna aplikacja nie otwiera takich plików."),
    ("Open with", "Otwórz za pomocą"),
    ("Cancel", "Anuluj"),
    ("{} does not exist", "{} nie istnieje"),
    ("No pictures in {}", "Brak zdjęć w {}"),
    ("Cannot open {}: {}", "Nie można otworzyć {}: {}"),
    ("Saved {}", "Zapisano {}"),
    ("Cannot move to trash: {}", "Nie można przenieść do kosza: {}"),
    ("Moved {} to the trash", "Przeniesiono {} do kosza"),
    ("No more pictures here", "Nie ma tu więcej zdjęć"),
    ("Set as wallpaper", "Ustaw jako tapetę"),
    ("Describe this photo", "Opisz to zdjęcie"),
    ("cannot read this picture", "nie można odczytać tego obrazu"),
    ("Best 10 for an album", "10 najlepszych do albumu"),
    ("There is only one photo in this folder.", "W tym folderze jest tylko jedno zdjęcie."),
    ("The AI picked no photos.", "AI nie wybrało żadnych zdjęć."),
    ("The filmstrip shows the {} picks.", "Wybrane zdjęcia na pasku miniatur: {}."),
    ("Looking for similar photos…", "Szukam podobnych zdjęć…"),
    ("cannot read this picture to compare it", "nie można odczytać tego obrazu, aby go porównać"),
    ("No similar photos in this folder", "Brak podobnych zdjęć w tym folderze"),
    ("Similar to {}", "Podobne do {}"),
    ("Opening…", "Otwieranie…"),
    ("No photo open", "Nie otwarto zdjęcia"),
    ("Open a folder of photos to browse them, or drop one on Iskra Photos.", "Otwórz folder ze zdjęciami, aby je przeglądać, albo upuść zdjęcie na Iskra Zdjęcia."),
    ("Open a folder", "Otwórz folder"),
    ("Folder", "Folder"),
    ("Open a picture or folder (Ctrl+O)", "Otwórz obraz lub folder (Ctrl+O)"),
    ("Previous (Left)", "Poprzednie (strzałka w lewo)"),
    ("Next (Right)", "Następne (strzałka w prawo)"),
    ("Rotate", "Obróć"),
    ("Rotate right (Ctrl+R)", "Obróć w prawo (Ctrl+R)"),
    ("Crop", "Przytnij"),
    ("Crop and flip (C)", "Przytnij i odbij (C)"),
    ("Slideshow", "Pokaz slajdów"),
    ("Slideshow (F5)", "Pokaz slajdów (F5)"),
    ("Find similar", "Znajdź podobne"),
    ("Photos in this folder that look like this one", "Zdjęcia w tym folderze podobne do tego"),
    ("Save", "Zapisz"),
    ("Save the edits (Ctrl+S)", "Zapisz zmiany (Ctrl+S)"),
    ("Actual size (1)", "Rozmiar rzeczywisty (1)"),
    ("Fit to window (0)", "Dopasuj do okna (0)"),
    ("Details (I)", "Szczegóły (I)"),
    ("Move to trash", "Przenieś do kosza"),
    ("Move to trash (Delete)", "Przenieś do kosza (Delete)"),
    ("Crop to", "Przytnij do"),
    ("Square", "Kwadrat"),
    ("Rotate left (Ctrl+L)", "Obróć w lewo (Ctrl+L)"),
    ("Flip horizontally", "Odbij w poziomie"),
    ("Flip vertically", "Odbij w pionie"),
    ("Undo edits", "Cofnij zmiany"),
    ("Done", "Gotowe"),
    ("Show all photos", "Pokaż wszystkie zdjęcia"),
    ("Details", "Szczegóły"),
    ("File", "Plik"),
    ("Name", "Nazwa"),
    ("Size", "Rozmiar"),
    ("Dimensions", "Wymiary"),
    ("Format", "Format"),
    ("{} (frames: {})", "{} (klatki: {})"),
    ("Edits", "Zmiany"),
    ("Not saved yet (Ctrl+S saves, Ctrl+Z undoes)", "Niezapisane (Ctrl+S zapisuje, Ctrl+Z cofa)"),
    ("Camera", "Aparat"),
    ("Open with…", "Otwórz za pomocą…"),
    ("No photo open.", "Nie otwarto zdjęcia."),
    ("Ask AI", "Zapytaj AI"),
    ("no file name", "brak nazwy pliku"),
    ("the desktop cannot show .{} pictures as wallpaper (use JPEG, PNG or WebP)", "pulpit nie obsługuje tapet w formacie .{} (użyj JPEG, PNG lub WebP)"),
    ("empty SVG", "pusty plik SVG"),
    ("bad SVG raster", "nie udało się narysować pliku SVG"),
    ("no frames", "brak klatek"),
    ("Saving animated WebP is not supported; the file was not changed", "Zapisywanie animowanych WebP nie jest obsługiwane; plik nie został zmieniony"),
    ("Date taken", "Data wykonania"),
    ("Camera maker", "Producent aparatu"),
    ("Camera model", "Model aparatu"),
    ("Lens", "Obiektyw"),
    ("Exposure", "Czas naświetlania"),
    ("F-stop", "Przysłona"),
    ("ISO", "ISO"),
    ("Focal length", "Ogniskowa"),
    ("Flash", "Lampa błyskowa"),
    ("Author", "Autor"),
    ("Copyright", "Prawa autorskie"),
    ("Software", "Oprogramowanie"),
    ("Location", "Lokalizacja"),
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
        for src in [include_str!("main.rs"), include_str!("desk.rs"), include_str!("pic.rs")] {
            want.extend(keys(src));
        }
        // The EXIF labels reach `tr` through a variable.
        for line in include_str!("pic.rs").lines().filter(|l| l.trim_start().starts_with("(Tag::")) {
            want.extend(line.split('"').nth(1).map(String::from));
        }
        want.push("Location".into());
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
