#!/bin/bash
# tools/vm/wait-qga.sh NAME [MINUTES]: wait until the guest agent of test VM NAME answers (default 40 min, TCG is slow).
W=${VMDIR:-/home/mattryznar/scratch/vm}; HERE=$(cd "$(dirname "$0")" && pwd)
for i in $(seq 1 $(( ${2:-40} * 6 ))); do timeout 20 "$HERE/qga.py" "$W/$1.qga" true 10 >/dev/null 2>&1 && exit 0; sleep 10; done
echo "no guest agent on $1" >&2; exit 1
