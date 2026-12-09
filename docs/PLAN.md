# Iskra Linux plan

The plan for Iskra Linux. Written 2026-12-01; since then the desktop, History, Settings, the
installer, Writer, Photos, Player, PDF and the agent API are built (see the README). Iskra is Linux
only: the Redox OS edition was dropped on 2026-12-05.

**Goal: the Linux desktop where you can let an AI agent work and not be afraid of it.** Measured as:
*an agent given a destructive task cannot change your real files or read your keys; you see what it
changed, apply part of it, and can undo that later, including in `/home`.*

How to read it: **[fact]** was read in this repository, a package database or an official page on
2026-12-01. **[reported]** is a project's own claim, a secondary report or a search result we have not
tested. **[verify]** must be checked before we rely on it. Anything called a **target** is a goal,
never a measurement. "Not stated" means not found in the pages we read; it does not prove that
something is missing. Sources are in section 16.

## 0. Status, 2026-12-09

A review on 2026-12-09 (docs/REVIEW-2026-12-09.md) built and tested every app in OrbStack. Every
app builds, and all their tests pass.

The plan for the next work is docs/SONNET-PLAN.md: small tasks for a developer model, with review
checkpoints. Its order:

1. **The x86_64 install path (P1).**
   - The ASUS Vivobook is **not installable yet**: the x86_64 image is ext4, so no x86_64 live
     medium can be built.
   - `iskra-snap` would take the microcode image as the initramfs.
   - Secure Boot must be turned off.
2. **Laptop essentials (P2):**
   - brightness keys, battery, Sleep, idle and lock, touchpad, a smaller live image;
   - then the user's own Vivobook test from an external disk.
3. **AI with any provider and agent, with a European-AI-only switch (P3, docs/AI.md):** one `~/.config/iskra/ai.toml`, keys in
   `~/.config/iskra/keys/`, Anthropic and OpenAI-compatible adapters (local models included), and
   coding CLIs connected to the same `iskra-agent mcp` tools.
4. **Writer gaps (P4):** Polish UI, regex find, ruler, printing, shapes, equations.
5. **Iskra Grid (P5), then Iskra Stage (P6):** they don't exist yet. Each starts with a design and
   ends at a "v1 good enough for home and school" cut-off.
6. **History (P7):** a measured, lighter recorder, and a one-click pause in the top bar.
7. **Pay-what-you-want download and website (P8), then Iskra AI Plus (P9).** See section 14.1.

**What is new since this plan was written:**
- **The installer has a Quick install path** (section 5.3).
- **Six decisions are open** (SONNET-PLAN section 7): Bluetooth (BlueZ is C), video (ffmpeg or
  GStreamer), printing (CUPS or IPP), Secure Boot signing, an app store, and a local AI engine.

This status does not change the phases in section 13. SONNET-PLAN's P1 and P2 are the
"installer preview" work pulled forward for one machine; L8 still needs five machines.

## 1. The short version

1. **One thing must be clearly better: safe agent work** (section 4). The rest must be good enough
   that people stay.
2. **Reuse first.** microsandbox and Sandlock already claim much of the isolation, copy-on-write and
   key protection. Phase L1 tests them before we write any replacement.
3. **Stay close to Arch.** Use Arch's packages and kernel unless a measurement justifies a change. We
   add a small signed repository; we do not rebuild the distribution.
4. **Install only the firmware and drivers the machine needs**, with a way back when the hardware
   changes (section 5). This mainly saves disk space, updates and possibly boot time. **It is not the
   main way to cut idle memory or CPU use**: most hardware modules load only when needed.
5. **Lower idle use comes from running less** (section 6). We measure before and after every change.
6. **Voice is local by default and can drive the assistant.** Omarchy already has dictation, so
   dictation alone is not a selling point. Reuse Voxtype (Rust) and choose the speech model by
   measurement; it may not be Whisper (section 8).
7. **Rootless containers start on demand** (section 7). Agents never get the host's container socket.
8. **Ship the agent tool as a package for existing Arch systems before building an installer.**
   Omarchy users can try it too. If nobody wants the tool, an installer will not fix that.
9. **Sponsors are possible, but small and usually after there are users** (section 14).
10. We build with AI and say so. There are no week estimates: every phase ends at its exit test.

## 2. Where we stand against Omarchy

Omarchy's stable release is 4.5; 4.6 items are **pre-release** and may change. Recheck this table
before each release and before any public comparison.

