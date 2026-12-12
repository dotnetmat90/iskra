# Iskra Run: Windows apps with one click

`apps/iskra-run` (Rust, libcosmic): double-click an `.exe` or `.msi` and it asks, then installs or
runs it with Wine. Each app gets its own Wine folder and its own launcher entries with the icon
from its `.exe`. Wine is an exception to "our code is Rust", like Chromium. Everything around it is ours.

## What the user sees

1. **Double-click `setup.exe`.** "Run a Windows program?" opens and shows the file name, where it
   was downloaded from (Chromium's `user.xdg.origin.url` tag) or else its folder, the size, the
   SHA-256 and the publisher the file claims.
   - Below that: the name, installer or portable, "Add to launcher" (portable apps), and "Polish language".
   - Nothing runs until the user clicks **Install** or **Run**. That click is the only thing that
     approves a file: its SHA-256 goes into `~/.local/share/iskra-run/approved`.
2. **The installer runs in its own prefix**, `~/.local/share/iskra-run/<app>/prefix`. Afterwards
   Iskra Run reads the `.lnk` shortcuts the installer made (Start Menu and Desktop; uninstallers
   are skipped). Each one becomes `~/.local/share/applications/iskra-run-<app>-<n>.desktop`, with
   a PNG icon taken from the `.exe` (pelite).
3. **The window** (`iskra-run` with no arguments) lists the apps. For each one: **Run**, **Log**
   (the installer's log and the last run's), **Set up** (Windows version, DPI, Polish, in the
   launcher) and **Uninstall** (stops Wine, then deletes the prefix and the entries).

## Under the hood

- **Template prefix.** The first install runs `wineboot` once into `~/.local/share/iskra-run/template`.
  Wine's own DLL copies are then replaced with symlinks to `/usr/lib/wine/*-windows`, as Proton
  does: 981 MB becomes 36 MB.
  - Every app after that gets a `cp -a` of the template (under 1 s) plus one `regedit` import of its settings.
  - The template is rebuilt when `wine --version` changes.
- **Settings.** Windows version goes in `HKCU\Software\Wine\Version`, where `winecfg -v` puts it.
  DPI goes in `LogPixels`, plus ClearType font smoothing. Polish sets `LANG`/`LC_ALL=pl_PL.UTF-8`.
- **Wine settings.** `WINEDLLOVERRIDES=winemenubuilder.exe=d` stops Wine's own menu entries.
  `mscoree=;mshtml=` are added when wine-mono or wine-gecko is missing, so no hidden "install
  Mono?" dialog hangs an install.
- **Graphics.** Wine draws with its Wayland driver on cosmic-comp, so no Xwayland is needed.
  DXVK and vkd3d are not set up: the VMs have no GPU (lavapipe only).

## CLI (for agents): JSON, `{"ok": …}` or `{"error": …}`

```
iskra-run list | inspect <file> | run <app> [entry] | logs <app> | uninstall <app>
iskra-run install <file> [--name N] [--portable] [--silent]
iskra-run settings <app> winver=win10 dpi=120 polish=true
iskra-run launcher <app> on|off
```

`install` on a file the user hasn't approved opens the same confirm window and waits. It returns
what the user installed, or `"the user did not install it"`. An agent can't skip the click.
`--silent` only adds the installer's quiet switches (NSIS `/S`, Inno, InstallShield, `msiexec /qn`).

## Measured (Iskra Linux VM in UTM on Apple silicon, 2026-12-04)

ARM: Hangover 11.16 (Wine with FEX for x86_64 and box64 for 32-bit), `linux/hangover/PKGBUILD`.

| | |
|---|---|
| Hangover package | 104 MB download, ~1.0 GB installed (2.4 GB before stripping debug info), `pacman -U` 9 s |
| First install (makes the template) | 44 s |
| Every later install, 7-Zip 32-bit, silent | 10.8 s in all |
| Per-app prefix | 36–58 MB |
| Notepad++ to its window | 6.8 s first start, 3.2 s after |
| Portable .exe, click to window | 10.4 s |
| 7-Zip benchmark, one thread | native arm64 6428; x86_64 via FEX 4717 (73 %); 32-bit via box64 4186 (65 %) |

Tested in the VM:
- 7-Zip 23.01 (x64 .exe, x64 .msi, 32-bit .exe): silent CLI installs.
- Notepad++ 8.9.9.1 x64: through the window, clicking the NSIS installer.
- A portable .exe: Run, with its download URL shown.
- Settings (win7 shows as 6.1.7601), launcher off/on, logs, uninstall, and `gio open` on an .exe
  (only the question opens).

Downloads came from the makers' own sites:
- https://www.7-zip.org/a/: 7z2301-x64.exe, 7z2301-x64.msi, 7z2301.exe
- https://github.com/notepad-plus-plus/notepad-plus-plus/releases (v8.9.9.1): npp.8.9.9.1.Installer.x64.exe
- https://github.com/AndreRH/hangover/releases (11.16): the Debian 13 arm64 tarball

Known gaps on ARM:
- No winedmo: Hangover's build wants ffmpeg 7.1, which Arch lacks, so video in apps may not play.
- cosmic-comp has no `xdg_toplevel_icon`, so Windows windows show no icon of their own.
- The Iskra Run window has an empty app_id.

x86_64: Arch `wine` 11.23, measured through Rosetta in a chroot (not native):
- `wineboot` 4 s, plus 8.7 s waiting for wineserver.
- `cmd /c ver`: 1.2 s cold, 0.37 s warm.
- Prefix 193 MB before dedupe; `/usr/lib/wine` about 490 MB.

The x86_64 edition is built by `linux/build-image.sh` with `ARCH=x86_64` (the wrapper
`linux/x86_64/build-image.sh` sets it): the same desktop, btrfs layout and rollback as the ARM one.

## In the image (`linux/build-image.sh`, done)

- Copies and builds `apps/iskra-run` with the other crates, and installs `org.iskra.Run.desktop`.
- Builds `hangover-bin` from `linux/hangover/PKGBUILD` with makepkg, as a throwaway user, then
  `pacman -U`. llvm and fakeroot are only there for the build.
  - The package leaves out Hangover's `wine.desktop`, which would run any .exe without asking.
- Generates the `pl_PL.UTF-8` locale.
- `linux/files/etc/xdg/mimeapps.list`: `.exe` and `.msi` open with Iskra Run.

## Still to do in other crates (owned by other sessions)

**iskra-desktop** (`src/main.rs`, `apps()`): the launcher doesn't read `~/.local/share/applications`,
so Windows apps aren't in it yet (iskra-agent's `list_apps` already shows them):

