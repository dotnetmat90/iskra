---
name: iskra-app-review
description: Use when reviewing, auditing or finishing any Iskra app UI change (apps/iskra-*), before showing a UI change to the user, or when asked "does this follow DESIGN.md?". A checklist that checks an app's Rust UI code and screenshots against DESIGN.md (ember on graphite) plus the repo's agent-tool and packaging rules.
---

# Review an Iskra app against DESIGN.md

Read DESIGN.md first. Go through every section; report each finding as
`file:line - rule - fix`. Search hints (ripgrep) assume the repo root and app dir `apps/iskra-foo`.

## 1. Colour and accent (DESIGN §2)

- [ ] No raw colours in the app: every colour comes from `style::` consts.
      `rg -n '0x[0-9A-Fa-f]{6}|from_rgb' apps/iskra-foo/src` (allowed only inside style.rs,
      or paper/document rendering).
- [ ] One accent: ember marks only focus, the selected/active item, and at most ONE
      `Kind::Primary` / `button::suggested` per view. `rg -n 'Kind::Primary|suggested' apps/iskra-foo/src`,
      then check that no single view can show two at once.
- [ ] No gradients, glow, neon, blur on UI surfaces; shadows only on floating panels.
- [ ] Every AI action (chip, button, answer card) uses the ember tint (`Kind::Ai`, `style::ai()`,
      `ai_chip()`, `ai::view`). Non-AI actions never use it.
- [ ] Activity colours appear only in History; app identity colours only on app marks.
- [ ] Documents/pages are paper `#F4F1EC` with ink `#2A2622` (`PAPER`, `INK`).
- [ ] Contrast ≥ 4.5:1 for every text/background pair used. Writer's
      `contrast_pairs` test (`apps/iskra-writer/src/ui/style.rs`) shows how; add pairs it lacks.
- [ ] Colour never carries meaning alone (selected also has a border/fill change, errors have
      words).

## 2. Type (DESIGN §3)

- [ ] Nothing under 12 px: `rg -n '\.size\(([0-9]|1[01])(\.0?)?\)' apps/iskra-foo/src`.
- [ ] Sizes from the scale: 28/20/16/14/13/12 (Writer `FS_*`; Photos helpers
      `title`/`heading`/`body`/`meta`, controls `.size(13)`).
