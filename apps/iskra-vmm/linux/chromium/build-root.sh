#!/usr/bin/env bash
# Build the Chromium guest's initramfs (Alpine userland, Xorg, Chromium) for iskra-vmm-linux.
#   build-root.sh WORKDIR KERNEL_TREE OUT.img
# KERNEL_TREE is the unpacked linux-virt package (its /lib/modules goes in, matching vmlinuz).
# Needs only curl, tar, python3 and zstd (or gzip): apk.static installs into WORKDIR/root as this
# user. The kernel tells the compression from the data, so the file name does not say it.
# ponytail: Alpine's v3.24 repository moves on, so the userland is not pinned by checksum like
# the kernel; pin a snapshot (or keep a mirror) when builds must be reproducible.
set -euo pipefail
WORK=$1 KTREE=$2 OUT=$3
HERE=$(cd "$(dirname "$0")" && pwd)
REPO=https://dl-cdn.alpinelinux.org/alpine/v3.24
APK_TOOLS=apk-tools-static-3.0.9-r0.apk
APK_TOOLS_SHA256=0a1a0682375f66a83b7b903f6e4638ccfe312547d50d336b5f2be9fc391281be
mkdir -p "$WORK"
if [ ! -x "$WORK/apk/sbin/apk.static" ]; then
    curl -fsSL -o "$WORK/$APK_TOOLS" "$REPO/main/x86_64/$APK_TOOLS"
    echo "$APK_TOOLS_SHA256  $WORK/$APK_TOOLS" | sha256sum -c -  # it runs as root in the cookbook
    mkdir -p "$WORK/apk" && tar xzf "$WORK/$APK_TOOLS" -C "$WORK/apk" 2>/dev/null || true
fi
R=$WORK/root
rm -rf "$R" && mkdir -p "$R"
# --usermode (no chown, no root needed) is refused when running as root, e.g. in the cookbook.
user=--usermode; [ "$(id -u)" = 0 ] && user=
"$WORK/apk/sbin/apk.static" --root "$R" --initdb $user --arch x86_64 \
    -X "$REPO/main" -X "$REPO/community" --allow-untrusted --no-scripts --no-cache --quiet \
    add alpine-baselayout busybox busybox-binsh musl kmod eudev xorg-server xf86-input-libinput \
        chromium font-dejavu e2fsprogs
# Software rendering only: drop the GPU drivers' LLVM, Chromium's other locales.
rm -rf "$R"/usr/lib/libLLVM* "$R"/usr/lib/libgallium* "$R"/usr/lib/dri "$R"/usr/lib/gstreamer-1.0 \
    "$R"/usr/share/doc "$R"/usr/share/man "$R"/var/cache/apk/*
find "$R/usr/lib/chromium/locales" -type f ! -name 'en-US*' -delete
# Kernel modules matching the VMM's vmlinuz.
mkdir -p "$R/lib/modules"
cp -r "$KTREE"/lib/modules/* "$R/lib/modules/"
install -m 755 "$HERE/init" "$R/init"
install -D -m 644 "$HERE/xorg.conf" "$R/etc/X11/xorg.conf"
install -D -m 644 "$HERE/start.html" "$R/usr/share/iskra/start.html"
echo "root:x:0:0:root:/root:/bin/sh" > "$R/etc/passwd"
echo "nameserver 10.0.2.3" > "$R/etc/resolv.conf"
if command -v zstd >/dev/null; then
    python3 "$HERE/../mkroot.py" "$R" | zstd -q -T0 -12 -o "$OUT" -f
else
    python3 "$HERE/../mkroot.py" "$R" | gzip -6 > "$OUT"
fi
du -sh "$R" "$OUT"
