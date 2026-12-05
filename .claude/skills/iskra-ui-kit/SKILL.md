---
name: iskra-ui-kit
description: Use when creating or changing any Iskra app UI (libcosmic/iced code under apps/), adding a button, toolbar, chip, card, side panel, ask field or AI action, choosing a colour, radius, spacing or font size, or when asked to make something "look like Iskra" / follow DESIGN.md "ember on graphite". Maps the DESIGN.md tokens to the real Rust style modules in this repo and shows how to use them.
---

# Iskra UI kit: DESIGN.md in Rust

DESIGN.md (repo root) is the source of truth. This skill tells you which code already
implements it, so you reuse it instead of re-typing hex values. Iskra is Rust-only and
Linux-only: libcosmic (iced) for app windows, no GTK/Qt/C toolkits.

## 1. Which style module

There are two, both made from DESIGN.md §2–5. Do not write a third.

| Module | Used by | Has |
|---|---|---|
| `apps/iskra-photos/src/style.rs` | Photos, Player, PDF, Install (included by path) | tokens, `theme()`, `settings(w,h)`, `Kind` button classes, `tool`, `chip`, `row`, `toolbar`, `fill`, `surface`, `hairline`, `title`/`heading`/`body`/`meta`/`field`, Lucide outline icons (`svg!` consts) |
| `apps/iskra-writer/src/ui/style.rs` | Writer; meant for the Suite (Grid, Stage) per its header | tokens + size constants (`TARGET`, `R_*`, `FS_*`, `SIDE_PANEL`), `theme()`, `flat`/`primary`/`secondary`/`quiet`/`tool`/`ai`/`ai_chip`/`tab`/`danger`, `surface`, `hairline`, `input(ember)` (ask bar), a 4.5:1 contrast test |

Default for a new standalone app: include Photos' kit (plus `ipc.rs` and `ai.rs`, see §6):

```rust
#[path = "../../iskra-photos/src/style.rs"]
mod style;
use style::Kind;
```

Suite apps (Grid, Stage): `#[path = "../../iskra-writer/src/ui/style.rs"] mod style;`.
If you need something only the other module has (e.g. Writer's `input(true)` ask-bar style, or
size constants), copy that one function into your app with a comment naming its origin; don't
fork the whole file.

