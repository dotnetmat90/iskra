#!/bin/bash
# Iskra Linux: Arch Linux ARM + cosmic-comp (Rust) with Iskra's panel, agent API and dictation, as a
# disk for UTM (arm64, UEFI). No Qt and no C++ desktop: compositor, shell and tools are Rust.
# Run on an arm64 Linux machine with root (sudo): ./build-image.sh <ArchLinuxARM-aarch64.tar.gz> <out.img>
# Needs: losetup sfdisk mkfs.vfat mkfs.btrfs bsdtar arch-chroot. See docs/LINUX-DESKTOP.md.
set -euo pipefail
TARBALL=$(realpath "$1"); OUT=$(realpath -m "$2"); SIZE=${SIZE:-16G}
HERE=$(cd "$(dirname "$0")" && pwd); REPO=$(dirname "$HERE")
MNT=$(mktemp -d)

rm -f "$OUT"; truncate -s "$SIZE" "$OUT"
printf 'label: gpt\nsize=1GiB, type=U, name=ESP\ntype=L, name=root\n' | sfdisk -q "$OUT"
# One loop device per partition, by offset (some VMs, e.g. OrbStack, make no /dev/loopNpM).
part() { sfdisk -J "$OUT" | python3 -c "import json,sys;p=json.load(sys.stdin)['partitiontable']['partitions'][$1];print(p['start']*512,p['size']*512)"; }
read -r O1 S1 < <(part 0); read -r O2 S2 < <(part 1)
ESP=$(losetup -f --show -o "$O1" --sizelimit "$S1" "$OUT")
ROOT=$(losetup -f --show -o "$O2" --sizelimit "$S2" "$OUT")
cleanup() { umount -R "$MNT" 2>/dev/null || true; losetup -d "$ESP" "$ROOT" 2>/dev/null || true; }
trap cleanup EXIT
mkfs.vfat -F32 -n ESP "$ESP" >/dev/null
# btrfs with subvolumes, for a snapshot before every update and rollback (docs/ROLLBACK.md):
# @ is the system; /home, /var/log and pacman's cache are left out of its snapshots.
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
bsdtar -xpf "$TARBALL" -C "$MNT" 2>/dev/null || true  # vfat /boot cannot keep owners
chmod 755 "$MNT"  # the tarball leaves / at 555

# Our files: the session, key bindings, wallpaper, COSMIC apps in Iskra's colours.
# Owned by root, and without touching the modes of /, /etc or /usr.
tar -C "$HERE/files" --owner=0 --group=0 -cf - . | tar -C "$MNT" --no-overwrite-dir -xpf -
# As user settings: /usr/share/cosmic holds the packages' own defaults (pacman refuses to overwrite).
# The sources: the panel laid out as in the cookbook (its Cargo.toml patches by relative path),
# the agent API and dictation as they are.
B="$MNT/var/tmp/panel"; mkdir -p "$B/iskra-desktop"
cp -r "$REPO/apps/iskra-desktop" "$B/iskra-desktop/crate"; rm -rf "$B/iskra-desktop/crate/target"
for app in iskra-ai iskra-agent iskra-voice iskra-splash iskra-snap iskra-history iskra-run iskra-writer iskra-grid iskra-office-core iskra-install iskra-photos iskra-settings iskra-player iskra-pdf iskra-stage iskra-hw; do cp -r "$REPO/apps/$app" "$B/$app"; rm -rf "$B/$app/target"; done
ln -s ../iskra-ai "$B/iskra-desktop/iskra-ai"  # iskra-desktop's Cargo.toml depends on ../iskra-ai (a library, not built alone)
# Windows apps (docs/ISKRA-RUN.md): Iskra Run opens .exe/.msi files; Hangover (Wine) is built below.
install -Dm644 "$REPO/apps/iskra-run/data/org.iskra.Run.desktop" "$MNT/usr/share/applications/org.iskra.Run.desktop"
install -Dm644 "$REPO/apps/iskra-settings/data/org.iskra.Settings.desktop" "$MNT/usr/share/applications/org.iskra.Settings.desktop"
# Drivers (iskra-hw): Settings opens it; on ARM there is nothing to choose, so no service or firmware.
install -Dm644 "$REPO/apps/iskra-hw/data/org.iskra.Drivers.desktop" "$MNT/usr/share/applications/org.iskra.Drivers.desktop"
# Photos, Player, PDF (pure Rust; Player and PDF include iskra-photos/src/{ipc,style,ai}.rs by relative path).
for d in iskra-photos/data/org.iskra.Photos iskra-player/data/org.iskra.Player iskra-pdf/data/org.iskra.PDF iskra-writer/data/org.iskra.Writer iskra-stage/data/org.iskra.Stage iskra-grid/data/org.iskra.Grid; do
    install -Dm644 "$REPO/apps/$d.desktop" "$MNT/usr/share/applications/${d##*/}.desktop"; done
