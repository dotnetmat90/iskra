# Graphics drivers: AMD, NVIDIA, Intel (x86_64 edition)

`apps/iskra-hw` reads the GPUs' PCI IDs and chooses the drivers. It runs at three points: the
installer calls `iskra-hw apply`; at every boot `iskra-hw.service` runs `iskra-hw boot`, which
applies the drivers only when the GPUs have changed; and the **Drivers** window (`iskra-hw` with no
arguments) lets the user choose. The ARM edition (UTM, virtio-gpu) needs none of this.

| GPU | Kernel | Userspace (all in the image) | Notes |
|---|---|---|---|
| AMD (GCN and newer) | amdgpu | Mesa: radeonsi (GL), RADV (`vulkan-radeon`), VA-API (built into `mesa`) | `linux-firmware-amdgpu`, `-radeon`. Since Linux 6.19, amdgpu also drives GCN 1/2. |
| Intel | i915 / xe | Mesa: iris, ANV (`vulkan-intel`), `intel-media-driver` (VA-API, Broadwell and newer) | `linux-firmware-intel`. Before Broadwell, VA-API would need `libva-intel-driver` (not installed). |
| NVIDIA Turing and newer (GTX 16xx, RTX 20xx–50xx; device ID ≥ 0x1e00) | `nvidia-open` (default) or nouveau | `nvidia-utils`, or Mesa NVK (`vulkan-nouveau`) | NVIDIA's driver adds the kernel parameters `nvidia_drm.modeset=1` and `nvidia_drm.fbdev=1`, early KMS (nvidia modules in the initramfs, no `kms` hook, so nouveau can't take the GPU first), and enables `nvidia-suspend`, `-hibernate` and `-resume`. |
| NVIDIA before Turing (Kepler, Maxwell, Pascal, Volta) | nouveau | NVK / Mesa | Arch's NVIDIA driver no longer supports these cards. The legacy `nvidia-580xx` is in the AUR and is not offered. Pascal and older run slowly on nouveau because it can't reclock them. |

- **Why NVIDIA's driver is cached, not installed.** It blacklists nouveau, which would break every
  PC with an older NVIDIA card. The x86_64 image therefore downloads `nvidia-open` and
  `nvidia-utils` (about 350 MB), built for the image's kernel, into `/var/lib/iskra-hw/pkg`.
  `iskra-hw` installs them from there with no network. If the user has run `pacman -Syu` since,
  the cached packages no longer match and pacman downloads the current ones.
- **First boot of the raw image on a PC.** `iskra-hw boot` notices that the GPUs are new,
  installs NVIDIA's driver if the PC has a Turing-or-newer card, and reboots once. The live
  medium (`iskra.live`) never changes drivers.
- **cosmic-comp and NVIDIA.** cosmic-comp needs GBM (NVIDIA 495+), explicit sync
  (`linux-drm-syncobj`, 555+) and modesetting. Arch currently ships 620.x, and `iskra-hw detect`
  reports `version_ok` when the loaded driver is 560 or newer.
- **Hybrid laptops (PRIME).** cosmic-comp runs the desktop on the boot-VGA GPU, which is the
  integrated one. `iskra-hw run-dgpu CMD` runs an app on the discrete GPU:
  - with NVIDIA's driver, it sets `__NV_PRIME_RENDER_OFFLOAD=1`, `__GLX_VENDOR_LIBRARY_NAME=nvidia`,
    `__VK_LAYER_NV_optimus=NVIDIA_only` and the NVIDIA EGL vendor file;
  - with Mesa (nouveau/NVK or AMD), it sets `DRI_PRIME=1`.

  The taskbar's right-click menu shows "Run on discrete GPU" whenever `/run/iskra-hw/dgpu` exists.
- **The session.** `iskra-session` sends COSMIC apps to OpenGL (`WGPU_BACKEND=gl`) unless a GPU
  driver with Vulkan (amdgpu, i915, xe, nouveau, nvidia_drm) is loaded. The image now ships every
  Vulkan driver, so checking which driver files are installed no longer works.

## For AI agents (iskra-agent)

- `gpu_info`: same output as `iskra-hw detect`.
- `gpu_driver nvidia=proprietary|open`: same as `pkexec iskra-hw apply --nvidia ...`. Ask the user
  first, then offer to reboot when the result says `"reboot": true`.
- `launch_app name=... dgpu=true`: starts the app on the discrete GPU.

## CLI

```
iskra-hw detect                       # JSON: GPUs, driver in use, NVIDIA choice/recommendation
iskra-hw plan [--nvidia proprietary|open]
sudo iskra-hw apply [--nvidia proprietary|open]
iskra-hw run-dgpu glxgears
iskra-hw plan --pci 8086:a7a0,10de:28e0   # pretend: any GPUs, for testing
```

The selection logic is unit-tested against real PCI IDs from every NVIDIA generation, plus AMD,
Intel and hybrid laptops: `cargo test --lib` in `apps/iskra-hw`.

