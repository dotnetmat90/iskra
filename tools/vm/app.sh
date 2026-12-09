#!/bin/bash
# tools/vm/app.sh build|test|check APP: one Iskra app in the OrbStack Arch aarch64 chroot.
#   orb -m r1-build sudo /home/mattryznar/iskra/tools/vm/app.sh test iskra-install
# Release build into /var/tmp/review-target (shared by all apps, so dependencies build once).
# Prints cargo's errors and warnings, the test summary, and exits with cargo's status.
set -u
STEP=${1:?build|test|check}; APP=${2:?app name, e.g. iskra-writer}
R=/home/mattryznar/arch/buildroot; REPO=/home/mattryznar/iskra
mountpoint -q $R || mount --bind $R $R
mountpoint -q $R/src/iskra || mount --bind $REPO $R/src/iskra
DIR=/src/iskra/apps/$APP
if [ "$APP" = iskra-desktop ]; then
    # Its Cargo.toml patches softbuffer from ../source (cloned once, as the image build does).
    D=$R/var/tmp/panel/iskra-desktop
    rm -rf $D/crate $D/iskra-ai; mkdir -p $D/crate $D/iskra-ai  # tar, not rsync: the VM has none
    tar -C $REPO/apps/iskra-desktop --exclude=target -cf - . | tar -C $D/crate -xf -
    tar -C $REPO/apps/iskra-ai --exclude=target -cf - . | tar -C $D/iskra-ai -xf -  # ../iskra-ai of its Cargo.toml
    DIR=/var/tmp/panel/iskra-desktop/crate
fi
case $STEP in build) C="cargo build --release" ;; test) C="cargo test --release" ;; check) C="cargo check --release" ;; *) echo "build|test|check"; exit 2 ;; esac
flock /var/lock/iskra-buildroot arch-chroot $R bash -c "cd $DIR && CARGO_HOME=/var/cache/cargo $C --target-dir /var/tmp/review-target 2>&1" > /tmp/app-$APP.$STEP.log 2>&1
rc=$?
grep -E '^(error|warning)(\[|:)|-->|^test result:|FAILED|panicked' /tmp/app-$APP.$STEP.log | head -60
echo "$APP $STEP rc=$rc (full log: /tmp/app-$APP.$STEP.log in the VM)"
exit $rc