| Area | Omarchy | Iskra Linux | Type |
|---|---|---|---|
| Agent permissions | Default-agent launches run in "don't-stop-to-ask modes" **[fact]** | Task VM by default; outside effects need approval | **Different** |
| Review before changes land | Not stated | Apply all, some or none of a task's changes | **Different [verify]** |
| Undo | System snapshots; restore does **not** cover `/home` **[fact]** | Undo per task, including applied changes in `/home` | **Different** |
| Agent action log | Usage panel; an action log is not stated | Local log of actions, approvals and network access | **Different [verify]** |
| Key protection | Account logins in private files **[fact]**; use without reading is not stated | Keys stay outside the task VM | **Different [verify]** |
| Voice to the assistant | Dictation inserts text; assistant commands are not stated | Voice request → visible text → normal task and approval | **Different [verify]** |
| Dictation | Built in: Superwhisper starts in the cloud and can run locally; Voxtype is a local option **[fact]** | Local by default | Parity; a different default |
| Secure Boot | Must be **off** to install **[fact]** | Supported and tested | **Different**, if we finish it |
| Accessibility | Not stated; some relevant pages unread | Release requirement | Do not claim a gap |
| Hardware setup | Adds packages for the machine **[fact]**; removing unneeded firmware is not stated | Minimal set, explained, can be re-run | Mostly parity |
| Kernel | Own `linux-omarchy`; a secondary summary says it uses BORE **[verify]** | Arch kernel; others only if they measure better | Parity |
| Idle use | 4.6-rc2 says it trims idle memory, without numbers **[reported]** | Published, repeatable measurements | Parity until measured |
| Containers | Docker and Compose; `sudo` by default, user not in the `docker` group **[fact]**; rootless not stated | Rootless Podman on demand; Docker optional | Different default |
| Local models | LM Studio and Ollama **[fact]**; 4.6-rc1 picks a model that fits and can run it in a container without network **[reported]** | Hardware-aware choice, loaded on demand | Parity |
| Mouse use | Floating workspaces, title bars, dock **[fact]** | COSMIC: floating by default, optional tiling | **Parity, not a gap** |
| Disk encryption | On by default **[fact]**; pages disagree on opting out | On by default | Parity |
| Install speed | Claims under ten seconds; a prebuilt image plus packages for the machine **[reported]** | Correct and recoverable first | **Omarchy ahead** |
| Dual boot, unattended install | Both **[fact]** | After the first preview | **Omarchy ahead** |
| ARM | Preliminary **[fact]** | x86_64 only at first | **Omarchy ahead** |
| Themes, polish, community, money | $23.95M pledged, paid staff **[fact]** | Small project | **Omarchy ahead** |

**"Every feature Omarchy does not have" is not a useful goal:** the list changes every release and
would bury the one thing we do best. A feature gets in if it makes agent work safer, makes the
computer measurably better, or is needed for daily use.

Ubuntu (Workshop) and openKylin (built-in agent) are competitors too, as are standalone sandboxes.
Never claim to be "first" or "the only one".

## 3. Who it is for

- **First users:** developers who already use coding agents on Linux and worry about files, keys or
  broken setups.
- **Possible buyers:** small teams that need shared agent rules and records. **There is no evidence
  of demand yet**; L3 tests it.
- **Not yet:** gaming-first users, servers, phones, ARM, or companies that need certification.

## 4. Safe agent work (the core)

### 4.1 How a task works

```text
Your desktop (trusted)                        Task VM (untrusted)
review app, approvals  <-- typed requests --  agent + tools + own screen
        |                                     project copy
task manager                                       |
change engine          <-- proposed files ---------+
key and network service <-- network requests ------+
```

1. You choose a project and a task. The screen shows the model, what it may access and whether data
   goes to the cloud.
2. The task manager makes a **consistent copy** of the project and starts a VM. Your home folder,
   desktop session, SSH agent, keyring and container socket are not shared with it.
3. The agent works on the copy. Its network access is limited to what the task allows.
4. The VM stops or pauses before review, so the result cannot change while you read it.
5. You apply all changes, some of them, or none. Conflicts stop the apply; nothing is overwritten.
6. Applied changes are recorded, so they can be undone.

### 4.2 Rules that must always hold

- [ ] **Everything from the VM is untrusted:** file names, links, diffs, logs, terminal escape codes
      and the agent's explanations. Text in files or web pages is data, never permission.
- [ ] **Never mount the real project read-write** in the VM. Never share a display, D-Bus, PipeWire,
      SSH agent, keyring or container socket from the host.
- [ ] **Apply safely:** stay inside the chosen folder, even if a path changes during the apply. Test
      symlinks, hard links, `..`, device files, setuid bits, extended attributes, case differences
      and very large output. Reject unsupported file types.
- [ ] **Warn about changes that can run code later:** Git hooks, build scripts, CI, editor tasks,
      shell files, services and package hooks. **A VM does not make an applied change safe to run.**
- [ ] **Survive a crash during apply.** Several files cannot be replaced in one atomic step, so use a
      journal and recover on restart to all-old, all-new or a clearly reported conflict.
- [ ] **Undo checks for newer edits first** and shows a conflict instead of overwriting them.
- [ ] **System changes are separate:** the agent proposes packages or settings. A small privileged
      helper accepts only known operations, never a shell command. Take a system snapshot first.
      Package scripts run as root, so a snapshot does not make an untrusted package safe.
- [ ] **Approvals come from the real request**, not the agent's description. They name the action,
      target and limits, work once, and expire. The task VM cannot draw over them, send them input or
      reach the approval service.
- [ ] **Some things cannot be undone:** sent mail, `git push`, payments, API calls and uploaded data.
      They are blocked or need approval first, and the screen says they cannot be undone.

### 4.3 Keys and network

- [ ] Keys stay outside the VM. A host service adds them only for an approved host, method and path.
      Redirects and DNS changes must not send a key elsewhere; responses must not return it.
- [ ] Deny by default. Block the host, local network, cloud metadata addresses and other tasks, over
      both IPv4 and IPv6. Cover DNS and QUIC too.
- [ ] Limit requests, data, time and cost. **An agent that cannot read a key can still misuse what it
      allows**, and any allowed site can be used to leak data.
- [ ] If the service has to open HTTPS traffic, use a separate certificate per task, trusted only in
      that VM. Say so, and document apps that do not work with it.
- [ ] Use short-lived, narrow keys where the provider offers them. Never put keys in logs.

### 4.4 Records and models

