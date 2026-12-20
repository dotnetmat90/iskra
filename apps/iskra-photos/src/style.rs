//! The Iskra UI kit (DESIGN.md, "ember on graphite"): the tokens, a libcosmic theme made from
//! them, the button, panel and input styles, and outline icons (Lucide, ISC, see
//! apps/iskra-desktop/icons/LICENSE-lucide; 1.8 px stroke). The one style module of every Iskra
//! app: include it by path, `#[path = "../../iskra-photos/src/style.rs"] mod style;`.
#![allow(dead_code)]

use cosmic::iced::{Alignment, Background, Border, Color, Length};
use cosmic::widget::{self, button, text, tooltip};
use cosmic::{Element, Theme};

const fn hex(h: u32) -> Color {
    Color::from_rgb((h >> 16) as f32 / 255., ((h >> 8) & 255) as f32 / 255., (h & 255) as f32 / 255.)
}

pub const BG: Color = hex(0x101216);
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
pub const TINT: Color = hex(0x2E211A);
pub const TINT_LINE: Color = hex(0x5A3A27);
pub const TINT_TEXT: Color = hex(0xFFD2B3);
pub const EMBER_TEXT: Color = hex(0xFFB27F);
pub const ON_EMBER: Color = hex(0x1A0F08);
pub const DANGER: Color = hex(0xFFB4A8);
pub const PAPER: Color = hex(0xF4F1EC);
pub const INK: Color = hex(0x2A2622);
/// PAPER and INK as 0xRRGGBB, for page rasterisers.
pub const PAPER_RGB: (u32, u32) = (0xF4F1EC, 0x2A2622);
pub const CLOSE_HOVER: Color = hex(0xC4453A);
/// Muted app identity colours (DESIGN.md §2), for app marks only.
pub const APP_WRITER: Color = hex(0x2B4A7A);

// Sizes, logical px (DESIGN.md §3–5).
pub const TARGET: f32 = 44.0;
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

pub const FONT: cosmic::font::Font = cosmic::font::Font::with_name("Inter");
/// Headings (DESIGN.md): Space Grotesk, vendored in linux/files/usr/share/fonts/space-grotesk.
/// The largest size a window starts at (see `settings`).
pub const START_W: f32 = 1200.;
pub const START_H: f32 = 720.;
pub const HEADING: cosmic::font::Font =
    cosmic::font::Font { weight: cosmic::iced::font::Weight::Semibold, ..cosmic::font::Font::with_name("Space Grotesk") };
pub const BOLD: cosmic::font::Font = cosmic::font::Font { weight: cosmic::iced::font::Weight::Semibold, ..FONT };

/// The app theme: graphite surfaces, the ember accent (focus rings, selection, sliders), DESIGN
/// radii. libcosmic's stock buttons use radius_xl, inputs radius_s, cards radius_m, dialogs radius_l.
pub fn theme() -> Theme {
    use cosmic::cosmic_theme::palette::{Srgb, Srgba};
    let rgb = |c: Color| Srgb::new(c.r, c.g, c.b);
    let rgba = |c: Color| Srgba::new(c.r, c.g, c.b, 1.0);
    let mut b = cosmic::cosmic_theme::ThemeBuilder::dark()
        .bg_color(rgba(SURFACE_1))
        .primary_container_bg(rgba(SURFACE_2))
        .accent(rgb(EMBER))
        .neutral_tint(rgb(SURFACE_3))
        .text_tint(rgb(TEXT_1))
        .destructive(rgb(CLOSE_HOVER));
    b.secondary_container_bg = Some(rgba(SURFACE_3));
    b.corner_radii = cosmic::cosmic_theme::CornerRadii {
        radius_0: [0.; 4],
        radius_xs: [R_KBD; 4],
        radius_s: [R_CARD; 4],
        radius_m: [R_CARD; 4],
        radius_l: [R_PANEL; 4],
        radius_xl: [R_BUTTON; 4],
    };
    let mut t = b.build();
    // libcosmic draws focused title bars (menus, window buttons) and selected menu items in
    // "accent text"; DESIGN keeps ember for the one important thing, so they stay neutral.
    t.accent_text = Some(rgba(TEXT_1));
    Theme::custom(std::sync::Arc::new(t))
}

/// App settings with the Iskra theme and font. A window starts no larger than what is free on
/// the smallest screen Iskra is designed for (DESIGN.md §8: 1280×800, less the 56 px taskbar).
pub fn settings(w: f32, h: f32) -> cosmic::app::Settings {
    // A largest size is stated so cosmic-comp keeps the starting size: with none it shrinks a new window to 2/3 of the screen.
    let limits = cosmic::iced::Limits::NONE.min_width(360.).min_height(180.).max_width(16384.).max_height(16384.);
    cosmic::app::Settings::default().size(cosmic::iced::Size::new(w.min(START_W), h.min(START_H))).size_limits(limits).theme(theme()).default_font(FONT)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    /// Toolbar buttons: transparent, text-2.
    Quiet,
    /// surface-3 with a line-strong border.
    Secondary,
    /// The one ember button of a view.
    Primary,
    /// AI actions: the ember tint.
    Ai,
    /// Destructive: danger text, no fill, a line border.
    Danger,
    /// Quiet with a line border (DESIGN's quiet button, outside toolbars).
    Outline,
    /// A toggle that is on, or the selected list item: ember-soft with an ember border.
    On,
    /// A list row.
    Row,
    /// The selected list row or nav item: ember-soft, light ember text.
    Selected,
}

