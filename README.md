# Iskra

An experimental desktop operating system **based on Redox OS**, with a modern Rust desktop and an
assistant you can type or talk to. Iskra is an independent project and is not affiliated with or
endorsed by the Redox OS project (see [docs/REDOX-TRADEMARK.md](docs/REDOX-TRADEMARK.md)).

This repository holds only Iskra's own work. The Redox build system is fetched at a pinned commit
(`REDOX_REV`) into `.redox/`, and Iskra's files are laid over it at build time.

## Build and run

On a Linux host (x86_64, or an arm64 VM such as OrbStack on Apple silicon):

```sh
./iskra setup        # once: podman, QEMU, OVMF
./iskra build        # fetches Redox at REDOX_REV, overlays Iskra, builds .redox/build/x86_64/iskra/harddrive.img
./iskra test         # headless boot; passes when the login prompt appears on serial
./iskra run          # desktop over VNC on localhost:5900
./iskra live         # USB stick / live image of the last build (docs/USB.md)
./iskra shots out/   # boots headless and saves screenshots (see tools/shots.py)
```

`ISKRA_CONFIG=iskra-hv` builds the hypervisor development image (docs/HYPERVISOR.md).
`ISKRA_CONFIG=iskra-hv-lite` has **Chromium** as a desktop app: a Linux VM on Iskra's own
hypervisor (Intel VT-x or AMD SVM) with network, shown in a window (docs/LINUX-VM.md,
docs/HYPERVISOR.md). Where static.redox-os.org's prebuilt packages cannot be
downloaded (it blocks some datacenter IPs), `ISKRA_FROM_SOURCE=1` builds everything from source
(docs/PROXMOX.md).

![Chromium on the Iskra desktop](docs/media/chromium-app-github.png)

## Iskra Linux

Iskra's desktop and apps on an Arch Linux ARM base, for daily use while the Redox desktop
matures (docs/LINUX-DESKTOP.md). It runs cosmic-comp with Iskra's own Rust shell and apps, no Qt
or KDE. It follows DESIGN.md, "ember on graphite": familiar to Windows users, drawn with Iskra's
own assets:

![The Iskra Linux desktop](docs/media/iskra-linux-desktop.jpg)

- **Taskbar:** the spark button, labelled window pills with an ember underline, History, the tray
  and the clock.
- **Hub** (the spark or Super): one ask bar for apps, files, commands and questions, "Pick up where
  you left off" cards, pinned apps, AI suggestions, and your account, settings and power (Lock,
  Log out, Restart, Shut down).
- **History:** a timeline of your day; restore a window or a whole stretch of work, reopen what
  you closed (Super+Shift+T), pause or delete.
- **Settings:** appearance (accent, dark, light or by time of day, scale), history and privacy,
  drivers, updates and snapshots, and the AI key; COSMIC Settings for the rest.
- **Top bar:** the active window's title, a CPU graph, memory use and the busiest process. Click
  it for a process list with End buttons.
- **Login and lock:** cosmic-greeter, in the same theme.
- **Keys:** Super opens the Hub. Super+arrows snap the window to that side. Super+H starts
  dictation.
- **Apps:**
  - Iskra Writer (`.docx`, `.odt`, `.rtf` and PDF), Iskra Photos, Iskra Player and Iskra PDF.
  - Iskra Run, which runs Windows `.exe` and `.msi` files.
  - Dictation with Whisper on the CPU (`iskra-voice`) and a window history with Back and Forward
    (`iskra-history`).
  - Snapshots with rollback before every update (`iskra-snap`, docs/ROLLBACK.md).
  - `iskra-agent`, which exposes every desktop action as an API (CLI, socket, MCP) for the AI
    panel and for the desktop tests (docs/DESKTOP-TESTS.md).

To build the arm64 disk image as root on Linux (about 15 minutes), run:

```sh
sudo ./linux/build-image.sh ArchLinuxARM-aarch64-latest.tar.gz iskra-linux.img
qemu-img convert -O qcow2 iskra-linux.img iskra-linux.qcow2   # for UTM on a Mac (docs/UTM.md)
```

In UTM, turn Retina on and auto-resize off. The image boots at 2560×1600 at 2× scale.

## Layout

| Path | What |
|---|---|
| `apps/` | Iskra's Rust programs: on Redox `iskra-shell`, `iskra-comp`, `iskra-vmm` and `iskra-tools`; on Iskra Linux `iskra-desktop` (taskbar, Hub and top bar), `iskra-agent`, `iskra-settings`, `iskra-theme`, `iskra-writer`, `iskra-photos`, `iskra-player`, `iskra-pdf`, `iskra-run`, `iskra-voice`, `iskra-history`, `iskra-snap`, `iskra-splash` and `iskra-desktop-test` |
| `linux/` | Iskra Linux: `build-image.sh` and the files it adds to the image (`files/`) |
| `recipes/` | Cookbook recipes for Iskra packages (`font-inter`, `iskra-shell`, …) |
| `system/` | Patches to Redox components: `kernel` (hypervisor), `base` (boot splash), `orbital` (pointer) |
| `overlay/` | Iskra's versions of upstream Redox files, copied over `.redox/` (listed in docs/PATCHES.md) |
| `config/` | Image configurations: `iskra.toml`, `iskra-hv.toml`, `iskra-hv-lite.toml` |
| `branding/` | Wallpaper, Orbital theme; copied into `/usr/share` by the orbdata recipe |
| `design/` | The desktop design, as HTML pages (`design/desktop.html` …) and their generator in `design/src/` |
| `docs/` | ISKRA.md (overview), PLAN.md (the plan and roadmap), DESIGN.md, PATCHES.md, EXPERIMENTS.md, PROXMOX.md, LINUX-VM.md, HYPERVISOR.md, USB.md |
| `tools/` | `shots.py` (headless screenshots), `desk.py` (drive a VM over QMP and serial; screenshots, recordings) |

## Licence

Iskra's code is MIT licensed, like Redox OS (see LICENSE). The Inter font (SIL OFL 1.1) is
downloaded at build time. The design pages use icons from the Papirus icon theme (GPL-3.0).

History before this repository (including the XFCE and xfwl4 experiments in docs/EXPERIMENTS.md)
is kept in the archived repository `dotnetmat90/iskra-os`.
