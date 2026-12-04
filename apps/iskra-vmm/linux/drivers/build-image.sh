#!/usr/bin/env bash
# Build the driver VM's files from build-kernel.sh's output:
#   build-image.sh WORKDIR KERNEL_OUT OUTDIR
# OUTDIR gets vmlinuz, initramfs.img (BusyBox and init, all a VM without devices needs) and
# net.img: the network modules and their firmware, a second initramfs that is put after the
# first one when a network device is passed through, so an idle VM does not pay for it in RAM.
# Needs curl, python3, kmod, xz and zstd.
set -euo pipefail
WORK=$(realpath -m "$1") KOUT=$(realpath "$2") OUT=$(realpath -m "$3")
HERE=$(cd "$(dirname "$0")" && pwd)
FW_VERSION=20261124
FW_SHA256=2cabe10253005f55bf4bbc0ebb25c0964d66f7c4121ffa47853ff1e70ea1aa54
mkdir -p "$WORK/dl" "$OUT"
KVER=$(ls "$KOUT/lib/modules")
# The same BusyBox as recipes/iskra-vmm.
BB=busybox-static-1.37.0-r31.apk
BB_SHA256=b0d6cfc585d7fdd12df359cc5d38d5e45894e9e9e78c4059eb41577d022ec734
[ -f "$WORK/dl/$BB" ] || curl -fsSL -o "$WORK/dl/$BB" "https://dl-cdn.alpinelinux.org/alpine/v3.24/main/x86_64/$BB"
echo "$BB_SHA256  $WORK/dl/$BB" | sha256sum -c -
mkdir -p "$WORK/busybox" && tar xzf "$WORK/dl/$BB" -C "$WORK/busybox" 2>/dev/null || true
BUSYBOX=$WORK/busybox/bin/busybox.static
zst() { zstd -q -19 -T0 -f -o "$1"; }

cp "$KOUT/vmlinuz" "$OUT/vmlinuz"
R=$WORK/base; rm -rf "$R"; mkdir -p "$R"/{bin,dev,proc,sys,run,tmp}
install -m 755 "$BUSYBOX" "$R/bin/busybox"
install -m 755 "$HERE/init" "$R/init"
python3 "$HERE/../mkroot.py" "$R" | zst "$OUT/initramfs.img"

# net.img: the PCI and USB network drivers with everything they depend on.
R=$WORK/net; rm -rf "$R"; M=$R/lib/modules/$KVER; mkdir -p "$M"
K=$KOUT/lib/modules/$KVER
( cd "$K" && find kernel/drivers/net -name '*.ko' ) > "$WORK/net.want"
for m in usb/host/xhci-pci net/netfilter/nf_tables net/netfilter/nft_ct net/netfilter/nft_nat \
        net/netfilter/nft_masq; do
    f=$(cd "$K" && find kernel -path "*/$m.ko"); [ -n "$f" ] || { echo "no module $m" >&2; exit 1; }
    echo "$f" >> "$WORK/net.want"
done
# modules.dep lists every (indirect) dependency of a module after its name.
awk -F': *' 'NR == FNR { want[$1]; next } $1 in want { print $1; n = split($2, d, " "); for (i = 1; i <= n; i++) print d[i] }' \
    "$WORK/net.want" "$K/modules.dep" | sort -u > "$WORK/net.files"
while read -r f; do install -D -m 644 "$K/$f" "$M/$f"; done < "$WORK/net.files"
cp "$K"/modules.order "$K"/modules.builtin* "$M/"
depmod -b "$R" "$KVER"

TAR=$WORK/dl/linux-firmware-$FW_VERSION.tar.xz
[ -f "$TAR" ] || curl -fsSL -o "$TAR" \
    "https://cdn.kernel.org/pub/linux/kernel/firmware/linux-firmware-$FW_VERSION.tar.xz"
if [ "$(cat "$WORK/fw.version" 2>/dev/null)" != "$FW_SHA256" ]; then
    echo "$FW_SHA256  $TAR" | sha256sum -c -
    rm -rf "$WORK/fw" && mkdir "$WORK/fw" && tar xJf "$TAR" -C "$WORK/fw" --strip-components=1
    echo "$FW_SHA256" > "$WORK/fw.version"
fi
python3 -I "$HERE/pick-firmware.py" "$WORK/fw" "$HERE/firmware.list" "$R" "$KVER"
python3 "$HERE/../mkroot.py" "$R" | zst "$OUT/net.img"
(cd "$OUT" && ls -l vmlinuz initramfs.img net.img | awk '{printf "%s %.1f MiB\n", $NF, $5 / 1048576}')
echo "net.img: $(wc -l < "$WORK/net.files") modules, $(find "$R/lib/firmware" -type f | wc -l) firmware files"