fn bstyle(k: Kind, radius: f32, hover: bool, press: bool, focus: bool) -> button::Style {
    let (bg, border, fg) = match k {
        Kind::Quiet | Kind::Row => (None, Color::TRANSPARENT, TEXT_2),
        Kind::Secondary => (Some(SURFACE_3), LINE_STRONG, TEXT_1),
        Kind::Primary => (Some(EMBER), EMBER, ON_EMBER),
        Kind::Ai => (Some(TINT), TINT_LINE, TINT_TEXT),
        Kind::Danger => (None, LINE, DANGER),
        Kind::Outline => (None, LINE, TEXT_2),
        Kind::On => (Some(EMBER_SOFT), EMBER, TINT_TEXT),
        Kind::Selected => (Some(EMBER_SOFT), Color::TRANSPARENT, TINT_TEXT),
    };
    let lift = match (hover, press, k) {
        (_, _, Kind::Primary) => bg.map(|c| if press { hex(0xE86A22) } else if hover { hex(0xFF8A45) } else { c }),
        (_, true, Kind::Quiet | Kind::Row | Kind::Danger | Kind::Outline) => Some(LINE_STRONG),
        (true, _, Kind::Quiet | Kind::Row | Kind::Danger | Kind::Outline) => Some(SURFACE_3),
        (true, _, _) | (_, true, _) => bg.map(|c| Color { r: c.r + 0.04, g: c.g + 0.04, b: c.b + 0.04, a: 1. }),
        _ => bg,
    };
    button::Style {
        background: lift.map(Background::Color),
        border_radius: radius.into(),
        border_width: if border == Color::TRANSPARENT { 0. } else { 1. },
        border_color: border,
        outline_width: if focus { 2. } else { 0. },
        outline_color: EMBER,
        icon_color: Some(fg),
        text_color: Some(fg),
        ..button::Style::new()
    }
}

/// A cosmic button class for this kind and corner radius.
pub fn class(k: Kind, radius: f32) -> cosmic::theme::Button {
    cosmic::theme::Button::Custom {
        active: Box::new(move |f, _| bstyle(k, radius, false, false, f)),
        disabled: Box::new(move |_| {
            let mut s = bstyle(k, radius, false, false, false);
            s.text_color = Some(TEXT_4);
            s.icon_color = Some(TEXT_4);
            if k == Kind::Primary {
                s.background = Some(Background::Color(SURFACE_3));
                s.border_color = LINE;
            }
            s
        }),
        hovered: Box::new(move |f, _| bstyle(k, radius, true, false, f)),
        pressed: Box::new(move |f, _| bstyle(k, radius, true, true, f)),
    }
}

/// An outline icon, coloured like the text of the button it is in.
pub fn icon(svg: &'static str) -> cosmic::widget::icon::Icon {
    let mut h = cosmic::widget::icon::from_svg_bytes(svg.as_bytes());
    h.symbolic = true;
    cosmic::widget::icon::icon(h).size(18)
}

/// An outline icon as a handle, for menus.
pub fn handle(svg: &'static str) -> cosmic::widget::icon::Handle {
    let mut h = cosmic::widget::icon::from_svg_bytes(svg.as_bytes());
    h.symbolic = true;
    h
}

