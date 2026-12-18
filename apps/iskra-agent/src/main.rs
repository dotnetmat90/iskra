//! iskra-agent: everything a user does on Iskra Linux's desktop, as an API.
//!
//!   iskra-agent daemon            serves $XDG_RUNTIME_DIR/iskra-agent.sock (JSON lines) and
//!                                 iskra-comp.sock (the panel's protocol, served here)
//!   iskra-agent mcp               an MCP server on stdio, for AI agents (Claude Code, the panel, ...)
//!   iskra-agent <tool> [k=v ...]  one call from a shell, e.g. `iskra-agent screenshot`
//!   iskra-agent tools             the tool list
//!
//! See docs/LINUX-DESKTOP.md ("For AI agents").

mod ai;
mod brightness;
mod capture;
mod clip;
mod keys;
mod pointer;
/// The launcher's search, shared with the panel.
#[path = "../../iskra-desktop/src/runner.rs"]
mod runner;
mod wl;

use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::Engine;
use serde_json::{json, Map, Value};

fn runtime() -> PathBuf {
    PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR").unwrap_or_else(|| "/tmp".into()))
}

/// The tools: name, what it does (for the model), its parameters (JSON Schema properties) and
/// which are required.
pub fn tools() -> Vec<(&'static str, &'static str, Value, Vec<&'static str>)> {
    let int = |d: &str| json!({"type": "integer", "description": d});
    let s = |d: &str| json!({"type": "string", "description": d});
    vec![
        ("desktop_state", "Screen size, the windows (id, app, title, state) and which one is active.", json!({}), vec![]),
        ("list_windows", "The open windows: id, app_id, title, active, minimized, maximized, fullscreen.", json!({}), vec![]),
        ("window_action", "Act on a window by id: activate (focus, restoring it if minimized), minimize, restore, close, maximize, unmaximize, fullscreen, unfullscreen.",
            json!({"id": int("Window id from list_windows"), "action": {"type": "string", "enum": ["activate", "minimize", "restore", "close", "maximize", "unmaximize", "fullscreen", "unfullscreen"]}}), vec!["id", "action"]),
        ("list_apps", "Installed apps that can be launched (name and command).", json!({}), vec![]),
        ("launch_app", "Start an app by its name from list_apps (or a command line). dgpu: on the discrete GPU of a laptop with two (see gpu_info's hybrid), for games and 3D.",
            json!({"name": s("App name, e.g. Chromium"), "command": s("Or a command line to run"), "dgpu": {"type": "boolean"}}), vec![]),
        ("gpu_info", "The GPUs (vendor, model, PCI ID, kernel driver in use), whether apps can run on a discrete GPU (hybrid), and for NVIDIA the driver chosen, the recommended one and whether NVIDIA's own can be used.", json!({}), vec![]),
        ("gpu_driver", "Switch the NVIDIA driver: proprietary (NVIDIA's, Turing/GTX 16xx and newer) or open (nouveau + NVK). Installs and removes packages; asks the user for their password. Ask the user first; then offer to reboot when it says reboot.",
            json!({"nvidia": {"type": "string", "enum": ["proprietary", "open"]}}), vec!["nvidia"]),
        ("ai_ask", "Ask the user's chosen AI (Settings › AI: any provider, or a model on this computer) one question, for apps: a prompt, optional text and image files; json asks for a JSON-only answer. Returns {text, json}. Error no_key: AI is not set up (no provider, or no key).",
            json!({"prompt": s("What to do"), "text": s("The text to work on (a selection or document)"), "images": {"type": "array", "items": {"type": "string"}, "description": "Image file paths (PNG, JPEG, WebP, GIF)"}, "json": {"type": "boolean"}}), vec!["prompt"]),
        ("ai_settings", "The AI switches: European AI only (eu_only), cloud use, the chosen models and which providers are European. eu_only=true turns European AI only on. It cannot be turned off here: the user does that in Settings › AI.",
            json!({"eu_only": {"type": "boolean", "description": "true: turn European AI only on (false is refused)"}}), vec![]),
        ("open", "Open a URL in the browser or a file/folder in its app (xdg-open).", json!({"target": s("URL or absolute path")}), vec!["target"]),
        ("screenshot", "Take a screenshot of the whole screen, or of one window by id. Returns the image. Without save_to the whole screen is at its logical size, so its coordinates are pointer_click's.",
            json!({"window_id": int("Optional window id"), "save_to": s("Optional file to also save the PNG to, or a folder ending in / (~/ is the home folder)")}), vec![]),
        ("clipboard_get", "Read the text on the clipboard.", json!({}), vec![]),
        ("clipboard_set", "Put text on the clipboard.", json!({"text": s("Text to copy")}), vec!["text"]),
        ("type_text", "Type text into the focused window, as if typed on the keyboard (any language).", json!({"text": s("Text to type")}), vec!["text"]),
        ("press_keys", "Press a key or combination in the focused window, e.g. ctrl+c, ctrl+shift+t, Return, alt+F4, super.", json!({"keys": s("The combination")}), vec!["keys"]),
        ("pointer_click", "Click at (x, y) in logical pixels (as a full-screen screenshot without save_to shows them), or where the pointer is.",
            json!({"x": int("X"), "y": int("Y"), "button": {"type": "string", "enum": ["left", "right", "middle"]}, "count": int("1, or 2 for a double click")}), vec![]),
        ("pointer_move", "Move the pointer to (x, y) in logical pixels.", json!({"x": int("X"), "y": int("Y")}), vec!["x", "y"]),
        ("scroll", "Scroll by wheel steps (positive is down), at (x, y) if given.", json!({"clicks": int("Steps"), "x": int("X"), "y": int("Y")}), vec!["clicks"]),
        ("recent_changes", "What happened on the desktop (windows opened, closed, focused, minimized, renamed) since a sequence number.",
            json!({"since": int("Last seq you saw; 0 for all kept")}), vec![]),
        ("wait_for_change", "Wait until the window list changes (or timeout); returns the new state and its generation.",
            json!({"gen": int("Generation you last saw"), "timeout_s": int("Seconds, at most 60")}), vec![]),
        ("volume", "Get the output volume, or set it (0-100).", json!({"set": int("New volume in percent")}), vec![]),
        ("brightness", "Get the screen brightness (%), or change it by step (+5, -5) or set it with percent. Never below 1%.",
            json!({"step": int("Percent to add or subtract, e.g. 5 or -5"), "percent": int("New brightness in percent (1-100)")}), vec![]),
        ("dictate", "Record speech from the microphone and return it as text (Whisper, on this machine).",
            json!({"seconds": int("Longest recording, default 15; it stops at silence"), "keep_fillers": {"type": "boolean"}}), vec![]),
        ("search", "Search as the launcher does (Super): apps, open windows, a calculator and unit conversion (\"2*21\", \"10 km in mi\"), session actions, settings pages, files by name, URLs and web search; \"> cmd\" is a shell command. Each result says which tool call runs it (\"do\"); run=N runs result N now.",
            json!({"query": s("What to look for"), "run": int("Optional: run this result (index) at once")}), vec!["query"]),
        ("session", "Lock the screen, put the computer to sleep (suspend), or log out, restart or shut down (ask the user first for those).", json!({"action": {"type": "string", "enum": ["lock", "suspend", "logout", "reboot", "poweroff"]}}), vec!["action"]),
        ("snapshots", "System snapshots (taken before every update) and hourly /home snapshots: id, when, kind, description, packages, which one is running.", json!({}), vec![]),
        ("snapshot_create", "Snapshot the system now, e.g. before a risky change. Kept until deleted. Asks the user for their password.",
            json!({"description": s("What it is for")}), vec![]),
        ("snapshot_diff", "Packages added, removed and changed since a system snapshot.", json!({"id": int("Snapshot id")}), vec!["id"]),
        ("snapshot_rollback", "Make a system snapshot the system again from the next boot (the current one is kept as a snapshot). Ask the user first; then offer to reboot.",
            json!({"id": int("Snapshot id")}), vec!["id"]),
        ("snapshot_restore", "Copy a file or folder under /home back from an hourly /home snapshot (what is there now is kept as path.~1~).",
            json!({"id": int("/home snapshot id"), "path": s("Absolute path under /home")}), vec!["id", "path"]),
        ("history_list", "The user's window history, newest first: id, time and until (ms since epoch), app_id, title, workspace, open (still open), saved (pid, argv, cwd, file, url, command), thumb (PNG path), category (writing, research, media) and moment (the id of its stretch of work); plus closed (ids of closed windows, newest first).",
            json!({"since": int("Only entries seen since this time (ms since epoch)"), "app": s("Only this app (substring of app_id)"), "query": s("Search titles and app ids"), "limit": int("At most this many, default 50")}), vec![]),
        ("history_search", "Search the window history by words in titles and app ids (like history_list with query).",
            json!({"query": s("Words to find"), "since": int("Only entries seen since this time (ms since epoch)"), "limit": int("At most this many, default 50")}), vec!["query"]),
        ("hub", "Open the Hub (the spark button: ask bar, recent work, pinned apps), or close it if it is open.", json!({}), vec![]),
        ("history_show", "Open the History timeline on the screen (the taskbar's History button).", json!({}), vec![]),
        ("history_back", "Go back to the previous window in the history (activates it, or reopens it with its file, folder, URL or directory).", json!({}), vec![]),
        ("history_forward", "Go forward again after history_back.", json!({}), vec![]),
        ("history_restore", "Bring back one history entry by id (activate its window, or relaunch the app with its saved state), or with moment, every window of that moment (Restore all).",
            json!({"id": int("Entry id from history_list"), "moment": int("Moment id from history_list")}), vec![]),
        ("history_delete", "Remove one entry by id, or every entry seen between from and to (ms since epoch, e.g. Delete this hour), with thumbnails. Ask the user first for a range.",
            json!({"id": int("Entry id"), "from": int("Start of a time range"), "to": int("End of a time range")}), vec![]),
        ("history_pause", "Pause (on=true) or resume (on=false) recording; without on, says whether it is paused.", json!({"on": {"type": "boolean"}}), vec![]),
        ("history_resume", "Resume History recording (the same as history_pause with on=false).", json!({}), vec![]),
        ("history_state", "Whether History recording is paused: {\"paused\": bool}. Cheap.", json!({}), vec![]),
        ("windows_apps", "Windows programs installed with Iskra Run (Wine): id, name, entries, settings.", json!({}), vec![]),
        ("windows_app_install", "Install or run a Windows .exe/.msi. The user is shown the file and where it came from and must click Install; returns what was installed, or an error if they did not.", json!({"file": s("Path of the .exe or .msi")}), vec!["file"]),
        ("windows_app_run", "Start a Windows program from windows_apps.", json!({"id": s("App id"), "entry": int("Which shortcut, default 0")}), vec!["id"]),
        ("windows_app_logs", "The installer's and the last run's output of a Windows program.", json!({"id": s("App id")}), vec!["id"]),
        ("windows_app_uninstall", "Delete a Windows program, its Wine folder and launcher entries. Ask the user first.", json!({"id": s("App id")}), vec!["id"]),
        // The installer (apps/iskra-install), on the live medium: each step of its window.
        ("install_options", "Installer (live medium): the languages, keyboard layouts, time zones and disks to choose from; each disk says whether it can be erased (refused) or shared with the system on it (no_alongside), and why not.", json!({}), vec![]),
        ("install_keyboard", "Installer: switch the keyboard to a layout now, so the user can try it.", json!({"layout": s("Layout id from install_options, e.g. pl")}), vec!["layout"]),
        ("install_plan", "Installer: what installing with these choices would do: the partitions erased or kept, the new ones and their sizes. Writes nothing. Show it to the user before install_start.",
            install_params(false), vec!["disk", "user"]),
        ("install_start", "Installer: install Iskra Linux; erases what install_plan shows. Only after the user has seen that plan and said yes: then pass confirmed=true. Runs in the background: follow it with install_progress, then offer to restart (session reboot).",
            install_params(true), vec!["disk", "user", "password", "confirmed"]),
        ("install_progress", "Installer: the install started by install_start: its step and percent, or done, or the error.", json!({}), vec![]),
        // Iskra Photos, Player and PDF answer these themselves (app_call: their own sockets).
        ("photos_open", "Open a picture (or a folder of pictures) in Iskra Photos; starts it if needed. Returns its state.", json!({"path": s("Image file or folder (~/ is the home folder)")}), vec!["path"]),
        ("photos_state", "Iskra Photos now: file, index and count in the folder, size, format, frames, zoom, unsaved edits, slideshow.", json!({}), vec![]),
        ("photos_list", "The pictures in the open folder, in order, and which one is shown.", json!({}), vec![]),
        ("photos_info", "The shown picture's file details and EXIF (camera, date taken, exposure, GPS...).", json!({}), vec![]),
        ("photos_next", "Show the next picture in the folder.", json!({}), vec![]),
        ("photos_prev", "Show the previous picture in the folder.", json!({}), vec![]),
        ("photos_goto", "Show a picture of the folder by index (from photos_list) or file name.", json!({"index": int("Index"), "name": s("Or the file name")}), vec![]),
        ("photos_zoom", "Fit the picture to the window, or show it at actual size (100%).", json!({"mode": {"type": "string", "enum": ["fit", "actual"]}}), vec!["mode"]),
        ("photos_rotate", "Rotate the shown picture by 90 degrees (photos_save writes it to the file).", json!({"direction": {"type": "string", "enum": ["left", "right"]}}), vec!["direction"]),
        ("photos_flip", "Flip the shown picture (photos_save writes it to the file).", json!({"axis": {"type": "string", "enum": ["horizontal", "vertical"]}}), vec!["axis"]),
        ("photos_save", "Save the rotations and flips to the file (an SVG is saved as a PNG next to it). Ask the user first.", json!({}), vec![]),
        ("photos_slideshow", "Start (on=true) or stop (on=false) a fullscreen slideshow of the folder.", json!({"on": {"type": "boolean"}}), vec![]),
        ("photos_details", "Show (on=true) or hide (on=false) the Details panel (the file details and EXIF photos_info returns).", json!({"on": {"type": "boolean"}}), vec![]),
        ("photos_crop", "Crop the middle of the shown picture to an aspect ratio, turned to match the picture (photos_save writes it).", json!({"ratio": {"type": "string", "enum": ["1:1", "4:3", "3:2", "16:9"]}}), vec!["ratio"]),
        ("photos_undo_edits", "Drop the unsaved rotations, flips and crops of the shown picture.", json!({}), vec![]),
        ("photos_find_similar", "Find the photos in the folder that look like the shown one; the filmstrip then shows them. Returns their names.", json!({}), vec![]),
        ("photos_describe", "Describe this photo: the AI looks at the shown picture; the answer also shows in the details panel.", json!({}), vec![]),
        ("photos_best10", "Best 10 for an album: the AI picks the best photos near the shown one; the filmstrip then shows them.", json!({}), vec![]),
        ("photos_show_all", "Show all the folder's photos in the filmstrip again (after photos_find_similar).", json!({}), vec![]),
        ("photos_trash", "Move the shown picture to the trash (not a permanent delete) and show the next one. Ask the user first.", json!({}), vec![]),
        ("photos_set_wallpaper", "Make the shown picture the desktop wallpaper.", json!({}), vec![]),
        ("photos_open_with", "Without app: the apps that can open the shown picture. With app: open it in that app.", json!({"app": s("App name from the list")}), vec![]),
        ("player_state", "Iskra Player now: playing, track (id, title, artist, album, path), position and duration (s), volume (0-100), shuffle, repeat, queue.", json!({}), vec![]),
        ("player_library", "Tracks in the music library (~/Music): id, title, artist, album, track, year, seconds, path.", json!({"query": s("Search title, artist and album"), "limit": int("At most this many, default 100")}), vec![]),
        ("player_albums", "Albums in the library: album, artist, year, tracks.", json!({"query": s("Search")}), vec![]),
        ("player_play", "Play: a track by id (with the rest of its album), ids (a list), an album, an artist, a search query, or a file/folder path. Nothing given: resume. Starts Iskra Player if needed.",
            json!({"id": int("Track id from player_library"), "ids": {"type": "array", "items": {"type": "integer"}}, "album": s("Album name"), "artist": s("Artist name"), "query": s("Search"), "path": s("Audio file or folder")}), vec![]),
        ("player_pause", "Pause playback.", json!({}), vec![]),
        ("player_toggle", "Play or pause.", json!({}), vec![]),
        ("player_stop", "Stop playback.", json!({}), vec![]),
        ("player_next", "Next track in the queue.", json!({}), vec![]),
        ("player_prev", "Previous track in the queue.", json!({}), vec![]),
        ("player_seek", "Jump to a position in the track.", json!({"seconds": {"type": "number", "description": "Position in seconds"}}), vec!["seconds"]),
        ("player_volume", "Set the player's volume (0-100; the system volume is the volume tool).", json!({"percent": int("0-100")}), vec!["percent"]),
        ("player_shuffle", "Shuffle on or off.", json!({"on": {"type": "boolean"}}), vec!["on"]),
        ("player_repeat", "Repeat off, all (the queue) or one (the track).", json!({"mode": {"type": "string", "enum": ["off", "all", "one"]}}), vec!["mode"]),
        ("player_queue", "The play queue and the position in it.", json!({}), vec![]),
        ("player_enqueue", "Add a track (by id or path) to the queue: at the end, or next=true to play it next.", json!({"id": int("Track id"), "path": s("Or an audio file"), "next": {"type": "boolean"}}), vec![]),
        ("player_dequeue", "Remove a track from the queue by its index there.", json!({"index": int("Index in player_queue")}), vec!["index"]),
        ("player_play_mood", "Play something calm (or another mood): the AI picks songs of that mood from the library and the Player plays them.", json!({"mood": s("Mood, default calm")}), vec![]),
        ("player_rescan", "Read ~/Music again (after files were added).", json!({}), vec![]),
        ("player_show", "Show a page of Iskra Player: albums, artists, songs or queue, or one album or artist; search filters it.",
            json!({"view": {"type": "string", "enum": ["albums", "artists", "songs", "queue"]}, "album": s("Album name"), "artist": s("Artist name"), "search": s("Search text")}), vec![]),
        ("pdf_open", "Open a PDF in Iskra PDF; starts it if needed. Returns its state.", json!({"path": s("PDF file (~/ is the home folder)")}), vec!["path"]),
        ("pdf_state", "Iskra PDF now: file, title, pages, current page, visible pages, zoom, dark mode, sidebar, search.", json!({}), vec![]),
        ("pdf_goto_page", "Show a page (1 is the first).", json!({"page": int("Page number")}), vec!["page"]),
        ("pdf_next", "Show the next page.", json!({}), vec![]),
        ("pdf_prev", "Show the previous page.", json!({}), vec![]),
        ("pdf_zoom", "Zoom: fit-width, fit-page, in, out, or a percent.", json!({"mode": {"type": "string", "enum": ["fit-width", "fit-page", "in", "out"]}, "percent": {"type": "number", "description": "Zoom in percent (100 = actual size)"}}), vec![]),
        ("pdf_search", "Find text in the whole PDF: highlights the matches and shows the first; returns the count and each match's page and surrounding text.", json!({"query": s("Text to find (case ignored); empty clears")}), vec!["query"]),
        ("pdf_search_next", "Show the next (or with back=true the previous) search match.", json!({"back": {"type": "boolean"}}), vec![]),
        ("pdf_text", "The text of a page (default: the current one), to read or quote the document.", json!({"page": int("Page number")}), vec![]),
        ("pdf_copy", "Copy a page's text (default: the current one) to the clipboard.", json!({"page": int("Page number")}), vec![]),
        ("pdf_outline", "The document's outline (bookmarks): title, page, depth.", json!({}), vec![]),
        ("pdf_dark", "Dark pages (inverted colors) on or off.", json!({"on": {"type": "boolean"}}), vec!["on"]),
        ("pdf_sidebar", "Show or hide (on) the page thumbnails (left) or the outline and marks (right); none hides both.", json!({"mode": {"type": "string", "enum": ["thumbnails", "outline", "none"]}, "on": {"type": "boolean"}}), vec!["mode"]),
        ("pdf_tool", "What clicks on a page do for the user: highlight (drag over text), note (click to add one), sign (draw a signature), or none.", json!({"tool": {"type": "string", "enum": ["highlight", "note", "sign", "none"]}}), vec!["tool"]),
        ("pdf_highlight", "Highlight the first place a text occurs on a page (default: the current page). Not saved until pdf_save.", json!({"text": s("Text on the page"), "page": int("Page number")}), vec!["text"]),
        ("pdf_note", "Add a sticky note to a page (default: the current one) at x, y points from its top-left corner (default 36, 36). Not saved until pdf_save.", json!({"text": s("The note"), "page": int("Page number"), "x": {"type": "number"}, "y": {"type": "number"}}), vec!["text"]),
        ("pdf_marks", "The highlights, notes and signatures in the document: kind, page, note text, saved or not.", json!({}), vec![]),
        ("pdf_undo_mark", "Remove the last unsaved highlight, note or signature stroke.", json!({}), vec![]),
        ("pdf_save", "Write the unsaved highlights, notes and signatures into the PDF file. Ask the user first.", json!({}), vec![]),
        ("pdf_summarize", "Summarize the open PDF with AI; the summary also shows in the outline panel.", json!({}), vec![]),
        ("pdf_edit_in_writer", "Open the document's text in Iskra Writer (a new .txt next to the PDF, or in ~/Documents).", json!({}), vec![]),
        ("pdf_show_text", "Show (on=true) or hide the panel with the current page's selectable text.", json!({"on": {"type": "boolean"}}), vec!["on"]),
        ("pdf_print_to_file", "Print the document to a PDF file (a copy at that path).", json!({"path": s("Target .pdf file")}), vec!["path"]),
        ("writer_open", "Open a document (.docx, .odt, .rtf, Markdown, text) in Iskra Writer; starts it if needed.", json!({"path": s("Document file (~/ is the home folder)")}), vec!["path"]),
        ("writer_state", "Iskra Writer now: document, path, saved state, page and pages, words, language, track changes, tab, open panel, selected text, zoom.", json!({}), vec![]),
        ("writer_actions", "The names of every Writer action (menu and ribbon commands) writer_action accepts.", json!({}), vec![]),
        ("writer_action", "Run a Writer action by its name from writer_actions, e.g. Bold, Heading 1, Export PDF, Track changes. Ask the user before Save or Quit.", json!({"action": s("Action name")}), vec!["action"]),
        ("writer_ask", "Ask Iskra about the open document in Writer's side panel (the selection or paragraph is the context). Returns the answer.", json!({"prompt": s("Question or instruction")}), vec!["prompt"]),
        ("stage_open", "Open a presentation (.pptx, .odp) in Iskra Stage; starts Stage if needed. Old .ppt files give a message to save them as .pptx first.", json!({"path": s("Presentation file (~/ is the home folder)")}), vec!["path"]),
        ("stage_state", "Iskra Stage now: file, slide and slide count, size, selected shape, the shapes and their texts on the shown slide, every slide's title, view, unsaved edits.", json!({}), vec![]),
        ("stage_add_slide", "Add a slide after the shown one and show it. layout: 0 title, 1 content (default), 2 section, 3 two content, 4 picture with caption, 5 blank (or those words); title, body (one line per bullet) and notes are optional. Not saved.", json!({"layout": s("0 to 5, or title, content, section, two, picture, blank"), "title": s("Slide title"), "body": s("Bullets, one per line"), "notes": s("Speaker notes")}), vec![]),
        ("stage_set_text", "Set the text of a shape: slide (1-based, default the shown one), shape (its number in stage_state shapes, or its name; default the title), text (lines make paragraphs). Not saved.", json!({"slide": {"description": "Slide number, from 1"}, "shape": {"description": "Shape number (0 is the first) or name"}, "text": s("The new text")}), vec!["text"]),
        ("stage_export_pdf", "Export the whole presentation as a PDF (one page per slide, 1920 px wide). path defaults to the presentation's own name with .pdf.", json!({"path": s("PDF file to write (~/ is the home folder)")}), vec![]),
        ("grid_open", "Open a spreadsheet (.xlsx, .xls, .ods, .csv) in Iskra Grid, or start a new one from a template; starts Grid if needed.", json!({"path": s("Spreadsheet file (~/ is the home folder)"), "template": s("Instead of a file: budget, invoice, timesheet or gradebook")}), vec![]),
        ("grid_state", "Iskra Grid now: sheet and sheet names, active cell, selection, used range, cell count, path, saved state, whether undo and redo are possible.", json!({}), vec![]),
        ("grid_get", "A range of the open sheet as JSON: values and formulas row by row (at most 20,000 cells).", json!({"range": s("A1:C3"), "sheet": s("Sheet name (default: the shown sheet)")}), vec!["range"]),
        ("grid_set", "Set a cell: text, a number, true/false, or a formula starting with =. Not saved until grid_action Save.", json!({"cell": s("B2"), "value": {"description": "Text, number, boolean or a formula such as =SUM(A1:A9)"}}), vec!["cell", "value"]),
        ("grid_action", "Run a Grid action: Undo, Redo, Bold, Italic, Underline, Clear cells, Add sheet, Delete sheet, Save, Export PDF. Ask the user before Save, which overwrites the file.", json!({"action": s("Action name")}), vec!["action"]),
    ]
}


