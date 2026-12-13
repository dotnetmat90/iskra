# The Iskra Linux desktop

What the desktop is made of, and how it starts. The plan is [PLAN.md](PLAN.md); the look is
[DESIGN.md](../DESIGN.md).

The desktop is Rust from the compositor up, with no Qt and no C++ desktop code. After login the
whole system uses about 0.3 GB of RAM (cosmic-comp 95 MB, Xwayland 63 MB, the panel 18 MB,
cosmic-bg 16 MB); with Hyprland it was 0.37 GB. Whisper is loaded only while it transcribes.

| Part | What it is |
|---|---|
| Base | Arch Linux ARM (aarch64), as Omarchy is Arch |
| Compositor | cosmic-comp, COSMIC's compositor (Rust, Smithay), run by `linux/files/usr/bin/iskra-session` |
| Panel | `apps/iskra-desktop`: taskbar, Hub, History button and top bar (iced, layer-shell) |
| Agent API | `apps/iskra-agent`: everything the user can do on the desktop, for the panel's AI and other agents |
| Dictation | `apps/iskra-voice`: OpenAI's Whisper on the CPU, in Rust (candle), offline |
| Wallpaper | cosmic-bg |
| Boot splash | `apps/iskra-splash`: the spark and its particles on the framebuffer (std only) |
| Settings | `apps/iskra-settings`: Appearance (accent, dark, light or by time of day, scale), History and privacy, Drivers, Updates and snapshots; COSMIC Settings for the rest |
| Apps | COSMIC Terminal, Files, Text Editor and Settings (Rust), and Chromium |
| Look | Dusk wallpaper, Papirus icons, Inter and JetBrains Mono, COSMIC apps in Iskra's colours |
| Login and lock | greetd: straight into the desktop as `iskra`; cosmic-greeter (Rust) is the login screen after logging out and the lock screen (Lock in the power menu, `iskra-agent session action=lock`); cosmic-osd asks for passwords (polkit) |
| Shell and tools | fish (with starship) and Rust tools: uutils coreutils, sudo-rs, ntpd-rs, ripgrep, fd, bat, eza, zoxide, bottom, ouch, helix (below) |

Safer than the stock Arch Linux ARM image: the default `alarm`/`root` logins are removed or
locked. The `iskra` user starts with **no password**: run `passwd` first, then in
`/etc/greetd/config.toml` remove `[initial_session]` to get the login screen. Until then the lock
screen opens on an empty password at once.

Why not KDE Plasma: KWin and Plasma are C++ and Qt and need several times the memory. The ideas
worth having are written again in Rust instead, such as KRunner (below).

## Rust command-line tools

The base tools are Rust where Arch Linux ARM packages a Rust version (`linux/build-image.sh`):

- **sudo**: `sudo` is sudo-rs (`/usr/local/bin/sudo`, and `visudo` too). It uses the same
  `/etc/sudoers`, `sudoers.d/wheel` and PAM `sudo` file. GNU sudo stays installed as
  `/usr/bin/sudo`, the fallback.
- **Time**: ntpd-rs (`ntp-ctl status`) instead of systemd-timesyncd.
- **Shell**: fish is the login shell of `iskra` and of new users (`useradd -D`). `/bin/sh` and bash
  stay for scripts; greetd starts the session through `/bin/sh` either way.
