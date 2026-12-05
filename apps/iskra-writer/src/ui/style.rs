//! Iskra's design tokens (DESIGN.md at the repo root, "ember on graphite") as a libcosmic theme
//! and widget styles. Shared by the Iskra Suite: Grid and Stage include this file with
//! `#[path = "../../iskra-writer/src/ui/style.rs"] mod style;` (it needs only libcosmic).
//!
//! `theme()` maps the tokens onto libcosmic's own widgets (buttons, dropdowns, inputs, menus,
//! focus rings in ember); the functions below style the pieces libcosmic has no class for.
#![allow(dead_code)]

use cosmic::iced::{Background, Border, Color};
use cosmic::theme::{Button, Container, TextInput};
use cosmic::widget::{button, container, text_input};
use std::sync::Arc;

const fn hex(c: u32) -> Color {
    Color { r: ((c >> 16) & 255) as f32 / 255.0, g: ((c >> 8) & 255) as f32 / 255.0, b: (c & 255) as f32 / 255.0, a: 1.0 }
}

// Colours (DESIGN.md §2).
pub const BG: Color = hex(0x101216);
pub const DESKTOP: Color = hex(0x14161B);
pub const SURFACE_1: Color = hex(0x1A1D23);
pub const SURFACE_2: Color = hex(0x1C1F26);
pub const SURFACE_3: Color = hex(0x22252D);
pub const LINE: Color = hex(0x2C3039);
pub const LINE_STRONG: Color = hex(0x3A3E48);
pub const TEXT_1: Color = hex(0xECEDEF);
pub const TEXT_2: Color = hex(0xC9CCD3);
pub const TEXT_3: Color = hex(0xA3A7B0);
pub const TEXT_4: Color = hex(0x8A8F99);
pub const EMBER: Color = hex(0xFF7A2F);
pub const EMBER_SOFT: Color = hex(0x3A2A20);
pub const EMBER_TINT: Color = hex(0x2E211A);
pub const EMBER_TINT_LINE: Color = hex(0x5A3A27);
pub const EMBER_TINT_TEXT: Color = hex(0xFFD2B3);
pub const EMBER_TEXT: Color = hex(0xFFB27F);
pub const ON_EMBER: Color = hex(0x1A0F08);
pub const DANGER_TEXT: Color = hex(0xFFB4A8);
pub const CLOSE_HOVER: Color = hex(0xC4453A);
/// Documents stay paper-white inside the dark chrome.
pub const PAPER: Color = hex(0xF4F1EC);
pub const PAPER_TEXT: Color = hex(0x2A2622);
/// The same two, as 0xRRGGBB for the page rasteriser.
pub const PAPER_RGB: (u32, u32) = (0xF4F1EC, 0x2A2622);
/// Muted app identity colours.
pub const APP_WRITER: Color = hex(0x2B4A7A);

// Sizes, logical px (DESIGN.md §3–5).
pub const TARGET: f32 = 44.0;
pub const TITLE_BAR: f32 = 36.0;
pub const STATUS_BAR: f32 = 28.0;
pub const SIDE_PANEL: f32 = 340.0;
pub const R_PANEL: f32 = 20.0;
pub const R_SECTION: f32 = 18.0;
pub const R_CARD: f32 = 14.0;
pub const R_BUTTON: f32 = 12.0;
pub const R_SMALL: f32 = 10.0;
pub const R_CHIP: f32 = 999.0;
pub const R_KBD: f32 = 6.0;
pub const FS_PAGE_TITLE: u16 = 28;
pub const FS_PANEL_TITLE: u16 = 20;
pub const FS_SECTION: u16 = 16;
pub const FS_BODY: u16 = 14;
pub const FS_CONTROL: u16 = 13;
pub const FS_META: u16 = 12;
pub const FOCUS_RING: f32 = 2.0;