/// The installer's choices (iskra_install::Config), and the secrets with install_start.
fn install_params(secrets: bool) -> Value {
    let s = |d: &str| json!({"type": "string", "description": d});
    let b = |d: &str| json!({"type": "boolean", "description": d});
    let mut p = json!({
        "disk": s("Disk path from install_options, e.g. /dev/nvme0n1"),
        "alongside": b("Keep the disk's partitions and use its free space (default: erase the whole disk)"),
        "encrypt": b("LUKS2 full-disk encryption"),
        "user": s("User name: lowercase letters, digits, - and _"),
        "full_name": s("The user's full name"),
        "hostname": s("Computer name (default iskra)"),
        "language": s("pl_PL.UTF-8 or en_US.UTF-8"),
        "keymap": s("Keyboard layout id"),
        "timezone": s("e.g. Europe/Warsaw"),
    });
    if secrets {
        p["password"] = s("The user's password, as the user typed it");
        p["passphrase"] = s("The disk passphrase (with encrypt), at least 8 characters");
        p["confirmed"] = b("true: the user saw install_plan and agreed to it");
    }
    p
}

struct Daemon {
    wl: Arc<wl::Shared>,
    pointer: Option<pointer::Pointer>,
    super_taps: AtomicU64,
    panel_settings: AtomicU64,
    shots: AtomicU64,
    /// What Super+D minimised, to restore with the next press.
    hidden: Mutex<Vec<u64>>,
}

