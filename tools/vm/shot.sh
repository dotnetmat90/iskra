#!/bin/bash
# tools/vm/shot.sh NAME OUT.png: a screenshot of the test VM NAME (tools/vm/qemu.sh), 1280 px wide.
W=${VMDIR:-/home/mattryznar/scratch/vm}
printf '%s\n' '{"execute":"qmp_capabilities"}' "{\"execute\":\"screendump\",\"arguments\":{\"filename\":\"$W/$1.ppm\"}}" | socat -t10 - "UNIX-CONNECT:$W/$1.qmp" >/dev/null
sleep 2; convert "$W/$1.ppm" -resize 1280x "$2" && rm -f "$W/$1.ppm"