fn srgb(c: Color) -> cosmic::cosmic_theme::palette::Srgb {
    cosmic::cosmic_theme::palette::Srgb::new(c.r, c.g, c.b)
}

fn srgba(c: Color) -> cosmic::cosmic_theme::palette::Srgba {
    cosmic::cosmic_theme::palette::Srgba::new(c.r, c.g, c.b, c.a)
}

/// The app theme: surfaces, ember accent (selection, focus rings, the primary button), radii.
pub fn theme() -> cosmic::Theme {
    let mut b = cosmic::cosmic_theme::ThemeBuilder::dark()
        .bg_color(srgba(SURFACE_1))
        .primary_container_bg(srgba(SURFACE_2))
        .accent(srgb(EMBER))
        .neutral_tint(srgb(SURFACE_3))
        .text_tint(srgb(TEXT_1))
        .destructive(srgb(CLOSE_HOVER));
    b.secondary_container_bg = Some(srgba(SURFACE_3));
    // libcosmic's buttons use radius_xl, inputs radius_s, cards radius_m, dialogs radius_l.
    b.corner_radii = cosmic::cosmic_theme::CornerRadii {
        radius_0: [0.0; 4],
        radius_xs: [R_KBD; 4],
        radius_s: [R_CARD; 4],
        radius_m: [R_CARD; 4],
        radius_l: [R_PANEL; 4],
        radius_xl: [R_BUTTON; 4],
    };
    cosmic::Theme::custom(Arc::new(b.build()))
}

fn mix(a: Color, b: Color, t: f32) -> Color {
    Color { r: a.r + (b.r - a.r) * t, g: a.g + (b.g - a.g) * t, b: a.b + (b.b - a.b) * t, a: a.a + (b.a - a.a) * t }
}

/// A flat button: fill, 1 px border, text; hover lifts the fill a step, focus draws the ember ring.
pub fn flat(bg: Option<Color>, line: Option<Color>, fg: Color, radius: f32) -> Button {
    let look = move |focused: bool, lift: f32| {
        let mut s = button::Style::new();
        s.background = match (bg, lift > 0.0) {
            (Some(c), _) => Some(Background::Color(mix(c, TEXT_1, lift))),
            (None, true) => Some(Background::Color(Color { a: lift, ..TEXT_1 })),
            (None, false) => None,
        };
        s.border_radius = radius.into();
        s.border_width = if line.is_some() { 1.0 } else { 0.0 };
        s.border_color = line.unwrap_or(Color::TRANSPARENT);
        s.text_color = Some(fg);
        s.icon_color = Some(fg);
        if focused {
            s.outline_width = FOCUS_RING;
            s.outline_color = EMBER;
        }
        s
    };
    Button::Custom {
        active: Box::new(move |f, _| look(f, 0.0)),
        hovered: Box::new(move |f, _| look(f, 0.06)),
        pressed: Box::new(move |f, _| look(f, 0.10)),
        disabled: Box::new(move |_| {
            let mut s = look(false, 0.0);
            s.text_color = Some(TEXT_4);
            s.icon_color = Some(TEXT_4);
            s
        }),
    }
}