impl Daemon {
    fn panel_list(&self) -> (u64, String) {
        let snap = self.wl.snap.lock().unwrap();
        let mut out = format!(
            "super {}\nscreen {} {}\npanel-settings {}\n",
            self.super_taps.load(Ordering::Relaxed),
            snap.screen.0,
            snap.screen.1,
            self.panel_settings.load(Ordering::Relaxed)
        );
        let clean = |s: &str| s.replace(['\t', '\n', '\r'], " ");
        for w in snap.windows.iter().filter(|w| !w.app_id.starts_with("iskra-")) {
            out += &format!("{}\t{}\t{}\t{}\t{}\n", w.id, w.active as u8, w.minimized as u8, clean(&w.app_id), clean(&w.title));
        }
        (snap.gen, out)
    }

    fn bump(&self, counter: &AtomicU64) {
        counter.fetch_add(1, Ordering::Relaxed);
        self.wl.snap.lock().unwrap().gen += 1;
        self.wl.changed.notify_all();
    }

    /// One line of the panel's protocol.
    fn panel(&self, line: &str) -> String {
        let (cmd, arg) = line.split_once(' ').unwrap_or((line, ""));
        match cmd {
            "wait" => {
                let seen: u64 = arg.parse().unwrap_or(u64::MAX);
                let mut snap = self.wl.snap.lock().unwrap();
                while snap.gen == seen {
                    snap = self.wl.changed.wait(snap).unwrap();
                }
                drop(snap);
                let (gen, list) = self.panel_list();
                format!("gen {gen}\n{list}")
            }
            "list" => self.panel_list().1,
            "super" => {
                self.bump(&self.super_taps);
                String::new()
            }
            "panel-settings" => {
                self.bump(&self.panel_settings);
                String::new()
            }
            "wallpaper" => {
                set_wallpaper(arg);
                String::new()
            }
            "quit" => {
                session("logout");
                String::new()
            }
            // Super+D: minimise every window, or bring back what it minimised.
            "show-desktop" => {
                let shown: Vec<u64> =
                    self.wl.windows().iter().filter(|w| !w.minimized && !w.app_id.starts_with("iskra-")).map(|w| w.id).collect();
                let mut hidden = self.hidden.lock().unwrap();
                let (ids, what) = if shown.is_empty() { (std::mem::take(&mut *hidden), "activate") } else { (shown, "minimize") };
                for &id in &ids {
                    let _ = self.wl.act(id, what);
                }
                if what == "minimize" {
                    *hidden = ids;
                }
                String::new()
            }
            "activate" | "minimize" | "close" => {
                if let Ok(id) = arg.parse() {
                    let _ = self.wl.act(id, cmd);
                }
                String::new()
            }
            _ => String::new(),
        }
    }

