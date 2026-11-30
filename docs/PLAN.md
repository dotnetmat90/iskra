# Plan: Iskra as a daily development machine on the Vivobook

Written 2026-11-30. Goal: develop in Rust, run containers and Chromium, and use the RTX 3050, on the
ASUS Vivobook Pro 15 OLED **M3500QC** (Ryzen 9 5900HX; model confirmed by the owner; older docs
call it "Vivobook 15X"), as reliably as Linux and faster where that is possible. **Product
bar: as good to use as Omarchy, with better app isolation (4.2, 4.3).**

How to read it: **[fact]** was seen in this repository, its logs or the Redox source at `REDOX_REV`.
**[reported]** comes from web search results that were not read in full. **[verify]** is an
assumption that Phase 0 must check. Numbers under "target" are goals, not measurements. Effort is in
focused engineer-weeks (ew), with low confidence. AI assistance shortens writing code; it does not
shorten hardware debugging, soak tests or suspend cycles.

## 1. The short version

1. **"Faster than Linux" can be true for some things, not all.** Chromium and ordinary Docker images
   contain Linux programs, so on Iskra they run on a Linux kernel inside a VM. A VM on the same CPU cannot be reliably faster
   than the same Linux without the VM. The target there is a **tie: within 5%**. Iskra can aim to
   **win** at boot, opening apps, idle memory, input latency and sandbox start (section 3).
2. **Iskra has never booted on real hardware [fact].** Its AMD code has only run in QEMU's emulation.
   The first laptop milestone is a boot, not a feature.
3. **The laptop has no network under Iskra [fact].** That blocks development before the GPU does.
4. **The RTX 3050 is the riskiest part, so nothing else depends on it.** It may turn out not to
   work, and section 9 says when to stop.
