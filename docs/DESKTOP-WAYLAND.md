# Wayland desktop (Smithay + iced)

Started 2026-11-30. Goal: a desktop that looks and feels like KDE Plasma 6 (DESIGN.md), with blur
behind windows, shadows and animations, which Orbital cannot do. `iskra-comp` (`apps/iskra-comp`)
is the compositor; the shell will be iced. It is a separate image until it can do everything the
Orbital desktop does:

```sh
ISKRA_FROM_SOURCE=1 ISKRA_CONFIG=iskra-wayland ./iskra build
```

## Decisions

- **Smithay with the pixman (CPU) renderer**, no EGL: Redox's Mesa is software-only, and building
  it means building LLVM. Clients use `wl_shm`. smallvil's handlers are the starting point (MIT,
  `apps/iskra-comp/LICENSE-smithay.txt`).
- **Redox's DRM interface, not virtio-gpu as such.** `virtio-gpud` is 2D only (no virgl), so it
  does not speed up effects. The same backend runs on `vesad`. There are no page flips, vblank or
  atomic modesetting: one dumb buffer plus `DIRTYFB` for the changed area, so tearing is possible.
  Input comes from `inputd`. Smithay's own DRM, libinput, udev and libseat backends do not fit.
- **iced, not Slint:** iced runs here (below); Slint's recipe is untested.

## Results (QEMU/KVM on the Proxmox host, i5-13500, 4 vCPUs)

1. **Wayland clients show and take input: yes**, each adding a layer (all but the first run in 2's
   direct mode):
   - `iskra-wl-test`, a bare wl_shm client, first nested in Orbital. Keys arrive without a click
     first; a relative mouse (usb-mouse) works as well as the tablet.
   - `softbuffer-wayland_winit` and `winit-wayland_window` (C libwayland, client-side decorations).
     This is the client that never appeared in xfwl4 (EXPERIMENTS.md). Super+PageUp maximises with
     the whole picture; restoring gives back a pixel-identical screen. Their key handling was not
     checked.
   - `iced-wayland_sctk-lazy`: iced drawn by tiny-skia on a **layer-shell** surface. Clicking a
     button, typing into a field and Enter work. Layer surfaces anchored to an edge, exclusive
     zones and popups (menus) are not tested.
   ![iced on layer-shell](media/wayland-iced-layer-shell.png)
2. **Without Orbital: yes**, on `-vga std` (vesad) and virtio-vga (virtio-gpud): picture, pointer,
   click and keys. ![Direct on the display](media/wayland-kms-virtio.png)
3. **CPU cost of effects** (`iskra-comp --bench`, random pixels, one thread, ranges over both runs):

| | 1280x800 | 1920x1080 |
|---|---|---|
| Copy the whole frame | 0.14–0.15 ms | 0.54–0.60 ms |
| Frost the panel (84% x 48 px) | 0.34–0.47 ms | 0.48–0.49 ms |
| Frost a 660x560 launcher | 2.6–2.9 ms | 2.3 ms |
| Frost the whole screen | 7.7–8.9 ms | 15–18 ms |
| Shadow of a 900x600 window | 0.74–0.75 ms | 0.74–0.75 ms |

A 60 Hz frame is 16.7 ms: the panel, popups and shadows fit; full-screen blur has to be cached
(wallpaper) or avoided. Compositor frames with the 480x300 test client took 0.10 ms to render
and 0.1 ms (vesad) or 0.7–0.8 ms (virtio-gpu) to present. Frames are scheduled from the previous
deadline, which gives a steady 60 fps on vesad (waiting 16 ms after each frame gave 49).

**Not measured:** effects inside real composited frames, full-screen window changes, real hardware
(the Vivobook), ARM64.

## Known problems

- **`write()` to `/scheme/shm` looks broken:** with a client that filled its buffer with `write()`,
  only the first 4096 bytes reached the compositor; with `mmap` all of it does. By reading the
  code, `ipcd`'s `MmapGuard::write` calls `grow_to(end)`, which also *shrinks* the object, and the
  next growth can leave existing mappings behind. Not traced or fixed. The softbuffer and winit clients show no damage, resized or not.
- The event loop polls every 16 ms, so it never idles at 0 wake-ups (DESIGN.md).
- First display only; no hotplug. The pointer is drawn in software.

