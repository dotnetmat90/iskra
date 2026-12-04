# Iskra architecture

Iskra is a desktop operating system **based on Redox OS**: a Rust microkernel system where drivers,
filesystems and the display server are ordinary user programs. Iskra adds a modern desktop, an
assistant built into it, and a hypervisor, and keeps everything in Rust. This page describes the
system as it is today and where the planned parts fit (marked *planned*). Status and order are in
PLAN.md; the AI and extension plans are in AI-AND-EXTENSIONS.md; the visual design in DESIGN.md
and `design/`.

```
 ┌──────────────────────────────────────────────────────────────────────────────┐
 │ Apps (Rust)   Files · Terminal · Editor · Settings* · Store* · Monitor · …   │
 │               Linux apps and Docker run in a Linux VM (developer wizard*)    │
 ├──────────────────────────────────────────────────────────────────────────────┤
 │ Desktop       iskra-greeter (login) · iskra-panel (panel + command bar)      │
 │               iskra-agent* (AI, tools, permissions) · extensions* (Wasm)     │
 ├──────────────────────────────────────────────────────────────────────────────┤
 │ Display       Orbital (Redox's display server and window manager, patched)   │
 ├──────────────────────────────────────────────────────────────────────────────┤
 │ Userspace     init · drivers (Rust daemons) · RedoxFS · relibc · ion · uutils │
 │ services      fbbootlogd (boot splash, patched) · audiod · netstack          │
 ├──────────────────────────────────────────────────────────────────────────────┤
 │ Kernel        Redox microkernel + Iskra hypervisor (SVM, VT-x, AMD-Vi IOMMU)   │
 └──────────────────────────────────────────────────────────────────────────────┘
   * planned
```

## 1. Foundation: Redox OS

- **Microkernel.** The kernel handles memory, scheduling, IPC and a few core schemes; everything else
  (disk, network, graphics, input, audio drivers, filesystems) runs as separate user processes. A
  crashed driver is a crashed process, not a crashed system.
- **Schemes and namespaces.** Every resource is a URL-like path served by a program (`/scheme/file`,
  `/scheme/tcp`, `/scheme/orbital`, …). Each process sees only the schemes in its namespace. This is
  the security model Iskra builds on: a program (or an AI agent, or an extension) given only
  `file:/home/user/project` gets “no such file” for everything else, enforced by the OS rather than
  by the program's good behaviour.
- **relibc** is Redox's C library, in Rust; **ion** the shell; **uutils** the core tools;
  **pkgutils** the package manager (`pkgar` packages).
- **Build.** Iskra keeps only its own files. `./iskra build` checks out Redox's build system at the
  commit in `REDOX_REV`, copies Iskra's recipes, patches, configs and branding over it, and builds a
  disk image with Redox's cookbook. Most packages are Redox's prebuilt binaries; Iskra's own
  packages and the patched components are built from source. Upstream changes are listed in
  PATCHES.md.

## 2. Boot

1. **Bootloader** (Redox's, UEFI or BIOS) loads the kernel and the initial filesystem.
2. **Kernel** starts; its first lines appear on screen for about a second.
3. **Init** starts the early userspace from the initial filesystem. **fbbootlogd** takes the screen
   and, patched by Iskra, draws the **boot splash**: black with the breathing spark. The boot log is
   kept in memory; Esc shows it.
4. Drivers, the disk, network and audio come up; the real root filesystem is mounted.
5. **Orbital** starts (patched to keep the pointer hidden) and runs **iskra-greeter**.

## 3. The Iskra desktop

All desktop components are native Orbital clients written in Rust (`apps/iskra-shell`, drawing with
orbclient and orbfont, Inter font).

- **iskra-greeter** (login screen). Opens black with the spark while it loads the wallpaper and blurs
  it; the wallpaper fades in and the spark rises above the clock. Authenticates with `redox_users`
  and starts the session in the user's scheme namespace (as Redox's `orblogin` does). Unlocking melts
  the blur away. It returns when the session ends (log out).
- **iskra-panel** (the session process). The floating frosted panel at the bottom: launcher spark,
  pinned and running apps, tray, clock. It starts Orbital's `background` (wallpaper), receives
  Super-key shortcuts from Orbital, and owns the **command bar** (Super+Space: apps, files, actions,
  Ask AI). Exiting it logs out.
- **Glass.** Orbital cannot show other windows' pixels to a client, so the shell's frosted surfaces
  blur the user's wallpaper, which it loads itself.
