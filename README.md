# Iskra Linux

A Linux desktop built on Arch Linux, with Iskra's own Rust desktop and apps and an assistant you can
type or talk to. It runs cosmic-comp (COSMIC's Rust compositor) with Iskra's shell, no Qt or KDE.
It follows [DESIGN.md](DESIGN.md), "ember on graphite": familiar to Windows users, drawn with
Iskra's own assets.

![The Iskra Linux desktop](docs/media/iskra-linux-desktop.jpg)

![Iskra Photos, Player, PDF and Drivers](docs/media/iskra-apps.jpg)

## What's in it

- **Taskbar:** the spark button, labelled window pills with an ember underline, History, the tray
  and the clock.
- **Hub** (the spark or Super): one ask bar for apps, files, commands and questions, "Pick up where
  you left off" cards, pinned apps, AI suggestions, and your account, settings and power (Lock,
  Log out, Restart, Shut down).
- **History:** a timeline of your day; restore a window or a whole stretch of work, reopen what
  you closed (Super+Shift+T), pause or delete (docs/LINUX-HISTORY.md).
- **Settings:** appearance (accent, dark, light or by time of day, scale), history and privacy,
  drivers, updates and snapshots, and AI (any provider or a model on this computer, European AI
  only, coding agents; docs/AI.md); COSMIC Settings for the rest.
- **Top bar** (off by default; the taskbar's settings turn it on): the active window's title, a CPU
  graph, memory use and the busiest process. Click it for a process list with End buttons.
- **Login and lock:** cosmic-greeter, in the same theme.
- **Keys:** Super opens the Hub. Super+arrows snap the window to that side. Super+H starts
  dictation.
- **Apps:**
  - Iskra Writer (`.docx`, `.odt`, `.rtf` and PDF), Iskra Photos, Iskra Player and Iskra PDF.
  - Drivers (`iskra-hw`): picks the GPU drivers (docs/GPU.md).
  - Iskra Install: installs from the live medium (docs/INSTALL.md).
  - Iskra Run, which runs Windows `.exe` and `.msi` files (docs/ISKRA-RUN.md).
  - Dictation with Whisper on the CPU (`iskra-voice`).
  - Snapshots with rollback before every update (`iskra-snap`, docs/ROLLBACK.md).
  - `iskra-agent`, which exposes every desktop action as an API (CLI, socket, MCP) for the AI
    and for the desktop tests (docs/DESKTOP-TESTS.md).

## Build

As root on Linux (about 15 minutes). One script builds both editions; the tarball's name says which
(or set `ARCH=aarch64` / `ARCH=x86_64`):

```sh
# arm64 (UTM on Apple silicon)
sudo bash ./linux/build-image.sh ArchLinuxARM-aarch64-latest.tar.gz iskra-linux.img
qemu-img convert -O qcow2 iskra-linux.img iskra-linux.qcow2

# x86_64 (a PC, QEMU or UTM)
sudo bash ./linux/build-image.sh archlinux-bootstrap-x86_64.tar.zst iskra-linux-x86_64.img

# live medium with the installer (USB stick or a removable drive), from either image
sudo ./linux/build-live.sh iskra-linux.img iskra-live.img
```

In UTM, turn Retina on and auto-resize off. The image boots at 2560×1600 at 2× scale. The `iskra`
user starts with no password; run `passwd` first (docs/LINUX-DESKTOP.md).

## Building an app

Read [DESIGN.md](DESIGN.md), then use the skills in `.claude/skills/`: `iskra-ui-kit` (the tokens in
code), `iskra-new-app` (a new app, from crate to image and agent tools) and `iskra-app-review`
(checking an app against the design).

## Layout

| Path | What |
|---|---|
| `apps/` | Iskra's Rust programs: `iskra-desktop` (taskbar, Hub and top bar), `iskra-agent`, `iskra-settings`, `iskra-history`, `iskra-writer`, `iskra-photos`, `iskra-player`, `iskra-pdf`, `iskra-hw`, `iskra-install`, `iskra-run`, `iskra-voice`, `iskra-snap`, `iskra-splash`, `iskra-theme`, `iskra-tools` and `iskra-desktop-test` |
| `linux/` | The image: `build-image.sh`, `x86_64/`, `build-live.sh`, the files added to it (`files/`), `patches/` |
| `tools/` | `cosmic-theme` (the COSMIC theme from DESIGN.md), `wallpaper/`, and `vm/` (build, test and QEMU helpers for the OrbStack build VM) |
| `docs/` | PLAN.md (the plan), SONNET-PLAN.md (the task list), REVIEW-2026-12-09.md, AI.md (providers and agents), LINUX-DESKTOP.md, INSTALL.md, GPU.md, MEMORY.md, ROLLBACK.md, LINUX-HISTORY.md, ISKRA-RUN.md, DESKTOP-TESTS.md |
| `.claude/skills/` | How to build and review an Iskra app |

## How Iskra is made: AI disclosure

- **Written with AI:** Iskra's code, documentation and design are largely written with AI coding
  assistants: Claude Code with Anthropic's Claude models. Opus plans and reviews; Sonnet
  implements the tasks in [docs/SONNET-PLAN.md](docs/SONNET-PLAN.md).
- **Directed by the maintainer:** the maintainer directs the work, is responsible for it, and
  checks it with tests and reviews.
- **Marked in the history:** commits made with AI help carry a `Co-Authored-By` trailer naming the
  model.
- **AI in the running system is optional:** nothing is sent anywhere unless you add a provider and
  its API key in Settings › AI (Anthropic, OpenAI, Mistral, others, or a model on this computer)
  or sign in to Iskra AI Plus. "European AI only" restricts it to Mistral and local models. Dictation runs locally (Whisper on the CPU).
- **Contributors may use AI too,** if they say so in the commit trailer and understand and test
  what they submit.

## Support

Iskra is free. To help it continue, pay what you want for the download (from $0) or become a
[GitHub sponsor](https://github.com/sponsors/GITHUB-NAME-TBD); the site is in [website/](website/).

## Licence

Iskra's code is MIT licensed (see LICENSE). Fonts and icons come from Arch packages under their own
licences (Inter and JetBrains Mono: SIL OFL 1.1; Papirus: GPL-3.0), except Space Grotesk (SIL OFL
1.1, vendored from floriankarsten/space-grotesk in linux/files/usr/share/fonts/space-grotesk with
its OFL.txt).

Iskra started on Redox OS; that history is in the archived repository `dotnetmat90/iskra-os` and
in this repository's git history before 2026-12-05.
