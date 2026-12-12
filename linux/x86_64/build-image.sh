#!/bin/bash
# Iskra Linux, x86_64 edition: the same desktop as linux/build-image.sh (cosmic-comp, Iskra's panel,
# agent API, dictation) on Arch Linux x86_64, where Windows apps run natively with Wine, through
# Iskra Run (apps/iskra-run). A disk for UTM/QEMU or a PC (x86_64, UEFI).
#
# Run as root on Linux: ./build-image.sh <archlinux-bootstrap-x86_64.tar.zst> <out.img>
# On an x86_64 host it runs natively; on an arm64 host (e.g. OrbStack on Apple silicon) the chroot
# runs through binfmt (Rosetta or qemu-user), slower but the same result.
# The bootstrap tarball: https://geo.mirror.pkgbuild.com/iso/latest/ (check it against sha256sums.txt).
# Needs: losetup sfdisk mkfs.vfat mkfs.btrfs bsdtar arch-chroot. See docs/ISKRA-RUN.md.
#
# Kept apart from linux/build-image.sh only while the ARM script changes daily; what differs is
# marked "x86_64:" so the two can become one script with an ARCH switch.
set -euo pipefail
TARBALL=$(realpath "$1"); OUT=$(realpath -m "$2"); SIZE=${SIZE:-16G}
HERE=$(cd "$(dirname "$0")" && pwd); LINUX=$(dirname "$HERE"); REPO=$(dirname "$LINUX")
MNT=$(mktemp -d)

rm -f "$OUT"; truncate -s "$SIZE" "$OUT"
# x86_64: a 1 GiB ESP as linux/build-image.sh: snapshot kernels live there (docs/ROLLBACK.md).
printf 'label: gpt\nsize=1GiB, type=U, name=ESP\ntype=L, name=root\n' | sfdisk -q "$OUT"
part() { sfdisk -J "$OUT" | python3 -c "import json,sys;p=json.load(sys.stdin)['partitiontable']['partitions'][$1];print(p['start']*512,p['size']*512)"; }
read -r O1 S1 < <(part 0); read -r O2 S2 < <(part 1)
ESP=$(losetup -f --show -o "$O1" --sizelimit "$S1" "$OUT")
ROOT=$(losetup -f --show -o "$O2" --sizelimit "$S2" "$OUT")
cleanup() { umount -R "$MNT" 2>/dev/null || true; losetup -d "$ESP" "$ROOT" 2>/dev/null || true; }
trap cleanup EXIT
mkfs.vfat -F32 -n ESP "$ESP" >/dev/null
# x86_64: btrfs with subvolumes as linux/build-image.sh, for snapshots and rollback (docs/ROLLBACK.md).
mkfs.btrfs -q -L iskra "$ROOT"
mount "$ROOT" "$MNT"
for sv in @ @home @var_log @pkg @snapshots; do btrfs -q subvolume create "$MNT/$sv"; done
umount "$MNT"
BTRFS_OPTS=noatime,compress=zstd:1
mount -o "subvol=@,$BTRFS_OPTS" "$ROOT" "$MNT"
mkdir -p "$MNT"/{boot,home,var/log,var/cache/pacman,.snapshots}
mount "$ESP" "$MNT/boot"
mount -o "subvol=@home,$BTRFS_OPTS" "$ROOT" "$MNT/home"
mount -o "subvol=@var_log,$BTRFS_OPTS" "$ROOT" "$MNT/var/log"
mount -o "subvol=@pkg,$BTRFS_OPTS" "$ROOT" "$MNT/var/cache/pacman"
mount -o "subvol=@snapshots,$BTRFS_OPTS" "$ROOT" "$MNT/.snapshots"
# x86_64: the bootstrap tarball has everything under root.x86_64/.
bsdtar -xpf "$TARBALL" -C "$MNT" --strip-components=1
chmod 755 "$MNT"
# x86_64: the bootstrap's mirror list is all comments.
sed -i 's|^#Server = https://geo.mirror.pkgbuild.com|Server = https://geo.mirror.pkgbuild.com|' "$MNT/etc/pacman.d/mirrorlist"

