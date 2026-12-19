#!/bin/bash
# Iskra Linux: cosmic-comp (Rust) with Iskra's panel, agent API and dictation, as a disk image.
# No Qt and no C++ desktop: compositor, shell and tools are Rust. Two editions, one script:
#   aarch64: Arch Linux ARM, a disk for UTM (arm64, UEFI); Windows apps through Hangover (FEX/box64).
#   x86_64:  Arch Linux, a disk for QEMU or a PC (UEFI); Windows apps run natively with Wine.
# Run as root (sudo) on Linux:
#   ./build-image.sh <ArchLinuxARM-aarch64.tar.gz | archlinux-bootstrap-x86_64.tar.zst> <out.img>
# The edition is the tarball's: ARCH=aarch64 or ARCH=x86_64 says it when its name does not
# (linux/x86_64/build-image.sh is this script with ARCH=x86_64). What differs between the two is
# marked "x86_64:" or "aarch64:"; everything else is shared.
# An x86_64 image builds natively on an x86_64 host; on an arm64 host (e.g. OrbStack on Apple
# silicon) the chroot runs through binfmt (Rosetta or qemu-user): slower, the same result.
# The x86_64 bootstrap tarball: https://geo.mirror.pkgbuild.com/iso/latest/ (check it against sha256sums.txt).
# Needs: losetup sfdisk mkfs.vfat mkfs.btrfs bsdtar arch-chroot. See docs/LINUX-DESKTOP.md, docs/ISKRA-RUN.md.
set -euo pipefail
TARBALL=$(realpath "$1"); OUT=$(realpath -m "$2"); SIZE=${SIZE:-16G}
case "${ARCH:-$TARBALL}" in
    *x86_64*|*x86-64*) ARCH=x86_64 ;;
    *aarch64*|*arm64*) ARCH=aarch64 ;;
    *) echo "build-image.sh: x86_64 or aarch64? Name it in the tarball's file name or set ARCH." >&2; exit 2 ;;
esac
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
if [ "$ARCH" = x86_64 ]; then
    # x86_64: the bootstrap tarball has everything under root.x86_64/, and its mirror list is all comments.
    bsdtar -xpf "$TARBALL" -C "$MNT" --strip-components=1
    sed -i 's|^#Server = https://geo.mirror.pkgbuild.com|Server = https://geo.mirror.pkgbuild.com|' "$MNT/etc/pacman.d/mirrorlist"
else
    bsdtar -xpf "$TARBALL" -C "$MNT" 2>/dev/null || true  # vfat /boot cannot keep owners
fi
chmod 755 "$MNT"  # the tarball leaves / at 555

# Our files: the session, key bindings, wallpaper, COSMIC apps in Iskra's colours.
# Owned by root, and without touching the modes of /, /etc or /usr.
tar -C "$HERE/files" --owner=0 --group=0 -cf - . | tar -C "$MNT" --no-overwrite-dir -xpf -
# x86_64: Secure Boot (docs/SECURE-BOOT.md). Fedora's shim, signed by Microsoft (UEFI CA 2011 and
# 2023), and its MokManager: iskra-secureboot puts them in front of systemd-boot. Pinned: the package's
# SHA-256 is checked before anything is unpacked.
if [ "$ARCH" = x86_64 ]; then
    SHIM_V=16.1-7 SHIM_SHA=0a119f3488e5da27ca55c1864ee8e131afa5ecf27689385ba09b805eb00dd608
    SHIM_RPM="${PKGCACHE:-/var/tmp}/shim-x64-$SHIM_V.x86_64.rpm"
    [ -f "$SHIM_RPM" ] || { mkdir -p "$(dirname "$SHIM_RPM")"; curl -sfL -o "$SHIM_RPM.part" "https://kojipkgs.fedoraproject.org/packages/shim/${SHIM_V%-*}/${SHIM_V#*-}/x86_64/shim-x64-$SHIM_V.x86_64.rpm" && mv "$SHIM_RPM.part" "$SHIM_RPM"; }
    echo "$SHIM_SHA  $SHIM_RPM" | sha256sum -c --quiet
    SHIM_T=$(mktemp -d); bsdtar -xf "$SHIM_RPM" -C "$SHIM_T"
    for f in shimx64.efi mmx64.efi; do install -Dm644 "$SHIM_T/usr/lib/efi/shim/$SHIM_V/EFI/fedora/$f" "$MNT/usr/share/iskra/secureboot/$f"; done
    rm -rf "$SHIM_T"
