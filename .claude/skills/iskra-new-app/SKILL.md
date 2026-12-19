---
name: iskra-new-app
description: Use when adding a new Iskra app (a new crate under apps/ with a window), or when wiring an existing app into the image - its .desktop file, both build-image.sh scripts, MIME defaults, the launcher, iskra-agent tools - or when asked how an Iskra app gets built, installed and exposed to agents. Step-by-step recipe based on Photos, Player and PDF.
---

# Add a new Iskra app

Reference apps: `apps/iskra-photos` (smallest complete one), `apps/iskra-player`,
`apps/iskra-pdf`. Read DESIGN.md and the `iskra-ui-kit` skill first. Rust only, libcosmic only,
Linux only. Names below use `foo` / `Foo`; replace them.

## 1. Crate

```
apps/iskra-foo/
  Cargo.toml   Cargo.lock
  src/main.rs  (+ one file per concern, e.g. Photos' pic.rs, desk.rs)
  data/org.iskra.Foo.desktop
```

`Cargo.toml` (as `apps/iskra-player/Cargo.toml`, with the rev pinned as
`apps/iskra-settings/Cargo.toml` does, so a fresh lock can't pull another libcosmic; every
app's Cargo.lock is at 93eb5d71, and the theme Settings writes must match the apps'):

```toml
[package]
name = "iskra-foo"
version = "0.1.0"
edition = "2024"
description = "Iskra Foo: <one line>"
license = "MIT"

[dependencies]
serde_json = "1"   # ipc.rs and ai.rs need it
cosmic = { git = "https://github.com/pop-os/libcosmic.git", rev = "93eb5d71aa748795465b2ec2e8f3f2f845c967ae", package = "libcosmic", default-features = false, features = ["winit", "tokio", "wgpu", "wayland"] }

[profile.release]
opt-level = 3
lto = "thin"
strip = true
```
Commit the generated `Cargo.lock` (every app has one). The binary name must be `iskra-foo`:
iskra-agent starts the app by that name (`app_call`, §5).

## 2. main.rs skeleton (patterns from `apps/iskra-photos/src/main.rs`)

```rust
//! Iskra Foo: <what>. `iskra-foo [FILE]`. AI agents drive it through
//! $XDG_RUNTIME_DIR/iskra-foo.sock (ipc.rs), which iskra-agent's foo_* tools use.
#[path = "../../iskra-photos/src/ai.rs"]
mod ai;
#[path = "../../iskra-photos/src/ipc.rs"]
mod ipc;
#[path = "../../iskra-photos/src/style.rs"]
mod style;

use cosmic::app::{Core, Task};
use cosmic::iced::{Length, Subscription};
use cosmic::{Application, ApplicationExt, Element, executor};
use serde_json::{Value, json};
use style::Kind;

fn main() -> cosmic::iced::Result {
    let arg = std::env::args().nth(1).filter(|a| !a.starts_with('-')).map(|a| ipc::expand(&a));
    cosmic::app::run::<App>(style::settings(1180., 780.), arg)
}

impl Application for App {
    type Executor = executor::Default;
    type Flags = Option<std::path::PathBuf>;
    type Message = Msg;
    const APP_ID: &'static str = "org.iskra.Foo"; // = .desktop name = StartupWMClass
    fn core(&self) -> &Core { &self.core }
    fn core_mut(&mut self) -> &mut Core { &mut self.core }
    fn init(core: Core, arg: Self::Flags) -> (Self, Task<Msg>) { /* set_window_title("Iskra Foo") */ }
    fn subscription(&self) -> Subscription<Msg> {
        Subscription::batch([ipc::serve("iskra-foo").map(Msg::Agent), /* keys: event::listen_with, Status::Ignored */])
    }
    fn on_escape(&mut self) -> Task<Msg> { /* close the innermost dialog/panel/mode */ }
    fn update(&mut self, msg: Msg) -> Task<Msg> { /* Msg::Agent(r) => return self.agent(r), ... */ }
    fn view(&self) -> Element<'_, Msg> { /* style::toolbar(..), content, optional 320 px side panel */ }
}
```

Copy, don't reinvent:
- Window title: `self.set_window_title(t, id)` with `id = self.core.main_window_id()` (Photos
  `set_title`); header subtitle with state via `set_header_title`.
- Agent handler: Photos `fn agent(&mut self, r: ipc::Req)`: match `r.tool`, read params with
  `r.str/num/flag`, map to the same `Msg` the button sends, reply with `foo_state` JSON. Unknown
  tool → `Err(format!("unknown tool {t}"))`. Long work keeps the `Req` and replies when done.
- Blocking work: `cosmic::task::future(async move { Msg::Done(ipc::blocking(move || work()).await) })`.
- Root work: `pkexec` on a thread (Settings `fn background`).
- AI: `ai::ask` off the UI thread, show `ai::view(self.ai.as_ref())` in the side panel,
  `Kind::Ai` chips. No HTTP crates in apps.
- `type Col<'a> = cosmic::iced::widget::Column<'a, Msg, cosmic::Theme, cosmic::Renderer>;`
  (Player, Settings) when a helper returns a column, so it isn't typed with iced's own Theme.

## 3. .desktop file: `apps/iskra-foo/data/org.iskra.Foo.desktop`

