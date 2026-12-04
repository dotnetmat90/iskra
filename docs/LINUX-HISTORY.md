# Iskra History

Back and Forward for the whole desktop: Iskra remembers the windows you worked in, and brings one
back, either by switching to it or, if it was closed, by reopening it with the same file, folder,
directory or web page. Crate: `apps/iskra-history` (pure Rust: wayland-client, tiny-skia, ab_glyph).

## Use

| | |
|---|---|
| `iskra-history daemon` | records (start it with the session) |
| `iskra-history show` | the timeline overlay (Super+`; Super+H is COSMIC's focus-left) |
| `iskra-history back` / `forward` | one step (Super+[ and Super+]) |
| `iskra-history list [query=… app=… since=ms limit=n]` | the history as JSON |
| `iskra-history restore id=N`, `delete id=N` | one entry |
| `iskra-history pause on=true` / `on=false` | stop / resume recording |
| `iskra-history tools` | the tool definitions for AI agents |

In the timeline: type to search titles and apps, arrows (and Tab, Home, End) to move, Enter or a
click to open, Delete to forget an entry, Esc to close. It opens with the window before the current
one selected, so Super+`, Enter works like Alt+Tab.

## What it records

The daemon watches `ext_foreign_toplevel_list_v1`, `zcosmic_toplevel_info_v1` (v3: state and
`ext_workspace_enter`) and `ext_workspace_manager_v1`. An entry is one visit to a window:
time, last seen, app id, title, workspace, maximized/fullscreen, the compositor's window
identifier, a thumbnail (`ext_image_copy_capture`, at most 480×300) and the saved state:

* **process**: cosmic-comp does not tell clients which process owns a window, so the daemon finds
  it in `/proc` (our processes whose program matches the app id or its `.desktop` Exec, not
  helpers like Chromium's `--type=renderer`; with several, the one the title names, else the
  newest). Then the command line and working directory.
* **documents and folders** (COSMIC Text Editor, COSMIC Files): the title as a path, or the path in
  the process's arguments or open files that the title names, or that name under its cwd or home.
* **terminals** (COSMIC Terminal): the shell whose cwd the title shows (else the newest), its cwd,
  and the command running in it (the terminal's foreground process group).
* **Chromium**: the URL, by matching the page title against the newest session file,
  `~/.config/chromium/Default/Sessions/Session_*` (SNSS `UpdateTabNavigation` records).
  No setup, nothing to enable; but the file is written a few seconds after a page loads, often
  before the page's title is known (then the newest navigation is taken, which with several
  windows can be another window's page), and two tabs with the same title can mix up. The DevTools protocol would be exact, but needs Chromium
  started with `--remote-debugging-port`, which lets any local process drive the browser, so it
  is not used.

A focus that lasts under a second is not an entry, and returning to the same window after such a
flicker continues the visit. When a window's title changes during a visit, the entry follows it.

## Going back

Back/Forward walk the visits like a browser's history, skipping entries of the window you are
on. If the window is still open it is un-minimized and activated (the compositor switches to its
workspace) and maximized again if it was. If it was closed, the app is started again (editor with
the file, files with the folder, terminal in the directory, Chromium with `--new-window <url>`,
anything else with its saved command line), and when its window appears it is moved to the old
workspace (`move_to_ext_workspace`) and maximized or made fullscreen as before. A focus that a
Back/Forward caused doesn't add an entry; focusing something yourself adds one and puts you back
at "now".

A terminal's command is shown but not run again: re-running commands by itself is not safe.

## Where it lives, privacy

* `~/.local/state/iskra/history/history.json` (at most 2000 entries, oldest dropped with their
  thumbnails), `thumbs/<id>.png`, and `paused` while recording is paused. The folder is 0700.
* `~/.config/iskra/history-deny`: one pattern per line, matched (ignoring case) against the app id
  and the title; such windows are never recorded. It is created with password managers
  (KeePassXC, Bitwarden, 1Password, Seahorse, Secrets) and private browser windows (Incognito,
  Private Browsing, InPrivate), and re-read when you edit it. Iskra's own shell (`iskra-*`) is
  never recorded.

## For AI agents

`$XDG_RUNTIME_DIR/iskra-history.sock`, JSON lines like iskra-agent's:
`{"tool": "history_list", "params": {"query": "notes"}}` → `{"ok": …}` or `{"error": "…"}`.
Tools: `history_list` (since, app, query, limit), `history_back`, `history_forward`,
`history_restore` (id), `history_delete` (id), `history_pause` (on).

## Limits

* The pid is a guess when one app runs several windows in one or more processes (COSMIC Terminal
  runs all its windows in one process: then the title picks the shell). The exact fix is small
  and in the compositor: a `pid` event on `zcosmic_toplevel_handle_v1` (a v4 of
  cosmic-toplevel-info), sent from cosmic-comp's toplevel-info handler with
  `client.get_credentials(&dh).pid` — smithay already has it.
* A window can't be put back at its old position: COSMIC tiles or places windows itself and the
  protocols offer no move. Workspace and maximized/fullscreen are restored.
* The timeline reads the compositor's keymap itself (pure Rust, no xkbcommon): the first two
  levels of the first layout group, Shift only; no AltGr characters, no key repeat.
* Restoring a closed editor tab or a Chromium page reopens it in a new window.