/// A toolbar button: icon and label, 44 px tall. An empty label makes a 44 px square with a tooltip.
pub fn tool<'a, M: Clone + 'static>(svg: &'static str, label: &'a str, tip: &'a str, k: Kind, msg: Option<M>) -> Element<'a, M> {
    let b = if label.is_empty() {
        button::custom(widget::container(icon(svg)).center(Length::Fixed(44.))).padding(0).width(44).height(44)
    } else {
        let row = widget::row::with_capacity(2).push(icon(svg)).push(text(label).size(13)).spacing(8).align_y(Alignment::Center);
        button::custom(widget::container(row).center_y(Length::Fill)).padding([0, 14]).height(44)
    };
    let b = b.class(class(k, 12.)).on_press_maybe(msg);
    if tip.is_empty() { b.into() } else { tooltip(b, text(tip).size(12), tooltip::Position::Bottom).into() }
}

/// A pill chip, 44 px tall; AI chips (`Kind::Ai`) get the spark icon.
pub fn chip<'a, M: Clone + 'static>(label: &'a str, k: Kind, msg: Option<M>) -> Element<'a, M> {
    let mut row = widget::row::with_capacity(2).spacing(8).align_y(Alignment::Center);
    if k == Kind::Ai {
        row = row.push(icon(SPARKLES).size(16));
    }
    button::custom(widget::container(row.push(text(label).size(13))).center_y(Length::Fill)).padding([0, 16]).height(44).class(class(k, 999.)).on_press_maybe(msg).into()
}

/// A full-width list row (at least 44 px), ember-soft when selected.
pub fn row<'a, M: Clone + 'static>(content: impl Into<Element<'a, M>>, selected: bool, msg: Option<M>) -> button::Button<'a, M> {
    button::custom(widget::container(content).center_y(Length::Fill)).padding([0, 12]).height(44).width(Length::Fill).class(class(if selected { Kind::Selected } else { Kind::Row }, 10.)).on_press_maybe(msg)
}

/// A flat surface with an optional 1 px border.
pub fn surface<'a>(bg: Color, radius: f32, line: Option<Color>) -> cosmic::theme::Container<'a> {
    cosmic::theme::Container::custom(move |_| widget::container::Style {
        background: Some(Background::Color(bg)),
        border: Border { color: line.unwrap_or(Color::TRANSPARENT), width: if line.is_some() { 1. } else { 0. }, radius: radius.into() },
        text_color: Some(TEXT_1),
        icon_color: Some(TEXT_2),
        ..Default::default()
    })
}

/// A 1 px hairline.
pub fn hairline<'a, M: 'a>(vertical: bool) -> Element<'a, M> {
    let c = widget::container(widget::Space::new());
    let c = if vertical { c.width(1).height(Length::Fill) } else { c.width(Length::Fill).height(1) };
    c.class(surface(LINE, 0., None)).into()
}

/// The toolbar strip on top of an app: surface-1, 60 px, a hairline under it.
pub fn toolbar<'a, M: 'a>(items: Vec<Element<'a, M>>) -> Element<'a, M> {
    let mut r = widget::row::with_capacity(items.len()).spacing(4).align_y(Alignment::Center);
    for i in items {
        r = r.push(i);
    }
    widget::column::with_capacity(2)
        .push(widget::container(r).padding([8, 12]).width(Length::Fill).class(surface(SURFACE_1, 0., None)))
        .push(hairline(false))
        .into()
}

/// Flexible space in a toolbar.
pub fn fill<'a, M: 'a>() -> Element<'a, M> {
    widget::Space::new().width(Length::Fill).into()
}

/// A section heading in a side panel (14/600, text-2).
pub fn heading<'a>(s: impl Into<String>) -> cosmic::widget::Text<'a, Theme> {
    text(s.into()).size(14).font(BOLD).class(cosmic::theme::Text::Color(TEXT_2))
}

/// A panel title (16, Space Grotesk 600).
pub fn title<'a>(s: impl Into<String>) -> cosmic::widget::Text<'a, Theme> {
    text(s.into()).size(16).font(HEADING).class(cosmic::theme::Text::Color(TEXT_1))
}

/// Metadata (12, text-3).
pub fn meta<'a>(s: impl Into<String>) -> cosmic::widget::Text<'a, Theme> {
    text(s.into()).size(12).class(cosmic::theme::Text::Color(TEXT_3))
}

/// Body text (14, text-1).
pub fn body<'a>(s: impl Into<String>) -> cosmic::widget::Text<'a, Theme> {
    text(s.into()).size(14).class(cosmic::theme::Text::Color(TEXT_1))
}

/// A label: value line for a details panel.
pub fn field<'a, M: 'a>(k: &str, v: impl Into<String>) -> Element<'a, M> {
    widget::column::with_capacity(2).push(meta(k.to_string())).push(text(v.into()).size(13).class(cosmic::theme::Text::Color(TEXT_1))).spacing(2).into()
}

/// Text inputs: surface-3, 14 radius; `ember` gives the ask bar's 1 px ember border.
pub fn input(ember: bool) -> cosmic::theme::TextInput {
    let look = move |focused: bool| widget::text_input::Appearance {
        background: SURFACE_3.into(),
        border_radius: R_CARD.into(),
        border_width: if focused { 2. } else { 1. },
        border_offset: None,
        border_color: if ember || focused { EMBER } else { LINE },
        label_color: TEXT_2,
        placeholder_color: TEXT_3,
        selected_text_color: ON_EMBER,
        icon_color: Some(if ember { EMBER } else { TEXT_2 }),
        text_color: Some(TEXT_1),
        selected_fill: EMBER,
    };
    cosmic::theme::TextInput::Custom {
        active: Box::new(move |_| look(false)),
        error: Box::new(move |_| look(false)),
        hovered: Box::new(move |_| look(false)),
        focused: Box::new(move |_| look(true)),
        disabled: Box::new(move |_| look(false)),
    }
}

macro_rules! svg {
    ($name:ident, $body:literal) => {
        pub const $name: &str = concat!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#000" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">"##,
            $body,
            "</svg>"
        );
    };
}

