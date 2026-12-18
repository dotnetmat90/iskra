#!/bin/bash
# Iskra Linux live medium: boots straight into the desktop as the live user "iskra" and opens the
# installer (apps/iskra-install). A raw UEFI disk image: a USB stick (dd) or a UTM removable drive.
#
#   sudo linux/build-live.sh <ArchLinuxARM-aarch64.tar.gz> <live.img>   build the system first (build-image.sh)
#   sudo linux/build-live.sh <image from build-image.sh> <live.img>     reuse one (copied, the original is untouched)
#
# The system is the one build-image.sh makes, unchanged; what makes it live is only the boot entry:
# @ is made read-only and booted with a RAM overlay (systemd.volatile=overlay, as iskra-snap boots
# snapshots), fstab=no and systemd.gpt_auto=0, so the medium is never written. The installer copies that read-only @
# with btrfs send. iskra-live.service (only with iskra.live on the command line) gives the live
# user a home and passwordless root. Architecture-neutral: the kernel and initrd lines are taken
# from the image's own boot entry. Docs: docs/INSTALL.md.
#
# ISKRA_INSTALL=<binary>: put this iskra-install into an image that was built without it.
set -euo pipefail
IN=$(realpath "$1"); OUT=$(realpath -m "$2")
HERE=$(cd "$(dirname "$0")" && pwd); REPO=$(dirname "$HERE")
MNT=$(mktemp -d)

case "$IN" in
    *.img|*.raw) rm -f "$OUT"; cp --reflink=auto --sparse=always "$IN" "$OUT" ;;
    *) bash "$HERE/build-image.sh" "$IN" "$OUT" ;;  # not executable in git
esac
part() { sfdisk -J "$OUT" | python3 -c "import json,sys;p=json.load(sys.stdin)['partitiontable']['partitions'][$1];print(p['start']*512,p['size']*512)"; }
read -r O1 S1 < <(part 0); read -r O2 S2 < <(part 1)
ESP=$(losetup -f --show -o "$O1" --sizelimit "$S1" "$OUT")
ROOT=$(losetup -f --show -o "$O2" --sizelimit "$S2" "$OUT")
cleanup() { umount -R "$MNT" 2>/dev/null || true; losetup -d "$ESP" "$ROOT" 2>/dev/null || true; rmdir "$MNT"; }
trap cleanup EXIT
mount -o subvolid=5 "$ROOT" "$MNT"
S="$MNT/@"

# The session files as they are now (session-start opens the installer on the live medium), the
# live service, and the installer if the image was built without it.
tar -C "$HERE/files" --owner=0 --group=0 -cf - . | tar -C "$S" --no-overwrite-dir -xpf -
tar -C "$HERE/live/files" --owner=0 --group=0 -cf - . | tar -C "$S" --no-overwrite-dir -xpf -
ln -sf /usr/lib/systemd/system/iskra-live.service "$S/etc/systemd/system/multi-user.target.wants/iskra-live.service"
install -Dm644 "$REPO/apps/iskra-install/data/org.iskra.Install.desktop" "$S/usr/share/applications/org.iskra.Install.desktop"
if [ -n "${ISKRA_INSTALL:-}" ]; then install -Dm755 "$ISKRA_INSTALL" "$S/usr/bin/iskra-install"; fi
[ -x "$S/usr/bin/iskra-install" ] || { echo "no /usr/bin/iskra-install in the image: build it (ib iskra-install) and set ISKRA_INSTALL" >&2; exit 1; }