- **coreutils**: uutils (Arch's `uu-*` commands), used only at fish's prompt.
  `/etc/fish/conf.d/iskra.fish` turns them into fish functions named `ls`, `cp` and so on, except
  where fish has a builtin. Functions are not passed to programs, so pacman, makepkg and every
  script still run GNU coreutils, which pacman depends on.
- **Abbreviations** at the prompt: `ls`→`eza`, `ll`/`la`/`tree` (eza), `cat`→`bat`,
  `top`→`btm` (bottom), `hx`→`helix`. `z` is zoxide and the prompt is starship. Also installed:
  `rg` (ripgrep), `fd` and `ouch` (archives).

Not packaged for ARM yet, so not in the image: uutils findutils and diffutils, zlib-rs, Zed and
busd. On the serial console fish waits 10 s on its first prompt, because a plain serial line does
not answer its terminal query. Run `exec bash` there if you need to.

## Search (Super)

A tap on Super opens a search bar at the top of the screen, as KDE's KRunner does. Results come
as you type, grouped, with the best one lit: Enter runs it, the arrows move, Esc closes. It finds
apps (by name and their keywords, fuzzily), open windows, a sum or a unit conversion (`2*21`,
`15% of 80`, `10 km in mi`, `100 f to c`; Enter copies the answer), log out, restart, shut down and
a screenshot, COSMIC Settings' pages (`wifi`, `display`, `dark`), files by name (recent ones
first, then the home folder), a URL or a web search; `> cmd` runs a shell command, and the last
row asks the AI. The panel's start button opens the app menu, whose search shows the same results.
The code: `apps/iskra-desktop/src/runner.rs`, shared with iskra-agent's `search` tool.

## When something crashes

The panel, iskra-agent and cosmic-bg are started again within a second if they crash
(`linux/files/usr/lib/iskra/session-start`). If cosmic-comp itself crashes, the session ends and
greetd shows its login.

cosmic-comp must run **without** a command (`cosmic-comp <cmd>` is kiosk mode, which turns off
every key binding), so `iskra-session` starts it, waits for its socket and then starts the shell.

## Keys

As on Windows: Super tap: start menu. Super+D: show the desktop (again to bring the windows
back). Super+Tab: every window and desktop (cosmic-workspaces). Alt+Tab: switch windows
(cosmic-launcher). Super+Left/Right: snap the window to that half; Super+Up: maximise
(Super+Shift+arrows move the focus). Dragging a window to an edge or corner snaps it too.
Super+H: dictation (again to stop, or just pause). Super+Return or Super+T: terminal.
Super+B: Chromium. Super+E: Files. Super+Q: close. Print: screenshot to `~/Pictures`. The rest are COSMIC's defaults (`/usr/share/cosmic/com.system76.CosmicSettings.Shortcuts/v1/defaults`).
Ours: `system_actions` there, and `~/.config/cosmic/com.system76.CosmicSettings.Shortcuts/v1/custom`.

## For AI agents: iskra-agent

Whatever the user does on the desktop, an agent can do through `iskra-agent`: list, focus,
minimize, maximize and close windows; launch apps; open links and files; take screenshots of the
screen or of one window; read and set the clipboard; type text (any language) and press key
combinations; move the pointer, click and scroll; follow what happens (windows opened, closed,
focused) and wait for changes; set the volume; dictate; search as the launcher does; end the
session. `iskra-agent tools` lists them. `search` returns each result with the tool call that
runs it (`"do"`), or runs one at once: `iskra-agent search query="10 km in mi" run=0`.

It uses cosmic-comp's Wayland protocols (toplevel info and management, image capture, data
control, virtual keyboard for text) and, for the pointer and key combinations, virtual uinput
devices (group `iskra-agent`): input as from real devices, so Super+Q or Ctrl+C work as the
user's would.
`iskra-agent daemon` runs in the session; three ways in:

- **CLI**: `iskra-agent screenshot save_to=~/Pictures/`, `iskra-agent window_action id=3 action=minimize`,
  `iskra-agent type_text text="Cześć"`.
- **Socket**: `$XDG_RUNTIME_DIR/iskra-agent.sock`, one JSON line per call,
  `{"tool": "open", "params": {"target": "https://example.org"}}` → `{"ok": …}` or `{"error": "…"}`.
- **MCP** (stdio): `iskra-agent mcp`, for any MCP client. Settings › AI › Coding agents finds
  Claude Code, OpenAI Codex CLI, Gemini CLI, opencode and goose, and connects or disconnects them
  (it adds one `iskra` entry; by hand, for Claude Code:
  `claude mcp add --scope user iskra -- iskra-agent mcp`; Codex: `[mcp_servers.iskra]` with
  `command = "iskra-agent"`, `args = ["mcp"]` in `~/.codex/config.toml`; Gemini CLI:
  `mcpServers.iskra` in `~/.gemini/settings.json`; opencode: `mcp.iskra` in
  `~/.config/opencode/opencode.json`; goose: `extensions.iskra` in `~/.config/goose/config.yaml`).
  Any other client takes the command `iskra-agent mcp`. Screenshots come back as images. A key is
  never written into an agent's config; "Use my Iskra key" passes it in the environment, only
  when Iskra starts the agent (docs/AI.md).

