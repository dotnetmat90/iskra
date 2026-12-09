# Iskra implementation plan: Opus plans and reviews, Sonnet builds

Written 2026-12-09 by Opus 5.5 from the review in docs/REVIEW-2026-12-09.md. The plan is for
**Sonnet (the developer)**, working one task at a time. **Opus (the planner and reviewer)** checks
the work at each checkpoint (☑ CHECKPOINT) before the next phase starts.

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
- **Don't change `linux/build-image.sh`'s file mode,** and don't commit the mode change already
  in the working tree. This is why every git command uses `-c core.fileMode=false`.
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
| Latest arm64 image | `/home/mattryznar/iskra-linux.img` (built 2026-12-04) |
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
orb -m r1-build sudo /home/mattryznar/iskra/tools/vm/install-e2e.sh arm64 /home/mattryznar/iskra-linux.img /home/mattryznar/arch/buildroot/var/tmp/review-target/release/iskra-install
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
P1 x86_64 install path (Vivobook blockers)   ──☑ A──►  P2 laptop essentials  ──☑ B (user tests the Vivobook)──►
P3 AI: any provider and agent  ──☑ C──►  P4 Writer gaps  ──☑ D──►  P5 Grid and Stage (design first)  ──☑ E
Decisions D1–D6 (section 7) are asked at checkpoint A. Tasks that depend on them wait.
```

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

Opus also re-runs `install-e2e.sh x86_64` once. Then Opus asks the user the decisions D1–D6
(section 7). P2 starts only after the user answers.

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
     - `btrfs filesystem resize` to the used size plus 1 GiB;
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

### T3.8 Docs

- **Files:** `docs/AI.md` (status → done, and what differs from the design), `README.md` (the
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

## P5. Iskra Grid and Iskra Stage

**Design first.** Opus writes `apps/iskra-grid/ROADMAP.md` and `apps/iskra-stage/ROADMAP.md`
(scope, crates, and what moves into `iskra-office-core`) **before** Sonnet starts. The first
tasks will be:

| Task | What |
|---|---|
| T5.1 | **Move Writer's model-free parts into `apps/iskra-office-core`** (Writer ROADMAP phase 6): the zip and xml helpers, fonts, and PDF export. Writer keeps working: its tests and the corpus check pass unchanged |
| T5.2 | **Iskra Grid viewer:** open `.xlsx`, `.xls`, `.ods` and `.csv` (`calamine`), with sheets as tabs, a frozen header, number formats, and column widths. Read-only. Design: DESIGN.md, the UI kit, and Grid's colour from the app table |
| T5.3 | **Grid editing:** cell edit, the formula bar, a formula engine for the common functions (SUM, AVERAGE, IF, VLOOKUP/XLOOKUP, COUNTIF, dates), saving `.xlsx` (`rust_xlsxwriter`) and `.csv` |
| T5.4 | **Iskra Stage viewer:** `.pptx` and `.odp` slides rendered (text, images, shapes), a slide sorter, and a full-screen show |
| T5.5 | **Stage editing:** text and images on slides, layouts, and saving `.pptx` |

Each gets its own `.desktop` file, its own MIME defaults (`linux/files/etc/xdg/mimeapps.list`),
agent tools on its own socket (as Writer does), and an entry in both build scripts. The
`iskra-new-app` skill has the steps.

### ☑ CHECKPOINT E (Opus)

**Opus checks:**
- the viewers on 20 public sample files (Apache POI's and LibreOffice's test data, as for
  Writer);
- Grid and Stage against DESIGN.md;
- startup time and memory in the arm64 VM.

---

## 7. Decisions for the user (asked at ☑ A)

Until the user answers, the default is **don't build it**.

| # | Question | Options | Opus's recommendation |
|---|---|---|---|
| D1 | **Bluetooth** needs BlueZ (C). Allow it as an exception, like Chromium? | (a) allow `bluez` and add a Bluetooth page with `bluer` (a Rust binding); (b) no Bluetooth | (a): headphones and mice are basic on a laptop |
| D2 | **Video playback** needs a C decoder (ffmpeg or GStreamer). Allow one? | (a) ffmpeg through a small Rust player (video in iskra-player); (b) Chromium plays local files; (c) no video | (a), or (b) for now with an "Open video" association to Chromium |
| D3 | **Printing:** CUPS (C, every printer) or a Rust IPP Everywhere client (only driverless printers, which is most printers made since 2015) | (a) CUPS; (b) IPP Everywhere only; (c) both: IPP for Iskra apps, CUPS for Chromium | (b) first, (c) if a user's printer fails |
| D4 | **Secure Boot:** keep "turn it off", or sign? | (a) docs only; (b) our own keys enrolled with Microsoft's kept (needs a Rust or shell signer; `sbctl` is Go); (c) shim + MOK | (a) for the first Vivobook test, (b) before L9 |
| D5 | **App store:** a small Iskra "Apps" window on pacman (Rust), or COSMIC Store (Flatpak, which is C)? | (a) Iskra Apps; (b) COSMIC Store; (c) terminal only | (a) |
| D6 | **Local AI engine shipped in the image** | (a) none, connect to a user-installed one; (b) mistral.rs packaged by us; (c) Ollama from Arch (Go) | (a) now, (b) once our signed repository exists |

## 8. What is already done (by Opus, in this review's commit)

- `apps/iskra-install`: Quick install (one page, defaults, an obvious-disk preselect) and
  Advanced setup on the first page. The stuck "Back" button after a failed install is fixed.
  `quick_disk` is unit-tested. Compiled and unit-tested, **not yet run in a window**, which is
  T1.7.
- `tools/vm/`: `app.sh`, `build-all.sh`, `qemu.sh`, `qga.py`, `shot.sh`, `wait-qga.sh` and
  `install-e2e.sh`.
- `docs/REVIEW-2026-12-09.md`, `docs/AI.md`, this plan, and updates to `docs/PLAN.md`,
  `docs/INSTALL.md` and `apps/iskra-writer/ROADMAP.md`.
