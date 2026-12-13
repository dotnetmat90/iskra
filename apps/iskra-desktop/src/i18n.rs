//! The UI language. English text is the key; `tr` gives the Polish text when `LC_ALL`,
//! `LC_MESSAGES` or `LANG` (the first non-empty one) starts with `pl`, and the English text
//! otherwise. A test checks that every `tr("…")` key of the panel has an entry.

use std::sync::LazyLock;

pub fn polish() -> bool {
    static PL: LazyLock<bool> = LazyLock::new(|| {
        ["LC_ALL", "LC_MESSAGES", "LANG"].iter().filter_map(|v| std::env::var(v).ok()).find(|v| !v.is_empty()).is_some_and(|v| v.to_lowercase().starts_with("pl"))
    });
    *PL
}

fn lookup(s: &str) -> Option<&'static str> {
    // ponytail: a linear scan of a short table, a few dozen times a redraw.
    PL.iter().find(|(e, _)| *e == s).map(|(_, p)| *p)
}

/// Takes runtime strings too (names from runner.rs); one without an entry stays as it is.
pub fn tr(s: &str) -> &str {
    if polish() { lookup(s).unwrap_or(s) } else { s }
}

/// `tr`, then each `{}` replaced by the next argument.
pub fn trf(s: &str, args: &[&str]) -> String {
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

/// The Polish form for `n`: 1 plik, 2 pliki, 5 plików.
pub fn plural<'a>(n: usize, one: &'a str, few: &'a str, many: &'a str) -> &'a str {
    match (n, n % 10, n % 100) {
        (1, ..) => one,
        (_, 2..=4, h) if !(12..=14).contains(&h) => few,
        _ => many,
    }
}

/// "3 windows" on a tile's card.
pub fn windows(n: usize) -> String {
    match (polish(), n) {
        (true, _) => format!("{n} {}", plural(n, "okno", "okna", "okien")),
        (false, 1) => "1 window".to_string(),
        (false, _) => format!("{n} windows"),
    }
}

/// A number's decimal point, as the language writes it.
pub fn decimal(s: String) -> String {
    if polish() { s.replace('.', ",") } else { s }
}

/// The calendar's month names and weekday columns (keys for `tr`).
pub const MONTHS: [&str; 12] = [
    "January", "February", "March", "April", "May", "June", "July", "August", "September", "October",
    "November", "December",
];
pub const WEEK: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];

/// The clock's date, "Sun 13 Dec": `weekday` 0 = Monday, `month` 0 = January.
pub fn short_date(weekday: usize, day: i64, month: usize, pl: bool) -> String {
    if pl {
        const DAYS: [&str; 7] = ["pon.", "wt.", "śr.", "czw.", "pt.", "sob.", "niedz."];
        const SHORT: [&str; 12] = ["sty", "lut", "mar", "kwi", "maj", "cze", "lip", "sie", "wrz", "paź", "lis", "gru"];
        format!("{} {day} {}", DAYS[weekday], SHORT[month])
    } else {
        format!("{} {day} {}", WEEK[weekday], &MONTHS[month][..3])
    }
}

