# Building and running Iskra on Proxmox VE

Proxmox runs x86 VMs with KVM, so Iskra runs at native speed (an M1 Mac can only emulate it),
the web console is the screen, and nested virtualization lets Iskra's own hypervisor run Linux
inside it: Chromium in a Linux VM on the Iskra desktop (docs/LINUX-VM.md).

**Status (2026-11-29):** verified on a Hetzner server with Proxmox VE (kernel 7.0.14-pve) and an
**Intel** i5-13500: sections 1 and 2, including the Chromium app (a Linux VM on Iskra's
hypervisor, Intel VT-x back end) browsing the web in the Proxmox web console. The build was done in steps while its problems were being
fixed (the Rust route, the rootfs step); the single command in section 1 is the result, not yet
run again from a fresh clone. Screenshots and a video:
[docs/media/](media/). The AMD SVM back end was only run under QEMU's emulated EPYC here, not on
AMD hardware; the AMD sections (H0-H3) are as before, untested on Proxmox.

![Chromium in a Linux VM on Iskra, Proxmox web console](media/proxmox-chromium.png)

Two VMs: one to build, one per Iskra image you want to use. Commands are run on the Proxmox host
as root unless they say otherwise.

## 0. Check the host (read-only)

```bash
lscpu | grep -E 'Vendor ID|Model name|Virtualization'
cat /sys/module/kvm_intel/parameters/nested 2>/dev/null || cat /sys/module/kvm_amd/parameters/nested
pvesm status
ip -br addr | grep vmbr
```

- Nested virtualization should print `Y` or `1`. If it doesn't: stop all VMs, put
  `options kvm_intel nested=1` (or `kvm_amd`) in `/etc/modprobe.d/kvm.conf`, reload the module.
- `pvesm status` lists storage names. A default install has `local-lvm` (LVM-thin); Hetzner's
  Proxmox image often has only `local` (a directory). The commands below use `STORAGE=local`;
  set it to yours. On directory storage, disks need a format (`qcow2` or `raw`); on LVM they don't.
- Note the bridge your other VMs use (`vmbr0` here, a NAT bridge with 10.10.10.1/24). A NAT bridge
  set up by hand usually has **no DHCP server**: give VMs static addresses.

## 1. Build VM

Ubuntu 24.04 from its cloud image, 14 cores (8 work, slower), 16-24 GB RAM, 100 GB disk, CPU
type `host`. Pick a free VM ID and address:

```bash
STORAGE=local BRIDGE=vmbr0 ID=110 IP=10.10.10.20/24 GW=10.10.10.1
wget -nc -P /var/lib/vz/template/iso \
  https://cloud-images.ubuntu.com/noble/current/noble-server-cloudimg-amd64.img
qm create $ID --name iskra-build --memory 24576 --cores 14 --cpu host --machine q35 \
  --net0 virtio,bridge=$BRIDGE --scsihw virtio-scsi-single --serial0 socket --vga serial0 \
  --agent enabled=1 --ostype l26
qm importdisk $ID /var/lib/vz/template/iso/noble-server-cloudimg-amd64.img $STORAGE --format qcow2
qm set $ID --scsi0 $(qm config $ID | awk -F': ' '/^unused0/{print $2}'),discard=on,ssd=1 \
  --boot order=scsi0 --ide2 $STORAGE:cloudinit --ciuser iskra --sshkeys ~/.ssh/id_ed25519.pub \
  --ipconfig0 ip=$IP,gw=$GW --nameserver 1.1.1.1
qm resize $ID scsi0 100G
qm start $ID
```

Inside it (`ssh iskra@10.10.10.20`):

```bash
git clone https://github.com/dotnetmat90/iskra ~/iskra && cd ~/iskra
./iskra check     # CPU, KVM, nested virtualization, disk
./iskra setup     # podman, QEMU, OVMF, sub-ID ranges for rootless podman
sudo usermod -aG kvm $USER && sudo reboot      # KVM for ./iskra test; setup may upgrade the kernel
```

Then build. Normally that is `./iskra build`, which downloads Redox's prebuilt toolchain and
packages from static.redox-os.org. **From a Hetzner (or other datacenter) IP that site answers
with a Cloudflare challenge (HTTP 403)** and the build stops at `clang-install.tar.gz`. Build
everything from source instead, with a smaller image (no COSMIC apps, NetSurf, bash, curl or git):

```bash
ISKRA_FROM_SOURCE=1 ISKRA_CONFIG=iskra-hv-lite ./iskra build
# -> .redox/build/x86_64/iskra-hv-lite/harddrive.img; roughly 1.5 h on 14 cores the first time
#    (binutils, GCC, LLVM/clang, relibc, then the packages; Rust comes from static.rust-lang.org)
```

Run builds detached (`setsid nohup ... > ~/build.log 2>&1 &`): a build tied to an SSH session
dies with it. Images:

| `ISKRA_CONFIG` | What |
|---|---|
| `iskra-hv-lite` | hypervisor kernel, Iskra desktop on the minimal upstream desktop, the Chromium app, `iskra-vmm-*` |
| `iskra-hv`, `iskra` | full desktop; need the prebuilt packages (not from a blocked IP) |

`./iskra test` boots an image headless in the build VM; `./iskra run` serves its desktop on VNC
at 127.0.0.1:5900 (`ssh -L 5900:127.0.0.1:5900 iskra@<build VM>`).

## 2. Iskra as a Proxmox VM

Copy the image to the host, then create the VM. CPU type `host` passes VT-x (or AMD-V) through,
which Iskra's hypervisor needs; 6 GB of RAM leaves room for the 2 GB Linux guest.

```bash
scp iskra@10.10.10.20:iskra/.redox/build/x86_64/iskra-hv-lite/harddrive.img /root/iskra.img
STORAGE=local BRIDGE=vmbr0 ID=9100
qm create $ID --name iskra --memory 6144 --cores 4 --cpu host --machine q35 --bios ovmf \
  --efidisk0 $STORAGE:1,format=qcow2,efitype=4m,pre-enrolled-keys=0 \
  --net0 e1000,bridge=$BRIDGE --vga std --serial0 socket --ostype other
qm importdisk $ID /root/iskra.img $STORAGE --format raw
qm set $ID --sata0 $(qm config $ID | awk -F': ' '/^unused0/{print $2}') --boot order=sata0
qm start $ID
```

(On LVM storage drop `format=qcow2,` and `--format raw`.) Open the VM's **Console** in the web UI:

1. Redox's bootloader shows a resolution menu and waits: press **Enter** (or `qm sendkey 9100 ret`).
2. Iskra boots to its login screen; the kernel log on the serial port has
   `iskra-vmx: io exits: PASS` (the VT-x self-test; `iskra-svm: ... PASS` on AMD).
3. Log in: click **Password**, Enter (user `user`, empty password).
4. Click **Chromium** in the panel (orange globe). About 20 s later its window opens; browse as
   usual. Chromium needs network on Iskra: see the next section on a bridge without DHCP.

Notes:

- `pre-enrolled-keys=0` keeps Secure Boot off; Redox's bootloader is not signed.
- SATA and e1000 have Redox drivers. The e1000 asks for DHCP. On a NAT bridge **without a DHCP
  server** Iskra gets no address (Iskra does not apply `/etc/net/ip` by itself); give it a static
  one, as root on the serial console (`qm terminal 9100`), for example 10.10.10.30:

  ```
  echo 10.10.10.30/24 > /scheme/netcfg/ifaces/eth0/addr/set
  echo default via 10.10.10.1 > /scheme/netcfg/route/add
  echo 1.1.1.1 > /scheme/netcfg/resolv/nameserver
  ```

  To keep it across reboots, put those three lines in `/etc/net/static.ion` and add
  `/usr/lib/init.d/11_static_net` containing `nowait ion /etc/net/static.ion`. Iskra does not
  answer ping; check with Chromium (or `cat /scheme/netcfg/ifaces/eth0/addr/list`).
- The web console's pointer works (absolute, through QEMU's VMware mouse, which Redox drives).
  `qm monitor`'s `mouse_move` does not move it; QMP's `input-send-event` does.
- Serial console: `qm terminal 9100` (leave with Ctrl-O), log in as `root` / `password`. There,
  `iskra-vmm-linux --chromium` starts a Chromium VM with its guest's root shell on the console,
  `iskra-vmm-linux` a BusyBox shell, `iskra-vmm-hello`, `-timer`, `-long` the small test guests.
  The desktop user starts Chromium through the root service `iskra-vmmd` (docs/LINUX-VM.md).
- To update to a new build: `qm stop 9100`, `qm importdisk` the new image, `qm set 9100 --sata0
  <new disk>`, delete the old disk (`qm disk unlink 9100 --idlist unused0 --force`).

## Hetzner: hypervisor testing

Iskra's hypervisor has two back ends behind the same `/scheme/sys/vmm` interface: **AMD SVM**
(with PCI passthrough through the AMD IOMMU) and **Intel VT-x** (no passthrough yet: that needs
VT-d). Either kind of Hetzner server works for running Linux VMs on Iskra; passthrough needs AMD.

Two levels of virtualization are involved: Proxmox runs Iskra (level 1), and Iskra runs a Linux
VM (level 2). So the Iskra VM itself must see SVM or VT-x, which takes **CPU type `host`** plus
nested virtualization on the Proxmox host.

### H0. Host checks (on the Proxmox host, as root)

```bash
lscpu | grep -E 'Vendor ID|Model name'      # AuthenticAMD or GenuineIntel
cat /sys/module/kvm_amd/parameters/nested 2>/dev/null || cat /sys/module/kvm_intel/parameters/nested
```

If `nested` says 0 or N: stop all VMs, then (AMD; `kvm_intel` on Intel)