- [ ] Sentence case, verb first, short ("Move to trash", not "Delete File").
- [ ] Polish fits: labels size to content (no fixed widths on text buttons), and there is a
      Polish string for each label (Install's `t()` + `PL` table) or a note that it's missing.
      `.desktop` has `Name[pl]`/`Comment[pl]`.

## 3. Components and layout (DESIGN §4–5)

- [ ] Radii: panels 20, sections 18, cards/inputs 14, buttons 12, small buttons 10, chips 999,
      thumbnails 8.
- [ ] Every clickable target ≥ 44 px (`style::tool`, `chip`, `row` are; check hand-made
      `button::custom(..).padding(..)`; e.g. Writer's 28 px status-bar zoom buttons are not).
- [ ] Icon-only buttons have a tooltip naming the action and its key.
- [ ] Icons: outline, 1.8 px stroke, 18–20 px, coloured by the text colour. No emoji, no filled
      multicolour icons: `rg -n '[\x{1F300}-\x{1FAFF}\x{2600}-\x{27BF}]' apps/iskra-foo/src`.
- [ ] Buttons by role: primary ember/on-ember; secondary surface-3 + line-strong; quiet
      transparent; AI tint; destructive transparent + danger text.
- [ ] Layout: toolbar on top, content, optional right side panel 320–360 px; 8 px grid
      (8, 12, 16, 20, 24, 40, 56); full-screen views 40 v / 56 h padding.
- [ ] Lists: rows ≥ 44 px, gaps or hairlines, no cards inside cards.
- [ ] Forms: label above field, fields surface-3, 44 px, radius 14.
- [ ] State is shown: file/page/position, unsaved edits ("Unsaved edits kept"), busy text.
- [ ] Empty state has a title, a hint and one primary action.
- [ ] No "Are you sure?" where undo, trash or History would do.
- [ ] AI is in the side panel, chips or ask field, never a separate chat window.

## 4. Keyboard and focus (DESIGN §7)

- [ ] Every action reachable by keyboard; common keys bound (Ctrl+O/S/Z, arrows, Delete, F11).
      Photos: `event::listen_with` keeping only `Status::Ignored`, mapped in `Msg::Key`.
- [ ] `on_escape` closes the innermost dialog/panel/mode.
- [ ] Every custom button style draws the 2 px ember focus ring from its `focus` flag.
- [ ] Text inputs focus with an ember border (`style::input` or the theme).

## 5. Agent tools (DESIGN §7, §9.6)

- [ ] Every button/menu label has an agent tool of the same name:
      `foo_<label_in_snake_case>` in `apps/iskra-agent/src/main.rs` `tools()`, or Writer-style
      `foo_action action=<label>` from one LABELS table. Compare the list of `style::tool(`/`chip(`
      labels with the `foo_` tools.
- [ ] The dispatch arm `n if n.starts_with("foo_") => app_call("foo", n, p)` exists.
- [ ] A `foo_state` tool returns what the user sees.
- [ ] Destructive tools say "Ask the user first." in their description.
- [ ] The app answers every listed tool (no "unknown tool" for a listed name).

## 6. Responsiveness and scale (DESIGN §8)

- [ ] Works from 1024×640 to 4K; side panel and toolbars don't clip at 1024 wide (use
      `flex_row` or `responsive` like Writer/Photos).
- [ ] Borders on whole pixels at scale 1, 1.5, 2.

## 7. Code and packaging

- [ ] Rust only; libcosmic only (no GTK/Qt/C UI crates); no HTTP/TLS in the app (AI goes through
      `ai::ask`).
- [ ] Reuses `iskra-photos/src/{style,ipc,ai}.rs` or Writer's style by `#[path]`, no copied
      token tables.
- [ ] Blocking work off the UI thread (`ipc::blocking`); root via `pkexec` on a thread.
- [ ] libcosmic at rev 93eb5d71 (Cargo.lock or `rev =`).
- [ ] Packaged: `.desktop` in `data/`; listed in both `linux/build-image.sh` and
      `linux/x86_64/build-image.sh` (copy, build, install, .desktop); MIME in
      `linux/files/etc/xdg/mimeapps.list` and the x86_64 heredoc.
- [ ] At least one `#[test]`, passing.

## 8. Evidence

- [ ] Before/after screenshots from the VM
      (`iskra-agent screenshot window_id=<id> save_to=~/Pictures/<name>.png`), shown to the user.
      Look at them for the items above; code review alone misses spacing and contrast.

## Known deviations in the current apps (don't copy them)

- Two style modules disagree (`apps/iskra-photos/src/style.rs` vs `apps/iskra-writer/src/ui/style.rs`):
  theme `radius_xl` 20 vs 12 (stock libcosmic buttons use it; DESIGN says 12), quiet and danger
  buttons without the `line` border in Photos, `primary_container_bg` surface-3 vs surface-2.
- Space Grotesk isn't installed; headings use Inter Display / Inter SemiBold.
- Only Install has Polish UI strings; Photos, Player, PDF are English-only, and their .desktop
  files lack `Name[pl]`.
- Some tool names differ from labels: Photos "Move to trash" → `photos_delete`, "Details" →
  `photos_show_info`.
- Writer's `writer_*` tools exist on its socket but aren't in iskra-agent's `tools()` or dispatch.
- Writer's status bar zoom buttons are under 44 px.
- `linux/x86_64/build-image.sh` doesn't build Photos, Player, PDF, Writer, Install or History,
  and its inline mimeapps.list has only Iskra Run's types.
- Writer's .desktop lives in `linux/files/usr/share/applications/`, the others in `apps/*/data/`.