5. **Total: about 90-186 ew** (section 8), so roughly 2-4 years for one full-time engineer. A
   useful developer preview (PD, P0, P1, P2's network part and P4) comes much sooner.
   **PD, a desktop that stays up, comes first: today it does not (R-12).** Then app isolation (P4S).
6. **Keep Linux installed on the laptop until P8 is done.** Iskra runs from an external disk first.

## 2. Where things stand

### Works (in VMs) [fact]
Wayland desktop (Smithay, pixman, iced); Orbital apps through `iskra-orbital`; hypervisor on SVM and
VT-x with several vCPUs, virtio-net (NAT), virtio-blk, virtio-rng; Chromium in an Alpine VM.

### Gaps on this laptop

| Area | Today | Needed |
|---|---|---|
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
- plan **1 ew per quarter** for moving to a newer Redox, with the gates in section 7. This is on top
  of section 8;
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
| D2 | **Two VMs:** "apps" (Chromium) and "dev" (containers) | A web exploit must not reach source code or keys | RAM cannot hold both: pause or balloon one, do not merge them silently |
| D3 | **Source code lives on the dev VM's own ext4 disk,** on a raw partition. Iskra reaches it through a small file service (9p or virtio-fs). Git and builds stay in the VM | Small-file work across a shared folder is slow; a disk image on copy-on-write RedoxFS adds write amplification | Measurements (B1, B4) say otherwise |
| D4 | **Network first by USB Ethernet,** then Wi-Fi in a small Linux "net" VM | A generic USB class driver needs no passthrough. A native Wi-Fi driver (plus WPA and firmware) is far larger | Phase 0 shows a simpler route |
| D5 | **The firmware framebuffer shows the desktop; the RTX 3050 is an optional render and compute device** whose frames are copied back | A crash in a driver VM cannot blank the only screen | 6.3's gate passes |
| D6 | **Hypervisor fast paths go in the kernel; device emulation stays in an unprivileged process** | Speed without putting protocol parsers in the kernel. Today the NAT parses guest packets **as root** | - |
| D7 | **External SSD until P8.** Internal NVMe is read-only to Iskra until a tested, restorable backup exists | Filesystem and NVMe bugs can destroy data | Never skip it |

Memory budget, if the laptop has 16 GB **[verify]**: Iskra 1.5, apps VM 2.5-3, dev VM 8, net VM
0.25, about 3 GB spare. VMs give memory back (free page reporting) before anything is enlarged. A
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
test of at most 2 ew shows a clear gain over the VM. Running Linux programs without a VM is out of
scope.

### 4.2 As good to use as Omarchy

Omarchy is an opinionated Arch Linux with Hyprland **[reported]**. What makes it good is not its parts
but that it is **complete, consistent and keyboard-first from the first minute**. Reported releases
added Tmux integration, hibernation on new installs (3.4), a unified command-line tool (3.7) and
floating workspaces (4.5). P2D starts by installing the current version, writing down its real
first-hour workflow and shortcuts, and using that as the checklist; the list below is ours.

| Area | Iskra's bar | Done when |
|---|---|---|
| Install | Four questions, then a ready desktop (ROADMAP M3); encryption on | Median under 5 min on the target SSD, with no terminal use |
| First hour | Terminal, editor, browser, Git, containers and languages ready or one action away | 5 developers clone, build, run and commit a sample project in 30 min without help |
| Keyboard | Every window, app, setting and system action; one searchable shortcut list (Super+K); remappable | The checklist passes without a mouse |
| One menu | Super opens apps, files, settings, themes, install, update, power | Each action within 3 keystrokes of its name |
| Themes | One theme changes the shell, title bars, terminal, editor, wallpaper and login, live | Under 1 s, no restart, 5 finished themes (no look-alikes of other products' branding) |
| Windows | Fast workspaces, snapping, overview, scratchpad. **Optional tiling per workspace** is an open question: the ROADMAP says no tiling, but it is central to Omarchy | Decided by the owner; workspace switch p95 under 50 ms if chosen as a target in P0 |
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
- [ ] Screen: virtio-gpu 2D with damage instead of copying every frame at 25 Hz, shared buffers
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
2. **Wi-Fi in the net VM (P5).** The chip is unknown: reviews show different cards (Wi-Fi 5 or 6, one
   Intel) and MediaTek is listed for a *related* model **[reported]**. Phase 0 identifies it, its
   IOMMU group, its reset method and whether it needs MSI. The VM has only that device, WPA and one
   virtio link to Iskra. Credentials stay encrypted on Iskra and are handed over at connect time.
   Check the firmware's redistribution licence before shipping it.
   *Stop if:* the device shares an IOMMU group with something Iskra needs, or cannot be reset. Then
   use USB Ethernet or a USB Wi-Fi adapter given to the net VM.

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

Build A, then run a time-boxed spike (3 ew) on B: read the current mode, flip a buffer and get a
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
| R-05 | Chromium's page stays blank (about 2 of 4 starts on the new desktop and 3 of 4 on the old one, network on; some judged by screenshot size); now only restarted | Read the guest's logs from a blank run; try network off, one vCPU, and a traced NAT | 200 starts without one, with the watchdog off |
| R-06 | 12 s before Linux's first line | Trace exits by reason and page faults during that time | Explained, and under 1 s |
| R-07 | Background Chromium was deployed untested (VM 9100) | Not safe as it is (see R-12 and R-13): off by default until both are closed. Then automate: prewarm, open, close, reopen, blank, restart, login before ready | In the nightly tests; idle CPU and RAM recorded |
| R-12 | **VM 9100's desktop was replaced by the text login**; the greeter fails again and again | Check whether `iskra-comp` and `iskra-orbital` are alive and which screen is active; add a reason to the greeter's message; save service logs; reproduce on a scratch VM, with and without background Chromium | Cause known; PD's recovery and 8 h idle tests pass |
| R-13 | About four cores busy with Chromium hidden; `iskra-vmm-linux` has dozens of threads, many of them running for minutes | Name the threads; count NAT connections and threads; sample where they run. **First suspect, not confirmed:** the NAT's threads for each connection not ending or not blocking (`net.rs`). Replace them with one event loop and a fixed limit | Under 25% of one core when hidden; threads stay within a fixed limit over 8 h |
| R-08 | Passthrough data does not arrive (QEMU 8.2); hang on QEMU 11 | Run `dma-remap=on`; check the guest console target; log IOMMU events, which are never read today | Text arrives 100 of 100 times on both versions |
| R-09 | After the shell stops, Alt+Tab may reach the old session behind the login screen | Tie windows to a session; a trusted lock layer takes all input; end the session with the shell | Security test cannot reach them |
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

| # | Change | Why | Effort |
|---|---|---|---|
| 1 | **Automatic desktop test and deploy check** (PD): wait for events, not fixed times; save logs, screenshots, CPU and thread counts when it fails | Replaces manual rounds. A 30-minute check like PD's would have flagged the state seen on VM 9100 | 1-2 ew |
| 2 | **Keep build files:** copy only changed files (by content), keep Cargo target folders outside the recipe folder, and rebuild only what changed. Keep the kernel's per configuration, because configurations build it differently. Keep a clean build in the nightly run | Avoids compiling 444 crates. Estimate: a one-app rebuild in 10-20 s | 0.5-1 ew |
| 3 | **Update one program in a running scratch VM** (a small root-only update service over a private channel, scratch images only), then restart that service | No image build or boot for most app changes. Never on release images | 1 ew |
| 4 | **Run the desktop on Linux too:** a windowed back end for `iskra-comp`, and the shell against it or any layer-shell compositor; tests for window rules, parsing, NAT, devices and `painted()` as normal Linux tests | Most UI and logic work without a VM, with Linux's debuggers and profilers. Redox-only bugs still need a VM | 1-3 ew |
| 5 | **Better evidence:** `iskra-trace`, named threads, one log per service (kept after a crash), a `iskra doctor` report | Finds causes instead of testing guesses | in P1 |
| 6 | **Fast starts for tests:** a clean copy-on-write disk for each run; saved, already-booted VMs only where they prove reliable (not with Linux VMs inside) | Saves part of each start | 0.5 ew |
| 7 | **Package Chromium's root image separately,** keyed by its inputs, and keep downloads in a cache | Its 270 MB image changes rarely. Measure its share first | 0.5 ew |
| 8 | **CI:** per-change checks on a Proxmox runner in its own VM, with **no secrets for outside pull requests** (the repository is public); nightly long tests. Limit parallel VMs by free memory: there was room for about two 4.6 GB test VMs | Failures show up the same day | 1 ew |
| 9 | Try sccache and a faster linker; more build cores only if 2 is not enough | Measure first: linking for Redox may need its own toolchain | 0.5 ew |
| 10 | **Parallel work in separate worktrees, each with its own build folder and scratch VM.** One owner per component, small changes, and one merge queue. Two AI agents in one tree would overwrite each other | More work at once, as long as tests catch mistakes | 0.5 ew |

**Build less:** no Docker port (4.1). Use Alpine and standard Podman or Docker, and existing crates
and protocols where their licences fit (check GPL code first, such as COSMIC's). Share one set of UI
parts across the shell. Use Linux in VMs before writing a native driver. Finish one phase at a
time, with a 1-3 day time limit on each investigation, then a written decision.

**Work loop:** Linux tests (seconds), then one program in a scratch VM (under 1 min), then the
automatic desktop test (under 5 min), then the deploy rule. **Faster never means skipping the deploy
rule.** Track each week: median time from change to result, failed deploys, tests that fail only
sometimes, and hours spent testing by hand.

**Order:** 1, 2 and 5's logs and thread names first (they also help fix R-12 and R-13), then 3, 4, 8, 10, then the
rest. Items 1 and 5 are counted in PD and P1; the others add about 5-8 ew, recorded as phase PX. Check
after 4 weeks that the time saved is worth it, and stop any that is not.

## 8. Phases

| Phase | Outcome | Needs | Effort (ew) |
|---|---|---|---|
| PX | Faster development (7.4), alongside PD and P1 | - | 5-8 |
| P0 | Facts, Linux baseline, first boot | Laptop access | 1-3 |
| PD | **Desktop ready (first)** | - (VM only) | 2-5 |
| P1 | Debuggable, tested base | - (laptop part: P0) | 4-8 |
| P2 | Usable laptop: network, touchpad, safe temperatures | P0, P1 | 8-16 |
| P3 | Hypervisor within 10% of Linux | P1; P0 for real numbers | 8-16 |
| P4 | Rust and standard containers every day | P1; better with P3 | 6-10 |
| P5 | Real passthrough, Wi-Fi VM | P0, P1, P3's interrupt work | 10-20 |
| P6 | RTX 3050 (optional) | P5 and the Linux control test | 12-30 |
| P7 | Battery and suspend | P2; 6.3 B for suspend | 12-30 |
| P8 | Installable daily system | PD, P2, P2D, P4, P4S, P5 (or a wired-only release), P7 for the battery and suspend promises | 8-12 |
| P2D | Omarchy-level experience (4.2) | P1 | 6-12 |
| P4S | Each app isolated by default (4.3) | P1; IOMMU part needs P5 | 8-16 |
| **Total** | | | **90-186** |
| P9 | Native Rust on Redox (research, not in the total) | P1 | open |

P4 can start on the Proxmox VM during P2. **P6 can be dropped without delaying P8.**

### PD: desktop ready (first)
**The desktop is not ready [fact].** On 2026-11-30, about 20 minutes after it started, VM 9100
showed the text login and used about four CPU cores, with nobody on the console. It had shown the
login screen after it started. `iskra-greeter` kept logging "greeter failed; retrying", and
`iskra-vmm-linux` had dozens of threads, many of them busy (R-12, R-13). Checking stopped there, so
**neither cause is known**.

**"Ready" means all of this, on the same image:**
- [ ] R-12 and R-13 are fixed with a known cause. Until then, the demo image does not start
      Chromium in the background (`/etc/iskra/no-prewarm`). That avoids the suspected load but is
      not a fix, and nobody has shown yet that it brings the desktop back.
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
**If it does not boot:** fix only boot blockers for up to 3 ew. If it still fails, choose a
better-supported second laptop for daily use and keep this one for hypervisor tests.

### P1: a base that can be trusted
- [ ] `iskra-trace`, `iskra-bench`, symbolised crash dumps, and the section 7.3 gates in CI.
- [ ] Fix R-01 to R-04, R-06 and R-09. Find the cause of R-05 and automate R-07.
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
- [ ] R-05 and R-10 closed. Chromium: sandbox on, sound, clipboard, downloads and file sharing with a
      permission prompt, and WebRTC over UDP.

**Exit:** B1 and B3 within 10% of Linux **on the laptop** and no regression on nested Intel; an
idle VM uses under 1% of one core. If still over 15% after the top three exit costs are fixed,
publish the profile and lower the target instead of adding unsafe shortcuts.

### P4: Rust and containers
- [ ] Standard Podman or Docker with Compose, and the `docker` wrappers (4.1).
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

### P5: passthrough and the Wi-Fi VM
- [ ] Fix R-08. Then on real hardware: all IOMMU blocks and IVMD ranges, hand-over from firmware,
      alias devices, event log and faults, invalidation and cache coherence, whole IOMMU groups, ACS.
- [ ] Interrupt remapping, MSI/MSI-X, extended PCI configuration, 64-bit and large BARs, FLR and other
      resets, multi-function devices.
- [ ] **Fail closed:** refuse passthrough unless translation is confirmed on, and keep DMA blocked
      from the moment a driver lets go of a device. Test that the device cannot reach Iskra's memory.
- [ ] Start with an expendable USB controller or network card if its group allows, then Wi-Fi.
- [ ] VT-d, only if passthrough is wanted on the Intel server (extra: 4-8 ew).

**Exit:** DMA isolation tests pass; 100 device hand-overs without a reboot; Wi-Fi survives 24 h,
100 access-point reconnects and net-VM restarts.
**If not:** ship with wired network only.

### P6: RTX 3050
Section 6.4. **Exit:** B6 within 5%, 100 VM restarts without a host reboot, and no effect on the
7.1 tests when the GPU VM crashes. **Stop** if the Linux control test fails, or if restarts still
need a host reboot after 6 ew of debugging. Then keep the GPU powered off if possible.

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
| Laptop does not boot or is unstable | P0 | Fix boot blockers only (3 ew), else a second machine |
| No usable network | P0/P2 | CDC adapter; last resort, a USB controller in a net VM (needs P5) |
| SVM differs from emulation | P0 | Kernel tests for each feature; compare with KVM on the same laptop |
| RTX cannot be passed through | Linux control test | Drop P6; everything else continues |
| No native display driver | 3 ew spike | No suspend or tear-free frames; say so |
| Target missed | P3 profile | Publish the numbers; lower the target |
| Data loss | Any | Stop releases; external disk only; root cause first |
| Redox moves on, or will not take our code | Quarterly update | Fewer kernel changes, a fixed update budget, pin a tested version |
| Too much for one person | Phase over its range by 50% | Cut P6, then suspend, then Wi-Fi; never cut 7.1, backups or 4.3's defaults |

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

1. R-12 and R-13: save per-service logs and name the threads, find both causes, and fix them. Keep
   background Chromium off until then.
2. The automatic desktop test, and the deploy rule with automatic rollback (PD, 7.4 item 1).
3. Keep build files between builds (7.4 item 2).
4. Desktop recovery, CPU limits for VMs, log out and lock (R-09).
5. R-05: the cause of Chromium's blank page.
6. App isolation basics (4.3 items 5, 1 and 2): the control socket and layer-shell for the shell
   only, then private app launch. First demo: **an AI agent that can work on one project but cannot
   read `~/.ssh` or other projects** (item 7).
7. R-01: kernel memory accounting and bounded event queues.
8. The rest of PD's list, then make this desktop the default build.
9. The dev VM with standard Podman or Docker (P4) on Proxmox.
10. Laptop, when its owner is ready: backup with a restore test, section 10's report, the Linux
    baseline and control tests, and the first boot. Then the USB Ethernet driver.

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