fi
# As user settings: /usr/share/cosmic holds the packages' own defaults (pacman refuses to overwrite).
# The sources: the panel laid out as in the cookbook (its Cargo.toml patches by relative path),
# the agent API and dictation as they are.
B="$MNT/var/tmp/panel"; mkdir -p "$B/iskra-desktop"
cp -r "$REPO/apps/iskra-desktop" "$B/iskra-desktop/crate"; rm -rf "$B/iskra-desktop/crate/target"
for app in iskra-ai iskra-agent iskra-voice iskra-splash iskra-snap iskra-history iskra-run iskra-writer iskra-grid iskra-office-core iskra-install iskra-photos iskra-settings iskra-player iskra-pdf iskra-stage iskra-hw; do cp -r "$REPO/apps/$app" "$B/$app"; rm -rf "$B/$app/target"; done
ln -s ../iskra-ai "$B/iskra-desktop/iskra-ai"  # iskra-desktop's Cargo.toml depends on ../iskra-ai (a library, not built alone)
# Windows apps (docs/ISKRA-RUN.md): Iskra Run opens .exe/.msi files; on aarch64 Hangover (Wine) is built below.
install -Dm644 "$REPO/apps/iskra-run/data/org.iskra.Run.desktop" "$MNT/usr/share/applications/org.iskra.Run.desktop"
install -Dm644 "$REPO/apps/iskra-settings/data/org.iskra.Settings.desktop" "$MNT/usr/share/applications/org.iskra.Settings.desktop"
# Drivers (iskra-hw): Settings opens it; on ARM there is nothing to choose, so no service or firmware.
install -Dm644 "$REPO/apps/iskra-hw/data/org.iskra.Drivers.desktop" "$MNT/usr/share/applications/org.iskra.Drivers.desktop"
# x86_64: graphics drivers for PCs (docs/GPU.md): iskra-hw picks them from the PCI IDs.
[ "$ARCH" = x86_64 ] && install -Dm644 "$REPO/apps/iskra-hw/data/iskra-hw.service" "$MNT/etc/systemd/system/iskra-hw.service"
# The power source cosmic-idle asks for (suspend on battery): iskra-hw power, on both editions.
install -Dm644 "$REPO/apps/iskra-hw/data/iskra-power.service" "$MNT/etc/systemd/system/iskra-power.service"
install -Dm644 "$REPO/apps/iskra-hw/data/iskra-upower.conf" "$MNT/usr/share/dbus-1/system.d/iskra-upower.conf"
# Photos, Player, PDF (pure Rust; Player and PDF include iskra-photos/src/{ipc,style,ai}.rs by relative path).
for d in iskra-photos/data/org.iskra.Photos iskra-player/data/org.iskra.Player iskra-pdf/data/org.iskra.PDF iskra-writer/data/org.iskra.Writer iskra-stage/data/org.iskra.Stage iskra-grid/data/org.iskra.Grid; do
    install -Dm644 "$REPO/apps/$d.desktop" "$MNT/usr/share/applications/${d##*/}.desktop"; done
[ "$ARCH" = aarch64 ] && install -Dm644 "$HERE/hangover/PKGBUILD" "$B/hangover/PKGBUILD"
ln -s crate/src "$B/iskra-desktop/src"  # iskra-agent includes the launcher's runner.rs
git clone -q https://github.com/jackpot51/softbuffer.git "$B/iskra-desktop/source"
git -C "$B/iskra-desktop/source" checkout -q 204aaffafc63cdc71232dcff3b30bd4891391595
patch -d "$B/iskra-desktop/source" -p1 -s < "$REPO/linux/patches/softbuffer-argb.patch"
# PKGCACHE=<dir>: keep the downloaded packages there for the next build (slow mirrors).
if [ -n "${PKGCACHE:-}" ]; then mkdir -p "$PKGCACHE" "$MNT/var/cache/iskra-pkg"; mount --bind "$PKGCACHE" "$MNT/var/cache/iskra-pkg"; fi
ROOT_UUID=$(blkid -s UUID -o value "$ROOT"); ESP_UUID=$(blkid -s UUID -o value "$ESP")

# What differs by edition, as text for the chroot scripts below ($C is the chroot's own variable).
if [ "$ARCH" = x86_64 ]; then
    PAC="pacman --disable-sandbox"  # pacman's Landlock sandbox fails on kernels without Landlock (OrbStack's, for one)
    KEYRING=archlinux
    # The bootstrap has no kernel: linux + mkinitcpio, the Intel/AMD microcode for PCs, GPU drivers and firmware.
    PACKAGES='linux mkinitcpio intel-ucode amd-ucode linux-firmware vulkan-radeon vulkan-intel vulkan-nouveau intel-media-driver sof-firmware wireless-regdb mokutil wine wine-mono wine-gecko xorg-xwayland'
    # Wine's own wine.desktop opens any .exe without asking (Iskra Run asks first): never installed.
    PRE='sed -i "s|^#NoExtract *=.*|NoExtract = usr/share/applications/wine.desktop|" /etc/pacman.conf'
    TOOLCHAIN='rust pkgconf'; CARGOENV=''
    # NVIDIA's driver is not installed (it would shut nouveau out on every other PC), only downloaded,
    # matching this kernel: iskra-hw installs it offline where the GPU wants it. Double-click on .exe/.msi
    # opens Iskra Run, not Wine's own "wine" handler (linux/files' etc/xdg/mimeapps.list).
    POST="mkdir -p /var/lib/iskra-hw/pkg
