//! Settings › About: the version, and "Support Iskra" (PLAN.md section 14): the pay-what-you-want
//! page and GitHub Sponsors, opened in Chromium. The only primary button on the page is the first.
use crate::ai::Col;
use crate::i18n::tr;
use crate::Msg;
use cosmic::widget::{button, settings, text};

// ponytail: placeholders until the maintainer owns the domain and the GitHub profile (T8.2).
const DONATE: &str = "chromium https://iskralinux.org/support.html";
const SPONSORS: &str = "chromium https://github.com/sponsors/GITHUB-NAME-TBD";

pub fn view<'a>() -> Col<'a> {
    let about = settings::section().title(tr("About")).add(
        settings::item::builder("Iskra Linux")
            .description(format!("{} {}", tr("Version"), env!("CARGO_PKG_VERSION")))
            .control(text::body(tr("MIT licence"))),
    );
    let support = settings::section()
        .title(tr("Support Iskra"))
        .add(
            settings::item::builder(tr("Pay what you want"))
                .description(tr("Iskra is free. If it is useful to you, $10, $20 or $30 helps it continue."))
                .control(button::suggested(tr("Donate")).on_press(Msg::Open(DONATE))),
        )
        .add(
            settings::item::builder("GitHub Sponsors")
                .description(tr("A monthly sponsorship."))
                .control(button::standard(tr("Sponsor")).on_press(Msg::Open(SPONSORS))),
        );
    Col::new().push(text::title2(tr("About"))).push(about).push(support)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_open_in_chromium() {
        assert!(DONATE.starts_with("chromium https://") && SPONSORS.starts_with("chromium https://"));
    }
}
