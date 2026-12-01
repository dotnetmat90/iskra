# Iskra plan

The only plan and roadmap. Merged 2026-11-30 from PLAN.md and ROADMAP.md (the old roadmap and its
hypervisor history are in git: `git log -- docs/ROADMAP.md`).

**Goal: the best OS for developers.** Measured as: *from a fresh install to a running Docker
project in 30 minutes, with an AI agent that cannot read your other projects or keys.* Also the
product bar: as good to use as Omarchy, with better app isolation (4.2, 4.3).

How to read it: **[fact]** was seen in this repository, its logs or the Redox source at `REDOX_REV`.
**[reported]** comes from web search results that were not read in full. **[verify]** is an
assumption that Phase 0 must check. Numbers under "target" are goals, not measurements.

## 1. The short version

1. **x86_64 only for now.** AMD first; Intel runs VMs but has no passthrough until VT-d. ARM64 is
   paused: its code and `iskra-arm64` image stay, but they block nothing. First laptop: ASUS
   Vivobook Pro 15 OLED **M3500QC** (Ryzen 9 5900HX, RTX 3050).
2. **Three Linux VMs, one "Linux" feature for the user:** drivers, apps (Chromium) and dev (Docker).
   Iskra owns the screen, boot disk, built-in keyboard, power and permissions.
3. **Desktop:** Plasma 6 style bottom panel, GNOME-style top bar, AI built in (4.4, 4.5).
4. **The installer assembles the system** for the hardware it finds, from signed parts (4.6).
5. **The desktop must stay up first (PD, R-12).** At the same time, find out early on Linux which
   laptop devices can be passed through at all (P0).
6. **We build with AI, so there are no week estimates.** Work is ordered, and each phase ends at
   its exit test. AI makes writing code faster; it does not shorten soak tests, hardware
   debugging or suspend cycles, and it is no reason to skip a test. One change at a time per
   component, small commits, automated tests (7.3, 7.4).
7. **"Faster than Linux" can be true for some things, not all.** Linux programs run in a VM, so the
   target there is a **tie, within 5%**. Iskra can aim to **win** at boot, opening apps, idle
   memory, input latency and sandbox start (section 3).
8. **Iskra has never booted on real hardware [fact]**, and has no driver for the laptop's network.
9. **Keep Linux on the laptop until P8 is done.** Iskra runs from an external disk first.
10. Every milestone boots and can be shown. Iskra's own system and apps are Rust; the Linux VMs
    are not. Never quote a target as a measurement.

## 2. Where things stand

### Works (in VMs) [fact]
Wayland desktop (Smithay, pixman, iced); Orbital apps through `iskra-orbital`; hypervisor on SVM and
VT-x with several vCPUs, virtio-net (NAT), virtio-blk, virtio-rng; Chromium in an Alpine VM.

### Gaps on this laptop

| Area | Today | Needed |
|---|---|---|
| Driver VM | Starts at boot on Iskra's hypervisor and repairs itself (DRIVER-VM.md). **No real device, and no link to Iskra, yet** | P5 |
| Network | Drivers: e1000, ixgbe, rtl8139, rtl8168, virtio. No Wi-Fi, no USB Ethernet | 6.1 |
| Touchpad | Only PS/2 and USB HID drivers; no I2C HID | 6.2 |
| iGPU | Firmware framebuffer through `vesad`: no vblank, acceleration or brightness | 6.3 |
| RTX 3050 | Unused | 6.4 |
| CPU power | The idle loop uses HLT; a search of the kernel and `acpid` found no frequency scaling, deep idle states, suspend or battery support | 6.5 |
| Memory | No huge pages for apps (`TODO: huge pages` throughout `context/memory.rs`); VM RAM is mapped in 4 KiB pages | 5.1, 5.2 |
| Storage | `nvmed` exists, untested here; a search found no TRIM. RedoxFS has checksums and encryption | 5.4 |
| Passthrough | Emulated AMD only, INTx only, one device, no interrupt remapping. The 2026-11-30 check did not pass: on QEMU 8.2 the device interrupted but its data did not arrive; on QEMU 11 it hung (`dma-remap=on` not yet run) | P5 |
| VM network | TCP and DNS only. **Other UDP is dropped, so WebRTC calls over UDP and QUIC do not work**; no ICMP, no IPv6 | 5.3 |
| Containers | `contain` can sandbox Redox programs, but has no images, networks or limits. The Docker, Podman, crun and youki recipes are `wip`. No development VM yet | 4.1, P4 |
| Debugging | No serial port or network on the laptop: today a crash log is a photo | P0 |

### Cost of our own code [fact, except where marked]
14 kernel patches (about 3,100 added lines) and 14 patches to other components, plus a changed copy
of `polling`. **Redox is reported to reject AI-generated contributions [reported]** (Phoronix, March
2026; the page could not be opened). Until that is checked:
- do not send AI-written code upstream, and treat "Upstreamable" in PATCHES.md as "technically
  suitable", not "they would accept it". Follow their rules for bug reports too;
- move to a newer Redox once per quarter, with the gates in section 7;
- keep changes outside the kernel when there is no speed cost.

## 3. What "faster than Linux" means here

**Rules.** Same laptop, RAM, SSD model, power mode, screen brightness and tool versions. The Linux
baseline is **current Omarchy** (the product to beat) plus one mainstream distribution with Plasma,
each **on the same kind of external SSD**, set up normally (not slowed down). A "win" needs to beat
both. Idle RAM in A4 is compared with Omarchy's desktop as well. At least 10 runs (30 for latency), in alternating order; report the median, p95
and the raw data. "Wins" means the 95% confidence interval of the difference is on Iskra's side.
Compare like with like: Iskra's background-started Chromium against Linux with Chromium already
running **as well as** against a cold start. Publish losses too.

| # | Measurement | Class | Target |
|---|---|---|---|
| A1 | Firmware hand-off to a usable login screen | **win** | median below Linux |
| A2 | Terminal: click to first frame, warm | **win** | p95 below Linux and under 100 ms |
| A3 | Chromium: click to a painted window (VM already running) | **win** vs cold Linux, **tie** vs running Linux | p95 under 150 ms |
| A4 | Idle RAM at the desktop, no VMs | **win** | below Linux with Plasma |
| A5 | Key or click to changed pixels, under a full `cargo build` | **win** | p95 below Linux; needs vblank (6.3), so it may not be reachable on the framebuffer |
| A6 | Start a sandboxed process (`contain` vs a Linux container) | **win** | median below `podman run`. Not equivalent isolation; say so |
| B1 | `cargo build` of a fixed large workspace: clean, incremental, and linking | **tie** | at most 5% slower (10% at the end of P3) |
| B2 | Container start, image pull, image build | **tie** | at most 10% slower |
| B3 | Chromium: Speedometer, JetStream | **tie** | at most 5% slower |
| B4 | Disk in the development VM: fio 4K random and sequential, fsync latency | **tie** | at most 10% slower |
| B5 | Network: iperf3 TCP and UDP, latency, HTTPS download | **tie** | at most 10% slower |
| B6 | RTX 3050 compute in the VM | **tie** | at most 5% slower; only if P6 passes |
| C1 | `cargo build` natively on Redox | **measure only** | no promise; P9 |
| C2 | WebGL and video playback | **measure only** until P6 | software rendering until then |
| C3 | Battery: idle, editing, video | **close the gap** | at most 15% worse by P8 |

