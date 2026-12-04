# Changes to upstream Redox

Iskra builds on the Redox build system at the commit in `REDOX_REV`. Everything Iskra changes in
upstream code is listed here, with the reason.

## Upstream files replaced (`overlay/`, copied over `.redox/` by `./iskra build`)

| File | Change | Why |
|---|---|---|
| `recipes/gui/orbdata/recipe.toml` | After copying upstream's data, copy `branding/share/` over `/usr/share/` if that folder exists | Iskra wallpaper, start-button icon and Orbital colours. Config `[[files]]` entries can only hold text, and a second package shipping the same paths would conflict. |
| `recipes/core/base/recipe.toml` | `rev` pinned to 6cf80970 (the commit of the prebuilt package) and `patches = ["../../iskra/base/fbbootlogd-splash.patch", "../../iskra/base/legacy-intx.patch"]` | Boot splash from the start of userspace (DESIGN.md); `config/iskra.toml` builds base from source. |
| `recipes/gui/orbital/recipe.toml` | `rev` pinned to 56620bba (the commit of the prebuilt package) and `patches` = `hide-pointer-at-start.patch`, `window-list.patch` (`system/orbital/`) | No pointer during the boot splash; the panel's window list. `config/iskra-base.toml` builds orbital from source. |

## Patches to Redox components (`system/`)