- [ ] The log is local, readable and exportable. It has a size limit, can be deleted and removes
      known secrets. It is written outside the VM. **It is evidence, not proof:** local admins can
      change it, and it cannot show everything that happened inside the VM.
- [ ] Support command-line agents and local models without tying the design to one company. Each
      adapter states what it sends, where, and which keys it needs. **Design: docs/AI.md.**
      - One config (`~/.config/iskra/ai.toml`), and keys only in `~/.config/iskra/keys/`.
      - Two wire formats: Anthropic, and OpenAI-compatible (OpenAI, Gemini, Mistral,
        OpenRouter, Groq, Ollama, LM Studio, llama.cpp, mistral.rs).
      - Coding CLIs (Claude Code, Codex, Gemini CLI, opencode, goose) all get the same
        `iskra-agent mcp` tools.
      - Keys reach an agent only in its environment, never its config. Tasks: SONNET-PLAN P3.
- [ ] Cloud use is off until the user sets it up. There are no accounts or telemetry by default.
      Showing the first request is not enough: also state what later tool results may send.

### 4.5 Reuse or write

| Job | Try first | Write in Rust only if needed |
|---|---|---|
| Task VMs | microsandbox (Rust, Apache-2.0): claims snapshots, forks and keys that never enter the VM; **beta [reported]** | Task manager and adapter |
| File changes | Sandlock (Rust, Apache-2.0): claims copy-on-write, dry run, commit and HTTP rules **[reported]**; `anoek/sandbox`: selective accept **[reported]**, licence **[verify]** | Conflict checks, journal, undo |
| Extra process limits | Landlock, seccomp, cgroups, or Sandlock **inside** the VM | Policy files |
| Agent screen | agent-workspace-linux (Rust, MIT) **inside** the VM; its README says it is **not a sandbox** **[fact]** | Viewer |
| Tool protocol | MCP Rust SDK; licence **[verify]** | Restricted tools |
| Review and approvals | nothing chosen | libcosmic app and typed service API |

Sandlock shares the host kernel. It is an extra layer, not a replacement for the task VM. If KVM is
missing, **say so and stop**; never fall back silently to weaker isolation.

## 5. Installer: only what this machine needs

### 5.1 What "only the needed drivers" means

The Arch kernel is one package whose drivers are mostly modules, usually loaded when matching hardware
appears. Unused modules take disk space but normally no memory. Compiling a kernel for each machine
would add slow updates and more ways to fail to boot, for little proven gain, so **we will not do it
by default**.

Arch has already split its firmware: `linux-firmware` is now a meta-package for 12 packages, such as
`linux-firmware-intel` (150 MiB installed), `-nvidia` (104), `-atheros` (55), `-mediatek` (36),
`-amdgpu` (29) and `-realtek` (8) **[fact, package database]**. The sound firmware `sof-firmware` is
separate (55 MiB). These are disk sizes, **not memory savings**.

### 5.2 Steps

1. [ ] **Detect** PCI and USB IDs, DMI model, CPU, GPUs, storage, network, sound, Bluetooth, cameras,
       fingerprint readers, NPU, TPM, firmware mode and Secure Boot. A report is shared only if the
       user agrees, with serial numbers and MAC addresses removed.
2. [ ] **Choose** packages from versioned rules. Start by evaluating CachyOS's `chwd` (Rust, GPL-3.0),
       which already has hardware profiles. Reuse it under its licence or write our own rules; do
       not copy its code into MIT code.
3. [ ] **Explain** every choice: "Wi-Fi: MediaTek → `linux-firmware-mediatek`". If a device is
       unknown, keep the full firmware set.
4. [ ] **Check** detected devices, what the modules ask for (`modinfo -F firmware`) and the kernel log.
       None is complete alone: devices can be unplugged, and firmware can load later.
5. [ ] **Install** the CPU's microcode, the graphics drivers and the chosen firmware. Keep Wi-Fi and
       Ethernet support for recovery.
6. [ ] **Boot images:** mkinitcpio `autodetect` for the normal image, plus a **fallback without
       autodetect**. Check that both fit on the boot partition. A fallback image cannot supply
       firmware that is not installed, so recovery media carries the full set.
7. [ ] **Re-check** on request, after hardware changes and before removing firmware. **Never remove
       firmware automatically.** Offer "Install all firmware" in Settings, and include an offline
       way to do it on the recovery media.

NVIDIA needs its own tests: supported GPU generations, matching kernel modules, hybrid graphics,
suspend and Secure Boot signing. Choose from a tested list, not from the vendor name alone.

### 5.3 Installing and recovering

- [ ] Evaluate extending `archinstall` before writing an installer. If we write a Rust interface,
      partitioning still uses well-tested system tools.
- [ ] Four main questions: language and keyboard, user, password, disk. Show the exact disk model,
      size and contents, and what will be erased. Never *guess* between disks.
      - **Quick install** (done 2026-12-09, in a window not yet tested: SONNET-PLAN T1.7) asks
        only for a name and a password.
      - It preselects a disk only when there is exactly one usable internal disk (or one usable
        disk at all).
      - It erases it, without encryption, and installs the recommended drivers. It shows what
        will be deleted and needs the same confirmation tick.
      - Advanced setup is the full flow (alongside Windows, LUKS2, every choice).
- [ ] LUKS2 encryption on by default, with a recovery key. TPM unlock is optional, after testing:
      unlocking without a PIN is convenient but weaker if the whole computer is stolen.