$PAC -Syw --noconfirm --cachedir /var/lib/iskra-hw/pkg nvidia-open nvidia-utils >/dev/null
update-desktop-database -q /usr/share/applications"
    HANGOVER=''; REMOVE='rust pkgconf'
    LOGIN_SHELL=/bin/bash; RUSTTOOLS=''
    # The bootstrap has no time zone or keymap, and systemd-firstboot would ask for them at the first boot,
    # on the console, before the desktop. systemd-firstboot traps under Rosetta (OrbStack); these are its two effects.
    LOCALE_SETUP='ln -sf ../usr/share/zoneinfo/UTC /etc/localtime
echo KEYMAP=us > /etc/vconsole.conf'
    SERVICES='iskra-splash iskra-hw iskra-power greetd cosmic-greeter-daemon NetworkManager spice-vdagentd qemu-guest-agent systemd-timesyncd'; NETWORKD=''
    # An initramfs for any PC (every storage driver), not only for the build machine (autodetect); no kms
    # either (the GPU modules and their 200 MB of firmware load from the root). -p linux would ignore -S.
    # iskra-hw.service makes one that fits the PC at its first boot.
    INITRAMFS='mkinitcpio -k $(ls /usr/lib/modules) -S autodetect,kms -g /boot/initramfs-linux.img >/dev/null'
    LOADER_CONF='default iskra.conf
timeout 0'
    # vmlinuz-linux. One initrd line: the microcode is in the initramfs (mkinitcpio's microcode hook),
    # and iskra-snap needs exactly one.
    ENTRY='title Iskra Linux (x86_64)
linux /vmlinuz-linux
initrd /initramfs-linux.img
options root=UUID='$ROOT_UUID' rootflags=subvol=@ rw quiet loglevel=3'
    # Not mkinitcpio -P (that initramfs would fit only the build machine): the generic one again,
    # now that the rollback files (the initramfs hook) are in place.
    INITRAMFS_LAST=$INITRAMFS
else
    PAC=pacman
    KEYRING=archlinuxarm
    PACKAGES='uutils-coreutils sudo-rs ntpd-rs fish starship ripgrep fd bat eza zoxide bottom ouch helix'
    PRE=''
    TOOLCHAIN='rust pkgconf git'; CARGOENV='CARGO_NET_RETRY=10 CARGO_NET_GIT_FETCH_WITH_CLI=true'
    POST=''
    # Hangover: Wine with FEX/box64 (Arch Linux ARM has no Wine), from linux/hangover/PKGBUILD.
    # makepkg will not run as root: a throwaway user builds it.
    HANGOVER='pacman -S $C --noconfirm --needed --asdeps llvm fakeroot
useradd -r -d /var/tmp/panel/hangover hb; chown -R hb /var/tmp/panel/hangover
su hb -s /bin/sh -c "cd /var/tmp/panel/hangover && makepkg --nodeps >/dev/null"
pacman -U $C --noconfirm /var/tmp/panel/hangover/hangover-bin-*.pkg.tar.*
userdel hb'
    REMOVE='rust pkgconf git llvm fakeroot'
    LOGIN_SHELL=/usr/bin/fish
    # Rust tools as the defaults (docs/LINUX-DESKTOP.md): sudo is sudo-rs (same sudoers and PAM; GNU
    # sudo stays as the fallback), fish for new users, uutils at fish's prompt (etc/fish/conf.d).
    RUSTTOOLS='ln -sf /usr/bin/sudo-rs /usr/local/bin/sudo; ln -sf /usr/bin/visudo-rs /usr/local/bin/visudo
useradd -D -s /usr/bin/fish >/dev/null'
    LOCALE_SETUP=''
    SERVICES='iskra-splash iskra-power greetd cosmic-greeter-daemon NetworkManager spice-vdagentd qemu-guest-agent ntpd-rs'
    # NetworkManager runs the network: the base image's systemd-networkd would manage the same link (docs/MEMORY.md).
    NETWORKD='systemctl disable systemd-timesyncd 2>/dev/null || true  # ntpd-rs keeps the time
systemctl disable systemd-networkd systemd-networkd.socket systemd-networkd-wait-online systemd-network-generator 2>/dev/null || true'
    INITRAMFS=''
    LOADER_CONF='timeout 0'
    ENTRY='title Iskra Linux