- **Link flags:** the softbuffer and winit recipes set `RUSTFLAGS`, which makes cargo ignore the
  flags `DYNAMIC_INIT` sets and link statically. Iskra's copies (`overlay/recipes/wip/wayland/`)
  add to `REDOXER_RUSTFLAGS_KEY` instead. Worth reporting upstream.

## The desktop (2026-11-30)

`ISKRA_CONFIG=iskra-desktop` builds it on top of `iskra-hv-lite` (hypervisor and Chromium). It runs
on the Proxmox demo VM. `iskra-wayland` is the smaller image with toolkit test clients.

| Part | What |
|---|---|
| `iskra-comp` | Wallpaper, title bars, shadows, fade-and-rise when a window opens, real blur behind Iskra's panels (two passes, `output.rs`), move by title bar, double click to maximise. Super, Alt+Tab, Alt+F4, Super+Left/Right/PageUp/PageDown. Control socket (`control.rs`). |
| `iskra-desktop` | iced: panel with taskbar and clock, launcher with search, quick settings. Own MIT icons. |
| `iskra-orbital` | Serves `/scheme/orbital` and shows Orbital windows as Wayland ones, so the greeter, Settings, orbterm and the Chromium VM window run unchanged. |

![Launcher](media/desktop-plasma-launcher.png)
![Chromium](media/desktop-plasma-chromium.png)
![Quick settings](media/desktop-plasma-quick-settings.png)

- **Privileges:** the compositor, iskra-orbital and the greeter are root. The greeter starts
  iskra-desktop, and so every app, as the user, in the user's scheme namespace. The runtime
  directory is made anew, mode 0700, owned by `--uid`.
- **init has no quoting:** it splits at every space, so `--` separates iskra-comp's commands.
- **Transparency:** softbuffer always used `Xrgb8888`; `system/softbuffer/argb.patch` fixes it.
- **Locked versions:** iced needs the `cosmic-text` in `apps/iskra-desktop/Cargo.lock`, which
  `cargo install` ignores, so that recipe uses `cargo build`. `iskra-comp` still uses
  `cargo install`, and has no lock file: its crates.io versions can change between builds.
