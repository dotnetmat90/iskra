# Secure Boot (x86_64 PCs)

Iskra Linux starts with Secure Boot **on**. Nothing has to change in the BIOS on most PCs. You trust
Iskra's key once on a blue screen (MokManager), the same way Ventoy and Ubuntu's own driver keys do it.

## How it boots

```text
firmware ──(Microsoft's key)──► shim ──(Iskra's key, enrolled once)──► systemd-boot ──► kernel
```

- **shim** is Fedora's (`shim-x64-16.1-7`), signed by Microsoft with both the UEFI CA 2011 and the
  UEFI CA 2023, so old and new PCs accept it. `linux/build-image.sh` downloads that one package
  from kojipkgs.fedoraproject.org and checks its SHA-256 before unpacking it. It goes to
  `/usr/share/iskra/secureboot/`, with Fedora's MokManager (`mmx64.efi`).
- **systemd-boot and the kernel** are signed with `systemd-sbsign` (part of systemd) by
  `iskra-secureboot` (`linux/files/usr/bin/iskra-secureboot`). On the ESP, shim takes systemd-boot's
  place (`EFI/systemd/systemd-bootx64.efi`, which bootctl's "Linux Boot Manager" entry starts, and
  `EFI/BOOT/BOOTX64.EFI`), and systemd-boot sits next to it as `grubx64.efi`, the name shim starts.
- The **initramfs is not signed** (shim and systemd-boot check only the loader and the kernel).

## The live stick

The live medium is signed with the **live key**. Its certificate is on the stick as `ISKRA.cer`.

First start with Secure Boot on:
1. A blue screen says the verification failed. Press a key: MokManager opens.
2. **Enroll key from disk** → the stick → `ISKRA.cer` → **Continue** → **Yes** → **Reboot**.
3. The stick starts. That PC now trusts the live key; later sticks signed with it start directly.

`build-live.sh` signs with `ISKRA_SB_KEYS=<folder with db.key, db.crt, db.der>`. Without it, it
makes a **test key** next to the output (`iskra-sb-live-test/`) and reuses it.

## The installed system

- **Its own key:** the installer makes a key for this computer (`/etc/iskra/secureboot/`,
  root only; it never leaves the computer) and signs systemd-boot and the kernel with it.
- **The code:** with Secure Boot on, it queues the key with `mokutil --import`, and the last page
  shows an 8-digit code.
- **First restart:** a blue screen asks to enrol the key: **Enroll MOK** → **Continue** → **Yes**,
  then type the code, then **Reboot**. This happens once.
- **Updates:** a pacman hook (`95-iskra-secureboot.hook`) signs every new kernel and systemd-boot.
  Snapshots keep their signed kernel copies, so rollback entries start too.
- **Secure Boot off at install:** the system is still signed, but no key is queued. To switch
  Secure Boot on later, run `sudo iskra-secureboot enroll` first, restart, and enrol the key with
  the code it prints. `iskra-secureboot status` shows the state.

## Limits

- **"Allow Microsoft 3rd-party UEFI CA":** some newer PCs (Secured-core PCs, some Lenovo and
  Microsoft Surface models) block every loader signed by the third-party CA until this BIOS option
  is on. The stick doesn't start on them until it is.
- **Kernel lockdown:** Arch's kernel doesn't lock itself down under Secure Boot. Out-of-tree modules
  (NVIDIA's) load without signing. That is a weaker guarantee than Fedora's or Ubuntu's.
- **The live key:** for a release it belongs to the maintainer, kept offline (docs/PLAN.md
  section 11). It is never in Git, a build log or an agent's VM.
- **Two blue screens on a new PC:** one for the stick and one for the installed system. A
  Microsoft-signed shim of Iskra's own would remove both. That takes github.com/rhboot/shim-review:
  - a registered legal entity and an EV code-signing certificate;
  - a kernel with lockdown enforced;
  - two to three months of review.

  It is task TR.6 in docs/SONNET-PLAN.md, and a maintainer step.

## Test it (QEMU)

`SECBOOT=1 tools/vm/qemu.sh x86_64 NAME …` starts OVMF with Secure Boot on and Microsoft's keys
enrolled (`OVMF_CODE_4M.secboot.fd`, `OVMF_VARS_4M.ms.fd`), as a PC from the shop.
