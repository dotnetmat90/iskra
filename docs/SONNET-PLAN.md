# Iskra implementation plan: Opus plans and reviews, Sonnet builds

Written 2026-12-09 by Opus 5.5 from the review in docs/REVIEW-2026-12-09.md. The plan is for
**Sonnet (the developer)**, working one task at a time. **Opus (the planner and reviewer)** checks
the work at each checkpoint (☑ CHECKPOINT) before the next phase starts.

**Revised 2026-12-17** after a review of the plan itself: the order in section 0.4 changed (the
real-hardware test, a new release-readiness phase PR and the website now come before more office
work), stale paths were fixed, and section 9 gives the order of income routes.

Read this whole section before any task. If a task and this section disagree, this section wins.
If a task is unclear, **stop and ask** (one short question). Don't guess.

## 0. Rules for every task

### 0.1 Do

- **Read first:**
  - `DESIGN.md`;
  - the task's files, in full;
  - for UI work, `.claude/skills/iskra-ui-kit/SKILL.md`, and `iskra-app-review/SKILL.md` before
    you report a UI task done.
- **One task per commit.** The commit message starts with the task id, for example
  `T1.3: iskra-snap: refuse entries with more than one initrd line`, and ends with the
  `Co-Authored-By` line from your session's instructions.
- **Commit only your own hunks.** Check `git status` and `git diff --staged` before committing.
  Others may be editing the same checkout, so never stage a file you didn't change for this task,
  and use `git add -p` when a file holds other changes.
- **Run the task's build and test commands exactly as written.** Paste their last lines into your
  report.
- **Report when you finish a task.** Give:
  - the task id and the commit hash;
  - each acceptance check with its result (✅/❌) and its evidence: a command's output, or the path
    of a screenshot;
  - anything you could not do.
- **Use the shared UI kit for every UI change:** `apps/iskra-photos/src/style.rs`, included with
  `#[path = "../../iskra-photos/src/style.rs"] mod style;`. Use its colours, radii, buttons and
  rows. **Don't define new colours or fonts.**
- **Every new user-visible string gets a Polish translation** in the same commit, in the app's
  table (for example `PL` in `iskra-install/src/gui.rs`).

### 0.2 Do not

- **Don't add Qt, KDE, GTK or any C or C++ library or package.**
  - Rust only. Chromium is the one exception.
  - Before adding any crate, run `cargo tree -e normal -i <crate>` and check for `-sys` crates
    that build C code. If one appears, stop and ask.
  - Before adding any Arch package, check `pacman -Si <pkg>` for a Qt dependency. If it has one,
    stop and ask.
- **Don't push, force-push, rebase, reset, stash or switch branches.** Commit to the current
  branch (`main`). The user pushes.
- **Never commit or print secrets.**
  - No API keys, passwords, tokens or `~/.config/iskra/*` contents in the repo, the image, logs,
    test fixtures or your report.
  - Tests use obviously fake keys such as `sk-test-not-a-key`.
  - The test user `iskra` has an empty password. Never type the user's own passwords anywhere.
- **Don't create or boot a UTM VM.** All testing happens in OrbStack (section 0.3). Real hardware
  is tested only by the user (☑ CHECKPOINT B).
- **Don't change file modes, except in task TR.1.** Every git command uses
  `-c core.fileMode=false`, because the checkout sits on a shared folder that reports modes
  unreliably. `linux/build-image.sh` is recorded as 100644, which breaks a fresh clone
  (`build-live.sh` calls it directly); TR.1 fixes that in one commit and nothing else may.
- **Don't widen a task.** Unrelated bugs go in the "Found while working" list in your report.
- **Don't write to a disk other than a test image or a qcow2 file** in `~/scratch`. Never pass
  `/dev/nvme*`, `/dev/sd*` or `/dev/vd*` of the OrbStack VM itself to any tool.

### 0.3 Where things are, and the exact commands

| What | Path |
|---|---|
| Repo on the Mac | `/Users/mattryznar/OrbStack/r1-build/home/mattryznar/iskra` |
| Repo in the OrbStack VM `r1-build` (Ubuntu) | `/home/mattryznar/iskra` |
| Arch Linux ARM chroot (builds) | `/home/mattryznar/arch/buildroot`, repo mounted at `/src/iskra` |
| x86_64 Arch bootstrap tarball | `/home/mattryznar/gpu-work/archlinux-bootstrap-x86_64.tar.zst` |
| Latest images | None is kept: the old ones were deleted on 2026-12-13. Build what you need into scratch |
| Scratch for images, VMs, logs | `/home/mattryznar/scratch/` (never inside the repo) |

```sh
# git, always from the Mac, always with these flags:
rtk proxy git -c safe.directory='*' -c core.fileMode=false -C /Users/mattryznar/OrbStack/r1-build/home/mattryznar/iskra status --short

# Build, test or check ONE app (arm64 chroot). Errors, warnings and test results are printed:
orb -m r1-build sudo /home/mattryznar/iskra/tools/vm/app.sh build iskra-install
orb -m r1-build sudo /home/mattryznar/iskra/tools/vm/app.sh test  iskra-install

# Every app (about 25 min; every line must say rc=0):
orb -m r1-build sudo /home/mattryznar/iskra/tools/vm/build-all.sh

# The arm64 image (about 15 min with a warm package cache), and the x86_64 one (slower: binfmt):
orb -m r1-build sudo /home/mattryznar/iskra/linux/build-image.sh /home/mattryznar/arch/dl/ArchLinuxARM-aarch64-latest.tar.gz /home/mattryznar/scratch/arm.img
orb -m r1-build sudo /home/mattryznar/iskra/linux/x86_64/build-image.sh /home/mattryznar/gpu-work/archlinux-bootstrap-x86_64.tar.zst /home/mattryznar/scratch/x86.img

# Test VMs (TCG, headless). Guest agent, screenshots:
orb -m r1-build /home/mattryznar/iskra/tools/vm/qemu.sh x86_64 NAME -drive file=...,format=raw,if=virtio
orb -m r1-build /home/mattryznar/iskra/tools/vm/wait-qga.sh NAME 40
orb -m r1-build sudo /home/mattryznar/iskra/tools/vm/qga.py /home/mattryznar/scratch/vm/NAME.qga "command as root" 600
orb -m r1-build /home/mattryznar/iskra/tools/vm/shot.sh NAME /home/mattryznar/scratch/vm/NAME-step.png

# The installer end to end (live medium -> blank disk -> boot it):
orb -m r1-build sudo /home/mattryznar/iskra/tools/vm/install-e2e.sh arm64 /home/mattryznar/scratch/arm.img /home/mattryznar/arch/buildroot/var/tmp/review-target/release/iskra-install
```

**Notes:**
- Check the arm64 tarball's name in `/home/mattryznar/arch/dl/` before you use it.
- **Screenshots are the evidence for UI work.** Copy them to the Mac (the VM's home is at
  `/Users/mattryznar/OrbStack/r1-build/home/mattryznar/`) and give their paths in the report.
  Don't commit them, except into `docs/media/` when a task says so.
- **Screenshots through QMP `screendump` came out black** ("Display output is not active") in
  the 2026-12-09 review. Before you rely on screenshots, fix that in T1.1. Try, in order:
  1. `iskra-agent screenshot` inside the guest, copied out through qga (`base64`);
  2. `-device virtio-gpu-pci,xres=1280,yres=800` (arm64), or `-vga std` (x86_64);
  3. waiting longer after boot.

  Keep the fix in `tools/vm/shot.sh`.
- **TCG is slow.** A desktop boot takes 3–8 minutes, and an install 20–40 minutes. Run long
  commands in the background, and wait with `wait-qga.sh`, not `sleep` loops.

### 0.4 Order and checkpoints

```text
1. P1 x86_64 install path ──☑ A──► P2 laptop essentials
2. ☑ B: the user boots the live stick on a real PC (the Vivobook or a cheap ThinkPad).
   HARD GATE: until B passes, only fixes for P1–P3 and PR work may start. No new features.
3. P2b: every ❌ from B, and decisions D1–D3 (Bluetooth, video, printing) answered
4. PR release readiness: file modes, signed package repository and updates, bug reports,
   tested-hardware list, release checklist ──☑ R
5. P8 pay-what-you-want download and website ──☑ W──► first public release (the user publishes)
6. Then, driven by what users ask for:
   P3 AI (done except one-click local AI) · P7 History (done)
   P4 Writer gaps · P5 Grid · P6 Stage: HELD AT v1. No work past the v1 cut-offs.
   P9 Iskra AI Plus: code may be finished, but nothing is deployed before about 1,000 active
   users and an outside security review (☑ P).
7. The launch features (2026-12-18), right after the first public release, before more office work:
   P10 Ghost Move ──☑ GM──► P11 Talk to Iskra (local voice assistant) ──☑ T
   G1 of P10 (the ghost copy) may start once ☑ R passes: P11 and Ghost Desktop reuse it.
8. P14 Smart installer ships WITH Ghost Move (they share the first page and G2). P12 Explain my PC
   and P13 Rewind come after P11: they reuse its loop and the ghost copy.
9. P15 Iskra Drop right after ☑ GM: it needs no AI, and it is the second launch video.
```

**Why this order (2026-12-17 review):**
- Work on P3–P9 ran ahead of ☑ B, and no image has booted on a real PC yet. Everything after B
  rests on that test.
- Nothing can earn money until strangers can download an image that works and can be updated, so
  PR and P8 come before more office work.
- Grid and Stage are the largest cost in the plan and earn nothing directly.

Decisions D1–D3 are needed before the first public release, D4–D5 after it, and D7–D8 before P9
is deployed. D6 is answered (section 7).

Inside a phase, do the tasks in order unless the task says it can be done in parallel.

---

## P1. The x86_64 install path (Vivobook blockers)

The goal of P1: a live USB image for x86_64 that installs Iskra on a PC, tested in QEMU x86_64
(q35 + OVMF), with snapshots and rollback working.

### T1.1 x86_64 image on btrfs with the arm64 layout

- **Why:** `build-live.sh` and `iskra-install` need a btrfs root with a read-only `@`. The
  x86_64 image is ext4 (Blocker 1).
- **Files:** `linux/x86_64/build-image.sh` only.
- **Do:** port these parts of `linux/build-image.sh` into the x86_64 script, marking each
  difference with a `# x86_64:` comment as the script does now:
  1. the partitions: a 1 GiB ESP (not 512 MiB: snapshot kernels live there, docs/ROLLBACK.md);
  2. `mkfs.btrfs`, the subvolumes `@ @home @var_log @pkg @snapshots`, and the mounts with
     `BTRFS_OPTS`;
  3. the fstab block with the five btrfs lines and the ESP;
  4. `rootflags=subvol=@` in the boot entry;
  5. `btrfs-progs` in the package list;
  6. `iskra-snap` and `iskra-splash` in the `for app` copy list, the cargo build list and the
     `install -Dm755` list;
  7. the "Snapshots and rollback" block at the end (`linux/rollback/files`, the `iskra-snap-home`
     timer, `iskra-snap create --desc "as installed"`).

  In that last block, **don't run `mkinitcpio -P`**: it would build an initramfs that fits only
  the build machine. Run the existing generic command again instead, after the rollback files are
  in place:
  `mkinitcpio -k $(ls /usr/lib/modules) -S autodetect,kms -g /boot/initramfs-linux.img`.
- **Don't:** merge the two scripts (that is T1.8), or change `linux/build-image.sh`.
- **Build:** the x86_64 image command from section 0.3, into `/home/mattryznar/scratch/x86.img`.
- **Accept:**
  1. The build ends with `done: …/x86.img`.
  2. This prints all five subvolumes and `ro=false`, then `1` for snapshot 1:
     `orb -m r1-build sudo bash -c 'L=$(losetup -fP --show /home/mattryznar/scratch/x86.img); mount ${L}p2 /mnt && btrfs subvolume list /mnt && btrfs property get -ts /mnt/@ ro; ls /mnt/@snapshots; umount /mnt; losetup -d $L'`.
     If `-P` makes no partition nodes in OrbStack, use offsets as the scripts do.
  3. The image boots in QEMU x86_64 to the desktop (`qemu.sh x86_64 x86 -drive file=…x86.img,format=raw,if=virtio`,
     then `wait-qga.sh x86 40`). Screenshot `x86-desktop.png` shows the taskbar.
     `qga.py … "systemctl --failed --no-legend"` prints nothing.

### T1.2 Boot entries with one initrd: snapshot entries must boot on x86_64

- **Why:**
  - The x86_64 entry has three `initrd` lines (`intel-ucode.img`, `amd-ucode.img`,
    `initramfs-linux.img`).
  - `iskra-snap` (`main_kernel()`, `apps/iskra-snap/src/main.rs`) takes the first one, the
    microcode, as the initramfs.
  - So every snapshot entry would be unbootable (Blocker 2).
- **Files:** `linux/x86_64/build-image.sh` and `apps/iskra-snap/src/main.rs`.
- **Do:**
  1. In the x86_64 boot entry, remove the two `initrd /…-ucode.img` lines. mkinitcpio's
     `microcode` hook already puts the microcode into the initramfs.
  2. In `iskra-snap`, make `main_kernel()` return an error that names the entry when it has more
     than one `initrd` line: "boot entry X has N initrd lines; iskra-snap needs exactly one".
     Add a unit test for it.
- **Build and test:** `app.sh test iskra-snap`, then rebuild the x86_64 image.
- **Accept:**
  1. The new test passes.
  2. `lsinitcpio -a /boot/initramfs-linux.img`, run in the image's chroot or through qga, lists
     early CPIO / microcode.
  3. In the booted x86_64 VM, `qga "iskra-snap create --desc t12 && cat /boot/loader/entries/iskra-snap-*.conf"`
     shows one `initrd /iskra-snap/i-…` line.
  4. Reboot into that snapshot entry. Use `bootctl set-oneshot iskra-snap-<id>.conf` through qga,
     then `systemctl reboot`. `findmnt /` then shows the overlay.

### T1.3 Session parity on x86_64