- [ ] Btrfs with separate system, home, log, cache and container subvolumes. Snapshots before
      updates, with a tested way to boot and restore one, including its matching kernel.
      **Snapshots on the same disk are not backups.**
- [ ] Task undo works separately from system snapshots. Restoring all of `/home` would lose newer work.
- [ ] Secure Boot: signed boot images (evaluate `sbctl` and `ukify`), signed modules, key enrolment
      and recovery. **Until then (decision D4 in SONNET-PLAN): INSTALL.md tells users to turn
      Secure Boot off; on the Vivobook it's F2 → Security.** Keep Microsoft's keys by default, because some device firmware needs them. Do not
      claim support until it has been tested on real machines.
- [ ] Offline install, recovery USB and diagnostics. Unattended install and dual boot come after the
      basic installer is reliable.

*Done when:* on every machine on the test list, network, graphics, sound, Bluetooth and suspend work
as well as with the full firmware set; both boot images start; swapping a Wi-Fi card or GPU has a
tested offline recovery path; and no test touches a disk that was not chosen.

## 6. Faster, with lower idle use

### 6.1 Measure first

Compare **stock Arch + COSMIC, Iskra Linux, Omarchy and CachyOS** on the **same machine**, with the
same screen, brightness and power profile. Record versions and settings.

| Measure | How | First target |
|---|---|---|
| Idle memory | 10 min after login, no apps: `MemTotal − MemAvailable`, PSS per process, zram use; 5 boots, median and range | 15% below our own stock Arch + COSMIC baseline |
| Idle CPU | 10 min average after things settle, plus wakeups | 25% fewer wakeups than that baseline, with no higher CPU use |
| Idle power | Battery or external meter, 30 min; say which | No worse than that baseline, then improve |
| Boot | From the bootloader to a usable desktop; firmware time separate; disk-password wait excluded | No slower than that baseline |
| Responsiveness | Input delay and frame times, idle and during a build | Better p95 during a build, no worse when idle |
| Work speed | Compile, container start, file work, speech and model tests | No drop beyond normal variation |
| Battery life and suspend | Fixed workload; 8 h suspend drain | No worse than that baseline |

The 15% and 25% targets are **starting guesses**, to be revised after the first baseline. **Free
memory alone is a bad score:** Linux uses spare memory to cache files. Never win by dropping caches,
disabling security, removing accessibility or stopping something the user needs. Memory numbers from
a VM do not prove anything about a laptop.

### 6.2 Changes to try, one at a time

| Change | Possible gain | Keep only if |
|---|---|---|
| Start services through sockets, D-Bus or timers; remove duplicates | Memory, CPU, wakeups | Features still start on time |
| Load AI, speech and indexing only on use; unload when idle | **Memory, often the largest saving** | First use stays fast enough; offer "keep ready" |
| Our panel waits for events instead of polling and draws only on changes | CPU, power | Verified in traces |
| zram with limits based on memory size | Copes better when memory is short | No stalls; hibernation also needs disk swap |
| systemd-oomd or another memory guard, plus limits per task | Fewer frozen desktops | It does not kill the desktop first |
| `power-profiles-daemon` by default | Power | No conflict with another power tool |
| Writeback, I/O scheduler and Btrfs settings | Less delay during heavy work | No lost data or durability |
| `linux` vs `linux-zen` vs a CachyOS kernel | Responsiveness | Clear gain on several machines, with updates on time |
| `sched_ext` (`scx-scheds` is in Arch) | Responsiveness during builds | Optional; its idle cost is measured, and falling back is tested |
| `x86-64-v3` packages | Some CPU-heavy work | A trusted repository keeps up, and older CPUs stay safe |

**Defaults:** the Arch `linux` kernel, with `linux-lts` for recovery, and Arch's normal x86_64
packages. **No global `mitigations=off`, no disabled `fsync`, and no unexplained `sysctl` list.** Do
not mix partial CachyOS or testing repositories into Arch: partial upgrades break systems.

`iskra-tune` (Rust) shows each active change, why it is there and how to undo it. It can run the
standard measurements again. It changes only known settings and needs approval for system changes.

## 7. Containers and development

- [ ] **Rootless Podman** with `crun`, `netavark` and `passt`; all are in Arch's official repositories
      **[fact]**. Arch does not package `youki` (Rust) officially, and no measurement we have shows
      it is better here. Test it, but do not choose it just because it is Rust.
- [ ] Start the Podman API only when a tool needs it. Containers the user keeps running stay running.
- [ ] Test Compose, Dev Containers, databases, port forwarding, file watching and GPU use. **Podman is
      not identical to Docker**; document the differences and offer Docker as an option.
- [ ] Access to a rootful Docker socket, or membership of the `docker` group, is effectively root
      access. Never give that access to agents. **A rootless socket is sensitive too:** it can reach
      your files. Agents that need containers get an engine **inside their task VM**.
- [ ] Use one tested storage setup. Native overlay on Btrfs is the first candidate; compare its speed
      and space with the alternatives. Keep container data out of system snapshots.
- [ ] Limit memory, processes and CPU per task. Show disk use and offer a cleanup that lists exactly
      what it will delete; never delete volumes automatically.
- [ ] Reuse read-only base images and prepared VM snapshots. Do not share writable caches between
      tasks: one task could poison another. **Resumed copies need new random state, keys, network
      identity and a correct clock.**
- [ ] GPU access is off in task VMs by default. **Sharing a GPU widens the attack surface**, so it
      needs its own design and review.
