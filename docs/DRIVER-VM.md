# The driver VM

A very small Linux that will run Linux's hardware drivers for Iskra (PLAN.md 4.7). **It starts
with Iskra and is kept running. It does not control any real device yet.**

## What is in it

| File (`/usr/share/iskra-vmm/drivers/`) | Size | What |
|---|---|---|
| `vmlinuz` | 2.3 MiB | Linux 6.18.65 from `tinyconfig` plus `core.config` (was 6.6 MB from the default configuration) |
| `initramfs.img` | 0.6 MiB | Static BusyBox and `init` |
| `net.img` | 25.5 MiB | 86 modules (network, xHCI, nftables and what they need) and 110 firmware files. **On disk only:** nothing loads it on Iskra yet. It is meant to be added after `initramfs.img` when a network device is passed through |

64 MiB of RAM, 40 of them free; one vCPU; no screen, no network, no disk. Sources are in
`apps/iskra-vmm/linux/drivers/`. `./iskra build` builds it once and keeps it in `.drivers/` until an input
changes. The kernel, BusyBox and linux-firmware (20261124) are pinned by checksum.
`drivers.config` lists modern hardware by hand: 307 module files, not every driver in Linux.
Bluetooth, sound and camera modules are compiled but are in no image, because Iskra has no link
for them.

## It repairs itself

- `iskra-vmmd` starts it without waiting for the desktop (`driver_vm.rs`). `/etc/iskra/no-driver-vm` turns it
  off.
- The guest prints a heartbeat every 5 s. With none for 30 s (120 s while it starts), it is
  killed. Whenever it stops, it starts again after 1 s, then 2, 4, ... up to 60 s, with no limit on the
  number of times. After 5 good minutes the delay starts from 1 s again.
- `iskra-keep` does the same for `iskra-vmmd` and for the desktop, and first kills what the old process
  left in its process group. Nothing restarts `iskra-keep` itself.
- Logs: `/var/log/iskra/{driver-vm,iskra-vmmd,desktop}.log`, with the previous one in `.old`. Sending `status` to
  `/tmp/iskra-vmmd.sock` answers with its state and restart count, which the desktop's top bar shows.
- **Before any device is passed through:** show that the kernel blocks its DMA when its VM goes
  away. Otherwise a restart could let it write into memory that now belongs to something else.
  Until then this service never passes one.

## Tested on 2026-11-30

| Where | Result |
|---|---|
| Plain QEMU/KVM, 64 MiB, no devices | First heartbeat 0.01 s after Linux starts |
| Plain QEMU/KVM, 128 MiB, with `net.img` | `e1000e`, `igb` and `xhci_hcd` attached; 13 modules, 54 MiB free. USB Ethernet (`usb-net`) was found, but `cdc_subset` and `cdc_ether` logged errors and no network interface was checked. No traffic was sent |
| **Iskra's hypervisor** (nested VT-x, scratch VM) | Starts at boot, up after 12 s (PLAN.md R-06: most of it is before Linux's first line). Back after `kill -9`, after being frozen with `SIGSTOP`, and after `iskra-vmmd` was killed |
| Idle CPU, all of Iskra with this VM | 8.3% of one core in the scratch VM, 11% on VM 9100 at the login screen (one sample each) |

Not tested: AMD, real hardware, passthrough, or a long run. The unit tests in `driver_vm.rs` pass
(on Linux). VM 9100 (Intel, no VT-d) can run and repair the VM, but cannot give it devices.

## ASUS Vivobook Pro 15 OLED M3500QC

**The Wi-Fi chip is unknown until the owner runs PLAN.md section 10.** Having a driver does not mean a
device works in Iskra: it must also be safe to isolate, and Iskra needs a link to it. The
isolation column is unknown for every PCI device until that report.

| Device | Driver | Firmware | Link to Iskra | Can be isolated |
|---|---|---|---|---|
| Wi-Fi, if MediaTek MT7921/7922 | `mt7921e`, in `net.img` | included | none | unknown |
| Wi-Fi, if Intel AX200/AX210 | `iwlwifi` + `iwlmvm`, in `net.img` | included | none | unknown |
| Wi-Fi, if Realtek 8822CE/8852AE/8852BE | `rtw88`, `rtw89`, in `net.img` | included | none | unknown |
| USB Ethernet (RTL8153, CDC-NCM) | `r8152`, `cdc_ncm`, in `net.img` | included for RTL8153 | none | only with a whole USB controller |
| Bluetooth | `btusb`, compiled only | not included | none | needs USB forwarding or a whole controller |
| Speakers and headphones (HDA) | `snd_hda_intel` + Realtek codec, compiled only | not checked | none | unknown |
| Microphone, if on AMD's ACP | `snd_soc_amd_*`, compiled only | not checked | none | may need ACPI tables the VM does not have |
| Camera | `uvcvideo`, compiled only | not expected | none | needs USB forwarding or a whole controller |
| Touchpad (I2C) | a native Iskra driver is needed | - | - | no: it needs ACPI and GPIO |
| Screen, keyboard, internal SSD, power | Iskra's own | - | - | no: Iskra needs them |
| RTX 3050 | not in this kernel (PLAN.md 6.4) | - | - | unknown |

Wi-Fi also needs `wpa_supplicant` and `regulatory.db` (neither is included), and credentials handed
over by Iskra.

## Next

1. Laptop: section 10's report and the Linux passthrough tests (P0). They decide which rows can work.
2. R-08: compare 6426c3f with main on emulated AMD hardware. Prove that DMA stops when the VM does.
3. MSI/MSI-X, then load `net.img` for one emulated network card.
4. The link: the VM routes its card to Iskra over virtio. Today's NAT only carries a guest's traffic
   out through Iskra; using a guest as Iskra's own network connection is new work.
5. Wi-Fi: `wpa_supplicant`, `regulatory.db` and the network menu. Then one device type at a time.