| Project | Change | Why |
|---|---|---|
| Redox kernel @ 8d5f7753 (`system/kernel/`, applied by `prepare.sh`) | `src/arch/x86_shared/svm.rs`: AMD SVM self-tests at boot and the `Vm` object; `src/scheme/sys/vmm.rs` + `sys/mod.rs`: `/scheme/sys/vmm` for userspace VMMs; interrupt injection, long mode, AMD-Vi IOMMU and PCI passthrough; patch 0012 `src/arch/x86_shared/vmx.rs`: the Intel VT-x back end (EPT), chosen per CPU in `vmm.rs`; patch 0013 `xstate.rs`: guest XSAVE/AVX state and XCR0 for both back ends. Behind feature `iskra_svm_selftest` | Hypervisor (HYPERVISOR.md). Built by `config/iskra-hv.toml`, `iskra-hv-lite.toml`. |
| `recipes/core/relibc/recipe.toml` | `rev` pinned to fa338783 (the commit of the prebuilt package) and `patches = [thread-dtors-reentrant, fork-heap-lock, socket-no-shared-buffer]` (in `system/relibc/`) | Built from source on ARM64 (`config/iskra-arm64.toml`). |
| Redox kernel patch 0009 (`system/kernel/patches/`) | `dtb/mod.rs`: interrupts decoded with the inherited `interrupt-parent`; `gic.rs`: write-1 ISENABLER/ICENABLER; `dtb/irqchip.rs`, `scheme/irq.rs`: holder-counted shared IRQs, userspace IRQs masked and EOId at once, unmasked when every active holder ACKed | ARM64 under QEMU/UTM `virt`. All upstreamable. |
| Redox base @ 6cf80970 (`system/base/legacy-intx.patch`) | `pcid`: `InterruptVector::is_legacy`, `share_legacy`; `nvmed`: ACK legacy INTx (was `false /* FIXME */`); `virtio-core`: legacy INTx with ISR read when there is no MSI-X; `virtio-gpud`: does not hold the config IRQ on INTx; `xhcid`: ACKs interrupts that were not its own | ARM64 has no MSI-X in Redox yet. Upstreamable. |
| `recipes/core/redoxfs/recipe.toml` | `rev` pinned to 43f04bef (the commit of the prebuilt package) and `patches = ["../../iskra/redoxfs/ring-deadline-absolute.patch"]` | Built from source on every config (`config/iskra-base.toml`). |
| Redox redoxfs @ 43f04bef (`system/redoxfs/ring-deadline-absolute.patch`) | `src/disk/ring.rs`: the disk ring's futex deadline is now + 20 s on CLOCK_MONOTONIC, not 20 s since boot | The kernel stores a futex timeout as an absolute wake time; after 20 s of uptime every disk wait failed with EIO, so logins failed and the greeter looped. Upstreamable. |
| Redox base @ 6cf80970 (`system/base/virtio-net-oversize.patch`) | `virtio-netd`: drop a received frame larger than the caller's buffer instead of panicking | Seen under UTM's shared network (1507-byte frame, 1500-byte buffer); took the network down. Upstreamable. |
| Redox base @ 6cf80970 (`system/base/xhcid-event-ring-match.patch`) | `xhcid`: a transfer event only completes a waiting transfer on the same ring | A control transfer that wrapped its ring matched every other device's events and stole them ("Lost event TRB"): USB mouse/tablet sometimes dead, keyboard late. Upstreamable. |
| Redox base @ 6cf80970 (`system/base/usbhidd-sleep.patch`) | `usbhidd`: sleep between report reads (125 Hz) instead of spinning on `yield_now()` | UTM's USB tablet answers every read at once, so the spin kept a core busy and the desktop too slow to take clicks or Enter. Upstreamable. |
| Redox relibc @ fa338783 (`system/relibc/fork-heap-lock.patch`) | `fork()` holds the heap lock across the fork; `redox-rt` `fork_inner` names grant fds without allocating | A child forked while another thread was in malloc hung before exec (seen in `xhcid`: the tablet's driver never started). Upstreamable. |
| Redox relibc @ fa338783 (`system/relibc/socket-no-shared-buffer.patch`) | Redox `sendmsg`/`recvmsg` use a fresh buffer instead of a per-thread `RefCell` | `send()` from a signal handler (cosmic-term's SIGCHLD) hit "RefCell already borrowed" and aborted the terminal. Upstreamable. |
| `recipes/cosmic/cosmic-term/recipe.toml` | `rev` pinned to fec18d4 (the commit Redox ships its binary from) | Newer master needs compio/rustix APIs Redox lacks. |
| `recipes/core/uutils`, `recipes/cosmic/cosmic-{term,files,edit}` | Built from source and linked statically (no `DYNAMIC_INIT`) | Rust programs link relibc statically, so prebuilt ones keep relibc's bugs; and dynamically linked ones crash on ARM64 (libc.so's thread-locals are garbage on new threads; programs started together sometimes abort). |
| Redox relibc @ fa338783 (`system/relibc/thread-dtors-reentrant.patch`) | `src/cxa.rs`: thread destructors run with the list unborrowed, and registration never allocates while it is borrowed | "RefCell already borrowed" killed Orbital, rm and mkdir on ARM64. Upstreamable. |
| Redox relibc @ fa338783 (`system/relibc/filetable-lock-order.patch`) | `redox-rt` `fdcntl` takes the file table locks in the same order as everything else (`inner`, then `fd`), and releases `fd` before taking `inner` again | Two threads deadlocked, and every later `close()` in the process spun forever. Seen on VM 9100 on 2026-11-30 by sampling its CPUs: 23 threads of `iskra-vmm-linux` kept all 4 cores busy (PLAN.md R-13). Not yet stress-tested. |
| Redox base @ 6cf80970 (`system/base/fbbootlogd-splash.patch`) | `console-draw`: `V2DisplayMap::draw_raw` for direct framebuffer drawing; `fbbootlogd`: draws Iskra's spark on black instead of the boot log, keeps the log in memory and shows it on Esc; the animation stops after 60 s | Iskra boot splash. Upstream's fbbootlogd already suggests a quiet-mode splash; a configurable version could go upstream. |
| Orbital @ 56620bba (`system/orbital/hide-pointer-at-start.patch`) | Starts with no pointer; a window hiding or showing the pointer takes effect at once when the pointer is over it (upstream waits for the next mouse event) | Clean boot splash and greeter fade-in. The second part is an upstream bug fix worth sending. |
| Orbital @ 56620bba (`system/orbital/window-list.patch`) | `dup(window, "windows")` returns the app windows (id, focused-last, hidden, title; Normal z-order only, the asking window left out); a window may write `W,F,<id>` (focus and show), `W,H,<id>` (hide), `W,C,<id>` (ask to close) for another window | The panel's taskbar: running apps, click to focus or minimise, close from the menu. A general version (a window-list protocol for docks) could go upstream. |
| `recipes/wip/wayland/softbuffer-wayland`, `recipes/wip/wayland/winit-wayland` | `-lffi` is added to `REDOXER_RUSTFLAGS_KEY` instead of `RUSTFLAGS` | Setting `RUSTFLAGS` made cargo ignore `DYNAMIC_INIT`'s flags, so they linked statically and failed. Test clients in `config/iskra-wayland.toml` (DESKTOP-WAYLAND.md). Upstreamable. |
| softbuffer @ 204aaff (`system/softbuffer/argb.patch`, built by `recipes/iskra-desktop`) | Wayland buffers are `Argb8888`, not `Xrgb8888` | iced's transparent surfaces were opaque. |
| polling 3.11.0 (`system/polling/`, a copy with its licences) | On Redox, `wait_deadline` waits at most 50 ms and, after a quiet wait, registers level-triggered sources again | relibc's epoll only reports new events; iced's event loop stopped (DESKTOP-WAYLAND.md). The real fix is level triggering in relibc. |

Editing a patch does not make the cookbook rebuild that package: delete
`.redox/recipes/<core|gui>/<name>/source` and `target` first.

Earlier experiments (XFCE, xfwl4 and their smithay, winit and xfconf patches) are described in
EXPERIMENTS.md; their code is in the archived repository `dotnetmat90/iskra-os`.
