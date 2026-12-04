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

## Layout

| Path | What |
|---|---|
| `apps/` | Iskra's Rust programs: `iskra-shell` (login screen, panel, command bar), `iskra-vmm` (hypervisor userspace), `iskra-tools` |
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