linux /Image
initrd /initramfs-linux.img
sort-key iskra
options root=UUID='$ROOT_UUID' rootflags=subvol=@ rw quiet loglevel=3 vt.global_cursor_default=0 video=Virtual-1:2560x1600@60'
    INITRAMFS_LAST='mkinitcpio -P >/dev/null'
fi

arch-chroot "$MNT" /bin/bash -e <<EOF
pacman-key --init >/dev/null; pacman-key --populate $KEYRING >/dev/null
C=\$([ -d /var/cache/iskra-pkg ] && echo --cachedir=/var/cache/iskra-pkg || true)  # "|| true": set -e would stop on a missing cache
$PRE
# Three tries: a mirror may stall; what was downloaded stays.
for try in 1 2 3; do $PAC -Syu \$C --noconfirm --needed \
    cosmic-comp cosmic-bg greetd cosmic-greeter cosmic-osd cosmic-idle \
    pipewire pipewire-pulse wireplumber \
    chromium cosmic-terminal cosmic-files cosmic-text-editor cosmic-settings cosmic-workspaces cosmic-notifications cosmic-launcher cosmic-screenshot \
    inter-font ttf-jetbrains-mono ttf-carlito ttf-caladea hunspell-pl hunspell-en_us ttf-liberation noto-fonts noto-fonts-emoji papirus-icon-theme adwaita-icon-theme \
    mesa vulkan-swrast spice-vdagent qemu-guest-agent networkmanager \
    sudo polkit xdg-user-dirs btrfs-progs \
    zram-generator $PACKAGES && break
    [ \$try = 3 ] && exit 1
done

# Build the panel, the agent API and dictation here (same libraries as they run with), then drop
# the toolchain.
$PAC -S \$C --noconfirm --needed --asdeps $TOOLCHAIN
for crate in iskra-desktop/crate iskra-agent iskra-voice iskra-splash iskra-snap iskra-history iskra-run iskra-writer iskra-grid iskra-install iskra-settings iskra-photos iskra-player iskra-pdf iskra-stage iskra-hw; do
    CARGO_HOME=/var/tmp/cargo $CARGOENV cargo build -q --release --manifest-path /var/tmp/panel/\$crate/Cargo.toml \
        --target-dir /var/tmp/panel/target
done
install -Dm755 -t /usr/bin /var/tmp/panel/target/release/{iskra-desktop,iskra-agent,iskra-voice,iskra-splash,iskra-snap,iskra-history,iskra-run,iskra-writer,iskra-grid,iskra-install,iskra-settings,iskra-photos,iskra-player,iskra-pdf,iskra-stage,iskra-hw}
$HANGOVER
rm -rf /var/tmp/panel /var/tmp/cargo
$PAC -Rns --noconfirm $REMOVE >/dev/null
$PAC -Scc --noconfirm >/dev/null
$POST

# Safer than the stock image: no default "alarm"/"root" logins.
userdel -r alarm 2>/dev/null || true
passwd -l root
# iskra-agent's pointer is a uinput device (etc/udev/rules.d/70-iskra-agent.rules).
groupadd -r iskra-agent
useradd -m -G wheel,iskra-agent -s $LOGIN_SHELL iskra
passwd -d iskra  # empty: set one with passwd on first login (docs/LINUX-DESKTOP.md)
echo '%wheel ALL=(ALL:ALL) ALL' > /etc/sudoers.d/wheel; chmod 440 /etc/sudoers.d/wheel
$RUSTTOOLS
echo iskra > /etc/hostname
$LOCALE_SETUP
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

# The icons the panel reads (icons.rs) for apps that are not Iskra's. Iskra's own come with
# linux/files, in hicolor, where every launcher and libcosmic app finds them.
mkdir -p /usr/share/icons/Iskra/64
cp -rL /usr/share/icons/Papirus/64x64/apps /usr/share/icons/Iskra/64/

systemctl enable $SERVICES
$NETWORKD
$INITRAMFS
bootctl install --esp-path=/boot --no-variables >/dev/null
cat > /boot/loader/loader.conf <<L
$LOADER_CONF
L
cat > /boot/loader/entries/iskra.conf <<L
$ENTRY
L
EOF

# Snapshots and rollback (docs/ROLLBACK.md), after the build so its pacman hook does not run in it:
# the hooks, the hourly /home snapshot, an initramfs that can boot a snapshot, and snapshot 1,
# the system as installed. x86_64: not mkinitcpio -P (that initramfs would fit only the build
# machine): the generic one again, now that the rollback files (the initramfs hook) are in place.
tar -C "$HERE/rollback/files" --owner=0 --group=0 -cf - . | tar -C "$MNT" --no-overwrite-dir -xpf -
arch-chroot "$MNT" /bin/bash -e <<EOF
systemctl enable iskra-snap-home.timer
$INITRAMFS_LAST
iskra-snap create --desc "as installed"
umount /run/iskra-snap/top
EOF
echo "done: $OUT"