- [ ] Project environments use normal files such as `compose.yaml`, `devcontainer.json` and lockfiles.

| Measure | Target (not measured) |
|---|---|
| Cold container start, image already local | Within 10% of stock Arch Podman |
| Prepared task VM ready for commands | p95 under 2 s on the main test laptop |
| Idle containers, speech and agents | No model loaded and no agent VM running unless the user asked |

## 8. Voice for dictation and the assistant

### 8.1 Choice of engine

- **Start with Voxtype (Rust, MIT).** Its README lists nine engines, including Whisper, Parakeet and
  Cohere Transcribe; CPU, GPU and Intel NPU options; on-demand loading and unloading; and push-to-talk
  **[reported]**. It is not in Arch's official repositories. COSMIC is not on its desktop list, so
  typing and shortcuts need testing.
- **If Voxtype does not fit,** test `transcribe-rs` (Rust, MIT). Handy (Rust, MIT) is another
  reference.
- **Whisper is not automatically the fastest.** Voxtype claims Cohere runs at 9–11× realtime on its
  own test CPU, with a 1.5 GB model **[reported]**. We have not tested that. It may not suit small
  machines, Polish or short commands.
- **Rust alone will not make speech recognition fast.** Most of the work happens in the model's
  maths code, often C++ or GPU code (whisper.cpp is C++). Speed depends on the model, quantisation,
  CPU instructions, GPU or NPU, and loading. We write Rust for recording, control, privacy and the
  interface; **we will not rewrite Whisper**.
- The GitHub repository of `whisper-rs` is archived **[fact]**. Find out where it is maintained now,
  and which version Voxtype uses, before depending on it **[verify]**.
- Check the licence of **each model** separately from its code. Download models with checksums.

### 8.2 How it works

```text
hold key -> PipeWire mic -> detect speech -> local engine -> text preview
                                                           |-> type into the focused app
                                                           `-> assistant: edit -> Send
```

- [ ] **Push-to-talk by default:** the microphone is open only while recording, with a clear sign on
      screen. No wake word in version 1: it needs an always-open microphone and costs idle power.
- [ ] **Local by default.** A remote service needs separate consent and shows where audio is sent.
      Audio is not saved by default and stays out of logs and crash reports where possible. Text
      history is optional.
- [ ] **Speech is never approval.** Spoken requests appear as text the user can edit before sending,
      then follow the same task rules. Background audio must not be able to approve an action.
- [ ] Use the desktop's approved shortcut and text-input methods. Avoid the `input` group: it lets
      every program run by that user read the keyboard. Copy to the clipboard if direct typing fails.
      Never type into a password field when the system can identify one; document when it cannot.
- [ ] Check that text goes to the same window where dictation began. If focus changed, ask first.
- [ ] Load on first use, unload after an adjustable delay and cancel at any time. Limit CPU use so
      that the desktop stays smooth. Speech and a local model must share the memory budget.
- [ ] Offer fast, balanced and accurate options, chosen after a short test on the user's machine.
      Never choose by GPU name alone. Always keep a tested CPU option.
- [ ] Support custom words, punctuation and automatic or fixed language. Test **Polish, English and
      switching between them**, with developer words and names. English-only models cannot be the
      only option.
- [ ] Reading answers aloud is a separate, later option. Dictation works without any AI assistant.

### 8.3 Measurements

Use a versioned set of clips with consent and a suitable licence: Polish, English, mixed speech,
accents, noise and developer commands. Report **word error rate, command and name errors, delay from
key release to text (p50/p95), cold start, peak memory, energy per audio minute** and failures. Keep
the test clips separate from the ones used for tuning. Compare at least Whisper, Parakeet and Cohere
where language, licence and hardware support allow.

First targets on the main test laptop, **not measured**: a 5-second phrase appears within 1 s of
release when the model is loaded (p95); 0% average CPU, to one decimal place, over 10 idle minutes;
no model in memory after unloading; and no audio sent over the network in local mode.

## 9. Local AI models

- [ ] Local models are optional and never downloaded without asking. Show download size, disk,
      memory, licence and expected speed first.
- [ ] Compare Ollama (in Arch's official repositories **[fact]**) with llama.cpp (not there **[fact]**).
      Use one supported API, not two background services. Start on demand, unload when idle, and
      stay reachable only from this computer. Local web pages and apps must not be able to use it
      without permission.
- [ ] Choose by available memory, not just total memory, leaving room for the desktop, a browser,
      containers and speech. Show "too slow" or "will not fit" instead of filling swap.
- [ ] Test AMD, Intel and NVIDIA GPUs separately, and install only the runtime the user chooses. NPU
      support is listed per model, engine and device; **finding an NPU does not mean it can be used**.
- [ ] Put the model service in its own sandbox, with no network after download and only the models
      and devices it needs. Treat model files as untrusted input; prefer formats that cannot run code.
- [ ] Local models follow the same permissions and review rules. **Local does not mean safe.**

## 10. Desktop and daily use

- **Base:** COSMIC, which is in Arch's official repositories **[fact]**. It stays installed as a
  fallback session. niri is an alternative, not a second supported desktop in version 1.
- **Iskra look:** done: `iskra-desktop` (taskbar, Hub, top bar) runs on cosmic-comp, in DESIGN.md's
  "ember on graphite". Check every asset's licence, and do not copy another product's branding.
- [ ] Every main task works by mouse **and** keyboard. Optional tiling, HiDPI, mixed-DPI and several
      screens; reduced motion and strong contrast.
- [ ] Accessibility is a release requirement: Orca, magnifier, keyboard-only use, large text,
      install and login. Fix problems upstream where possible. Review and approvals must work with
      a screen reader.
- [ ] One searchable menu for apps, files, settings, agent tasks, power and help.
- [ ] Global menu later: **toolkits differ, so not every app can support it.** Hide an app's own menu
      only after confirming that its global menu works.
- [ ] Encrypted backups to a disk or server, with a **tested restore**, before the first stable
      release. Evaluate restic rather than writing a backup format. Export settings without keys.
- [ ] Offline help, clear errors and a diagnostics file the user can read and edit before sharing.
- [ ] Flatpak is optional. Show app permissions; do not claim that every Flatpak is strongly isolated.

Themes, artist programmes, app bundles, games and Windows VMs are not core work. Use existing
packages until users show they need more.

## 11. Packages, updates and security

Arch does not officially package Voxtype, microsandbox, chwd, youki or llama.cpp **[fact]**, and we
found no official package named `whisper.cpp`. **So we need our own signed repository before
shipping an image that includes any of them.**

- [ ] Keep it small. Pin sources and checksums, review every PKGBUILD, build in clean environments,
      scan dependencies, publish an SBOM and sign packages and the database. Aim for reproducible
      builds. Test upgrades, not just new installs. Installed systems do not pull from the AUR
      automatically.
- [ ] The signing key stays offline or in hardware, **never in Git, CI logs or agent VMs**. Write and
      rehearse key rotation and recovery. A build server must not be able to sign a release alone.
- [ ] Use complete, dated package sets that were tested together, never partial upgrades. A test ring
      gets them first. **Security fixes need a fast path:** holding back Arch packages can leave users
      exposed, so publish how long fixes take. If we cannot keep up, use Arch's repositories directly.
- [ ] Updates show what changes, check disk space and power, take a snapshot, check the next boot and
      keep a working kernel. Warn before restoring when database formats or user data may have
      moved on.
- [ ] Set a firewall default that works with containers and IPv6; SSH is off by default. **No
      permanent passwordless sudo for agents.**
- [ ] Publish the threat model, security contact, supported versions, known limits and incident
      steps. Get an **outside human review** of the privileged helper, Apply, approvals and key
      service before calling them secure.
- [ ] Fuzz parsers and test attacks, file races, crashes and upgrades. **Agents must not be the only
      reviewers of agent-written security code.**

**Threat model, version 1:** the agent, downloaded code and everything inside its VM may be hostile.
We trust the host kernel, KVM, VM software, desktop, firmware and signed host packages. A bug in any
of them may break the protection. We do not protect against malware already on the host, a malicious
admin, changes the user applies and runs, or data deliberately sent to a cloud model.

## 12. Repository layout

```text
apps/         Iskra's Rust programs, each a crate with its own lockfile (desktop, agent, apps)
linux/        the image: build-image.sh (arm64), x86_64/, build-live.sh, files/ added to the image,
              patches/, rollback/, hangover/