svg!(FOLDER, r#"<path d="m6 14 1.5-2.9A2 2 0 0 1 9.24 10H20a2 2 0 0 1 1.94 2.5l-1.54 6a2 2 0 0 1-1.95 1.5H4a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h3.9a2 2 0 0 1 1.69.9l.81 1.2a2 2 0 0 0 1.67.9H18a2 2 0 0 1 2 2v2"/>"#);
svg!(ROTATE_LEFT, r#"<path d="M3 12a9 9 0 1 0 9-9 9.75 9.75 0 0 0-6.74 2.74L3 8"/><path d="M3 3v5h5"/>"#);
svg!(ROTATE_RIGHT, r#"<path d="M21 12a9 9 0 1 1-9-9c2.52 0 4.93 1 6.74 2.74L21 8"/><path d="M21 3v5h-5"/>"#);
svg!(CROP, r#"<path d="M6 2v14a2 2 0 0 0 2 2h14"/><path d="M18 22V8a2 2 0 0 0-2-2H2"/>"#);
svg!(PLAY, r#"<path d="M6 4.5v15a1 1 0 0 0 1.5.86l12.5-7.5a1 1 0 0 0 0-1.72L7.5 3.64A1 1 0 0 0 6 4.5z"/>"#);
svg!(PAUSE, r#"<rect x="14" y="4" width="4" height="16" rx="1"/><rect x="6" y="4" width="4" height="16" rx="1"/>"#);
svg!(IMAGE, r#"<rect width="18" height="18" x="3" y="3" rx="2"/><circle cx="9" cy="9" r="2"/><path d="m21 15-3.086-3.086a2 2 0 0 0-2.828 0L6 21"/>"#);
svg!(SPARKLES, r#"<path d="M9.94 15.5a2 2 0 0 0-1.44-1.44l-6.13-1.58a.5.5 0 0 1 0-.96L8.5 9.94A2 2 0 0 0 9.94 8.5l1.58-6.14a.5.5 0 0 1 .96 0l1.58 6.14a2 2 0 0 0 1.44 1.44l6.13 1.58a.5.5 0 0 1 0 .96l-6.13 1.58a2 2 0 0 0-1.44 1.44l-1.58 6.14a.5.5 0 0 1-.96 0z"/><path d="M20 3v4"/><path d="M22 5h-4"/>"#);
svg!(TRASH, r#"<path d="M3 6h18"/><path d="M19 6v14c0 1-1 2-2 2H7c-1 0-2-1-2-2V6"/><path d="M8 6V4c0-1 1-2 2-2h4c1 0 2 1 2 2v2"/><path d="M10 11v6"/><path d="M14 11v6"/>"#);
svg!(PREV, r#"<path d="m15 18-6-6 6-6"/>"#);
svg!(NEXT, r#"<path d="m9 18 6-6-6-6"/>"#);
svg!(UP, r#"<path d="m18 15-6-6-6 6"/>"#);
svg!(DOWN, r#"<path d="m6 9 6 6 6-6"/>"#);
svg!(INFO, r#"<circle cx="12" cy="12" r="10"/><path d="M12 16v-4"/><path d="M12 8h.01"/>"#);
svg!(SAVE, r#"<path d="M15.2 3a2 2 0 0 1 1.4.6l3.8 3.8a2 2 0 0 1 .6 1.4V19a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2z"/><path d="M17 21v-7a1 1 0 0 0-1-1H8a1 1 0 0 0-1 1v7"/><path d="M7 3v4a1 1 0 0 0 1 1h7"/>"#);
svg!(FLIP_H, r#"<path d="M8 3H5a2 2 0 0 0-2 2v14c0 1.1.9 2 2 2h3"/><path d="M16 3h3a2 2 0 0 1 2 2v14a2 2 0 0 1-2 2h-3"/><path d="M12 20v2"/><path d="M12 14v2"/><path d="M12 8v2"/><path d="M12 2v2"/>"#);
svg!(FLIP_V, r#"<path d="M21 8V5a2 2 0 0 0-2-2H5a2 2 0 0 0-2 2v3"/><path d="M21 16v3a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-3"/><path d="M4 12H2"/><path d="M10 12H8"/><path d="M16 12h-2"/><path d="M22 12h-2"/>"#);
svg!(FIT, r#"<path d="M8 3H5a2 2 0 0 0-2 2v3"/><path d="M21 8V5a2 2 0 0 0-2-2h-3"/><path d="M3 16v3a2 2 0 0 0 2 2h3"/><path d="M16 21h3a2 2 0 0 0 2-2v-3"/>"#);
svg!(SEARCH, r#"<circle cx="11" cy="11" r="8"/><path d="m21 21-4.3-4.3"/>"#);
svg!(ZOOM_IN, r#"<circle cx="11" cy="11" r="8"/><path d="m21 21-4.3-4.3"/><path d="M11 8v6"/><path d="M8 11h6"/>"#);
svg!(ZOOM_OUT, r#"<circle cx="11" cy="11" r="8"/><path d="m21 21-4.3-4.3"/><path d="M8 11h6"/>"#);
svg!(OPEN_WITH, r#"<path d="M15 3h6v6"/><path d="M10 14 21 3"/><path d="M18 13v6a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h6"/>"#);
svg!(DISC, r#"<circle cx="12" cy="12" r="10"/><circle cx="12" cy="12" r="2"/>"#);
svg!(USER, r#"<path d="M19 21v-2a4 4 0 0 0-4-4H9a4 4 0 0 0-4 4v2"/><circle cx="12" cy="7" r="4"/>"#);
svg!(MUSIC, r#"<path d="M9 18V5l12-2v13"/><circle cx="6" cy="18" r="3"/><circle cx="18" cy="16" r="3"/>"#);
svg!(QUEUE, r#"<path d="M21 15V6"/><path d="M18.5 18a2.5 2.5 0 1 0 0-5 2.5 2.5 0 0 0 0 5Z"/><path d="M12 12H3"/><path d="M16 6H3"/><path d="M12 18H3"/>"#);
svg!(SKIP_BACK, r#"<path d="M19 20 9 12l10-8z"/><path d="M5 19V5"/>"#);
svg!(SKIP_FORWARD, r#"<path d="m5 4 10 8-10 8z"/><path d="M19 5v14"/>"#);
svg!(SHUFFLE, r#"<path d="m18 14 4 4-4 4"/><path d="m18 2 4 4-4 4"/><path d="M2 18h1.97a4 4 0 0 0 3.3-1.7l5.45-8.6a4 4 0 0 1 3.3-1.7H22"/><path d="M2 6h1.97a4 4 0 0 1 3.6 2.2"/><path d="M22 18h-6.04a4 4 0 0 1-3.3-1.8l-.36-.45"/>"#);
svg!(REPEAT, r#"<path d="m17 2 4 4-4 4"/><path d="M3 11v-1a4 4 0 0 1 4-4h14"/><path d="m7 22-4-4 4-4"/><path d="M21 13v1a4 4 0 0 1-4 4H3"/>"#);
svg!(VOLUME, r#"<path d="M11 4.7a.7.7 0 0 0-1.2-.5L6.41 7.59A1.4 1.4 0 0 1 5.42 8H3a1 1 0 0 0-1 1v6a1 1 0 0 0 1 1h2.42a1.4 1.4 0 0 1 .99.41l3.39 3.39A.7.7 0 0 0 11 19.3z"/><path d="M16 9a5 5 0 0 1 0 6"/><path d="M19.36 18.36a9 9 0 0 0 0-12.72"/>"#);
svg!(MUTED, r#"<path d="M11 4.7a.7.7 0 0 0-1.2-.5L6.41 7.59A1.4 1.4 0 0 1 5.42 8H3a1 1 0 0 0-1 1v6a1 1 0 0 0 1 1h2.42a1.4 1.4 0 0 1 .99.41l3.39 3.39A.7.7 0 0 0 11 19.3z"/><path d="m22 9-6 6"/><path d="m16 9 6 6"/>"#);
svg!(HIGHLIGHT, r#"<path d="m9 11-6 6v3h9l3-3"/><path d="m22 12-4.6 4.6a2 2 0 0 1-2.8 0l-5.2-5.2a2 2 0 0 1 0-2.8L14 4"/>"#);
svg!(NOTE, r#"<path d="M16 3H5a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h14a2 2 0 0 0 2-2V8Z"/><path d="M15 3v4a2 2 0 0 0 2 2h4"/>"#);
svg!(SIGN, r#"<path d="M12 20h9"/><path d="M16.38 3.62a1 1 0 0 1 3 3L7.37 18.64a2 2 0 0 1-.86.5l-2.87.84a.5.5 0 0 1-.62-.62l.84-2.87a2 2 0 0 1 .5-.86z"/>"#);
svg!(EDIT_DOC, r#"<path d="M12.5 22H18a2 2 0 0 0 2-2V7l-5-5H6a2 2 0 0 0-2 2v9.5"/><path d="M14 2v4a2 2 0 0 0 2 2h4"/><path d="M13.38 15.63a1 1 0 1 0-3-3l-5.01 5.01a2 2 0 0 0-.51.85l-.84 2.87a.5.5 0 0 0 .62.62l2.87-.84a2 2 0 0 0 .85-.51z"/>"#);
svg!(MOON, r#"<path d="M12 3a6 6 0 0 0 9 9 9 9 0 1 1-9-9Z"/>"#);
svg!(PANEL_LEFT, r#"<rect width="18" height="18" x="3" y="3" rx="2"/><path d="M9 3v18"/>"#);
svg!(PANEL_RIGHT, r#"<rect width="18" height="18" x="3" y="3" rx="2"/><path d="M15 3v18"/>"#);
svg!(TEXT, r#"<path d="M17 6H3"/><path d="M21 12H3"/><path d="M15 18H3"/>"#);
svg!(PRINT, r#"<path d="M6 18H4a2 2 0 0 1-2-2v-5a2 2 0 0 1 2-2h16a2 2 0 0 1 2 2v5a2 2 0 0 1-2 2h-2"/><path d="M6 9V3a1 1 0 0 1 1-1h10a1 1 0 0 1 1 1v6"/><rect x="6" y="14" width="12" height="8" rx="1"/>"#);
svg!(COPY, r#"<rect width="14" height="14" x="8" y="8" rx="2"/><path d="M4 16c-1.1 0-2-.9-2-2V4c0-1.1.9-2 2-2h10c1.1 0 2 .9 2 2"/>"#);
svg!(OUTLINE, r#"<path d="M21 12h-8"/><path d="M21 6H8"/><path d="M21 18h-8"/><path d="M3 6v4c0 1.1.9 2 2 2h3"/><path d="M3 10v6c0 1.1.9 2 2 2h3"/>"#);
svg!(CLOSE, r#"<path d="M18 6 6 18"/><path d="m6 6 12 12"/>"#);
svg!(CHECK, r#"<path d="M20 6 9 17l-5-5"/>"#);
svg!(UNDO, r#"<path d="M9 14 4 9l5-5"/><path d="M4 9h10.5a5.5 5.5 0 0 1 0 11H11"/>"#);
svg!(PLUS, r#"<path d="M5 12h14"/><path d="M12 5v14"/>"#);
svg!(MINUS, r#"<path d="M5 12h14"/>"#);
svg!(REFRESH, r#"<path d="M3 12a9 9 0 0 1 9-9 9.75 9.75 0 0 1 6.74 2.74L21 8"/><path d="M21 3v5h-5"/><path d="M21 12a9 9 0 0 1-9 9 9.75 9.75 0 0 1-6.74-2.74L3 16"/><path d="M8 16H3v5"/>"#);
svg!(REPEAT_ONE, r#"<path d="m17 2 4 4-4 4"/><path d="M3 11v-1a4 4 0 0 1 4-4h14"/><path d="m7 22-4-4 4-4"/><path d="M21 13v1a4 4 0 0 1-4 4H3"/><path d="M11 10h1v4"/>"#);
svg!(BACK, r#"<path d="m12 19-7-7 7-7"/><path d="M19 12H5"/>"#);

svg!(REDO, r#"<path d="m15 14 5-5-5-5"/><path d="M20 9H9.5a5.5 5.5 0 0 0 0 11H13"/>"#);
svg!(UNDERLINE, r#"<path d="M6 4v6a6 6 0 0 0 12 0V4"/><path d="M4 20h16"/>"#);
svg!(STRIKE, r#"<path d="M16 4H9a3 3 0 0 0-2.83 4"/><path d="M14 12a4 4 0 0 1 0 8H6"/><path d="M4 12h16"/>"#);
svg!(ALIGN_LEFT, r#"<path d="M21 5H3"/><path d="M15 12H3"/><path d="M17 19H3"/>"#);
svg!(ALIGN_CENTER, r#"<path d="M21 5H3"/><path d="M17 12H7"/><path d="M19 19H5"/>"#);
svg!(ALIGN_RIGHT, r#"<path d="M21 5H3"/><path d="M21 12H9"/><path d="M21 19H7"/>"#);
svg!(JUSTIFY, r#"<path d="M3 5h18"/><path d="M3 12h18"/><path d="M3 19h18"/>"#);
svg!(LIST, r#"<path d="M3 5h.01"/><path d="M3 12h.01"/><path d="M3 19h.01"/><path d="M8 5h13"/><path d="M8 12h13"/><path d="M8 19h13"/>"#);
svg!(LIST_ORDERED, r#"<path d="M10 12h11"/><path d="M10 18h11"/><path d="M10 6h11"/><path d="M4 10h2"/><path d="M4 6h1v4"/><path d="M6 18H4c0-1 2-2 2-3s-1-1.5-2-1"/>"#);
svg!(INDENT, r#"<path d="M21 5H11"/><path d="M21 12H11"/><path d="M21 19H11"/><path d="m3 8 4 4-4 4"/>"#);
svg!(OUTDENT, r#"<path d="M21 5H11"/><path d="M21 12H11"/><path d="M21 19H11"/><path d="m7 8-4 4 4 4"/>"#);
svg!(TABLE, r#"<path d="M12 3v18"/><rect width="18" height="18" x="3" y="3" rx="2"/><path d="M3 9h18"/><path d="M3 15h18"/>"#);
svg!(COMMENT, r#"<path d="M21 15a2 2 0 0 1-2 2H7l-4 4V5a2 2 0 0 1 2-2h14a2 2 0 0 1 2 2z"/>"#);
svg!(LINK, r#"<path d="M10 13a5 5 0 0 0 7.54.54l3-3a5 5 0 0 0-7.07-7.07l-1.72 1.71"/><path d="M14 11a5 5 0 0 0-7.54-.54l-3 3a5 5 0 0 0 7.07 7.07l1.71-1.71"/>"#);

svg!(SCISSORS, r#"<circle cx="6" cy="6" r="3"/><path d="M8.12 8.12 12 12"/><path d="M20 4 8.12 15.88"/><circle cx="6" cy="18" r="3"/><path d="M14.8 14.8 20 20"/>"#);
svg!(PASTE, r#"<rect width="8" height="4" x="8" y="2" rx="1" ry="1"/><path d="M16 4h2a2 2 0 0 1 2 2v14a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2V6a2 2 0 0 1 2-2h2"/>"#);
svg!(PAINTBRUSH, r#"<path d="m14.622 17.897-10.68-2.913"/><path d="M18.376 2.622a1 1 0 1 1 3.002 3.002L17.36 9.643a.5.5 0 0 0 0 .707l.944.944a2.41 2.41 0 0 1 0 3.408l-.944.944a.5.5 0 0 1-.707 0L8.354 7.348a.5.5 0 0 1 0-.707l.944-.944a2.41 2.41 0 0 1 3.408 0l.944.944a.5.5 0 0 0 .707 0z"/><path d="M9 8c-1.804 2.71-3.97 3.46-6.583 3.948a.507.507 0 0 0-.302.819l7.32 8.883a1 1 0 0 0 1.185.204C12.735 20.405 16 16.792 16 15"/>"#);
svg!(CLEAR_FORMAT, r#"<path d="M4 7V4h16v3"/><path d="M5 20h6"/><path d="M13 4 8 20"/><path d="m15 15 5 5"/><path d="m20 15-5 5"/>"#);
svg!(SUPERSCRIPT, r#"<path d="m4 19 8-8"/><path d="m12 19-8-8"/><path d="M20 12h-4c0-1.5.442-2 1.5-2.5S20 8.334 20 7.002c0-.472-.17-.93-.484-1.29a2.105 2.105 0 0 0-2.617-.436c-.42.239-.738.614-.899 1.06"/>"#);
svg!(SUBSCRIPT, r#"<path d="m4 5 8 8"/><path d="m12 5-8 8"/><path d="M20 19h-4c0-1.5.44-2 1.5-2.5S20 15.33 20 14c0-.47-.17-.93-.48-1.29a2.11 2.11 0 0 0-2.62-.44c-.42.24-.74.62-.9 1.07"/>"#);
svg!(CASE, r#"<path d="m3 15 4-8 4 8"/><path d="M4 13h6"/><circle cx="18" cy="12" r="3"/><path d="M21 9v6"/>"#);
svg!(LINE_SPACING, r#"<path d="m3 8 3-3 3 3"/><path d="m3 16 3 3 3-3"/><path d="M6 5v14"/><path d="M13 6h8"/><path d="M13 12h8"/><path d="M13 18h8"/>"#);
svg!(REPLACE, r#"<path d="M14 4a1 1 0 0 1 1-1"/><path d="M15 10a1 1 0 0 1-1-1"/><path d="M21 4a1 1 0 0 0-1-1"/><path d="M21 9a1 1 0 0 1-1 1"/><path d="m3 7 3 3 3-3"/><path d="M6 10V5a2 2 0 0 1 2-2h2"/><rect x="3" y="14" width="7" height="7" rx="1"/>"#);
svg!(SELECT_ALL, r#"<path d="M5 3a2 2 0 0 0-2 2"/><path d="M19 3a2 2 0 0 1 2 2"/><path d="M21 19a2 2 0 0 1-2 2"/><path d="M5 21a2 2 0 0 1-2-2"/><path d="M9 3h1"/><path d="M9 21h1"/><path d="M14 3h1"/><path d="M14 21h1"/><path d="M3 9v1"/><path d="M21 9v1"/><path d="M3 14v1"/><path d="M21 14v1"/><path d="M7 8h10"/><path d="M7 12h10"/><path d="M7 16h6"/>"#);
svg!(PAGE_BREAK, r#"<path d="M4 9V4a1 1 0 0 1 1-1h14a1 1 0 0 1 1 1v5"/><path d="M4 15v5a1 1 0 0 0 1 1h14a1 1 0 0 0 1-1v-5"/><path d="M2 12h3"/><path d="M8 12h3"/><path d="M13 12h3"/><path d="M19 12h3"/>"#);
svg!(SECTION, r#"<rect width="13" height="7" x="8" y="3" rx="1"/><path d="m2 9 3 3-3 3"/><rect width="13" height="7" x="8" y="14" rx="1"/>"#);
svg!(FOOTNOTE, r#"<path d="M14 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8z"/><path d="M8 8h8"/><path d="M8 12h8"/><path d="M8 18h4"/>"#);
svg!(FILE_TEXT, r#"<path d="M15 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V7Z"/><path d="M14 2v4a2 2 0 0 0 2 2h4"/><path d="M10 9H8"/><path d="M16 13H8"/><path d="M16 17H8"/>"#);
svg!(BOOKMARK, r#"<path d="m19 21-7-4-7 4V5a2 2 0 0 1 2-2h10a2 2 0 0 1 2 2v16z"/>"#);
svg!(HASH, r#"<path d="M4 9h16"/><path d="M4 15h16"/><path d="M10 3 8 21"/><path d="M16 3l-2 18"/>"#);
svg!(SIGMA, r#"<path d="M18 7V5a1 1 0 0 0-1-1H6.5a.5.5 0 0 0-.4.8l4.5 6a2 2 0 0 1 0 2.4l-4.5 6a.5.5 0 0 0 .4.8H17a1 1 0 0 0 1-1v-2"/>"#);
svg!(PANEL_TOP, r#"<rect width="18" height="18" x="3" y="3" rx="2"/><path d="M3 9h18"/>"#);
svg!(PANEL_BOTTOM, r#"<rect width="18" height="18" x="3" y="3" rx="2"/><path d="M3 15h18"/>"#);
svg!(OMEGA, r#"<path d="M3 20h4.5a.5.5 0 0 0 .5-.5v-.282a.52.52 0 0 0-.247-.437 8 8 0 1 1 8.494-.001.52.52 0 0 0-.247.438v.282a.5.5 0 0 0 .5.5H21"/>"#);
svg!(RULER, r#"<path d="M21.3 15.3a2.4 2.4 0 0 1 0 3.4l-2.6 2.6a2.4 2.4 0 0 1-3.4 0L2.7 8.7a2.41 2.41 0 0 1 0-3.4l2.6-2.6a2.41 2.41 0 0 1 3.4 0Z"/><path d="m14.5 12.5 2-2"/><path d="m11.5 9.5 2-2"/><path d="m8.5 6.5 2-2"/><path d="m17.5 15.5 2-2"/>"#);
svg!(ROW_ABOVE, r#"<path d="M5 3h14"/><path d="m18 13-6-6-6 6"/><path d="M12 7v14"/>"#);
svg!(ROW_BELOW, r#"<path d="M19 21H5"/><path d="m6 11 6 6 6-6"/><path d="M12 17V3"/>"#);
svg!(COL_LEFT, r#"<path d="M3 19V5"/><path d="m13 6-6 6 6 6"/><path d="M7 12h14"/>"#);
svg!(COL_RIGHT, r#"<path d="M21 5v14"/><path d="m11 18 6-6-6-6"/><path d="M17 12H3"/>"#);
svg!(MERGE, r#"<path d="M12 21v-6"/><path d="M12 9V3"/><path d="M3 15h18"/><path d="M3 9h18"/><rect width="18" height="18" x="3" y="3" rx="2"/>"#);
svg!(SPLIT, r#"<path d="M12 15V9"/><path d="M3 15h18"/><path d="M3 9h18"/><rect width="18" height="18" x="3" y="3" rx="2"/>"#);
svg!(SPELL, r#"<path d="m6 16 6-12 6 12"/><path d="M8 12h8"/><path d="m16 20 2 2 4-4"/>"#);
svg!(TRACK, r#"<path d="m18 5-2.414-2.414A2 2 0 0 0 14.172 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2"/><path d="M21.378 12.626a1 1 0 0 0-3.004-3.004l-4.01 4.012a2 2 0 0 0-.506.854l-.837 2.87a.5.5 0 0 0 .62.62l2.87-.837a2 2 0 0 0 .854-.506z"/><path d="M8 18h1"/>"#);
svg!(EYE, r#"<path d="M2.062 12.348a1 1 0 0 1 0-.696 10.75 10.75 0 0 1 19.876 0 1 1 0 0 1 0 .696 10.75 10.75 0 0 1-19.876 0"/><circle cx="12" cy="12" r="3"/>"#);
svg!(CHECK_ALL, r#"<path d="M18 6 7 17l-5-5"/><path d="m22 10-7.5 7.5L13 16"/>"#);
svg!(CIRCLE_X, r#"<circle cx="12" cy="12" r="10"/><path d="m15 9-6 6"/><path d="m9 9 6 6"/>"#);
svg!(FILE_PLUS, r#"<path d="M15 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V7Z"/><path d="M14 2v4a2 2 0 0 0 2 2h4"/><path d="M9 15h6"/><path d="M12 18v-6"/>"#);
svg!(TEMPLATE, r#"<rect width="18" height="7" x="3" y="3" rx="1"/><rect width="9" height="7" x="3" y="14" rx="1"/><rect width="5" height="7" x="16" y="14" rx="1"/>"#);
svg!(EXPORT, r#"<path d="M15 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V7Z"/><path d="M14 2v4a2 2 0 0 0 2 2h4"/><path d="M12 12v6"/><path d="m15 15-3-3-3 3"/>"#);
svg!(LOG_OUT, r#"<path d="m16 17 5-5-5-5"/><path d="M21 12H9"/><path d="M9 21H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h4"/>"#);

#[cfg(test)]
mod contrast_tests {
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
            (TINT_TEXT, TINT),
            (TINT_TEXT, EMBER_SOFT),
            (ON_EMBER, EMBER),
            (INK, PAPER),
            (DANGER, SURFACE_1),
        ] {
            assert!(contrast(fg, bg) >= 4.5, "{fg:?} on {bg:?}: {}", contrast(fg, bg));
        }
    }
}
