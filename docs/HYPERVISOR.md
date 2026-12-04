# Iskra's hypervisor, feature by feature (compared with FreeBSD bhyve)

Iskra's hypervisor is the kernel's `/scheme/sys/vmm` (AMD SVM: `svm.rs`, Intel VT-x: `vmx.rs`,
guest FPU/AVX state: `xstate.rs`; kernel patches 0001-0014) plus userspace VMMs in
`apps/iskra-vmm` (`iskra-vmm-linux` is the full one). bhyve (FreeBSD's `vmm.ko` + `bhyve(8)`) is
the reference: same split, same license family, and its sources are the model for several parts.

Status as of 2026-11-29. "Tested" means run end to end; the hardware it ran on is named.

## CPU virtualization

| Feature | bhyve | Iskra | Notes |
|---|---|---|---|
| AMD SVM with nested paging (NPT) | yes | **yes** | tested under QEMU's emulated EPYC (TCG); not yet on real AMD hardware |
| Intel VT-x with EPT, unrestricted guests | yes | **yes** | tested under nested KVM (i5-13500, Proxmox) |
| 64-bit, 32-bit and real-mode guests | yes | **yes** | test guests `iskra-vmm-hello/-timer/-long`, Linux 6.18 |
| Guest x87/SSE/AVX/AVX2 state, XCR0 (XSAVE) | yes | **yes** | x87, SSE, AVX; no AVX-512, no XSAVES/XSAVEC (patch 0013) |
| CPUID policy | yes | yes (userspace) | host CPUID filtered by the VMM; KVM signature without features |
| MSR handling | yes | yes | VMCB/VMCS-held MSRs in the kernel, the rest answered by the VMM |
| Interrupt injection, interrupt windows, re-injection | yes | **yes** | both back ends |
| Multiple vCPUs (SMP) | yes (up to 256) | **yes** (up to 16) | `/scheme/sys/vmm/vcpu/<VMID>` (patch 0014), a thread per vCPU, kicks by IPI; Linux 6.18 boots 2-3 vCPUs and runs Chromium (tested under nested KVM) |
| Local APIC, x2APIC | yes (in kernel) | **yes, in the VMM** | x2APIC through MSR exits (`apic.rs`): priorities, EOI, IPIs (physical and cluster), INIT/SIPI, TSC-deadline/one-shot/periodic timer; MP table for `acpi=off` guests |
| IOAPIC | yes | **no** | device interrupts stay on the 8259s and vCPU 0 |
| MSI / MSI-X | yes | no | needs the APIC |
| VPID / ASID tagging, VMRESUME fast path | yes | partial | SVM uses ASID 1 with flushes; VT-x does VMCLEAR + VMLAUNCH every run |
| TSC offsetting, invariant TSC | yes | partial | guest sees the host TSC (offset 0) |
| HLT / PAUSE exits, idle | yes | yes (HLT) | idle guests sleep in the VMM until the next timer tick; headless guests without network or devices get a one-shot APIC timer and are polled every 50 ms instead of every 1 ms |
| Memory: demand-populated guest RAM | yes | yes | 4 KiB pages; no huge pages, no ballooning |
| Instruction emulation for MMIO | yes | **no** | MMIO exits reach the VMM undecoded; devices use port I/O instead |
| Suspend / resume, snapshots, live migration | yes (experimental) | no | |
| GDB stub | yes | no | |

## Devices (userspace)

| Device | bhyve | Iskra (`iskra-vmm-linux`) | Notes |
|---|---|---|---|
| Serial console (8250/16550) | yes | **yes** | in and out, with interrupts |
| 8259 PIC pair, 8254 PIT, CMOS RTC | yes | **yes** | RTC returns the host's UTC time |
| PS/2 keyboard and mouse (i8042) | yes | **yes** | from the VM window; plus VMware's absolute pointer (vmmouse) |
| Framebuffer | yes (VNC, `fbuf`) | **yes** | simple linear framebuffer shown in an Iskra window, up to 60 fps |
| virtio-net | yes | **yes** | legacy virtio-PCI; user-mode NAT (TCP + DNS) through Iskra's sockets |
| Network back ends: tap, netmap, slirp | yes | NAT only | no bridging to Iskra's NIC yet; no UDP besides DNS, no ICMP |
| virtio-blk | yes | **yes** | file-backed (`--disk`) |
| virtio-rnd | yes | **yes** | from `/scheme/rand` |
| virtio-console, virtio-9p, virtio-input, virtio-scsi | yes | no | |
| AHCI, NVMe, e1000, xHCI, HDA audio, TPM | yes | no | |
| PCI host bridge, config mechanism #1, BAR sizing | yes | **yes** | |
| PCI passthrough | yes (VT-d and AMD-Vi) | **AMD-Vi only** | tested under QEMU's emulated AMD IOMMU; Intel VT-d not written |
| ACPI tables, MP table | yes | no | Linux boots with `acpi=off nolapic` |
| Firmware: UEFI (EDK2), bhyveload | yes | Linux boot protocol only | bzImage + initramfs |

## What runs today

Linux 6.18 (Alpine) with Xorg and Chromium: the "Chromium" app on the Iskra desktop
(docs/LINUX-VM.md) browses real HTTPS sites through virtio-net, keeps its profile on a virtio-blk
disk, and uses AVX2. Tested under nested KVM on Intel and under emulated AMD SVM (QEMU's EPYC).

## Next, in order

1. **SMP hardening:** fixed: a vCPU went to sleep on HLT while an injected interrupt was still
   queued (Linux's `sti; hlt` exits inside STI's shadow), which stalled IPIs. Open: on Proxmox,
   opening Chromium a second time after closing it shows a blank window, and the guest's network
   can then be offline; a fresh boot works. Then: the APIC in the kernel instead of MSR exits to the
   VMM; an IOAPIC and MSI to spread device interrupts.
2. **VT-x fast path:** keep the VMCS loaded per CPU and VMRESUME, VPID; measure exits first.
3. **Instruction decoding for MMIO** (an IOAPIC, virtio-mmio, a real framebuffer device).
4. **Networking:** UDP and ICMP through the NAT; a bridged back end once Iskra's network stack
   can share its NIC.
5. **VT-d** for Intel passthrough; MSI/MSI-X for passthrough on AMD.
6. virtio-gpu, virtio-input, virtio-fs, UEFI guests, snapshots.

## Chromium in the background (2026-11-30, off by default)

With `/etc/iskra/prewarm`, `iskra-vmmd` starts the Chromium VM, hidden, when the desktop is up. Opening Chromium shows its
window (`iskra-vmm-linux --show-socket`), and closing it hides it, so reopening does not restart
the VM (restarting is what gave a blank window before). It keeps about 2.5 GB in use and needs
5 GB of RAM. It is off by default until PLAN.md R-07 is closed. The start page stops animating after 10 s without
input, so a hidden VM has less to do; its idle CPU use is not measured.

The blank page is worked around, not fixed: with `--watch-blank` the VM exits if no page with more
than 16 colours has appeared after 90 s, and iskra-vmmd starts it again (3 times at most). A URL
passed to iskra-chromium restarts a VM that has not been shown yet, and is not checked for blanks.

Where a cold start goes (nested VT-x on the Proxmox host, two runs): 5 s until the VM is loaded,
12 s before Linux's first line (not explained; the initial PAT value is right), 5 s of Linux boot,
2-3 s to launch Chromium. The time to the first painted page was not measured.

## Passthrough, checked again (2026-11-30)

On the emulated AMD IOMMU with `--cpus 1`: QEMU 8.2 gets through `virtio_console`'s setup, with 2
interrupts on IRQ 5, but the test text did **not** reach the host's file, so the whole path is not
confirmed on the current build. On QEMU 11 Linux hung in `__send_control_msg`. By its source, QEMU
11 only translates device DMA with `-device amd-iommu,dma-remap=on` (config/iskra-hv.toml); that
setting has not been run. Nothing in Iskra's driver was changed. Not on real AMD hardware, not on
Intel (no VT-d), and not for GPUs (no MSI).

## Findings worth keeping

- **QEMU's AMD IOMMU:** it rejects device table entries whose domain ID has bit 8 set. Its pvscsi and
  legacy virtio devices bypass the IOMMU, so they cannot test passthrough.
- **Redox TCP:** netstack's `read` returns 0 bytes (end of stream) whenever smoltcp's `may_recv()`
  is false, which includes SYN-SENT, and `connect` can return before the handshake completes.
  The NAT treats 0-byte reads before the first data as "still connecting" (net.rs).
- **XSAVE masks:** XSAVE/XRSTOR only touch components enabled in the current XCR0, so guest state
  must be saved with the host's XCR0 loaded, not the guest's (a guest with XCR0 = x87 still uses
  SSE). Getting this wrong left the guest's XMM registers unswitched and hung Linux userspace.
- **VT-x host state:** a VM exit sets the TR limit to 0x67 and GDTR/IDTR limits to 0xFFFF; Iskra
  reloads them (and the TSS busy bit) after every exit, or user I/O-port bitmaps break.
