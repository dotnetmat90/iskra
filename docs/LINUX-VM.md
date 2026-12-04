# Linux apps on Iskra: Chromium

Iskra runs Linux programs the way it will run Linux drivers: in a Linux virtual machine on its
own hypervisor (`/scheme/sys/vmm`; docs/HYPERVISOR.md), shown in a window on the Iskra desktop.
The first one is **Chromium**, which works like any other app: click its tile in the panel.

![Chromium on the Iskra desktop, browsing GitHub](media/chromium-app-github.png)

Video (log in, open Chromium from the panel, browse GitHub, type a Wikipedia address; 2x speed):
[media/iskra-chromium-app-demo.mp4](media/iskra-chromium-app-demo.mp4).
More: [3 vCPUs](media/chromium-smp-3-cores.png), [Wikipedia](media/chromium-app-wikipedia.png), [the panel tile](media/panel-chromium-tile.png),
[Proxmox web console](media/proxmox-chromium.png).

Tested (2026-11-29): Intel VT-x under nested KVM on Proxmox (i5-13500), in QEMU, as a Proxmox VM
and from the live image on an emulated USB stick; AMD SVM under QEMU's emulated EPYC, browsing
GitHub ([screenshot](media/amd-svm-emulated-github.png)). Not yet on real AMD hardware.

## Using it

- **Open:** the Chromium tile in the panel (orange globe). It is also in the command bar's app
  list (Super+Space; from `/usr/share/applications/chromium.desktop`) and on Super+B; those two
  paths are not tested yet. The window appears about 20 seconds later (Linux boots each time).
- **Browse:** address bar, tabs, back/forward, keyboard and pointer as usual. The profile
  (history, cookies, logins) is kept on a disk image, `/var/lib/iskra-vmm/chromium.img` (256 MiB).
- **Close:** the window's close button stops the VM. One Chromium VM runs at a time; opening it
  again while it runs does nothing.
- **Needs:** a CPU with VT-x or AMD SVM (with EPT/NPT), about 2.5 GB of free RAM, and network on
  Iskra itself (Chromium's traffic leaves through Iskra's TCP/IP).

From a root shell: `iskra-vmm-linux --chromium` (add `iskra.url=https://...` to open a page,
`--disk FILE` for a profile disk, `--no-net` without network). `ISKRA_NET_DEBUG=1` logs each
connection of the NAT.

## How it fits together

```
 desktop user                              root
┌──────────────────────┐   Unix socket   ┌───────────────────────────────────────────────┐
│ panel / command bar  │ ──────────────▶ │ iskra-vmmd (started by init)                  │
│ "Chromium" → iskra-  │  "chromium"     │  starts iskra-vmm-linux --chromium --disk ... │
│ chromium (client)    │                 └──────────────────────┬────────────────────────┘
└──────────────────────┘                                        │
┌───────────────────────────────────────────────────────────────▼────────────────────────┐
│ iskra-vmm-linux                                         Linux guest (Alpine, 2 GiB)    │
│  window "Chromium" ◀── framebuffer, ≤60 fps ──────────  simpledrm → Xorg → Chromium    │
│  keys, pointer ──────▶ i8042 + VMware abs. pointer ──▶  atkbd, vmmouse → libinput      │
│  NAT (smoltcp) ◀─────▶ virtio-net ◀───────────────────▶ eth0 10.0.2.15                 │
│    TCP + DNS ⇄ Iskra sockets                                                           │
│  profile image ◀─────▶ virtio-blk ◀───────────────────▶ /dev/vda → /data (ext4)        │
│  /scheme/rand ───────▶ virtio-rng ────────────────────▶ hwrng                          │
└───────────────────────────────┬────────────────────────────────────────────────────────┘
                                │ /scheme/sys/vmm
┌───────────────────────────────▼──────────────────────────────────────────────────────┐
│ Iskra kernel: vmx.rs (Intel) / svm.rs (AMD), EPT / NPT, xstate.rs (AVX)               │
└──────────────────────────────────────────────────────────────────────────────────────┘
```

- **Why a service:** `/scheme/sys/vmm` is root only. `iskra-vmmd` (root, started by init) accepts
  one fixed request on `/tmp/iskra-vmmd.sock`, so the desktop user can start Chromium but cannot
  pass anything else to the root VMM.
- **Guest:** Alpine's `linux-virt` kernel (pinned by checksum) and an initramfs built by
  `apps/iskra-vmm/linux/chromium/build-root.sh` (Alpine userland, eudev, Xorg, Chromium, e2fsprogs;
  about 270 MiB compressed). `init` loads the virtio and input modules, sets the network, mounts the
  profile disk (formatting it on first use), starts Xorg on the framebuffer and Chromium.
- **Network:** virtio-net (legacy virtio-PCI) into a user-mode NAT inside the VMM (`net.rs`): a
  smoltcp interface answers the gateway 10.0.2.2 and DNS 10.0.2.3, accepts the guest's TCP
  connections for any address and joins each to a socket Iskra opens to the real destination; DNS
  goes to Iskra's resolver. UDP other than DNS (QUIC) and ICMP are dropped; Chromium runs with
  `--disable-quic`.
- **CPUs:** up to 4 vCPUs (one fewer than Iskra has; `--cpus N` by hand), each with an x2APIC
  emulated by the VMM, AVX/AVX2 (the kernel switches XCR0 and the AVX state around each run).

## Limits (next steps; docs/HYPERVISOR.md)

- **SMP is new:** device interrupts all go to vCPU 0 (no IOAPIC); one test run in four stalled
  once (see docs/HYPERVISOR.md).
- **Software rendering** (`--disable-gpu`), full-frame copies, up to 60 times a second and 10 when idle. The guest's
  screen is sized to the desktop when the VM starts ([screenshot](media/chromium-fits-desktop.png));
  it does not follow window resizes.
- **Boots per launch** (~20 s); no suspend/resume of the VM yet.
- **No UDP besides DNS, no ping** from the guest.
- **US keyboard layout** only (Xorg's default in the guest).