Known differences (prefer DESIGN.md when they disagree; see iskra-app-review):
- Theme radii: Photos sets `radius_xl = 20`; Writer sets `radius_xl = 12` because libcosmic's
  stock buttons use `radius_xl` (Writer's comment). DESIGN says buttons are 12, so Writer's is right
  for stock libcosmic buttons; Photos' own `Kind` buttons pass 12 explicitly, so they're fine.
- Quiet/danger: DESIGN gives quiet buttons a `line` border; Photos' `Kind::Quiet` (toolbar tools)
  and `Kind::Danger` have none, Writer's `quiet()`/`danger()` have one. Writer's `tool()` matches Photos' `Quiet`.
- Icons: Photos embeds Lucide SVGs (1.8 stroke, `style::icon(style::CROP)`); Writer uses
  freedesktop names (`widget::icon::from_name("edit-undo-symbolic")`). For new apps use Photos'
  embedded SVGs (theme-independent, DESIGN's 1.8 px stroke). Add new ones with the `svg!` macro
  from Lucide (ISC, `apps/iskra-desktop/icons/LICENSE-lucide`).
- Headings: Space Grotesk isn't in the image. `style::HEADING` uses "Inter Display" Semibold,
  Install uses `style::BOLD`. Keep the `ponytail:` note; switch when the font is installed.

## 2. Tokens → code (Photos' names; Writer's in brackets where different)

| DESIGN | Rust const | Use |
|---|---|---|
| bg `#101216` | `BG` | full-screen views, image/page stage (Photos' stage is `surface(BG,0.,None)`) |
| surface-1 `#1A1D23` | `SURFACE_1` | window body, toolbar, side panel (`theme()` sets `bg_color`) |
| surface-2 `#1C1F26` | `SURFACE_2` | popovers/menus (Writer's share menu) |
| surface-3 `#22252D` | `SURFACE_3` | cards, inputs, secondary buttons, placeholders |
| line / line-strong | `LINE` / `LINE_STRONG` | 1 px borders, `hairline()` |
| text-1..4 | `TEXT_1`..`TEXT_4` | primary, headings, metadata (≥12 px), hints/disabled |
| ember `#FF7A2F` | `EMBER` | focus ring, selection border, the ONE primary button |
| ember-soft | `EMBER_SOFT` | selected row/tab/toggle fill (`Kind::On`, `Kind::Selected`) |
| ember-tint + line + text | `TINT`, `TINT_LINE`, `TINT_TEXT` [`EMBER_TINT*`] | every AI chip/button/answer |
| ember-text | `EMBER_TEXT` | links |
| on-ember | `ON_EMBER` | text on the primary button |
| danger-text | `DANGER` [`DANGER_TEXT`] | destructive button text, error lines |
| paper / ink | `PAPER`, `INK` [`PAPER_TEXT`] | document pages only |
| close hover `#C4453A` | `.destructive(...)` in `theme()` [`CLOSE_HOVER`] | |

Never write a raw hex in an app. Activity colours (`#8C6BFF` etc.) are History-only; app
identity colours (DESIGN §2) are for app marks, not UI.

## 3. Applying the theme

```rust
// apps/iskra-photos/src/main.rs
cosmic::app::run::<App>(style::settings(1180., 780.), arg)
```
`settings()` = `Settings::default().size(..).theme(style::theme()).default_font(FONT)` (Inter).
`theme()` is `ThemeBuilder::dark()` with `bg_color(SURFACE_1)`, `accent(EMBER)`, neutral and
text tints, radii; so libcosmic's own widgets (dropdowns, togglers, sliders, text inputs,
focus rings) come out in Iskra colours too.

Settings and Drivers (`apps/iskra-settings`, `apps/iskra-hw`) instead use `Settings::default()`
plus stock `settings::section()`/`button::suggested`; they follow the user's COSMIC theme, which
Settings itself writes (`set_theme`: accent and `window_hint`, dark + light). That's fine for
settings-style pages; any app with its own toolbar/canvas uses `style::settings`.

## 4. Components (all from `apps/iskra-photos/src/style.rs` unless noted)

**Buttons**, 44 px, radius 12, focus ring 2 px ember (`outline_width: 2., outline_color: EMBER`):
```rust
style::tool(style::FOLDER, "Folder", "Open a picture or folder (Ctrl+O)", Kind::Quiet, Some(Msg::ShowOpen))
style::tool(style::PREV, "", "Previous (Left)", Kind::Quiet, some.then_some(Msg::Prev)) // icon-only: 44×44 + tooltip
style::tool(style::SAVE, "Save", "Save the edits (Ctrl+S)", Kind::Primary, (!self.busy).then_some(Msg::Save))
style::tool(style::TRASH, "Move to trash", "Move to trash (Delete)", Kind::Danger, on(Msg::Delete))
```
`Kind`: `Quiet` (toolbar), `Secondary`, `Primary` (one per view; Photos shows Save only when
there are unsaved edits), `Ai`, `Danger`, `On` (toggle that is on), `Row`, `Selected`.
`None` as the message disables (text-4, primary greys to surface-3). Tooltips name the key.
Stock-button screens (Settings) use `button::suggested` for the one primary,
`button::standard`, `button::destructive`.

**Toolbar**: `style::toolbar(vec![...])` = surface-1 strip, 8×12 padding, 4 spacing, hairline
under; `style::fill()` pushes the rest right. Order seen in Photos/PDF: open, navigation, edit
tools, AI tool, fill, primary, view toggles, danger last.

**Chips**: `style::chip("Describe this photo", Kind::Ai, msg)` gives a pill (radius 999), 13 px,
44 px tall, spark icon for `Kind::Ai`. Writer: `button::custom(text(..).size(FS_CONTROL)).padding([13,16]).class(style::ai_chip())`.

**List rows**: `style::row(content, selected, msg)`: 44 px, full width, radius 10, ember-soft when
selected. Rows are separated by spacing or `hairline`, never cards inside cards.

**Cards / surfaces**: `widget::container(..).padding(12).class(style::surface(style::SURFACE_3, 14., Some(style::LINE)))`.
Card content: real thumbnail (radius 8), title 14/500, state line `style::meta(..)` (12, text-3).

**Text**: `style::title` (16, heading font), `style::heading` (14/600 text-2), `style::body` (14),
`style::meta` (12 text-3), `style::field(label, value)`. Control labels are `.size(13)`.
Nothing below 12. Writer exposes `FS_PAGE_TITLE 28 … FS_META 12`.

**Side panel** (DESIGN §5, 320–360 px, right): Photos `details()` uses `Length::Fixed(320.)`,
surface-1, `padding(20)`, `spacing(16)`, a `style::hairline(true)` before it, scrollable.
Writer `side_panel()` uses `style::SIDE_PANEL` (340), a 20 px title, close button (Esc).
AI lives here: a "Ask AI" heading, `Kind::Ai` chips, then `ai::view(state)`.

**Ask field** (AI input inside a panel): Writer `iskra_panel()`:
```rust
text_input("Ask Iskra about this document", &self.ai_text)
    .leading_icon(container(spark()).padding([0, 0, 0, 12]).into())
    .padding([13, 12]).style(style::input(true))   // surface-3, 14 radius, 1 px ember border
    .on_input(Message::AiText).on_submit(|_| Message::AiSend)
```
DESIGN: search and AI share one bar; there is no separate chatbot window.

**Status line / state**: show state (Writer `save_state()`: "Saved" / "Unsaved edits kept" /
"Editing"; Photos header title `"{dir} · {i} of {n}"` via `set_header_title`, window title
`"{file} — Iskra Photos"` via `set_window_title(t, core.main_window_id()?)`).

**Empty state**: centred column, 56 px outline icon, `style::title`, `style::meta` hint, one
`Kind::Primary` action (Photos: "No photo open" / "Open a folder").

**Dialogs**: `widget::dialog().title(..).control(..).primary_action(button::suggested(..)).secondary_action(button::standard("Cancel"))`
returned from `Application::dialog()`. Prefer undo over "Are you sure?" (DESIGN §7).

## 5. Behaviour rules that are UI

- Keyboard: every action has a key or is reachable by Tab; Photos listens with
  `event::listen_with` (only `Status::Ignored` key presses) and maps them in `Msg::Key`;
  `on_escape` closes the innermost thing (dialog, slideshow, crop bar, filter).
- Focus ring: 2 px ember; every custom `button::Style` must set `outline_width`/`outline_color`
  from the `focus` flag as `bstyle()`/`flat()` do.
- Sentence case, verb first, short. Leave ~30% room for Polish (labels size to content:
  `padding([0, 14])`, not fixed widths). Translation pattern: Install's `fn t(&self, en) -> &str`
  with an English→Polish `PL` table (`apps/iskra-install/src/gui.rs`); `.desktop` gets
  `Name[pl]`/`Comment[pl]` (`apps/iskra-settings/data/org.iskra.Settings.desktop`).
- No emoji anywhere; outline icons only, 18–20 px, coloured by the button's text colour.
- Long work off the UI thread: `cosmic::task::future(async move { Msg::Done(ipc::blocking(move || work()).await) })`.
  Root actions: Settings' `background()` runs `pkexec` on a `std::thread` and returns a oneshot.

## 6. Shared non-visual pieces

- `apps/iskra-photos/src/ipc.rs`: the app's agent socket `$XDG_RUNTIME_DIR/iskra-<app>.sock`
  (`ipc::serve("iskra-<app>").map(Msg::Agent)` in `subscription`; answer with `req.reply(Ok(json))`),
  `ipc::expand` (~/ paths), `ipc::blocking`. Writer includes it too.
- `apps/iskra-photos/src/ai.rs`: `ai::ask(prompt, text, images, want_json)` through iskra-agent's
  `ai_ask` (the agent holds the key; apps have no HTTP), `ai::State` and `ai::view` (the tinted
  answer card), `ai::NO_KEY` ("Add your AI key in Settings › AI").
- `apps/iskra-photos/src/chooser.rs`: in-app file chooser dialog (Photos, PDF).

Before finishing UI work, run the iskra-app-review checklist.