## What was tested here (no real GPU available)

- Unit tests (passing), which check package selection, kernel parameters, the initramfs drop-in and fingerprints.
- The x86_64 image was built and booted in QEMU (TCG, q35, OVMF, std VGA, 2 GB). The boot path:
  1. The image ships a generic initramfs (973 modules, no `autodetect` or `kms`). On first boot,
     `iskra-hw.service` sees new GPUs and builds one that fits the machine (19 modules, 15 MB),
     then the desktop starts (`greetd` waits for it). No units fail.
  2. `iskra-hw apply --pci 10de:2684` (a pretended RTX 4090):
     - installs nvidia-open and nvidia-utils 620.85.02 offline from `/var/lib/iskra-hw/pkg`;
     - enables the suspend services;
     - adds `nvidia_drm.modeset=1 nvidia_drm.fbdev=1`;
     - writes the early-KMS initramfs.
     On the next boot the nvidia module loads from the initramfs ("No NVIDIA GPU found"), and
     `iskra-hw.service` sees the real GPU again: it removes the driver, the parameters and the
     initramfs config, and rebuilds the initramfs.
  3. The GUI path: Settings → Drivers → **Open Drivers** opens the iskra-hw window
     (`ISKRA_HW_PCI=10de:2684` pretends the card). After choosing the NVIDIA driver and
     **Apply**, cosmic-osd (the polkit agent) shows "Authentication Required" for
     `iskra-hw apply --nvidia proprietary`. With the password entered, it installs the
     same way as step 2. Choosing the open driver and applying removes it again.
- Seen only in the emulator:
  - Under TCG the ESP's device took longer than systemd's 90 s default, so the test boots used
    `systemd.default_device_timeout_sec=900`.
  - An apply took about 4 minutes under TCG; expect well under a minute on a PC.
  - Clicks sent by `iskra-agent pointer_click` sometimes needed a second click on the
    Apply button (hover first).

## Checklist for real PCs

Boot the x86_64 image (or install it), then go through the checklist on each PC. Report the output
of `iskra-hw detect` and `journalctl -b -u iskra-hw` whenever something fails.

**Every PC**
1. `iskra-hw detect`: every GPU appears with the right vendor and name, and `driver` is filled in.
2. `journalctl -b -u iskra-hw` shows no error. The first boot either does nothing (AMD/Intel)
   or installs the driver and reboots once (NVIDIA Turing and newer). It never loops.
3. The desktop appears at the panel's native resolution. Open the Drivers window from the start menu.
4. `vulkaninfo --summary` (from `vulkan-tools`) lists the real GPU, not just llvmpipe.
5. Play a 4K H.264/HEVC video in Chromium. `chrome://gpu` should show "Video Decode: Hardware
   accelerated". You can also run `vainfo` from `libva-utils`.
6. Suspend, then resume: the screen comes back and apps survive. Then reboot twice.

**AMD** (e.g. RX 6000/7000/9000, Ryzen APU)
7. `lsmod | grep amdgpu`. In `vulkaninfo`, the driver is RADV.
8. On an older card (R9 290, RX 480), `driver` is `amdgpu`.

**NVIDIA Turing and newer** (GTX 1650, RTX 2060–5090)
9. After the one automatic reboot: `nvidia-smi` works, and `cat /proc/cmdline` contains
   `nvidia_drm.modeset=1 nvidia_drm.fbdev=1`.
10. Text TTY (Ctrl+Alt+F2 if bound) and the boot splash still display, which shows fbdev works.
11. Suspend and resume (step 6). `systemctl is-enabled nvidia-suspend nvidia-resume` should show both enabled.
12. In Drivers, choose "Open-source driver", apply and restart. `lsmod | grep nouveau` should
    show it, and `vulkaninfo` should list NVK. Switch back to NVIDIA's driver and check that it works again.
13. Check for flicker or stutter when moving windows, because of explicit sync. Note the
    `nvidia-smi` driver version if you see any.

**NVIDIA before Turing** (GTX 1080, GTX 970)
14. Drivers shows NVIDIA's driver as "Not available", and nouveau is in use. Check that the
    desktop works, even if it is slower.

**Hybrid laptop** (Intel or AMD iGPU + NVIDIA)
15. `ls /run/iskra-hw/dgpu` exists. The desktop runs on the iGPU: `nvidia-smi` shows no
    cosmic-comp process.
16. Right-click a pinned app and choose "Run on discrete GPU". `nvidia-smi` should now list the
    app. With nouveau, run `DRI_PRIME=1 glxinfo -B` and check that it names the NVIDIA GPU.
17. External monitor on the HDMI/USB-C port, which is often wired to the dGPU.
18. Battery: when idle, `cat /sys/bus/pci/devices/0000:01:00.0/power/runtime_status` should
    say `suspended`.

**Intel** (UHD 620, Iris Xe, Arc)
19. In `vulkaninfo`, the driver is ANV. `vainfo` should show the iHD driver.
