#!/bin/bash
# tools/vm/qemu.sh ARCH NAME [qemu drive args...]: a headless test VM in the OrbStack VM (TCG).
#   ARCH: arm64 (virt + EDK2, as UTM) or x86_64 (q35 + OVMF, as a PC). Runs in the background.
#   Sockets and logs in $VMDIR (default ~/scratch/vm): NAME.qga (guest agent: tools/vm/qga.py),
#   NAME.qmp (screenshots: tools/vm/shot.sh), NAME.serial, NAME.qemu.log. Prints the QEMU pid.
# Example: tools/vm/qemu.sh x86_64 live -drive file=live.img,format=raw,if=virtio,readonly=on \
#            -drive file=disk.qcow2,format=qcow2,if=virtio
# SECBOOT=1 (x86_64): Secure Boot on, Microsoft's keys enrolled. MEM, CPUS, VGA, VMDIR as below.
set -eu
ARCH=$1; N=$2; shift 2; W=${VMDIR:-/home/mattryznar/scratch/vm}; mkdir -p "$W"
common=(-m "${MEM:-4096}" -smp "${CPUS:-4}" -device qemu-xhci -device usb-kbd -device usb-tablet
  -netdev user,id=n0 -device virtio-net-pci,netdev=n0
  -chardev "socket,id=qga,path=$W/$N.qga,server=on,wait=off" -device virtio-serial -device virtserialport,chardev=qga,name=org.qemu.guest_agent.0
  -display none -qmp "unix:$W/$N.qmp,server=on,wait=off" -serial "file:$W/$N.serial")
case $ARCH in
  arm64)  [ -f "$W/$N.vars" ] || cp /usr/share/AAVMF/AAVMF_VARS.fd "$W/$N.vars"
          cmd=(qemu-system-aarch64 -M virt -accel tcg,thread=multi -cpu max,pauth-impdef=on
            -drive if=pflash,format=raw,readonly=on,file=/usr/share/AAVMF/AAVMF_CODE.no-secboot.fd
            -drive "if=pflash,format=raw,file=$W/$N.vars" -device virtio-gpu-pci) ;;
  x86_64) # SECBOOT=1: Secure Boot on, with Microsoft's keys enrolled (as a PC from the shop).
          if [ -n "${SECBOOT:-}" ]; then code=OVMF_CODE_4M.secboot.fd vars=OVMF_VARS_4M.ms.fd m=q35,smm=on
            sb=(-global driver=cfi.pflash01,property=secure,value=on)
          else code=OVMF_CODE_4M.fd vars=OVMF_VARS_4M.fd m=q35 sb=(); fi
          [ -f "$W/$N.vars" ] || cp "/usr/share/OVMF/$vars" "$W/$N.vars"
          # An x86 guest on an arm64 host: multi-threaded TCG does not keep x86's memory ordering
          # (cosmic-comp segfaults every few minutes), so one TCG thread.
          cmd=(qemu-system-x86_64 -machine "$m" "${sb[@]}" -accel tcg,thread=single -cpu max
            -drive if=pflash,format=raw,readonly=on,file=/usr/share/OVMF/$code
            -drive "if=pflash,format=raw,file=$W/$N.vars" -device "${VGA:-VGA}") ;;
  *) echo "ARCH: arm64 or x86_64" >&2; exit 2 ;;
esac
setsid nohup "${cmd[@]}" "${common[@]}" "$@" > "$W/$N.qemu.log" 2>&1 < /dev/null &
echo $!
