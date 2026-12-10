#!/bin/bash
# tools/vm/history-bench.sh VM BINARY [MINUTES=60] [LABEL=run]: what iskra-history costs, in the
# desktop session of an arm64 test VM started with tools/vm/qemu.sh (docs/SONNET-PLAN.md P7).
#   VM       the qemu.sh name (VMDIR as for the other scripts); the desktop must be up
#   BINARY   an iskra-history built by tools/vm/app.sh (copied into the guest over http, 10.0.2.2)
#   MINUTES  length of the scripted use (the plan's "scripted hour" is 60)
# Measures, for the daemon only (pid of `iskra-history daemon`):
#   1. fresh state, then MINUTES of scripted use (6 windows of cosmic-term/-edit/-files, one
#      focus + a title change every 20 s, the oldest window replaced every 4 min):
#      CPU seconds (utime+stime from /proc/PID/stat), peak PSS (sampled every 15 s) and final PSS
#      (smaps_rollup), bytes written (/proc/PID/io write_bytes), size of history.json and thumbs/
#   2. idle: all windows closed, no window changes, 10 min: CPU seconds
#   3. 10 min of the same use under `strace -c -f -e trace=fsync,fdatasync,rename,renameat,renameat2`
#   4. a one-year history (`iskra-history gen-test-data days=365`, ~150 entries a day), daemon
#      restarted on it, then 3 times `ISKRA_HISTORY_BENCH=1 iskra-history show`: milliseconds from
#      the start of `show` to the first frame committed
# PHASES="work idle strace year" (default) picks the phases to run, e.g. PHASES=year.
# Prints a table and keeps it in $VMDIR/VM-bench-LABEL.txt. Takes MINUTES + about 40 min on TCG;
# run it in the background. Needs strace in the guest (pacman -S strace; the script does it).
set -eu
VM=${1:?VM name}; BIN=${2:?path of iskra-history}; MIN=${3:-60}; LABEL=${4:-run}
W=${VMDIR:-/home/mattryznar/scratch/vm}; HERE=$(cd "$(dirname "$0")" && pwd)
OUT=$W/$VM-bench-$LABEL.txt; : > "$OUT"
q() { "$HERE/qga.py" "$W/$VM.qga" "$1" "${2:-120}"; }
log() { echo "$*" | tee -a "$OUT"; }

