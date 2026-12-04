#!/usr/bin/env bash
# Build the dev VM's files (docs/DEV-VM.md):
#   build-image.sh WORKDIR OUTDIR
# OUTDIR gets initramfs.img (finds and mounts the system) and system.sqfs (Alpine, Docker, the
# welcome app's image). The kernel is the one recipes/iskra-vmm installs; its modules are here.
# Needs curl, python3, kmod, zstd, mksquashfs (squashfs-tools) and podman.
# ponytail: Alpine's packages and the .NET base images are not pinned (their branches get
# security fixes); pin them, or keep a mirror, when builds must be reproducible.
set -euo pipefail
WORK=$(realpath -m "$1") OUT=$(realpath -m "$2")
HERE=$(cd "$(dirname "$0")" && pwd)
REPO=https://dl-cdn.alpinelinux.org/alpine/v3.24
mkdir -p "$WORK/dl" "$OUT"
get() { # URL SHA256: prints the file's path
    local f=$WORK/dl/${1##*/}
    [ -f "$f" ] || curl -fsSL -o "$f" "$1"
    echo "$2  $f" | sha256sum -c - >&2
    echo "$f"
}
# The same files and checksums as recipes/iskra-vmm and linux/chromium/build-root.sh.
KERNEL=$(get "$REPO/main/x86_64/linux-virt-6.18.65-r0.apk" 364e4276a4e758bfdf0056ec9601bcbec15e511234593cdc6e6ae4cb8ae9ee75)
BUSYBOX=$(get "$REPO/main/x86_64/busybox-static-1.37.0-r31.apk" b0d6cfc585d7fdd12df359cc5d38d5e45894e9e9e78c4059eb41577d022ec734)
APK=$(get "$REPO/main/x86_64/apk-tools-static-3.0.9-r0.apk" 0a1a0682375f66a83b7b903f6e4638ccfe312547d50d336b5f2be9fc391281be)
for part in kernel:$KERNEL busybox:$BUSYBOX apk:$APK; do
    d=$WORK/${part%%:*}
    rm -rf "$d" && mkdir -p "$d" && tar xzf "${part#*:}" -C "$d" 2>/dev/null || true
done
KVER=$(ls "$WORK/kernel/lib/modules")
K=$WORK/kernel/lib/modules/$KVER
find "$K" -name '*.ko.gz' -exec gunzip -f {} +
depmod -b "$WORK/kernel" "$KVER"

# modules ROOT NAME...: copies these modules and all they need.
modules() {
    local root=$1 m f; shift
    local to=$root/lib/modules/$KVER
    mkdir -p "$to"
    for m in "$@"; do
        f=$(cd "$K" && find kernel -name "$m.ko" -o -name "${m//_/-}.ko" | head -1)
        if [ -n "$f" ]; then echo "$f"; elif ! grep -q "/$m.ko" "$K/modules.builtin"; then echo "no module $m" >&2; return 1; fi
    done > "$WORK/want"
    # modules.dep lists every (indirect) dependency of a module after its name.
    awk -F': *' 'NR == FNR { want[$1]; next } $1 in want { print $1; n = split($2, d, " "); for (i = 1; i <= n; i++) print d[i] }' \
        "$WORK/want" "$K/modules.dep" | sort -u > "$WORK/files"
    while read -r f; do install -D -m 644 "$K/$f" "$to/$f"; done < "$WORK/files"
    cp "$K"/modules.order "$K"/modules.builtin* "$to/"
    depmod -b "$root" "$KVER"
}

R=$WORK/initramfs; rm -rf "$R"; mkdir -p "$R"/{bin,dev,proc,sys}
install -m 755 "$WORK/busybox/bin/busybox.static" "$R/bin/busybox"
install -m 755 "$HERE/initramfs-init" "$R/init"
modules "$R" virtio_blk squashfs overlay
python3 "$HERE/../mkroot.py" "$R" | zstd -q -19 -T0 -f -o "$OUT/initramfs.img"

# The welcome app: tagged by its content, so that a changed one replaces the old one.
VERSION=$(cat "$HERE"/welcome/* | sha256sum | cut -c1-12)
podman build -q -t "localhost/iskra-welcome:$VERSION" "$HERE/welcome" >/dev/null
rm -f "$WORK/welcome.tar"
podman save -q -o "$WORK/welcome.tar" "localhost/iskra-welcome:$VERSION"

R=$WORK/system; chmod -R u+w "$R" 2>/dev/null || true; rm -rf "$R"; mkdir -p "$R"
"$WORK/apk/sbin/apk.static" --root "$R" --initdb --usermode --arch x86_64 \
    -X "$REPO/main" -X "$REPO/community" --allow-untrusted --no-scripts --no-cache --quiet \
    add alpine-baselayout busybox busybox-binsh musl kmod e2fsprogs blkid iptables ca-certificates \
        docker-engine docker-cli containerd runc
rm -rf "$R"/usr/share/doc "$R"/usr/share/man "$R"/var/cache/apk/*
modules "$R" virtio_net virtio-rng ext4 bridge br_netfilter veth nf_tables nft_compat nft_chain_nat nft_nat nft_masq nft_ct \
    nft_fib_inet nft_reject_inet xt_conntrack xt_addrtype xt_MASQUERADE xt_nat xt_tcpudp xt_set xt_mark xt_comment \
    ip_set ip_set_hash_net af_packet overlay
install -D -m 755 "$HERE/init" "$R/sbin/dev-init"
install -D -m 644 "$WORK/welcome.tar" "$R/opt/welcome/image.tar"
echo "$VERSION" > "$R/opt/welcome/version"
mkdir -p "$R"/{data,proc,sys,dev,run,tmp,root}
echo "root:x:0:0:root:/root:/bin/sh" > "$R/etc/passwd"
printf '127.0.0.1 localhost iskra-dev\n' > "$R/etc/hosts"
rm -f "$OUT/system.sqfs"
mksquashfs "$R" "$OUT/system.sqfs" -all-root -comp zstd -Xcompression-level 19 -noappend -quiet -no-progress
(cd "$OUT" && ls -l initramfs.img system.sqfs | awk '{printf "%s %.1f MiB\n", $NF, $5 / 1048576}')