For scale only: in one old test (Linux 4.18, Threadripper 2990WX, 2018), a kernel build took 61.8 s
on bare metal and 67.4 s in KVM, about 9% longer **[reported]**. That is a mature hypervisor, so 5%
is ambitious. **Idle VMs also cost A4 and C3:** Chromium's takes about 2.5 GB, so report every result
with and without it.

## 4. Architecture decisions

| # | Decision | Why | Revisit if |
|---|---|---|---|
| D1 | **Containers (standard Podman or Docker) and the main Rust toolchain run in a persistent Linux development VM** (4.1). Iskra owns the desktop, permissions and VMs | Full compatibility for the least work. No Docker port or custom engine for now | 4.1's conditions |
| D2 | **Three VMs:** "drivers" (no user files), "apps" (Chromium) and "dev" (containers). All start with Iskra if it has 5 GB of RAM (the owner asked for VMs at startup on 2026-12-01; "dev" was first planned to start when needed) | A web exploit must not reach source code, keys or devices. Access to a rootful Docker engine is root in its VM | RAM cannot hold them: pause or balloon one, do not merge them silently |
| D3 | **Source code lives on the dev VM's own ext4 disk,** on a raw partition. Iskra reaches it through a small file service (9p or virtio-fs). Git and builds stay in the VM | Small-file work across a shared folder is slow; a disk image on copy-on-write RedoxFS adds write amplification | Measurements (B1, B4) say otherwise |
| D4 | **Linux drivers in the driver VM wherever the device can be isolated** (4.7). USB Ethernet (a generic native class driver) stays as the fallback | Reuses Linux's drivers instead of rewriting them | A device cannot be isolated or reset |
| D5 | **The firmware framebuffer shows the desktop; the RTX 3050 is an optional render and compute device** whose frames are copied back | A crash in a driver VM cannot blank the only screen | 6.3's gate passes |
| D6 | **Hypervisor fast paths go in the kernel; device emulation stays in an unprivileged process** | Speed without putting protocol parsers in the kernel. Today the NAT parses guest packets **as root** | - |
| D7 | **External SSD until P8.** Internal NVMe is read-only to Iskra until a tested, restorable backup exists | Filesystem and NVMe bugs can destroy data | Never skip it |

Memory budget, if the laptop has 16 GB **[verify]**: Iskra 1.5, apps VM 2.5-3, dev VM 8, driver VM
0.25 for networking only (measure again for each added device), about 3 GB spare. VMs give memory back (free page reporting) before anything is enlarged. A
VM must not start unless its memory can be reserved: running out of kernel memory **panics** today.

### 4.1 Containers: standard tools in the Linux VM

**Decided 2026-11-30: we are not porting Docker, and not writing our own container engine or Compose
tool, for now.** Ordinary images contain Linux programs, so they need a Linux kernel with any engine.
A new engine would run them in the same VM and make them no faster; a faster VM (5.2) helps every
container and Chromium.

- **Standard rootless Podman or Docker, with Compose,** in the development VM. P4 picks one by
  running its compatibility list.
- **Built into Iskra:** `docker` and `docker compose` in Iskra's terminal are small wrappers that run
  the real command in the VM over vsock (terminal, signals, exit codes, project folder). Published
  ports reach Iskra's `localhost` after approval. **The engine's API socket is not exposed to Iskra's
  apps:** whoever can use it controls the engine.
- **`contain` is for isolating Iskra's own apps (4.3), not for replacing Docker.** It has namespaces and
  file filters, but no images, private networks, limits or background services. [fact]

**Look at a custom engine again only if** at least three services we really use run on Redox, **and** a
test of at most one week shows a clear gain over the VM. Running Linux programs without a VM is out of
scope.

### 4.2 As good to use as Omarchy

Omarchy is an opinionated Arch Linux with Hyprland **[reported]**. What makes it good is not its parts
but that it is **complete, consistent and keyboard-first from the first minute**. Reported releases
added Tmux integration, hibernation on new installs (3.4), a unified command-line tool (3.7) and
floating workspaces (4.5). P2D starts by installing the current version, writing down its real
first-hour workflow and shortcuts, and using that as the checklist; the list below is ours.

| Area | Iskra's bar | Done when |
|---|---|---|
| Install | Four questions, then a ready desktop (4.6); encryption on (P8) | Median under 5 min on the target SSD, with no terminal use |
| First hour | Terminal, editor, browser, Git, containers and languages ready or one action away | 5 developers clone, build, run and commit a sample project in 30 min without help |
| Keyboard | Every window, app, setting and system action; one searchable shortcut list (Super+K); remappable | The checklist passes without a mouse |
| One menu | Super opens apps, files, settings, themes, install, update, power | Each action within 3 keystrokes of its name |
| Themes | One theme changes the shell, title bars, terminal, editor, wallpaper and login, live | Under 1 s, no restart, 5 finished themes (no look-alikes of other products' branding) |
| Windows | Fast workspaces, snapping, overview, scratchpad. **Optional tiling per workspace** is an open question: the owner first asked for no tiling, but it is central to Omarchy | Decided by the owner; workspace switch p95 under 50 ms if chosen as a target in P0 |
| Configuration | Readable text files with validation, live reload and undo; everything in Settings can also be set in files | A broken file never breaks login |
| Updates | One command or click, what changed, and automatic rollback | 7.1's update test |
| Docs | Short, searchable and offline, with the shortcuts | Every default app covered |
| Look | One type, spacing, icon and motion system (DESIGN.md); HiDPI; reduced motion; contrast checked | A review of every screen at 100% and 200% |

**Not copied:** Omarchy's name, artwork, themes or text. Check the licence before reusing any code.
**Opinionated:** one good default per job, easy to replace. New options need a reason.

### 4.3 Each app isolated by default

**Today, apps are not isolated from each other [fact].** The user's apps are not root, but the
login gives all of them one shared namespace. It includes `file` (limited only by normal file
permissions, so every app can read `~/.ssh`), `proc`, `tcp` and `udp`, `sys`, `sudo`, shared memory,
Unix sockets and `orbital`. `iskra-desktop` starts apps in it with no further limits. Any of them can
open the compositor's control socket and **list, focus, minimise or close other apps' windows**. Any Wayland client can
ask for panel-like (layer-shell) surfaces: `iskra-comp` does not restrict that protocol. A microkernel with
namespaces makes strong isolation *possible*; it does not provide it automatically.

**Where Iskra can be better, and where it cannot claim to be**
- An ordinary Linux desktop app usually runs with all the user's rights unless sandboxed (Flatpak,
  for example). **Goal: in Iskra, every app is limited by default,** native or Linux. The Framework
  forum and a hardening guide criticise some of Omarchy's past firewall and security defaults
  **[reported; opinions, not checked]**. Test the current release, not old claims.
- Most Redox drivers are separate processes, so a crash need not take down the kernel. **A driver
  that controls a DMA device can still write anywhere in memory without an IOMMU.** Real driver
  isolation needs the AMD IOMMU on for every such device (after P5), not just for passthrough.
- Linux programs are separated from Iskra by their VM, but containers in the **same** VM share its
  Linux kernel. Run untrusted ones in a separate, disposable VM.
- Redox is young and has had far less security review than Linux's isolation. Isolation by design is
  not proof. Claim "better isolated" only for properties a published test shows, until an outside
  review.

**Design**
1. [ ] **App manifest** (signed with its package): identity, files, network, devices, background use.
       Default: its own private data, its own window, and nothing else.
2. [ ] **`iskra-appd`**, a small broker, starts every app through `contain`'s core with its own
       namespace and data folder: no shared home, `proc`, `sudo`, raw `tcp`/`udp`, control socket or
       inherited file descriptors. The shell asks it; it does not spawn apps itself.