    /// The launcher's results, each with the tool call that does what choosing it does. The AI
    /// row is left out: the caller is the AI.
    fn search(&self, query: &str) -> Vec<(runner::Hit, (String, Value))> {
        use runner::Run;
        let all = apps();
        let apps: Vec<runner::App> = all.iter().map(|(n, e, k)| runner::App { name: n, exec: e, keywords: k }).collect();
        let wins = self.wl.windows();
        let windows: Vec<runner::Window> = wins.iter().map(|w| runner::Window { id: w.id, app: &w.app_id, title: &w.title }).collect();
        let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
        let files = if query.trim().len() >= 3 { runner::files(&home) } else { Vec::new() };
        runner::search(query, &apps, &windows, &files, true)
            .into_iter()
            .filter_map(|h| {
                let call = match &h.run {
                    Run::Launch(c) => ("launch_app", json!({"command": c})),
                    Run::Shell(c) => ("launch_app", json!({"command": c})),
                    Run::Activate(id) => ("window_action", json!({"id": id, "action": "activate"})),
                    Run::Open(t) => ("open", json!({"target": t})),
                    Run::Copy(t) => ("clipboard_set", json!({"text": t})),
                    Run::Session("screenshot") => ("screenshot", json!({})),
                    Run::Session(a) => ("session", json!({"action": a})),
                    Run::Ask(_) => return None,
                };
                Some((h, (call.0.to_string(), call.1)))
            })
            .collect()
    }

