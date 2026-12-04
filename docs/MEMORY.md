# Memory use of Iskra Linux

Measured in the "Iskra Linux" UTM VM: 8 GB RAM, aarch64, virtio-gpu with virgl, 2560×1600 at scale 2.
PSS (proportional set size: shared pages split between the processes that map them) from
`/proc/*/smaps_rollup`; "used" from `free -m`. The script is below.

## Baseline (2026-12-04, before the changes)

Boot (image of commit ed821ce): firmware + loader 5.2 s; kernel + initrd + userspace to
`graphical.target` 7.7 s; the panel (iskra-desktop) is up 9.0 s after the kernel starts, so about
14 s from power on.

| State | `free` used | Sum of PSS |
|---|---|---|
| Desktop, idle after a fresh boot | 430 MB | 380 MB |
| + Writer, Chromium (3 tabs: Wikipedia, GitHub, Hacker News), Photos (one PNG), Player (one WAV, playing) | 1031 MB | 1214 MB |

On the previous image (before ed821ce) the same set measured 1560 MB used / 1755 MB PSS, with
Photos at 210 MB and Player at 162 MB; that did not reproduce on the new image.

Largest processes (PSS, MB), from both images:

| Process | PSS | Notes |
|---|---|---|
| cosmic-comp | 106 idle, 230 fresh, 388 with all apps | compositor; grows with client buffers |
| Chromium (12 processes) | ~575 | browser process alone 219 |
| iskra-photos | 210 | wgpu over GL (virgl) |
| iskra-player | 162 | wgpu over GL (virgl) |
| cosmic-launcher | 45–137 | runs only for Alt+Tab; wgpu over GL |
| cosmic-files-applet | 56 | desktop icons |
| iskra-writer | 44 | tiny-skia (no wgpu feature) |
| cosmic-bg | 18–26 | |
| cosmic-notifications | 17 | |
| iskra-desktop | 15–18 | panel |
| NetworkManager | 14 | |
| wireplumber + pipewire | 18 | |
| systemd-journald | 10 | |
| systemd-networkd + resolved | 6 | networkd manages the same link as NetworkManager |
| iskra-history | 2–6 | |
| iskra-agent | 3 | |

Our daemons are already small: iskra-agent and iskra-history use plain threads (no tokio), and
iskra-voice is a process per dictation, so the Whisper model is loaded only while it transcribes
and freed when it exits.

## Changes and what each saved

Measured one change at a time in the running VM (not rebooted: the boot-time effect of these
changes is not measured yet).

| Change | Where | Before → after |
|---|---|---|
| COSMIC/iced apps draw on the CPU (`ICED_BACKEND=tiny-skia`) where wgpu would use GL (virgl) | `linux/files/usr/bin/iskra-session` | cosmic-files 215 → 71 MB RSS (129 → 39 PSS); Photos 104 → 69 RSS (61 → 45 PSS); Player 49 → 40 PSS; on the old image Photos 288 → 69 and Player 239 → 55 RSS. Four apps open: 1214 → 1196 MB PSS |
| zram swap, half the RAM (3.9 GB), swappiness 180, page-cluster 0 | `linux/files/etc/systemd/zram-generator.conf`, `etc/sysctl.d/99-iskra-memory.conf`, `zram-generator` in `build-image.sh` | before: no swap at all; now idle pages can be compressed instead of the OOM killer running. Nothing swapped at these loads (2 GB of 8 in use). Kernel has only lzo/lzo-rle for zram, no zstd |
| systemd-networkd off: NetworkManager already runs enp0s1 | `build-image.sh` | −3.6 MB PSS, one fewer daemon fighting over the link; DNS still works through resolved |
| Journal capped: 64 MB on disk, 16 MB in /run | `linux/files/etc/systemd/journald.conf.d/iskra.conf` | it was 16 MB after one day and growing (36 MB after the image change); now bounded |
| Chromium memory saver on, as a recommended policy (the user can turn it off in Settings) | `linux/files/etc/chromium/policies/recommended/iskra-memory.json` | discards tabs left in the background; no change in a 45 s test (596 MB for 3 tabs), it helps long sessions |
| `lto = "fat"`, `codegen-units = 1` | `apps/iskra-{agent,history,voice}/Cargo.toml` | iskra-agent 1.47 → 1.28 MB binary; under 0.2 MB RSS |

Tried and not kept:

| Tried | Result |
|---|---|
| Chromium `--renderer-process-limit=2` | 596 → 590 MB: site isolation keeps each site in its own process anyway |
| `MALLOC_ARENA_MAX=2` (Writer, Photos, Player) | no change (±2 MB): their heap is only 8–24 MB. Most of an app's RSS is its window buffers (about 40 MB of shared memory each at 2× scale) and libraries, so mimalloc would not help either |
| cosmic-launcher on tiny-skia | 45.6 → 41.0 MB PSS while idle; it grows to 117–137 MB once Alt+Tab has drawn it, on GL. The session-wide setting above covers it |
| `panic = "abort"` | not applied: Writer and PDF catch panics (`catch_unwind`) around document parsing |
| systemd-oomd | not applied: the session's apps all live in one session scope, so oomd would end the whole desktop. With zram the kernel's OOM killer is the last resort |
| Socket activation for the agent's optional parts | not needed: iskra-agent is 3 MB, iskra-voice already runs only while dictating and frees the Whisper model when it exits |

Not ours and not changed: cosmic-comp (90–390 MB, grows with windows), cosmic-files-applet (desktop
icons, 50 MB), Chromium's browser process (~200 MB).

## How to measure

```sh
for d in /proc/[0-9]*; do
  v=$(awk '/^Rss:/{r=$2}/^Pss:/{p=$2}END{if(p!="")print p, r}' $d/smaps_rollup 2>/dev/null)
  [ -n "$v" ] && echo "$v ${d#/proc/} $(tr '\0' ' ' < $d/cmdline | cut -c1-80)"
done | sort -rn | head -40     # PSS kB, RSS kB, pid, command
```
