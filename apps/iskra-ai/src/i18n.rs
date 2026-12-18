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

/// Marks a key that is translated later by `trf`, so the test's scan finds it.
pub fn tr_key(s: &'static str) -> &'static str {
    s
}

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
    ("The AI Plus address must start with https://.", "Adres AI Plus musi zaczynać się od https://."),
    ("Sign in to Iskra AI Plus first.", "Najpierw zaloguj się do Iskra AI Plus."),
    ("Could not reach Iskra AI Plus: {}", "Nie można połączyć z Iskra AI Plus: {}"),
    ("Iskra AI Plus answered with error {}.", "Iskra AI Plus zwróciła błąd {}."),
    ("Iskra AI Plus could not start the sign-in (error {}).", "Iskra AI Plus nie mogła rozpocząć logowania (błąd {})."),
    ("Iskra AI Plus sent no token.", "Iskra AI Plus nie przysłała tokenu."),
    ("This email has no active Iskra AI Plus subscription.", "Ten adres e-mail nie ma aktywnej subskrypcji Iskra AI Plus."),
    ("The sign-in link expired. Start again.", "Link do logowania wygasł. Zacznij od nowa."),
    ("European AI only is on: {} is not hosted in Europe, so it is not a European provider. Choose Mistral or a local model in Settings › AI.", "Włączone jest tylko europejskie AI: {} nie działa w Europie, więc nie jest europejskim dostawcą. Wybierz Mistral lub model lokalny w Ustawienia › AI."),
    ("European AI only is on: {} could not be checked, so it is not used. Choose Mistral or a local model in Settings › AI.", "Włączone jest tylko europejskie AI: nie udało się sprawdzić usługi {}, więc nie jest używana. Wybierz Mistral lub model lokalny w Ustawienia › AI."),
    ("Your AI Plus quota for this month is used up{}. Add your own key or use a local model in Settings › AI.", "Limit AI Plus na ten miesiąc jest wyczerpany{}. Dodaj własny klucz lub użyj modelu lokalnego w Ustawienia › AI."),
    (" (resets on {})", " (odnowi się {})"),
    ("Your Iskra AI Plus subscription is not active. Manage it in Settings › AI, or add your own key or use a local model.", "Subskrypcja Iskra AI Plus nie jest aktywna. Zarządzaj nią w Ustawienia › AI albo dodaj własny klucz lub użyj modelu lokalnego."),
    ("Iskra AI Plus did not accept this sign-in. Sign in again in Settings › AI.", "Iskra AI Plus nie przyjęła tego logowania. Zaloguj się ponownie w Ustawienia › AI."),
    ("European AI only is on, and Iskra AI Plus has no European provider. Choose Mistral or a local model in Settings › AI.", "Włączone jest tylko europejskie AI, a Iskra AI Plus nie ma europejskiego dostawcy. Wybierz Mistral lub model lokalny w Ustawienia › AI."),
    ("European AI only is on: {} is not a European provider. Choose Mistral or a local model in Settings › AI.", "Włączone jest tylko europejskie AI: {} nie jest europejskim dostawcą. Wybierz Mistral lub model lokalny w Ustawienia › AI."),
    ("Cloud AI is off: {} sends data away. Turn it on in Settings › AI, or choose a model on this computer.", "AI w chmurze jest wyłączone: {} wysyła dane na zewnątrz. Włącz je w Ustawienia › AI albo wybierz model na tym komputerze."),
    ("Could not reach {}: {}", "Nie można połączyć z {}: {}"),
    ("{} answered with a redirect. It was not followed: a redirect could send your key to another server.", "{} odpowiada przekierowaniem. Nie przejdziemy pod nowy adres, bo klucz mógłby trafić na inny serwer."),
    ("no details", "brak szczegółów"),
    ("{} did not accept the API key. Check it in Settings › AI.", "{} nie przyjął klucza API. Sprawdź go w Ustawienia › AI."),
    ("There is a billing problem with your {} account: {}", "Problem z płatnościami na koncie {}: {}"),
    ("This {} API key may not do this: {}", "Ten klucz API ({}) nie ma do tego uprawnień: {}"),
    ("Too many requests to {}, or your spending limit is reached: {}", "Za dużo zapytań do {} albo wyczerpany limit wydatków: {}"),
    ("{} is busy or has a problem. Try again in a moment.", "{} jest przeciążony lub ma awarię. Spróbuj ponownie za chwilę."),
    ("{} answered with error {}: {}", "{} zwrócił błąd {}: {}"),
    ("The connection was lost: {}", "Utracono połączenie: {}"),
    ("The provider stopped with an error: {}", "Dostawca przerwał z błędem: {}"),
    ("unknown error", "nieznany błąd"),
    ("The connection closed before the answer was finished.", "Połączenie zostało zamknięte przed końcem odpowiedzi."),
    ("{} did not send a model list.", "{} nie przysłał listy modeli."),
    ("The model sent no answer.", "Model nie przysłał odpowiedzi."),
    ("The model declined this request.", "Model odmówił wykonania tej prośby."),
    ("The answer reached its length limit.", "Odpowiedź osiągnęła limit długości."),
    ("The key is empty or has more than one line.", "Klucz jest pusty albo ma więcej niż jedną linię."),
    ("bad provider id {}", "nieprawidłowy identyfikator dostawcy {}"),
    ("{}: unknown kind {}", "{}: nieznany rodzaj {}"),
    ("{}: the sign-in token only goes to an https address", "{}: token logowania jest wysyłany tylko na adres https"),
    ("{}: marked local, but {} is not a loopback address", "{}: oznaczony jako lokalny, ale {} to nie jest adres tego komputera"),
    ("{}: only PNG, JPEG, WebP and GIF images", "{}: tylko obrazy PNG, JPEG, WebP i GIF"),
    ("this agent is connected with its own command", "tego agenta łączy się jego własnym poleceniem"),
    ("The config is not valid JSON ({}); it was left as it is.", "Plik konfiguracyjny nie jest poprawnym JSON-em ({}); zostawiono go bez zmian."),
    ("The config is not a JSON object; it was left as it is.", "Plik konfiguracyjny nie jest obiektem JSON; zostawiono go bez zmian."),
    ("\"{}\" is not an object; the config was left as it is.", "„{}” nie jest obiektem; konfigurację zostawiono bez zmian."),
    ("The config is not valid TOML ({}); it was left as it is.", "Plik konfiguracyjny nie jest poprawnym TOML-em ({}); zostawiono go bez zmian."),
    ("\"{}\" is not a table; the config was left as it is.", "„{}” nie jest tabelą; konfigurację zostawiono bez zmian."),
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
                    for pre in ["tr(\"", "trf(\"", "tr_key(\""] {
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