- **Why:** `session-start` starts programs that the x86_64 image lacks (REVIEW section 1).
- **Files:** `linux/x86_64/build-image.sh`.
- **Do:**
  1. Add these to the x86_64 `pacman -Syu` list, each after a `pacman -Si` check for Qt:
     `cosmic-workspaces cosmic-notifications cosmic-launcher cosmic-screenshot zram-generator`,
     and `sof-firmware wireless-regdb` (laptop sound and Wi-Fi regulatory data).
  2. Enable the same services as arm64 where they apply: `iskra-splash`.
  3. Leave `systemd-timesyncd` on x86_64, unless `ntpd-rs` is added to the list; if it is, do as
     arm64 does.
- **Accept:**
  1. `qga "pacman -Q cosmic-notifications cosmic-launcher sof-firmware wireless-regdb btrfs-progs"`
     prints five lines.
  2. `qga "grep -c 'starting it again' /home/iskra/.local/state/iskra-session.log"` prints 0 after
     5 minutes on the desktop.

### T1.4 The x86_64 live medium

- **Why:** this makes the USB stick.
- **Files:** `linux/build-live.sh`, only if something fails. Document anything you change in
  `docs/INSTALL.md`.
- **Do:**
  1. `orb -m r1-build sudo /home/mattryznar/iskra/linux/build-live.sh /home/mattryznar/scratch/x86.img /home/mattryznar/scratch/x86-live.img`.
  2. Boot it in QEMU x86_64 next to a blank qcow2.
- **Accept:**
  1. Screenshot `x86-live.png` shows Iskra Install's first page, with the **Quick install**
     (primary) and **Advanced setup** buttons.
  2. `qga "iskra-install list"` shows the blank disk as usable and the live disk as refused.

### T1.5 Graphical login after install

- **Why:** `iskra-install` writes `agreety` (a text login) into the installed system's
  `/etc/greetd/config.toml`. The image itself uses cosmic-greeter.
- **Files:** `apps/iskra-install/src/lib.rs` (the `write(&root, "etc/greetd/config.toml", …)`
  call), and `docs/INSTALL.md` ("Limits" and step 5).
- **Do:**
  1. Write `[terminal]\nvt = 1\n\n[default_session]\ncommand = "cosmic-greeter-start"\nuser = "cosmic-greeter"\n`.
  2. Keep the splash drop-in, but let it conflict only if the splash really hides the greeter.
     Test both ways and keep what works.
- **Accept:**
  1. Run `tools/vm/install-e2e.sh x86_64 /home/mattryznar/scratch/x86.img <fresh x86_64 iskra-install>`.
     That needs the x86_64 binary: the x86.img build compiles it, so take `/usr/bin/iskra-install`
     out of x86.img, or rebuild the image after the change.
  2. `inst-boot.png` shows cosmic-greeter with the user "Anna Test".
  3. `e2e.log` shows `rc=0` for the install and `state=running` (or `degraded` only with an
     explained unit).

### T1.6 x86_64 end to end, unattended and encrypted

- **Files:** `tools/vm/install-e2e.sh`, which may gain an `ENCRYPT=1` mode (passphrase line 2 on
  stdin, `--encrypt`).
- **Do:** run the e2e test twice: unencrypted, then with `ENCRYPT=1`. The encrypted boot needs
  the passphrase typed at the prompt. Use QMP `send-key`, as `~/iskra-install-work/keys.py` does,
  and add a `tools/vm/type.sh NAME TEXT` helper for it.
- **Accept:**
  1. Both runs end with `DONE`.
  2. For the encrypted run, `inst-boot.png` shows the greeter after the passphrase, and `e2e.log`
     shows `/dev/mapper/iskra-root` as `/`'s source.
  3. Install times are in your report.

### T1.7 Quick install in the window, tested

- **Why:** Opus implemented Quick install (REVIEW section 5) but only unit-tested it and checked
  that it compiles. It needs a GUI run.
- **Files:** `apps/iskra-install/src/gui.rs`, for fixes only.
- **Do:** on the x86_64 live VM (T1.4):
  1. Click **Quick install**. Clicks go through `qga … "runuser -u iskra -- env XDG_RUNTIME_DIR=/run/user/1000 WAYLAND_DISPLAY=wayland-1 iskra-agent pointer_click x=… y=…"`,
     as `~/iskra-install-work/ag.sh` does.
  2. Type the name and password with `iskra-agent type_text`.
  3. Tick the box, and click **Install now**.
- **Accept:**
  1. Screenshots: `quick-1.png` (the page, with the disk preselected), `quick-2.png` (progress)
     and `quick-3.png` ("Iskra Linux is installed").
  2. The installed disk boots to the greeter.
  3. A second run with two blank disks attached shows **no** disk preselected, and "Install now"
     stays disabled until a disk is picked and the box is ticked (`quick-two-disks.png`).
  4. A Polish run (`LANG=pl_PL.UTF-8`) shows every label in Polish.

### T1.8 One build script for both architectures (can wait until after ☑ A)

- **Files:**
  - `linux/build-image.sh`, which gets `ARCH=$(uname -m)`, or `ARCH=x86_64` from the tarball's
    name;
  - `linux/x86_64/build-image.sh`, which becomes a two-line wrapper;
  - `README.md` and `docs/INSTALL.md`.
- **Do:** fold the `# x86_64:` differences into `case $ARCH` blocks. **Don't change behaviour:**
  the arm64 image must come out the same.
- **Accept:**
  1. The arm64 and x86_64 images both build.
  2. `diff <(pacman -Qq in old arm64 image) <(pacman -Qq in new arm64 image)` is empty.
  3. Both boot to the desktop in QEMU (screenshots).

### ☑ CHECKPOINT A (Opus)

**Opus checks:**
- every P1 commit diff;
- `e2e.log` and the screenshots of T1.4–T1.7;
- that `git diff` shows no change to `linux/build-image.sh`'s mode.

Opus also re-runs `install-e2e.sh x86_64` once. The decisions (section 7) are asked when section
0.4 says they are needed.

---

## P2. Laptop essentials

The goal of P2: what a Windows laptop user expects on day one. All P2 work is tested in the
x86_64 QEMU VM, where a laptop part can be faked. The rest is listed for ☑ B.

### T2.1 Brightness keys

- **Files:**
  - `apps/iskra-agent/src/main.rs`: a new tool `brightness` with `step=+N|-N` or `percent=N`.
    Move the backlight code from `apps/iskra-desktop/src/quick.rs` (`brightness`,
    `set_brightness`: sysfs, plus logind `SetBrightness`) into the agent, or share it the way
    `runner.rs` is shared;
  - `linux/files/usr/share/cosmic/com.system76.CosmicSettings.Shortcuts/v1/system_actions`:
    `BrightnessUp: "iskra-agent brightness step=+5"` and `BrightnessDown: "… step=-5"`.
- **First:** check the exact key names in cosmic-settings-config's own default file (in the
  chroot: `pacman -Ql cosmic-comp cosmic-settings | grep system_actions`, or the crate source in
  `/var/cache/cargo/git`). Don't guess them.
- **Accept:**
  1. A unit test for the step maths, clamped to 1–100% and never 0. **A black OLED is a support
     call.**
  2. In the VM there is no backlight, so the tool returns the error "no backlight". Show that
     output.
  3. Real keys are on the ☑ B checklist.

### T2.2 Battery in the tray, low-battery warning

- **Files:** `apps/iskra-desktop/src/main.rs` and `quick.rs` (or a new `battery.rs`), and an icon
  in `apps/iskra-desktop/icons/` (draw your own SVG in the style of the existing icons: no Windows
  assets).
- **Do:**
  1. Read `/sys/class/power_supply/BAT*/{capacity,status}` every 30 s (no new daemon, no upower).
  2. The tray shows the icon and the %. At 10% or below while discharging, the text uses
     `danger-text`, and one notification goes to `org.freedesktop.Notifications` over D-Bus.
     iskra-desktop has no D-Bus crate yet: add `zbus` with the same version and features as
     `apps/iskra-player/Cargo.toml` (pure Rust), or call `busctl --user call …` as `quick.rs`
     already does for brightness. Take the smaller change.
  3. At 5% or below, call `systemctl suspend` once.
- **Accept:**
  1. A unit test parses fake sysfs folders (put them in a temp dir and pass the path in).
  2. `ISKRA_BATTERY_DIR=/tmp/fakebat` (an env override, for tests only) shows 9% in a VM
     screenshot (`battery-low.png`).

### T2.3 Sleep in the Hub's power menu, and the agent

- **Files:** `apps/iskra-desktop/src/main.rs` (power menu: Lock, **Sleep**, Log out, Restart,
  Shut down), `apps/iskra-agent/src/main.rs` (`session action=suspend`), `runner.rs` (search
  "sleep" and "suspend").
- **Accept:**
  1. Screenshot of the power menu.
  2. In the VM, `iskra-agent session action=suspend` suspends; QMP `system_wakeup` resumes.
     Show the journal lines.

### T2.4 Idle dimming, screen off, and lock on suspend

- **Files:** `linux/x86_64/build-image.sh` (and `linux/build-image.sh`): the package
  `cosmic-idle`, only if it passes the `pacman -Si` Qt check. Also `linux/files/usr/lib/iskra/session-start`
  (`keep cosmic-idle &`) and its config in `linux/files/etc/skel/.config/cosmic/com.system76.CosmicIdle/v1/`.
- **Defaults:** screen off after 5 min on battery and 10 min on AC; suspend after 15 min on
  battery and never on AC.
- **Accept:**
  1. In the VM, after the timeout, the screenshot is black (`idle-off.png`).
  2. After `session action=suspend` and `system_wakeup`, the screenshot is the lock screen
     (`resume-locked.png`).
  3. **If neither cosmic-idle nor cosmic-greeter locks on suspend:**
     - add it to iskra-desktop: on logind's `PrepareForSleep(true)` signal, call
       `loginctl lock-session`;
     - use zbus;
     - re-test.

### T2.5 Touchpad: tap to click and natural scrolling as on Windows

