# Iskra roadmap

Revised 2026-11-28. The vision is unchanged: an OS built for AI agents, where the microkernel decides
what an agent can see, with a modern Rust desktop on top. What's new since the last revision: the
desktop design (DESIGN.md, `design/*.html`), Rust-only apps (`design/apps.html`), the plan for the
agent, extensions, voice and the developer wizard (AI-AND-EXTENSIONS.md), and this repository, which
holds only Iskra's own work (ARCHITECTURE.md).

**Daily development on the Vivobook (speed, reliability, drivers, containers):** see
[PLAN.md](PLAN.md). Where the two disagree on order for the laptop, PLAN.md wins.

**Rules for every milestone:** each ends in something that boots and can be shown; screenshots are
compared with the design before a milestone counts as done; the default image stays Rust-only;
**x86_64 and ARM64 (aarch64) are both first-class**: every milestone builds, boots and passes its
end-to-end tests on both (x86 on KVM/Proxmox and PCs, ARM on Apple silicon under UTM and ARM boards).

## What makes Iskra worth building

1. **Agents that physically cannot see your secrets.** Redox gives each process its own namespace;
   an agent launched with only the project directory gets "no such file" for `~/.ssh`.
2. **An AI-native desktop:** type or say what you want; permission cards before anything changes.
3. **Rust all the way down**, MIT-licensed, small enough to understand.

## Done

- **Hypervisor steps 1–8** (see M1): Linux boots to a shell inside Iskra; PCI passthrough through the
  AMD IOMMU.
- **Desktop v0** (2026-11-27): login screen `iskra-greeter` (blurred wallpaper, breathing spark, glass
  card), floating panel `iskra-panel`, Super+Space command bar (apps, files, actions, Ask AI), Inter
  font, wallpaper and theme.
- **Boot splash** (2026-11-28): spark from the start of userspace (patched `fbbootlogd`), pointer
  hidden (patched Orbital), greeter fade-in.
- **ARM64 boots under UTM** on Apple silicon (2026-11-28): Apple's hypervisor, to the Iskra greeter;
  see docs/UTM.md. Kernel patch 0009, base `legacy-intx.patch`, relibc `thread-dtors-reentrant.patch`.
- **Design** for the whole desktop as HTML pages (`design/`).

## M0 · New repository (now)

- [x] Lay out `dotnetmat90/iskra` with only Iskra's files; `./iskra` fetches Redox at `REDOX_REV`.
- [x] First build and boot test from the new repo (2026-11-29, a Proxmox build VM, everything from
      source with `ISKRA_FROM_SOURCE=1`: static.redox-os.org blocks the datacenter IP).
- [ ] Create the GitHub repository and push; the hypervisor work switches over.
- [ ] Archive `dotnetmat90/iskra-os` (read-only, kept for history).
- [ ] End-to-end tests, first two suites (smoke, desktop) and CI; see TESTING.md. Every later
      milestone adds its own suite.

## M1 · Hypervisor (continuing; steps 1–8 done)

The hypervisor comes first: it is the most advanced part of Iskra, and the developer wizard (M6)
and Linux apps build on it. Done first: **ARM64 boots under UTM** on Apple silicon (docs/UTM.md):
redoxfs (disk waits after 20 s of uptime failed: the login loop, also on x86), kernel patch 0009
(devicetree interrupt-parent inheritance, GIC enable/disable writing back every
enabled IRQ, IRQ reservations as shared holder counts, userspace IRQs masked and EOId at once),
legacy INTx for nvmed and virtio (no MSI-X on aarch64 yet), and a relibc thread-destructor fix.
Open for ARM64: MSI/MSI-X on the GIC (v2m/ITS), the boot splash (off on ARM64: its redraws starve
logd on one vCPU), and more than one vCPU (device interrupts were lost with 4). Then, in order: virtio block and network devices, several vCPUs and a
local APIC, MSI/MSI-X for passthrough, a run on real AMD hardware and under nested KVM on Proxmox,
then shared folders (virtio-fs or 9p) for the developer VM. The history so far, as written by the
hypervisor work:

### Phase 3 — hypervisor research

The blueprint's `iskra-vmm`, modelled on FreeBSD bhyve (BSD-2-Clause, compatible). Realistic shape:
1. Ask upstream Redox first; aim to contribute, not to fork the kernel long-term.
2. AMD SVM first (the Vivobook is AMD; SVM is simpler than VT-x). Develop under nested KVM on Proxmox.
3. Milestones: a guest executes `hlt` → nested paging → serial output from a tiny guest → a `/scheme/vmm`
   interface → a minimal Linux guest with virtio console and block.
   - [x] **Step 1 done (2026-11-27):** the kernel enables SVM at boot, runs a real-mode guest
     (`mov ax, 0x1234; hlt`) with VMRUN and gets a HLT exit with AX = 0x1234; boot then continues
     normally. Verified in QEMU's SVM emulation (`ISKRA_CONFIG=iskra-hv ISKRA_QEMU_CPU=EPYC
     ISKRA_BOOT_MARKER="iskra-svm: io exits: PASS" ./iskra test`). Code: `system/kernel/`.
   - [x] **Step 2 done (2026-11-27): nested paging.** A 32-bit paged guest runs in its own
     guest-physical address space through 4-level nested page tables: its writes land in the
     host frame behind its address, an unmapped address exits to the host as a nested page fault
     with the right address, and after the host maps a page and resumes, the guest finishes with
     the new data. (QEMU 8.2's SVM emulation skips nested paging for guests with paging off, so
     the test guest runs with its own paging on, as Linux does.)
   - [x] **Step 3 done (2026-11-27): I/O exits.** The guest prints "Hello from a guest inside
     Iskra" to COM1; every `out` traps to the host through an all-ports I/O permission map, the host
     collects the byte and resumes the guest after the instruction (the basis of device emulation).
   - [x] **Step 4 done (2026-11-27): VMs for userspace.** `/scheme/sys/vmm` (root): opening it
     creates a VM; pwrite/pread below 1 TiB is guest memory, offset `1 << 48` the vCPU registers,
     `(1 << 48) + 4 KiB` runs until the next exit. Guests can't reach host hardware or MSRs (all
     intercepted); full register switching including VMSAVE/VMLOAD. `iskra-vmm-hello` (package
     `iskra-vmm`) runs a guest that prints through the serial port into the Iskra terminal.
     (It lives under `sys` because a new top-level kernel scheme also needs Redox's userspace
     bootstrap to know its name; a proper `/scheme/vmm` is an upstream change.)
   - [x] **Step 5 done (2026-11-27): interrupts.** `/scheme/sys/vmm` offset `INJECT` queues an
     external interrupt; the kernel injects it when the guest can take it, or opens an interrupt
     window and delivers it right after the guest's STI; events cut off by an exit are re-delivered.
     `iskra-vmm-timer` runs a guest with its own GDT/IDT that takes five 100 ms timer ticks
     (the first through the interrupt window). The timer itself lives in the VMM, as in real VMMs.
   - [x] **Step 6 done (2026-11-27): 64-bit guests, safe for a real OS.** Guest x87/SSE state is
     swapped around VMRUN; XSETBV is intercepted; MSRs held in the VMCB (EFER, syscall MSRs,
     FS/GS bases, PAT) are answered in the kernel. `iskra-vmm-long` runs a long-mode guest with its
     own 4-level page tables that reads EFER (0x500 = LME|LMA) and prints through COM1.
   - [x] **Step 7 done (2026-11-27): Linux runs in a VM on Iskra.** `iskra-vmm-linux` boots an
     unmodified Linux 6.18 (Alpine's `virt` kernel, pinned by checksum) with a tiny initramfs:
     64-bit boot protocol, 128 MiB RAM, CPUID passthrough minus unsupported features, unknown MSRs
     as 0, a 16550-like serial console, 8259 PIC + 8254 PIT timer, CMOS registers, absent devices
     reading 0xFF. Linux boots to `/init` in about 1.8 s of guest time (6.4 s wall clock under
     QEMU's SVM emulation), its `/init` prints a greeting and the guest halts; 420 timer ticks
     reach it. Bugs found on the way: the PIC init-sequence decoding in the VMM, and in the kernel,
     host interrupts stayed masked while a guest ran (fixed by setting IF inside the CLGI window).
   - [x] Interactive Linux: `iskra-vmm-linux` now boots a BusyBox shell (pinned busybox-static)
     on the guest's serial port, wired to the terminal in both directions: receive and THRE
     interrupts on IRQ 4, and the PIC tracks in-service IRQs and EOIs. Type `exit` to power off;
     input can be piped (`printf 'uname -a\nexit\n' | iskra-vmm-linux`). The old greeting-only
     initramfs stays as `/usr/share/iskra-vmm/initramfs-hello.cpio`.
   - [x] **Chromium in a Linux VM on the desktop (2026-11-29)**, docs/LINUX-VM.md:
     `iskra-vmm-linux --chromium` boots Alpine with Xorg and Chromium (2 GiB, `--ram`) and shows
     its framebuffer in a "Linux VM" window; the VMM emulates an i8042 keyboard and mouse, the
     slave 8259 and VMware's absolute pointer (Linux's vmmouse), so typing and clicking work, and a
     CMOS clock with the real time.
   - [x] **Chromium as a desktop app with network (2026-11-29):** panel tile → `iskra-chromium` →
     root service `iskra-vmmd` starts the VM; virtio-net with a user-mode NAT (TCP + DNS through
     Iskra's sockets), virtio-blk profile disk, virtio-rng; guest AVX/AVX2 (kernel patch 0013).
     Feature comparison with bhyve and next steps: docs/HYPERVISOR.md.
   - [x] **Intel VT-x back end (2026-11-29)**, kernel patch 0012 (`vmx.rs`, docs/PROXMOX.md):
     the same `/scheme/sys/vmm` VMs on Intel, with EPT and unrestricted guests; exits reported with
     SVM's codes, so every `iskra-vmm-*` runs unchanged. Tested under nested KVM on Proxmox
     (i5-13500): self-test, hello, timer, long mode, BusyBox Linux and Chromium.
   - [ ] Next for Linux (docs/HYPERVISOR.md): more than one vCPU with a local APIC (x2APIC), MSI,
     MMIO instruction decoding, UDP/ICMP in the NAT, dirty-page tracking for the display,
     VMRESUME/VPID on VT-x; or a QEMU accelerator backend on `/scheme/sys/vmm`.
   - [x] Step 8, PCI device passthrough with the AMD IOMMU: a small AMD-Vi driver in the kernel
     (IVRS discovery, device table, command buffer; started lazily, every other device stays
     untranslated) and `/scheme/sys/vmm` operations to assign a device to a VM (DMA remapped to
     guest RAM by a 4-level I/O page table), open its I/O BARs (I/O permission map) and memory
     BARs (nested page table, uncached) to the guest, and proxy its PCI config space.
     `iskra-vmm-linux --pass BB:DD.F` shows the device to Linux as 00:01.0 behind an emulated
     host bridge (config mechanism #1, MSI/MSI-X capabilities unlinked) and forwards its INTx line
     as guest IRQ 5. Tested under QEMU (`-device amd-iommu`, virtio-serial with
     `iommu_platform=on`): Linux's virtio_console drives the real device, its `/dev/hvc0` output
     reaches the host by DMA through the IOMMU, and its interrupts arrive (6 on IRQ 5). Found on
     the way: QEMU's AMD-Vi model rejects DTEs whose domain ID has bit 8 set; QEMU's pvscsi and
     legacy virtio bypass the IOMMU, so they cannot test it.
   - [ ] Next for passthrough: MSI/MSI-X (needs a guest local APIC and interrupt remapping),
     PCIe extended config space, more than one device, and a run on real AMD hardware.
   - [x] Under nested KVM on Proxmox: Intel so far (VT-x back end). AMD SVM ran BusyBox Linux
     and the Chromium VM under QEMU's emulated EPYC (TCG).
   - [ ] Not yet tried on real AMD hardware (first target: a Ryzen 9 5900HX laptop from USB,
     docs/USB.md). Intel passthrough needs a VT-d driver.
4. Only after that: `dev-bridge` (.NET/Node/Docker ports over virtio-vsock), and a Linux "driver VM".

## M2 · Rust-only base image

- [ ] Remove C/C++ packages from the default image: Firefox, WebKitGTK, NetSurf, bash, curl, git, jq,
      libstdc++ (keep fonts and icons; they are data).
- [ ] Replace the `ai` shell script with `iskra-agent` v0 (Rust; ureq + rustls).
- [ ] Ship Papirus icons (GPL-3.0, as data) for the apps and Files.
- [ ] Check the image still boots and the desktop works; measure size and boot time.

## M3 · Desktop v1 (the design)

- [ ] Panel: search field, pinned and running apps, tooltips, tray with quick settings and
      notifications, right-click menu, customization saved in `~/.config/iskra/panel.toml`.
- [ ] Orbital patches: window list and focus for the panel, snap layouts, overview (Super), selected
      text for the AI toolbar.
- [ ] Command bar v2: top hit, settings as results, streaming answers, permission cards.
- [ ] Light and dark themes, accent colour; a "Today" widget.
- [ ] Settings app (libcosmic): Appearance, Panel and desktop, AI and voice, Usage, Users, Updates.
- [ ] Theme the COSMIC apps to match.
- [ ] **Installer: beautiful and fast, four questions** (like Omarchy). Same look as the login
      screen (spark, glass card, Inter), one question per screen:
      1. **Language and keyboard:** detected and pre-selected; type to test the layout.
      2. **Who are you:** full name, username (suggested from the name), computer name.
      3. **Password:** one password for login and disk encryption (strength meter, show/hide).
      4. **Where to install:** pick the disk; a clear "this erases the whole disk" confirmation.
      Time zone from the network if available, otherwise asked on first login. No other questions:
      apps, theme and AI providers are set up in a first-login welcome, not in the installer.
- [ ] Installer speed: write a prebuilt, compressed filesystem image straight to the disk and grow it
      (no per-package install), then set up user, password and bootloader; target under 2 minutes on
      an SSD with a progress view that shows real steps. Same installer for x86_64 (UEFI and BIOS) and
      ARM64 (UEFI). Built on Redox's Rust `installer`; UI in the Iskra shell style.
      Design: `design/installer.html`.

## M4 · Files and Terminal

- [ ] Files: fork of cosmic-files with places, tags, split view, tabs, inspector, filter chips, undo,
      plain-language search.
- [ ] Terminal: cosmic-term with inline suggestions and "explain this error".

## M5 · The agent

- [ ] `iskra-agent` service: protocol adapters (OpenAI-compatible incl. OpenRouter and any custom URL,
      Anthropic, Gemini, Ollama), presets, several providers with fallback.
- [ ] Tools over MCP and imported OpenAPI specs; per-area permissions; action log and undo.
- [ ] **Sandbox tier 1:** every tool call runs in its own Redox namespace with only what was granted.
      Demo: a prompt injection asks for `~/.ssh/id_rsa` and the OS answers "no such file".
- [ ] AI usage: tokens, cost, budgets, rate limits, stored locally.
- [ ] Claude Code hand-off over SSH for Claude subscriptions.

## M6 · Developer wizard

- [ ] "Use an existing machine" over SSH: Terminal profile, port forwarding, agent tools.
- [ ] Local Linux VM with Docker, shared folders and forwarded ports, on Iskra's hypervisor (needs
      virtio disk, network and shared folders from M1).

## M7 · Extensions

- [ ] Manifest format, `wasmi` runtime, namespace per extension, permissions shown before install.
- [ ] Themes first, then commands, panel applets, agent tools, hooks, settings pages.
- [ ] Store tab and `iskra ext install <git-url>`; starter set of extensions.

## M8 · Voice

- [ ] Microphone capture on Redox (HDA input; may need `ihdad` work).
- [ ] Local Whisper with `candle`, push-to-talk; measured on real hardware.
- [ ] Wake word; text-to-speech when a usable Rust engine exists.

## M9 · More Rust apps

- [ ] Store (pkgutils), Photos, Music (symphonia), Calculator, Archives.
- [ ] Viewer (pure-Rust PDF), Web (Blitz; no JavaScript yet): research.

## Hardware and what each machine is for

| Machine | Role | Facts that shape the plan |
|---|---|---|
| MacBook M1 Pro | Editing, AI work, quick builds (OrbStack VM) | x86 Iskra is emulated there: usable for checks, slow for daily use. |
| Proxmox server | Main build and test host (see `PROXMOX.md`) | KVM: Iskra at native speed, web console as screen, e1000/virtio network that Redox drives. Nested virtualization for hypervisor work. |
| ASUS Vivobook 15X (Ryzen 9 5900HX + NVIDIA) | Occasional bare-metal check; AMD SVM target for the hypervisor | Redox has **no** driver for its Wi-Fi, the TP-Link UE300C USB Ethernet (RTL8153), the Radeon iGPU or the NVIDIA dGPU (drivers in the image: e1000, rtl8139/8168, ixgbe, virtio, Intel HD graphics, xHCI, USB HID/storage, HDA audio). The display works through the UEFI framebuffer; keyboard and NVMe should work; touchpad and network will not. |

Consequences:
- No "OTA push over the 1 Gbps cable" to a running Iskra on the laptop: Iskra can't drive that adapter.
  What works instead is **network boot**: if the laptop's UEFI can PXE through the USB adapter, iPXE
  (`redox.ipxe` in this repo) loads a fresh image into RAM on each reboot. Otherwise, a USB stick.
- The laptop is not the daily test machine; Proxmox is.

## Parked (not on the roadmap until Phase 3 works)

| Blueprint item | Why parked |
|---|---|
| IOMMU/PCI passthrough of Wi-Fi, USB, GPU to a Linux driver VM | Needs a working hypervisor first; Redox has no IOMMU support today. |
| Steam/Proton gaming at 95–99%, IVSHMEM 120–240 Hz | Laptop NVIDIA GPUs have no display of their own (frames go through the iGPU), and Redox can only draw to the UEFI framebuffer in software. |
| Local CUDA LLMs, Gaming ↔ LLM VRAM switch | Depends on GPU passthrough. CPU-only local models (Candle) can be tried in Phase 2 if they build for Redox. |
| `power-d` (P-states, NVIDIA D3cold 0 W), "battery better than Windows" | Redox has no CPU frequency scaling or device power management yet; this is upstream-sized work. |
| Tiling window manager | User asked for no tiling; keyboard snapping in the shell instead. |
| A/B bootloader with watchdog and surviving panic buffer | Useful for bare metal later; not needed while testing in VMs. |
| Apple Silicon bare metal, mobile app, cloud sync, recall, multi-agent swarms | v2.0 ideas; no dependency on them now. |

## Notes on the blueprint's claims

- **Licensing:** the reasoning that a GPLv2 Linux kernel inside a separate VM does not make Iskra GPL is
  sound (separate programs). Distributing that VM image still means offering its complete kernel source
  (not just the config) and following each `linux-firmware` file's own licence; some are not freely
  redistributable.
- **Numbers** (<2 s desktop start, <120 MB RAM, 1.2 s VM respawn, <1 ms snapshots) are targets, not
  measurements. Measure on Proxmox before quoting them anywhere public.
- **Branding:** keep saying "based on Redox OS" and never use the Redox name or logo as Iskra's
  (`TRADEMARK.md`).
- **"Redox namespaces / `redox_namespace::mkns`":** namespaces are now a file-descriptor capability
  managed by a userspace `nsmgr` (2025–26 upstream work). Build on `contain` and that API, not on the
  older `mkns` call.