    fn call(&self, name: &str, p: &Map<String, Value>) -> Result<Value, String> {
        let int = |k: &str| p.get(k).and_then(Value::as_i64);
        let st = |k: &str| p.get(k).and_then(Value::as_str);
        let need = |k: &str| st(k).ok_or(format!("missing {k}"));
        let ok = || Ok(json!({"ok": true}));
        match name {
            "desktop_state" => {
                let snap = self.wl.snap.lock().unwrap();
                let active = snap.windows.iter().find(|w| w.active).map(|w| w.id);
                Ok(json!({"screen": {"width": snap.screen.0, "height": snap.screen.1}, "gen": snap.gen,
                          "active_window": active, "windows": snap.windows.iter().map(wl::Win::json).collect::<Vec<_>>()}))
            }
            "list_windows" => Ok(json!(self.wl.windows().iter().map(wl::Win::json).collect::<Vec<_>>())),
            "window_action" => {
                let id = int("id").ok_or("missing id")? as u64;
                self.wl.act(id, need("action")?)?;
                ok()
            }
            "list_apps" => Ok(json!(apps().into_iter().map(|(n, c, _)| json!({"name": n, "command": c})).collect::<Vec<_>>())),
            "search" => {
                let hits = self.search(need("query")?);
                match int("run") {
                    Some(n) => {
                        let (tool, params) = hits.get(n as usize).ok_or(format!("no result {n}"))?.1.clone();
                        self.call(&tool, params.as_object().unwrap())
                    }
                    None => Ok(json!(hits.into_iter().enumerate().map(|(i, (h, (tool, params)))| json!({
                        "index": i, "group": h.source.label(), "title": h.title, "subtitle": h.subtitle,
                        "do": {"tool": tool, "params": params}})).collect::<Vec<_>>())),
                }
            }
            "launch_app" => {
                let command = match (st("name"), st("command")) {
                    (_, Some(c)) => c.to_string(),
                    (Some(n), None) => {
                        let all = apps();
                        all.iter()
                            .find(|(a, _, _)| a.eq_ignore_ascii_case(n))
                            .or_else(|| all.iter().find(|(a, _, _)| a.to_lowercase().contains(&n.to_lowercase())))
                            .map(|(_, c, _)| c.clone())
                            .ok_or(format!("no app called {n}"))?
                    }
                    _ => return Err("give name or command".into()),
                };
                let command = if p.get("dgpu").and_then(Value::as_bool) == Some(true) { format!("iskra-hw run-dgpu {}", shell_quote(&command)) } else { command };
                spawn(&command)?;
                Ok(json!({"started": command}))
            }
            "open" => {
                spawn(&format!("xdg-open {}", shell_quote(need("target")?)))?;
                ok()
            }
            "screenshot" => {
                let identifier = match int("window_id") {
                    Some(id) => Some(self.wl.identifier(id as u64).ok_or(format!("no window {id}"))?),
                    None => None,
                };
                // To look at (no save_to): the whole screen at its logical size, so that a point in the
                // picture is a point for pointer_click. A saved screenshot keeps every pixel.
                let fit = (identifier.is_none() && st("save_to").is_none()).then(|| {
                    let (w, h) = self.wl.snap.lock().unwrap().screen;
                    (w.max(0) as u32, h.max(0) as u32)
                });
                let shot = capture::shoot(identifier.as_deref(), fit)?;
                let n = self.shots.fetch_add(1, Ordering::Relaxed);
                // A folder ("~/Pictures/") gets a file named by the time.
                let path = match st("save_to") {
                    Some(to) => {
                        let home = std::env::var("HOME").unwrap_or_default();
                        let to = PathBuf::from(to.strip_prefix("~/").map_or(to.to_string(), |rest| format!("{home}/{rest}")));
                        if to.is_dir() || to.as_os_str().to_string_lossy().ends_with('/') {
                            std::fs::create_dir_all(&to).map_err(|e| e.to_string())?;
                            let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
                            to.join(format!("screenshot-{secs}.png"))
                        } else {
                            to
                        }
                    }
                    None => runtime().join(format!("iskra-shot-{n}.png")),
                };
                std::fs::write(&path, &shot.png).map_err(|e| e.to_string())?;
                let mut out = json!({"path": path, "width": shot.width, "height": shot.height});
                if p.get("inline").and_then(Value::as_bool) == Some(true) {
                    out["png_base64"] = json!(base64::engine::general_purpose::STANDARD.encode(&shot.png));
                }
                Ok(out)
            }
            "clipboard_get" => Ok(json!({"text": clip::get()?})),
            "clipboard_set" => {
                clip::set(need("text")?.to_string())?;
                ok()
            }
            "type_text" => {
                keys::type_text(need("text")?)?;
                ok()
            }
            "press_keys" => {
                let spec = need("keys")?;
                // A real-keyboard press where it can, so that compositor shortcuts work too.
                let done = match &self.pointer {
                    Some(dev) => dev.press(spec)?,
                    None => false,
                };
                if !done {
                    keys::press(spec)?;
                }
                ok()
            }
            "pointer_move" | "pointer_click" | "scroll" => {
                let ptr = self.pointer.as_ref().ok_or("no pointer device: /dev/uinput is not writable for this user")?;
                let screen = self.wl.snap.lock().unwrap().screen;
                if let (Some(x), Some(y)) = (int("x"), int("y")) {
                    ptr.move_to(x as i32, y as i32, screen)?;
                    std::thread::sleep(Duration::from_millis(40));
                }
                match name {
                    "pointer_click" => ptr.click(st("button").unwrap_or("left"), int("count").unwrap_or(1) as u32)?,
                    "scroll" => ptr.scroll(int("clicks").ok_or("missing clicks")? as i32)?,
                    _ => {}
                }
                ok()
            }
            "recent_changes" => {
                let since = int("since").unwrap_or(0) as u64;
                let snap = self.wl.snap.lock().unwrap();
                let list: Vec<Value> = snap.changes.iter().filter(|c| c.seq > since)
                    .map(|c| json!({"seq": c.seq, "time": c.time, "what": c.what, "window": c.win.json()})).collect();
                Ok(json!({"changes": list, "last_seq": snap.seq}))
            }
            "wait_for_change" => {
                let timeout = Duration::from_secs(int("timeout_s").unwrap_or(30).clamp(1, 60) as u64);
                let snap = self.wl.snap.lock().unwrap();
                let seen = int("gen").map(|g| g as u64).unwrap_or(snap.gen);
                let (snap, _) = self.wl.changed.wait_timeout_while(snap, timeout, |s| s.gen == seen).unwrap();
                Ok(json!({"gen": snap.gen, "windows": snap.windows.iter().map(wl::Win::json).collect::<Vec<_>>()}))
            }
            "volume" => {
                if let Some(v) = int("set") {
                    run("wpctl", &["set-volume", "@DEFAULT_AUDIO_SINK@", &format!("{}%", v.clamp(0, 100))])?;
                }
                let out = run("wpctl", &["get-volume", "@DEFAULT_AUDIO_SINK@"])?;
                let v: f64 = out.split_whitespace().nth(1).and_then(|v| v.parse().ok()).unwrap_or(0.0);
                Ok(json!({"volume": (v * 100.0).round(), "muted": out.contains("MUTED")}))
            }
            "brightness" => brightness_tool(p),
            "dictate" => {
                let secs = int("seconds").unwrap_or(15).clamp(1, 120).to_string();
                let mut args = vec!["listen", "--seconds", &secs];
                if p.get("keep_fillers").and_then(Value::as_bool) == Some(true) {
                    args.push("--keep-fillers");
                }
                Ok(json!({"text": run("iskra-voice", &args)?.trim()}))
            }
            "session" => {
                session(need("action")?);
                ok()
            }
            // iskra-snap (docs/ROLLBACK.md): reading needs no rights, changing the system asks
            // for the user's password through polkit.
            "gpu_info" => serde_json::from_str(&run("iskra-hw", &["detect"])?).map_err(|e| e.to_string()),
            "gpu_driver" => {
                let out = Command::new("pkexec").args(["iskra-hw", "apply", "--nvidia", need("nvidia")?]).stdin(Stdio::null()).output().map_err(|e| format!("pkexec: {e}"))?;
                let v: Value = serde_json::from_slice(&out.stdout).map_err(|_| "not authorized".to_string())?;
                match v.get("error").and_then(Value::as_str) {
                    Some(e) => Err(e.to_string()),
                    None => Ok(v),
                }
            }
            "snapshots" => snap(&["list"], false),
            "snapshot_create" => snap(&["create", "--desc", st("description").unwrap_or("by the assistant")], true),
            "snapshot_diff" => snap(&["diff", &int("id").ok_or("missing id")?.to_string()], false),
            "snapshot_rollback" => snap(&["rollback", &int("id").ok_or("missing id")?.to_string()], true),
            "snapshot_restore" => snap(&["restore", &int("id").ok_or("missing id")?.to_string(), need("path")?], false),
            "hub" => {
                self.bump(&self.super_taps);
                ok()
            }
            // Detached: the overlay outlives this call.
            "history_show" => {
                Command::new("sh").args(["-c", "iskra-history show >/dev/null 2>&1 &"]).status().map_err(|e| e.to_string())?;
                ok()
            }
            // Iskra History answers these itself (same JSON-lines protocol, its own socket).
            n if n.starts_with("history_") => history_call(n, p),
            n if n.starts_with("photos_") => app_call("photos", n, p),
            n if n.starts_with("player_") => app_call("player", n, p),
            n if n.starts_with("pdf_") => app_call("pdf", n, p),
            n if n.starts_with("writer_") => app_call("writer", n, p),
            n if n.starts_with("stage_") => app_call("stage", n, p),
            n if n.starts_with("grid_") => app_call("grid", n, p),
            "windows_apps" => iskra_run(&["list"]),
            "windows_app_install" => iskra_run(&["install", need("file")?]),
            "windows_app_run" => iskra_run(&["run", need("id")?, &int("entry").unwrap_or(0).to_string()]),
            "windows_app_logs" => iskra_run(&["logs", need("id")?]),
            "windows_app_uninstall" => iskra_run(&["uninstall", need("id")?]),
            "ai_ask" => ai::ask(p),
            "ai_settings" => ai::settings(p),
            "install_options" => install_cli(&["list", "--json"], None),
            "install_keyboard" => install_cli(&["keyboard", need("layout")?], None),
            "install_plan" => install_cli(&["--config-stdin", "--json"], Some(p)),
            "install_start" => {
                if p.get("confirmed") != Some(&Value::Bool(true)) {
                    return Err("show the user install_plan first; with their yes, pass confirmed=true".into());
                }
                install_start(p)
            }
            "install_progress" => install_progress(),
            _ => Err(format!("unknown tool {name}")),
        }
    }
}