tar -C "$LINUX/files" --owner=0 --group=0 -cf - . | tar -C "$MNT" --no-overwrite-dir -xpf -
# As linux/build-image.sh: /usr/share/cosmic is the packages' (pacman refuses to overwrite it).
B="$MNT/var/tmp/panel"; mkdir -p "$B/iskra-desktop"
cp -r "$REPO/apps/iskra-desktop" "$B/iskra-desktop/crate"; rm -rf "$B/iskra-desktop/crate/target"
ln -s crate/src "$B/iskra-desktop/src"  # iskra-agent includes the launcher's runner.rs from there
# As linux/build-image.sh.
for app in iskra-ai iskra-agent iskra-voice iskra-splash iskra-snap iskra-history iskra-run iskra-writer iskra-install iskra-photos iskra-settings iskra-player iskra-pdf iskra-stage iskra-hw; do cp -r "$REPO/apps/$app" "$B/$app"; rm -rf "$B/$app/target"; done
ln -s ../iskra-ai "$B/iskra-desktop/iskra-ai"  # iskra-desktop's Cargo.toml depends on ../iskra-ai (a library, not built alone)
git clone -q https://github.com/jackpot51/softbuffer.git "$B/iskra-desktop/source"
git -C "$B/iskra-desktop/source" checkout -q 204aaffafc63cdc71232dcff3b30bd4891391595
patch -d "$B/iskra-desktop/source" -p1 -s < "$REPO/linux/patches/softbuffer-argb.patch"
install -Dm644 "$REPO/apps/iskra-run/data/org.iskra.Run.desktop" "$MNT/usr/share/applications/org.iskra.Run.desktop"
# x86_64: graphics drivers for PCs (docs/GPU.md): iskra-hw picks them from the PCI IDs.
install -Dm644 "$REPO/apps/iskra-settings/data/org.iskra.Settings.desktop" "$MNT/usr/share/applications/org.iskra.Settings.desktop"
install -Dm644 "$REPO/apps/iskra-hw/data/org.iskra.Drivers.desktop" "$MNT/usr/share/applications/org.iskra.Drivers.desktop"
install -Dm644 "$REPO/apps/iskra-hw/data/iskra-hw.service" "$MNT/etc/systemd/system/iskra-hw.service"
# Photos, Player, PDF (Player and PDF include iskra-photos/src/{ipc,style,ai}.rs by relative path).
# Writer's .desktop and the default apps (etc/xdg/mimeapps.list) come with linux/files.
for d in iskra-photos/data/org.iskra.Photos iskra-player/data/org.iskra.Player iskra-pdf/data/org.iskra.PDF iskra-writer/data/org.iskra.Writer iskra-stage/data/org.iskra.Stage; do
    install -Dm644 "$REPO/apps/$d.desktop" "$MNT/usr/share/applications/${d##*/}.desktop"; done
ROOT_UUID=$(blkid -s UUID -o value "$ROOT"); ESP_UUID=$(blkid -s UUID -o value "$ESP")

arch-chroot "$MNT" /bin/bash -e <<EOF
# x86_64: pacman's Landlock sandbox fails on kernels without Landlock (OrbStack's, for one).
P="pacman --disable-sandbox"
pacman-key --init >/dev/null; pacman-key --populate archlinux >/dev/null
# Wine's own wine.desktop opens any .exe without asking (Iskra Run asks first): never installed.
sed -i "s|^#NoExtract *=.*|NoExtract = usr/share/applications/wine.desktop|" /etc/pacman.conf
# x86_64: the bootstrap has no kernel; linux + mkinitcpio, and the Intel/AMD microcode for PCs.
\$P -Syu --noconfirm --needed \
    linux mkinitcpio intel-ucode amd-ucode btrfs-progs \
    cosmic-comp cosmic-bg greetd cosmic-greeter cosmic-osd cosmic-idle \
    pipewire pipewire-pulse wireplumber \
    chromium cosmic-terminal cosmic-files cosmic-text-editor cosmic-settings \
    inter-font ttf-jetbrains-mono ttf-carlito ttf-caladea hunspell-pl hunspell-en_us ttf-liberation noto-fonts noto-fonts-emoji papirus-icon-theme adwaita-icon-theme \
    mesa vulkan-swrast spice-vdagent \
    linux-firmware vulkan-radeon vulkan-intel vulkan-nouveau intel-media-driver qemu-guest-agent networkmanager \
    sudo polkit xdg-user-dirs \
    cosmic-workspaces cosmic-notifications cosmic-launcher cosmic-screenshot zram-generator sof-firmware wireless-regdb \
    wine wine-mono wine-gecko xorg-xwayland

\$P -S --noconfirm --needed --asdeps rust pkgconf
for crate in iskra-desktop/crate iskra-agent iskra-voice iskra-splash iskra-snap iskra-history iskra-run iskra-writer iskra-install iskra-photos iskra-settings iskra-player iskra-pdf iskra-stage iskra-hw; do
    CARGO_HOME=/var/tmp/cargo cargo build -q --release --manifest-path /var/tmp/panel/\$crate/Cargo.toml \
        --target-dir /var/tmp/panel/target