install -Dm644 "$HERE/hangover/PKGBUILD" "$B/hangover/PKGBUILD"
ln -s crate/src "$B/iskra-desktop/src"  # iskra-agent includes the launcher's runner.rs
git clone -q https://github.com/jackpot51/softbuffer.git "$B/iskra-desktop/source"
git -C "$B/iskra-desktop/source" checkout -q 204aaffafc63cdc71232dcff3b30bd4891391595
patch -d "$B/iskra-desktop/source" -p1 -s < "$REPO/linux/patches/softbuffer-argb.patch"
# PKGCACHE=<dir>: keep the downloaded packages there for the next build (slow mirrors).
if [ -n "${PKGCACHE:-}" ]; then mkdir -p "$PKGCACHE" "$MNT/var/cache/iskra-pkg"; mount --bind "$PKGCACHE" "$MNT/var/cache/iskra-pkg"; fi
ROOT_UUID=$(blkid -s UUID -o value "$ROOT"); ESP_UUID=$(blkid -s UUID -o value "$ESP")

arch-chroot "$MNT" /bin/bash -e <<EOF
pacman-key --init >/dev/null; pacman-key --populate archlinuxarm >/dev/null
C=\$([ -d /var/cache/iskra-pkg ] && echo --cachedir=/var/cache/iskra-pkg)
# Three tries: a mirror may stall; what was downloaded stays.
for try in 1 2 3; do pacman -Syu \$C --noconfirm --needed \
    cosmic-comp cosmic-bg greetd cosmic-greeter cosmic-osd cosmic-idle \
    pipewire pipewire-pulse wireplumber \
    chromium cosmic-terminal cosmic-files cosmic-text-editor cosmic-settings cosmic-workspaces cosmic-notifications cosmic-launcher cosmic-screenshot \
    inter-font ttf-jetbrains-mono ttf-carlito ttf-caladea hunspell-pl hunspell-en_us ttf-liberation noto-fonts noto-fonts-emoji papirus-icon-theme adwaita-icon-theme \
    mesa vulkan-swrast spice-vdagent qemu-guest-agent networkmanager \
    sudo polkit xdg-user-dirs btrfs-progs \
    zram-generator uutils-coreutils sudo-rs ntpd-rs fish starship ripgrep fd bat eza zoxide bottom ouch helix && break
    [ \$try = 3 ] && exit 1
done

# Build the panel, the agent API and dictation here (same libraries as they run with), then drop
# the toolchain.
pacman -S \$C --noconfirm --needed --asdeps rust pkgconf git
for crate in iskra-desktop/crate iskra-agent iskra-voice iskra-splash iskra-snap iskra-history iskra-run iskra-writer iskra-grid iskra-install iskra-settings iskra-photos iskra-player iskra-pdf iskra-stage iskra-hw; do
    CARGO_HOME=/var/tmp/cargo CARGO_NET_RETRY=10 CARGO_NET_GIT_FETCH_WITH_CLI=true cargo build -q --release --manifest-path /var/tmp/panel/\$crate/Cargo.toml \
        --target-dir /var/tmp/panel/target
done
install -Dm755 -t /usr/bin /var/tmp/panel/target/release/{iskra-desktop,iskra-agent,iskra-voice,iskra-splash,iskra-snap,iskra-history,iskra-run,iskra-writer,iskra-grid,iskra-install,iskra-settings,iskra-photos,iskra-player,iskra-pdf,iskra-stage,iskra-hw}
# Hangover: Wine with FEX/box64 (Arch Linux ARM has no Wine), from linux/hangover/PKGBUILD.
# makepkg will not run as root: a throwaway user builds it.
pacman -S \$C --noconfirm --needed --asdeps llvm fakeroot
useradd -r -d /var/tmp/panel/hangover hb; chown -R hb /var/tmp/panel/hangover
su hb -s /bin/sh -c "cd /var/tmp/panel/hangover && makepkg --nodeps >/dev/null"
pacman -U \$C --noconfirm /var/tmp/panel/hangover/hangover-bin-*.pkg.tar.*
userdel hb
rm -rf /var/tmp/panel /var/tmp/cargo
pacman -Rns --noconfirm rust pkgconf git llvm fakeroot >/dev/null
pacman -Scc --noconfirm >/dev/null

