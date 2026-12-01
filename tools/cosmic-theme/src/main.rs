//! Makes recipes/iskra-desktop/cosmic, the colours of the COSMIC apps:
//!   XDG_CONFIG_HOME=$PWD/out cargo run   (then copy out/cosmic)
use cosmic_config::CosmicConfigEntry;
use cosmic_theme::{palette::{Srgb, Srgba}, Theme, ThemeBuilder, ThemeMode};
fn rgb(h: u32) -> Srgb { Srgb::new((h >> 16 & 255) as f32 / 255.0, (h >> 8 & 255) as f32 / 255.0, (h & 255) as f32 / 255.0) }
fn rgba(h: u32) -> Srgba { let c = rgb(h); Srgba::new(c.red, c.green, c.blue, 1.0) }
fn main() {
    let theme = ThemeBuilder::dark()
        .accent(rgb(0x3daee9))          // iskra-desktop's ACCENT
        .bg_color(rgba(0x1b1e27))       // iskra-comp's title bars
        .primary_container_bg(rgba(0x232733))
        .neutral_tint(rgb(0x5b6785))
        .build();
    theme.write_entry(&Theme::dark_config().unwrap()).unwrap();
    ThemeMode { is_dark: true, auto_switch: false }.write_entry(&ThemeMode::config().unwrap()).unwrap();
}
