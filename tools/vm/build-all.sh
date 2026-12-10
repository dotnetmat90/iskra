#!/bin/bash
# tools/vm/build-all.sh: build and test every Iskra app in the OrbStack Arch aarch64 chroot.
#   orb -m r1-build sudo /home/mattryznar/iskra/tools/vm/build-all.sh [OUT_DIR]
# One line per app and step in OUT_DIR/summary.txt (default ~/scratch/review), logs beside it.
# A clean tree prints rc=0 on every line; the last line is ALLDONE.
OUT=${1:-/home/mattryznar/scratch/review}; mkdir -p $OUT; : > $OUT/summary.txt
HERE=$(cd "$(dirname "$0")" && pwd)
for app in iskra-ai iskra-desktop iskra-agent iskra-settings iskra-history iskra-writer iskra-grid iskra-photos iskra-player iskra-pdf iskra-hw iskra-install iskra-run iskra-voice iskra-snap iskra-splash iskra-theme iskra-desktop-test; do
  for step in build test; do
    s=$(date +%s)
    $HERE/app.sh $step $app > $OUT/$app.$step.log 2>&1; rc=$?
    res=$(grep -E '^test result:' /tmp/app-$app.$step.log | awk '{p+=$4; f+=$6} END {if (NR) print "passed="p" failed="f}')
    echo "$app $step rc=$rc $(( $(date +%s) - s ))s $res" >> $OUT/summary.txt
  done
done
echo ALLDONE >> $OUT/summary.txt
cat $OUT/summary.txt
