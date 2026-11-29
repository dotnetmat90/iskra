# Linux apps on Iskra: Chromium in a Linux VM

Iskra runs Linux programs the way it will run Linux drivers: in a Linux virtual machine on its
own hypervisor (`/scheme/sys/vmm`, ROADMAP.md Phase 3), shown in a window on the Iskra desktop.
The first one is Chromium.

![Chromium in a Linux VM on the Iskra desktop](media/chromium-typed.png)

Video (boot, login screen, the VM window opening, typing and clicking in Chromium; 2x speed):
[media/iskra-chromium-demo.mp4](media/iskra-chromium-demo.mp4).

Tested (2026-11-29): Intel VT-x under nested KVM on Proxmox (i5-13500), as a Proxmox VM and from
a live image on an emulated USB stick; AMD SVM under QEMU's emulated EPYC
([screenshot](media/amd-svm-emulated-chromium.png)). Not yet on real AMD hardware.

## Run it

As root on Iskra (serial console, or any root shell):

```
iskra-vmm-linux --chromium                                  # the start page
iskra-vmm-linux --chromium iskra.url=https://example.com    # another page (needs a guest NIC, below)
```

or build `ISKRA_CONFIG=iskra-hv-demo`, which starts it at boot (docs/PROXMOX.md). It needs a CPU
with VT-x or AMD SVM and nested paging (EPT / NPT), and about 2.5 GB of free RAM. Close the
"Linux VM" window to stop the VM.

## How it fits together

```
Iskra desktop (Orbital)                                   Linux guest (Alpine, 2 GiB, 1 vCPU)
┌──────────────────────────────┐                          ┌─────────────────────────────────┐
│ window "Linux VM" 1024x768   │ ◀── framebuffer copy ──  │ simpledrm -> Xorg (modesetting) │
│ keys, pointer, buttons, wheel│ ──▶ i8042 keyboard ────▶ │ atkbd                           │
│                              │ ──▶ VMware abs. mouse ─▶ │ psmouse/vmmouse -> libinput     │
│ iskra-vmm-linux (userspace)  │     serial console ◀──▶  │ root shell on ttyS0             │
│   PIC x2, PIT, CMOS clock,   │                          │ Chromium --start-fullscreen     │
│   8250 UART, i8042, backdoor │                          └─────────────────────────────────┘
└──────────────┬───────────────┘
               │ /scheme/sys/vmm: guest memory, registers, run, inject
┌──────────────▼───────────────┐
│ Iskra kernel: svm.rs (AMD) or vmx.rs (Intel), nested paging / EPT                          │
└──────────────────────────────┘
```

- **Guest:** Alpine's `linux-virt` kernel (pinned by checksum) and an initramfs built by
  `apps/iskra-vmm/linux/chromium/build-root.sh`: Alpine userland, eudev, Xorg, Chromium, DejaVu
  fonts, about 270 MiB compressed, unpacked into RAM. `init` starts udev, Xorg on the framebuffer
  and Chromium full screen, and keeps a root shell on the serial console.
- **Display:** a linear framebuffer above guest RAM, described to Linux in the boot parameters;
  the VMM copies it into the window ten times a second.
- **Input:** the VMM emulates an i8042 controller (keyboard on IRQ 1, mouse on IRQ 12 behind a
  second 8259) and VMware's absolute-pointer backdoor, which Linux's `vmmouse` driver uses when it
  sees a hypervisor it knows (the VMM reports KVM's CPUID signature, with no KVM features).
  Orbital's scancodes are PS/2 set 1, so keys pass straight through; pointer positions are
  absolute, so a click lands where it was made.
- **Clock:** the CMOS registers return the host's UTC time.

## Limits (next steps)

- **No network yet.** Linux has no NIC: virtio-net (or an e1000) emulated by the VMM, with a NAT
  to Iskra's network stack, is next. On AMD a host NIC can be passed through (`--pass`, needs a
  device Iskra itself does not drive); Intel needs VT-d first.
- **One vCPU, no local APIC.** Chromium runs, but page loads are single-core.
- **Software rendering.** Chromium draws with the CPU (`--disable-gpu`); a virtio-gpu device or
  GPU passthrough is later work.
- **Root only.** `/scheme/sys/vmm` is root only and the desktop's Terminal cannot `sudo` yet, so
  the desktop user cannot start a VM; the demo image starts it from init.
- **Fixed 1024x768**, full frames ten times a second; no dirty tracking.
- **Keyboard:** fast bursts were dropped before the key queue was enlarged; typing is reliable
  now. US layout only (the guest's Xorg default).
