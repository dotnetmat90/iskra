#!/usr/bin/env bash
# Build the driver VM's Linux kernel: a small core, modern hardware drivers as modules. x86_64.
#   build-kernel.sh WORKDIR OUTDIR [config]     ("config" stops after configuring and checking)
# WORKDIR needs about 4 GB (a tmpfs is fine). JOBS=N sets the parallel jobs.
# Needs gcc (x86_64-linux-gnu-gcc on other hosts), flex, bison, bc, libelf, openssl, kmod, zstd.
set -euo pipefail
WORK=$(realpath -m "$1") OUT=$(realpath -m "$2")
HERE=$(cd "$(dirname "$0")" && pwd)
VERSION=6.18.65
SHA256=c92606f956f09dc50b5a0e2af9e86763fce27ada1647de97f8d1ac8cfc95801d

mkdir -p "$WORK/dl" "$OUT"
TAR=$WORK/dl/linux-$VERSION.tar.xz
[ -f "$TAR" ] || curl -fsSL -o "$TAR" "https://cdn.kernel.org/pub/linux/kernel/v6.x/linux-$VERSION.tar.xz"
echo "$SHA256  $TAR" | sha256sum -c -
SRC=$WORK/linux-$VERSION
[ -f "$SRC/Makefile" ] || tar xJf "$TAR" -C "$WORK"
cd "$SRC"

cross=; [ "$(uname -m)" = x86_64 ] || cross=x86_64-linux-gnu-
mk() { make -s ARCH=x86_64 CROSS_COMPILE=$cross "$@"; }

mk tinyconfig
cat "$HERE/core.config" "$HERE/drivers.config" >> .config
mk olddefconfig 2>/dev/null

# Kconfig drops unmet options silently: stop if one of ours is gone or still on.
bad=0
while read -r line; do
    case $line in
        CONFIG_*) grep -qxF "$line" .config || { echo "not applied: $line" >&2; bad=1; } ;;
        "# CONFIG_"*" is not set") s=${line#\# }; s=${s%% *}
            ! grep -q "^$s=" .config || { echo "still on: $s" >&2; bad=1; } ;;
    esac
done < <(cat "$HERE/core.config" "$HERE/drivers.config")
echo "config: $(grep -c '=y$' .config) built in, $(grep -c '=m$' .config) modules"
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