The panel's AI chat (the provider and model chosen in Settings › AI) has the same tools, if the
model can call tools. It keeps the conversation as the API sent it, thinking and tool calls
included, and only appends to it. `iskra-agent ai_ask` and the terminal `ai` command use the same
settings; `iskra-agent ai_settings eu_only=true` is the "European AI only" switch.

## Dictation: iskra-voice

Super+H starts listening ("Listening" shows on the taskbar); Super+H again, a click on that sign,
or a pause of 2.5 s ends it, and the text is typed where the cursor is. Whisper runs on the CPU; no audio leaves the computer. The model is downloaded from
Hugging Face on first use into `~/.local/share/iskra/whisper/` (`iskra-voice fetch` does it ahead):

| `--model` | Download | A spoken sentence (5–8 s) on the 6-core UTM VM |
|---|---|---|
| `small` (default) | 970 MB | 4–7 s, Polish and English right |
| `turbo` | 1.6 GB | 10–11 s (large-v3-turbo: better on hard audio, slower encoder) |
| `base` | 290 MB | fastest, English mostly |

Only the audio there is goes through the encoder (not Whisper's usual 30 s), and the decoder runs
on one thread: on a VM, waking threads for its small matrix products cost 4× more than they saved.

Hesitations ("hm", "yyy", "eee", "um", "ooh") are left out, and so are the sentences Whisper makes
up from silence ("Dziękuję za obejrzenie", "Thanks for watching", subtitle credits);
`--keep-fillers` keeps the hesitations. The language is detected; `--lang pl` fixes it.
`ISKRA_VOICE_MODEL` sets the default model. `iskra-voice listen` prints instead of typing
(the agent's `dictate` tool); `iskra-voice file x.wav` transcribes a recording.

## Build

On an arm64 Linux machine (the OrbStack build VM works):

    curl -LO http://os.archlinuxarm.org/os/ArchLinuxARM-aarch64-latest.tar.gz{,.sig}
    gpg --verify ArchLinuxARM-aarch64-latest.tar.gz.sig   # key 68B3537F39A313B3E574D06777193F152BDBE6A6
    sudo bash linux/build-image.sh ArchLinuxARM-aarch64-latest.tar.gz iskra-linux.img
    qemu-img convert -O qcow2 iskra-linux.img iskra-linux.qcow2

The panel, iskra-agent, iskra-voice and iskra-splash are compiled inside the image (with the image's own
libraries), then the toolchain is removed.

## UTM

QEMU backend, ARM64 `virt`, **Use Apple Virtualization (HVF) on**, UEFI, 6 CPUs, 8 GB,
display `virtio-gpu-gl-pci` (GPU acceleration for cosmic-comp), VirtIO disk and network, sound
`intel-hda` (with its microphone, for dictation: allow UTM to use the microphone in macOS).

Sharp text: in the display settings turn **Retina mode** on (config.plist `NativeResolution`)
and **resize display to window size** off (`DynamicResolution`; that needs spice-vdagent, which
is X11-only, so the Wayland session would stay at 1280×800 and macOS would stretch it). The
image boots at 2560×1600 (`video=Virtual-1:2560x1600@60` in the boot entry, which iskra-snap's
snapshot entries copy) and cosmic-comp scales it by 2 (`/etc/skel/.local/state/cosmic-comp/outputs.ron`).
On a slow host, the session draws COSMIC apps through OpenGL when Vulkan is only lavapipe
(`WGPU_BACKEND=gl` in iskra-session), and windows are not frosted: blur behind every window
cost cosmic-comp about 5× the CPU under UTM's virgl.