```diff
-    for dir in ["/usr/share/ui/apps", "/usr/share/applications"] {
+    let local = std::env::var("HOME").map(|h| format!("{h}/.local/share/applications")).unwrap_or_default();
+    for dir in [local.as_str(), "/usr/share/ui/apps", "/usr/share/applications"] {
```

Showing the PNG `Icon=` instead of the generic icon needs an image handle beside the SVG one in `AppEntry`.

**iskra-agent** (`src/main.rs`), in `tools()`:

```rust
("windows_apps", "Windows programs installed with Iskra Run (Wine): id, name, entries, settings.", json!({}), vec![]),
("windows_app_install", "Install or run a Windows .exe/.msi. The user is shown the file and where it came from and must click Install; returns what was installed, or an error if they did not.", json!({"file": s("Path of the .exe or .msi")}), vec!["file"]),
("windows_app_run", "Start a Windows program from windows_apps.", json!({"id": s("App id"), "entry": int("Which shortcut, default 0")}), vec!["id"]),
("windows_app_logs", "The installer's and the last run's output of a Windows program.", json!({"id": s("App id")}), vec!["id"]),
("windows_app_uninstall", "Delete a Windows program, its Wine folder and launcher entries. Ask the user first.", json!({"id": s("App id")}), vec!["id"]),
```

and in the dispatch:

```rust
"windows_apps" => iskra_run(&["list"]),
"windows_app_install" => iskra_run(&["install", need("file")?]),
"windows_app_run" => iskra_run(&["run", need("id")?, &int("entry").unwrap_or(0).to_string()]),
"windows_app_logs" => iskra_run(&["logs", need("id")?]),
"windows_app_uninstall" => iskra_run(&["uninstall", need("id")?]),
```

```rust
fn iskra_run(args: &[&str]) -> Result<Value, String> {
    let out = std::process::Command::new("iskra-run").args(args).output().map_err(|e| e.to_string())?;
    let v: Value = serde_json::from_slice(&out.stdout).map_err(|e| e.to_string())?;
    match v.get("error") { Some(e) => Err(e.as_str().unwrap_or("error").into()), None => Ok(v["ok"].clone()) }
}
```
