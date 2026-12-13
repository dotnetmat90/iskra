//! Apps, Wine prefixes, installers, shortcuts and launcher entries. No UI here: the CLI and the
//! window both call these.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

pub type Res<T> = Result<T, String>;

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Source {
    pub file: String,
    /// Where it was downloaded from (the browser's `user.xdg.origin.url`), if known.
    pub url: Option<String>,
    pub sha256: String,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Settings {
    pub winver: String,
    pub dpi: u32,
    pub polish: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { winver: "win10".into(), dpi: 96, polish: false }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Entry {
    pub name: String,
    /// Unix path of the .exe inside the prefix.
    pub exe: String,
    #[serde(default)]
    pub args: String,
    pub icon: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct App {
    pub id: String,
    pub name: String,
    /// "installer" or "portable"
    pub kind: String,
    pub source: Source,
    #[serde(default)]
    pub settings: Settings,
    pub entries: Vec<Entry>,
    /// Entries are in the launcher (~/.local/share/applications).
    pub launcher: bool,
}

pub const WIN_VERSIONS: [&str; 5] = ["win11", "win10", "win81", "win7", "winxp"];
pub const DPIS: [u32; 4] = [96, 120, 144, 192];

fn home() -> PathBuf {
    PathBuf::from(std::env::var_os("HOME").unwrap_or_else(|| "/".into()))
}
fn data_home() -> PathBuf {
    std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).unwrap_or_else(|| home().join(".local/share"))
}
pub fn root() -> PathBuf {
    data_home().join("iskra-run")
}
pub fn app_dir(id: &str) -> PathBuf {
    root().join(id)
}
pub fn prefix(id: &str) -> PathBuf {
    app_dir(id).join("prefix")
}
pub fn log_path(id: &str) -> PathBuf {
    app_dir(id).join("run.log")
}
fn applications() -> PathBuf {
    data_home().join("applications")
}

pub fn list() -> Vec<App> {
    let mut apps: Vec<App> = fs::read_dir(root())
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| serde_json::from_str(&fs::read_to_string(e.path().join("app.json")).ok()?).ok())
        .collect();
    apps.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    apps
}

pub fn load(id: &str) -> Res<App> {
    let text = fs::read_to_string(app_dir(id).join("app.json")).map_err(|_| format!("no app '{id}'"))?;
    serde_json::from_str(&text).map_err(|e| e.to_string())
}

pub fn save(app: &App) -> Res<()> {
    fs::create_dir_all(app_dir(&app.id)).map_err(|e| e.to_string())?;
    let text = serde_json::to_string_pretty(app).unwrap();
    fs::write(app_dir(&app.id).join("app.json"), text).map_err(|e| e.to_string())
}

// ---- The file the user opened ----

pub struct Inspect {
    pub path: PathBuf,
    pub source: Source,
    pub size: u64,
    pub product: Option<String>,
    pub publisher: Option<String>,
    pub installer: bool,
    pub msi: bool,
}

pub fn sha256(path: &Path) -> Res<String> {
    let mut f = fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = f.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

fn origin_url(path: &Path) -> Option<String> {
    let mut buf = vec![0u8; 4096];
    let n = rustix::fs::getxattr(path, "user.xdg.origin.url", &mut buf[..]).ok()?;
    String::from_utf8(buf[..n].to_vec()).ok().filter(|s| !s.is_empty())
}

pub fn inspect(path: &Path) -> Res<Inspect> {
    let path = path.canonicalize().map_err(|e| format!("{}: {e}", path.display()))?;
    let size = fs::metadata(&path).map_err(|e| e.to_string())?.len();
    let lower = path.to_string_lossy().to_lowercase();
    let msi = lower.ends_with(".msi");
    let (mut product, mut publisher, mut installer) = (None, None, msi);
    if !msi {
        let bytes = fs::read(&path).map_err(|e| e.to_string())?;
        let strings = version_strings(&bytes);
        let get = |k: &str| strings.iter().find(|(a, _)| a == k).map(|(_, b)| b.trim().to_string()).filter(|s| !s.is_empty());
        product = get("ProductName").or_else(|| get("FileDescription"));
        publisher = get("CompanyName");
        // Installer makers leave their names in the file; then the names it gives itself
        // (7-Zip's: "7-Zip Installer", 7zipInstall.exe) and the file's own name.
        let names = [get("FileDescription"), get("OriginalFilename"), get("InternalName")]
            .into_iter()
            .flatten()
            .chain([path.file_name().unwrap().to_string_lossy().to_string()])
            .collect::<Vec<_>>()
            .join(" ")
            .to_lowercase();
        installer = ["Nullsoft", "Inno Setup", "InstallShield", "7-Zip SFX", "WixBundle", "Setup Factory"]
            .iter()
            .any(|m| contains(&bytes, m.as_bytes()))
            || ["setup", "install"].iter().any(|w| names.contains(w));
    }
    let source = Source { file: path.to_string_lossy().into(), url: origin_url(&path), sha256: sha256(&path)? };
    Ok(Inspect { path, source, size, product, publisher, installer, msi })
}

fn contains(hay: &[u8], needle: &[u8]) -> bool {
    hay.windows(needle.len()).any(|w| w == needle)
}

fn version_strings(bytes: &[u8]) -> Vec<(String, String)> {
    use pelite::PeFile;
    let Ok(pe) = PeFile::from_bytes(bytes) else { return vec![] };
    let Some(vi) = pe.resources().ok().and_then(|r| r.version_info().ok()) else { return vec![] };
    let mut out = vec![];
    for lang in vi.translation() {
        vi.strings(*lang, |k, v| out.push((k.to_string(), v.to_string())));
    }
    out
}

pub fn slug(name: &str) -> String {
    let mut s: String = name
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    while s.contains("--") {
        s = s.replace("--", "-");
    }
    let s = s.trim_matches('-').to_string();
    let base = if s.is_empty() { "app".to_string() } else { s };
    let mut id = base.clone();
    let mut n = 2;
    while app_dir(&id).exists() {
        id = format!("{base}-{n}");
        n += 1;
    }
    id
}

// ---- Approval: a file runs only after the user clicked Install/Run for it once ----

fn approved_file() -> PathBuf {
    root().join("approved")
}
pub fn is_approved(sha: &str) -> bool {
    fs::read_to_string(approved_file()).map(|t| t.lines().any(|l| l == sha)).unwrap_or(false)
}
/// Called only from the confirmation window's button.
pub fn approve(sha: &str) -> Res<()> {
    fs::create_dir_all(root()).map_err(|e| e.to_string())?;
    let mut t = fs::read_to_string(approved_file()).unwrap_or_default();
    t.push_str(sha);
    t.push('\n');
    fs::write(approved_file(), t).map_err(|e| e.to_string())
}

// ---- Wine ----

fn wine_env(cmd: &mut Command, id: &str, s: &Settings) {
    let mut overrides = vec!["winemenubuilder.exe=d"]; // we make the launcher entries ourselves
    // Without the Mono/Gecko packages Wine would stop and ask to download them.
    if !Path::new("/usr/share/wine/mono").exists() {
        overrides.push("mscoree=");
    }
    if !Path::new("/usr/share/wine/gecko").exists() {
        overrides.push("mshtml=");
    }
    cmd.env("WINEPREFIX", prefix(id)).env("WINEDLLOVERRIDES", overrides.join(";"));
    if std::env::var_os("WINEDEBUG").is_none() {
        cmd.env("WINEDEBUG", "fixme-all");
    }
    if s.polish {
        cmd.env("LANG", "pl_PL.UTF-8").env("LC_ALL", "pl_PL.UTF-8");
    }
}

fn wine(id: &str, s: &Settings) -> Command {
    let mut cmd = Command::new(std::env::var("ISKRA_RUN_WINE").unwrap_or_else(|_| "wine".into()));
    wine_env(&mut cmd, id, s);
    cmd
}

fn log_file(path: &Path, append: bool) -> Res<fs::File> {
    fs::OpenOptions::new().create(true).append(append).write(true).truncate(!append).open(path).map_err(|e| e.to_string())
}

fn wait_ok(mut cmd: Command, log: &Path, what: &str) -> Res<()> {
    let out = log_file(log, true)?;
    let st = cmd
        .stdout(out.try_clone().unwrap())
        .stderr(out)
        .status()
        .map_err(|e| format!("cannot start wine ({e}): is it installed?"))?;
    if st.success() { Ok(()) } else { Err(format!("{what} failed ({st}); see {}", log.display())) }
}

fn wineserver_wait(id: &str) {
    let _ = Command::new("wineserver").env("WINEPREFIX", prefix(id)).arg("-w").status();
}

/// A new prefix with our defaults: a copy of a template made once per Wine version (wineboot
/// takes ~35 s under Hangover, the copy under a second), then the app's settings.
pub fn create_prefix(app: &App) -> Res<()> {
    let log = app_dir(&app.id).join("install.log");
    let tpl = template(&log)?;
    let st = Command::new("cp").arg("-a").arg(&tpl).arg(prefix(&app.id)).status().map_err(|e| e.to_string())?;
    if !st.success() {
        return Err("copying the Wine prefix failed".into());
    }
    apply_settings(app)
}

/// `<root>/template`: a booted prefix whose copies of Wine's own DLLs are symlinks to them.
/// Made again when Wine changes (its version is kept in `.wine-version`).
fn template(log: &Path) -> Res<PathBuf> {
    let dir = root().join("template");
    let ver = Command::new(std::env::var("ISKRA_RUN_WINE").unwrap_or_else(|_| "wine".into()))
        .arg("--version")
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .map_err(|e| format!("cannot start wine ({e}): is it installed?"))?;
    if fs::read_to_string(dir.join(".wine-version")).ok().as_deref() == Some(ver.as_str()) {
        return Ok(dir);
    }
    // Built beside it and renamed in, so a second install at the same time never sees half of one.
    let tmp = root().join(format!("template.{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);
    let mut c = wine("", &Settings::default());
    c.env("WINEPREFIX", &tmp).args(["wineboot", "-i"]);
    wait_ok(c, log, "creating the Wine prefix")?;
    let _ = Command::new("wineserver").env("WINEPREFIX", &tmp).arg("-w").status();
    dedupe(&tmp.join("drive_c/windows"));
    fs::write(tmp.join(".wine-version"), &ver).map_err(|e| e.to_string())?;
    let _ = fs::remove_dir_all(&dir);
    fs::rename(&tmp, &dir).map_err(|e| e.to_string())?;
    Ok(dir)
}

/// Replaces files that are byte-for-byte Wine's own builtins with symlinks to them, as Proton
/// does: about 200 MB (x86_64) to 1 GB (Hangover) less per app. A write to one fails (the target
/// is root's) rather than changing Wine; installers that replace a DLL delete the link first.
pub fn dedupe(dir: &Path) -> u64 {
    let libs: Vec<PathBuf> = fs::read_dir("/usr/lib/wine")
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.to_string_lossy().ends_with("-windows"))
        .collect();
    let mut saved = 0;
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in fs::read_dir(&d).into_iter().flatten().flatten() {
            let Ok(ft) = e.file_type() else { continue };
            let p = e.path();
            if ft.is_dir() {
                stack.push(p);
            } else if ft.is_file() {
                let len = e.metadata().map(|m| m.len()).unwrap_or(0);
                for lib in &libs {
                    let cand = lib.join(e.file_name());
                    if fs::metadata(&cand).ok().map(|m| m.len()) == Some(len) && same(&p, &cand) {
                        let tmp = p.with_extension("iskra-link");
                        if std::os::unix::fs::symlink(&cand, &tmp).is_ok() && fs::rename(&tmp, &p).is_ok() {
                            saved += len;
                        }
                        break;
                    }
                }
            }
        }
    }
    saved
}

fn same(a: &Path, b: &Path) -> bool {
    matches!((fs::read(a), fs::read(b)), (Ok(x), Ok(y)) if x == y)
}

/// Windows version (where winecfg -v keeps it), DPI and font smoothing, as one .reg import.
pub fn apply_settings(app: &App) -> Res<()> {
    let s = &app.settings;
    let reg = format!(
        "REGEDIT4\n\n[HKEY_CURRENT_USER\\Software\\Wine]\n\"Version\"=\"{}\"\n\n[HKEY_CURRENT_USER\\Control Panel\\Desktop]\n\"LogPixels\"=dword:{:08x}\n\"FontSmoothing\"=\"2\"\n\"FontSmoothingType\"=dword:00000002\n\"FontSmoothingGradientOrientation\"=dword:00000001\n\n[HKEY_CURRENT_USER\\Software\\Wine\\Fonts]\n\"LogPixels\"=dword:{:08x}\n",
        s.winver, s.dpi, s.dpi
    );
    let file = app_dir(&app.id).join("settings.reg");
    fs::write(&file, reg).map_err(|e| e.to_string())?;
    let log = app_dir(&app.id).join("install.log");
    let mut c = wine(&app.id, s);
    c.arg("regedit").arg("/S").arg(&file);
    wait_ok(c, &log, "setting the registry")?;
    wineserver_wait(&app.id);
    Ok(())
}

/// Silent switches of the common installer makers (for agents and tests; the user normally clicks
/// through the installer).
fn silent_args(path: &Path) -> Vec<&'static str> {
    let bytes = fs::read(path).unwrap_or_default();
    if contains(&bytes, b"Inno Setup") {
        vec!["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART"]
    } else if contains(&bytes, b"InstallShield") {
        vec!["/s", "/v/qn"]
    } else {
        vec!["/S"] // NSIS, 7-Zip's own installer
    }
}

/// Makes the app: prefix, then the installer (or a copy of the portable .exe), then launcher
/// entries. The caller has checked `is_approved`.
pub fn install(info: &Inspect, name: &str, portable: bool, silent: bool, settings: Settings) -> Res<App> {
    if !is_approved(&info.source.sha256) {
        return Err("not approved: the user has to confirm this file in Iskra Run first".into());
    }
    let id = slug(name);
    let mut app = App {
        id: id.clone(),
        name: name.to_string(),
        kind: if portable { "portable" } else { "installer" }.into(),
        source: info.source.clone(),
        settings,
        entries: vec![],
        launcher: !portable,
    };
    save(&app)?;
    let result = (|| {
        create_prefix(&app)?;
        let log = app_dir(&id).join("install.log");
        if portable {
            let dir = prefix(&id).join("drive_c/Program Files").join(&app.name);
            fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            let dest = dir.join(info.path.file_name().unwrap());
            fs::copy(&info.path, &dest).map_err(|e| e.to_string())?;
            app.entries.push(Entry { name: app.name.clone(), exe: dest.to_string_lossy().into(), args: String::new(), icon: None });
        } else {
            let mut c = wine(&id, &app.settings);
            if info.msi {
                c.arg("msiexec").arg("/i").arg(&info.path);
                if silent {
                    c.arg("/qn");
                }
            } else {
                c.arg(&info.path);
                if silent {
                    c.args(silent_args(&info.path));
                }
            }
            // Only the installer: not wineserver -w, which also waits for the app that a
            // "Run it now" box on the last page started.
            wait_ok(c, &log, "the installer")?;
            app.entries = shortcuts(&id);
            if app.entries.is_empty() {
                return Err("the installer made no shortcuts: nothing to start (see the log)".into());
            }
        }
        for (i, e) in app.entries.iter_mut().enumerate() {
            e.icon = extract_icon(Path::new(&e.exe), &app_dir(&id).join(format!("icon-{i}.png")));
        }
        save(&app)?;
        if app.launcher {
            write_launcher(&app)?;
        }
        Ok(())
    })();
    match result {
        Ok(()) => Ok(app),
        Err(e) => {
            // Keep the log for the user, drop the rest.
            let _ = Command::new("wineserver").env("WINEPREFIX", prefix(&id)).arg("-k").status();
            let _ = fs::remove_dir_all(prefix(&id));
            let _ = fs::remove_file(app_dir(&id).join("app.json"));
            Err(e)
        }
    }
}

// ---- Shortcuts (.lnk) the installer made ----

/// Start Menu and Desktop shortcuts to .exe files inside the prefix, without uninstallers.
pub fn shortcuts(id: &str) -> Vec<Entry> {
    let p = prefix(id);
    let c = p.join("drive_c");
    let mut dirs = vec![
        c.join("ProgramData/Microsoft/Windows/Start Menu"),
        c.join("users/Public/Desktop"),
    ];
    for u in fs::read_dir(c.join("users")).into_iter().flatten().flatten() {
        dirs.push(u.path().join("AppData/Roaming/Microsoft/Windows/Start Menu"));
        dirs.push(u.path().join("Desktop"));
    }
    let mut out: Vec<Entry> = vec![];
    let mut stack = dirs;
    while let Some(d) = stack.pop() {
        for e in fs::read_dir(&d).into_iter().flatten().flatten() {
            let path = e.path();
            if path.is_dir() {
                stack.push(path);
                continue;
            }
            if path.extension().map(|x| x.eq_ignore_ascii_case("lnk")) != Some(true) {
                continue;
            }
            let Ok(bytes) = fs::read(&path) else { continue };
            let Some(link) = parse_lnk(&bytes) else { continue };
            let Some(exe) = unix_path(&p, &link.target) else { continue };
            let name = path.file_stem().unwrap().to_string_lossy().to_string();
            let lower = format!("{} {}", name, link.target).to_lowercase();
            if !link.target.to_lowercase().ends_with(".exe") || lower.contains("uninst") || !exe.exists() {
                continue;
            }
            let exe = exe.to_string_lossy().to_string();
            if !out.iter().any(|o| o.exe == exe && o.args == link.args) {
                out.push(Entry { name, exe, args: link.args, icon: None });
            }
        }
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

/// C:\x\y.exe → <prefix>/drive_c/x/y.exe, matching the case the files really have.
fn unix_path(prefix: &Path, win: &str) -> Option<PathBuf> {
    let rest = win.strip_prefix("C:\\").or_else(|| win.strip_prefix("c:\\"))?;
    let mut p = prefix.join("drive_c");
    for part in rest.split('\\').filter(|s| !s.is_empty()) {
        let exact = p.join(part);
        p = if exact.exists() {
            exact
        } else {
            fs::read_dir(&p).ok()?.flatten().map(|e| e.path()).find(|q| {
                q.file_name().map(|n| n.to_string_lossy().eq_ignore_ascii_case(part)) == Some(true)
            })?
        };
    }
    Some(p)
}

pub struct Lnk {
    pub target: String,
    pub args: String,
}

/// The parts of a Shell Link (MS-SHLLINK) we need: the target path and the arguments.
pub fn parse_lnk(b: &[u8]) -> Option<Lnk> {
    let u32_at = |o: usize| b.get(o..o + 4).map(|s| u32::from_le_bytes(s.try_into().unwrap()));
    let u16_at = |o: usize| b.get(o..o + 2).map(|s| u16::from_le_bytes(s.try_into().unwrap()) as usize);
    if u32_at(0)? != 0x4C {
        return None;
    }
    let flags = u32_at(20)?;
    let unicode = flags & 0x80 != 0;
    let mut o = 0x4C;
    if flags & 0x1 != 0 {
        o += 2 + u16_at(o)?; // LinkTargetIDList
    }
    let mut target = String::new();
    if flags & 0x2 != 0 {
        let info = o;
        let size = u32_at(info)? as usize;
        let header = u32_at(info + 4)?;
        let base = u32_at(info + 16)? as usize;
        if header >= 0x24 {
            let ub = u32_at(info + 28)? as usize; // LocalBasePathOffsetUnicode
            target = utf16z(b.get(info + ub..)?);
        }
        if target.is_empty() && base != 0 {
            let s = b.get(info + base..)?;
            target = String::from_utf8_lossy(&s[..s.iter().position(|&c| c == 0)?]).into();
        }
        o += size;
    }
    // StringData: name, relative path, working dir, arguments, icon location, each if flagged.
    let mut strings = [None, None, None, None, None];
    for (i, bit) in [0x4u32, 0x8, 0x10, 0x20, 0x40].iter().enumerate() {
        if flags & bit != 0 {
            let n = u16_at(o)?;
            o += 2;
            let len = if unicode { n * 2 } else { n };
            let raw = b.get(o..o + len)?;
            // Wine's IShellLink counts a closing NUL in the length; the spec doesn't.
            let s: String = if unicode { utf16(raw) } else { String::from_utf8_lossy(raw).into() };
            strings[i] = Some(s.trim_end_matches('\0').to_string());
            o += len;
        }
    }
    if target.is_empty() {
        target = strings[1].clone()?; // relative path, resolved against the working dir
        if let Some(wd) = &strings[2] {
            if !target.contains(':') {
                target = format!("{}\\{}", wd.trim_end_matches('\\'), target.trim_start_matches(".\\"));
            }
        }
    }
    Some(Lnk { target, args: strings[3].clone().unwrap_or_default() })
}

fn utf16(raw: &[u8]) -> String {
    String::from_utf16_lossy(&raw.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect::<Vec<_>>())
}
fn utf16z(raw: &[u8]) -> String {
    let w: Vec<u16> = raw.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|&c| c != 0).collect();
    String::from_utf16_lossy(&w)
}

// ---- Icons ----

/// The .exe's own icon (its first icon group, largest image) as a PNG.
pub fn extract_icon(exe: &Path, out: &Path) -> Option<String> {
    use pelite::PeFile;
    let bytes = fs::read(exe).ok()?;
    let pe = PeFile::from_bytes(&bytes).ok()?;
    let res = pe.resources().ok()?;
    let (_, group) = res.icons().filter_map(Result::ok).next()?;
    let mut ico = Vec::new();
    group.write(&mut ico).ok()?;
    let img = image::load_from_memory_with_format(&ico, image::ImageFormat::Ico).ok()?;
    img.save_with_format(out, image::ImageFormat::Png).ok()?;
    Some(out.to_string_lossy().into())
}

// ---- Launcher entries ----

fn desktop_file(id: &str, i: usize) -> PathBuf {
    applications().join(format!("iskra-run-{id}-{i}.desktop"))
}

fn esc(s: &str) -> String {
    s.replace('\n', " ")
}

pub fn write_launcher(app: &App) -> Res<()> {
    remove_launcher(&app.id);
    fs::create_dir_all(applications()).map_err(|e| e.to_string())?;
    let me = std::env::current_exe().map(|p| p.to_string_lossy().to_string()).unwrap_or_else(|_| "iskra-run".into());
    for (i, e) in app.entries.iter().enumerate() {
        let wm = Path::new(&e.exe).file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
        let text = format!(
            "[Desktop Entry]\nType=Application\nName={}\nComment=Windows app ({}), with Iskra Run\nComment[pl]=Program Windows ({}), przez Iskra Run\nExec={me} run {} {i}\nIcon={}\nCategories=Wine;\nStartupWMClass={wm}\nX-Iskra-Run={}\n",
            esc(&e.name),
            esc(&app.name),
            esc(&app.name),
            app.id,
            e.icon.clone().unwrap_or_else(|| "wine".into()),
            app.id
        );
        fs::write(desktop_file(&app.id, i), text).map_err(|e| e.to_string())?;
    }
    Ok(())
}

pub fn remove_launcher(id: &str) {
    let prefix = format!("iskra-run-{id}-");
    for e in fs::read_dir(applications()).into_iter().flatten().flatten() {
        let n = e.file_name().to_string_lossy().to_string();
        if n.starts_with(&prefix) && n[prefix.len()..].trim_end_matches(".desktop").parse::<usize>().is_ok() {
            let _ = fs::remove_file(e.path());
        }
    }
}

pub fn set_launcher(id: &str, on: bool) -> Res<App> {
    let mut app = load(id)?;
    app.launcher = on;
    save(&app)?;
    if on { write_launcher(&app)? } else { remove_launcher(id) }
    Ok(app)
}

// ---- Run, settings, uninstall ----

pub fn run(id: &str, entry: usize) -> Res<Child> {
    let app = load(id)?;
    let e = app.entries.get(entry).ok_or_else(|| format!("'{id}' has no entry {entry}"))?;
    let exe = Path::new(&e.exe);
    let mut c = wine(id, &app.settings);
    c.arg(exe);
    c.args(split_args(&e.args));
    if let Some(dir) = exe.parent() {
        c.current_dir(dir);
    }
    let log = log_file(&log_path(id), false)?;
    c.stdin(Stdio::null()).stdout(log.try_clone().unwrap()).stderr(log);
    c.spawn().map_err(|e| format!("cannot start wine: {e}"))
}

/// Windows-style argument splitting, enough for shortcut arguments ("a b" c).
fn split_args(s: &str) -> Vec<String> {
    let (mut out, mut cur, mut q) = (vec![], String::new(), false);
    for ch in s.chars() {
        match ch {
            '"' => q = !q,
            ' ' if !q => {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
            }
            c => cur.push(c),
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

pub fn set_settings(id: &str, s: Settings) -> Res<App> {
    let mut app = load(id)?;
    if !WIN_VERSIONS.contains(&s.winver.as_str()) {
        return Err(format!("winver must be one of {WIN_VERSIONS:?}"));
    }
    app.settings = s;
    save(&app)?;
    apply_settings(&app)?;
    Ok(app)
}

pub fn logs(id: &str) -> String {
    let mut t = fs::read_to_string(app_dir(id).join("install.log")).unwrap_or_default();
    let r = fs::read_to_string(log_path(id)).unwrap_or_default();
    if !r.is_empty() {
        t.push_str("\n--- last run ---\n");
        t.push_str(&r);
    }
    t
}

pub fn uninstall(id: &str) -> Res<()> {
    load(id)?;
    let _ = Command::new("wineserver").env("WINEPREFIX", prefix(id)).arg("-k").status();
    remove_launcher(id);
    fs::remove_dir_all(app_dir(id)).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lnk_with_link_info() {
        // Header (flags: HasLinkInfo | HasArguments | IsUnicode), LinkInfo with an ANSI base path,
        // then the arguments as UTF-16.
        let mut b = vec![0u8; 0x4C];
        b[0] = 0x4C;
        b[20..24].copy_from_slice(&(0x2u32 | 0x20 | 0x80).to_le_bytes());
        let path = b"C:\\Program Files\\7-Zip\\7zFM.exe\0";
        let mut info = vec![0u8; 0x1C];
        let size = (0x1C + path.len()) as u32;
        info[0..4].copy_from_slice(&size.to_le_bytes());
        info[4..8].copy_from_slice(&0x1Cu32.to_le_bytes());
        info[16..20].copy_from_slice(&0x1Cu32.to_le_bytes());
        info.extend_from_slice(path);
        b.extend(info);
        let args: Vec<u16> = "-x \"a b\"".encode_utf16().collect();
        b.extend((args.len() as u16).to_le_bytes());
        b.extend(args.iter().flat_map(|c| c.to_le_bytes()));
        let l = parse_lnk(&b).unwrap();
        assert_eq!(l.target, "C:\\Program Files\\7-Zip\\7zFM.exe");
        assert_eq!(split_args(&l.args), vec!["-x", "a b"]);
    }

    #[test]
    fn slugs() {
        assert_eq!(slug("Notepad++ 8.9"), "notepad-8-9");
    }
}
