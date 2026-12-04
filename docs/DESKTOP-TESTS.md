# Iskra Linux: automated desktop tests

`apps/iskra-desktop-test` boots a UTM VM, drives the real desktop through `iskra-agent` (the same
API the panel's AI and other agents use) and reports what broke. It is Rust, runs on the Mac, and
needs nothing installed in the image beyond sshd in the test VM.

## Run

    cd apps/iskra-desktop-test
    cargo run --release -- run suite/*.toml

This starts the VM **"Iskra Linux Test"** with `utmctl start --disposable` (every run begins from
the same disk; nothing it does is kept), waits for the desktop, runs every test, prints a pass/fail
summary and stops the VM. Exit status 0 means everything passed.

| Option | |
|---|---|
| `--only TEXT` | only tests whose name contains TEXT |
| `--keep` | leave the VM running afterwards (a VM that was already running is never stopped) |
| `--persistent` | boot without `--disposable`, keeping changes |
| `--update-golden` | record every screenshot as the new golden image |
| `--ai` | run the `ai` steps (needs `ANTHROPIC_API_KEY` in the environment; never put it in the repo) |
| `--vm NAME` | another VM |

`iskra-desktop-test sh 'command'` runs a command in the running test VM, which helps when writing
tests (`… sh 'iskra-agent list_windows'`).

For each failed test, `target/results/<run>/<test>/` has `screen.png` (the screen when it failed),
`<name>.actual.png` and `<name>.diff.png` for a failed screenshot (red: differing pixels, blue:
masked), `ai.png` for a failed AI check, `iskra-session.log` (the guest's
`~/.local/state/iskra-session.log`) and `steps.log` (each step, its time, the error).

## The test VM

Its own VM, so tests never disturb the one in daily use. Once:

1. Stop "Iskra Linux" and run `iskra-desktop-test setup` (it clones it as "Iskra Linux Test" with
   `utmctl clone`, a new UUID and name), or import a freshly built disk (docs/LINUX-DESKTOP.md,
   "Build") as a VM of that name.
2. `setup` then boots it, and through UTM's guest agent (qemu-guest-agent runs in the image) as
   root installs `openssh`, authorises the runner's key (`~/.local/share/iskra-desktop-test/`,
   made on first use, outside the repository) and enables sshd. Only this VM has sshd.

If `utmctl exec` does not reach the guest, authorise the key from the serial console instead (as
`iskra`: append `~/.local/share/iskra-desktop-test/id_ed25519.pub` to `~/.ssh/authorized_keys`);
sshd is enabled in the image. A VM that is already running is used as it is and never stopped, so
`run --vm "Iskra Linux"` tests the everyday VM; it closes its windows, sets the clipboard and logs
the session out and back in.

To test a new image, replace the test VM's disk (or delete the VM and clone again) and run `setup`.

**Why SSH**, not a guest-side agent: sshd is a stock package, one multiplexed connection makes
each step cheap, and OpenSSH forwards iskra-agent's Unix socket to the Mac, so the runner speaks
the agent's own JSON lines with no extra code in the guest. UTM's guest agent (`utmctl exec`) is
used only to bootstrap: it runs as root and loses the output of commands that take more than a
moment.

## Writing tests

A test file is TOML: optional named `[masks]`, then `[[test]]` tables with a `name` and `steps`.
Before each test the runner closes every window and presses Escape. Steps:

| Step | |
|---|---|
| `launch Text Editor` / `launch command=cosmic-files` | start an app (by name from `list_apps`, or a command) |
| `press super+Return` | a key or combination (`super` alone is a tap; keysym names such as `Print`, `XF86AudioRaiseVolume` work) |
| `type "zażółć"` | type text, any language |
| `clipboard_set "text"` | put text on the clipboard |
| `click X Y [button=right] [count=2]`, `move X Y` | the pointer, in screen pixels |
| `window ACTION FILTER` | `window minimize app_id~=files` (activate, minimize, restore, close, maximize, fullscreen, …) |
| `wait window FILTER [timeout=5s]` | until a matching window exists (default 5 s) |
| `wait no window FILTER` | until none does |
| `wait sh COMMAND`, `wait clipboard == "x"`, `wait agent` | until the command succeeds / the clipboard is x / the agent answers |
| `assert …` | the same as `wait`, checked once |
| `sh COMMAND`, `root COMMAND` | run in the guest as `iskra` / as root; must exit 0; output is shown under the test |
| `agent TOOL k=v …` | any iskra-agent tool, e.g. `agent volume set=40` |
| `screenshot NAME [region=x,y,w,h] [mask=x,y,w,h\|name …] [tolerance=0.5%]` | compare with `golden/NAME.png` |
| `ai "Is a terminal window open?"` | ask Claude (`claude-opus-5-5`) about a screenshot; opt-in with `--ai` |
| `sleep 500ms` | |

Window filters: `app_id=X` (exact), `app_id~=x` (contains, any case), `title!=X`, `active`,
`minimized=true`, all of them together. Shell commands (`sh`, `root`, `wait sh`, `assert sh`) are
passed exactly as written; only a final `timeout=…` word belongs to the runner.

**Golden images.** A screenshot step with no golden image records one and passes (the run says
so): look at it, and commit it if it is right. A pixel differs when a colour channel is off by more
than 32; the step fails when more than `tolerance` of the unmasked pixels differ. Masks are relative
to the region; give the clock and anything else that changes between runs a mask. After an
intended change in the look, run with `--update-golden` and review the new images.

**AI steps** are for what pixels cannot judge ("Is the text in the editor readable, not clipped?").
They are skipped (and say so) without `--ai` and an API key, so the suite passes offline.

## The first suite (`suite/basics.toml`)

login reaches the desktop · the panel is visible · Super tap opens the start menu, typing an app's
name and Enter starts it · Super+Return opens the terminal, Super+Q closes it · minimize and restore
through the dock · clipboard round trip with Polish text · the screenshot key saves to ~/Pictures ·
volume keys change the volume · memory after login < 600 MB · log out returns to greetd (then back in: greetd runs `initial_session`
once a boot, remembered in `/run/greetd.run`, so the test removes it and restarts greetd).