3. [ ] **Portals:** file pickers return an open file, not a path to the home folder. Separate portals
       for clipboard, notifications, camera, microphone, screen sharing, opening links, and secrets
       (the SSH agent asks per use).
4. [ ] **Network per app:** none, local project, chosen hosts or internet, through a filtered
       scheme that also does DNS. State clearly that host names cannot always be enforced (shared
       IPs, encrypted DNS).
5. [ ] **Compositor:** each connection carries the identity `iskra-appd` gave it. Only the shell gets
       the control socket and layer-shell, only the lock screen gets the lock layer (R-09), and
       there is no global key logging or unapproved screen capture. Keyboard focus limits the clipboard.
       The same rules for `iskra-orbital`, with one connection and clipboard scope per app.
6. [ ] **Resource limits per app:** memory, CPU weight, processes, file descriptors, event queues,
       disk space. Needs kernel accounting (R-01). One app must not freeze the desktop or the others.
7. [ ] **Terminals and developer tools:** a shell needs broad access, so make it explicit. Project
       shells (`iskra dev .`) see only the project and approved tools; a full-home shell is marked.
       Builds run untrusted code (`build.rs`, proc macros, npm scripts), so they get **no SSH keys,
       browser data or other projects**, and the network only when needed.
8. [ ] **System services:** one namespace and user each, minimum rights, an IOMMU domain for DMA drivers,
       restart on crash. `iskra-comp`, `iskra-orbital`, the NAT and device emulation lose root
       (R-10).
9. [ ] **Permission prompts** that name the app, the resource and how long, with Deny as the default.
       Settings shows and revokes every grant. Avoid prompts people learn to click through:
       pickers count as consent.

**Tests, also run on Omarchy and Plasma with their normal defaults.** Publish both passes and
failures. For each native, Orbital and Linux app: read `~/.ssh` and another app's data; inspect, signal or trace
another process; use its sockets, shared memory or inherited descriptors; read the clipboard without focus;
capture the screen or keys; draw a fake lock screen; close other windows; reach the network when
denied; gain root; exhaust memory, processes, events or disk; and crash a driver. Also test broker
races and path tricks (links, renames), and fuzz every portal and socket.

**Cost gate** against the same app without the sandbox, on the laptop: at most 20 ms added to a
start (p95), 5% on file-heavy work and 3% on network throughput; and no more than 5 MB per app. If
one fails, make the filter faster (cache decisions, pass file descriptors directly). **Do not weaken
the default.** Phrase speed claims as targets until section 3 proves them.

**Order:** start with compositor permissions (5), private launch (1, 2), the file portal (3) and a project shell
(7). They close the largest gaps. Limits (6) follow R-01, and DMA isolation (8) follows P5.

### 4.4 Desktop: Plasma 6 style with a GNOME-style top bar
DESIGN.md has the look. Each bar has one job, with nothing shown twice:
- **Top bar (about 32 px, frosted, full width).** Left: workspaces and overview. Centre: clock;
  click for calendar and notifications. Right: AI, VM status, then network, volume and battery,
  which open quick settings. Hidden in full screen. No global app menu in v1.
- **Bottom panel (floating):** launcher, pinned and running apps. The clock and tray move up.
- [x] Both are layer-shell surfaces of `iskra-desktop`. Exclusive zones on both edges (normal and
      maximised windows) and popups work at 1280x800 (2026-11-30).
- [ ] Workspaces, overview, notifications, AI; the battery; hidden in full screen.

### 4.5 AI built in
Details: AI-AND-EXTENSIONS.md. Today there is only the `ai` script; the new desktop has no AI [fact].

**Version 1 (PA), nothing more:**
- [ ] `iskra-agent`, one unprivileged service with two adapters: OpenAI-compatible (any URL) and
      Anthropic. Keys stay in the service, never in the agent's tools.
- [ ] Streaming answers from the top bar and the launcher; "explain this error" in the terminal.
- [ ] Agent work on **one project**: approval cards, a diff before anything is kept, an action log.
- [ ] **Two limits, both needed:** a namespace on Iskra, and in the dev VM a VM or locked-down
      container per project without the Docker socket. Iskra's namespaces do not control Linux.
- [ ] Show what will be sent to a cloud model before it is sent. Text in files and web pages is
      data, never permission.

*Done when:* a prompt injection asking for `~/.ssh` or another project fails on Iskra **and** in the
dev VM. Later: usage and budgets, more providers, MCP, OpenAPI tools, extensions, voice.

### 4.6 Installer: assembled during install, not compiled
Four questions: language and keyboard; user; password (also for disk encryption, once P8 adds it);
disk, with a clear warning about what is erased. Design: `design/installer.html`.
1. [ ] Detect the hardware and match it against a list of tested devices. Passthrough stays off
       without a working IOMMU and a safe group.
2. [ ] Write a signed, compressed base image. This works offline; target under 2 minutes on an SSD.
3. [ ] Add the driver VM with the modules and firmware this machine needs. They are on the USB
       stick, because there may be no network yet. Check each firmware file's licence first.
4. [ ] Create the dev VM from the chosen tools (Rust, Node, Docker, ...). It may finish after login.

Every part is pinned by version and checksum, recorded in one file on the installed system, so an
install can be repeated and rolled back. **Nothing is compiled on the user's computer:** it is
slow, can fail halfway, and nobody here has tested building on Iskra.

### 4.7 The driver VM
A small Linux with no user files. **Its kernel** is `apps/iskra-vmm/linux/drivers/`: a small built-in
core, and the drivers of each device group as modules. Only those for passed-through devices load.

| Device | Where it runs |
|---|---|
| Wi-Fi, Ethernet | Driver VM first, over one virtio link to Iskra |
| Bluetooth, webcam, sound | Driver VM later, one at a time. On USB they need USB forwarding or a whole controller |
| RTX 3050 | Optional (6.4), one VM at a time. **Not in this kernel**, which has no GPU drivers |
| Boot disk, screen, built-in keyboard, power | Iskra: it needs them to start, recover and suspend |

- **Tested 2026-11-30 [fact]:** Linux 6.18.65, 6.6 MB plus 40 MB of compressed modules. Under QEMU
  (emulated, `acpi=off`), e1000e, igb, virtio, xHCI, HDA and NVMe attached to their devices and a USB
  tablet was found. No sound card appeared: the test image could not load codec modules. The
  Intel and MediaTek Wi-Fi and USB Bluetooth modules loaded, without hardware. **Not run on Iskra's
  hypervisor or with real devices.**
- **A driver is only half the work:** each device also needs a service in the VM and a link to
  Iskra (virtio-net, sound, ...). A module in the kernel does not mean the device works in Iskra.
- Some drivers need the machine's ACPI tables, GPIO or I2C, which a passed-through PCI device
  does not bring (touchpads, many laptop microphones). Those need a native driver.
- Never pass through a USB controller that has the keyboard or Iskra's disk on it, or a device
  that shares an IOMMU group with something Iskra needs.
- Not there yet: MSI/MSI-X, more than one device, interrupt remapping (P5), firmware, an image.
- Distributing it means offering its full kernel source (GPL-2.0) and config. Rebuild it for
  kernel security fixes: the version and checksum are pinned in `build-kernel.sh`.

## 5. Performance work

**Profile first.** P1 adds `iskra-trace`: per-CPU ring buffers for context switches, IPC, page
faults, VM exits (reason, time) and block I/O, with overhead low enough to leave on (target under
1%). No optimisation is merged without a before and after from `iskra-bench`.

