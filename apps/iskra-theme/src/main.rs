//! `iskra-theme`: reads ~/.config/cosmic/com.system76.CosmicTheme.Dark.Builder/v1 and writes the
//! theme every COSMIC app and cosmic-comp read (com.system76.CosmicTheme.Dark/v2). COSMIC rebuilds
//! it only inside COSMIC Settings; Iskra's Builder holds the DESIGN.md tokens, so this is how they
//! reach the apps. Run with XDG_CONFIG_HOME set to build another tree (e.g. the repo's defaults).

use cosmic_config::CosmicConfigEntry;
use cosmic_theme::{Theme, ThemeBuilder};

fn main() {
    let builder = ThemeBuilder::dark_config().expect("theme builder config");
    let builder = ThemeBuilder::get_entry(&builder).unwrap_or_else(|(errors, b)| {
        for e in errors {
            eprintln!("iskra-theme: {e}");
        }
        b
    });
    let mut theme = builder.build();
    // "Accent text" (COSMIC apps' menus and focused headers, the login screen's clock) is text-1:
    // DESIGN.md keeps ember for the one important thing. As apps/iskra-photos/src/style.rs.
    theme.accent_text = Some(cosmic_theme::palette::Srgba::new(0.9254902, 0.92941177, 0.9372549, 1.0));
    theme.write_entry(&Theme::dark_config().expect("theme config")).expect("write theme");
    println!("iskra-theme: wrote the dark theme");
}
