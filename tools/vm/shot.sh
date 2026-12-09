#!/bin/bash
# tools/vm/shot.sh NAME OUT.png: a screenshot of the test VM NAME (tools/vm/qemu.sh), 1280 px wide.
# QMP screendump answers "Display output is not active" (and writes nothing) while the guest has no
# mode set, and a frame taken then, or while the screen is blanked, is black. So: check the answer
# and the picture, and try again (VM_SHOT_TRIES times, 8 s apart); exit 1 if it never is a picture.
# If the guest idle-blanked the screen, wiggle the pointer in it (`iskra-agent pointer_move`) first.
W=${VMDIR:-/home/mattryznar/scratch/vm}; P="$W/$1.$$.ppm"
for try in $(seq 1 "${VM_SHOT_TRIES:-8}"); do
    rm -f "$P"
    r=$(printf '%s\n' '{"execute":"qmp_capabilities"}' "{\"execute\":\"screendump\",\"arguments\":{\"filename\":\"$P\"}}" \
        | socat -t10 - "UNIX-CONNECT:$W/$1.qmp" | tail -n 1)
    sleep 2
    # Not black: the picture's mean is above 0.1 %.
    if [ -s "$P" ] && [[ $r == *'"return"'* ]] &&
       [ "$(convert "$P" -resize 64x -format '%[fx:mean>0.001?1:0]' info:)" = 1 ]; then
        convert "$P" -resize 1280x "$2" && rm -f "$P"; exit 0
    fi
    echo "shot.sh: try $try: ${r:-no answer} (black or inactive display)" >&2; sleep 8
done
rm -f "$P"; echo "shot.sh: no picture from $1" >&2; exit 1
