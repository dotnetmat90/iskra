# Installing Iskra Linux

Iskra Linux goes onto a real disk from a **live medium**: it boots into the desktop as the
live user and opens the installer, **Iskra Install** (`apps/iskra-install`, Rust on libcosmic).
The same installer runs from the command line for unattended installs, and every step is an
iskra-agent tool.

| Part | Where |
|---|---|
| Live medium (raw UEFI disk image) | `linux/build-live.sh`, `linux/live/files/` |
| Installer: library, CLI, window | `apps/iskra-install` (`src/lib.rs`, `src/main.rs`, `src/gui.rs`) |
| Opens by itself on the live medium | `linux/files/usr/lib/iskra/session-start` (only with `iskra.live`) |
| Agent tools (`install_*`) | `apps/iskra-agent/src/main.rs` (from `apps/iskra-install/iskra-agent.patch`) |

## Build the live medium

    sudo linux/build-live.sh ArchLinuxARM-aarch64-latest.tar.gz iskra-live.img   # builds the system too
    sudo linux/build-live.sh iskra-linux.img iskra-live.img                       # or reuse one from build-image.sh

The system on the live medium is exactly what `build-image.sh` makes. Only the boot entry makes
it live: `@` is made a read-only subvolume and booted with a RAM overlay
(`systemd.volatile=overlay`, as iskra-snap boots snapshots), `fstab=no` and
`systemd.gpt_auto=0`, so nothing is written to the medium. `iskra-live.service` runs only with
`iskra.live` on the command line: it gives the live user `iskra` a home in RAM and passwordless
`sudo`/polkit. An image built without the installer can be given one with
`ISKRA_INSTALL=<binary>` (e.g. from `orb -m r1-build sudo ib iskra-install`).

Use it in UTM as a removable USB drive next to an empty disk, or write it to a USB stick (below).
The script drops pacman's download cache, shrinks the file system to what it holds plus 2 GiB, cuts
the root partition and the image to match and moves the GPT's backup header to the new end: the image
is about 7 GB (6.9 arm64, 7.0 x86_64), so an 8 GB stick takes it. (The installer needs no space on the medium: the RAM overlay takes the
writes.)

## Write it to a stick

Secure Boot can stay on (x86_64, docs/SECURE-BOOT.md): at the first start a blue screen asks once to
enrol `ISKRA.cer` from the stick. Then:

- **Windows:** Rufus. Pick the image, partition scheme GPT, target UEFI (non-CSM). When Rufus
  asks, choose **DD Image mode** (not ISO mode). Everything on the stick is erased.
- **macOS:** `diskutil list`, then
  `diskutil unmountDisk /dev/diskN && sudo dd if=iskra-live.img of=/dev/rdiskN bs=4m status=progress`.
- **Linux:** `lsblk`, then `sudo dd if=iskra-live.img of=/dev/sdX bs=4M status=progress conv=fsync`.

Check the device name twice: `dd` overwrites whatever it is given. Boot from the stick with the
firmware's boot menu (ASUS: Esc or F8 at power-on).

**x86_64**: the script takes the kernel and initrd lines from the image's own boot entry, so it
works unchanged: `linux/build-image.sh` makes the same btrfs layout for both editions
(`linux/x86_64/build-image.sh` is a wrapper that sets `ARCH=x86_64`). On x86_64 `bootctl` writes `BOOTX64.EFI`; nothing in the installer is arm64-only.

## Before you start (PCs)

- **Secure Boot can stay on.** The stick starts through a Microsoft-signed shim. On a new PC a
  blue screen (MokManager) asks once to trust Iskra's key, and once more after the install for
  this computer's own key. Some newer PCs also need "Allow Microsoft 3rd-party UEFI CA" switched on
  in the BIOS. docs/SECURE-BOOT.md has the steps.