/// Primary: ember fill, at most one per view.
pub fn primary() -> Button {
    flat(Some(EMBER), None, ON_EMBER, R_BUTTON)
}
/// Secondary: surface-3 with a strong line.
pub fn secondary() -> Button {
    flat(Some(SURFACE_3), Some(LINE_STRONG), TEXT_1, R_BUTTON)
}
/// Quiet: transparent with a hairline.
pub fn quiet() -> Button {
    flat(None, Some(LINE), TEXT_2, R_BUTTON)
}
/// Toolbar tools: no fill until hovered; `on` marks the active state in ember-soft.
pub fn tool(on: bool) -> Button {
    if on { flat(Some(EMBER_SOFT), None, EMBER_TINT_TEXT, R_SMALL) } else { flat(None, None, TEXT_2, R_SMALL) }
}
/// AI actions: always the ember tint, so they read as AI.
pub fn ai() -> Button {
    flat(Some(EMBER_TINT), Some(EMBER_TINT_LINE), EMBER_TINT_TEXT, R_BUTTON)
}
/// AI chips: pill-shaped, ember tint.
pub fn ai_chip() -> Button {
    flat(Some(EMBER_TINT), Some(EMBER_TINT_LINE), EMBER_TINT_TEXT, R_CHIP)
}
/// Tabs (ribbon, segmented): the selected one in ember-soft with ember-tint text.
pub fn tab(selected: bool) -> Button {
    if selected { flat(Some(EMBER_SOFT), None, EMBER_TINT_TEXT, R_SMALL) } else { flat(None, None, TEXT_2, R_SMALL) }
}
/// Destructive: transparent with danger text.
pub fn danger() -> Button {
    flat(None, Some(LINE), DANGER_TEXT, R_BUTTON)
}

/// A filled surface with an optional hairline border.
pub fn surface(bg: Color, line: Option<Color>, radius: f32) -> Container<'static> {
    Container::custom(move |_| container::Style {
        background: Some(bg.into()),
        text_color: Some(TEXT_1),
        border: Border { radius: radius.into(), width: if line.is_some() { 1.0 } else { 0.0 }, color: line.unwrap_or(Color::TRANSPARENT) },
        ..Default::default()
    })
}

/// A hairline, as a 1 px filled container.
pub fn hairline() -> Container<'static> {
    surface(LINE, None, 0.0)
}

/// Text inputs: surface-3, 14 radius; `ember` gives the ask bar's 1 px ember border.
pub fn input(ember: bool) -> TextInput {
    let look = move |focused: bool| text_input::Appearance {
        background: SURFACE_3.into(),
        border_radius: R_CARD.into(),
        border_width: if focused { FOCUS_RING } else { 1.0 },
        border_offset: None,
        border_color: if ember || focused { EMBER } else { LINE },
        label_color: TEXT_2,
        placeholder_color: TEXT_3,
        selected_text_color: ON_EMBER,
        icon_color: Some(if ember { EMBER } else { TEXT_2 }),
        text_color: Some(TEXT_1),
        selected_fill: EMBER,
    };
    TextInput::Custom {
        active: Box::new(move |_| look(false)),
        error: Box::new(move |_| look(false)),
        hovered: Box::new(move |_| look(false)),
        focused: Box::new(move |_| look(true)),
        disabled: Box::new(move |_| look(false)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lum(c: Color) -> f32 {
        let f = |v: f32| if v <= 0.03928 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
        0.2126 * f(c.r) + 0.7152 * f(c.g) + 0.0722 * f(c.b)
    }
    fn contrast(a: Color, b: Color) -> f32 {
        let (x, y) = (lum(a), lum(b));
        (x.max(y) + 0.05) / (x.min(y) + 0.05)
    }

    /// DESIGN.md: text contrast at least 4.5:1 in every pairing the styles use.
    #[test]
    fn contrast_pairs() {
        for (fg, bg) in [
            (TEXT_1, SURFACE_1),
            (TEXT_2, SURFACE_1),
            (TEXT_3, SURFACE_1),
            (TEXT_3, SURFACE_3),
            (TEXT_4, SURFACE_1),
            (EMBER_TINT_TEXT, EMBER_TINT),
            (EMBER_TINT_TEXT, EMBER_SOFT),
            (ON_EMBER, EMBER),
            (PAPER_TEXT, PAPER),
            (DANGER_TEXT, SURFACE_1),
        ] {
            assert!(contrast(fg, bg) >= 4.5, "{fg:?} on {bg:?}: {}", contrast(fg, bg));
        }
        assert_eq!(hex(0xFF7A2F), Color::from_rgb8(0xFF, 0x7A, 0x2F));
    }
}