fn iskra_run(args: &[&str]) -> Result<Value, String> {
    let out = Command::new("iskra-run").args(args).stdin(Stdio::null()).output().map_err(|e| format!("iskra-run: {e}"))?;
    let v: Value = serde_json::from_slice(&out.stdout)
        .map_err(|_| format!("iskra-run: {}", String::from_utf8_lossy(&out.stderr).trim()))?;
    match v.get("error") {
        Some(e) => Err(e.as_str().unwrap_or("error").into()),
        None => Ok(v["ok"].clone()),
    }
}

/// iskra-install's CLI: one JSON answer (none for `keyboard`), or {"error": ...}.
fn install_cli(args: &[&str], config: Option<&Map<String, Value>>) -> Result<Value, String> {
    let mut c = Command::new("iskra-install").args(args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped())
        .spawn().map_err(|e| format!("iskra-install: {e}"))?;
    let input = config.map(|p| Value::Object(p.clone()).to_string()).unwrap_or_default();
    c.stdin.take().unwrap().write_all(input.as_bytes()).map_err(|e| e.to_string())?;
    let out = c.wait_with_output().map_err(|e| e.to_string())?;
    if out.stdout.is_empty() && out.status.success() {
        return Ok(json!({"ok": true}));
    }
    let v: Value = serde_json::from_slice(&out.stdout)
        .map_err(|_| format!("iskra-install: {}", String::from_utf8_lossy(&out.stderr).trim()))?;
    match v.get("error") {
        Some(e) => Err(e.as_str().unwrap_or("error").into()),
        None => Ok(v),
    }
}

/// Install in the background as root (pkexec; the live medium's polkit rule lets its user),
/// progress as JSON lines in $XDG_RUNTIME_DIR/iskra-install.log.
fn install_start(p: &Map<String, Value>) -> Result<Value, String> {
    let log = runtime().join("iskra-install.log");
    let out = std::fs::File::create(&log).map_err(|e| e.to_string())?;
    let mut c = Command::new("pkexec").args(["iskra-install", "--config-stdin", "--yes", "--json"])
        .stdin(Stdio::piped()).stdout(out.try_clone().map_err(|e| e.to_string())?).stderr(out)
        .spawn().map_err(|e| format!("pkexec iskra-install: {e}"))?;
    let mut cfg = p.clone();
    cfg.remove("confirmed");
    c.stdin.take().unwrap().write_all(Value::Object(cfg).to_string().as_bytes()).map_err(|e| e.to_string())?;
    std::thread::spawn(move || c.wait());
    Ok(json!({"started": true, "log": log}))
}

fn install_progress() -> Result<Value, String> {
    let text = std::fs::read_to_string(runtime().join("iskra-install.log")).map_err(|_| "no install was started".to_string())?;
    let last = text.lines().rev().find(|l| l.starts_with('{')).unwrap_or("{}");
    let v: Value = serde_json::from_str(last).unwrap_or_default();
    if v["done"] == true {
        Ok(json!({"done": true}))
    } else if let Some(e) = v.get("error") {
        Err(format!("the install stopped: {}", e.as_str().unwrap_or("")))
    } else if let Some(p) = v.get("progress") {
        Ok(json!({"running": true, "step": p["step"], "percent": p["percent"]}))
    } else {
        Ok(json!({"running": true, "step": "starting", "percent": 0, "output": text.trim()}))
    }
}