done
install -Dm755 -t /usr/bin /var/tmp/panel/target/release/{iskra-desktop,iskra-agent,iskra-voice,iskra-splash,iskra-snap,iskra-history,iskra-run,iskra-writer,iskra-install,iskra-photos,iskra-settings,iskra-player,iskra-pdf,iskra-stage,iskra-hw}
rm -rf /var/tmp/panel /var/tmp/cargo
\$P -Rns --noconfirm rust pkgconf >/dev/null
\$P -Scc --noconfirm >/dev/null
# x86_64: NVIDIA's driver is not installed (it would shut nouveau out on every other PC), only
# downloaded, matching this kernel: iskra-hw installs it offline where the GPU wants it.
mkdir -p /var/lib/iskra-hw/pkg
\$P -Sw --noconfirm --cachedir /var/lib/iskra-hw/pkg nvidia-open nvidia-utils >/dev/null
# Double-click on .exe/.msi opens Iskra Run (not Wine's own "wine" handler): linux/files'
# etc/xdg/mimeapps.list, shared with linux/build-image.sh.
update-desktop-database -q /usr/share/applications

userdel -r alarm 2>/dev/null || true
passwd -l root
groupadd -r iskra-agent
useradd -m -G wheel,iskra-agent -s /bin/bash iskra
passwd -d iskra
echo '%wheel ALL=(ALL:ALL) ALL' > /etc/sudoers.d/wheel; chmod 440 /etc/sudoers.d/wheel
echo iskra > /etc/hostname
# x86_64: the bootstrap has no time zone or keymap, and systemd-firstboot would ask for them at
# the first boot, on the console, before the desktop.
# systemd-firstboot traps under Rosetta (OrbStack); these are its two effects.
ln -sf ../usr/share/zoneinfo/UTC /etc/localtime
echo KEYMAP=us > /etc/vconsole.conf
# Polish too, for Iskra Run's "Polish language" (Windows apps read LANG).
sed -i -e "s/^#en_US.UTF-8/en_US.UTF-8/" -e "s/^#pl_PL.UTF-8/pl_PL.UTF-8/" /etc/locale.gen; locale-gen >/dev/null
cat >> /etc/fstab <<F
UUID=$ROOT_UUID / btrfs rw,$BTRFS_OPTS 0 0
UUID=$ROOT_UUID /home btrfs subvol=@home,$BTRFS_OPTS 0 0
UUID=$ROOT_UUID /var/log btrfs subvol=@var_log,$BTRFS_OPTS 0 0
UUID=$ROOT_UUID /var/cache/pacman btrfs subvol=@pkg,$BTRFS_OPTS 0 0
UUID=$ROOT_UUID /.snapshots btrfs subvol=@snapshots,$BTRFS_OPTS 0 0
UUID=$ESP_UUID /boot vfat rw,fmask=0077,dmask=0077 0 2
F

mkdir -p /usr/share/icons/Iskra/64
cp -rL /usr/share/icons/Papirus/64x64/apps /usr/share/icons/Iskra/64/

systemctl enable iskra-splash iskra-hw greetd cosmic-greeter-daemon NetworkManager spice-vdagentd qemu-guest-agent systemd-timesyncd
# x86_64: an initramfs for any PC (every storage driver), not only for the build machine
# (autodetect); no kms either (the GPU modules and their 200 MB of firmware load from the root).
# -p linux would ignore -S. iskra-hw.service makes one that fits the PC at its first boot.
mkinitcpio -k \$(ls /usr/lib/modules) -S autodetect,kms -g /boot/initramfs-linux.img >/dev/null
bootctl install --esp-path=/boot --no-variables >/dev/null
cat > /boot/loader/loader.conf <<L
default iskra.conf
timeout 0
L
# x86_64: vmlinuz-linux. One initrd line: the microcode is in the initramfs (mkinitcpio's microcode
# hook), and iskra-snap needs exactly one.
cat > /boot/loader/entries/iskra.conf <<L
title Iskra Linux (x86_64)
linux /vmlinuz-linux
initrd /initramfs-linux.img
options root=UUID=$ROOT_UUID rootflags=subvol=@ rw quiet loglevel=3
L
EOF

# Snapshots and rollback (docs/ROLLBACK.md), after the build so its pacman hook does not run in it:
# the hooks, the hourly /home snapshot, and snapshot 1, the system as installed.
tar -C "$LINUX/rollback/files" --owner=0 --group=0 -cf - . | tar -C "$MNT" --no-overwrite-dir -xpf -
arch-chroot "$MNT" /bin/bash -e <<'EOF'
systemctl enable iskra-snap-home.timer
# x86_64: not mkinitcpio -P (that initramfs would fit only the build machine): the generic one
# again, now that the rollback files (the initramfs hook) are in place.
mkinitcpio -k $(ls /usr/lib/modules) -S autodetect,kms -g /boot/initramfs-linux.img >/dev/null
iskra-snap create --desc "as installed"
umount /run/iskra-snap/top
EOF
echo "done: $OUT"