pub const PL: &[(&str, &str)] = &[
    // The calendar.
    ("January", "Styczeń"),
    ("February", "Luty"),
    ("March", "Marzec"),
    ("April", "Kwiecień"),
    ("May", "Maj"),
    ("June", "Czerwiec"),
    ("July", "Lipiec"),
    ("August", "Sierpień"),
    ("September", "Wrzesień"),
    ("October", "Październik"),
    ("November", "Listopad"),
    ("December", "Grudzień"),
    ("Mon", "Pn"),
    ("Tue", "Wt"),
    ("Wed", "Śr"),
    ("Thu", "Cz"),
    ("Fri", "Pt"),
    ("Sat", "So"),
    ("Sun", "Nd"),
    // History.
    ("open now", "teraz otwarte"),
    ("closed just now", "zamknięto przed chwilą"),
    ("closed {} min ago", "zamknięto {} min temu"),
    ("closed {} h ago", "zamknięto {} godz. temu"),
    ("closed 1 d ago", "zamknięto 1 dzień temu"),
    ("closed {} d ago", "zamknięto {} dni temu"),
    ("History", "Historia"),
    ("History is recording. Click to pause.", "Historia jest zapisywana. Kliknij, aby wstrzymać."),
    ("History is paused: nothing is recorded. Click to resume.", "Historia jest wstrzymana: nic nie jest zapisywane. Kliknij, aby wznowić."),
    // Apps under a plain name.
    ("Files", "Pliki"),
    ("Terminal", "Terminal"),
    ("Text Editor", "Edytor tekstu"),
    // The top bar and the taskbar.
    ("Desktop", "Pulpit"),
    ("Processes", "Procesy"),
    ("Name", "Nazwa"),
    ("Memory", "Pamięć"),
    ("End", "Zakończ"),
    ("Starting {}…", "Uruchamianie: {}…"),
    ("Listening", "Słucham"),
    ("Not running", "Nie działa"),
    ("Click to open", "Kliknij, aby otworzyć"),
    ("Open", "Otwórz"),
    ("New window", "Nowe okno"),
    ("Run on discrete GPU", "Uruchom na mocnym GPU"),
    ("Restore", "Przywróć"),
    ("Minimise", "Minimalizuj"),
    ("Close", "Zamknij"),
    ("Close all windows", "Zamknij wszystkie okna"),
    // The panel's settings.
    ("Reset", "Przywróć domyślne"),
    ("Taskbar", "Pasek zadań"),
    ("Height", "Wysokość"),
    ("Background", "Krycie tła"),
    ("Colour", "Kolor"),
    ("Blur behind it", "Rozmycie pod spodem"),
    ("Top bar with CPU, memory and processes", "Górny pasek z CPU, pamięcią i procesami"),
    // The AI panel.
    ("Assistant", "Asystent"),
    ("not set up", "nieskonfigurowany"),
    ("New chat", "Nowy czat"),
    ("AI settings", "Ustawienia AI"),
    ("Open Settings › AI", "Otwórz Ustawienia › AI"),
    ("Connect an AI", "Podłącz AI"),
    ("Choose a provider in Settings: Anthropic, OpenAI, Mistral, another one, or a model on this computer. Nothing is sent anywhere until you do.", "Wybierz dostawcę w Ustawieniach: Anthropic, OpenAI, Mistral, inny albo model na tym komputerze. Do tego czasu nic nie jest nigdzie wysyłane."),
    ("Your key is kept on this computer, in ~/.config/iskra/keys, which only your user can read. It is only sent to the provider you chose.", "Klucz zostaje na tym komputerze, w ~/.config/iskra/keys, który może czytać tylko Twój użytkownik. Trafia wyłącznie do wybranego dostawcy."),
    ("Ask anything", "Zapytaj o cokolwiek"),
    ("The assistant can see and use the desktop only through its tools, and only if the model can call tools. What you write here is sent to the provider you chose in Settings › AI, unless it is a model on this computer.", "Asystent widzi pulpit i korzysta z niego tylko przez swoje narzędzia, i tylko gdy model potrafi ich używać. To, co tu napiszesz, trafia do dostawcy wybranego w Ustawienia › AI, chyba że to model na tym komputerze."),
    ("Thinking…", "Myślę…"),
    ("Ask the assistant", "Zapytaj asystenta"),
    ("The assistant gave no answer.", "Asystent nie dał odpowiedzi."),
    ("The assistant declined to answer this.", "Asystent odmówił odpowiedzi na to pytanie."),
    ("The answer reached its length limit, or this chat is too long. Start a new one if it happens again.", "Odpowiedź osiągnęła limit długości albo ten czat jest za długi. Jeśli to się powtórzy, zacznij nowy."),
    // The power menu and the session.
    ("Lock", "Zablokuj"),
    ("Sleep", "Uśpij"),
    ("Log out", "Wyloguj"),
    ("Restart", "Uruchom ponownie"),
    ("Shut down", "Wyłącz"),
    ("Take a screenshot", "Zrób zrzut ekranu"),
    // The Hub.
    ("Ask, find a file or app, or type > for a command", "Zapytaj, znajdź plik lub aplikację, > to polecenie"),
    ("Enter", "Enter"),
    ("Pick up where you left off", "Wróć do pracy"),
    ("Pinned", "Przypięte"),
    ("Summarize what I did today", "Podsumuj mój dzień"),
    ("Where was I in {}?", "Na czym stanęło w „{}”?"),
    ("Tidy my Downloads folder", "Posprzątaj folder Pobrane"),
    ("For right now", "Na teraz"),
    ("user", "użytkownik"),
    ("Back", "Wstecz"),
    ("All apps", "Wszystkie aplikacje"),
    // The search's results.
    ("Calculator", "Kalkulator"),
    ("Applications", "Aplikacje"),
    ("Windows", "Okna"),
    ("System", "System"),
    ("Settings", "Ustawienia"),
    ("Command", "Polecenie"),
    ("Web", "Internet"),
    ("AI", "AI"),
    ("Application", "Aplikacja"),
    ("Session", "Sesja"),
    ("Run in the shell", "Uruchom w powłoce"),
    ("Copy the answer", "Kopiuj wynik"),
    ("Switch to {}", "Przełącz na: {}"),
    ("Open in the browser", "Otwórz w przeglądarce"),
    ("Search the web for “{}”", "Szukaj w internecie: „{}”"),
    ("Ask AI: {}", "Zapytaj AI: {}"),
    ("In the AI panel", "W panelu AI"),
    ("Wi-Fi", "Wi-Fi"),
    ("Network", "Sieć"),
    ("Bluetooth", "Bluetooth"),
    ("Sound", "Dźwięk"),
    ("Displays", "Ekrany"),
    ("Appearance", "Wygląd"),
    ("Wallpaper", "Tapeta"),
    ("Keyboard", "Klawiatura"),
    ("Mouse", "Mysz"),
    ("Power", "Zasilanie"),
    ("Users", "Użytkownicy"),
    ("Date and time", "Data i godzina"),
    ("About", "O systemie"),
    ("History and privacy", "Historia i prywatność"),
    ("Drivers", "Sterowniki"),
    ("Updates and snapshots", "Aktualizacje i migawki"),
    // The action centre.
    ("Night light", "Nocne światło"),
    ("Do not disturb", "Nie przeszkadzać"),
    ("No sound device", "Brak urządzenia dźwiękowego"),
    ("Do not disturb is on", "Włączony tryb „Nie przeszkadzać”"),
    ("No new notifications", "Brak nowych powiadomień"),
    ("Notifications", "Powiadomienia"),
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runner::{self, Source};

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
        let mut want = keys(include_str!("main.rs"));
        want.extend(keys(include_str!("ai.rs")));
        assert!(want.len() > 60, "the scan found only {} keys", want.len());
        // What reaches `tr` as a value: names from consts.
        let sources = [Source::Calculator, Source::App, Source::Window, Source::Action, Source::Setting, Source::File, Source::Command, Source::Web, Source::Ai];
        let names = sources.map(Source::label).into_iter().chain(runner::ACTIONS.map(|a| a.0)).chain(runner::SETTINGS.map(|s| s.0));
        want.extend(names.chain(MONTHS).chain(WEEK).chain(["Files", "Terminal", "Text Editor"]).map(String::from));
        let missing: Vec<_> = want.iter().filter(|k| lookup(k).is_none()).collect();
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
    fn plurals_and_dates() {
        let form = |n| plural(n, "okno", "okna", "okien");
        assert_eq!([1, 2, 4, 5, 0, 12, 14, 21, 22].map(form), ["okno", "okna", "okna", "okien", "okien", "okien", "okien", "okien", "okna"]);
        assert_eq!(short_date(6, 13, 11, false), "Sun 13 Dec");
        assert_eq!(short_date(6, 13, 11, true), "niedz. 13 gru");
        assert_eq!(short_date(2, 7, 9, true), "śr. 7 paź");
    }
}
