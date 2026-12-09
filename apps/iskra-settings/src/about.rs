//! Settings › About: the version, and "Support Iskra" (PLAN.md section 14): the pay-what-you-want
//! page and GitHub Sponsors, opened in Chromium. The only primary button on the page is the first.
use crate::ai::Col;
use crate::Msg;
use cosmic::widget::{button, settings, text};

// ponytail: placeholders until the maintainer owns the domain and the GitHub profile (T8.2).
const DONATE: &str = "chromium https://iskralinux.org/support.html";
const SPONSORS: &str = "chromium https://github.com/sponsors/GITHUB-NAME-TBD";

pub fn view<'a>() -> Col<'a> {
    let about = settings::section().title(t("About")).add(
        settings::item::builder("Iskra Linux")
            .description(format!("{} {}", t("Version"), env!("CARGO_PKG_VERSION")))
            .control(text::body(t("MIT licence"))),
    );
    let support = settings::section()
        .title(t("Support Iskra"))
        .add(
            settings::item::builder(t("Pay what you want"))
                .description(t("Iskra is free. If it is useful to you, $10, $20 or $30 helps it continue."))
                .control(button::suggested(t("Donate")).on_press(Msg::Open(DONATE))),
        )
        .add(
            settings::item::builder("GitHub Sponsors")
                .description(t("A monthly sponsorship."))
                .control(button::standard(t("Sponsor")).on_press(Msg::Open(SPONSORS))),
        );
    Col::new().push(text::title2(t("About"))).push(about).push(support)
}

/// The text in the user's language (English is the key; $LANG starting "pl" gives Polish).
fn t(en: &'static str) -> &'static str {
    tr(en, std::env::var("LANG").unwrap_or_default().starts_with("pl"))
}

fn tr(en: &'static str, polish: bool) -> &'static str {
    if !polish {
        return en;
    }
    PL.iter().find(|(e, _)| *e == en).map_or(en, |(_, p)| p)
}

const PL: &[(&str, &str)] = &[
    ("About", "O systemie"),
    ("Version", "Wersja"),
    ("MIT licence", "Licencja MIT"),
    ("Support Iskra", "Wesprzyj Iskrę"),
    ("Pay what you want", "Zapłać, ile chcesz"),
    ("Iskra is free. If it is useful to you, $10, $20 or $30 helps it continue.", "Iskra jest darmowa. Jeśli ci się przydaje, 10, 20 lub 30 dolarów pomaga jej się rozwijać."),
    ("Donate", "Wesprzyj"),
    ("A monthly sponsorship.", "Wsparcie co miesiąc."),
    ("Sponsor", "Wesprzyj"),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn polish_covers_the_page() {
        // (no env var here: ai.rs's test sets $LANG, and tests run in parallel)
        for (en, _) in PL {
            assert_ne!(tr(en, true), *en, "{en}");
        }
    }

    #[test]
    fn links_open_in_chromium() {
        assert!(DONATE.starts_with("chromium https://") && SPONSORS.starts_with("chromium https://"));
    }
}