- **x86_64 status (2026-12-09):** the x86_64 image is still ext4, so `build-live.sh` can't make an
  x86_64 live medium from it yet. Tasks T1.1–T1.4 in docs/SONNET-PLAN.md fix that. The arm64 path
  works and is tested.

## Quick install and Advanced setup

The first page has two buttons:

- **Quick install** (the primary button) is one page.
  - **It shows:**
    - the language and keyboard from the first page;
    - the time zone, read from the live system (`/etc/localtime`), or else from the language
      (Polish → Europe/Warsaw);
    - "Drivers: recommended for this computer" (`iskra-hw apply`);
    - the computer name `iskra`.
  - **The disk:** preselected only when there is exactly one usable internal disk (or exactly one
    usable disk at all, `quick_disk()` in `src/lib.rs`). With several disks nothing is
    preselected and the user picks. Quick install always erases the whole disk; the page lists
    what will be deleted.
  - **The account:** the user types a name and a password twice. The user name comes from the
    name (`Anna Kowalska` → `anna`, or `user` if the name has no Latin letters).
  - **No encryption.**
  - "I understand that everything on this disk is deleted" enables **Install now**.
- **AI** (Quick install and the Advanced Summary): "AI: off until you turn it on in Settings", with
  a tick box, off by default, "When I turn AI on, use European AI only" (`Config.ai_eu_only`,
  CLI `--ai-eu-only`). Ticked, the installer writes `~/.config/iskra/ai.toml` for the new user
  with only `[use]` / `eu_only = true` (mode 0600, owned by the user). Not ticked, it writes
  nothing, and no `ai.toml` means AI is off (docs/AI.md).
- **Advanced setup** is the step-by-step flow below: keyboard, time zone, the disk with
  "alongside" and encryption, the account, and the summary.

After a failed install, **Back** returns to the Summary or the Quick install page, with the disks
read again.

## What the installer does

Steps in the window (in the Iskra design, DESIGN.md; it shares `apps/iskra-photos/src/style.rs`):
language (Polski, English) → keyboard layout (switches the live session at once, with a field to
try it) → time zone → disk (the disk, erase or next to the other system as two choice cards, the
disk after install as a bar, and an "encrypt" checkbox) → your account (plus the disk passphrase
when encrypting) → install (summary, the confirmation box, progress) → restart.

1. **Disk.** The disk the live system runs from, and any disk with a mounted partition, is
   refused, with the reason shown. Two ways:
   - *Erase*: a new GPT with a 1 GiB ESP and the rest btrfs.
   - *Alongside*: every partition stays; in the largest free space (at least 13 GiB) a 1 GiB
     XBOOTLDR partition (kernels and snapshot entries: a Windows ESP of 100–260 MB is too small)
     and the root. systemd-boot goes onto the existing ESP and lists Windows by itself; the menu
     waits 5 s. Free the space first in the other system (Windows: Disk Management → Shrink).
     MBR disks are not supported.
2. **Summary** (the Install step). Exactly what `plan()` returns: the partitions erased (or kept) and the new ones.
   Install stays disabled until "I understand that everything on this disk is deleted" is ticked.
3. **Encryption** (optional, the checkbox on the disk step): LUKS2 (`cryptsetup luksFormat --type luks2`, argon2id) around the
   root; `/etc/crypttab.initramfs` and the `sd-encrypt` hook, so the initramfs asks for the
   passphrase. `console=tty1` is added: on arm64 the console is otherwise the serial port and
   the prompt would not be on the screen. `x-systemd.device-timeout=0` in `rootflags` lets the prompt
   wait as long as it takes (otherwise the initramfs gives up after 90 s). The console keymap (`/etc/vconsole.conf`) is the
   chosen layout's, so the passphrase is typed as it was set.
4. **Copy.** `btrfs send --compressed-data` of the live medium's read-only `@` into the new
   filesystem, made writable; then empty `@home`, `@var_log`, `@pkg`, `@snapshots` (the layout of
   docs/ROLLBACK.md). The kernel and device trees come from the live ESP.
