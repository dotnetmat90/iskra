#!/bin/bash
# services/iskra-ai-plus/dev.sh build|test|tree: this service in the OrbStack Arch chroot (it is not part
# of the OS image). Holds the cargo lock (iskra-buildroot, as tools/vm/app.sh does) for this one command only.
#   orb -m r1-build sudo /home/mattryznar/iskra/services/iskra-ai-plus/dev.sh test
set -u
NOTARGET=0
STEP=${1:?build|test|tree}
R=/home/mattryznar/arch/buildroot; REPO=/home/mattryznar/iskra
case $STEP in
  build) C="cargo build --release" ;;
  test) C="cargo test --release" ;;
  tree) C="cargo tree -e normal --prefix none"; NOTARGET=1 ;;
  *) echo "build|test|tree"; exit 2 ;;
esac
TD="--target-dir /var/tmp/plus-target"; [ "$NOTARGET" = 1 ] && TD=""
exec flock /var/lock/iskra-buildroot bash -c "
  mountpoint -q $R || mount --bind $R $R
  mountpoint -q $R/src/iskra || mount --bind $REPO $R/src/iskra
  arch-chroot $R bash -c 'cd /src/iskra/services/iskra-ai-plus && CARGO_HOME=/var/cache/cargo $C $TD 2>&1' > /tmp/plus.$STEP.log 2>&1
  rc=\$?
  grep -E '^(error|warning)(\[|:)|-->|^test |^test result:|FAILED|panicked' /tmp/plus.$STEP.log | head -80
  echo \"iskra-ai-plus $STEP rc=\$rc (full log: /tmp/plus.$STEP.log in the VM)\"
  exit \$rc"
