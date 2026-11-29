# Building and running Iskra on Proxmox VE

Proxmox runs x86 VMs with KVM, so Iskra runs at native speed (an M1 Mac can only emulate it),
the web console is the screen, and nested virtualization makes it the place for hypervisor work.

**Status:** not yet tried on Proxmox. The commands are standard Proxmox; booting Redox under
Proxmox's OVMF firmware is the untested part.

Two VMs: one to build, one per Iskra image you want to use.

On a Hetzner dedicated server, see also [Hetzner: hypervisor testing](#hetzner-hypervisor-testing) at
the end: the hypervisor needs an **AMD** CPU, and some steps differ there.

## 0. Check the host (read-only)

On the Proxmox host:

```bash
lscpu | grep -E 'Vendor ID|Model name|Virtualization'
cat /sys/module/kvm_intel/parameters/nested 2>/dev/null || cat /sys/module/kvm_amd/parameters/nested
pvesm status
```

Nested virtualization should print `Y` or `1`. If it doesn't, enabling it means setting
`options kvm_intel nested=1` (or `kvm_amd`) in `/etc/modprobe.d/kvm.conf` and reloading the module
with no VMs running. `pvesm status` lists storage names (`local-lvm`, `local-zfs`, ...); use yours
wherever this guide says `local-lvm`.

## 1. Build VM

Ubuntu 24.04 VM: 8 cores, 16 GB RAM, 80 GB disk, **CPU type `host`** (passes virtualization
through, so `./iskra test` boots Iskra under KVM inside this VM).

Inside it:

```bash
git clone https://github.com/dotnetmat90/iskra ~/iskra
cd ~/iskra
./iskra check     # CPU, KVM, nested virtualization, disk
./iskra setup     # podman, QEMU, OVMF, sub-ID ranges for rootless podman
./iskra build     # build/x86_64/iskra/harddrive.img
./iskra test      # headless boot, passes when the login prompt appears
./iskra run       # desktop on VNC at 127.0.0.1:5900 (ssh -L 5900:127.0.0.1:5900 <vm>)
```

## 2. Iskra as a Proxmox VM

Copy `build/x86_64/iskra/harddrive.img` to the Proxmox host, then:

```bash
qm create 9100 --name iskra --memory 4096 --cores 4 --machine q35 --bios ovmf \
  --efidisk0 local-lvm:1,efitype=4m,pre-enrolled-keys=0 \
  --net0 e1000,bridge=vmbr0 --vga std
qm importdisk 9100 harddrive.img local-lvm
qm config 9100 | grep unused          # name of the imported disk, e.g. local-lvm:vm-9100-disk-1
qm set 9100 --sata0 local-lvm:vm-9100-disk-1 --boot order=sata0
qm start 9100
```

Open the VM's console in the web UI. Login: `user`, empty password.

- `pre-enrolled-keys=0` keeps Secure Boot off; Redox's bootloader is not signed.
- SATA disk and e1000 network have Redox drivers. The network uses DHCP.
- If the mouse misbehaves, `qm set 9100 --tablet 0` (PS/2 input; UTM needed the same).
- To update to a new build: `qm stop 9100`, `qm disk import` the new image, swap `sata0`,
  delete the old disk.

## Hetzner: hypervisor testing

Iskra's hypervisor uses AMD SVM, so it needs an **AMD** server (Hetzner's AX line, Ryzen or
EPYC). On an Intel server Iskra and its desktop run fine, but `iskra-vmm-*` cannot until the
Intel back end exists; see [Intel servers](#intel-servers-vt-x) below for what an Intel server is
used for meanwhile.

Two levels of virtualization are involved: Proxmox runs Iskra (level 1), and Iskra runs a Linux
VM (level 2). So the Iskra VM itself must see SVM, which takes **CPU type `host`** plus nested
virtualization on the Proxmox host.

### H0. Host checks (on the Proxmox host, as root)

```bash
lscpu | grep -E 'Vendor ID|Model name'      # must say AuthenticAMD
cat /sys/module/kvm_amd/parameters/nested  # must say 1
```

If `nested` says 0: stop all VMs, then

```bash
echo "options kvm_amd nested=1" > /etc/modprobe.d/kvm-amd.conf
modprobe -r kvm_amd && modprobe kvm_amd
cat /sys/module/kvm_amd/parameters/nested  # 1
```

Networking: Hetzner gives the server one public IP, and VMs usually reach the internet through
a NAT bridge (often `vmbr1`, set up when Proxmox was installed). Use whichever bridge your other
VMs use, instead of `vmbr0` in the commands below.

### H1. SSH access from the Mac

Builds and tests run over SSH, so Claude (running on your Mac) can drive them without you at
the server. On the Mac, once:

```bash
ssh-keygen -t ed25519 -f ~/.ssh/id_ed25519 -N ""
cat ~/.ssh/id_ed25519.pub        # copy this line
```

Put that line into `~/.ssh/authorized_keys` of the build VM's user (step H2). Then add to
`~/.ssh/config` on the Mac (`ProxyJump` reaches a VM behind the host's NAT through the host):

```
Host hetzner
    HostName <server public IP>
    User root
Host iskra-build
    HostName <build VM's IP, e.g. 10.10.10.20>
    User <your user in the build VM>
    ProxyJump hetzner
```

`ssh iskra-build` should log in without a password.

### H2. Build VM

As in step 1 above (Ubuntu 24.04, 8 cores, 16 GB RAM, 80 GB disk, CPU type `host`), then:

```bash
git clone https://github.com/dotnetmat90/iskra ~/iskra && cd ~/iskra
./iskra check      # AuthenticAMD, "KVM: present", "nested (kvm_amd): 1"
./iskra setup
ISKRA_CONFIG=iskra-hv ./iskra build
# Kernel self-test with the real CPU's SVM (KVM, nested), instead of QEMU's emulated EPYC:
ISKRA_CONFIG=iskra-hv ISKRA_QEMU_CPU=host ISKRA_BOOT_MARKER="iskra-svm: io exits: PASS" ./iskra test
```

### H3. The hypervisor image as a Proxmox VM

Copy `build/x86_64/iskra-hv/harddrive.img` from the build VM to the host
(`scp iskra-build:iskra/.redox/build/x86_64/iskra-hv/harddrive.img /root/iskra-hv.img`), then
on the host:

```bash
qm create 9200 --name iskra-hv --memory 4096 --cores 4 --cpu host --machine q35 --bios ovmf \
  --efidisk0 local-lvm:1,efitype=4m,pre-enrolled-keys=0 \
  --net0 e1000,bridge=vmbr1 --vga std --serial0 socket
qm importdisk 9200 /root/iskra-hv.img local-lvm
qm config 9200 | grep unused          # e.g. local-lvm:vm-9200-disk-1
qm set 9200 --sata0 local-lvm:vm-9200-disk-1 --boot order=sata0
qm start 9200
```

`--cpu host` passes the real CPU, SVM included, through to Iskra. In the web console, the
desktop logs in by itself. For the hypervisor you need root (the Terminal app cannot run `sudo`
yet), so use the serial console: on the host `qm terminal 9200`, log in as `root` / `password`,
and run:

```
grep iskra-svm /scheme/sys/log      # kernel self-tests: PASS lines
iskra-vmm-hello
iskra-vmm-linux                     # Linux boots in a VM to a BusyBox shell; type exit to stop
```

A window showing the Linux VM's screen on the desktop is in progress; this is where it gets its
first real-hardware test.

Leave `qm terminal` with Ctrl-O.

## Intel servers (VT-x)

On an Intel server, H1 (SSH) and H2 (build VM) work as written, with these differences:

- **H0:** check `kvm_intel` instead of `kvm_amd`:

  ```bash
  lscpu | grep -E 'Vendor ID|Model name'        # GenuineIntel
  cat /sys/module/kvm_intel/parameters/nested  # must say Y
  ```

  If it says N: stop all VMs, then

  ```bash
  echo "options kvm_intel nested=1" > /etc/modprobe.d/kvm-intel.conf
  modprobe -r kvm_intel && modprobe kvm_intel
  ```

- **H2:** `./iskra check` should show `GenuineIntel`, `KVM: present` and `nested (kvm_intel): Y`.
  Builds and `./iskra test` of the normal image (`./iskra build`, no `ISKRA_CONFIG`) run at full
  speed. Skip the `iskra-hv` SVM self-test: it needs AMD.
- **H3:** create the VM the same way (`--cpu host` passes VT-x through). Iskra and its desktop
  run; `iskra-vmm-*` reports that the CPU has no SVM.

### The Intel back end (planned)

The hypervisor gets a second back end for Intel VT-x behind the same `/scheme/sys/vmm` interface,
so the userspace VMMs (`iskra-vmm-linux` and everything above it) stay unchanged. Steps, each with
a kernel self-test like the AMD ones:

1. **VMX on:** feature checks, VMXON region, a VMCS; a self-test guest runs `hlt` and exits.
2. **EPT:** guest memory through Intel's extended page tables.
3. **I/O exits and the VMM interface:** Intel exit reasons mapped to the exit codes the VMMs
   already handle.
4. **Interrupts, long mode, MSRs:** `iskra-vmm-linux` boots Linux on Intel.
5. **Passthrough** with Intel's IOMMU (VT-d) instead of AMD-Vi.

Code sources, by license (Iskra's kernel is MIT, like Redox's):

| Source | License | Use |
|---|---|---|
| FreeBSD bhyve, `sys/amd64/vmm/intel/` (`vmx.c`, `vmcs.c`, `ept.c`) | BSD-2 | Port freely, keeping its copyright notice |
| xhyve, ACRN | BSD | Further references |
| Rust `x86` crate (VMX instructions, VMCS field numbers) | MIT/Apache | Use directly |
| Linux KVM, `arch/x86/kvm/vmx/` | GPL-2 | **Do not copy**: it would make the kernel GPL. Use Intel's SDM vol. 3C instead |

**Testing:** QEMU cannot emulate VT-x (it can emulate SVM), so every step is tested on a real
Intel CPU: the build VM from H2, with nested VT-x, is the test machine. The self-test runs as
`ISKRA_CONFIG=iskra-hv ISKRA_QEMU_CPU=host ./iskra test` with the VMX marker in
`ISKRA_BOOT_MARKER`, once step 1 exists.