tools/        cosmic-theme (writes the COSMIC theme from DESIGN.md), wallpaper/
docs/         this plan and the other docs; docs/media for screenshots
.claude/skills/  how to build and review an Iskra app (DESIGN.md as steps)
```

- No Rust workspace at the repository root: each app keeps its own lockfile.
- Our own code stays MIT. Keep reused code's licence and notices. Check the licences of combined
  programs, firmware, models, fonts and icons before release.
- Never commit keys, private customer data, hardware serial numbers, server details or built images.

## 13. Order of work

Every requested feature is listed, but the order protects the core idea. A phase starts only when the
previous exit test passes, except for small research tasks that do not delay it.

| Phase | Work | Done when |
|---|---|---|
| **L0 Base** | Isolated Arch + COSMIC development VM; repeatable setup; first VM baseline | It can be rebuilt from the repository; network isolation is checked over IPv4 and IPv6; a snapshot restore works |
| **L1 Reuse test** | Test microsandbox, Sandlock and `anoek/sandbox` for 4.2 and 4.3; check licences | A written choice for each part, with the tests that failed. **If an existing project already does the whole job well, contribute to it or build on it** |
| **L2 Core demo** | Copy → task VM → Review → partial Apply → Undo; command line and simple Review app; one agent | Destructive test leaves real files untouched; undo works; newer edits cause a conflict; killing it mid-apply recovers; hostile links cannot escape. Labelled **experimental**, with test data and no real keys |
| **L3 Demand test** | Package for existing Arch systems, 60-second demo, public repository, 10 user conversations | **Continue only if, within 30 days, 5 outside people use it weekly and 2 teams agree to a paid pilot.** Otherwise stop or change direction. Opt-in feedback only, no hidden tracking |
| **L4 Safety** | Key service, network rules, approvals, system-change helper, log, outside review | All 4.2 and 4.3 tests pass; no open critical or high findings; limits published |
| **L5 Voice and AI** | Voxtype test, Polish and English measurements, assistant hook, optional local model | 8.3 results published and its targets met or openly revised; cloud use is off until chosen; speech cannot approve actions |
| **L6 Fast and light** | Real-hardware baselines, on-demand services, containers, kernel tests, `iskra-tune` | Section 6 and 7 results published, including failures; every kept change helps and can be undone |
| **L7 Desktop** | Iskra look and port, daily tools, accessibility, backup and restore | 5 people finish a sample project without help; keyboard and screen-reader tests pass; a restore works |
| **L8a Vivobook preview** | SONNET-PLAN P1 + P2: x86_64 btrfs image and live medium, end-to-end install in QEMU x86_64, laptop essentials | The Vivobook installs from USB onto an external disk and passes docs/LAPTOP-CHECKLIST.md; Secure Boot off is documented |
| **L8 Installer preview** | Signed repository, hardware detection, minimal firmware, encryption, snapshots, recovery USB | 5.3 passes on at least 5 different real machines, including Intel, AMD and NVIDIA graphics; updates and rollback pass |
| **L9 Stable** | Secure Boot, update rings, security process, support policy | 30 days of updates on every test machine, with every boot or data-loss bug fixed and retested; the Secure Boot tests pass, or the release clearly says it is unsupported; a second maintainer can release |

Until L4 passes, use only throwaway projects and low-value test keys. After L4, users must still
follow the published limits.

**A browser-accessible VM is good for L0–L2 demos, not for everything.** A simple VNC view has no
microphone, and a VM cannot prove gains from choosing drivers, battery life, suspend, Secure Boot on
real firmware, or GPU and NPU speed. Voice can be tested there with recorded clips. The first real
machine is the ASUS Vivobook Pro 15 OLED M3500QC (Ryzen 9 5900HX, RTX 3050). **Test from an external
disk first.** It has no Intel graphics, so L8 needs more machines.

### First tasks

1. [ ] Approve this plan and the demand-test thresholds.
2. [ ] Build L0, with network isolation in place **before** any agent runs.
3. [ ] Write the threat model and the hostile-file tests before the Apply code.
4. [ ] Run microsandbox with fake keys and test every way they might leak.
5. [ ] Compare Sandlock and `anoek/sandbox` with the Review, conflict and Undo rules.
6. [ ] Choose what to reuse, then build the smallest L2 demo.
7. [ ] Record a demo with real output, and publish what does not work yet.
8. [ ] In parallel, only if it delays nothing: measure stock Arch + COSMIC on the laptop, and test
       Voxtype with Polish and English recordings.

## 14. Sponsors and money

**Sponsors are possible. They are not a dependable income, and most will want to see something useful
first.**

| Route | What we know | When |
|---|---|---|
| GitHub Sponsors | The maintainer's country is supported; no GitHub fee on personal-account sponsorships and up to 6% from organisations **[fact]** | After the L2 demo |
| Open Source Europe (Open Collective) | No minimum budget or users; 8% plus payment fees for online gifts, 10% for bank transfers and grants. The project must be charitable and non-profit; commercial activity cannot be its main income. Hosting in the maintainer's country still needs confirmation **[fact/verify]** | If we choose a community project |
| Hardware companies | Framework lent support to CachyOS with a laptop and **$250 a month**, about 10% of its monthly donations at the time, and later **$850 a month** **[reported by CachyOS]**. Framework takes nominations but promises nothing **[fact]** | After we have hardware results and users |
| AI and cloud companies | Omarchy received tokens as well as cash pledges **[reported]**. Tokens lower costs but are not income | After L2, with a small, specific request |
| Companies using the agent tool | Paid pilots, support, shared rules or fleet logs; no demand shown yet | L3 |
| Omacom | Sponsors projects it chooses; no open application found | Only if we build something useful to both projects |
| NLnet | Generative AI may not write funded code, design or docs, **or the proposal**. Restack excludes AI projects under 1M users **[fact]** | Not this project |
| Sovereign Tech Fund | Does not fund prototypes; not seeking user-facing apps **[fact]** | Not now |
| Prototype Fund, Alpha-Omega | Terms not confirmed on their own sites **[verify]** | Do not plan around them |

### 14.1 Monetization, in order

1. **Pay-what-you-want download** on the website (iskralinux.org, once the user buys it):
   - suggested $10, $20 or $30, and an always-visible $0 "just download" option;
   - a hosted checkout (Lemon Squeezy or Paddle, merchant of record, so VAT is handled);
   - GitHub Sponsors and a "Support Iskra" link in Settings › About.

   Tasks: SONNET-PLAN P8.
2. **Iskra AI Plus:**
   - an optional subscription (about $8–12 a month) so the built-in AI works without the user's
     own key;
   - one more provider in docs/AI.md, never required; your own key and local models stay free;
   - no ads and no tracking;
   - with "European AI only" on, it routes only to EU upstreams from an EU-hosted service.

   Tasks: SONNET-PLAN P9, after the multi-provider work (P3).
3. **A possible Pro edition later** (team rules, fleet logs, support), only if L3 shows demand.
   The rules below still hold: safe Apply, Undo and key protection stay free.

Accounts, domains, billing, hosting and publishing are always the maintainer's own steps, never an
agent's.

**Choose the structure before taking money.** Shared non-profit hosting may not fit if paid team
features are meant to become the main income. Either run a community project with donations, or a
business that also funds the open-source work. If both exist, keep their money, ownership and
decisions clearly separate. Get local tax and legal advice first: a sponsorship with promised
advertising or work may not be treated as a gift.

**What to show sponsors:** the L2 demo, security tests, honest measurements, weekly users, releases
and a public budget, with one specific request such as "two test laptops" or "six months of build
servers".

**Rules:** publish sponsors, amounts and conflicts of interest. Sponsors cannot buy rankings, hidden
defaults, data collection or security exceptions. A default model or service is chosen on published
criteria, and any sponsorship by its provider is shown beside it. Do not promise features for
donations. Keep safe Apply, Undo and key protection in the free version; paid features can cover team
management and support. Disclose AI-written code in the README and in funding applications, and check
each funder's AI rules first. **Where AI writing is banned, AI does not help with the application.**

**Build the budget from real quotes:** build servers, downloads and mirrors, test machines, security
review, accessibility testing, tokens, legal and tax advice, and paid maintenance. Do not commit to
recurring costs based on pledges that have not been paid.

## 15. Main risks

| Risk | Response |
|---|---|
| Others add safe agent tasks first | Reuse and contribute; ship L2 early; compete on quality, not on being first |
| People like the demo but do not use it | Stop or change direction at L3, before the installer |
| A security promise fails | VM isolation, small trusted parts, attack tests, outside review, published limits |
| microsandbox is beta and changes | Pin the version, use a small adapter, test upgrades, check alternatives such as libkrun |
| Apply or Undo loses work | Never overwrite newer edits; journal, crash tests, backups |
| Too little firmware breaks hardware | Keep the full set when unsure; offline recovery; never remove it automatically |
| Arch changes faster than we can test | Small repository, complete tested sets, fast security path; stop holding packages back if needed |
| Tuning helps one machine and hurts another | Same-machine comparisons, several machines, reversible changes, stock defaults |
| Speech is poor in Polish or too heavy | Choose by test results; CPU option; keep voice optional |
| One maintainer | Automate releases, write down key recovery, and find a second maintainer before L9 |
| Names or assets cause legal trouble | Check trademarks and licences before public branding |

## 16. Sources

Read or queried 2026-12-01 unless marked otherwise. Recheck them before quoting them publicly.

- **Omarchy:** [home](https://omarchy.org/), [4.5](https://omarchy.org/news/2026/11/omarchy-4-5/),
  [releases, partly read](https://github.com/omacom/omarchy/releases),
  [AI](https://omarchy.org/manual/ai/),
  [dictation](https://omarchy.org/manual/text-extraction-dictation/),
  [security](https://omarchy.org/manual/security/),
  [snapshots](https://omarchy.org/manual/system-snapshots/),
  [getting started](https://omarchy.org/manual/getting-started/),
  [navigation](https://omarchy.org/manual/navigation/),
  [development tools](https://omarchy.org/manual/development-tools/),
  [updates](https://omarchy.org/manual/updates/),
  [dual boot](https://omarchy.org/manual/dual-boot-install/),
  [unattended installs](https://omarchy.org/manual/unattended-installs/),
  [foundation](https://omarchy.org/foundation/), [sponsorships](https://omarchy.org/sponsorships/).
  Token pledges: [The Register](https://www.theregister.com/software/2026/09/17/omarchy-gains-185m-in-backing-fresh-converts-and-fierce-critics/5296780).
- **Other systems:** [Ubuntu](https://www.opensourceforu.com/2026/06/ubuntu-26-04-introduces-open-source-infrastructure-for-ai-agents/)
  and [openKylin](https://www.opensourceforu.com/2026/09/openkylin-3-0-opens-linux-os-to-ai-agents/)
  (both news articles, partly read through summaries).
- **Agent parts:** [microsandbox](https://github.com/superradcompany/microsandbox) and
  [Sandlock](https://github.com/multikernel/sandlock) (README excerpts),
  [agent-workspace-linux](https://github.com/agent-sh/agent-workspace-linux),
  [anoek/sandbox](https://github.com/anoek/sandbox/wiki) (search result only),
  [MCP Rust SDK](https://github.com/modelcontextprotocol/rust-sdk) (repository details only).
- **Voice:** [Voxtype](https://github.com/peteonrails/voxtype) (part of the README). Repository details
  only: [transcribe-rs](https://github.com/cjpais/transcribe-rs), [Handy](https://github.com/cjpais/Handy),
  [whisper-rs](https://github.com/tazz4843/whisper-rs),
  [whisper.cpp](https://github.com/ggml-org/whisper.cpp).
- **System:** [Arch package database](https://archlinux.org/packages/) (names, versions and sizes);
  [chwd](https://github.com/CachyOS/chwd) and [its guide](https://wiki.cachyos.org/features/chwd/chwd/)
  (repository details and search results only). Repository details only:
  [archinstall](https://github.com/archlinux/archinstall), [scx](https://github.com/sched-ext/scx),
  [youki](https://github.com/youki-dev/youki), [llama.cpp](https://github.com/ggml-org/llama.cpp).
- **Money:** [GitHub Sponsors](https://docs.github.com/en/sponsors/getting-started-with-github-sponsors/about-github-sponsors),
  [Open Source Europe](https://opencollective.com/europe),
  [its eligibility rules](https://www.opensourceeurope.org/docs/getting-started/how-to-apply/eligibility/)
  and [terms](https://www.opensourceeurope.org/term-conditions/),
  [Framework sponsorships](https://frame.work/de/en/blog/framework-sponsorships),
  CachyOS [2025](https://discuss.cachyos.org/t/framework-sponsorship-for-cachyos/19376) and
  [2026](https://discuss.cachyos.org/t/announcement-framework-is-tripling-its-support-for-cachyos/37042),
  [NLnet AI policy](https://nlnet.nl/foundation/policies/generativeAI/2.0/),
  [Restack](https://nlnet.nl/restack/),
  [Sovereign Tech Fund](https://www.sovereign.tech/programs/fund).

Statements without a source label are design decisions, requirements or general engineering
knowledge. Test them in the matching phase before presenting them as results.
