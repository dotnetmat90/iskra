//! Makes recipes/iskra-desktop/cosmic, the colours of the COSMIC apps:
//!   XDG_CONFIG_HOME=$PWD/out cargo run   (then copy out/cosmic; com.system76.CosmicTerm is written by hand)
use cosmic_config::CosmicConfigEntry;
use cosmic_theme::{FontConfig, palette::{Srgb, Srgba}, Theme, ThemeBuilder, ThemeMode};
fn rgb(h: u32) -> Srgb { Srgb::new((h >> 16 & 255) as f32 / 255.0, (h >> 8 & 255) as f32 / 255.0, (h & 255) as f32 / 255.0) }
fn rgba(h: u32) -> Srgba { let c = rgb(h); Srgba::new(c.red, c.green, c.blue, 1.0) }
fn main() {
    let mut theme = ThemeBuilder::dark()
        .icon_theme("Iskra")
        .accent(rgb(0x8f8cff))          // iskra-desktop's ACCENT
        .bg_color(rgba(0x24223f))       // iskra-comp's title bars
        .primary_container_bg(rgba(0x302d52))
        .neutral_tint(rgb(0x6f6ba8))
        ;
    theme.font = FontConfig::new("Inter");
    theme.mono_font = FontConfig::new("JetBrains Mono");
    let theme = theme.build();
    theme.write_entry(&Theme::dark_config().unwrap()).unwrap();
    // See-through windows: iskra-comp shows the blurred wallpaper behind them. (The theme's own
    // "frosted" setting needs a Wayland blur protocol, and these apps run through iskra-orbital.)
    let dir = std::env::var("XDG_CONFIG_HOME").unwrap() + "/cosmic/com.system76.CosmicTheme.Dark/v2/";
    for (name, alpha) in [("background", "C0"), ("primary", "66")] {
        let text = std::fs::read_to_string(format!("{dir}{name}")).unwrap();
        let at = text.find("base: \"#").unwrap() + 14; // after base: "#RRGGBB
        assert_eq!(&text[at..at + 3], "FF\"");
        std::fs::write(format!("{dir}{name}"), format!("{}{alpha}{}", &text[..at], &text[at + 2..])).unwrap();
    }
    ThemeMode { is_dark: true, auto_switch: false }.write_entry(&ThemeMode::config().unwrap()).unwrap();
}
