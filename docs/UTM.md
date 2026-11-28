# Iskra on Apple silicon with UTM (ARM64)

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
| CPU cores | 1 | device interrupts were lost with 4 (open) |
| Memory | 4 GB | |
| UEFI boot | on | |
| Drive | NVMe, the qcow2 above | |
| Display | `virtio-gpu-pci` | UTM's firmware gives no framebuffer for `ramfb` |
| Input | USB 3.0 | USB tablet (absolute pointer) and keyboard |
| Network | `virtio-net-pci`, shared | |
| QEMU arguments | `-machine acpi=off` | Redox routes PCI interrupts from the devicetree, not ACPI |
| Serial | pseudo-TTY | boot log; `/dev/ttysN` on the Mac |

Iskra boots to the greeter in under a minute. Log in as `user` (empty password, press Enter):
the desktop with the floating panel opens.

## Same thing in QEMU (Linux host, for debugging)

```bash
qemu-system-aarch64 -machine virt,acpi=off -cpu max -smp 1 -m 2048 \
  -drive if=pflash,format=raw,readonly=on,file=/usr/share/AAVMF/AAVMF_CODE.fd \
  -drive if=pflash,format=raw,file=vars.fd \
  -device virtio-net-pci,netdev=n0 -netdev user,id=n0 -device virtio-gpu-pci \
  -device qemu-xhci -device usb-tablet -device usb-kbd \
  -drive file=harddrive.img,format=raw,if=none,id=d0,snapshot=on -device nvme,drive=d0,serial=ISKRA \
  -serial stdio -monitor unix:/tmp/mon,server,nowait
```

`screendump x.ppm` in the monitor shows the screen; `xp /1wx 0x08000104` reads the GIC's enable bits.