- **Apps.** Built on COSMIC's toolkit (libcosmic/iced), which already runs on Redox: Files (a
  Dolphin-style fork of cosmic-files), Terminal (cosmic-term), Editor (cosmic-edit), Monitor; new
  Rust apps where nothing exists (Settings, Store, Photos, Music, …). See design/apps.html.
- **Extensions** *(planned)*: themes, commands, panel applets, agent tools and hooks, as WebAssembly
  modules in a pure-Rust runtime, each in its own namespace with permissions declared up front.

## 4. The assistant *(planned)*

- **iskra-agent** is one background service used by the command bar, voice, Files, Terminal, the
  selected-text toolbar and extensions. Today the `ai` command (a shell script) covers asking from the
  terminal.
- **Providers:** any OpenAI-compatible service by URL (OpenAI, OpenRouter, Groq, LM Studio, Ollama,
  vLLM, company gateways), the Anthropic API, Gemini, local models on the network; several at once with
  fallback. Subscriptions are used only through their vendors' own apps (e.g. hand-off to Claude
  Code on a computer you own).
- **Tools** through MCP and imported OpenAPI specs; **permissions** per area (Ask / Allow / Off) shown
  as cards; every action logged and undoable where possible.
- **Isolation:** the agent and every tool call run in their own Redox namespace with only what was
  granted. This is Iskra's central idea: an agent cannot read your secrets because, for it, they
  don't exist.
- **Usage:** tokens, cost and limits per provider, model and app, stored locally.
- **Speech:** Whisper runs locally (Rust, `candle`); audio stays on the machine.

## 5. The hypervisor

Iskra adds a type-1-style hypervisor to the Redox kernel so other operating systems (above all
Linux) can run inside Iskra.

- **Kernel part** (`system/kernel/patches`, built by `config/iskra-hv.toml`): AMD SVM support:
  VMRUN with full register switching, nested paging (guest-physical memory in its own page tables),
  I/O and MSR interception, interrupt injection, 64-bit guests with x87/SSE state handled, and an
  **AMD-Vi IOMMU** driver for PCI device passthrough with DMA remapped to guest memory.
- **Interface:** `/scheme/sys/vmm` (root only). Opening it creates a VM; reads and writes below
  1 TiB are guest memory, special offsets are vCPU registers, “run until the next exit”, interrupt
  injection and device assignment.
- **Userspace VMM** (`apps/iskra-vmm`, in the spirit of FreeBSD's bhyve): emulates the devices a guest
  needs (16550 serial port, 8259 PIC, 8254 timer, CMOS, a PCI host bridge) and handles exits. Its
  programs: `iskra-vmm-hello`, `-timer`, `-long` (test guests) and **`iskra-vmm-linux`**, which boots an
  unmodified Linux kernel to an interactive BusyBox shell on the terminal, optionally with a real PCI
  device passed through (`--pass BB:DD.F`).
- **Today also:** virtio disk and network, several vCPUs with an x2APIC, and Chromium in a VM.
- **Next:** MSI/MSI-X, shared folders, vsock and real AMD hardware, for the driver VM (PLAN.md 4.7) and the **developer wizard** (a Debian VM with Docker, shared folders and
  forwarded ports, run on Iskra's own hypervisor).
- Intel VT-x runs the same VMs, but has no passthrough (no VT-d driver). On machines without virtualization, the developer setup connects to
  an existing Linux machine over SSH instead.

## 6. Repository layout

| Path | What |
|---|---|
| `apps/` | Iskra's Rust programs (`iskra-shell`, `iskra-vmm`, `iskra-tools`) |
| `recipes/` | Cookbook recipes for Iskra's packages |
| `system/` | Patches to Redox components: kernel (hypervisor), base (boot splash), orbital (pointer) |
| `overlay/` | Iskra's versions of upstream Redox files |
| `config/` | Images: `iskra-base.toml` (shared base), `iskra.toml`, `iskra-hv.toml`, `iskra-arm64.toml` |
| `branding/` | Wallpaper and Orbital theme, installed into `/usr/share` |
| `design/` | The desktop design as HTML pages and their generator |
| `docs/` | This page, PLAN, DESIGN, PATCHES, AI-AND-EXTENSIONS, EXPERIMENTS, PROXMOX |
| `tools/` | `shots.py` (headless screenshots) |

## 7. Platforms

- **x86_64:** the main target; runs under QEMU/KVM (Proxmox) and, slowly, emulated on Apple silicon.
- **aarch64:** paused (PLAN.md). `config/iskra-arm64.toml` boots the Orbital desktop under UTM on
  Apple silicon (UTM.md), without the hypervisor.
- **Real hardware:** limited by Redox's drivers (no Wi-Fi, few network chips, framebuffer graphics
  only); see PLAN.md.