- **Files:** `linux/files/etc/skel/.config/cosmic/com.system76.CosmicComp/v1/input_touchpad`.
- **Do:**
  - Find the format in cosmic-comp's config types (`cosmic-comp-config` crate source) first.
  - Set tap to click on, two-finger scrolling, natural scrolling on (Windows' touchpad default),
    and disable-while-typing on.
- **Accept:**
  1. The file parses: cosmic-comp logs no config error in `iskra-session.log`.
  2. Real behaviour is on the ☑ B checklist.

### T2.6 Panel clock follows daylight saving

- **Files:** `apps/iskra-desktop/src/main.rs` (`local_now`), the installer's
  `/etc/iskra/utc-offset` write (remove it), and `docs/INSTALL.md` ("Limits").
- **Do:**
  1. Read the zone from `/etc/localtime` with the `jiff` crate (pure Rust; it reads the system
     tzdb).
  2. Check `cargo tree` for C.
  3. Keep the `utc-offset` file only as a fallback when `/etc/localtime` is missing.
- **Accept:** a unit test: `Europe/Warsaw` on 2026-07-01 12:00 UTC gives 14:00, and on
  2026-12-01 gives 13:00.

### T2.7 Live image that fits a stick, and how to write it from Windows

- **Files:** `linux/build-live.sh` and `docs/INSTALL.md`.
- **Do:**
  1. After the live tweaks:
     - `btrfs filesystem resize` to the used size plus 2 GiB (1 GiB failed with "No space left
       on device": btrfs had allocated more than it used);
     - shrink the root partition with `sfdisk`;
     - `truncate` the image;
     - fix the GPT backup header with `sgdisk -e`, or `sfdisk --relocate gpt-bak-std`.
  2. Document writing the stick from Windows (Rufus, DD mode) and from macOS and Linux (`dd`),
     and **"turn off Secure Boot first (ASUS: F2 → Security → Secure Boot Control → Disabled)"**.
- **Accept:**
  1. `ls -lh` shows the live image under 8 GB.
  2. It still boots, and installs, in the e2e test.

### T2.8 Laptop checklist document

- **Files:** `docs/LAPTOP-CHECKLIST.md`, new. It extends docs/GPU.md's "Checklist for real PCs".
- **Content:**
  - the GPU checklist items;
  - Wi-Fi: join a WPA2 network in COSMIC Settings, and reconnect after suspend;
  - brightness keys, keyboard backlight, volume, mute and mic-mute keys;
  - the touchpad: tap, two-finger scroll, palm rejection;
  - the battery: % shown, and the estimate;
  - lid close → suspend → resume → locked;
  - suspend drain over 8 h;
  - HDMI out (on the dGPU);
  - webcam (`cheese` isn't Rust: use Chromium's `webrtc` test page);
  - internal mic and speakers;
  - HiDPI scale on the 2.8K OLED;
  - the USB-C charger;
  - the commands to collect when something fails (`journalctl -b`, `iskra-hw detect`,
    `lspci -nnk`, `dmesg | tail -200`).
- **Accept:** Opus reviews it.

### ☑ CHECKPOINT B (Opus, then the user on the Vivobook)

**Opus checks** the P2 diffs and screenshots, and builds a fresh x86_64 live image.

**Then the user** (not Sonnet) tests the Vivobook:
1. Install from the USB stick onto an **external USB disk** (PLAN.md section 13), with Secure
   Boot off.
2. Go through docs/LAPTOP-CHECKLIST.md.

Every ❌ becomes a task in a new section P2b, written by Opus. Installing onto the internal NVMe
next to Windows comes only after P2b passes, and only after the user has made a backup.

---

## PR. Release readiness (before the first public release)

The goal of PR: a stranger can install Iskra, get updates, and report a problem. It comes after
☑ B and P2b, and before P8's site goes live. docs/PLAN.md section 11 holds the rules for packages,
updates and keys; where a task here and that section disagree, that section wins.

### TR.1 File modes

- **Files:** the git index only.
- **Do:** `git update-index --chmod=+x linux/build-image.sh linux/x86_64/build-image.sh`, one
  commit. Check every other script that is run directly: `git ls-files -s linux tools | grep '^100644.*\.sh$'`,
  and list in the report which of them are called without `sh`/`bash`.
- **Accept:** a fresh `git clone` into scratch builds the live image without "Permission denied".

### TR.2 Signed package repository and updates (design first, by Opus)

- **Why:** an installed system has no way to get a new Iskra app or a fix. The image is built from
  source in a chroot, and nothing is packaged.
- **Opus writes** `docs/UPDATES.md` before any code:
  - one PKGBUILD per Iskra app, or one for the set;
  - a pacman repository `[iskra]`, signed;
  - what "Update" in Settings does: show what changes, check disk space and power, take an
    `iskra-snap` snapshot, then `pacman -Syu`;
  - how complete, dated package sets are tested before users get them.
- **User does this:** creates and keeps the signing key (offline or on hardware: never in Git, a
  build log or an agent's VM), chooses the hosting, and publishes.
- **Sonnet builds:** the PKGBUILDs, `tools/repo-build.sh` (builds and makes an unsigned
  repository in scratch), the image's `pacman.conf` entry, and the Settings › Updates page.
- **Accept:**
  1. In a VM installed from an older image, an update from a local test repository (signed with a
     throwaway test key made in the VM) installs a newer `iskra-settings`.
  2. A snapshot exists from before the update, and booting it gives the old version.
  3. A package with a bad signature is refused.

### TR.3 Bug reports

- **Files:** `apps/iskra-hw/src/main.rs` (`iskra-hw report`), Settings › About, `docs/SUPPORT.md`,
  `.github/ISSUE_TEMPLATE/`.
- **Do:** `iskra-hw report` writes one text file to the user's home with `iskra-hw detect`,
  `lspci -nnk`, the image version, and the last 200 lines of `journalctl -b` and `dmesg`.
  It removes the hostname, the user name, serial numbers and MAC addresses, and uploads nothing.
  Settings › About gets a "Report a problem" button that makes the file and opens the issue page.
- **Accept:** a unit test of the redaction on a sample log, and a screenshot.

### TR.4 Tested hardware list

- **Files:** `docs/HARDWARE.md`.
- **Do:** one row per machine a person really tested: model, date, image version, and the
  docs/LAPTOP-CHECKLIST.md result. Only real results; the first row comes from ☑ B. The website's
  download page links to it.

### TR.5 Release checklist

- **Files:** `docs/RELEASE-CHECKLIST.md`.
- **Do:** the steps before the user publishes: `build-all.sh` all rc=0, both e2e installs, an
  update from the previous release (TR.2), `tools/check-secrets.sh` clean, a boot on at least one
  machine in HARDWARE.md, checksums on the download page, and known limits written down (Secure
  Boot off, and whatever D1–D3 leave out).

### TR.6 Secure Boot on (D4, asked 2026-12-18)

The user asked for Secure Boot to work out of the box. **Fully out of the box** (no BIOS change and
no key screen) needs Iskra's own shim signed by Microsoft. That is a **user step**, through
github.com/rhboot/shim-review:
- a registered legal entity, and an EV code-signing certificate for Microsoft's Hardware Dev Center;
- a reproducible shim 16.x build, a 4096-bit certificate, SBAT entries, and a kernel with lockdown
  enforced under Secure Boot;
- key protection (HSM or similar), two PGP-verified security contacts, and a generative-AI
  disclosure;
- since 27 June 2026, new shims are signed only with the Microsoft UEFI CA 2023;
- the review can take 2–3 months.

**Until then (Sonnet can build this, after the user approves fetching a signed shim):**
- **Live medium:** another distribution's Microsoft-signed shim as `BOOTX64.EFI`, MokManager
  next to it, systemd-boot as the second stage, and the kernel signed with an Iskra key. On the
  first boot with Secure Boot on, MokManager asks once to enrol Iskra's certificate from the stick.
  This is the same one-time screen as Ventoy's.
- **Installed system:** the installer makes a key for that computer (root only, never copied off
  it), signs systemd-boot and the kernel with `systemd-sbsign` (already in systemd), and queues the
  key with `mokutil --import`. A pacman hook signs every new kernel and systemd-boot. The first
  restart shows MokManager once more, to confirm with a code the installer shows.
- **Packages:** `mokutil` (C, in Arch's extra) is a new C package and needs the user's yes, as
  section 0.2 says.
- **Accept:** in QEMU x86_64 with `OVMF_CODE_4M.secboot.fd` and `OVMF_VARS_4M.ms.fd` (Microsoft's
  keys, Secure Boot on): the live stick boots after the one enrolment, the install boots after its
  one confirmation, and after a kernel update it still boots. `mokutil --sb-state` says enabled.
- **Limits to write in docs/INSTALL.md:** some newer PCs block third-party Linux loaders until
  "Allow Microsoft 3rd-party UEFI CA" is switched on in the BIOS.

### TR.7 Iskra Backup: Time Machine-style, to a USB disk or any storage (asked 2026-12-18)

The hourly `/home` snapshots are on the same disk, so they are not backups (PLAN.md section 5). The
release checklist (TR.5) needs a tested restore.

- **Engine:** **rustic** (Rust, Apache-2.0/MIT, the restic repository format). The data is
  encrypted on the PC before it leaves, deduplicated and compressed with zstd. Do not write a
  backup format. restic itself is Go, and rclone is Go: do not ship either. Package rustic in the
  Iskra repository (TR.2) if Arch's main repositories do not have it.
- **Targets (one list in Settings › Backup):**
  - a USB disk, used automatically when plugged in;
  - SFTP, which covers a **Hetzner Storage Box**, a NAS or any server;
  - S3-compatible storage: AWS S3, Hetzner Object Storage, Backblaze B2, Wasabi, MinIO;
  - a restic REST server;
  - **Iskra Cloud Backup** (D12), the same repository format on Iskra's servers.
  rustic reaches these through OpenDAL (Rust), so each target is configuration, not code.
- **Light on the PC (a hard requirement):**
  - runs as a systemd service with `Nice=19`, `IOSchedulingClass=idle` and `CPUQuota=25%`;
  - waits while on battery below 40%, on a metered connection, or in a full-screen app or call;
  - reads from the newest read-only `/home` snapshot, so it never locks or races open files;
  - only new or changed chunks are sent after the first backup;
  - upload speed can be limited, and the default is "leave half the line free";
  - Accept, measured: while the backup runs, a Writer edit and a 1080p video stay smooth, and the
    CPU stays under the quota.
- **Keep:** hourly for 24 hours, daily for 30 days, weekly for a year, and on a USB disk weekly until
  it is full. The oldest backups go first.
- **Keys:** the repository password is made by Iskra and kept in the user's keyring, and it is
  shown once as a recovery code to print or write down. Without it, nobody can restore, Iskra
  included. Target logins go to the keyring too, never to a file in `/home` in plain text.
- **Restore:**
  - P13 Rewind's timeline shows the snapshots and the backups together, marked "on this PC" or
    "on Storage Box";
  - restore a file, a folder or everything;
  - the installer offers **Restore from backup** (shared with P10 Ghost Move).
- **Files:** `apps/iskra-backup` (the rustic glue and the service, with no window), a Settings page
  `apps/iskra-settings` › Backup, and the timeline in P13.
- **Accept:** in a VM: back up to a USB image, to an SFTP container and to a MinIO container. Wipe
  the VM, install with Restore from backup, and every file matches by checksum. A backup with a
  wrong password or a damaged chunk fails loudly, never silently.

### ☑ CHECKPOINT R (Opus, then the user)

Opus reads the update path and key handling line by line and runs the TR.2 update test. The user
decides whether to publish.

---

## P3. Iskra AI: any provider, any agent (docs/AI.md)

P3 can start in parallel with P2 if a second developer is free: it touches no P2 files except
`iskra-agent/src/main.rs`. Coordinate on that file: one task at a time.

### T3.1 The `iskra-ai` crate: config, keys, migration

- **Files:** `apps/iskra-ai/` (new): `Cargo.toml`, `Cargo.lock`, `src/lib.rs` and `src/keys.rs`.
- **Dependencies:** `serde`, `serde_json`, `toml`, `ureq`. Use the versions iskra-agent already
  locks, so the image builds share them.
- **Do:**
  1. `Config::load()`, `Config::save()` (mode 0600), `Job { Chat, Quick }`, `pick(job)`, and the
     presets table from docs/AI.md.
     - The presets are **one data table**, `src/providers.rs`: a `const PROVIDERS: &[ProviderInfo]`
       with `id`, `name`, `kind`, `url`, `key_needed`, `hq_country`, `data_location` and `eu`
       (a bool).
     - Nothing else in the code names a provider.
  2. `keys::{get, set, remove}`, which use `~/.config/iskra/keys/<id>`: file 0600, folder 0700.
  3. `migrate()`, for `ai-key` and for `ai.env`.
  4. Honour `$HOME`, so the tests can use a temp home.
- **Tests:**
  1. A config round-trips.
  2. Migration from `ai-key` and from `ai.env`.
  3. The key files' modes, checked with `metadata().permissions().mode() & 0o777`.
  4. Config refuses a `local = true` provider whose URL isn't loopback.
- **Build:** `app.sh test iskra-ai`. Add `iskra-ai` to `tools/vm/build-all.sh`'s list.
- **Accept:** the tests pass, and `cargo tree` shows no `-sys` crate other than those `ureq`
  already brought in for iskra-agent (`ring`).

### T3.2 Adapters: Anthropic Messages and OpenAI-compatible, streaming and tools

- **Files:** `apps/iskra-ai/src/anthropic.rs`, `openai.rs` and `tools.rs`, and
  `tests/fixtures/*.sse`. Hand-written fixtures in each API's documented SSE format; no real
  responses with real ids.
- **Do:** `Event`, `Stop`, `stream()` and `ask()` as in docs/AI.md. Set the HTTP agent to follow
  no redirects.
- **Tests:**
  1. Each fixture parses to the expected events (text, a tool call with JSON arguments split
     across chunks, a refusal, max tokens).
  2. Tool schemas convert both ways.
  3. A `TcpListener` stub server answers like each provider: `ask()` against
     `http://127.0.0.1:<port>`.
  4. A fake key never appears in any `Err` string.
- **Accept:** the tests pass.

### T3.3 iskra-agent's `ai_ask` on iskra-ai

- **Files:** `apps/iskra-agent/src/ai.rs`, which shrinks to a call to
  `iskra_ai::ask(Job::Quick, …)`, and `apps/iskra-agent/Cargo.toml` (a path dependency).
- **Keep:**
  - the `no_key` error string: the apps match on it;
  - the image path handling;
  - the 100k character cap, which stays in the apps.
- **Accept:**
  1. The existing `json_with_and_without_fences` test still passes, after moving to iskra-ai if
     needed.
  2. In the arm64 VM with the stub server on 127.0.0.1:11434 and `ai.toml` pointing `quick` at
     it, `iskra-agent ai_ask prompt=hi` returns the stub's text.

### T3.4 The Hub's assistant on iskra-ai

- **Files:** `apps/iskra-desktop/src/ai.rs`, keeping the panel code in `main.rs`.
- **Do:**
  - Remove the HTTP code and `save_key`/`forget_key`. The panel's "add key" screen now opens
    Settings › AI.
  - Tools come from `iskra-agent tools --json`, as now. With a provider whose probe says
    `tools = false`, send no tools, and use the plain SYSTEM prompt.
- **Accept:**
  1. Desktop tests pass.
  2. A VM screenshot of a chat answered by the stub.
  3. A second screenshot where the stub returns a tool call (`list_windows`) and the panel shows
     its result.

### T3.5 Settings › AI page

- **Files:** `apps/iskra-settings/src/main.rs`. Split `ai.rs` out if `main.rs` grows past 700
  lines.
- **Do:** the page as docs/AI.md "Settings › AI" describes:
  - the cloud switch, providers (add from presets, key field, Test, Remove), two model pickers,
    and coding agents (T3.6);
  - a local servers row.
  - Keep the ember rules: AI controls use the ember tint, and the only primary button is Save.
- **Accept:**
  1. Screenshots `ai-empty.png`, `ai-anthropic.png` (key saved: the field shows "A key is saved")
     and `ai-ollama.png` (the stub's models listed).
  2. After saving, `stat -c %a ~/.config/iskra/keys/anthropic` prints `600`, and `ai.toml` holds
     no key (`grep -c sk- ai.toml` prints 0).

### T3.6 Coding agents: find and connect

- **Files:** `apps/iskra-ai/src/agents.rs` (new) and the Settings page.
- **Do:**
  1. Use the agents table in docs/AI.md. `which` finds each one. Connect runs the agent's own
     `mcp add` where it has one; otherwise it parses the config file and writes it back with only
     the `iskra` entry changed, after a `.bak` copy.
  2. Disconnect removes only that entry.
  3. "Run" opens `cosmic-term` with the agent, and only then passes the key as an environment
     variable.
- **Tests:**
  1. For each config format, connect and disconnect on a temp copy of a sample config that has
     other entries: they survive unchanged.
  2. No key is written into any file.
- **Accept:** the tests pass, and there is a screenshot of the agents section with Claude Code
  "not found" (the image has none).

### T3.7 The terminal `ai` command on the agent

- **Files:** `apps/iskra-tools/bin/ai`, which becomes `iskra-agent ai_ask prompt="$*" text="$(cat)"`
  plus help text, and both build scripts (install it to `/usr/bin/ai`).
- **Accept:** in the VM with the stub, `echo hi | ai "say it back"` prints the stub's text.

### T3.8 European AI only

- **Design:** docs/AI.md, "European AI only".
- **Files:**
  - `apps/iskra-ai/src/{lib,providers}.rs` (`[use] eu_only = true` in `ai.toml`);
  - the Settings › AI page;
  - `apps/iskra-agent/src/main.rs`: a tool `ai_settings` with `eu_only=true|false`, which returns
    the current state.
- **Do:**
  1. Enforce it in `iskra-ai` **only**, in the one function every request goes through
     (`request()`, before any network call). A provider is allowed when either:
     - its `eu` is true in `PROVIDERS` (Mistral AI);
     - or its URL is loopback (local models).

     Custom providers are never EU-eligible unless loopback. AI Plus is eligible only per T9.5.
  2. The refusal error is "European AI only is on: <provider> is not a European provider. Choose
     Mistral or a local model in Settings › AI." The Hub, Writer, Grid, Stage and the agent show
     it as it is.
  3. **The Settings switch:**
     - It is labelled "European AI only (Mistral AI and models on this computer)".
     - Under it, one line says: "A US company's EU region is not the same: the company is still
       under US law. Those regions are not offered here."
     - With the switch on, the model pickers grey out non-EU providers and give the reason.
- **Tests:**
  1. With `eu_only = true`, a test HTTP stub records every request.
  2. Call `ask()` and `stream()` with the Anthropic, OpenAI, OpenRouter, custom-non-loopback and
     Plus-with-`eu:false` providers pointed at the stub: **each must fail before the stub sees a
     request** (assert the stub's request count is 0).
  3. Mistral and an Ollama stub on 127.0.0.1 succeed.
  4. A test that every `PROVIDERS` row with `eu = true` has `hq_country` and `data_location` in
     the EU.
- **Accept:** the tests pass, and there is a screenshot of the switch on, with Anthropic greyed out.

### T3.9 Installer: AI off by default, European-only as a visible choice

- **Files:** `apps/iskra-install/src/{lib,gui}.rs` and `docs/INSTALL.md`.
- **Do:**
  - `Config` gains `ai_eu_only: bool` (default false).
  - The Quick install page and the Advanced Summary page show one line: "AI: off until you turn it
    on in Settings". Under it is a tick box, "When I turn AI on, use European AI only", off by
    default.
  - If the box is ticked, the installer writes `/home/<user>/.config/iskra/ai.toml` with only
    `[use]\neu_only = true` (owned by the user, 0600). Otherwise it writes nothing; no `ai.toml`
    still means AI is off.
- **Accept:**
  1. A unit test for the file contents.
  2. An e2e run with the box ticked: `cat` and `stat` of the file show this content and mode
     `600`, owned by `ania`.
  3. Screenshot.

### T3.10 Docs

- **Files:** `docs/AI.md` (status → done, what differs from the design, and the European-only section), `README.md` (the
  AI line), and `docs/LINUX-DESKTOP.md` (the MCP section names every agent, not only Claude Code).
- **Accept:** Opus reviews it.

### ☑ CHECKPOINT C (Opus)

**Opus checks:**
- the diff of key handling, line by line (`keys.rs`, redirects, logs, error strings);
- that no test uses a real-looking key.

Opus runs `grep -rn "sk-ant\|sk-proj\|AIza" apps/ docs/`, which must find nothing but fake keys.

---

## P4. Writer gaps (apps/iskra-writer/ROADMAP.md)

Each task is one commit and ends with `app.sh test iskra-writer` green and the corpus check. The
corpus numbers must not get worse.

The 230-file test corpus is **not on this machine any more**: only its old report is, at
`~/arch/buildroot/var/tmp/corpus-report.txt`. So T4.0 comes first.

| Task | What | Files | Accept |
|---|---|---|---|
| T4.0 | **Corpus back.** `tools/corpus-fetch.sh` sparse-clones (`git clone --filter=blob:none --sparse`) Apache POI's `test-data/document` and LibreOffice's `sw/qa/extras/ooxmlexport/data` (only files under 300 KB) into `/home/mattryznar/scratch/corpus/{poi,lo}`, outside the repo. Then run `iskra-writer check` on it in the chroot, and save the report as the new baseline in `~/scratch/corpus-baseline.txt` | `tools/corpus-fetch.sh` (new) | The report's totals are in your report, next to the ROADMAP's (213 read, 211 round-trip, 153/170 pages equal). Explain any difference |
| T4.1 | **Polish UI.** A `tr()` table for every label in `src/ui/`. The language comes from `LANG`. | `src/ui/i18n.rs` (new), and all of `src/ui/*` | Screenshot of the ribbon with `LANG=pl_PL.UTF-8`. A test lists every label key and checks that each has a Polish entry |
| T4.2 | **Regex find and replace**, with a "Match case / Whole word / Regular expression" toggle. The `regex` crate is pure Rust | `src/doc/edit.rs` (search) and the find panel in `src/ui/mod.rs` | Unit tests: groups in the replacement (`$1`), and no match across paragraph ends |
| T4.3 | **Ruler**: horizontal, with indent markers and tab stops you can drag. One undo step per drag | `src/ui/page.rs` and `chrome.rs` | Screenshot. Unit test: dragging the first-line indent by 1 cm sets `ind.firstLine` to 567 twips in the saved .docx |
| T4.4 | **Printing.** Waits for decision **D3**. If it's IPP: IPP Everywhere through the `ipp` crate (pure Rust check first). Discover with mDNS (`mdns-sd`, pure Rust), send the PDF that `render/pdf.rs` makes | `src/ui/` and a new `src/print.rs`; the same code in iskra-pdf for its "Print" | Test against a fake IPP server (`ipp` has a server example, or write a stub). In the VM, the job file arrives |
| T4.5 | **Text boxes and shapes**: read and keep `wps:wsp` text boxes and rectangles/ellipses from .docx, lay them out as floats, and insert them from Insert | `src/doc/model.rs`, `src/io/docx.rs`, `src/layout/mod.rs` and the UI | A round-trip test with a generated sample. Screenshot |
| T4.6 | **Equations**: read OMML, render it with a small layout of our own (fractions, scripts, roots, matrices), keep it on save | `src/io/docx.rs` and a new `src/layout/math.rs` | Tests with 5 sample equations. Screenshot |
| T4.7 | **Image wrapping from the UI** (square, tight, top and bottom), using the float layout that exists | the UI only | Screenshot, and a .docx round trip |

### ☑ CHECKPOINT D (Opus)

Opus runs the corpus and compares the numbers with the ROADMAP's. Opus also reviews the
screenshots with the `iskra-app-review` skill.

---

## P5. Iskra Grid (spreadsheet)

**Scale, honestly:**
- A spreadsheet at Excel or LibreOffice Calc level is many months of work.
- The goal here is **Grid v1, "good enough for home and school"**, defined below. Everything past
  it is the Grid ROADMAP, not this plan.
- Grid comes before Stage: more people need a spreadsheet.

**Every Grid task follows the rest of this plan:**
- Rust only; the shared UI kit; Polish strings.
- Writer's patterns:
  - a ribbon with icons;
  - a templates gallery;
  - an agent socket at `$XDG_RUNTIME_DIR/iskra-grid.sock` (`grid_*` tools);
  - recovery files every 20 s in `~/.local/share/iskra/grid/recovery`.

**Grid v1 is done when** a user can do the following with no data lost when the file is opened
again in Excel and in LibreOffice:
- open a household budget, a class grade book or an invoice made in Excel or LibreOffice;
- edit it, with formulas recalculating;
- sort and filter it, and add a bar chart;
- print it or save it as PDF;
- save it as `.xlsx`.

### T5.0 Grid design and crate choice (Opus, before any code)

Opus writes `apps/iskra-grid/ROADMAP.md`. It covers:
- **The v1 cut-off** above.
- **The crate choice.** For each of `calamine` (read), `rust_xlsxwriter` and `umya-spreadsheet`
  (write), the ROADMAP records:
  - its licence;
  - its last release and open-issue activity;
  - its pure-Rust status (`cargo tree`);
  - a 10-line spike that round-trips a sample.
- **The module split:** `model`, `formula` (parser, evaluator, dependency graph), `io`, `layout`
  (grid geometry), `render`, `ui`.
- **What moves to `apps/iskra-office-core`** (T5.1).

Sonnet starts only after ☑ G0: the user has seen the ROADMAP.

### T5.1 `iskra-office-core`

- **Files:** a new library crate, `apps/iskra-office-core`, and Writer's `Cargo.toml` and `src/io/`.
- **Do:** move the parts that aren't Writer-specific into the new crate, and have Writer depend on
  it: the zip and XML helpers (`src/io/xml.rs`), font loading (`src/layout/fonts.rs`), PDF export
  helpers, and the template gallery's file handling.
- **Accept:**
  1. `app.sh test iskra-writer` passes unchanged.
  2. The T4.0 corpus numbers are identical.
  3. Writer's binary size changes by less than 5%.

### T5.2 Grid model and virtual grid

- **Files:** `apps/iskra-grid/` (new; follow `.claude/skills/iskra-new-app/SKILL.md`), with
  `src/model.rs`, `src/ui/grid.rs` and `src/main.rs`.
- **Do:**
  - A sparse cell store: rows map to cells, with no `Vec` per row.
  - A canvas widget that draws only the visible cells, with column and row headers, selection,
    keyboard navigation, cell editing, multiple sheets as tabs at the bottom, and undo/redo
    (invertible ops, as in Writer).
- **Accept:**
  1. A unit test: 1,000,000 rows × 10 columns of numbers load in under 1 s in release mode, in the
     chroot. Hold the sizes in a const so the test is honest.
  2. A screenshot of the grid scrolled to row 999,990.
  3. Scrolling 1M rows with PageDown does not drop below 30 fps. Measure the frame time with
     `ISKRA_FPS=1` (add that env switch).

### T5.3 Formula engine

- **Files:** `apps/iskra-grid/src/formula/{lexer,parser,eval,functions,graph}.rs`.
- **Do:**
  1. **The parser:** A1 and A1:B2 references, sheet references, absolute `$`, ranges, strings,
     numbers, booleans, errors (`#DIV/0!`, `#N/A`, `#REF!`, `#VALUE!`, `#NAME?`), and operators
     with Excel's precedence.
  2. **The dependency graph:** recalculate only dirty cells, and detect cycles (`#CIRC!`, shown
     as Excel shows them).
  3. **About 80 functions:**
     - math: SUM, AVERAGE, MIN, MAX, COUNT, COUNTA, COUNTBLANK, ROUND, ROUNDUP, ROUNDDOWN, INT,
       MOD, ABS, POWER, SQRT, PRODUCT, SUMPRODUCT;
     - conditional counts and sums: SUMIF, SUMIFS, COUNTIF, COUNTIFS, AVERAGEIF, AVERAGEIFS;
     - logic: IF, IFS, IFERROR, IFNA, AND, OR, NOT, XOR, SWITCH, CHOOSE;
     - lookup: VLOOKUP, HLOOKUP, XLOOKUP, INDEX, MATCH, XMATCH, OFFSET, ROW, COLUMN, ROWS, COLUMNS;
     - text: CONCAT, CONCATENATE, TEXTJOIN, LEFT, RIGHT, MID, LEN, LOWER, UPPER, PROPER, TRIM,
       SUBSTITUTE, REPLACE, FIND, SEARCH, TEXT, VALUE, REPT, EXACT;
     - dates: TODAY, NOW, DATE, YEAR, MONTH, DAY, WEEKDAY, WEEKNUM, EDATE, EOMONTH, DATEDIF,
       NETWORKDAYS, WORKDAY, HOUR, MINUTE, SECOND, TIME;
     - statistics: MEDIAN, MODE, STDEV, VAR, LARGE, SMALL, RANK;
     - type checks: ISBLANK, ISNUMBER, ISTEXT, ISERROR.
  4. **Numbers:** Excel's 1900 date system and its floating-point display (15 significant
     digits).
- **Accept: golden tests.**
  - `tests/golden/*.ods` and `.xlsx` are files where every formula cell has the value
    LibreOffice computed.
  - Make them with `soffice --headless --convert-to` on the Mac **only if the user has LibreOffice
    there**. Otherwise Opus provides them. **Don't install LibreOffice into any image.**
  - The test opens each file, recalculates and compares every formula cell with the stored value
    (numbers to 1e-9 relative).
  - 100% pass on at least 300 formula cells across all 80 functions.

### T5.4 Formats: xlsx, ods, csv; formats and locale

- **Files:** `apps/iskra-grid/src/io/{xlsx,ods,csv}.rs` and `src/format.rs`.
- **Do:**
  - Reading and writing use the crates chosen in T5.0.
  - Number formats: general, number, currency, percent, date, time and custom codes (`0.00`,
    `#,##0`, `dd.mm.yyyy`).
  - Polish locale: the decimal separator is a comma, a space separates thousands, and dates are
    `dd.mm.yyyy`; it follows `LANG`.
  - Formulas are stored in English function names; they could be shown localised later. **v1
    shows English names**, as LibreOffice can.
  - Column widths, row heights, merged cells, bold, italic, fill colour, borders and frozen panes
    are kept.
- **Accept:** round-trip tests on 20 public sample files: Apache POI's `test-data/spreadsheet`
  and LibreOffice's `sc/qa/unit/data/xlsx` and `ods`, fetched by `tools/corpus-fetch.sh grid`.
  Values, formulas, merges and number formats are unchanged after open → save → open.

### T5.5 Copy and paste with Excel and LibreOffice

- **Files:** `apps/iskra-grid/src/clipboard.rs`.
- **Do:**
  - Copy writes `text/plain` (tab-separated) and `text/html` (a `<table>`), as both Excel and
    LibreOffice read them.
  - Paste reads HTML tables, then TSV.
- **Accept:** unit tests on HTML samples saved from Excel's and LibreOffice's clipboard.
  Opus provides the samples if Sonnet has none.

**☑ CHECKPOINT G1 (Opus):** the golden tests, round trips, the 1M-row screenshot, and the design
review with `iskra-app-review`.

### T5.6 Sort, filter, freeze panes

- **Do:**
  - Sort the selection or the table by one or more columns.
  - An AutoFilter dropdown per header (values list, text contains, number greater/less than).
  - Freeze the top row and first column.
  - All of it is kept in xlsx.
- **Accept:** unit tests, a round trip, and a screenshot.

### T5.7 Conditional formatting

- **Do:** cell rules (greater than, between, equal, text contains), colour scales (2 and 3
  colours), and data bars. They are read and written in xlsx.
- **Accept:** a round trip and a screenshot.

### T5.8 Charts (bar, line, pie)

- **Files:** `apps/iskra-grid/src/chart.rs`.
- **Do:**
  - Draw with the same renderer as the grid (tiny-skia).
  - Read and write `xl/charts/chartN.xml` for these three types; other chart types are kept as
    they are and shown as a placeholder.
  - Use the activity and app colours from DESIGN.md for the series, not ember (ember is the
    one accent).
- **Accept:** a screenshot of each type, and a round trip that leaves Excel's chart XML
  unchanged for the three types.

### T5.9 Print and PDF export, and templates

- **Do:**
  - Page setup: orientation, fit to width, print area, repeat the header row.
  - PDF export through `iskra-office-core`. Printing waits for decision D3, as T4.4 does.
  - Templates in the gallery: household budget, invoice, timesheet, grade book. All are our own
    design; **no Microsoft template content**.
- **Accept:**
  1. A screenshot of each template's PDF pages, for Opus to check by eye.
  2. A test using the `iskra_pdf` library's text extraction (no `pdftotext`) asserts that each
     template's totals appear in its PDF's text.

### T5.10 Integration

- **Do:**
  - The `.desktop` file, MIME defaults for `.xlsx`, `.xls`, `.ods` and `.csv`
    (`linux/files/etc/xdg/mimeapps.list`).
  - Hub search entries.
  - Agent tools: `grid_state`, `grid_open`, `grid_set` (cell values and formulas),
    `grid_get` (a range as JSON), `grid_action`.
  - Both build scripts.
- **Accept:**
  1. In a VM, double-clicking an `.xlsx` in COSMIC Files opens Grid (screenshot).
  2. `iskra-agent grid_get range=A1:C3` returns JSON.
  3. **The benchmark:** a 100k-row xlsx opens in under 2 s.
     - Measure it in the chroot on the arm64 machine and report the CPU.
     - The **Vivobook-class** number (Ryzen 9 5900HX) is checked by the user at ☑ G2.

**☑ CHECKPOINT G2 (Opus, then the user):** Opus checks the v1 cut-off item by item; the user opens
their own spreadsheets.

## P6. Iskra Stage (presentations)

**Scale, honestly:** **Stage v1** means "make and show a school or family presentation". PowerPoint's
animation system, SmartArt and live collaboration are out of scope.

**Stage v1 is done when** a user can do all of this, and the deck opens again in PowerPoint and
Impress with its text, images and layout kept:
- open a `.pptx` made in PowerPoint or Impress;
- edit its text and images, and add slides from layouts;
- present it full screen with a presenter view;
- export it to PDF and save it as `.pptx`.

### T6.0 Stage design (Opus)

Opus writes `apps/iskra-stage/ROADMAP.md`:
- the v1 cut-off above;
- the DrawingML subset to support: text bodies, pictures, preset shapes and tables;
- what Stage shares with Writer and Grid through `iskra-office-core`: text layout, images, PDF,
  and Grid's charts;
- themes in the Iskra style.

The user sees it at ☑ S0, before any code.

### T6.1 Slide model, canvas, slide sorter

- **Do:**
  - A slide canvas at 16:9 and 4:3, with text boxes, images and shapes from a small preset set
    (rectangle, rounded rectangle, ellipse, line, arrow).
  - Select, move, resize, undo.
  - A thumbnail strip on the left, and a sorter view with drag to reorder.
- **Accept:** unit tests for the model operations, and screenshots of both views.

### T6.2 pptx read and write, odp read, PDF export

- **Do:**
  - **pptx:** slides, layouts and masters, theme colours and fonts, text runs, pictures, preset
    shapes, tables and notes. Unknown parts are kept on save, as Writer does with docx.
  - **odp:** read only.
  - **PDF:** export through `iskra-office-core`.
- **Accept:** round-trip tests on 15 public decks (Apache POI `test-data/slideshow` and
  LibreOffice `sd/qa/unit/data/pptx`). Text, picture count and shape positions (to 1 EMU) are
  unchanged.

### T6.3 Presenting

- **Do:**
  - Full screen on the chosen output.
  - A presenter view on the second output: the current and next slide, notes, a timer and the
    clock.
  - Keys: arrows, Space, PageUp/PageDown (clickers), B for black, Esc.
- **Accept:**
  1. With two QEMU displays (`-device virtio-gpu-pci,max_outputs=2` on arm64), take screenshots of
     both.
  2. **Frame time:** a frame-time log (`ISKRA_FPS=1`) at 60 fps target on the arm64 VM, reported.
     The **60 fps on the Vivobook** check is the user's, at ☑ S2.

**☑ CHECKPOINT S1 (Opus):** round trips, screenshots, design review.

### T6.4 Layouts, themes, templates

- **Do:**
  - Six layouts: title, title and content, two content, section, picture with caption, blank.
  - Three Iskra themes from DESIGN.md's palette: dark, light, and paper.
  - Five templates: school project, family album, report, lesson, pitch.
- **Accept:** screenshots.

### T6.5 Transitions and animations, kept simple

- **Do:**
  - Transitions: fade, push, wipe.
  - Animations: per-shape appear and fade-in, on click.
  - Others found in a pptx are kept on save and played as "appear".
- **Accept:** a round trip, and a frame-time log.

### T6.6 Tables and charts from Grid

- **Do:** insert a table, and insert a chart from a pasted Grid range, using Grid's chart code
  through `iskra-office-core`.
- **Accept:** screenshot and a round trip.

### T6.7 AI: draft slides from an outline or document

- **Needs:** P3 (multi-provider AI) done.
- **Do:**
  - A "Draft slides" chip sends the outline or a Writer document's text through `ai_ask` with
    `json=true`.
  - The answer's shape is `[{layout, title, bullets[], notes}]`.
  - Slides are made from that JSON, never from free text.
  - The European-AI-only switch (T3.8) applies, as for every AI call.
- **Accept:** a test with the stub provider returning fixed JSON makes the expected slides.

### T6.8 Integration

- **Do:** the same as T5.10, for `.pptx`, `.ppt` (open only if the parser supports it; otherwise
  a clear message) and `.odp`. Agent tools: `stage_state`, `stage_open`, `stage_add_slide`,
  `stage_set_text`, `stage_export_pdf`.
- **Accept:** screenshots, the agent call output, and both build scripts.

**☑ CHECKPOINT S2 (Opus, then the user):** the v1 cut-off item by item; the user presents a real
deck on the Vivobook.

## P7. History: faster, lighter, and a one-click pause in the top bar

P7 is independent of P3–P6 and of P8–P9. It can run any time after ☑ B.

**Read first:**
- `docs/LINUX-HISTORY.md`;
- `apps/iskra-history/src/{main,history,capture,wl}.rs`;
- the top bar in `apps/iskra-desktop/src/main.rs` (search "top bar").

**Today:**
- History is stored as one JSON file, `~/.local/state/iskra/history/history.json`, written whole
  by `save()`.
- Thumbnails are PNGs up to 480×300 in `thumbs/`.
- Pause is the file `paused` in the same folder, set by `history_pause on=`, and kept in memory as
  `History.paused`.

### T7.1 Measure the baseline

- **Files:** `tools/vm/history-bench.sh` (new). A results table goes into this section of the plan.
- **Do:** in the arm64 VM's desktop session:
  1. Start fresh.
  2. Run a scripted hour of use: `iskra-agent` opens, focuses and closes 6 apps in a loop, about
     every 20 s, with title changes.
  3. Record, for iskra-history:
     - CPU time from `/proc/<pid>/stat` at the start and end;
     - peak and final PSS from `smaps_rollup`;
     - bytes written from `/proc/<pid>/io` `write_bytes`;
     - the size of `history.json` and of `thumbs/`;
     - the number of fsyncs (count them with `strace -c -f -e trace=fsync,fdatasync`, attached for
       10 min).
  4. Also generate a **one-year test history**, `iskra-history gen-test-data days=365` (a new
     hidden subcommand: about 150 entries a day with fake thumbnails), and time `iskra-history show`
     until the first frame.
- **Accept:** the table is filled in, with the method written next to it, so T7.3 can repeat it
  exactly.

| Measure (one scripted hour) | Baseline (T7.1, 2026-12-09) | After T7.2 |
|---|---|---|
| CPU seconds | 55.5 (TCG, 69 steps) | 24.2 (86 steps) |
| Idle CPU, 10 min, no window changes | 0.93 s = 0.15 % | 0.00 s = 0.00 % |
| Peak / final PSS | 13.5 MB / 13.5 MB | 7.7 MB / 7.7 MB |
| Bytes written | 5.16 MB (65 entries) | 2.03 MB (88 entries) |
| fsync calls | 0 fsync; 14 `renameat` in 10 min of use (strace -c) | 0 fsync, 0 rename (append-only log) |
| `history.json` + `thumbs/` size | 20 KB + 997 KB (65 thumbs) | log ~1 row per entry + 300 KB JPEG (88 thumbs) |
| Timeline open, 1 year of data (54,750 entries) | first frame 12.0 s, 8.4 s, 7.0 s (wall 14.3, 10.0, 8.8 s) | first frame 10.4, 10.1, 9.2 s (wall 13.7, 13.4, 12.3 s). NOT < 500 ms: list 0.3-0.5 s and flat in data size, fonts 1 s, the ~8 s draw is an emulated-CPU software-rendering floor (an empty history also needs 7-9 s) |

**Method (T7.3 and the after run repeat it with `tools/vm/history-bench.sh VM BINARY 60 LABEL`):**
arm64 test VM `history` (TCG, 4 vCPUs, 3 GB) on the 2026-12-04 image; binary built by `app.sh build iskra-history`.
Fresh state, then 60 min of scripted use (up to 6 cosmic-term/-edit/-files windows; one focus plus a
`cd` in the focused window every 20 s, the oldest window closed every 4 min). The VM is so slow that
the loop managed 69 steps; the after run is limited the same way. CPU, PSS, `write_bytes` come from the
daemon's `/proc/PID/{stat,smaps_rollup,io}`; peak PSS is sampled every 15 s. Idle: windows closed, 10 min.
fsyncs: `strace -c -f -e trace=fsync,fdatasync,rename,renameat,renameat2` for 10 min of the same use.
Year: `gen-test-data days=365` (150 entries a day), daemon restarted, three runs of
`ISKRA_HISTORY_BENCH=1 iskra-history show` (milliseconds from the start of `show` to the first frame).
Numbers are TCG (about 10x slower than the Vivobook), so compare before and after, not absolutes.
Raw output: `~/scratch/hist-vm/history-bench-baseline.txt` in the VM.

### T7.2 Optimise against the baseline

Pick by what T7.1 shows, cheapest first, and measure after each change. Keep a change only if it
helps.

1. **Writes:**
   - Debounce `save()` to at most once every 10 s, and on exit and pause.
   - Write only when something changed.
   - If T7.1 shows the JSON rewrite dominating, move to an append-only log
     (`history.jsonl` plus periodic compaction), not a database.
   - **Adding SQLite means C** (`rusqlite` bundles it). Ask first, as with every C dependency. An
     append-only log in Rust is the default.
2. **Thumbnails:**
   - Capture only after the window has kept focus for 3 s.
   - Skip the capture if the window's title and size haven't changed since its last thumbnail.
   - Store WebP or a smaller JPEG at 320×200. Check `image`'s encoder for C first; the `image`
     crate's WebP encoder is lossless only and pure Rust, so compare sizes.
3. **Idle:** no timers while nothing happens. The daemon should block on Wayland events only.
   Check with T7.1's idle measure.
4. **Retention:**
   - Keep N days (default 90) and a size cap (default 500 MB) in `~/.config/iskra/history.toml`.
   - Prune at start and once a day.
   - Settings › History and privacy gets the two fields.
5. **Timeline:** load the newest 500 entries first, then the rest in the background; load
   thumbnails as they scroll into view.

**Accept:**
1. The T7.1 table's "After" column is filled in with the same method.
2. Idle CPU rounds to 0.0%.
3. Bytes written and peak PSS are lower than the baseline.
4. The timeline's first frame on the one-year history appears in under 500 ms in the arm64 VM.
5. `app.sh test iskra-history` passes, with a new retention test.

### T7.3 One-click pause in the top bar

- **Files:**
  - `apps/iskra-desktop/src/main.rs` and `icons/` (a new `history.svg` and `history-off.svg` in
    the existing icon style);
  - `apps/iskra-history/src/main.rs`;
  - `apps/iskra-settings/src/main.rs`;
  - `apps/iskra-agent/src/main.rs`.
- **One source of truth:**
  - The `paused` file is the state, and the daemon is its only writer: it changes it on
    `history_pause`.
  - The top bar, Settings and the agent all call `history_pause` and read the state from
    `history_list`'s `paused` field, or from a new cheap `history_state` tool.
  - None of them writes the file itself.
- **The indicator:**
  - A small icon in the top bar, next to the CPU and memory numbers. It is **ember** while
    recording and **`text-3` grey with a slash** while paused, so the state never rests on colour
    alone (DESIGN.md).
  - The tooltip says "History is recording. Click to pause." or "History is paused: nothing is
    recorded. Click to resume." (in Polish too).
  - One click toggles it.
- **The agent:** `history_pause` and `history_resume` (the second is an alias for
  `history_pause on=false`).
- **Persistence:** the `paused` file survives logout and reboot, as it does today. Check this.
- **Accept:**
  1. A unit test in iskra-history: with `paused` set, feeding the recorder 100 focus events adds no
     entry and writes no thumbnail. Assert that the `thumbs/` dir is unchanged and `history.json`'s
     mtime is unchanged.
  2. A desktop test: click the indicator through `iskra-agent pointer_click`, then
     `iskra-settings` shows "Paused" (screenshot), and `iskra-history list` shows
     `"paused": true`.
  3. Log out and in: it's still paused.
  4. Screenshots of both indicator states.

**☑ CHECKPOINT H (Opus):** the before and after numbers, the pause test, and the screenshots.

## P8. Pay-what-you-want download and website

P8 comes right after ☑ R, and before any more P4–P6 work: it is the first income route (section 9,
and PLAN.md section 14). The site may be built earlier, but it goes live only after ☑ R.

**User does this:**
- buy `iskralinux.org` (and `.com`);
- create the Lemon Squeezy (or Paddle) store and the GitHub Sponsors profile;
- set up hosting and DNS (for example Cloudflare Pages);
- publish releases.

**Sonnet never** creates accounts, buys, deploys or publishes. Where a link isn't known yet, use
the placeholder `https://CHECKOUT-LINK-TBD` and list it in the report.

### T8.1 Static site in `website/`

- **Files:** `website/index.html`, `download.html`, `support.html`, `style.css` and
  `img/` (copies of `docs/media` screenshots, resized to at most 1600 px wide, as WebP or JPEG).
- **Do:**
  - Plain HTML and CSS. No framework, no build step, no JavaScript needed for anything.
  - DESIGN.md's tokens as CSS custom properties: graphite surfaces and **one** ember primary
    button per page.
  - Fonts: Inter and Space Grotesk, self-hosted from the OFL copies (Space Grotesk is vendored
    in `linux/files/usr/share/fonts/space-grotesk`); no Google Fonts.
  - Polish and English: `index.html` and `pl/index.html`.
- **Download page:**
  - Suggested amounts of $10, $20 and $30, each a hosted checkout link.
  - An always-visible "$0, just download" link straight to the downloads.
  - After paying, or choosing $0, the user lands on the same downloads section (`#get`).
  - Each image has its file name, size and SHA256, and a link to GitHub Releases. **No image is
    ever committed.**
  - "How to write the USB stick" and "turn off Secure Boot first" (from INSTALL.md).
- **Accept:**
  1. `vnu` (Nu HTML Checker) passes, or `tidy -e`. Use whichever is installable in the Ubuntu VM
     without a JVM if possible; otherwise Opus runs `vnu`.
  2. A link check (`lychee --offline website/`; lychee is Rust) shows no broken internal links.
  3. A screenshot of the download page with JavaScript off, in Chromium headless
     (`--disable-javascript`).
  4. `grep -rniE "sk_|pk_live|secret|api[_-]?key" website/` finds nothing.

### T8.2 "Support Iskra" in Settings, README, FUNDING.yml

- **Files:**
  - `apps/iskra-settings/src/main.rs`: an About page, with the version and a "Support Iskra"
    section with two links (the donate page and GitHub Sponsors), opened in Chromium;
  - `README.md`: a "Support" line;
  - `.github/FUNDING.yml`: `github: [<user's GitHub name>]` and `custom:` the donate page.
    **Ask the user for the GitHub name;** don't guess.
- **Accept:**
  1. A screenshot of Settings › About.
  2. `FUNDING.yml` parses: `python3 -c 'import yaml…'`, or check by eye if PyYAML is missing.

### T8.3 Release script (draft only)

- **Files:** `tools/release.sh` (new).
- **Do:**
  1. Build both images (or take given paths).
  2. Make the live images (`build-live.sh`).
  3. Compress them (`zstd -19 -T0`), write `SHA256SUMS`, then run
     `gh release create vX.Y.Z --draft --notes-file …` with the files.
  4. It **refuses** without `--draft`; there is no publish path in the script.
  5. It prints the sizes and checksums for `download.html`.
- **Accept:**
  1. A dry run (`--dry-run`) on a small fake image prints the commands.
  2. `sha256sum -c SHA256SUMS` passes.
  3. Running it for real is a **user does this** step.

**☑ CHECKPOINT W (Opus):** the validator and link-check output, a no-JS screenshot, no secrets, and
a read of the release script.

## P9. Iskra AI Plus (optional subscription)

**What it is:**
- An optional subscription, about $8–12 a month, so the AI in the Hub, Writer, Grid, Stage and
  dictation works without the user getting their own API key.
- **It is one more provider** in the docs/AI.md design, never required. "Bring your own key" and
  local models stay free and first-class.
- No ads and no tracking. The service stores only what billing and quotas need.

**Needs:** P3 (multi-provider AI and the European-AI-only switch) done.

**Not deployed before about 1,000 active users.** With fewer, it is billing, support and security
duty for a handful of subscribers. The code and tests may be finished earlier.

**User does this:**
- choose and create the merchant-of-record account (Lemon Squeezy or Paddle, which handles VAT);
- get the upstream provider account and keys;
- choose an **EU host** for the service (see T9.5);
- deploy;
- set the price.

**Sonnet never:**
- deploys, creates accounts or buys anything;
- touches real billing or real keys;
- commits any secret.

### T9.1 The proxy service

- **Files:** `services/iskra-ai-plus/` (new crate, its own lockfile): `src/main.rs`, `quota.rs`,
  `upstream.rs`, `auth.rs`, plus `README.md` (how to run it locally with fake keys).
- **Do:**
  1. **axum** (check `cargo tree` for C: no `openssl-sys`; use `rustls`).
  2. **Endpoints:**
     - `POST /v1/messages` and `POST /v1/chat/completions`: pass-through, streaming included;
     - `POST /v1/audio/transcriptions`;
     - `GET /v1/usage`;
     - `GET /v1/info` (`{"eu": true|false, "upstreams": [...]}`).
  3. The upstream keys come **only** from environment variables or a secrets file path given at
     start. Read them once, and never log them.
  4. **Every request** needs `Authorization: Bearer <user token>`. Tokens are stored hashed
     (SHA-256).
  5. **Monthly quota per user:** count input and output tokens from the upstream's usage fields,
     plus transcription seconds. Use one SQLite table **only if the user approves C for the
     server** (the server is not part of the OS image). Otherwise use an append-only JSON-lines
     file per month with an in-memory index. This is decision D7.
  6. **Errors:**
     - `402` `{"error":"quota_exceeded","resets":"<date>"}`;
     - `403` `{"error":"subscription_inactive"}`;
     - `401` for a bad token.
- **Tests:** a mock upstream (an axum server in the test) checks:
  - streaming chunks pass through unchanged and in order;
  - usage is counted from the final chunk;
  - quota exceeded gives 402;
  - a bad or revoked token gives 401;
  - an inactive subscription gives 403;
  - the upstream key never appears in any response or log line (capture the logs in the test).

### T9.2 Accounts, billing webhook, device sign-in

- **Files:** `services/iskra-ai-plus/src/{billing,signin}.rs`.
- **Do:**
  1. **Webhook:** `POST /webhook/billing` checks the provider's signature (HMAC-SHA256 with the
     webhook secret from the environment, in constant time), then turns a subscription on or off
     for the email in the payload.
  2. **Device sign-in:** the client asks `POST /v1/device` and gets `{code, url}`. The user opens
     the URL, enters the email and gets a magic link. The client polls `POST /v1/device/token`
     and receives the token once.
  3. Checkout is a hosted link from the provider; the service holds no card data.
  4. Email sending is a trait with a log-only implementation in dev; the real sender is configured
     by the user.
- **Tests:**
  - the webhook signature: good, bad, missing, and replayed (a timestamp older than 5 min is
    rejected);
  - the device flow end to end against the dev email sender.

### T9.3 Client: the AI Plus provider and Settings

- **Files:**
  - `apps/iskra-ai/src/plus.rs`;
  - `apps/iskra-ai/src/lib.rs` (a preset `iskra-plus`, kind `anthropic` or `openai` pass-through,
    with the URL from `ai.toml`);
  - the Settings › AI page.
- **Do:**
  - The token is stored **only** in `~/.config/iskra/ai-plus-token`, mode 0600, through `keys.rs`.
  - Settings › AI gets an "Iskra AI Plus" section with Sign in (it shows the code and opens the
    URL), Manage subscription (opens the provider's customer portal link from `/v1/info`), Sign
    out, and a usage meter from `/v1/usage`.
  - iskra-agent and the Hub use it with the same tool surface as any provider.
  - **When the quota is used up:** chips and the Hub show "Your AI Plus quota for this month is
    used up (resets on <date>). Add your own key or use a local model in Settings › AI." Then
    nothing else happens: no silent fallback to another provider.
- **Tests:**
  - against the T9.1 server running locally with a mock upstream: sign in through the device flow,
    `ask()`, 402 handling, and the token file mode;
  - `grep -rn "ai-plus-token" apps/` shows only `keys.rs` and the docs.

### T9.4 No secrets anywhere

- **Files:** `tools/check-secrets.sh` (new).
- **Do:** grep the repo, a built image (mounted read-only) and the `services/` build output for:
  - the strings of every fake key and token used in tests;
  - `ai-plus-token` contents patterns;
  - `sk-`, `pk_live`, `whsec_`;
  - `Bearer `, followed by 20+ characters.

  The script exits non-zero on any hit.
- **Accept:** it passes on the repo and on a fresh x86_64 image, and fails on a planted test file
  (shown in the report, then removed).

### T9.5 European-AI-only through AI Plus

- **Do:**
  - The client sends `X-Iskra-EU-Only: 1` whenever T3.8's switch is on.
  - The proxy then routes **only** to EU upstreams (Mistral), and refuses with
    `{"error":"eu_only_unavailable"}` if none is configured.
  - `/v1/info` reports `eu: true` only when the service is configured as EU-hosted
    (`ISKRA_PLUS_EU_HOSTED=1`, set by the user, who chose the EU host) **and** has an EU upstream.
  - With `eu: false`, the client treats AI Plus as non-EU and the switch blocks it.
- **Tests:**
  - with the switch on, a mock non-EU upstream receives no request;
  - the client refuses Plus when `/v1/info` says `eu: false`.

**☑ CHECKPOINT P (Opus, before anything is deployed):**
- Opus reads all of `services/iskra-ai-plus`: auth, quota maths, webhook verification, logging
  and secrets handling;
- Opus runs `tools/check-secrets.sh`, and lists what the user must set up.

**Deployment is a user step, after this checkpoint only.** It needs an outside human security
review first (PLAN.md section 11) if real customer money is involved.

---

## P10. Ghost Move: try your own computer on Iskra before installing

**The pitch:** boot the Iskra stick on a Windows PC and say "bring my stuff over". Ten minutes later
you are looking at your own computer, already on Iskra: your files, bookmarks, Wi-Fi and wallpaper,
your `.docx`, `.xlsx` and `.pptx` open in Writer, Grid and Stage. Then **Install it like this**,
**Keep only some**, or **Throw away**. Windows is only ever read.

**Why (web check, 2026-12-18):**
- Windows 11's Agent Workspace gives agents their own account. It does not give them a copy of
  your files with merge and undo.
- Kora OS, an AI-native Linux desktop, is announced for 2027.
- No consumer desktop offers undo of an AI's changes; that exists only in research and in server
  sandboxes.
- What brought Linux users in 2026 were concrete, demo-able wins: CachyOS's gaming and Omarchy's
  100,000 downloads in one week. Ghost Move's demo is a 30-second video.

**Needs:** ☑ B, ☑ R, the live stick, and Secure Boot (TR.6), so that it starts on a PC from the shop.

### G1 The ghost copy (shared with P11 and the later Ghost Desktop)

- **Files:** `apps/iskra-ghost/` (new, Rust): `iskra-ghost new|show|diff|keep|drop`.
- **Do:**
  - **The copy:** on the live medium, the ghost is a writable btrfs layer over the RAM overlay. On
    an installed system it is a snapshot of `@home`.
  - **The diff:** a list of files added, changed and removed, with sizes.
  - **Keep:** all of it, or chosen paths. A file the user changed since the ghost was made is a
    conflict, shown, never overwritten. **Drop:** throws the ghost away.
- **Accept:** unit tests for the diff, keep, chosen keep and conflict. After `drop`, nothing outside
  the ghost changed (compare checksums of the real files before and after).

### G2 Windows importer, read-only

- **Files:** `apps/iskra-ghost/src/windows.rs`.
- **Do:**
  - **Mount:** Windows' NTFS read-only (`ntfs3`, `ro`). A BitLocker-locked disk is reported as
    locked, never touched.
  - **Import into the ghost:**
    - Documents, Pictures, Music, Videos and Desktop;
    - Chrome and Edge bookmarks (their `Bookmarks` JSON) as an HTML file for Chromium;
    - Wi-Fi networks (`ProgramData/Microsoft/Wlansvc/Profiles`) as NetworkManager connections,
      **without passwords** (those are encrypted with Windows' DPAPI): the user types them once;
    - the wallpaper.
  - **Report:** what was found, what was skipped, and why.
- **Accept:** a test on a fake Windows folder tree, and an e2e run in QEMU with a small NTFS disk
  made by `mkntfs`. `md5sum` of the Windows disk is the same before and after.

### G3 The Ghost Move window

- **Files:** `apps/iskra-install/` (a first-page button "Try my computer on Iskra" next to Quick
  install), and `iskra-ghost`.
- **Do:**
  - **Progress:** one window shows the progress, then the result with three buttons, Install it
    like this, Keep only some, and Throw away (the shared UI kit; one ember button).
  - **Install it like this:** the normal install, then the ghost's home becomes the user's home.
  - **Polish** from the start.
- **Accept:** screenshots of each state. The e2e test installs with the ghost and boots to a desktop
  that shows the imported wallpaper and files.

### G4 The launch video and page

- **Do:** a 30-second script and a shot list in `website/ghost-move.md`, and a section on the
  download page.
- **The user records it on a real PC.** Sonnet never publishes it.

**☑ CHECKPOINT GM (Opus, then the user):** Opus reviews the read-only guarantees line by line (mount
options, no write path to the Windows disk). The user runs it on a real Windows PC.

## P11. Talk to Iskra: a local voice assistant that does the work

**The pitch:** you talk, Iskra works, all on this computer. For example: *"Zbierz faktury z
Pobranych, zrób z nich zestawienie w arkuszu i przygotuj z tego prezentację na piątek."* ("Collect
the invoices from Downloads, put them in a spreadsheet and make a presentation of it for Friday.")

1. **Plan first:** it says the plan in a few lines and shows it as a checklist.
2. **Work in a ghost:** it works in a ghost copy (P10 G1). It moves files, writes in Writer, builds
   the Grid sheet and makes the Stage deck, and the checklist ticks along.
3. **Present:** at the end it presents. Stage opens full screen on the first slide, and it says
   what it did and where the files are.
4. **Ask:** "What should I change? What's next?" You answer by voice ("bigger chart, and send me
   the deck as PDF"), and it goes round again.
5. **Keep or drop:** keep what it made, or throw the ghost away.

**All local:**
- speech in: iskra-voice (Whisper, candle);
- the model: one-click local AI (mistral.rs, Qwen3.5);
- the hands: iskra-agent's tools (files, `writer_*`, `grid_*`, `stage_*`, windows);
- nothing leaves the computer, so it works with European AI only on.

**Honest limits, to write in the docs and on the site:**
- A 2–4 B model on a laptop handles short tool chains well and long ones unevenly.
- So the design is short steps from a written plan, each step checked by the result of the tool it
  used. The ghost makes a wrong step harmless.
- A cloud provider (the user's own key, or AI Plus) can be chosen for harder jobs. It is never the
  default.

### T11.0 Speech in the image, the model after the first boot (decided 2026-12-18)

- **Whisper in the image:** the `small` model ships in the image under
  `/usr/share/iskra/voice/`, so voice works on first boot with no network. `iskra-voice` looks
  there before its download folder. `turbo` stays a download in Settings for better dictation.
  Check that the x86_64 stick still fits on 8 GB.
- **The local model after the first boot:** not in the image. On first login with a network, the
  model the P14 rules chose (2B for under 12 GB of RAM, 4B for 12 GB+ or an NVIDIA card) downloads
  in the background with one notice that can be dismissed ("Pobieram lokalną AI (1.3 GB)…"). It
  uses the one-click local AI code (`iskra-ai` `local.rs`), pinned and checked.
- **Mistral first (decided 2026-12-18):** the default local model is Mistral AI's Ministral 3
  (Apache-2.0, European, which fits the European-AI-only switch):
  - **An NVIDIA card with 6 GB+:** Ministral 3 8B, Q4_K_M (5.2 GB), from
    `mistralai/Ministral-3-8B-Instruct-2512-GGUF`.
  - **Everything else with 8 GB+ (CPU only, 16 GB laptops included):** Ministral 3 3B, Q4_K_M
    (2.1 GB), from `mistralai/Ministral-3-3B-Instruct-2512-GGUF`. The 8B is offered in Settings ›
    AI as "better, slower".
  - **Test (2026-12-18, llama.cpp on an M-series Mac, 20 Polish and English one-step desktop
    commands, `~/iskra-models/test/`):** every model scored 19/20 except MiniCPM5-2B (18/20); the
    one miss for all was "open the web browser", which the test's tool list never names.
    Ministral answered fastest because it doesn't "think" first. CPU only, 4 threads: the 8B took
    5.9 s a command, the 3B 3.0 s; an old laptop CPU is about twice as slow, so the 8B is too slow
    there. Multi-step jobs (P11) are not tested yet.
  - Qwen3.5 stays as the alternative in Settings › AI.
  - **Before switching the default,** check that the pinned mistral.rs runs Ministral 3 and calls
    tools with it, and measure the 8B's speed on the CPU of an old 16 GB laptop (target: 5+ tokens
    a second). If the 8B is too slow there, the 3B becomes the 16 GB default.
- **Use the best hardware there is, fall back to the CPU:**
  - **Already done:** an NVIDIA card from Ampere on gets the CUDA build; everything else runs on
    the CPU (`local.rs` `Hw::engine`).
  - **Split across GPU and CPU:** when the model doesn't fit in the card's memory (a 4 GB card),
    put as many layers on the GPU as fit and the rest on the CPU, using mistral.rs's device
    mapping. Check the exact option in the pinned v0.9.5 first; don't guess it.
  - **AMD and Intel graphics:** check whether the pinned mistral.rs has a Vulkan build. If not,
    those PCs use the CPU, and the docs say so.
  - **SSD offload:** no extra work. The model file is memory-mapped, so on a PC short of RAM the
    system reads parts from the SSD as needed. That is slow, so the P14 rules still pick the 2B
    model under 12 GB, and Settings › AI shows "slow on this PC" rather than failing.
  - **Accept:** on the Vivobook (RTX 3050, 4 GB) the 4B model runs split and its speed (tokens a
    second) is in the report next to the CPU-only speed.
- **Accept:** a VM with no network: voice dictation works on first boot. A VM with a network: the
  model downloads once, and the notice is shown once.

### T11.1 The loop: plan, act, check, present, ask

- **Files:** `apps/iskra-desktop/src/assistant/` (the Hub's assistant grows into this), and
  `iskra-ai` (no new provider code).
- **Do:**
  - **The plan:** the model writes a numbered plan as JSON (`[{step, tool_hint}]`), shown as a
    checklist.
  - **Each step:** one or a few tool calls, then a check of what the tool returned (a file exists,
    a cell has a value, a slide count). A failed step is retried once with the error, then marked ❌
    and the user is asked.
  - **Present:** a summary, links to the files, and Stage on its first slide when there is a deck.
  - **Ask:** "What should I change? What's next?" Each answer starts a new round, with the old plan
    and its results as context.
  - **The ghost:** the whole loop runs in a G1 ghost; Keep and Drop as P10.
- **Accept:**
  1. A test with a stub model that returns a fixed plan and tool calls: the files, the Grid sheet
     and the Stage deck exist with the expected contents.
  2. The same job with the real Qwen3.5-4B in the arm64 VM: the result, the time and the RAM use
     are in the report, failures included.

### T11.2 Voice in, push-to-talk and hands-free

- **Files:** `apps/iskra-voice` (a `listen --until-silence` mode for the loop) and the Hub.
- **Do:**
  - **Push-to-talk:** Super+Space.
  - **Hands-free:** a toggle in the Hub, off by default. **There is no always-on wake word.**
  - **Microphone indicator:** the top bar shows ember while listening, so the state never rests on
    colour alone (DESIGN.md).
- **Accept:** Polish and English test recordings (made by the user or synthetic) give the expected
  text, and the loop starts from it.

### T11.3 Voice out (waits for D9)

- **Do:** short spoken answers (the plan, "done", the questions). Long text is only shown. Until D9
  is answered, answers are text only.

### T11.4 Safety

- **Never without a click:** the assistant never sends a message, an email or a file anywhere,
  deletes outside the ghost, or runs a `.exe`.
- **Speech never approves:** a spoken "yes" never approves an outward or destructive action
  (docs/PLAN.md: "speech cannot approve actions").
- **Tests:** a stub model that asks for `send`, `rm` outside the ghost, or a sudo command is
  refused, and the refusal is shown.

**☑ CHECKPOINT T (Opus, then the user):** Opus reviews T11.4 line by line. The user tries the invoice
job in Polish on the Vivobook (RTX 3050) and on the cheap ThinkPad (CPU only).

## P12. Explain my PC: "why is it slow?" in plain words, with a fix

**The pitch:** ask *"Czemu laptop tak wolno chodzi?"* or *"Co zjada baterię?"* ("Why is my laptop
so slow?", "What's eating the battery?"). Iskra looks, answers in two or three plain sentences, and
offers **one** fix with a button. The fix runs after a snapshot, so **Undo** is one click.

**Local, from what Iskra already has:**
- CPU, memory and disk from `/proc`;
- `iskra-hw detect` (GPU and driver);
- the battery (`iskra-hw power`) and temperatures (`/sys/class/hwmon`);
- `journalctl -p warning -b`, failed units, and which apps History shows open.

The model gets a **short summary**, never the raw logs or file names.

### T12.1 Facts, then words

- **Files:** `apps/iskra-hw/src/explain.rs` (`iskra-hw explain --json`), and an agent tool
  `explain_pc`.
- **Do:**
  - **Facts:** rules in Rust find the facts: an app over 80% CPU for 2 minutes, swap in use, the disk
    over 90% full, the dGPU awake on battery, a unit failing in a loop, a hot CPU with the fan at
    its maximum.
  - **Words:** the local model only turns those facts into plain Polish or English and picks the
    fix from a **fixed list**: close an app, empty the trash and caches, put the dGPU to sleep, turn
    a failing unit off, or a power profile. It can't invent a command.
- **Accept:** unit tests on fake `/proc` and `/sys` trees for each rule, and a stub model test that
  checks the answer names only listed fixes.

### T12.2 The fix, with Undo

- **Do:**
  - **Snapshot first:** every fix takes an `iskra-snap` snapshot first.
  - **Undo:** restores it.
  - **Shown:** fixes that need root show what they will run before the click.
- **Accept:** a VM test: a fake CPU hog → the answer names it → the fix closes it → Undo is shown.

## P13. Rewind: go back to Tuesday 14:32

**The pitch:** drag History's timeline back to a moment, and that moment comes back: the files as
they were, and the windows that were open, with their documents. It first comes back **into a
ghost copy** (P10 G1). Then **Keep** (only the files you pick, or everything) or **Close**.

**From what Iskra already has:**
- History (windows, titles and thumbnails, with times);
- the hourly `/home` snapshots (`iskra-snap-home.timer`);
- the ghost copy.

### T13.1 Moment → snapshot → ghost

- **Files:** `apps/iskra-history` (a "Rewind to here" button), `iskra-snap` (the `/home` snapshot
  nearest before a time), and `iskra-ghost`.
- **Do:**
  - **Open the moment:** the button opens the nearest `/home` snapshot before that moment as a ghost.
  - **The windows:** the apps History recorded at that moment are opened in the ghost, with the
    files their titles name.
  - **The gap:** if the nearest snapshot is more than 1 hour before the moment, that is said
    plainly.
- **Accept:** a VM test: edit a file at 10:00 and 11:00, rewind to 10:30, and the ghost shows the
  10:00 version. Keep that one file; the 11:00 work elsewhere is untouched.

### T13.2 Ask for it

- **Do:** *"Przywróć to, nad czym pracowałem we wtorek po południu"* ("Bring back what I was working
  on on Tuesday afternoon") works through P11's loop. The model picks the moment from History's
  list. The user confirms the moment before anything opens.
- **Accept:** a stub model test.

## P14. Smart installer: it looks at the PC, asks three questions, done in minutes

**The pitch:** as fast as Omarchy, as smart as a person who knows PCs. The installer looks at the
computer first and only asks what it can't know.

- **It finds:**
  - the GPUs and the driver needed;
  - Windows (its version, BitLocker, free space);
  - the disks, the RAM, the battery;
  - Wi-Fi, the keyboard layout and the time zone (from the network);
  - the language Windows used.
- **It suggests, in one screen:**
  - "Next to Windows" or "Replace Windows";
  - "Bring over: Documents 12 GB, Pictures 40 GB, bookmarks, Wi-Fi" (P10 G2);
  - "Local AI: Qwen3.5-4B fits this PC (RTX 3050)", or "the 2B model; this PC has 8 GB";
  - "NVIDIA driver: yes";
  - "Apps you used on Windows that have an Iskra equivalent: Word → Writer, Excel → Grid, Chrome →
    Chromium, Steam → Steam".
- **It asks at most three things:** your name and password, Next to Windows or Replace, and what
  to bring over (all ticked). Everything else is a default you can change later.

### T14.1 Detect everything first

- **Files:** `apps/iskra-install/src/detect.rs` (new), reusing `iskra-hw detect` and P10 G2's
  Windows reader.
- **Do:**
  - **One `Detected` struct,** filled in under 3 s on real hardware.
  - **Windows apps:** read from Windows' read-only registry hive (`SOFTWARE`, the Uninstall keys)
    with a pure-Rust hive parser (check `cargo tree` for C, as section 0.2 says). They are matched
    against a **fixed table** of Iskra equivalents.
- **Accept:**
  1. Unit tests on fake trees, and a fake hive.
  2. In QEMU: the time it takes, and the struct, printed with `iskra-install detect --json`.

### T14.2 The suggestions: rules first, AI to explain

- **Do:**
  - **Rules:** the recommendation (layout, drivers, AI model size, what to bring over) comes from
    **rules in Rust**, so it is the same every time and works with no network and no model.
  - **AI to explain:** if a local model is present on the stick (D11), it only writes the
    one-sentence "why" under each choice. It also answers questions such as "co stracę, jeśli
    usunę Windows?" ("what do I lose if I remove Windows?"). It never changes a choice by itself.
- **Accept:** table tests: a gaming PC with NVIDIA, an 8 GB ThinkPad, a PC with BitLocker, and a
  PC with no Windows. Each gives the expected suggestion.

### T14.3 Fast: copy while it asks

- **Do:**
  - **Start early:** once the disk is chosen, partitioning and the system copy (`btrfs send`) start
    at once, in the background, while the user types the name and password and ticks what to bring.
  - **Import in parallel:** Windows files are copied straight into the new home, in parallel with
    the system copy.
  - **Downloads wait:** the NVIDIA driver and the local AI model download after the first boot, in
    the background, not during the install.
- **Accept:** the measured time from "Install" to "restart" on the Vivobook (the user) and in QEMU
  (Sonnet). The target is **under 5 minutes** to a booting system on an NVMe, not counting the
  Windows files.

### T14.4 One screen

- **Do:** the Quick install page becomes the smart page: the suggestions as rows with a
  one-sentence "why", each changeable, and the three questions. Advanced setup stays for people who
  want every option.
- **Accept:** screenshots in Polish and English at 1280×800, without scrolling.

**☑ CHECKPOINT SI (Opus, then the user):** the time measurement, the suggestion tests, and a real
install on the Vivobook next to Windows.

## P15. Iskra Drop: AirDrop for everyone (LocalSend protocol, pure Rust)

**The pitch:** right-click a file → **Send to…** → your phone appears → it's there. It works with
iPhone, Android, Windows, Mac and Linux on the same Wi-Fi, because Iskra speaks the open
**LocalSend protocol**; other devices use the free, open-source LocalSend app. No account, no
cloud, no internet; the files never leave the room.

**Honest limits, said on the site:**
- An iPhone needs the LocalSend app. Real AirDrop needs Apple's private Wi-Fi mode (AWDL) and
  certificates, so Iskra can't promise it.
- Both devices must be on the same network. The Wi-Fi-hotspot fallback (T15.6) covers the case
  where there's no network.

**The bar is AirDrop:** two clicks to send, one to accept, the progress on the icon, it just works.

### T15.1 The protocol, as a library

- **Files:** `apps/iskra-drop/` (new): `src/proto.rs` (lib) and `src/main.rs` (the daemon).
- **Do:** implement LocalSend protocol **v2** from its public spec
  (github.com/localsend/protocol), in pure Rust; check `cargo tree` for C (section 0.2):
  - **Discovery:** multicast UDP announce on `224.0.0.167:53317`, with the HTTP `register`
    fallback. Scan the subnet only when multicast finds nothing and the user presses Refresh.
  - **Transfer:** HTTPS on port 53317. Its self-signed certificate is made once and kept in
    `~/.local/share/iskra-drop/`; its fingerprint is the device ID. Supported calls:
    `prepare-upload`, `upload`, `cancel`, and the PIN option.
  - **Large files:** files are streamed, never held in memory. Many files go in parallel; a
    folder keeps its structure.
- **Accept:**
  1. Unit tests for every message against the spec's JSON examples.
  2. A loopback test: two instances send 1,000 small files and one 4 GB file, then checksums
     match and memory stays under 100 MB.
  3. Interop, in each direction, with the official LocalSend app on Android and iPhone (the user)
     and with the LocalSend desktop app in the VM (Sonnet).

### T15.2 The daemon and the safety rules

- **The daemon:** `iskra-drop` runs as a user service, on Iskra only, never as root.
- **Visibility,** as on AirDrop:
  - **Off;**
  - **My devices only:** paired devices by fingerprint;
  - **Everyone for 10 minutes:** goes back to My devices when the time is up.
  - The default is My devices. The top bar shows when Everyone is on.
- **Networks:** off on networks NetworkManager marks as public. Only the home and work networks
  the user trusted are used.
- **Receiving:**
  - Nothing is accepted without a click, except from a paired device with "accept automatically"
    on.
  - Files land in `~/Pobrane/Iskra Drop/` (the XDG Downloads folder).
  - A name is never trusted: `..`, absolute paths and links are refused, and an existing name gets
    " (2)".
  - A transfer that exceeds the free disk space is refused before it starts.
- **Accept:**
  1. Tests for path traversal, absolute paths, symlinks, disk full and a declined transfer.
  2. A test that a public network turns it off.
  3. Opus reviews the safety rules line by line (☑ DROP).

### T15.3 Send from anywhere

- **Files:** iskra-files (or cosmic-files' context menu), the desktop's share entry, and an
  `iskra-drop send <files>` command.
- **Do:**
  - **The Send to… window:** one small window with nearby devices as large cards (an icon by
    device type, the name, "iPhone · LocalSend"). Click one to send. Progress shows as a ring on the
    card. Several devices can be picked at once.
  - **Drag and drop:** dragging files onto the Drop icon in the top bar also sends.
  - **Text and links:** send text as well; the clipboard becomes a note on the phone.
- **Accept:** screenshots of the window in Polish and English (the ui-kit, one ember button), and
  the iskra-app-review checklist.

### T15.4 Receive like AirDrop

- **Do:**
  - **The notification:** "Ania's iPhone wants to send 3 photos (12 MB)", with thumbnails for
    images and **Accept / Decline**.
  - **After accepting:** the files open in the right app (photos in Photos, one PDF in the PDF
    app, several files in a Files window at the folder).
  - **Text:** received text goes to the clipboard, with a "Copied" notice.
- **Accept:** a VM test: accept and decline, with the resulting files and the clipboard checked.

### T15.5 Pair once, then it just works

- **Do:**
  - **Pairing:** on the first transfer, offer "Always trust Ania's iPhone". It is stored by
    certificate fingerprint, so a device that only copies the name doesn't match. Paired devices
    are listed in Settings › Iskra Drop, where they can be removed.
  - **Connecting a phone:** Settings shows a QR code with the LocalSend app's download link and
    this computer's name, so a phone is set up in one scan.
- **Accept:** tests for trust by fingerprint, and for a spoofed name being refused.

### T15.6 With no shared network (after T15.1–T15.5)

- **Do:** "Send without Wi-Fi" starts an NetworkManager hotspot and shows its QR code. The phone
  joins it, sends, and the hotspot stops itself after 10 minutes or after the transfer.
- **Accept:** a test that the hotspot starts and stops, and an end-to-end run by the user with a
  real phone.

### T15.7 Ask for it, and the launch video

- **Do:**
  - **By voice:** *"Wyślij prezentację na telefon Ani"* ("Send the presentation to Ania's phone")
    works through P11. An agent tool `drop_send(device, files)`; the user confirms the device and
    the files before anything is sent (T11.4).
  - **The video:** a 20-second video plan in `website/iskra-drop.md`: an iPhone photo appears on
    Iskra, and a PDF goes back.
- **Accept:** a stub model test, and the confirmation is required.

**☑ CHECKPOINT DROP (Opus, then the user):** the safety review, then the user sends both ways with
their own iPhone and an Android phone, 100 photos and one 2 GB video, and reports the speed.

---

## P16. Iskra Pro: certainty and help, never features held back (asked 2026-12-18)

**The pitch:** "Iskra will work on *your* PC, and if it doesn't, a person fixes it." Iskra is GPL,
so a Pro image may be shared like any other: what is sold is the testing, the guarantee and
people's time. **Free Iskra stays complete.** Nothing that works in free Iskra moves behind Pro.

**Needs:** ☑ B, ☑ R, TR.6 Secure Boot, TR.7 Backup, the signed repository (TR.2), and HARDWARE.md
(TR.4). The subscription parts need a company and billing (D8, D13).

### T16.1 Iskra Scanner (free; it is where the sales come from)

- **What:** a small Windows `.exe` in Rust, with no installer. It reads the hardware IDs (PCI, USB,
  ACPI: Wi-Fi, GPU, sound, touchpad, webcam, fingerprint reader) and the firmware state (Secure
  Boot, "Allow Microsoft 3rd-party UEFI CA" if it can be read, BitLocker, RAID/VMD storage mode,
  free disk space).
- **Report:** one page, for each device ✅ works / ⚠️ works with a limit (said plainly) / ❌ does
  not work, plus the steps before installing (for example "suspend BitLocker", "switch VMD off").
  It ends with **Get Iskra for this PC** (free) and **Iskra Pro for this PC** (paid).
- **Data:** the compatibility database is built from HARDWARE.md and from the live stick's own
  scan (the same code, run on Linux). Scans are sent only with the user's yes, and only the device
  IDs and the model name, never a serial number or a user name.
- **Files:** `apps/iskra-scanner` (one crate, built for `x86_64-pc-windows-gnu` and for Linux),
  `data/hardware.toml`.
- **Accept:** run on 3 real Windows PCs (one with VMD, one with BitLocker); every ✅ device works
  after an install, and every ❌ is a real failure.

### T16.2 Pro Stick: an image tested for that model, with a guarantee

- **What:** the buyer gives the scanner's report (or their model). They get an image tested on
  that model, with its firmware files and known fixes (Wi-Fi, NVIDIA, Intel IPU webcams, sound,
  suspend) and power settings tuned for it. Sold as a download or a pre-flashed USB stick.
- **Guarantee:** if a ✅ or ⚠️ device does not work as the report said, Iskra fixes it or refunds.
  Sold only to PCs the scanner rated ✅ or ⚠️; ❌ PCs are told so and not sold to.
- **Files:** `linux/profiles/<model>.toml` (packages, kernel options, firmware, power profile) read
  by `build-image.sh`; one profile per tested model in HARDWARE.md.
- **Accept:** a profile for the test Vivobook builds, installs and passes LAPTOP-CHECKLIST.md.

### T16.3 Install sessions and support (people's time)

- **Install session:** a booked video call or remote session: install together, move files
  (Ghost Move, P10), set up apps. One-off.
- **Pro support:** chat and e-mail with a reply within 24 hours (working days), and priority for
  bugs on the buyer's hardware.
- **Remote help:** a **Get help** button in Settings starts a session only when the user clicks
  it, shows a one-time code to read out, shows a red bar while someone is connected, and ends on
  one click. **Never a standing service or a backdoor.** Use RustDesk's Rust client code with
  Iskra's own relay server; no access without the code.
- **Files:** `apps/iskra-settings` › Help, the relay's config in `services/`.
- **Accept:** a VM session: the code is needed, the bar shows, End closes it, and after a reboot
  nothing listens.

### T16.4 The Pro subscription bundle

- Pro support (T16.3) and remote help
- Iskra Cloud Backup with a storage plan (TR.7, D12)
- Iskra AI Plus (P9), once it is deployed
- a Pro update channel: updates tested on the buyer's model before they arrive
- **Later, for offices and schools:** a list of machines, policies (updates, backup), invoices
  (faktura VAT). This comes only when there are reference users (section 9, route 5).

### T16.5 Pro Laptop

A refurbished laptop of a model in HARDWARE.md, Iskra preinstalled with its T16.2 profile, Pro for
one year, and a rescue stick with its image (section 9, route 2: warranty and returns need local
legal advice first).

**☑ CHECKPOINT PRO (Opus, then the user):** a review of the scanner's data sent, the remote help's
security and the guarantee's wording; the user sets prices (D13) and decides the launch.

## 7. Decisions for the user

Until the user answers, the default is **don't build it**. As of 2026-12-17 only D6 is answered.
**D1–D3 are needed before the first public release:** a laptop without Bluetooth headphones or
video playback loses users on its first day.

| # | Question | Options | Opus's recommendation |
|---|---|---|---|
| D1 | **Bluetooth** needs BlueZ (C). Allow it as an exception, like Chromium? | (a) allow `bluez` and add a Bluetooth page with `bluer` (a Rust binding); (b) no Bluetooth | (a): headphones and mice are basic on a laptop |
| D2 | **Video playback** needs a C decoder (ffmpeg or GStreamer). Allow one? | (a) ffmpeg through a small Rust player (video in iskra-player); (b) Chromium plays local files; (c) no video | (a), or (b) for now with an "Open video" association to Chromium |
| D3 | **Printing:** CUPS (C, every printer) or a Rust IPP Everywhere client (only driverless printers, which is most printers made since 2015) | (a) CUPS; (b) IPP Everywhere only; (c) both: IPP for Iskra apps, CUPS for Chromium | (b) first, (c) if a user's printer fails |
| D4 | **Secure Boot:** keep "turn it off", or sign? | (a) docs only; (b) our own keys enrolled with Microsoft's kept (needs a Rust or shell signer; `sbctl` is Go); (c) shim + MOK | (a) for the first Vivobook test, (b) before L9. **Asked again 2026-12-18:** the user wants it to work out of the box; see TR.6 |
| D5 | **App store:** a small Iskra "Apps" window on pacman (Rust), or COSMIC Store (Flatpak, which is C)? | (a) Iskra Apps; (b) COSMIC Store; (c) terminal only | (a) |
| D6 | **Local AI engine shipped in the image** | (a) none, connect to a user-installed one; (b) mistral.rs packaged by us; (c) Ollama from Arch (Go) | (a) now, (b) once our signed repository exists. **Answered 2026-12-15:** nothing in the image; Settings › AI downloads the engine and a model with one click |
| D7 | **SQLite (C) in the AI Plus server** (not in the OS image) | (a) allow `rusqlite` there; (b) a Rust append-only log | (a): it is a server, and billing data wants a real database |
| D8 | **Price of AI Plus, and which billing provider** | $8, $10 or $12 a month; Lemon Squeezy or Paddle | The user's call; it does not block P9's code |
| D9 | **Local voice out (P11)** needs a text-to-speech engine. The good small ones (Piper, Kokoro) run on onnxruntime (C++) | (a) text-only answers; (b) allow one C++ exception for TTS, as Chromium; (c) a candle (pure Rust) port of a small TTS model, which is more work | (a) for the first release, then (c) if voice answers prove wanted |
| D11 | **A local model on the live stick** for the smart installer's explanations (P14) | (a) none: the rules and fixed sentences only; (b) Qwen3.5-2B on the stick (+1.3 GB, the stick needs 16 GB) | (a) first: the rules make the installer smart, the model only adds chat |
| D12 | **Iskra Cloud Backup:** run our own backup service? | (a) no: users bring their own storage (TR.7 covers that); (b) a thin service on Hetzner: Storage Boxes or Object Storage behind one Iskra login, sold as storage plans | (b) after ☑ R. The data is encrypted on the PC, so Iskra can never read it, and Hetzner costs about €2–4 per TB a month. Plans such as 100 GB for 9 zł and 1 TB for 29 zł a month. It needs a company, billing (D8) and a GDPR data-processing agreement with Hetzner first |
| D13 | **Iskra Pro prices** (P16) | Pro Stick once; Pro monthly or yearly; install session once; Pro Laptop = laptop + margin | Pro Stick ~149 zł (30 days of support included); Pro ~29 zł a month or ~249 zł a year (support, remote help, 100 GB backup, AI Plus once live); install session ~199 zł; Pro Laptop: laptop price + ~400 zł with Pro for 1 year |
| D10 | **Ghost Move's name and launch:** keep "Ghost Move", or another name; launch video before or with the first public release | | The user's call |

## 8. What is already done (by Opus, in this review's commit)

- `apps/iskra-install`: Quick install (one page, defaults, an obvious-disk preselect) and
  Advanced setup on the first page. The stuck "Back" button after a failed install is fixed.
  `quick_disk` is unit-tested. Compiled and unit-tested, **not yet run in a window**, which is
  T1.7.
- `tools/vm/`: `app.sh`, `build-all.sh`, `qemu.sh`, `qga.py`, `shot.sh`, `wait-qga.sh` and
  `install-e2e.sh`.
- `docs/REVIEW-2026-12-09.md`, `docs/AI.md`, this plan, and updates to `docs/PLAN.md`,
  `docs/INSTALL.md` and `apps/iskra-writer/ROADMAP.md`.

## 9. Income, in order (2026-12-17)

Expect very little in the first year. PLAN.md section 14 has the sponsor routes and the facts
behind them; this is only the order.

| # | Route | Starts when | Tasks |
|---|---|---|---|
| 1 | GitHub Sponsors and the pay-what-you-want download | The first public release (after ☑ R) | P8 |
| 2 | Refurbished laptops with Iskra preinstalled: one model, tested | After that model passes docs/LAPTOP-CHECKLIST.md and is in HARDWARE.md | None yet. The user decides; selling brings warranty and returns duties, so get local legal advice first |
| 2a | Iskra Pro: Scanner (free), Pro Stick with a guarantee, install sessions, then the Pro subscription | Scanner and Pro Stick after ☑ R; the subscription at about 50 paying users | P16 |
| 2b | Iskra Cloud Backup: storage plans on Hetzner, end-to-end encrypted | After ☑ R and D12 | TR.7 (the client), then the service |
| 3 | Iskra AI Plus | About 1,000 active users, and ☑ P | P9 |
| 4 | Writer, Grid and Stage packaged for other Linux systems (a wider audience for 1 and 3) | After their v1 is stable | None yet |
| 5 | Support contracts for schools and offices that want a European desktop | When there are reference users | None yet |

Grants are not planned for (PLAN.md section 14: NLnet and the Sovereign Tech Fund do not fit).
