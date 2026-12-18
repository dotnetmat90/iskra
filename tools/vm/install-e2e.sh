#!/bin/bash
# tools/vm/install-e2e.sh ARCH IMAGE [INSTALLER]: the installer end to end in QEMU (TCG), as root.
#   1. build-live.sh makes a live medium from IMAGE (a build-image.sh output), with INSTALLER
#      (an iskra-install binary for ARCH) put in when given;
#   2. boot it next to a blank 24 GB disk; `iskra-install list`, two dry runs (one must be
#      refused: the live disk), then an unattended erase install (Polish, unencrypted);
#      ENCRYPT=1 in the environment (`sudo ENCRYPT=1 ...`) installs with --encrypt instead;
#      EARLY=1 installs as the window does (--early: the copy starts before the account is given)
#      and prints the time of each step;
#   3. boot the installed disk alone (typing the passphrase when encrypted, tools/vm/type.sh) and print what must be true (fstab, locale, user, snapshot 1,
#      no failed units) and take screenshots.
# Takes /var/lock/iskra-image itself while it builds the live medium: never wrap it in flock.
# Output: $VMDIR (default ~/scratch/vm): e2e.log, live-desktop.png, inst-luks.png, inst-boot.png.
#   orb -m r1-build sudo /home/mattryznar/iskra/tools/vm/install-e2e.sh arm64 ~/iskra-linux.img /home/mattryznar/arch/buildroot/var/tmp/review-target/release/iskra-install
set -u
ARCH=$1; IMG=$2; BIN=${3:-}; HERE=$(cd "$(dirname "$0")" && pwd); REPO=$(dirname "$(dirname "$HERE")")
export VMDIR=${VMDIR:-/home/mattryznar/scratch/vm}; W=$VMDIR; mkdir -p $W; exec > >(tee $W/e2e.log) 2>&1
log() { echo "[$(date +%T)] $*"; }
q() { timeout $(( ${3:-600} + 30 )) $HERE/qga.py $W/$1.qga "$2" ${3:-600}; }
log "live medium from $IMG"
ISKRA_INSTALL=$BIN flock /var/lock/iskra-image $REPO/linux/build-live.sh "$IMG" $W/live.img || { log "FAIL: build-live.sh"; exit 1; }
rm -f $W/target.qcow2 $W/live.vars $W/inst.vars; qemu-img create -q -f qcow2 $W/target.qcow2 24G
P=$(CPUS=6 $HERE/qemu.sh $ARCH live -drive file=$W/live.img,format=raw,if=virtio,readonly=on -drive file=$W/target.qcow2,format=qcow2,if=virtio)
$HERE/wait-qga.sh live 40 || { $HERE/shot.sh live $W/live-fail.png; kill $P; log "FAIL: live medium did not boot"; exit 1; }
sleep 90; $HERE/shot.sh live $W/live-desktop.png
log "list"; q live "iskra-install list" 120
log "dry run, blank disk"; q live "printf 'pw\n' | iskra-install --disk /dev/vdb --user ania" 120
log "dry run, live disk (must be refused)"; q live "printf 'pw\n' | iskra-install --disk /dev/vda --user ania; echo rc=\$?" 120
# A test passphrase for the throwaway disk; type.sh knows letters, digits and - _ . /
PASS=iskra-test-phrase; ENC=; [ "${ENCRYPT:-}" = 1 ] && ENC=--encrypt
log "detect"; q live "time iskra-install detect --json" 120
log "install${ENC:+ (encrypted)}${EARLY:+ (early start)}"; s=$(date +%s)
if [ "${EARLY:-}" = 1 ]; then
    # T14.3 as the window does it: the disk choice first (partitioning and the copy start), the
    # account once that is done ("waiting"); every progress line gets the time it came.
    G=$(base64 -w0 <<'EOS'
mkfifo /tmp/in
(iskra-install --config-stdin --early --yes --json < /tmp/in 2>&1 | while IFS= read -r l; do echo "$(date +%s) $l"; done > /tmp/inst.log) &
exec 3>/tmp/in
echo '{"disk":"/dev/vdb","language":"pl_PL.UTF-8","timezone":"Europe/Warsaw"}' >&3
until grep -q '"waiting"' /tmp/inst.log; do grep -q '"error"' /tmp/inst.log && break; sleep 2; done
echo '{"disk":"/dev/vdb","user":"ania","full_name":"Anna Test","password":"test1234","language":"pl_PL.UTF-8","timezone":"Europe/Warsaw"}' >&3
exec 3>&-; wait
awk 'NR==1{t0=$1} /"waiting"/{tw=$1} {print $1-t0, $0} END{print "early part", tw-t0, "s; after Install", $1-tw, "s"}' /tmp/inst.log | grep -v '"percent":[0-9]*[1-9],' | tail -40
EOS
)
    q live "echo $G | base64 -d | bash" 14400
else
    q live "printf 'test1234\n$PASS\n' | iskra-install $ENC --disk /dev/vdb --user ania --full-name 'Anna Test' --language pl_PL.UTF-8 --timezone Europe/Warsaw --yes --json > /tmp/inst.log 2>&1; echo rc=\$?; tail -3 /tmp/inst.log" 14400  # TCG: an unencrypted install alone takes almost 2 h
fi
log "install took $(( $(date +%s) - s ))s"
q live "systemctl poweroff" 30; sleep 30; kill $P 2>/dev/null; sleep 5
P=$(CPUS=6 $HERE/qemu.sh $ARCH inst -drive file=$W/target.qcow2,format=qcow2,if=virtio)
if [ -n "$ENC" ]; then
    # No guest agent before the disk is unlocked: type, and again if nothing came up.
    for try in 1 2 3 4 5 6; do
        sleep 90; [ $try = 1 ] && $HERE/shot.sh inst $W/inst-luks.png
        log "passphrase, try $try"; $HERE/type.sh inst $PASS
        $HERE/wait-qga.sh inst 5 && break
    done
fi
$HERE/wait-qga.sh inst 40 || { $HERE/shot.sh inst $W/inst-fail.png; kill $P; log "FAIL: installed system did not boot"; exit 1; }
sleep 120; $HERE/shot.sh inst $W/inst-boot.png
q inst "echo state=\$(systemctl is-system-running); systemctl --failed --no-legend; findmnt -n -o SOURCE,OPTIONS /; cat /etc/fstab /etc/locale.conf /etc/hostname; readlink /etc/localtime; id ania; grep -A2 default_session /etc/greetd/config.toml; iskra-snap list 2>&1 | head -5; ls /boot/loader/entries" 120
q inst "systemctl poweroff" 30; sleep 20; kill $P 2>/dev/null
log DONE
