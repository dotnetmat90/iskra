# End-to-end tests (proposal)

Goal: every change can be checked by booting the real image in QEMU and driving it like a person
does: boot, log in, open apps, use the command bar, run a VM, ask the agent, with results that are
reliable enough to block a merge.

What exists today: `./iskra test` (boots headless, passes when `login:` appears on serial),
`tools/shots.py` (keystrokes and screenshots through QEMU's text monitor) and `tools/desk.py`
(QMP: keys, pointer, screenshots; steps given as arguments or appended to `OUTDIR/steps.txt` while
the VM runs; `DESK_REL=1` for a relative USB/PS2 mouse, `DESK_NOSNAP=1` to keep the disk's writes
so files can be read afterwards with `redoxfs`). Found with it on x86 q35 (2026-11-28): QEMU's
`usb-tablet` never moves Redox's pointer; `usb-mouse` works, but xhcid sometimes doesn't start its
driver or the guest hangs while it starts (xhcid "Lost event TRB" warnings); the PS/2 mouse doesn't
move it and Super doesn't arrive from the PS/2 keyboard. What hurt with them:
fixed sleeps instead of waiting for a condition, screenshots that miss short moments, the shared
serial/monitor console getting out of step (monitor commands typed into the login prompt), relative
mouse moves that land in the wrong place, and test VMs left running.

## Design

```
host (Linux, KVM if available)                          guest (Iskra test image)
┌───────────────────────────────┐   QMP (JSON socket)   ┌──────────────────────────────┐
│ iskra-e2e (Rust)              │ ───────────────────▶  │ QEMU: screen, keys, tablet   │
│  scenarios · waits · asserts  │   serial 0 (log)      │                              │
│  image diff · report          │ ◀───────────────────  │ boot log, kernel messages    │
│  mock AI server (HTTP)        │   virtio-serial port  │ iskra-testd: windows, procs, │
│                               │ ◀──────────────────▶  │ files, run cmd, logs (JSON)  │
└───────────────────────────────┘                       └──────────────────────────────┘
```

1. **Drive QEMU through QMP**, its JSON control socket, instead of the text monitor:
   `screendump`, `input-send-event` for keys and an **absolute pointer** (`usb-tablet`), so a click at
   (640, 764) lands exactly there. Nothing shares the serial console any more.
2. **`iskra-testd` in the guest** (Rust, only in the test image `config/iskra-test.toml`): answers JSON
   requests on a virtio-serial port: list windows (title, position, focused; needs the same Orbital
   window-list patch as the panel), list processes, read or write a file, run a command, return its
   logs. Tests check state directly instead of guessing from pixels.
3. **Wait for conditions, never sleep:** `wait_serial("login:")`, `wait_window("Terminal")`,
   `wait_screen_stable()`, all with timeouts and a clear failure message.
4. **Screenshots compared with approved images** where the look matters: a perceptual difference
   with a threshold, masks for parts that change (clock, spark), and a diff image when it fails.
   `./iskra e2e --update` approves new images after a design change.
5. **Deterministic runs:** fixed clock (`-rtc base=2026-11-28T18:40`), fixed resolution (1280×800),
   animations off (`/etc/iskra/greeter.toml`: `spark = "still"`), fixed wallpaper, snapshot disk
   (`-snapshot`), a fresh VM per scenario.
6. **Clean up always:** each scenario runs QEMU in its own process group, killed on success,
   failure, timeout or Ctrl+C.
7. **Report:** one HTML page per run with each step, its screenshot, serial log, testd answers and
   diffs; kept as a CI artifact.

## Writing a test

Scenarios are plain Rust tests using a small API, so they compile-check and need no new language:

```rust
#[e2e(image = "iskra-test")]
fn terminal_opens_from_panel(vm: &mut Vm) -> Result {
    vm.boot_to_desktop()?;                       // wait for greeter, log in, wait for panel
    vm.click(vm.panel_tile("Terminal")?)?;        // position from testd's window list
    vm.wait_window("Terminal", secs(60))?;        // fails here if launching is broken
    vm.type_text("echo ok\n")?;
    vm.wait_screen_text_region("Terminal", "ok")?; // or check via testd's command log
    vm.expect_screen("terminal-open", &[mask::CLOCK])
}
```

## First suites

| Suite | Checks | Runs |
|---|---|---|
| **smoke** | each image boots to its marker: `iskra`, `iskra-hv`, `iskra-arm64` | every push |
| **desktop** | boot splash frame, wrong password shows the error, right password shows the panel, every pinned app opens a window (would have caught "Terminal does nothing"), Super+Space opens the command bar and finds apps, log out returns to the login screen | every push |
| **hypervisor** | `iskra-vmm-hello`, `-timer`, `-long`, `-linux` reach their serial markers; Linux shell answers `uname -a`; passthrough with `-device amd-iommu` | every push (QEMU's SVM emulation, `-cpu EPYC`) |
| **agent** | against a mock AI server on the host (fixed answers): command bar answer streams, permission card blocks a file change until allowed, usage is recorded; **sandbox:** a tool call that tries to read `~/.ssh/id_rsa` gets “no such file” | every push once the agent exists |
| **visual** | approved screenshots of login, desktop, command bar, Files, Settings | every push; failures need `--update` or a fix |
| **performance** | boot time to login, panel idle CPU near 0, memory after login; warn on 10% regressions | nightly |
| **hardware** | nested KVM on Proxmox and real AMD hardware for the hypervisor | before releases |

## Where it runs

- **Both architectures:** every suite runs on x86_64 and ARM64 (aarch64); a change passes only when
  both do. An `installer` suite installs to a blank virtual disk, reboots and logs in, on both.
- **Developer machine:** `./iskra e2e [suite|test]`. On Apple silicon x86 runs emulated (slow but
  works); `ISKRA_ARCH=aarch64` once the ARM image boots.
- **CI:** GitHub Actions Linux runners have KVM, which makes x86 boots fast: smoke, desktop,
  hypervisor and visual on every push; performance nightly.
- **Proxmox** as a self-hosted runner for nested-KVM hypervisor tests.

## Plan

1. `tools/e2e` crate: QMP client, process-group handling, waits, screenshots, report (replaces
   `shots.py`). Port `./iskra test` onto it.
2. Smoke and desktop suites; CI workflow.
3. `iskra-testd` and the Orbital window-list patch (shared with the panel work).
4. Approved screenshots and masks; hypervisor suite.
5. Mock AI server and agent suite when the agent lands; performance suite.