# The guest side: one script, copied over as base64 (qga takes a command line only).
read -r -d '' GUEST <<'EOF' || true
#!/bin/bash
S=/home/iskra/.local/state/iskra/history
ENVS="XDG_RUNTIME_DIR=/run/user/1000 WAYLAND_DISPLAY=wayland-1 HOME=/home/iskra"
pid() { pgrep -f 'iskra-history daemon' | head -1; }
as() { su iskra -c "$ENVS $*"; }
case $1 in
fresh)  # stop everything, empty the state, start the daemon on its own
    for w in 1 2 3; do pkill -f 'hb.sh work' || true; done
    as "iskra-agent list_windows" | grep '"id"' | grep -o '[0-9]*' | while read -r i; do as "iskra-agent window_action id=$i action=close" >/dev/null; done
    pkill -f 'iskra-history daemon' || true; sleep 1
    rm -rf $S/*; mkdir -p $S/thumbs; chown -R iskra:iskra $S; chmod 700 $S
    su iskra -c "$ENVS setsid nohup iskra-history daemon >/tmp/hist-daemon.log 2>&1 &"
    sleep 3; pid ;;
snap)   # cpu ticks (100/s), bytes written, PSS now, sizes
    p=$(pid); st=($(sed 's/^.*) //' /proc/$p/stat))
    echo "cpu_ticks=$(( ${st[11]} + ${st[12]} )) write_bytes=$(awk '/^write_bytes/{print $2}' /proc/$p/io) pss_kb=$(awk '/^Pss:/{print $2}' /proc/$p/smaps_rollup) json_bytes=$(stat -c %s $S/history.jsonl $S/history.json 2>/dev/null | head -1 || echo 0) thumbs_bytes=$(du -sb $S/thumbs | cut -f1) thumbs_n=$(ls $S/thumbs | wc -l) entries=$(cat $S/history.jsonl $S/history.json 2>/dev/null | grep -o '"id":' | wc -l)" ;;
work)   # MINUTES of scripted use; peak PSS sampled on the side
    END=$(( $(date +%s) + $2 * 60 )); rm -f /tmp/hb.peak /tmp/hb.done; echo 0 > /tmp/hb.peak
    ( while [ ! -f /tmp/hb.done ]; do p=$(pid); [ -n "$p" ] && { v=$(awk '/^Pss:/{print $2}' /proc/$p/smaps_rollup); [ "$v" -gt "$(cat /tmp/hb.peak)" ] && echo "$v" > /tmp/hb.peak; }; sleep 15; done ) &
    APPS=("COSMIC Terminal" "COSMIC Text Editor" "COSMIC Files"); n=0
    while [ "$(date +%s)" -lt "$END" ]; do
        ids=($(as "iskra-agent list_windows" | grep '"id"' | grep -o '[0-9]*')); c=${#ids[@]}
        # Apps start slowly under TCG: count processes, not windows, so launches don't pile up.
        procs=$(pgrep -c -f '^(/usr/bin/)?cosmic-(term|edit|files)( |$)' || true)
        if [ "$procs" -ge 6 ] && [ "$c" -gt 0 ] && [ $((n % 12)) = 0 ]; then as "iskra-agent window_action id=${ids[0]} action=close" >/dev/null
        elif [ "$procs" -lt 6 ]; then as "iskra-agent launch_app name=\"${APPS[$((n % 3))]}\"" >/dev/null; fi
        if [ "$c" -gt 0 ]; then
            as "iskra-agent window_action id=${ids[$((n % c))]} action=activate" >/dev/null
            sleep 2
            if [ $((n % 2)) = 0 ]; then as "iskra-agent type_text text=\"cd /tmp\"" >/dev/null; else as "iskra-agent type_text text=\"cd ~\"" >/dev/null; fi
            as "iskra-agent press_keys keys=Return" >/dev/null
        fi
        n=$((n + 1)); sleep 18
    done
    touch /tmp/hb.done; echo "steps=$n windows=$c" > /tmp/hb.work ;;
closeall) as "iskra-agent list_windows" | grep '"id"' | grep -o '[0-9]*' | while read -r i; do as "iskra-agent window_action id=$i action=close" >/dev/null; done ;;
strace) # 10 min of use under strace -c
    p=$(pid); ( strace -c -f -e trace=fsync,fdatasync,rename,renameat,renameat2 -p "$p" -o /tmp/hb.strace & echo $! > /tmp/hb.strace.pid; wait ) &
    sleep 2; "$0" work "$2"; kill -INT "$(cat /tmp/hb.strace.pid)"; sleep 3; cat /tmp/hb.strace ;;
gen)    # The session restarts a stopped daemon at once, with empty state: kill that one too, after the
        # data is written, and let the restarted one (or ours) read the year.
        pkill -f 'iskra-history daemon' || true; sleep 1; rm -rf $S/*; mkdir -p $S/thumbs; chown iskra:iskra $S $S/thumbs
        as "iskra-history gen-test-data days=365"; chown -R iskra:iskra $S
        # Keep the whole year: the default retention (90 days) would prune it when the daemon starts.
        mkdir -p /home/iskra/.config/iskra; printf "days = 0\\nmax_mb = 0\\n" > /home/iskra/.config/iskra/history.toml; chown -R iskra:iskra /home/iskra/.config
        pkill -f 'iskra-history daemon' || true; sleep 1; rm -f $S/history.jsonl $S/history.jsonl.new
        sleep 8; pgrep -f 'iskra-history daemon' >/dev/null || su iskra -c "$ENVS setsid nohup iskra-history daemon >/tmp/hist-daemon.log 2>&1 &"
        for i in $(seq 1 120); do as "iskra-history history_state" >/dev/null 2>&1 && break; sleep 5; done ;;
show)   for i in 1 2 3; do s=$(date +%s%N); as "ISKRA_HISTORY_BENCH=1 iskra-history show" 2>&1 | tr '\n' ' '; echo " wall_ms=$(( ($(date +%s%N) - s) / 1000000 ))"; done ;;
esac
EOF

wait_done() { # wait_done MINUTES: poll the guest for /tmp/hb.done
    for i in $(seq 1 $(( ($1 + 15) * 2 ))); do sleep 30; q 'test -f /tmp/hb.done' 20 >/dev/null 2>&1 && return 0; done; echo "timeout waiting for the workload" >&2; return 1; }
val() { echo "$1" | tr ' ' '\n' | sed -n "s/^$2=//p"; }

log "== history-bench $VM $LABEL: $(date -u +%FT%TZ), binary $(basename "$BIN") $(stat -c %s "$BIN") bytes, ${MIN} min of use"
# Binary and script into the guest.
( cd "$(dirname "$BIN")" && exec python3 -m http.server 8099 --bind 127.0.0.1 >/dev/null 2>&1 ) & HTTP=$!
trap 'kill $HTTP 2>/dev/null' EXIT
sleep 1
q "command -v strace >/dev/null || pacman -Sy --noconfirm strace >/dev/null 2>&1; curl -fsS http://10.0.2.2:8099/$(basename "$BIN") -o /usr/bin/iskra-history.new && chmod 755 /usr/bin/iskra-history.new && mv /usr/bin/iskra-history.new /usr/bin/iskra-history && echo installed" 300
q "echo $(printf '%s\n' "$GUEST" | base64 -w0) | base64 -d > /tmp/hb.sh; chmod +x /tmp/hb.sh"
hb() { q "/tmp/hb.sh $*" "${HBTO:-120}"; }

ph() { case " ${PHASES:-work idle strace year} " in *" $1 "*) return 0;; esac; return 1; }

# 1. the scripted use
if ph work; then
hb fresh >/dev/null
S0=$(hb snap); log "start: $S0"
q "nohup /tmp/hb.sh work $MIN >/tmp/hb.work.log 2>&1 &" 20
wait_done "$MIN"
S1=$(hb snap); log "end:   $S1"; log "$(q 'cat /tmp/hb.work')"
PEAK=$(q 'cat /tmp/hb.peak')
cpu=$(( $(val "$S1" cpu_ticks) - $(val "$S0" cpu_ticks) ))
log "CPU seconds (workload)        $(awk "BEGIN{printf \"%.1f\", $cpu/100}")"
log "Peak PSS KiB / final PSS KiB  $PEAK / $(val "$S1" pss_kb)"
log "Bytes written                 $(( $(val "$S1" write_bytes) - $(val "$S0" write_bytes) ))"
log "history.json bytes / thumbs bytes / thumbs files / entries  $(val "$S1" json_bytes) / $(val "$S1" thumbs_bytes) / $(val "$S1" thumbs_n) / $(val "$S1" entries)"
fi

# 2. idle
if ph idle; then
hb closeall >/dev/null; sleep 60
I0=$(hb snap); sleep 600; I1=$(hb snap)
icpu=$(( $(val "$I1" cpu_ticks) - $(val "$I0" cpu_ticks) ))
log "Idle CPU, 10 min              $(awk "BEGIN{printf \"%.2f s = %.2f %%\", $icpu/100, $icpu/100/6}")  (bytes written idle: $(( $(val "$I1" write_bytes) - $(val "$I0" write_bytes) )))"
fi

# 3. fsyncs under strace
if ph strace; then
log "strace -c, 10 min of use:"
HBTO=900 hb strace 10 2>&1 | tee -a "$OUT" | grep -E 'fsync|fdatasync|rename|calls|total' || true
fi

# 4. the year
if ph year; then
HBTO=1500 hb gen | tee -a "$OUT"
S2=$(hb snap); log "year: $S2"
for i in 1; do log "show x3: $(HBTO=900 hb show | tr '\n' ';')"; done
fi
log "== done $(date -u +%FT%TZ); table in $OUT"