Model on `apps/iskra-photos/data/org.iskra.Photos.desktop`, plus Polish as in
`apps/iskra-settings/data/org.iskra.Settings.desktop`:
```
[Desktop Entry]
Type=Application
Name=Iskra Foo
Name[pl]=...
GenericName=...
Comment=Verb-first, sentence case
Comment[pl]=...
Exec=iskra-foo %f
Icon=org.iskra.Foo   (draw linux/files/usr/share/icons/hicolor/scalable/apps/org.iskra.Foo.svg: DESIGN.md, App icons)
Categories=...;
Keywords=english;words;polskie;słowa;
MimeType=...;          (only if it opens files)
StartupNotify=true
StartupWMClass=org.iskra.Foo
```
The panel lists apps from `.desktop` files (`apps/iskra-desktop/src/main.rs` `apps()`), and the
launcher searches `Name` and `Keywords` (`runner.rs`). Gotcha: `icons::kind()`
(`apps/iskra-desktop/src/icons.rs`) folds names containing "term", "file", "setting", "edit",
"chrom", "browser" into one app per kind; such a name makes your app vanish from the list.

## 4. Image build: edit BOTH scripts

`linux/build-image.sh` (aarch64), add `iskra-foo` to:
1. the `for app in ... ; do cp -r "$REPO/apps/$app" "$B/$app"` list;
2. the `.desktop` install loop (`for d in iskra-photos/data/org.iskra.Photos ...`), or an
   `install -Dm644 ... /usr/share/applications/` line;
3. the `for crate in ...; do ... cargo build` list inside the chroot;
4. the `install -Dm755 -t /usr/bin /var/tmp/panel/target/release/{...}` list.

`linux/x86_64/build-image.sh`: the same four places (its own `for app`, `install -Dm644`,
`for crate`, `install -Dm755` lines). It currently builds only desktop, agent, voice, run, hw,
settings. If your app includes `iskra-photos/src/*.rs` by path, `iskra-photos` must be copied
into `$B` there too, or the build fails.

New system packages: the `pacman -Syu ... --needed` list in each script (Rust deps only; no C UI
libraries).

## 5. MIME defaults (only if it opens files)

- `MimeType=` in the .desktop file.
- `linux/files/etc/xdg/mimeapps.list` (aarch64 image): `type/sub=org.iskra.Foo.desktop`.
- x86_64 writes `/etc/xdg/mimeapps.list` itself in a heredoc (`cat > /etc/xdg/mimeapps.list <<M`)
  that replaces the copied file: add the same lines there.

## 6. iskra-agent tools (`apps/iskra-agent/src/main.rs`)

DESIGN §7: every action is an agent tool with the same name as its label.
1. In `tools()`, next to the `photos_*` block, one entry per action:
   `("foo_find_similar", "What it does, for the model; say \"Ask the user first.\" if destructive.", json!({..}), vec![required])`.
   Name = `foo_` + the button label in snake_case ("Find similar" → `foo_find_similar`). Always
   add `foo_state` (what the window shows: file, position, unsaved edits, panels) and `foo_open`
   if it opens files.
2. In the dispatch `match`, next to `n if n.starts_with("photos_") => app_call("photos", n, p),`
   add `n if n.starts_with("foo_") => app_call("foo", n, p),`. `app_call` connects to
   `iskra-foo.sock`, starting `iskra-foo` if needed (10 s).
3. In the app's `agent()` handle exactly these names.

Many actions? Use Writer's pattern instead (`apps/iskra-writer/src/ui/chrome.rs`): one `LABELS`
table `(Action, "Label")` drives both the buttons and `writer_actions` / `writer_action
action=<label>`, with a uniqueness test. (Writer's `writer_*` tools are not yet listed or
forwarded in iskra-agent; don't copy that gap.)

## 7. Launcher / Settings entry (only if it is a settings page)

Apps need no code in the panel: the .desktop file is enough. A settings page of Iskra Settings
goes in `SETTINGS` in `apps/iskra-desktop/src/runner.rs` (`("Name", "search words", "iskra-settings page")`;
bump the array length) and in `iskra-settings`'s nav (`init`, the `word` arg).

## 8. A test

One `#[test]` for the logic that can break (parsing, the agent's param mapping, label
uniqueness), as Settings' `randr` or Photos' `ai.rs` `finds_json`. Run on Linux (the OrbStack
build VM): `cargo test --manifest-path apps/iskra-foo/Cargo.toml` and `cargo build --release`.
An end-to-end check can go in `apps/iskra-desktop-test/suite/*.toml` (`launch`, `agent foo_state`,
`screenshot NAME region=...`; docs/DESKTOP-TESTS.md).

## 9. Before/after screenshots (DESIGN §9.7)

In the VM (UTM, 1280×800 logical at scale 2): open the app, then
`iskra-agent list_windows` for its id and
`iskra-agent screenshot window_id=<id> save_to=~/Pictures/foo-before.png`; again after the change.
Show both to the user. Then run the `iskra-app-review` checklist.

## Done when

Crate builds; .desktop in data/; both build scripts list it (4 places each); MIME in both
places if relevant; `foo_*` tools in `tools()` + dispatch + app; test passes; screenshots shown;
review checklist clean.
