# Safe updates and rollback (Iskra Linux)

Every pacman transaction first takes a read-only snapshot of the system. The boot menu can start
any of them, and `iskra-snap rollback <id>` makes one the system again. `/home` gets its own
snapshots every hour, for "give me that file from yesterday".

| Part | Where |
|---|---|
| CLI for users and agents | `apps/iskra-snap` (Rust; calls `btrfs`, `mount`, `sha256sum`, `bootctl`, `cp`) |
| pacman hooks, timer, config, initramfs drop-in | `linux/rollback/files/` (installed at the end of `linux/build-image.sh`, so the hook does not run during the build) |
| btrfs layout, fstab, boot entry, snapshot 1 | `linux/build-image.sh` |
| Agent tools | `linux/rollback/iskra-agent.patch` |

## Layout

btrfs root, subvolumes at the top level:

| Subvolume | Mounted at | In system snapshots |
|---|---|---|
| `@` | `/` (`rootflags=subvol=@`) | is the system |
| `@home` | `/home` | no (own hourly snapshots) |
| `@var_log` | `/var/log` | no: logs survive a rollback |
| `@pkg` | `/var/cache/pacman` | no |
| `@snapshots` | `/.snapshots` | holds them: `<id>` (subvolume) and `<id>.json` |

The ESP (`/boot`, vfat) holds the kernel and initramfs copies in `/boot/iskra-snap/`, named by
content (`k-<sha256>`, `i-<sha256>`), so many snapshots share one copy. There is one boot entry
per system snapshot (`/boot/loader/entries/iskra-snap-<id>.conf`), listed under the system's own
entry, newest first.

## Boot loader: systemd-boot, kept

Neither systemd-boot nor Limine reads btrfs, so either way each snapshot's kernel has to be on
the ESP. (Limine's snapshot tool copies kernels to the ESP too.) GRUB reads btrfs, but it is a
large C boot loader. systemd-boot is already in the image, and it does one thing a phone update
needs: **boot counting**. After an update the system's entry becomes `iskra+3.conf`. Each boot
attempt counts down, and `systemd-bless-boot` resets the count once a boot reaches
`boot-complete.target`. After three failed boots, systemd-boot sorts the entry last and starts
the newest snapshot by itself. For that, `loader.conf` has no `default`: the default is the first
entry by `sort-key`.

## What happens

- **Update** (`pacman -S/-R/-Syu`, hook `00-iskra-snap-pre.hook`): snapshot `@` read-only, record
  the pacman command and its packages, copy the running kernel and initramfs to the ESP if they
  are new, write the boot entry, and prune old snapshots. If the snapshot fails, pacman does not
  run. After the transaction (`zz-iskra-snap-post.hook`, after mkinitcpio), the system's entry is
  armed with 3 tries.
- **Boot a snapshot**: from the menu (hold Space while booting, or
  `systemctl reboot --boot-loader-menu=30`), or `sudo iskra-snap boot <id>` for the next boot
  only. It starts read-only with a RAM overlay (`systemd.volatile=overlay`): it works normally,
  but whatever changes is gone at reboot. `/home` is the real one. pacman refuses to run there.
  The initramfs needs `systemd-volatile-root` and the `overlay` module, which mkinitcpio's
  `systemd` hook leaves out: `/etc/mkinitcpio.conf.d/iskra-snap.conf` adds them. The overlay
  takes no remount options, so snapshot entries mask `systemd-remount-fs.service`.
- **Rollback** `sudo iskra-snap rollback <id>`: snapshot the current system (so the rollback can
  be undone), rename `@` aside, make a writable `@` from the snapshot, put the snapshot's kernel
  and initramfs back in `/boot`, and remove pacman's lock file left in the snapshot. The old `@`
  is deleted after the next boot. Then reboot.
- **Kernel updates**: the pre-update snapshot keeps the old kernel's copy, so its entry boots the
  old kernel with the old modules inside the snapshot. A rollback restores both together.
- **/home**: `iskra-snap-home.timer` takes a snapshot every hour, kept `home_keep_hours` (72). The
  files are in `/.snapshots/<id>/<user>/…`, readable by their owner.
  `iskra-snap restore <id> /home/iskra/x.txt` copies a file back and keeps the current one as
  `x.txt.~1~`.

## CLI

```
iskra-snap list                  # add --json to any command
sudo iskra-snap create --desc "before trying X"
iskra-snap diff 12               # packages added/removed/changed since 12
sudo iskra-snap rollback 12
sudo iskra-snap delete 12
sudo iskra-snap boot 12          # next boot only
iskra-snap restore 40 /home/iskra/Documents/report.odt
```

`/etc/iskra-snap.conf`: `keep = 10` (snapshots taken before updates and rollbacks) and
`home_keep_hours = 72`. Snapshots from `create` stay until deleted, including snapshot 1, "as
installed".

## Limits

- "Boot succeeded" means `boot-complete.target`, not "the desktop works". A broken desktop is
  rolled back by hand (menu or agent). A boot that hangs, or stops in an emergency shell, only
  counts as failed if something reboots it (a watchdog, `panic=`). Those options are not set,
  because without an armed counter they would make a reboot loop.
- Data under `/var` (except logs and the pacman cache) goes back with the system: for example
  NetworkManager connections made after the snapshot, or databases in `/var/lib`.
- Each distinct kernel or initramfs costs ESP space (44–52 MB per kernel, ~15 MB per
  initramfs on aarch64; measured: two kernels and two initramfs, 120 MB). If the ESP is full, the snapshot is still taken but gets no boot entry and cannot be
  rolled back to. That is why the ESP is 1 GiB.
- A snapshot costs nothing when taken. It then holds on to the blocks the system has since
  replaced, so an old one costs about the size of everything updated after it. Measured after a
  kernel update, a package install and removal, and two rollbacks: 12 KB to 780 KB exclusive per
  snapshot, plus the old kernel's modules (shared by the snapshots that have them).

## Tested

In a QEMU `virt` VM with EDK2 UEFI (as UTM uses) and a btrfs image built by `build-image.sh`
(desktop packages left out): a snapshot boot (read-only, overlay, clean "running", pacman
refused); a kernel update through pacman (7.1.6 → 7.3.7: the counter armed, then cleared by a
good boot); removing greetd on purpose, then picking the pre-update snapshot in the boot menu
and rolling back (greetd and the earlier package back, pacman lock gone, old `@` deleted after the
reboot); booting the pre-kernel-update snapshot (7.1.6 kernel, 7.1.6 modules load) and rolling
back to it; the system's entry marked failed (`iskra+0-3.conf`), after which systemd-boot started
the newest snapshot with no key pressed; restoring a file from a `/home` snapshot; `--json` output
and errors.