```bash
echo "options kvm_amd nested=1" > /etc/modprobe.d/kvm-amd.conf
modprobe -r kvm_amd && modprobe kvm_amd
```

Networking: Hetzner gives the server one public IP, and VMs usually reach the internet through
a NAT bridge (often `vmbr1`, or `vmbr0` as here), set up when Proxmox was installed. Use whichever
bridge your other VMs use.

### H1. SSH access from the Mac

Builds and tests run over SSH, so Claude (running on your Mac) can drive them without you at
the server. On the Mac, once:

```bash
ssh-keygen -t ed25519 -f ~/.ssh/id_ed25519 -N ""
cat ~/.ssh/id_ed25519.pub        # copy this line
```

Put that line into `~/.ssh/authorized_keys` of the build VM's user (or pass it to `qm set
--sshkeys` in section 1). Then add to `~/.ssh/config` on the Mac (`ProxyJump` reaches a VM
behind the host's NAT through the host):

```
Host hetzner
    HostName <server public IP>
    User root
Host iskra-build
    HostName <build VM's IP, e.g. 10.10.10.20>
    User iskra
    ProxyJump hetzner
```

`ssh iskra-build` should log in without a password.

### H2. Build VM and kernel self-tests

As in section 1, then the self-test of the hypervisor kernel with the real CPU (KVM, nested):

```bash
./iskra check      # "KVM: present", "nested (kvm_amd): 1" or "nested (kvm_intel): Y"
ISKRA_FROM_SOURCE=1 ISKRA_CONFIG=iskra-hv-lite ./iskra build
ISKRA_CONFIG=iskra-hv-lite ISKRA_QEMU_CPU=host ISKRA_BOOT_MARKER="io exits: PASS" ./iskra test
```

On AMD the marker comes from `iskra-svm`, on Intel from `iskra-vmx`. Without hardware
virtualization QEMU can still emulate AMD SVM (`ISKRA_QEMU_CPU=EPYC`, no KVM; slow), but not VT-x.

### H3. The hypervisor image as a Proxmox VM

As section 2. In the serial console
(`qm terminal 9100`, `root` / `password`):

```
grep -E 'iskra-(svm|vmx)' /scheme/sys/log   # kernel self-tests: PASS lines
iskra-vmm-hello
iskra-vmm-linux                     # Linux boots in a VM to a BusyBox shell; type exit to stop
iskra-vmm-linux --chromium          # Chromium in a "Linux VM" window on the desktop
```

On AMD, PCI passthrough: `iskra-vmm-linux --pass BB:DD.F` (config/iskra-hv.toml explains the QEMU
test setup with an emulated AMD IOMMU).

## Intel VT-x back end

`system/kernel/patches/0012-*` (kernel `src/arch/x86_shared/vmx.rs`). Done:

1. **VMX on** per CPU (feature control, CR0/CR4 fixed bits, VMXON), a VMCS per VM, controls
   adjusted to the CPU's capability MSRs (true controls when available).
2. **EPT**: guest memory through extended page tables (4-level, write-back), demand-populated by
   the VMM like AMD's nested paging; INVEPT once per CPU per VM.
3. **Exits mapped to SVM's exit codes** (I/O, HLT, CPUID, MSR, EPT violation as NPF, XSETBV,
   VMCALL, external interrupts, triple fault), so `iskra-vmm-*` run unchanged.
4. **Interrupts, long mode, MSRs:** injection with interrupt windows and re-injection of cut-off
   events, unrestricted guests, CR0/CR4 bits VMX owns, the syscall MSRs and KERNEL_GS_BASE switched
   around each run, the VMCS-held MSRs answered in the kernel; host GDT/IDT/TSS/selectors restored
   after each exit. `iskra-vmm-linux` boots Linux and Chromium on Intel.

Not done: 5. **Passthrough** with Intel's IOMMU (VT-d); `--pass` reports that the device cannot be
assigned. Also: VMRESUME on the same CPU instead of VMCLEAR + VMLAUNCH per run (fewer VMX
instructions, which exit to the outer hypervisor when nested).

Code sources, by license (Iskra's kernel is MIT, like Redox's):

| Source | License | Use |
|---|---|---|
| FreeBSD bhyve, `sys/amd64/vmm/intel/` (`vmx.c`, `vmcs.c`, `ept.c`) | BSD-2 | Reference for structure and checks |
| Rust `x86` crate (VMX instructions, VMCS field numbers) | MIT/Apache | Used directly |
| Intel SDM vol. 3C (chapters 24-28) | - | The specification followed |
| Linux KVM, `arch/x86/kvm/vmx/` | GPL-2 | **Not used**: it would make the kernel GPL |

**Testing:** QEMU cannot emulate VT-x, so the Intel back end is tested with KVM on an Intel CPU:
directly on a Proxmox host or in its VMs with nested VT-x (CPU type `host`).