- **Panel freeze:** with the terminal open, starting Chromium stopped iced's event loop (a
  watchdog thread showed every counter stop, with all compositor requests answered). relibc's
  epoll reports only new events, while calloop expects level-triggered ones. `system/polling`
  (3.11.0, changed in `src/epoll.rs`) waits at most 50 ms on Redox and registers its sources
  again after a quiet wait. After it: 4 of 4 runs without a freeze, crash or kernel panic. The
  lost event itself was not traced; the exact deadlock is inferred from the code. Registering
  after *every* event (calloop's emulation) kept two threads busy and used about 500 MB, and one
  run with it ended in a kernel panic ("failed to allocate kernel heap", while an event queue
  grew; kernel event queues have no limit). The cause of that panic was not proven.

**Open problems**
- **Not ready (2026-11-30):** VM 9100 showed the text login about 20 minutes after it started, with
  about four cores busy; causes unknown. See [PLAN.md](PLAN.md), R-12, R-13 and phase PD.
- **Chromium often opens blank when its network works. This is not new:** 3 of 4 runs on the old
  Orbital image and 2 of 4 on this one ended with a small (blank-looking) screenshot; three of
  those five were opened and are blank. With no network, the old image worked 4 of 4 times.
  Suspect: the VMM's network path. Not traced.
- Ctrl+C clears the line at a prompt and Ctrl+D closes the terminal, but Ctrl+C did not stop
  `sleep 100`. Not traced.
- If iskra-desktop stops, the greeter returns but the old session's windows stay open, and
  Alt+Tab can reach them. There is no Log out or screen lock.
- The wallpaper and panel choices in Settings do not affect this desktop yet (the compositor
  uses the default wallpaper), and its window is mostly empty.
- Ctrl+C reaches COSMIC Terminal now (it used to type "c"), but still does not stop a command
  (PLAN.md R-04).
- COSMIC apps use Iskra's colours (`tools/cosmic-theme` makes `/usr/share/cosmic`) and get its
  shadow, but keep their own title bars; their folder icons are still teal.
- Fixed on 2026-12-01: restoring a minimised window ended the session (a `RefCell` borrowed twice
  in `focus_window`, since the first version).
- The panel's cards list windows but have no live previews.
- See-through windows (COSMIC apps: alpha in their theme's background) show the **blurred
  wallpaper**, made once at start (`effects::backdrop`), not the windows behind them. It is made
  from the wallpaper the compositor started with.
- Wallpaper: `tools/wallpaper/dusk.py` draws it (original, MIT), as 1920x1080.
- Settings still has the old black and blue colours. The login screen's Wi-Fi and battery icons
  are only drawn: they show no real state.
- iskra-orbital has no drag and drop, pointer grab or relative pointer; its clipboard is not
  shared with Wayland apps.
- The compositor's log showed 14–25 fps while Chromium ran. It counts only frames in which
  something changed, and iskra-vmm-linux copies the guest's screen 25 times a second, so this is
  mostly that window's rate, not the compositor's limit. The compositor still polls at 60 Hz. One
  display, no vblank.
- Not tested: real hardware, ARM64, sound, dragging windows or double-clicking title bars (only
  built), 1920x1080.

## Against LXQt

Measured on 2026-11-30 on the same kind of virtual machine (KVM, q35, 4 CPUs, 3 GB, standard VGA at
1280x800), logged in and idle. LXQt: Debian 13, lxqt-panel 2.1.4, xfwm4, Xorg, default packages. One
boot each. CPU is the whole VM as the host sees it, in % of one core (20 s samples). Iskra
**includes** the driver VM, which Debian has no need for.

| Idle | LXQt | Iskra | |
|---|---|---|---|
| RAM used, whole system (`free -m`) | 591 MB | 362 MB | **Iskra 39% less** |
| CPU, whole VM | 1.8-2.1% | 7.6-7.9% (10.5% before the driver VM could sleep) | **LXQt still wins** |

- The RAM figure is from just before the driver VM's last change. The two systems count memory in
  their own ways, and Debian starts services Iskra does not have (NetworkManager, PipeWire, ...).
- Iskra with background Chromium (off by default) used 22-28% of a core once settled, with peaks up
  to 94% in its first 12 minutes. It did not hang in 30 minutes, but it cannot be the default at that
  cost. Its VMM process also has about 300 MB of its own. The suspect is the 270 MB initramfs, which
  is read into memory whole; not confirmed.
- 2026-12-01: the compositor draws only on changes (a 50 ms fallback wait stays) and the shell
  waits for window changes. One run at **1920x1080** with Files and Terminal open, idle: 6% (2 x
  20 s). Not the same setup as the table. VM 9100 in use showed 15-17%, not explained.
- **Next for CPU:** find out what is left (processes explained less than half of the 10.5%),
  then have the compositor (60 Hz), the shell (60 ms) and iced (50 ms recheck, R-02) wait for
  events. **Target: under 2%, with the driver VM.**
- Apps while open (private memory): Files 57 MB, Text Editor 50 MB, Terminal 47 MB. LXQt's apps were
  not measured.

## GPU acceleration

Not started; the desktop does not need it at 1280x800. FreeBSD's drivers do not help: `drm-kmod` is
Linux's drivers on linuxkpi (its README), and FreeBSD's own virtio-gpu driver is 740 lines with no
3D commands. Options:
- **VMs: virgl.** The Proxmox host has an Intel GPU with a render node, and its QEMU has
  `virtio-vga-gl` (neither tried with Iskra). Needs 3D commands in `virtio-gpud`, the VIRTGPU
  ioctls, Mesa's virgl driver and an EGL path in the compositor. Whether virgl builds in Redox's
  Mesa fork is not checked.
- **The Vivobook:** virgl does not apply. Either pass the GPU to a Linux VM (the hypervisor needs
  MSI and large BARs first, docs/HYPERVISOR.md) or write a native driver.

## Next

- [x] An iced client with layer-shell, drawn by tiny-skia (2026-11-30).
- [x] Decorations, shadows, blur and opening animations in the compositor.
- [x] Panel, launcher and quick settings in iced (the greeter runs through iskra-orbital).
- [x] Terminal, Settings and the Chromium VM window, through iskra-orbital.
- [x] On VM 9100.
- [ ] The open problems above, Chromium's blank page first.
- [ ] Log out, screen lock, notifications, window overview, pinned apps, wallpaper setting.
- [ ] Make it the default image.
