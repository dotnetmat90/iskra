# Iskra on Apple silicon with UTM (ARM64)

**ARM64 is paused: x86_64 only for now (PLAN.md).** These steps are kept for later.

An ARM64 guest runs under Apple's hypervisor at near-native speed (an x86_64 guest is emulated).

## Build

```bash
system/kernel/prepare.sh            # the patched kernel (0001-0009) at recipes/core/kernel/source
ISKRA_ARCH=aarch64 ISKRA_CONFIG=iskra-arm64 ./iskra build
qemu-img convert -O qcow2 .redox/build/aarch64/iskra-arm64/harddrive.img iskra-arm64.qcow2
```

Orbital and the Iskra shell must link the patched relibc: if a build cooked them before relibc,
delete `.redox/recipes/gui/orbital/target/aarch64-unknown-redox` and build again.

## UTM virtual machine

New VM, Virtualize, Other/Linux (or `make new virtual machine` from AppleScript), then in its settings:

| Setting | Value | Why |
|---|---|---|
| Architecture / machine | ARM64, `virt` | |
| Hypervisor | on (Apple HVF) | the point of ARM64 |
| CPU cores | 4 | works since the GIC enable/disable fix (kernel patch 0009) |
| Memory | 4 GB | |
| UEFI boot | on | |
| Drive | NVMe, the qcow2 above | |
| Display | `virtio-gpu-pci` | UTM's firmware gives no framebuffer for `ramfb` |
| Input | USB support **disabled** | UTM's USB 3.0 puts tablet and keyboard on an NEC xHCI; the QEMU arguments below add a `qemu-xhci` with them instead |
| Network | `virtio-net-pci`, shared | |
| QEMU arguments | `-machine acpi=off -device qemu-xhci,id=ixk -device usb-kbd,bus=ixk.0 -device qemu-xhci,id=ixt -device usb-tablet,bus=ixt.0` | devicetree PCI interrupts (not ACPI); keyboard and tablet each on their own controller, so each gets its own `xhcid` (one `xhcid` serves requests on a single thread, and one device's stuck request left the other dead about 1 boot in 13; 30 of 30 boots fine with two) |
| Serial | pseudo-TTY | boot log; `/dev/ttysN` on the Mac |

Iskra boots to the greeter in under a minute. Log in as `user` (empty password, press Enter):
the desktop with the floating panel opens. The USB keyboard attaches about 20 s into boot.

Known problems (2026-11-29):
- One `xhcid` serving several USB devices can stall: a control transfer that never completes
  blocks its only request thread (hence one controller per device above).
- Files (cosmic-files) does not open a window when started from the panel.
- About 1 pipeline in 10 a program in it aborts right after start (`ls | head`): a fresh process
  sometimes sees wrong memory contents (missing aux vector entry, zero static data), also with one
  vCPU. Likely in the kernel around fork/exec; not found yet.
- Dynamically linked programs from the package server crash on ARM64 (`background` of orbutils;
  thread-local storage of libc.so). Iskra builds the apps it ships statically.
- `xhcid` polls every 2 ms (upstream disabled its interrupts), which costs CPU; the boot splash is
  off on ARM64.

## Same thing in QEMU (Linux host, for debugging)

```bash
qemu-system-aarch64 -machine virt,acpi=off -cpu max -smp 1 -m 2048 \
  -drive if=pflash,format=raw,readonly=on,file=/usr/share/AAVMF/AAVMF_CODE.fd \
  -drive if=pflash,format=raw,file=vars.fd \
  -device virtio-net-pci,netdev=n0 -netdev user,id=n0 -device virtio-gpu-pci \
  -device qemu-xhci,id=xk -device usb-kbd,bus=xk.0 -device qemu-xhci,id=xt -device usb-tablet,bus=xt.0 \
  -drive file=harddrive.img,format=raw,if=none,id=d0,snapshot=on -device nvme,drive=d0,serial=ISKRA \
  -serial stdio -monitor unix:/tmp/mon,server,nowait
```

`screendump x.ppm` in the monitor shows the screen; `xp /1wx 0x08000104` reads the GIC's enable bits.