### 5.1 Kernel
- [ ] 2 MiB pages for anonymous memory and large mappings, with fallback and splitting.
- [ ] PCID/ASID use for address spaces; batched TLB shootdowns; measure both.
- [ ] Scheduler: the tick is 2.25 ms with a 20.25 ms base slice. Add wake-up preemption for
      interactive tasks, vCPU-aware placement (avoid both threads of a core for one busy guest),
      high-resolution timers. Gate: p95 wake-up latency under load.
- [ ] IPC: direct switch on call and reply, and shared rings for bulk data (RedoxFS, network, display).
- [ ] Limits and back-pressure on kernel event queues; fallible kernel allocation (R-01).

### 5.2 Hypervisor, AMD SVM first (the laptop)
The current design does costly things on every exit: **SVM uses ASID 1 and flushes the TLB on each
VMRUN; VT-x does VMCLEAR and VMLAUNCH each run; CPUID, MSR and I/O exits go to user space, several
of them with extra register reads and writes; devices are polled by a 1 ms thread [fact].**
1. [ ] Count exits and time per reason on B1 and B3.
2. [ ] Real ASID management with flush only when needed (VT-x: VPID and VMRESUME).
3. [ ] 2 MiB nested pages (then 1 GiB if useful), allocated when the VM starts.
4. [ ] CPUID, common MSRs, the timer and the local APIC handled in the kernel; pause-loop exiting.
5. [ ] AVIC, if the 5900HX exposes a working one **[verify: CPUID and the revision guide]**.
       Otherwise keep the in-kernel APIC.
6. [ ] IOAPIC and MSI/MSI-X, so device interrupts reach every vCPU. MMIO instruction decoding.
7. [ ] Guest notifications and interrupts as kernel events (like ioeventfd and irqfd), with no 1 ms
       polling. An idle guest must cause close to no wake-ups.
8. [ ] TSC scaling and offset, a paravirtual clock, and correct time across suspend.
9. [ ] Explain the 12 s between VM setup and Linux's first line (R-06). Boot from a small initramfs
       and a disk image, not a 274 MB initramfs. Later: VM snapshots.

### 5.3 Devices
- [ ] Modern virtio (1.x) with packed rings, multiple queues and worker threads.
- [ ] virtio-blk with flush and discard, direct to a partition. Honour every guest flush: no "fast"
      mode that ignores them.
- [ ] Network: UDP (DNS, QUIC, WebRTC), ICMP and IPv6 in the NAT; offloads; later a bridged port.
      Move the NAT and all parsing into an unprivileged, namespaced process, and fuzz it.
- [ ] Screen: virtio-gpu 2D with damage instead of copying every frame (up to 60 a second), shared buffers
      imported by `iskra-comp`, and frame pacing.
- [ ] virtio-snd, virtio-input, virtio-fs or 9p, vsock, balloon with free page reporting.

### 5.4 Storage and desktop
- [ ] `nvmed`: one queue pair per CPU, MSI-X, flush and FUA, TRIM, error recovery, APST (power).
- [ ] RedoxFS: profile small files and fsync; parallel lookup; crash tests (section 7).
- [ ] `iskra-comp`: wait for events instead of polling at 60 Hz; damage per rectangle; SIMD blur;
      cached blur; threads. Goals: no wake-ups when idle, p99 frame under 8 ms at the native
      resolution. The panel's control thread also polls every 60 ms: make it event-driven.

## 6. Making the laptop work

### 6.1 Network
1. **USB Ethernet (first).** Write a generic **CDC-NCM/ECM** class driver. The TP-Link UE300C
   (RTL8153) may offer a CDC configuration **[verify: `lsusb -v`]**; otherwise use an adapter that
   does, or write an RTL8153 driver. Needs solid xHCI bulk transfers and hotplug.
   *Done when:* 24 h of traffic and 100 unplug/replug cycles without a hang, and DHCP, DNS and IPv6
   work.
2. **Wi-Fi in the driver VM (P5).** The chip is unknown: reviews show different cards (Wi-Fi 5 or 6, one
   Intel) and MediaTek is listed for a *related* model **[reported]**. Phase 0 identifies it, its
   IOMMU group, its reset method and whether it needs MSI. The VM has only that device, WPA and one
   virtio link to Iskra. Credentials stay encrypted on Iskra and are handed over at connect time.
   Check the firmware's redistribution licence before shipping it.
   *Stop if:* the device shares an IOMMU group with something Iskra needs, or cannot be reset. Then
   use USB Ethernet or a USB Wi-Fi adapter given to the driver VM.

### 6.2 Input, sound, camera
- [ ] Touchpad: AMD I2C controller, GPIO interrupts, ACPI methods, HID over I2C, then gestures in
      `iskra-comp` **[verify: bus, HID descriptor]**. Until then, a USB mouse.
- [ ] Keyboard hotkeys, lid, brightness keys (ACPI, possibly the ASUS WMI interface).
- [ ] Sound: identify the codec and whether the microphone uses AMD's ACP instead of HDA **[verify]**.
- [ ] Webcam: USB passthrough to the apps VM, with a visible indicator. Bluetooth: after P8.

### 6.3 Internal screen (who owns the display)

| Option | Needs | Risk |
|---|---|---|
| **A. Firmware framebuffer** (chosen first) | Nothing new | No vblank, brightness or external screens; **probably cannot survive suspend** |
| **B. Small native AMD display driver** (display engine only: modes, flips, vblank, backlight) | Cezanne display-engine work, firmware tables, careful testing | Large, but no 3D. Needed for suspend and tear-free frames |
| **C. Pass the iGPU to a Linux VM** | Everything in P5, plus reset and firmware image handling | A VM crash can take the only screen. Reset problems are reported on *other* AMD GPUs; nothing specific to Cezanne was found |

Build A, then run a time-boxed spike (one week) on B: read the current mode, flip a buffer and get a
vblank interrupt. **Stop B** if it cannot flip reliably within the spike, or a failed modeset needs
more than a power cycle. Then suspend, external displays, A5 and tear-free frames leave the plan,
and P8 becomes a "plugged in, no suspend" release. **Do not start C** unless there is a second way
to see the machine.

### 6.4 RTX 3050
**Unknown [verify]:** whether the panel and HDMI are wired to the iGPU or the NVIDIA GPU; the
IOMMU group (with its audio function); BAR sizes; reset; whether its VBIOS must come from ACPI;
whether full power-off (D3cold) works. Open NVIDIA kernel modules cover Turing and later, so
Ampere should be included **[inferred; GA107 not confirmed by name]**. Laptop passthrough reports
are mixed, and some end in driver error 43 **[reported]**. Nova boots NVIDIA's firmware but is not
ready for users **[reported]**.

**Control test first, before any Iskra work (2-5 days):** on Linux on this laptop, pass the GPU to a
Linux guest with KVM/VFIO and run a compute test, 20 guest restarts and one host suspend. If
mature KVM cannot do it, Iskra should not try: **skip P6**. If it can, keep its working
configuration and logs as the reference.

Then, in order: (1) compute only (`nvidia-smi`, a CUDA or Vulkan compute test); (2) 100 VM restarts
without a host reboot; (3) off-screen Vulkan; (4) frames copied through shared memory to
`iskra-comp`, measuring the added latency; (5) Chromium GPU rendering and video decoding; (6) power-off
when idle. Only one VM owns the GPU at a time, and switching restarts that VM's driver. Gaming
and anti-cheat are out of scope.