# Safer than the stock image: no default "alarm"/"root" logins.
userdel -r alarm 2>/dev/null || true
passwd -l root
# iskra-agent's pointer is a uinput device (etc/udev/rules.d/70-iskra-agent.rules).
groupadd -r iskra-agent
useradd -m -G wheel,iskra-agent -s /usr/bin/fish iskra
passwd -d iskra  # empty: set one with passwd on first login (docs/LINUX-DESKTOP.md)
echo '%wheel ALL=(ALL:ALL) ALL' > /etc/sudoers.d/wheel; chmod 440 /etc/sudoers.d/wheel
# Rust tools as the defaults (docs/LINUX-DESKTOP.md): sudo is sudo-rs (same sudoers and PAM; GNU
# sudo stays as the fallback), fish for new users, uutils at fish's prompt (etc/fish/conf.d).
ln -sf /usr/bin/sudo-rs /usr/local/bin/sudo; ln -sf /usr/bin/visudo-rs /usr/local/bin/visudo
useradd -D -s /usr/bin/fish >/dev/null
echo iskra > /etc/hostname
# Polish too: Iskra Run's "Polish language" starts Windows apps with LANG=pl_PL.UTF-8.
sed -i -e "s/^#en_US.UTF-8/en_US.UTF-8/" -e "s/^#pl_PL.UTF-8/pl_PL.UTF-8/" /etc/locale.gen; locale-gen >/dev/null
cat >> /etc/fstab <<F
UUID=$ROOT_UUID / btrfs rw,$BTRFS_OPTS 0 0
UUID=$ROOT_UUID /home btrfs subvol=@home,$BTRFS_OPTS 0 0
UUID=$ROOT_UUID /var/log btrfs subvol=@var_log,$BTRFS_OPTS 0 0
UUID=$ROOT_UUID /var/cache/pacman btrfs subvol=@pkg,$BTRFS_OPTS 0 0
UUID=$ROOT_UUID /.snapshots btrfs subvol=@snapshots,$BTRFS_OPTS 0 0
UUID=$ESP_UUID /boot vfat rw,fmask=0077,dmask=0077 0 2
F

# The icon theme the panel reads (icons.rs: /usr/share/icons/Iskra/64/apps).
mkdir -p /usr/share/icons/Iskra/64
cp -rL /usr/share/icons/Papirus/64x64/apps /usr/share/icons/Iskra/64/

systemctl enable iskra-splash greetd cosmic-greeter-daemon NetworkManager spice-vdagentd qemu-guest-agent ntpd-rs
systemctl disable systemd-timesyncd 2>/dev/null || true  # ntpd-rs keeps the time
# NetworkManager runs the network: the base image's systemd-networkd would manage the same link (docs/MEMORY.md).
systemctl disable systemd-networkd systemd-networkd.socket systemd-networkd-wait-online systemd-network-generator 2>/dev/null || true
bootctl install --esp-path=/boot --no-variables >/dev/null
cat > /boot/loader/loader.conf <<L
timeout 0
L
cat > /boot/loader/entries/iskra.conf <<L
title Iskra Linux
linux /Image
initrd /initramfs-linux.img
sort-key iskra
options root=UUID=$ROOT_UUID rootflags=subvol=@ rw quiet loglevel=3 vt.global_cursor_default=0 video=Virtual-1:2560x1600@60
L
EOF

# Snapshots and rollback (docs/ROLLBACK.md), after the build so its pacman hook does not run in it:
# the hooks, the hourly /home snapshot, an initramfs that can boot a snapshot, and snapshot 1,
# the system as installed.
tar -C "$HERE/rollback/files" --owner=0 --group=0 -cf - . | tar -C "$MNT" --no-overwrite-dir -xpf -
arch-chroot "$MNT" /bin/bash -e <<'EOF'
systemctl enable iskra-snap-home.timer
mkinitcpio -P >/dev/null
iskra-snap create --desc "as installed"
umount /run/iskra-snap/top
EOF
echo "done: $OUT"