# x86_64: Secure Boot (docs/SECURE-BOOT.md). shim starts systemd-boot and the kernel signed with the
# live key: ISKRA_SB_KEYS=<folder with db.key, db.crt, db.der> for a release, else a test key made
# once next to the output and reused. Its certificate goes on the ESP as ISKRA.cer, for MokManager's
# "Enroll key from disk". The key never enters the image: it is on a tmpfs while signing.
if [ -f "$S/usr/share/iskra/secureboot/shimx64.efi" ]; then
    K=${ISKRA_SB_KEYS:-$(dirname "$OUT")/iskra-sb-live-test}
    if [ ! -f "$K/db.key" ]; then
        bash "$HERE/files/usr/bin/iskra-secureboot" keygen "$K" "Iskra Linux live (test key)"
        echo "build-live.sh: made a TEST key in $K; set ISKRA_SB_KEYS for a release" >&2
    fi
    mount "$ESP" "$S/boot"
    mkdir -p "$S/mnt/iskra-sb"; mount -t tmpfs -o mode=700 tmpfs "$S/mnt/iskra-sb"
    cp "$K/db.key" "$K/db.crt" "$S/mnt/iskra-sb/"
    arch-chroot "$S" env ISKRA_SB_KEYS=/mnt/iskra-sb ISKRA_ESP=/boot iskra-secureboot sign
    cp "$K/db.der" "$S/boot/ISKRA.cer"
    umount "$S/mnt/iskra-sb" "$S/boot"; rmdir "$S/mnt/iskra-sb"
fi

# The image's snapshot 1 is of no use on a live medium; the installer takes its own.
for s in "$MNT"/@snapshots/*; do
    [ -d "$s" ] && btrfs -q subvolume delete "$s"
done
rm -f "$MNT"/@snapshots/*.json
# Nor is pacman's download cache (over 1 GiB): the installer starts @pkg empty.
rm -rf "$MNT"/@pkg/pkg/*
btrfs property set -ts "$S" ro true
umount "$MNT"

# (Before the shrink: ROOT, a loop device of the old size, no longer probes after the image is cut.)
ROOT_UUID=$(blkid -s UUID -o value "$ROOT")
# Small enough for a stick: the file system shrinks to what it holds plus 2 GiB (the RAM overlay
# takes the writes), then the root partition (the last one) and the image follow, and the GPT's
# backup header moves to the new end. Why 2: btrfs cannot shrink below its allocated chunks, and
# half-empty data chunks and duplicated metadata are more than 1 GiB over what is used.
mount "$ROOT" "$MNT"
USED=$(btrfs filesystem usage -b "$MNT" | awk '/^ *Used:/{print $2; exit}')
NEW=$(( (USED + (2 << 30)) / (1 << 20) + 1 ))   # MiB
btrfs -q filesystem resize ${NEW}m "$MNT"
umount "$MNT"
echo ", $(( NEW * 2048 ))" | sfdisk -q --no-reread --no-tell-kernel --wipe never --wipe-partitions never -N 2 "$OUT"
TABLE=$(sfdisk -d "$OUT" | grep -v '^last-lba')
truncate -s $(( O2 + NEW * (1 << 20) + (1 << 20) )) "$OUT"   # + 1 MiB for the backup GPT
echo "$TABLE" | sfdisk -q --no-reread --no-tell-kernel --wipe never --wipe-partitions never "$OUT"   # writes both headers for the new end

# Boot: one entry, the live system. Kernel and initrd as the image's own entry has them.
mount "$ESP" "$MNT"
MAIN=$(compgen -G "$MNT/loader/entries/iskra.conf" || compgen -G "$MNT/loader/entries/iskra+*.conf" | head -1)
KERNEL=$(grep -E '^(linux|initrd) ' "$MAIN")
rm -rf "$MNT"/loader/entries/* "$MNT/iskra-snap"
cat > "$MNT/loader/loader.conf" <<L
timeout 3
L
cat > "$MNT/loader/entries/iskra-live.conf" <<L
title Iskra Linux (live, install)
$KERNEL
sort-key iskra
options root=UUID=$ROOT_UUID rootflags=subvol=@ ro systemd.volatile=overlay systemd.mask=systemd-remount-fs.service fstab=no systemd.gpt_auto=0 iskra.live quiet loglevel=3 vt.global_cursor_default=0 video=Virtual-1:2560x1600@60
L
umount "$MNT"
echo "done: $OUT"