### 6.5 Power, heat and suspend
**Safety first:** before sustained load, check that temperatures are readable, that the firmware
still runs the fans, and that the CPU throttles or shuts down as it should. Never write to
undocumented embedded-controller registers.
1. [ ] Temperature, fan and battery readings (ACPI, EC).
2. [ ] Frequency control: CPPC if exposed **[verify]**, else ACPI P-states.
3. [ ] Deeper idle states (ACPI `_CST`/LPI), tickless idle, device runtime power (NVMe, USB, PCIe ASPM).
4. [ ] Find which sleep the firmware offers: S3 or s2idle **[verify]**. Then suspend and resume each
       driver, VMs included. Needs 6.3 option B and, for s2idle, AMD's platform controller (SMU/PMC).
5. [ ] RTX off when unused.

*Done when:* 200 suspend cycles in a row resume with screen, input, network, disk and VMs working.

## 7. Reliability

### 7.1 "As reliable as Linux", measurably
Iskra cannot match Linux's range of hardware or its decades of use. The goal is **this laptop**,
compared with the same tests on its Linux baseline:

| Test | To pass |
|---|---|
| Soak: build loop, containers, Chromium, network and disk traffic | 72 h, three times: no panic, hang or lost window; memory flat after warm-up |
| Cold boots | 500 of 500 |
| Power cuts (on an expendable SSD) | 200 cuts during writes: every `fsync`ed write present, filesystem check clean, boots |
| Update and rollback | 50 of 50 each way, including power cuts during an update |
| Suspend (if 6.3 B passes) | 200 of 200 |
| Fault injection: kill each driver, VM and shell part | Other work continues; the part restarts; no data loss |
| Memory pressure | A request fails or a chosen VM stops. **Never a kernel panic** |
| Daily use | 30 days as the main machine, with no data loss and no more forced reboots than Linux in its own 30 days |

### 7.2 Known defects: find the cause, not another workaround

