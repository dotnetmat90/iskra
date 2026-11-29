# Iskra on a USB stick (real hardware)

A live image boots from a USB stick on a UEFI PC: the bootloader copies the whole image into RAM,
so nothing is written to the computer's disks. With the demo image Iskra starts Chromium in a
Linux VM at boot (docs/LINUX-VM.md).

**Status (2026-11-29):** the live image was tested in QEMU as a USB stick (xHCI, UEFI, KVM, Intel
VT-x): it boots to the Iskra desktop with Chromium. **Not yet tried on real hardware.** On an AMD
laptop Iskra's AMD SVM back end runs; it ran the same Chromium VM under QEMU's emulated EPYC
([screenshot](media/amd-svm-emulated-chromium.png)), but the first boot on a Ryzen is its first
real-hardware test.

## 1. Build the image

In the build VM (docs/PROXMOX.md, section 1):

```bash
cd ~/iskra
ISKRA_FROM_SOURCE=1 ISKRA_CONFIG=iskra-hv-demo ./iskra build   # or without ISKRA_FROM_SOURCE
ISKRA_CONFIG=iskra-hv-demo ./iskra live
# -> .redox/build/x86_64/iskra-hv-demo/redox-live.iso (about 1.3 GB)
```

`iskra-hv-lite` instead of `iskra-hv-demo` gives the same system without the VM at boot.

## 2. Write it to a USB stick (2 GB or more; everything on it is erased)

- **Linux:** `lsblk` to find the stick (say `/dev/sdb`), then
  `sudo dd if=redox-live.iso of=/dev/sdb bs=4M conv=fsync status=progress`
- **macOS:** `diskutil list` (say `/dev/disk4`), `diskutil unmountDisk /dev/disk4`, then
  `sudo dd if=redox-live.iso of=/dev/rdisk4 bs=4m`
- **Windows:** balenaEtcher, or Rufus in **DD image** mode (not ISO mode).

## 3. Boot it: ASUS Vivobook 15X (Ryzen 9 5900HX, RTX 3050)

1. Power on while pressing **F2** for the firmware setup:
   - **Advanced > SVM Mode: Enabled** (AMD-V; Iskra's hypervisor needs it; often on already).
   - **Security > Secure Boot: Disabled** (Redox's bootloader is not signed).
   - Save and exit (F10).
2. Power on while pressing **Esc** for the boot menu and pick the USB stick (the UEFI entry).
3. Redox's bootloader shows a resolution list: pick one with the arrow keys (the panel's native
   1920x1080 works; a smaller one is faster), **Enter**. Copying the image into RAM takes a moment.
4. Iskra's login screen comes up; about 20 s later the **Linux VM** window with Chromium. Type:
   keys go straight to the page's text field, no mouse needed. The window covers the login card;
   to log in, drag it down by its title bar (USB mouse), click **Password**, Enter (user `user`,
   empty password). The VM keeps running.

What to expect on this laptop (from what Redox supports; check each on the first boot):

| Part | Expected |
|---|---|
| Screen | UEFI framebuffer (GOP) of the AMD graphics; no GPU acceleration. The RTX 3050 is unused. |
| Keyboard | Built-in keyboard (PS/2 controller): should work. A USB keyboard works too. |
| Touchpad | I2C HID: **no Redox driver**. Plug in a **USB mouse**. |
| Wi-Fi | **No driver**: no network. (The Chromium VM has no network yet anyway.) |
| NVMe SSD | Driven by Redox, but the live system does not use it. |
| RAM | 16 GB: the live image takes 1.3 GB, the Linux VM 2 GB. |
| Hypervisor | AMD SVM with nested paging: `iskra-svm: ... PASS` lines in the kernel log. |

If something fails, a photo of the screen is the log; Redox prints the kernel log on screen until
the desktop starts. The VM needs root: the demo image starts it from init; by hand it is
`iskra-vmm-linux --chromium` in a root shell (the desktop's Terminal cannot `sudo` yet).
