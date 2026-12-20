#!/bin/bash
# tools/vm/app.sh build|test|check APP: one Iskra app in the OrbStack Arch aarch64 chroot.
#   orb -m r1-build sudo /home/mattryznar/iskra/tools/vm/app.sh test iskra-install
# Release build into /var/tmp/review-target (shared by all apps, so dependencies build once).
# Takes /var/lock/iskra-buildroot itself: NEVER wrap this script in flock (that deadlocks).
# Prints cargo's errors and warnings, the test summary, and exits with cargo's status.
set -u
# The ONE lock for ~/arch/buildroot, around the whole script (the desktop copy below included).
#  -o  the lock fd is not inherited by arch-chroot and its children, so a stray process left in
#      the chroot can't keep the lock after the run ends (that wedged it twice on 2026-12-09);
#  -w  give up after ISKRA_LOCK_WAIT s (30 min) with exit 75 and name the holder, never hang.
# ponytail: no automatic stale-lock deletion: with -o the lock dies with its flock process, and
# deleting the file would split waiters across two inodes.
L=/var/lock/iskra-buildroot
if [ -z "${ISKRA_LOCKED:-}" ]; then
    ISKRA_LOCKED=1 flock -o -w "${ISKRA_LOCK_WAIT:-1800}" -E 75 $L "$0" "$@"; rc=$?
    if [ $rc = 75 ]; then
        hp=0 h="(no holder file: an older app.sh run)"
        [ -s $L.holder ] && read -r hp h < $L.holder
        echo "$*: build lock busy for ${ISKRA_LOCK_WAIT:-1800}s; holder pid $hp, $h, $( [ "$hp" != 0 ] && { kill -0 "$hp" 2>/dev/null && echo still running || echo 'gone: tell Opus'; } || echo unknown)"
    fi
    exit $rc
fi
echo "$$ $(date +%F_%T) $*" > $L.holder
STEP=${1:?build|test|check}; APP=${2:?app name, e.g. iskra-writer}
R=/home/mattryznar/arch/buildroot; REPO=/home/mattryznar/iskra
# ISKRA_SRC: a git worktree under the repo to build instead of the main checkout
# (sudo ISKRA_SRC=/home/mattryznar/iskra/.claude/worktrees/NAME tools/vm/app.sh test APP).
SRC=${ISKRA_SRC:-$REPO}
mountpoint -q $R || mount --bind $R $R
mountpoint -q $R/src/iskra || mount --bind $REPO $R/src/iskra
# We hold the lock, so nobody else is inside: drop API mounts a killed arch-chroot left behind
# (else the next one fails with "sys already mounted").
for m in tmp run dev proc sys; do while mountpoint -q $R/$m; do umount -R $R/$m || break; done; done
DIR=/src/iskra${SRC#"$REPO"}/apps/$APP
if [ "$APP" = iskra-desktop ]; then
    # Its Cargo.toml patches softbuffer from ../source (cloned once, as the image build does).
    D=$R/var/tmp/panel/iskra-desktop
    rm -rf $D/crate $D/iskra-ai; mkdir -p $D/crate $D/iskra-ai  # tar, not rsync: the VM has none
    tar -C $SRC/apps/iskra-desktop --exclude=target -cf - . | tar -C $D/crate -xf -
    tar -C $SRC/apps/iskra-ai --exclude=target -cf - . | tar -C $D/iskra-ai -xf -  # ../iskra-ai of its Cargo.toml
    DIR=/var/tmp/panel/iskra-desktop/crate
fi
case $STEP in build) C="cargo build --release" ;; test) C="cargo test --release" ;; check) C="cargo check --release" ;; *) echo "build|test|check"; exit 2 ;; esac
arch-chroot $R bash -c "cd $DIR && CARGO_HOME=/var/cache/cargo $C --target-dir /var/tmp/review-target 2>&1" > /tmp/app-$APP.$STEP.log 2>&1
rc=$?
grep -E '^(error|warning)(\[|:)|-->|^test result:|FAILED|panicked' /tmp/app-$APP.$STEP.log | head -60
echo "$APP $STEP rc=$rc (full log: /tmp/app-$APP.$STEP.log in the VM)"
exit $rc