| ID | Defect | Next step | Closed when |
|---|---|---|---|
| R-01 | Kernel panic "failed to allocate kernel heap" (seen once, during an abandoned event-loop fix) | Account for kernel memory by type; stress event queues; bound and merge events; make allocation fallible | Stress test fails requests without a panic |
| R-02 | Lost events: relibc's epoll is edge-only. `system/polling` rechecks every 50 ms | Reproduce in a small test; add level triggering in relibc or the kernel | Test passes 10 million wake-ups and the recheck is removed |
| R-03 | `write()` to `/scheme/shm` appears to shrink the object | Unit test for `ipcd`, then fix `grow_to` | Test passes |
| R-04 | Ctrl+C does not stop a running command | Trace the byte from orbterm through `ptyd` to the process group | `sleep`, `cargo` and a pipeline all stop |
| R-05 | Chromium's page stays blank (about 2 of 4 starts on the new desktop and 3 of 4 on the old one, network on; some judged by screenshot size); now only restarted | Also found: Redox loses a connection that is closed before it is accepted, so requests to show Chromium's window could be lost (seen once; now kept open). After both fixes, the starts checked painted, and closing and reopening worked once: too few to say more. On a blank run, sample the VMM's threads for the R-13 deadlock, and check the NAT writer, which drops the rest of its data if a write returns 0. Read the guest's logs; try network off, one vCPU, and a traced NAT | 200 starts without one, with the watchdog off |
| R-06 | 12 s before Linux's first line | Trace exits by reason and page faults during that time | Explained, and under 1 s |
| R-07 | Background Chromium was deployed untested (VM 9100) | Not safe as it is (see R-12 and R-13): off by default since 2026-11-30 (`/etc/iskra/prewarm` turns it on) until both are closed. Then automate: prewarm, open, close, reopen, blank, restart, login before ready | In the nightly tests; idle CPU and RAM recorded |
| R-12 | **VM 9100's desktop was replaced by the text login**; the greeter failed again and again | Why the compositor stopped there is **not proven**: its logs are gone. 1a07c61 fixes a crash seen elsewhere that ends in the same screen (a clock stepping back). Killing the compositor gives that screen too, and three bugs then kept the desktop away. Fixed: nothing restarted it; it always switched to VT 3, but a restart gets a new number; and Redox kept the dead `/scheme/orbital` name. The greeter also opens a new window now. If it happens again, read `/var/log/iskra/desktop.log` | Recovery passed once each for the compositor and `iskra-orbital`, in a scratch VM. PD's 50 runs and 8 h idle test pass |
| R-13 | About four cores busy with Chromium hidden | **Cause found on the live VM:** a deadlock in relibc, not the NAT. `fdcntl` took the file table's two locks in the opposite order to `dup` and others, and every later `close()` in the process spun without yielding (23 threads). Fixed by `system/relibc/filetable-lock-order.patch`; the order was checked in the built `iskra-vmm-linux`. The locks still spin without yielding | Stress test of `fdcntl` against `dup`, and the 8 h idle test with Chromium hidden, pass |
| R-08 | Passthrough data does not arrive (QEMU 8.2); hang on QEMU 11 | Run `dma-remap=on`; check the guest console target; log IOMMU events, which are never read today | Text arrives 100 of 100 times on both versions |
| R-09 | After the shell stopped, Alt+Tab could reach the old session behind the login screen | Fixed for logout and a shell crash: the greeter makes the compositor quit and `iskra-keep` starts a new session (one run each; Alt+Tab reached nothing). Processes that left the process group (a terminal's shell) are not killed; seen once: `ion` crashed on a guard page when its terminal closed. There is still no screen lock: it needs a trusted lock layer that takes all input | The lock exists, leftover processes end with the session, and the security test cannot reach them |
| R-10 | Privilege: the NAT and device emulation run as root; `iskra-vmmd`'s socket is open to every user; Chromium runs as root in its VM with `--no-sandbox` | Split the VMM (D6), per-user VM ownership, Chromium as a normal user with its sandbox on | Reviewed, and parsers fuzzed |
| R-11 | Chromium's Alpine packages are not pinned or updated | Pin a snapshot with hashes; monthly rebuild; urgent rebuild for serious Chromium fixes | Reproducible image and a release rule |

### 7.3 Automated gates (so nobody runs tests by hand)
- **Every change (target 15 min):** build, unit tests, boot, login, launcher, terminal, VM boot.
- **Nightly:** the same on SVM under emulation and VT-x nested, plus R-07, 50 boots, a 2 h soak,
  fuzzing (virtio, NAT, USB and ACPI parsers, filesystem images) and `iskra-bench`. A slowdown over 5%
  that repeats on three runs fails.
- **Weekly on the laptop:** boots, network, benchmarks, power. **Emulation and the Intel server
  cannot replace this: neither has real AMD timing, IOMMU or firmware.**
- **Each release:** section 7.1, with results published in `docs/`.
- Run the tests on a scratch VM, never VM 9100. Keep the last two known-good images. A failing
  gate blocks the merge, and only a written exception can override it.

### 7.4 Faster development

**Where the time goes [fact].** Twelve recent image builds, some of which failed early, took **24-199 s;
most took 40-80 s**. In the last one (66 s), the five measured Rust builds (compositor, shell, Orbital
shell, VMM, kernel) took about 35 s in total. It compiled 444 crates, because `./iskra build` deletes `recipes/iskra`, with its Cargo build
files, and the kernel's every time. No sccache, mold or lld was found on the build VM's `PATH`, and
there is no CI. **So build speed matters, but it is not the main delay.** Most time went to booting
VMs by hand (2-5 minutes each, with fixed waits), running them again to catch failures that only
happen sometimes, and testing one guess at a time. The savings below are estimates to check, not
measurements.

| # | Change | Why |
|---|---|---|
| 1 | **Automatic desktop test and deploy check** (PD): wait for events, not fixed times; save logs, screenshots, CPU and thread counts when it fails | Replaces manual rounds. A 30-minute check like PD's would have flagged the state seen on VM 9100 |
| 2 | **Keep build files:** copy only changed files (by content), keep Cargo target folders outside the recipe folder, and rebuild only what changed. Keep the kernel's per configuration, because configurations build it differently. Keep a clean build in the nightly run | Avoids compiling 444 crates. Estimate: a one-app rebuild in 10-20 s |
| 3 | **Update one program in a running scratch VM** (a small root-only update service over a private channel, scratch images only), then restart that service | No image build or boot for most app changes. Never on release images |
| 4 | **Run the desktop on Linux too:** a windowed back end for `iskra-comp`, and the shell against it or any layer-shell compositor; tests for window rules, parsing, NAT, devices and `painted()` as normal Linux tests | Most UI and logic work without a VM, with Linux's debuggers and profilers. Redox-only bugs still need a VM |
| 5 | **Better evidence:** `iskra-trace`, named threads, one log per service (kept after a crash), a `iskra doctor` report | Finds causes instead of testing guesses |
| 6 | **Fast starts for tests:** a clean copy-on-write disk for each run; saved, already-booted VMs only where they prove reliable (not with Linux VMs inside) | Saves part of each start |
| 7 | **Package Chromium's root image separately,** keyed by its inputs, and keep downloads in a cache | Its 270 MB image changes rarely. Measure its share first |
| 8 | **CI:** per-change checks on a Proxmox runner in its own VM, with **no secrets for outside pull requests** (the repository is public); nightly long tests. Limit parallel VMs by free memory: there was room for about two 4.6 GB test VMs | Failures show up the same day |
| 9 | Try sccache and a faster linker; more build cores only if 2 is not enough | Measure first: linking for Redox may need its own toolchain |
| 10 | **Parallel work in separate worktrees, each with its own build folder and scratch VM.** One owner per component, small changes, and one merge queue. Two AI agents in one tree would overwrite each other | More work at once, as long as tests catch mistakes |

**Build less:** no Docker port (4.1). Use Alpine and standard Podman or Docker, and existing crates
and protocols where their licences fit (check GPL code first, such as COSMIC's). Share one set of UI
parts across the shell. Use Linux in VMs before writing a native driver. Finish one phase at a
time, with a 1-3 day time limit on each investigation, then a written decision.

**Work loop:** Linux tests (seconds), then one program in a scratch VM (under 1 min), then the
automatic desktop test (under 5 min), then the deploy rule. **Faster never means skipping the deploy
rule.** Track each week: median time from change to result, failed deploys, tests that fail only
sometimes, and hours spent testing by hand.

**Order:** 1, 2 and 5's logs and thread names first (they also help fix R-12 and R-13), then 3, 4, 8, 10, then the
rest. Items 1 and 5 belong to PD and P1; the others are phase PX. Check
after 4 weeks that the time saved is worth it, and stop any that is not.

## 8. Phases, in order

A phase is done when its exit test passes. Phases in the same step can run at the same time if they
touch different components.

| Step | Phase | Outcome | Needs |
|---|---|---|---|
| 0 | **PD** (R-12, R-13 first) | Desktop that stays up, with the top bar | VM only |
| 0 | **P0**, items 1-3 | Which laptop devices can be passed through | Laptop access |
| 0 | PX | Faster development (7.4) | - |
| 1 | P1 | Debuggable, tested base | - |
| 1 | P4S | Apps isolated by default; R-10 closed | P1 (DMA part: P5) |
| 2 | **P4** | Dev VM with Docker; reliable, sandboxed Chromium (R-05, R-10) | P1 |
| 2 | **PA** | AI version 1 (4.5) | P4, P4S basics |
| - | **Developer preview (in a VM)** | Clone, build, run Compose, and review an AI fix | PD, P1, P4, P4S basics, PA |
| 3 | P0, the rest | Linux baseline, first boot on the laptop | Laptop access |
| 3 | **P5** | Driver VM: real passthrough, then Wi-Fi | P0, P1, 5.2 item 6. **Not the rest of P3** |
| 3 | P2 | Touchpad, sound, safe temperatures, USB Ethernet fallback | P0, P1 |
| 4 | **PI** | Installer preview (4.6), spare disk only | P4, P5 (or wired only) |
| 5 | P3 | Hypervisor within 10% of Linux | P1; P0 for real numbers |
| 5 | P2D | Omarchy-level experience (4.2) | P1 |
| 5 | P7 | Battery and suspend | P2; 6.3 B for suspend |
| 6 | P8 | Installable daily system | PD, P2, P2D, P4, P4S, PA, PI, P5 (or wired only), P7 for its promises |
| Optional | P6 | RTX 3050 | P5 and the Linux control test |
| Research | P9 | Native Rust on Redox | P1 |

**P6 can be dropped without delaying P8.** Later, and blocking nothing: extensions, voice, a Store and
more Rust apps, gaming, ARM64.

### PD: desktop ready (first)
**The desktop is not ready [fact].** On 2026-11-30 VM 9100 lost its desktop and kept four cores busy.
The CPU load (R-13) was a relibc deadlock, now fixed. Why the desktop stopped is not proven, but
what kept it from coming back is fixed (R-12). Neither has passed a long test yet.

**"Ready" means all of this, on the same image:**
- [ ] R-12 and R-13 are closed (7.2). Until then, Chromium does not start in the background.
- [ ] **It recovers by itself.** If the compositor, `iskra-orbital`, the greeter or the shell stops, it
      comes back within 5 s, with back-off and a saved log. After repeated failures it shows a
      recovery screen, not an endless retry. A failed session cannot be reached from the login screen
      (R-09).
- [ ] **The desktop gets CPU first.** Background VMs run at low priority with a CPU limit, and never use
      the last core. Idle, the demo VM uses under 10% of one core with no VMs and under 25% with
      Chromium hidden (targets).
- [ ] Login, log out, lock, restart and shut down work. So do the launcher, taskbar, quick settings,
      and moving, resizing, snapping, minimising and closing windows, with keyboard and mouse.
- [ ] Terminal (with R-04 fixed), Settings (its wallpaper, time and panel options take effect) and
      Viewer work. Chromium opens, closes, reopens, loads pages and never stays blank (R-05).
- [ ] The top bar (4.4), on both screen sizes below, with nothing shown twice.
- [ ] Notifications, a window overview, pinned apps, a shortcut list, error messages when an app
      fails to start, and a clipboard shared by Wayland and Orbital apps.
- [ ] Correct at 1280x800 and 1920x1080, and at 100% and 200% scale.
- [ ] The automated desktop test passes 50 times in a row and after an 8 h idle run: no crash, freeze or
      steady memory growth.
- [ ] The default build uses this desktop (`config/iskra.toml`), and Orbital remains as a recovery choice.

**Deploy rule for VM 9100:** start the exact image on a scratch VM, pass the automated desktop test
and 30 minutes idle, then switch. Check again after 30 minutes and **go back automatically** if the
login screen or shell is gone, or CPU use stays high. Keep the last two good disks.

**Order:** R-12 and R-13, recovery, CPU limits, log out and lock, Chromium, then the rest.

### P0: facts and first boot
1. [ ] **Back up the laptop** and restore a few files from the backup to prove it works. Unplug or leave
       alone the internal SSD. Record the firmware version; do not update it yet.
2. [ ] From a Linux live USB, run the commands in section 10. **The output contains serial
       numbers, MAC addresses and machine IDs. This repository is public: never commit raw output**;
       commit a cleaned summary as `docs/HARDWARE-VIVOBOOK.md`.
3. [ ] Control tests on Linux: KVM on this CPU, IOMMU groups, suspend type, RTX VFIO (6.4).
4. [ ] Install Linux on an external SSD and record the section 3 baseline.
5. [ ] Read Redox's contribution policy at the source and fix PATCHES.md to match.
6. [ ] Crash logs: show the panic as text plus QR codes, save logs to a partition on the USB
       stick, and keep a log in RAM across a warm reboot **[verify that firmware preserves it]**.
7. [ ] Boot the desktop image (`ISKRA_CONFIG=iskra-desktop`) from USB 10 times; check the SVM
       self-tests, NVMe detection (read-only), keyboard and USB, then run BusyBox in a VM.

**Exit:** hardware sheet done; baseline saved; 10 of 10 boots reach the login screen, or each failure
has a log and an owner; a Linux VM boots on real SVM.
**If it does not boot:** fix only boot blockers for up to one week. If it still fails, choose a
better-supported second laptop for daily use and keep this one for hypervisor tests.

### P1: a base that can be trusted
- [ ] `iskra-trace`, `iskra-bench`, symbolised crash dumps, and the section 7.3 gates in CI.
- [ ] Fix R-01 to R-04, R-06 and R-09. Automate R-07.
- [ ] Move to a new Redox version once, to learn what it costs.

**Exit:** 24 h soak in a VM; no known crash without a cause; gates block merges.

### P2: a usable laptop
- [ ] USB Ethernet (6.1), touchpad, sound, temperature and battery readings, frequency control,
      screen lock and log out, and the display spike (6.3).

**Exit:** an 8 h workday on wired network and mains power without a forced reboot, with
temperatures no higher than Linux's under the same load.

### P2D: the Omarchy-level experience
Section 4.2. Some desktop items listed in P8 are built here; P8 checks them. **Exit:** every row in
4.2 passes, except encryption and rollback, which P8 finishes.

### P3: a fast hypervisor
- [ ] Section 5.2 in order, then virtio (5.3) and huge pages (5.1).
- [ ] Chromium: sound, clipboard, downloads and file sharing with a
      permission prompt, and WebRTC over UDP.

**Exit:** B1 and B3 within 10% of Linux **on the laptop** and no regression on nested Intel; an
idle VM uses under 1% of one core. If still over 15% after the top three exit costs are fixed,
publish the profile and lower the target instead of adding unsafe shortcuts.

### P4: Rust and containers
- [ ] R-05 and R-10 closed, with Chromium's own sandbox on.
- [ ] Standard Podman or Docker with Compose, and the `docker` wrappers (4.1). *First step, 2026-12-01:
      Docker in its own VM with one container that Chromium can open ([DEV-VM.md](DEV-VM.md)); no Compose, no wrappers.*
- [ ] A pinned, reproducible dev VM image with a normal distribution, systemd, the container
      engine chosen in 4.1, rustup, mold or lld, sccache, rust-analyzer, and gdb/lldb.
      A separate data disk keeps projects and images when the system image is replaced.
- [ ] `iskra-dev`: create, start, stop, snapshot, back up and reset the VM. `iskra-dev shell` opens a
      terminal in it over vsock. Containers' ports appear on Iskra's `localhost` after approval,
      never on other interfaces by default.
- [ ] Editor: a Linux GUI editor first, its windows forwarded over Wayland (start with a virtio-gpu
      or vsock prototype), and Remote-SSH support. Later, a native editor with a remote
      rust-analyzer.
- [ ] Keys: SSH and Git signing go through an agent on Iskra that asks before each use. Private keys
      are never copied into the VM.
- [ ] Disk use and memory limits in Settings; a clear message when either runs low.
- [ ] Compatibility tests: clean and incremental builds, `cargo test`, debugger, hot reload,
      Compose with PostgreSQL and Redis, multi-stage and arm64 (emulated) image builds, a kind or k3s
      cluster, and building Iskra itself.

**Exit:** the whole list passes; B1, B2 and B4 reach 10% on the laptop; back up, reset and restore
loses no project; two weeks of real work (on the laptop if P2 is done).

### P4S: isolated apps
Section 4.3, in its order. **Exit:** every isolation test that does not need P5 passes for the
default apps, and the cost gate is met. DMA isolation is checked again after P5. **P8 cannot ship
without this exit.**

### PA: AI version 1
Section 4.5. **Exit:** its "done when" test passes, and one real bug is fixed from prompt to reviewed
diff with every action in the log.

### PI: installer preview
Section 4.6, on spare disks only. **Exit:** on a blank virtual disk and a spare real one: 20 installs
in a row reach the desktop, 20 installs cut off halfway can be started again, the wrong disk is
never touched, and it works without a network. Signed updates, encryption and rollback are P8's.

### P5: passthrough and the driver VM
- [ ] Driver VM image: the 4.7 kernel, a small userland, only the needed modules and firmware.
- [ ] **Check for a regression first.** On 2026-11-29 the passthrough test delivered its text to the
      host at 6426c3f; on 2026-11-30 newer code did not. The setups may have differed. Run the
      same test, QEMU and options on both before changing any code (R-08).
- [ ] Fix R-08. Then on real hardware: all IOMMU blocks and IVMD ranges, hand-over from firmware,
      alias devices, event log and faults, invalidation and cache coherence, whole IOMMU groups, ACS.
- [ ] Interrupt remapping, MSI/MSI-X, extended PCI configuration, 64-bit and large BARs, FLR and other
      resets, multi-function devices.
- [ ] **Fail closed:** refuse passthrough unless translation is confirmed on, and keep DMA blocked
      from the moment a driver lets go of a device. Test that the device cannot reach Iskra's memory.
- [ ] Start with an expendable USB controller or network card if its group allows, then Wi-Fi.
- [ ] VT-d, only if passthrough is wanted on the Intel server (extra work).

**Exit:** DMA isolation tests pass; 100 device hand-overs without a reboot; Wi-Fi survives 24 h,
100 access-point reconnects and driver-VM restarts.
**If not:** ship with wired network only.

### P6: RTX 3050
Section 6.4. **Exit:** B6 within 5%, 100 VM restarts without a host reboot, and no effect on the
7.1 tests when the GPU VM crashes. **Stop** if the Linux control test fails, or if restarts still
need a host reboot after two weeks of debugging. Then keep the GPU powered off if possible.

### P7: battery and suspend
Section 6.5. **Exit:** C3 is met, and 200 suspend cycles pass. If 6.3 B was stopped: hibernation is a
separate decision, and P8 says clearly "no suspend".

### P8: an installable system
- [ ] Installer that finds existing systems, defaults to an **external or empty** disk, shows exactly
      what will be erased, and refuses an internal disk unless the user confirms a tested backup.
- [ ] Signed A/B updates with automatic rollback after a failed boot, and a recovery image. Full-disk
      encryption with a recovery key. Secure Boot only with a documented key setup and a way back.
- [ ] Security: threat model, the R-10 and 4.3 reviews, update policy, and an outside review if possible.
- [ ] Desktop: notifications, window overview, pinned apps, settings that work, HiDPI and
      accessibility basics.

**Exit:** every test in 7.1 passes and the section 3 table is published, losses included. Only
then consider replacing Linux on the internal disk.

### P9: native Rust (research)
Rust and Cargo are **reported** to run on Redox. At our `REDOX_REV` there is a `dev/rust` recipe, and
the only config found with Rust is the CI one; **nobody has run it here**. Build a small crate, then
ripgrep, then Iskra. Record what fails (linker, proc macros, build scripts, file watching) and C1.
Continue only if it helps users: running Linux programs natively
is out of scope (4.1).

## 9. Biggest risks

| Risk | Signal | Response |
|---|---|---|
| Laptop does not boot or is unstable | P0 | Fix boot blockers only (one week), else a second machine |
| No usable network | P0/P2 | CDC adapter; last resort, a USB controller in a driver VM (needs P5) |
| SVM differs from emulation | P0 | Kernel tests for each feature; compare with KVM on the same laptop |
| RTX cannot be passed through | Linux control test | Drop P6; everything else continues |
| No native display driver | One-week spike | No suspend or tear-free frames; say so |
| Target missed | P3 profile | Publish the numbers; lower the target |
| Data loss | Any | Stop releases; external disk only; root cause first |
| Redox moves on, or will not take our code | Quarterly update | Fewer kernel changes, a fixed update budget, pin a tested version |
| Too much for one person | No phase exit reached in six weeks | Cut P6, then suspend, then Wi-Fi; never cut 7.1, backups or 4.3's defaults |

## 10. Information to collect from the laptop (P0)

From a Linux live USB. Nothing here writes to the internal disk; save the output to **another USB
stick**. Package names differ between distributions; a missing tool is fine, just note it.

```sh
OUT=/path/to/usb-stick/vivobook; mkdir -p "$OUT"; cd "$OUT"
uname -a > uname.txt; lscpu > lscpu.txt; free -h > memory.txt
lsblk -o NAME,SIZE,MODEL,TRAN > disks.txt
sudo dmidecode -t bios -t system -t baseboard > dmi.txt   # has serial numbers
sudo lspci -nnkvvv > lspci.txt; sudo lsusb -v > lsusb.txt 2>&1
sudo dmesg > dmesg.txt; cat /proc/bus/input/devices > input.txt
cat /sys/power/mem_sleep > sleep.txt
for g in /sys/kernel/iommu_groups/*; do for d in "$g"/devices/*; do
  echo "group ${g##*/}: $(lspci -nns "${d##*/}")"; done; done > iommu-groups.txt
for c in /sys/class/drm/card*-*; do echo "$c $(cat "$c/status") $(readlink -f "$c/device/device")"
  done > displays.txt                                     # which GPU drives the panel and HDMI
ls -l /sys/bus/i2c/devices > i2c.txt
grep -r . /sys/devices/system/cpu/cpu0/cpufreq /sys/devices/system/cpu/cpu0/cpuidle \
  > cpu-power.txt 2>/dev/null
sudo acpidump -o acpi.dat                                  # ACPI tables; do not publish
```

Plug in the USB Ethernet adapter and an HDMI screen **before** running it, and again without
them. The model is known (M3500QC), but its parts vary: reviews of this model name different Wi-Fi
cards, so the report is still needed.

| Question | Where the answer is |
|---|---|
| RAM, firmware version | `dmi.txt`, `memory.txt` |
| Wi-Fi chip, its IOMMU group and resets | `lspci.txt`, `iommu-groups.txt` |
| Does the USB adapter offer CDC-NCM or ECM? | `lsusb.txt` |
| Which GPU drives the panel and HDMI? | `displays.txt` (with HDMI plugged in) |
| RTX BARs, resets, group, audio function | `lspci.txt`, `iommu-groups.txt` |
| S3 or s2idle? | `sleep.txt` (`deep` means S3 is offered), `dmesg.txt` |
| Touchpad bus and audio codec | `input.txt`, `i2c.txt`, `dmesg.txt` |
| CPPC, idle states, AVIC | `cpu-power.txt`, `lscpu.txt` (then check AMD's revision guide) |

## 11. First ten tasks, in order

**Order set by the owner on 2026-11-30: the driver VM, then a usable desktop, then Linux apps.**

1. **Driver VM.** Done: it is small, starts at boot and repairs itself; so do the desktop and `iskra-vmmd`
   (DRIVER-VM.md); R-13 fixed, and what kept the desktop from coming back (R-12). Next: R-08 and DMA
   blocking on emulated AMD hardware, MSI/MSI-X, and one emulated network card with a link to Iskra. **At
   the same time, with the laptop:** backup with a restore test, section 10's report and the Linux
   passthrough tests (P0 items 1-3). They decide which real devices can work.
2. **Usable desktop (PD).** First the automatic desktop test and deploy rollback (7.4 item 1), with
   today's kill and freeze tests in it, and keeping build files (7.4 item 2). Then R-05, CPU limits
   for VMs, the screen lock, workspaces and an overview for the top bar (4.4), and the rest of PD. **Done:**
   the top bar (window title, clock and calendar, driver VM, network and sound), log out, and R-09's crash case. Then make this desktop the
   default build.
3. App isolation basics (4.3 items 5, 1 and 2), R-01, and R-10 (no root VM devices; Chromium's
   sandbox on).
4. **Linux apps without lag (VS Code and other Electron apps).** Measure first. The known limit is
   5.3's: every frame is copied whole and drawn in software. The copy now runs up to 60 times a
   second instead of 25: 50-51 fps while Chromium was being scrolled (one run, 1280x800), against 14-25 before. Input
   latency is not measured, and no Electron app has been tried. Next, try virtio-gpu 2D with
   damage and shared buffers, then one window per app. Set a latency target before starting.
   The dev VM (P4) uses the same path.
5. AI version 1 (4.5): the developer preview is then complete.

## 12. Sources for the [reported] items

- Omarchy: https://phoronix.com/news/omarchy-3.7-released, https://linuxiac.com/?p=208040,
  https://linuxjournal.com/content/omarchy-45-brings-floating-workspaces-native-apple-silicon-installation-and-more-flexible
- Opinions on Omarchy's security defaults: https://blog.dmcc.io/journal/omarchy-hardening/,
  https://community.frame.work/t/omarchy-is-not-a-secure-distribution-and-should-be-taken-off-the-linux-installation-options/77363

Search results, not read in full unless noted. Several pages refused automated access.

- KVM and bare metal build times: https://mail.openbenchmarking.org/result/1812203-PTS-VIRTUALI66&sro&export=html
- M3500 specification: https://www.asus.com/bt/laptops/for-home/vivobook/vivobook-pro-15-oled-m3500-amd-ryzen-5000-series/techspec/
- M3500 review (Wi-Fi): https://at-web1.www.anandtech.com/show/17277/the-asus-vivobook-pro-15-oled-review-for-the-creator-in-all-of-us/6
- MediaTek Wi-Fi on the related M6500: https://www.asus.com/supportonly/m6500rc/helpdesk_download/
- Laptop NVIDIA passthrough, error 43: https://wiki.archlinux.org/title/PCI_passthrough_via_OVMF/Troubleshooting
  and https://community.frame.work/t/framework-16-dynamic-nvidia-dgpu-passthrough-support-sanity-check/80456
- AMD GPU reset problems (other chips): https://forum.proxmox.com/threads/reset-bug-on-780m-igpu-amd-8845hs-pro.169251/
- NVIDIA kernel modules and architectures: https://download.nvidia.com/XFree86/Linux-x86_64/595.84/README/kernel_open.html
- Nova: https://www.phoronix.com/news/Nova-Driver-LPC-2026
- Redox's AI policy: https://phoronix.com/news/redox-os-march-2026 (HTTP 403 when opened)
- Rust on Redox: https://phoronix.com/news/redox-os-january-2026 (HTTP 403 when opened)