fn history_call(tool: &str, p: &Map<String, Value>) -> Result<Value, String> {
    let mut conn = UnixStream::connect(runtime().join("iskra-history.sock")).map_err(|e| format!("iskra-history daemon: {e}"))?;
    conn.write_all(format!("{}\n", json!({"tool": tool, "params": p})).as_bytes()).map_err(|e| e.to_string())?;
    let mut line = String::new();
    BufReader::new(conn).read_line(&mut line).map_err(|e| e.to_string())?;
    let reply: Value = serde_json::from_str(&line).map_err(|e| e.to_string())?;
    match reply.get("error") {
        Some(e) => Err(e.as_str().unwrap_or("error").to_string()),
        None => Ok(reply["ok"].clone()),
    }
}

/// Iskra Photos, Player and PDF serve their own tools (same JSON-lines protocol) on
/// $XDG_RUNTIME_DIR/iskra-<app>.sock; the app is started first if it is not running.
fn app_call(app: &str, tool: &str, p: &Map<String, Value>) -> Result<Value, String> {
    let sock = runtime().join(format!("iskra-{app}.sock"));
    let conn = match UnixStream::connect(&sock) {
        Ok(c) => c,
        Err(_) => {
            Command::new(format!("iskra-{app}")).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).process_group(0)
                .spawn().map_err(|e| format!("iskra-{app}: {e}"))?;
            (0..100).find_map(|_| {
                std::thread::sleep(Duration::from_millis(100));
                UnixStream::connect(&sock).ok()
            }).ok_or(format!("iskra-{app} did not start"))?
        }
    };
    let mut w = &conn;
    w.write_all(format!("{}\n", json!({"tool": tool, "params": p})).as_bytes()).map_err(|e| e.to_string())?;
    let mut line = String::new();
    BufReader::new(&conn).read_line(&mut line).map_err(|e| e.to_string())?;
    let reply: Value = serde_json::from_str(&line).map_err(|e| format!("iskra-{app}: {e}"))?;
    match reply.get("error") {
        Some(e) => Err(e.as_str().unwrap_or("error").to_string()),
        None => Ok(reply["ok"].clone()),
    }
}

fn shell_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', r"'\''"))
}