5. **Configure** (in a chroot): fstab by UUID, locale, console keymap, cosmic-comp's keyboard
   layout (in `/etc/skel`), time zone (and `/etc/iskra/utc-offset` for the panel's clock), host
   name, a new machine id, the live user removed, the new user (groups `wheel`, `iskra-agent`)
   with its password, `mkinitcpio -P`. Login is cosmic-greeter (greetd's `cosmic-greeter-start`), not the live
   medium's autologin; a drop-in stops the boot splash when the login starts.
6. **Boot loader.** `bootctl install` (also sets the firmware boot entry where EFI variables
   exist), `iskra.conf` with `rootflags=subvol=@`, and `video=Virtual-1:2560x1600@60` only when
   `systemd-detect-virt --vm` says it is a VM.
7. **Snapshot 1**, "as installed", with its boot entry: `iskra-snap create` inside the new system.

Secrets never go on a command line: the window passes them to `pkexec iskra-install
--config-stdin` on stdin.

## Unattended

    iskra-install list                                    # disks, and why one cannot be used
    iskra-install --disk /dev/vdb --user ania             # shows what would happen, writes nothing
    printf 'password\npassphrase\n' | sudo iskra-install --disk /dev/vdb --user ania \
        --full-name "Anna" --hostname laptop --language pl_PL.UTF-8 --keymap pl \
        --timezone Europe/Warsaw --encrypt --yes          # installs; add --json for JSON lines
    echo '{"disk": "/dev/vdb", "user": "ania", "password": "…"}' | sudo iskra-install --config-stdin --yes --json

Line 1 of stdin is the user's password, line 2 the disk passphrase (with `--encrypt`). Without
`--yes` nothing is written.

## For AI agents

`apps/iskra-install/iskra-agent.patch` adds to iskra-agent:

| Tool | |
|---|---|
| `install_options` | languages, layouts, time zones, disks (with `refused` / `no_alongside` reasons) |
| `install_keyboard` | switch the live session's layout now |
| `install_plan` | what an install would erase and create; writes nothing |
| `install_start` | install, only with `confirmed=true` after the user agreed to the plan; runs in the background |
| `install_progress` | step and percent, done, or the error |

Restarting afterwards is the existing `session action=reboot`. Everything in the window is also
reachable with the pointer and keyboard tools.

## Tested

In QEMU `virt` with EDK2 (as UTM uses), TCG, with the live image as a read-only drive and a new
sparse 16 GB disk:

- live medium: boots to the desktop, the installer opens, the boot disk is refused;
- unattended (CLI) erase install with LUKS2 and Polish settings: boot, passphrase typed on the
  keyboard at the prompt on screen, login as the new user, desktop up; fstab, crypttab, locale,
  keymap, time zone, subvolumes, snapshot 1 checked; rollback to snapshot 1 (a file made after
  the install was gone, the counter cleared, the previous system kept as snapshot 2);
- the window (Iskra design), in Polish, installing with LUKS2 next to a GPT disk with a
  Windows ESP, MSR and a "WINDOWS" partition: those stayed untouched; the boot menu lists Iskra
  Linux, snapshot 1 and Windows Boot Manager (5 s); passphrase, login, desktop, snapshot 1,
  locale and time zone checked.

The install runs in a private mount namespace (`unshare`), so services started meanwhile
(polkitd, userdbd) cannot hold the new disk's mounts and LUKS mapping open after it.

Under TCG the encrypted install took 38 minutes (AES and zstd are emulated); on UTM with Apple's
hypervisor it is a few minutes.

## Limits

- The panel's clock follows the system time zone (`/etc/localtime`), daylight saving included. The
  fixed offset the installer still writes (`/etc/iskra/utc-offset`) is only a fallback when
  `/etc/localtime` is missing. (Removing that write from iskra-install waits until P1 is done.)
- Partitions are not resized: "alongside" needs free space made beforehand.
