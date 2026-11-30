#!/usr/bin/env bash
# Build the driver VM's Linux kernel: a small core, hardware drivers as modules. x86_64 only.
#   build-kernel.sh WORKDIR OUTDIR [config]     ("config" stops after configuring and checking)
# WORKDIR needs about 10 GB (a tmpfs is fine). JOBS=N sets the parallel jobs.
# Needs gcc (x86_64-linux-gnu-gcc on other hosts), flex, bison, bc, libelf, openssl, kmod, zstd.
# Firmware is not included: check each file's licence before shipping it.
set -euo pipefail
WORK=$(realpath -m "$1") OUT=$(realpath -m "$2")
HERE=$(cd "$(dirname "$0")" && pwd)
VERSION=6.18.65
SHA256=c92606f956f09dc50b5a0e2af9e86763fce27ada1647de97f8d1ac8cfc95801d
# Device groups whose drivers all become modules.
GROUPS_=(drivers/net/ethernet drivers/net/wireless drivers/net/usb drivers/net/phy drivers/net/mdio
    drivers/net/pcs drivers/bluetooth drivers/usb drivers/hid drivers/input drivers/i2c
    drivers/media/usb drivers/mmc drivers/nvme/host drivers/ata drivers/scsi drivers/thunderbolt
    drivers/nfc drivers/staging/rtl8723bs sound/pci sound/usb sound/hda sound/soc)

mkdir -p "$WORK/dl" "$OUT"
TAR=$WORK/dl/linux-$VERSION.tar.xz
[ -f "$TAR" ] || curl -fsSL -o "$TAR" "https://cdn.kernel.org/pub/linux/kernel/v6.x/linux-$VERSION.tar.xz"
echo "$SHA256  $TAR" | sha256sum -c -
SRC=$WORK/linux-$VERSION
[ -f "$SRC/Makefile" ] || tar xJf "$TAR" -C "$WORK"
cd "$SRC"

cross=; [ "$(uname -m)" = x86_64 ] || cross=x86_64-linux-gnu-
mk() { make -s ARCH=x86_64 CROSS_COMPILE=$cross "$@"; }

# Every tristate symbol of the groups as =m. olddefconfig then drops the ones x86 cannot use.
for g in "${GROUPS_[@]}"; do [ -d "$g" ] || { echo "no such group: $g" >&2; exit 1; }; done
find "${GROUPS_[@]}" -name 'Kconfig*' -print0 | xargs -0 awk '
    FNR == 1 { s = "" }
    /^[ \t]*(menu)?config[ \t]+[A-Z0-9_a-z]+/ { s = $2; next }
    s != "" && /^[ \t]+(tristate|def_tristate)/ { print "CONFIG_" s "=m"; s = "" }
' | sort -u > "$WORK/drivers.config"

mk x86_64_defconfig
# core.config goes last, so its choices win.
cat "$WORK/drivers.config" "$HERE/core.config" >> .config
mk olddefconfig 2>/dev/null

# Kconfig drops unmet options silently: stop if one of ours is gone.
bad=0
while read -r line; do
    case $line in
        CONFIG_*) grep -qxF "$line" .config || { echo "not applied: $line" >&2; bad=1; } ;;
        "# CONFIG_"*" is not set") s=${line#\# }; s=${s%% *}
            ! grep -q "^$s=" .config || { echo "still on: $s" >&2; bad=1; } ;;
    esac
done < "$HERE/core.config"
# One common driver per group, as a check on the generated list.
for s in IWLWIFI IWLMVM MT7921E MT7925E ATH11K_PCI ATH12K RTW88_8822CE RTW89_8852BE BRCMFMAC \
        R8169 IGC E1000E TIGON3 USB_RTL8152 USB_NET_CDC_NCM BT_HCIBTUSB USB_XHCI_PCI \
        SND_HDA_INTEL SND_USB_AUDIO USB_VIDEO_CLASS I2C_HID_ACPI BLK_DEV_NVME SATA_AHCI; do
    grep -q "^CONFIG_$s=[my]$" .config || { echo "missing driver: $s" >&2; bad=1; }
done
echo "requested $(wc -l < "$WORK/drivers.config") drivers; config has $(grep -c '=m$' .config) modules"
[ $bad = 0 ] || exit 1
cp .config "$OUT/config"
[ "${3:-}" != config ] || exit 0

mk -j"${JOBS:-$(nproc)}" bzImage modules
rm -rf "$OUT/lib"
mk INSTALL_MOD_PATH="$OUT" INSTALL_MOD_STRIP=1 modules_install
rm -f "$OUT"/lib/modules/*/build
cp arch/x86/boot/bzImage "$OUT/vmlinuz"
echo "vmlinuz $(du -h "$OUT/vmlinuz" | cut -f1), modules $(du -sh "$OUT/lib" | cut -f1)," \
    "$(find "$OUT/lib" -name '*.ko*' | wc -l) module files"