fn run(cmd: &str, args: &[&str]) -> Result<String, String> {
    let out = Command::new(cmd).args(args).stdin(Stdio::null()).output().map_err(|e| format!("{cmd}: {e}"))?;
    if !out.status.success() {
        return Err(format!("{cmd}: {}", String::from_utf8_lossy(&out.stderr).trim()));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

fn snap(args: &[&str], root: bool) -> Result<Value, String> {
    let mut all = if root { vec!["iskra-snap"] } else { vec![] };
    all.extend_from_slice(args);
    all.push("--json");
    let out = Command::new(if root { "pkexec" } else { "iskra-snap" }).args(&all).stdin(Stdio::null()).output()
        .map_err(|e| format!("iskra-snap: {e}"))?;
    let v: Value = serde_json::from_slice(&out.stdout)
        .map_err(|_| format!("iskra-snap: {}", String::from_utf8_lossy(&out.stderr).trim()))?;
    match v.get("error").and_then(Value::as_str) {
        Some(e) => Err(e.to_string()),
        None => Ok(v),
    }
}

fn spawn(command: &str) -> Result<(), String> {
    Command::new("sh").args(["-c", command]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null())
        .process_group(0).spawn().map(drop).map_err(|e| e.to_string())
}

fn session(action: &str) {
    let _ = match action {
        "reboot" => spawn("systemctl reboot"),
        "poweroff" => spawn("systemctl poweroff"),
        "suspend" => spawn("loginctl lock-session; sleep 1; systemctl suspend"),
        // cosmic-greeter's lock screen (session-start) answers logind's Lock.
        "lock" => spawn("loginctl lock-session \"$XDG_SESSION_ID\""),
        _ => spawn("loginctl terminate-session \"$XDG_SESSION_ID\""),
    };
}

/// cosmic-bg (Rust) draws the wallpaper and reloads its config when it changes.
fn set_wallpaper(file: &str) {
    let Some(home) = std::env::var_os("HOME") else { return };
    if !std::path::Path::new(file).is_file() {
        return;
    }
    let entry = format!(
        "(\n    output: \"all\",\n    source: Path({file:?}),\n    filter_by_theme: false,\n    rotation_frequency: 3600,\n    \
         transition_duration: 500,\n    filter_method: Lanczos,\n    scaling_mode: Zoom,\n    sampling_method: Alphanumeric,\n)\n"
    );
    // COSMIC 1.12 draws the one for the current mode (.Dark/.Light) over the plain one.
    for name in ["CosmicBackground", "CosmicBackground.Dark", "CosmicBackground.Light"] {
        let dir = PathBuf::from(&home).join(format!(".config/cosmic/com.system76.{name}/v1"));
        let _ = std::fs::create_dir_all(&dir).and_then(|_| std::fs::write(dir.join("all"), &entry));
    }
}

/// (name, command, keywords) of the launchable .desktop apps.
fn apps() -> Vec<(String, String, String)> {
    let mut dirs = vec![PathBuf::from("/usr/share/applications")];
    if let Some(home) = std::env::var_os("HOME") {
        dirs.push(PathBuf::from(home).join(".local/share/applications"));
    }
    let mut out: Vec<(String, String, String)> = Vec::new();
    for entry in dirs.iter().filter_map(|d| std::fs::read_dir(d).ok()).flatten().flatten() {
        let Ok(text) = std::fs::read_to_string(entry.path()) else { continue };
        let (mut name, mut exec, mut hidden, mut keywords) = (None, None, false, String::new());
        for line in text.lines() {
            if line.starts_with('[') && line != "[Desktop Entry]" {
                break;
            }
            match line.split_once('=') {
                Some(("Name", v)) if name.is_none() => name = Some(v.to_string()),
                Some(("Exec", v)) if exec.is_none() => {
                    exec = Some(v.split_whitespace().filter(|w| !w.starts_with('%')).collect::<Vec<_>>().join(" "))
                }
                Some(("Keywords", v)) => keywords = v.to_string(),
                Some(("NoDisplay" | "Hidden", "true")) => hidden = true,
                _ => {}
            }
        }
        if let (Some(n), Some(e), false) = (name, exec, hidden) {
            if !out.iter().any(|(a, _, _)| *a == n) {
                out.push((n, e, keywords));
            }
        }
    }
    out.sort();
    out
}

fn listen(name: &str) -> UnixListener {
    let path = runtime().join(name);
    let _ = std::fs::remove_file(&path);
    let l = UnixListener::bind(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
    l
}

fn serve_daemon() {
    let shared = Arc::new(wl::Shared::default());
    {
        let shared = shared.clone();
        std::thread::spawn(move || {
            if let Err(e) = wl::run(shared) {
                eprintln!("iskra-agent: wayland: {e}");
                std::process::exit(1);
            }
        });
    }
    let pointer = pointer::Pointer::new().map_err(|e| eprintln!("iskra-agent: no pointer device: {e}")).ok();
    let d = Arc::new(Daemon { wl: shared, pointer, super_taps: 0.into(), panel_settings: 0.into(), shots: 0.into(), hidden: Mutex::new(Vec::new()) });
    let panel = listen("iskra-comp.sock");
    let api = listen("iskra-agent.sock");
    {
        let d = d.clone();
        std::thread::spawn(move || {
            for conn in panel.incoming().flatten() {
                let d = d.clone();
                std::thread::spawn(move || lines(conn, |l| format!("{}\n", d.panel(l))));
            }
        });
    }
    for conn in api.incoming().flatten() {
        let d = d.clone();
        std::thread::spawn(move || {
            lines(conn, |l| {
                let req: Value = serde_json::from_str(l).unwrap_or_default();
                let name = req["tool"].as_str().unwrap_or_default();
                let params = req["params"].as_object().cloned().unwrap_or_default();
                let reply = match d.call(name, &params) {
                    Ok(v) => json!({"ok": v}),
                    Err(e) => json!({"error": e}),
                };
                format!("{reply}\n")
            })
        });
    }
}

fn lines(conn: UnixStream, mut answer: impl FnMut(&str) -> String) {
    let Ok(mut out) = conn.try_clone() else { return };
    for line in BufReader::new(conn).lines() {
        let Ok(line) = line else { return };
        if out.write_all(answer(&line).as_bytes()).is_err() {
            return;
        }
    }
}

/// One call to the daemon.
/// `step=+5` reaches here as a string (only "-5" parses as a number).
fn brightness_tool(p: &Map<String, Value>) -> Result<Value, String> {
    let step = p.get("step").and_then(|v| v.as_i64().or_else(|| v.as_str()?.trim().parse().ok()));
    brightness::call(Path::new("/sys/class/backlight"), step, p.get("percent").and_then(Value::as_i64))
}

fn call(tool: &str, params: Value) -> Result<Value, String> {
    // The keys must work without the daemon: sysfs and logind need no Wayland.
    if tool == "brightness" {
        return brightness_tool(params.as_object().ok_or("bad params")?);
    }
    let mut conn = UnixStream::connect(runtime().join("iskra-agent.sock")).map_err(|e| format!("iskra-agent daemon: {e}"))?;
    conn.write_all(format!("{}\n", json!({"tool": tool, "params": params})).as_bytes()).map_err(|e| e.to_string())?;
    let mut line = String::new();
    BufReader::new(conn).read_line(&mut line).map_err(|e| e.to_string())?;
    let reply: Value = serde_json::from_str(&line).map_err(|e| e.to_string())?;
    match reply.get("error") {
        Some(e) => Err(e.as_str().unwrap_or("error").to_string()),
        None => Ok(reply["ok"].clone()),
    }
}

/// MCP (JSON-RPC 2.0 over stdio): initialize, tools/list, tools/call.
fn serve_mcp() {
    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        let Ok(req) = serde_json::from_str::<Value>(&line) else { continue };
        let Some(id) = req.get("id").cloned() else { continue }; // a notification
        let result = match req["method"].as_str().unwrap_or_default() {
            "initialize" => Ok(json!({
                "protocolVersion": req["params"]["protocolVersion"].as_str().unwrap_or("2025-06-18"),
                "capabilities": {"tools": {}},
                "serverInfo": {"name": "iskra-desktop", "version": env!("CARGO_PKG_VERSION")},
                "instructions": "Tools to see and use the Iskra Linux desktop as its user does: windows, apps, links, \
                    screenshots, clipboard, keyboard, pointer, volume, dictation. Take a screenshot to see the screen; \
                    pointer coordinates are in its pixels. Ask the user before closing their work or ending the session."
            })),
            "ping" => Ok(json!({})),
            "tools/list" => Ok(json!({"tools": tools().into_iter().map(|(n, d, props, req)| json!({
                "name": n, "description": d,
                "inputSchema": {"type": "object", "properties": props, "required": req}
            })).collect::<Vec<_>>()})),
            "tools/call" => {
                let name = req["params"]["name"].as_str().unwrap_or_default();
                let mut args = req["params"]["arguments"].clone();
                if !args.is_object() {
                    args = json!({});
                }
                if name == "screenshot" {
                    args["inline"] = json!(true);
                }
                Ok(match call(name, args) {
                    Ok(mut v) if name == "screenshot" => {
                        let data = v["png_base64"].take();
                        if let Some(o) = v.as_object_mut() {
                            o.remove("png_base64");
                        }
                        json!({"content": [{"type": "image", "data": data, "mimeType": "image/png"},
                                           {"type": "text", "text": v.to_string()}]})
                    }
                    Ok(v) => json!({"content": [{"type": "text", "text": v.to_string()}]}),
                    Err(e) => json!({"content": [{"type": "text", "text": e}], "isError": true}),
                })
            }
            m => Err(json!({"code": -32601, "message": format!("unknown method {m}")})),
        };
        let reply = match result {
            Ok(r) => json!({"jsonrpc": "2.0", "id": id, "result": r}),
            Err(e) => json!({"jsonrpc": "2.0", "id": id, "error": e}),
        };
        if writeln!(stdout, "{reply}").and_then(|_| stdout.flush()).is_err() {
            break;
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("daemon") => serve_daemon(),
        Some("mcp") => serve_mcp(),
        // The Super tap (COSMIC's Launcher action) and Super+D, for the daemon.
        Some(cmd @ ("super" | "show-desktop")) => {
            if let Ok(mut c) = UnixStream::connect(runtime().join("iskra-comp.sock")) {
                let _ = c.write_all(format!("{cmd}\n").as_bytes());
                let mut l = String::new();
                let _ = BufReader::new(c).read_line(&mut l);
            }
        }
        // As Claude's Messages API takes them (the panel's AI chat reads this).
        Some("tools") if args.get(1).map(String::as_str) == Some("--json") => {
            let list: Vec<Value> = tools().into_iter().map(|(n, d, props, req)| json!({
                "name": n, "description": d,
                "input_schema": {"type": "object", "properties": props, "required": req}
            })).collect();
            println!("{}", Value::Array(list));
        }
        Some("tools") => {
            for (n, d, ..) in tools() {
                println!("{n:16} {d}");
            }
        }
        Some(tool) => {
            // key=value pairs; numbers and true/false as such.
            let mut params = Map::new();
            for kv in &args[1..] {
                let (k, v) = kv.split_once('=').unwrap_or((kv, "true"));
                // k=@- : the value is all of stdin, as text (a piped file is not one argument).
                if v == "@-" {
                    let mut text = String::new();
                    let _ = std::io::Read::read_to_string(&mut std::io::stdin(), &mut text);
                    params.insert(k.to_string(), json!(text));
                    continue;
                }
                let v = serde_json::from_str::<Value>(v).ok().filter(|v| !v.is_string()).unwrap_or_else(|| json!(v));
                params.insert(k.to_string(), v);
            }
            match call(tool, Value::Object(params)) {
                // The terminal `ai` command: the answer itself, not JSON.
                Ok(v) if tool == "ai_ask" && v["json"].is_null() => println!("{}", v["text"].as_str().unwrap_or_default()),
                Ok(v) => println!("{}", serde_json::to_string_pretty(&v).unwrap()),
                Err(e) => {
                    let e = if e == "no_key" { "AI is not set up. Open Settings › AI to choose a provider and add a key (or use a model on this computer).".to_string() } else { e };
                    eprintln!("iskra-agent: {e}");
                    std::process::exit(1);
                }
            }
        }
        None => {
            eprintln!("usage: iskra-agent daemon | mcp | tools | <tool> [key=value ...]");
            std::process::exit(2);
        }
    }
}
