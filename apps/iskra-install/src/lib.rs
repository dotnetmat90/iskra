//! iskra-install: Iskra Linux from the live medium (linux/build-live.sh) onto a disk.
//!
//! GPT with an ESP and a btrfs root in the layout iskra-snap expects (docs/ROLLBACK.md: `@`,
//! `@home`, `@var_log`, `@pkg`, `@snapshots`), optionally inside LUKS2. The system is copied with
//! `btrfs send` from the live medium's read-only `@`, the kernel from its ESP. Then the user, the
//! language, keyboard and time zone, fstab/crypttab, systemd-boot, and snapshot 1 "as installed".
//!
//! "Alongside" keeps every partition and uses the largest free space: a new 1 GiB XBOOTLDR
//! partition (kernels and snapshot boot entries; a Windows ESP is too small for them) and the
//! root; the existing ESP gets systemd-boot, which also lists Windows.
//!
//! The same calls serve the window, the CLI and iskra-agent. Nothing is written before
//! `install`, which needs root; everything before it (disks, plan) does not. Design:
//! docs/INSTALL.md.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fs;
use std::io::{Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};

pub mod detect;
pub mod suggest;
pub mod windows;

pub type R<T> = Result<T, String>;

/// (locale, name).
pub const LANGUAGES: &[(&str, &str)] = &[("pl_PL.UTF-8", "Polski"), ("en_US.UTF-8", "English")];

/// (xkb layout, console keymap, name). The console keymap also types the disk passphrase.
pub const KEYMAPS: &[(&str, &str, &str)] = &[
    ("pl", "pl", "Polski (programisty)"),
    ("us", "us", "English (US)"),
    ("gb", "uk", "English (UK)"),
    ("de", "de-latin1", "Deutsch"),
    ("fr", "fr-latin1", "Français"),
    ("es", "es", "Español"),
    ("it", "it", "Italiano"),
    ("cz", "cz-qwertz", "Čeština"),
    ("ua", "ua", "Українська"),
];

const GIB: u64 = 1 << 30;
/// ESP (erase) or XBOOTLDR (alongside): kernels and initramfs of every snapshot (ROLLBACK.md).
pub const BOOT_SIZE: u64 = GIB;
pub const MIN_ROOT: u64 = 12 * GIB;
const ESP_TYPE: &str = "c12a7328-f81f-11d2-ba4b-00a0c93ec93b";
const XBOOTLDR_TYPE: &str = "bc13c2ff-59e6-4262-a352-b275fd6f7172";
const BTRFS_OPTS: &str = "noatime,compress=zstd:1";
const RUN: &str = "/run/iskra-install";
const MAPPER: &str = "iskra-root";
/// The live medium's boot entry (linux/build-live.sh); its linux/initrd lines name the kernel.
const LIVE_ENTRY: &str = "loader/entries/iskra-live.conf";
/// The code MokManager asks for at the first start (Secure Boot on): written after a successful
/// install, shown on the window's last page. Not a secret beyond that one start.
pub const MOK_CODE: &str = "/run/iskra-mok-code";

// --- what can be chosen ------------------------------------------------------------------------

/// Time zones (tzdata's zone1970.tab), sorted, with UTC first.
pub fn timezones() -> Vec<String> {
    let tab = fs::read_to_string("/usr/share/zoneinfo/zone1970.tab").unwrap_or_default();
    let mut v: Vec<String> =
        tab.lines().filter(|l| !l.starts_with('#')).filter_map(|l| l.split('\t').nth(2)).map(String::from).collect();
    v.sort();
    v.dedup();
    v.insert(0, "UTC".into());
    v
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Part {
    pub path: String,
    pub size: u64,
    pub fstype: String,
    pub label: String,
    pub esp: bool,
}

/// A size for people: "17 GB", or "260 MB" below a gigabyte.
pub fn size_text(b: u64) -> String {
    if b < 1_000_000_000 {
        format!("{} MB", (b + 500_000) / 1_000_000)
    } else {
        format!("{} GB", (b + 500_000_000) / 1_000_000_000)
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Disk {
    pub path: String,
    pub model: String,
    pub size: u64,
    pub removable: bool,
    /// "gpt", "dos", or "" for a blank disk.
    pub table: String,
    pub parts: Vec<Part>,
    /// The largest free space, aligned: (start, length) in 512-byte sectors.
    pub free: Option<(u64, u64)>,
    /// Why nothing may be written to this disk (the live medium, in use, read-only, too small).
    pub refused: Option<String>,
    /// Why "install alongside" is not possible here.
    pub no_alongside: Option<String>,
}

/// The disks, each with what may be done with it.
pub fn disks() -> R<Vec<Disk>> {
    let out = sh(
        "lsblk",
        &["-J", "-b", "-p", "-o", "NAME,TYPE,SIZE,MODEL,RM,RO,PTTYPE,FSTYPE,LABEL,PARTLABEL,PARTTYPE,UUID,MOUNTPOINTS"],
        None,
    )?;
    let v: Value = serde_json::from_str(&out).map_err(err)?;
    let live = live_root_uuid();
    let mut disks = vec![];
    for d in v["blockdevices"].as_array().into_iter().flatten() {
        let path = st(&d["name"]);
        // zram is the swap in memory, never a place to install to.
        if d["type"] != "disk" || path.starts_with("/dev/zram") {
            continue;
        }
        let size = num(&d["size"]);
        let mut parts = vec![];
        let mut used = vec![];
        for p in d["children"].as_array().into_iter().flatten().filter(|p| p["type"] == "part") {
            let pp = st(&p["name"]);
            let name = pp.trim_start_matches("/dev/");
            let sysfs = |f: &str| fs::read_to_string(format!("/sys/class/block/{name}/{f}")).ok().and_then(|s| s.trim().parse::<u64>().ok());
            if let (Some(start), Some(len)) = (sysfs("start"), sysfs("size")) {
                used.push((start, len));
            }
            parts.push(Part {
                path: pp,
                size: num(&p["size"]),
                fstype: st(&p["fstype"]),
                // The file system's label, else the GPT name ("Microsoft reserved partition").
                label: Some(st(&p["label"])).filter(|l| !l.is_empty()).unwrap_or_else(|| st(&p["partlabel"])),
                esp: st(&p["parttype"]).eq_ignore_ascii_case(ESP_TYPE),
            });
        }
        let table = st(&d["pttype"]);
        let free = largest_gap(size / 512, used);
        let refused = if live.as_deref().is_some_and(|u| has_uuid(d, u)) {
            Some("this is the disk Iskra Linux was started from".into())
        } else if in_use(d) {
            Some("a partition on this disk is in use (mounted)".into())
        } else if truthy(&d["ro"]) {
            Some("the disk is read-only".into())
        } else if size < BOOT_SIZE + MIN_ROOT + (4 << 20) {
            Some(format!("too small: Iskra Linux needs at least {} GB", (BOOT_SIZE + MIN_ROOT).div_ceil(1_000_000_000)))
        } else {
            None
        };
        let free_bytes = free.map_or(0, |f| f.1 * 512);
        let no_alongside = if table != "gpt" {
            Some(if table.is_empty() { "the disk is empty".into() } else { "the disk has an MBR partition table, not GPT".into() })
        } else if !parts.iter().any(|p| p.esp) {
            Some("the disk has no EFI system partition".into())
        } else if free_bytes < BOOT_SIZE + MIN_ROOT {
            Some(format!(
                "{} GB free; at least {} GB of free space is needed (shrink the other system's partition first)",
                free_bytes / 1_000_000_000,
                (BOOT_SIZE + MIN_ROOT).div_ceil(1_000_000_000)
            ))
        } else {
            None
        };
        disks.push(Disk { path, model: st(&d["model"]).trim().to_string(), size, removable: truthy(&d["rm"]), table, parts, free, refused, no_alongside });
    }
    Ok(disks)
}

/// The largest free run between partitions, in 512-byte sectors, aligned to 1 MiB: GPT keeps
/// the first 34 and last 33 sectors.
pub fn largest_gap(total: u64, mut used: Vec<(u64, u64)>) -> Option<(u64, u64)> {
    const ALIGN: u64 = 2048;
    used.sort();
    let end = total.saturating_sub(33);
    let mut best: Option<(u64, u64)> = None;
    let mut cur = ALIGN;
    for (s, l) in used.into_iter().chain([(end, 0)]) {
        let start = cur.div_ceil(ALIGN) * ALIGN;
        if s > start {
            let len = (s - start) / ALIGN * ALIGN;
            if len > 0 && best.is_none_or(|b| len > b.1) {
                best = Some((start, len));
            }
        }
        cur = cur.max(s + l);
    }
    best
}

fn has_uuid(d: &Value, uuid: &str) -> bool {
    d["uuid"].as_str() == Some(uuid) || d["children"].as_array().into_iter().flatten().any(|c| has_uuid(c, uuid))
}

fn in_use(d: &Value) -> bool {
    d["mountpoints"].as_array().into_iter().flatten().any(|m| !m.is_null())
        || d["children"].as_array().into_iter().flatten().any(in_use)
}

/// root=UUID=… of the running system: the live medium.
fn live_root_uuid() -> Option<String> {
    let c = fs::read_to_string("/proc/cmdline").ok()?;
    c.split_whitespace().find_map(|o| o.strip_prefix("root=UUID=")).map(String::from)
}

/// The time zone the running (live) system is set to, unless it is still the default UTC.
pub fn detected_timezone() -> Option<String> {
    let link = fs::read_link("/etc/localtime").ok()?;
    let tz = link.to_string_lossy().split_once("zoneinfo/")?.1.to_string();
    (tz != "UTC" && !tz.contains("..") && Path::new("/usr/share/zoneinfo").join(&tz).is_file()).then_some(tz)
}

/// Quick install's disk: the one usable internal disk, or the one usable disk at all. With more
/// than one to choose from, none: the user picks (a disk is never guessed between several).
pub fn quick_disk(disks: &[Disk]) -> Option<String> {
    let usable: Vec<&Disk> = disks.iter().filter(|d| d.refused.is_none()).collect();
    let internal: Vec<&Disk> = usable.iter().copied().filter(|d| !d.removable).collect();
    match (internal.as_slice(), usable.as_slice()) {
        ([d], _) | ([], [d]) => Some(d.path.clone()),
        _ => None,
    }
}

// --- the choices -------------------------------------------------------------------------------

#[derive(Deserialize, Serialize, Clone, Debug, Default)]
#[serde(default)]
pub struct Config {
    pub disk: String,
    /// Keep the disk's partitions and use its free space.
    pub alongside: bool,
    pub encrypt: bool,
    pub passphrase: String,
    pub user: String,
    pub full_name: String,
    pub password: String,
    pub hostname: String,
    pub language: String,
    pub keymap: String,
    pub timezone: String,
    /// Write ai.toml with only `eu_only = true`: when AI is turned on, European AI only (docs/AI.md).
    pub ai_eu_only: bool,
    /// Windows folders copied into the new home (windows::Folder paths, "Users/Anna/Documents"),
    /// read from the NTFS partition `bring_from`, mounted read-only.
    pub bring: Vec<String>,
    pub bring_from: String,
}

/// What the installer writes to the user's ~/.config/iskra/ai.toml. None: nothing, and no ai.toml
/// means AI is off.
pub fn ai_toml(cfg: &Config) -> Option<&'static str> {
    cfg.ai_eu_only.then_some("[use]\neu_only = true\n")
}

impl Config {
    /// Defaults for what was left empty.
    pub fn filled(&self) -> Config {
        let mut c = self.clone();
        let or = |s: &mut String, d: &str| {
            if s.trim().is_empty() {
                *s = d.into()
            }
        };
        or(&mut c.language, "en_US.UTF-8");
        or(&mut c.keymap, if c.language.starts_with("pl") { "pl" } else { "us" });
        or(&mut c.timezone, if c.language.starts_with("pl") { "Europe/Warsaw" } else { "UTC" });
        or(&mut c.hostname, "iskra");
        c
    }

    pub fn check(&self) -> R<()> {
        let user_ok = |u: &str| {
            let mut ch = u.chars();
            ch.next().is_some_and(|c| c.is_ascii_lowercase() || c == '_')
                && ch.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-')
                && u.len() <= 32
        };
        if !user_ok(&self.user) {
            return Err("user name: lowercase letters, digits, - and _, starting with a letter".into());
        }
        if ["root", "bin", "daemon", "greeter", "nobody", "systemd-network"].contains(&self.user.as_str()) {
            return Err(format!("the user name {} is taken by the system", self.user));
        }
        if self.full_name.contains([':', '\n', ',']) {
            return Err("the full name cannot contain : , or a line break".into());
        }
        if self.password.is_empty() || self.password.contains('\n') {
            return Err("give the user a password".into());
        }
        let h = &self.hostname;
        if h.is_empty() || h.len() > 63 || h.starts_with('-') || !h.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
            return Err("computer name: letters, digits and -, at most 63".into());
        }
        if self.encrypt && self.passphrase.chars().count() < 8 {
            return Err("the disk passphrase needs at least 8 characters".into());
        }
        if !LANGUAGES.iter().any(|l| l.0 == self.language) {
            return Err(format!("unknown language {}", self.language));
        }
        if !KEYMAPS.iter().any(|k| k.0 == self.keymap) {
            return Err(format!("unknown keyboard layout {}", self.keymap));
        }
        if self.bring.iter().any(|b| !b.starts_with("Users/") || b.split('/').any(|c| c == ".." || c.is_empty())) {
            return Err("a folder to bring over is not a Windows user folder".into());
        }
        if !self.bring.is_empty() && !self.bring_from.starts_with("/dev/") {
            return Err("no Windows partition to bring the folders from".into());
        }
        if self.timezone.contains("..") || !Path::new("/usr/share/zoneinfo").join(&self.timezone).is_file() {
            return Err(format!("unknown time zone {}", self.timezone));
        }
        Ok(())
    }
}

/// What `install` will do, for the summary the user confirms.
#[derive(Serialize, Clone, Debug)]
pub struct Plan {
    pub disk: Disk,
    pub alongside: bool,
    /// Erased with the disk (erase), or left as they are (alongside).
    pub erased: Vec<Part>,
    pub kept: Vec<Part>,
    /// The ESP systemd-boot goes to, when one is reused (alongside).
    pub reused_esp: Option<String>,
    pub boot_size: u64,
    pub root_size: u64,
    pub encrypt: bool,
    pub user: String,
    pub hostname: String,
    pub language: String,
    pub keymap: String,
    pub timezone: String,
}

pub fn plan(cfg: &Config) -> R<Plan> {
    let cfg = cfg.filled();
    cfg.check()?;
    let disk = disks()?.into_iter().find(|d| d.path == cfg.disk).ok_or(format!("no disk {}", cfg.disk))?;
    if let Some(why) = &disk.refused {
        return Err(format!("{}: {why}", disk.path));
    }
    let (erased, kept, reused_esp, root_size) = if cfg.alongside {
        if let Some(why) = &disk.no_alongside {
            return Err(format!("cannot install alongside on {}: {why}", disk.path));
        }
        let esp = disk.parts.iter().find(|p| p.esp).map(|p| p.path.clone());
        (vec![], disk.parts.clone(), esp, disk.free.map_or(0, |f| f.1 * 512) - BOOT_SIZE)
    } else {
        (disk.parts.clone(), vec![], None, disk.size - BOOT_SIZE - (2 << 20))
    };
    // Never copy from a partition this install erases: it would be gone before it is read.
    if !cfg.bring.is_empty() && erased.iter().any(|p| p.path == cfg.bring_from) {
        return Err("files cannot be brought over from the disk that is erased".into());
    }
    Ok(Plan {
        alongside: cfg.alongside,
        erased,
        kept,
        reused_esp,
        boot_size: BOOT_SIZE,
        root_size,
        encrypt: cfg.encrypt,
        user: cfg.user.clone(),
        hostname: cfg.hostname.clone(),
        language: cfg.language.clone(),
        keymap: cfg.keymap.clone(),
        timezone: cfg.timezone.clone(),
        disk,
    })
}

/// Try a keyboard layout now, in this session: cosmic-comp follows its config file.
pub fn preview_keyboard(layout: &str) -> R<()> {
    if !KEYMAPS.iter().any(|k| k.0 == layout) {
        return Err(format!("unknown keyboard layout {layout}"));
    }
    let home = std::env::var("HOME").map_err(err)?;
    let dir = format!("{home}/.config/cosmic/com.system76.CosmicComp/v1");
    fs::create_dir_all(&dir).map_err(err)?;
    // Renamed into place: cosmic-comp reads the file as soon as it changes.
    fs::write(format!("{dir}/.xkb_config.new"), xkb_config(layout)).map_err(err)?;
    fs::rename(format!("{dir}/.xkb_config.new"), format!("{dir}/xkb_config")).map_err(err)
}

fn xkb_config(layout: &str) -> String {
    format!("(\n    rules: \"\",\n    model: \"\",\n    layout: \"{layout}\",\n    variant: \"\",\n    options: None,\n    repeat_delay: 600,\n    repeat_rate: 25,\n)")
}

// --- installing --------------------------------------------------------------------------------

/// The steps, as keys the window translates.
pub const STEPS: &[&str] = &["partition", "encrypt", "format", "copy", "configure", "bring", "bootloader", "snapshot", "finish"];

#[derive(Serialize, Clone, Debug)]
pub struct Progress {
    pub step: &'static str,
    pub index: usize,
    pub steps: usize,
    /// The whole install, 0–100.
    pub percent: u32,
}

/// Install as `cfg` says. Needs root; erases what `plan` says it erases.
pub fn install(cfg: &Config, on: &mut dyn FnMut(&Progress)) -> R<()> {
    install_then(cfg, &mut || Ok(cfg.clone()), on)
}

/// T14.3: partition, format and copy the system with only the disk chosen (`cfg`'s disk,
/// alongside and encryption), then wait for `rest`, the whole choice with the account, to finish.
/// The window starts this once the disk is confirmed, while the name and password are typed.
/// `rest` failing (the window went back) stops here, with the disk partly written.
pub fn install_then(cfg: &Config, rest: &mut dyn FnMut() -> R<Config>, on: &mut dyn FnMut(&Progress)) -> R<()> {
    let cfg = cfg.filled();
    if !sh("id", &["-u"], None).is_ok_and(|s| s.trim() == "0") {
        return Err("installing needs root (sudo or pkexec)".into());
    }
    // The account is not known yet: stand-ins, so the disk part of the plan can be checked.
    let mut probe = cfg.clone();
    if probe.user.is_empty() {
        probe.user = "user".into();
    }
    if probe.password.is_empty() {
        probe.password = "-".into();
    }
    let plan = plan(&probe)?;
    cleanup();
    let r = run(&cfg, &plan, rest, on);
    cleanup();
    r
}

fn run(cfg: &Config, plan: &Plan, rest: &mut dyn FnMut() -> R<Config>, on: &mut dyn FnMut(&Progress)) -> R<()> {
    let mut step = |key: &'static str, within: f32| {
        let index = STEPS.iter().position(|s| *s == key).unwrap_or(0);
        // The copy is most of the time.
        let w = |i: usize| if STEPS[i] == "copy" { 60.0 } else { 40.0 / (STEPS.len() - 1) as f32 };
        let done: f32 = (0..index).map(w).sum::<f32>() + w(index) * within;
        on(&Progress { step: key, index, steps: STEPS.len(), percent: done.min(100.0) as u32 });
    };
    let src = format!("{RUN}/src");
    let srcboot = format!("{RUN}/srcboot");
    let top = format!("{RUN}/top");
    let root = format!("{RUN}/root");

    // The source: the live medium's read-only @, and its ESP for the kernel.
    let live = live_root_uuid().ok_or("not started from the Iskra Linux live medium (no root=UUID=)")?;
    let live_dev = fs::canonicalize(format!("/dev/disk/by-uuid/{live}")).map_err(|e| format!("live medium: {e}"))?;
    let live_dev = live_dev.to_string_lossy().to_string();
    mkdirs(&[&src, &srcboot, &top, &root])?;
    sh("mount", &["-o", "ro,subvolid=5", &live_dev, &src], None)?;
    if sh("btrfs", &["property", "get", "-ts", &format!("{src}/@"), "ro"], None)?.trim() != "ro=true" {
        return Err("the system to copy is not the live medium's read-only @ (start from an image made by build-live.sh)".into());
    }
    let parent = sh("lsblk", &["-n", "-d", "-p", "-o", "PKNAME", &live_dev], None)?.trim().to_string();
    let live_esp = disks()?
        .into_iter()
        .find(|d| d.path == parent)
        .and_then(|d| d.parts.into_iter().find(|p| p.esp))
        .ok_or("the live medium has no EFI system partition")?;
    sh("mount", &["-o", "ro", &live_esp.path, &srcboot], None)?;
    let entry = fs::read_to_string(format!("{srcboot}/{LIVE_ENTRY}")).map_err(|e| format!("{LIVE_ENTRY}: {e}"))?;
    let kernel_lines: Vec<&str> =
        entry.lines().filter(|l| l.starts_with("linux ") || l.starts_with("initrd ")).collect();
    if !kernel_lines.iter().any(|l| l.starts_with("linux ")) {
        return Err(format!("{LIVE_ENTRY} has no linux line"));
    }

    // Partitions.
    step("partition", 0.0);
    let disk = &plan.disk.path;
    let boot_sectors = BOOT_SIZE / 512;
    let (boot_start, root_start) = if plan.alongside {
        let (start, len) = plan.disk.free.ok_or("no free space")?;
        let script = format!(
            "start={start}, size={boot_sectors}, type={XBOOTLDR_TYPE}, name=\"Iskra boot\"\n\
             start={}, size={}, type=L, name=\"Iskra Linux\"\n",
            start + boot_sectors,
            len - boot_sectors
        );
        sh("sfdisk", &["-q", "--append", "--wipe-partitions", "always", disk], Some(&script))?;
        (start, start + boot_sectors)
    } else {
        sh("wipefs", &["-a", "-q", disk], None)?;
        let script = format!("label: gpt\nstart=2048, size={boot_sectors}, type=U, name=\"EFI system\"\ntype=L, name=\"Iskra Linux\"\n");
        sh("sfdisk", &["-q", "--wipe", "always", "--wipe-partitions", "always", disk], Some(&script))?;
        (2048, 2048 + boot_sectors)
    };
    let _ = sh("udevadm", &["settle"], None);
    let boot_part = part_at(disk, boot_start)?;
    let root_part = part_at(disk, root_start)?;

    // LUKS2 around the root.
    step("encrypt", 0.0);
    let fsdev = if cfg.encrypt {
        sh("cryptsetup", &["luksFormat", "--type", "luks2", "--batch-mode", "--key-file", "-", &root_part], Some(&cfg.passphrase))?;
        sh("cryptsetup", &["open", "--key-file", "-", &root_part, MAPPER], Some(&cfg.passphrase))?;
        format!("/dev/mapper/{MAPPER}")
    } else {
        root_part.clone()
    };

    step("format", 0.0);
    format_fat(&boot_part, if plan.alongside { b"ISKRA BOOT " } else { b"ESP        " })?;
    sh("mkfs.btrfs", &["-q", "-f", "-L", "iskra", &fsdev], None)?;
    let _ = sh("udevadm", &["settle"], None);

    // The system: @ as the live medium has it, then the empty subvolumes.
    step("copy", 0.0);
    sh("mount", &["-o", &format!("subvolid=5,{BTRFS_OPTS}"), &fsdev, &top], None)?;
    let total = sh("df", &["-B1", "--output=used", &src], None)?.lines().nth(1).and_then(|l| l.trim().parse::<u64>().ok()).unwrap_or(1);
    send_receive(&format!("{src}/@"), &top, total, &mut |f| step("copy", f))?;
    sh("btrfs", &["property", "set", "-f", "-ts", &format!("{top}/@"), "ro", "false"], None)?;
    for sv in ["@home", "@var_log", "@pkg", "@snapshots"] {
        sh("btrfs", &["-q", "subvolume", "create", &format!("{top}/{sv}")], None)?;
    }
    sh("mount", &["-o", &format!("subvol=@,{BTRFS_OPTS}"), &fsdev, &root], None)?;
    for (sv, dir) in [("@home", "home"), ("@var_log", "var/log"), ("@pkg", "var/cache/pacman"), ("@snapshots", ".snapshots")] {
        mkdirs(&[&format!("{root}/{dir}")])?;
        sh("mount", &["-o", &format!("subvol={sv},{BTRFS_OPTS}"), &fsdev, &format!("{root}/{dir}")], None)?;
    }
    mkdirs(&[&format!("{root}/boot")])?;
    sh("mount", &[&boot_part, &format!("{root}/boot")], None)?;
    if let Some(esp) = &plan.reused_esp {
        mkdirs(&[&format!("{root}/efi")])?;
        sh("mount", &[esp, &format!("{root}/efi")], None)?;
    }
    // The kernel and whatever else the live ESP has (device trees), not its boot loader.
    copy_tree(Path::new(&srcboot), Path::new(&format!("{root}/boot")), &["loader", "iskra-snap", "EFI"])?;
    step("copy", 1.0);

    // The rest of the choice: at once from the CLI, when the account is typed from the window.
    let cfg = &{
        let full = match rest() {
            Ok(c) => c.filled(),
            Err(e) => {
                // Stopped before the account was given: next to another system, take the two new
                // partitions away again, so the free space is there for the next try.
                if plan.alongside {
                    cleanup();
                    let _ = sh("sfdisk", &["-q", "--delete", disk, part_number(&boot_part), part_number(&root_part)], None);
                    let _ = sh("udevadm", &["settle"], None);
                }
                return Err(e);
            }
        };
        if (full.disk.as_str(), full.alongside, full.encrypt) != (cfg.disk.as_str(), cfg.alongside, cfg.encrypt) {
            return Err("the disk choice changed after the copy started".into());
        }
        full.check()?;
        if !full.bring.is_empty() && plan.erased.iter().any(|p| p.path == full.bring_from) {
            return Err("files cannot be brought over from the disk that is erased".into());
        }
        full
    };

    // Configuration files.
    step("configure", 0.0);
    let uuid = |dev: &str| sh("blkid", &["-p", "-s", "UUID", "-o", "value", dev], None).map(|s| s.trim().to_string());
    let fs_uuid = uuid(&fsdev)?;
    let boot_uuid = uuid(&boot_part)?;
    let mut fstab = String::from("# <file system> <dir> <type> <options> <dump> <pass>\n");
    fstab += &format!("UUID={fs_uuid} / btrfs rw,{BTRFS_OPTS} 0 0\n");
    for (sv, dir) in [("@home", "/home"), ("@var_log", "/var/log"), ("@pkg", "/var/cache/pacman"), ("@snapshots", "/.snapshots")] {
        fstab += &format!("UUID={fs_uuid} {dir} btrfs subvol={sv},{BTRFS_OPTS} 0 0\n");
    }
    fstab += &format!("UUID={boot_uuid} /boot vfat rw,fmask=0077,dmask=0077 0 2\n");
    if let Some(esp) = &plan.reused_esp {
        fstab += &format!("UUID={} /efi vfat rw,fmask=0077,dmask=0077 0 2\n", uuid(esp)?);
    }
    write(&root, "etc/fstab", &fstab)?;
    if cfg.encrypt {
        let luks = sh("cryptsetup", &["luksUUID", &root_part], None)?.trim().to_string();
        // The initramfs (sd-encrypt) asks for the passphrase; the root is the only encrypted volume.
        write(&root, "etc/crypttab.initramfs", &format!("{MAPPER} UUID={luks} none luks,discard\n"))?;
        write(&root, "etc/crypttab", "# The root is unlocked in the initramfs: /etc/crypttab.initramfs.\n")?;
        write(&root, "etc/mkinitcpio.conf.d/iskra-install.conf", "# Unlock the LUKS2 root (iskra-install).\nHOOKS=(${HOOKS[@]/block/block sd-encrypt})\n")?;
    }
    let console = KEYMAPS.iter().find(|k| k.0 == cfg.keymap).map_or("us", |k| k.1);
    write(&root, "etc/locale.conf", &format!("LANG={}\n", cfg.language))?;
    write(&root, "etc/vconsole.conf", &format!("KEYMAP={console}\n"))?;
    write(&root, "etc/hostname", &format!("{}\n", cfg.hostname))?;
    write(&root, "etc/skel/.config/cosmic/com.system76.CosmicComp/v1/xkb_config", &xkb_config(&cfg.keymap))?;
    // A login with the password (the live medium logs in by itself): cosmic-greeter, as the image's
    // own greetd config has it, but without the autologin.
    write(&root, "etc/greetd/config.toml", "[terminal]\nvt = 1\n\n[default_session]\ncommand = \"cosmic-greeter-start\"\nuser = \"cosmic-greeter\"\n")?;
    let _ = fs::remove_file(format!("{root}/etc/localtime"));
    std::os::unix::fs::symlink(format!("/usr/share/zoneinfo/{}", cfg.timezone), format!("{root}/etc/localtime")).map_err(err)?;
    for f in ["usr/share/applications/org.iskra.Install.desktop", "etc/systemd/system/multi-user.target.wants/iskra-live.service", "etc/machine-id"] {
        let _ = fs::remove_file(format!("{root}/{f}"));
    }

    chroot_mounts(&root)?;
    // The live user "iskra" goes (its home was the live medium's); the new one gets a fresh home.
    let _ = chroot(&root, &["userdel", "iskra"], None);
    let mut add = vec!["useradd", "-m", "-G", "wheel,iskra-agent", "-s", "/bin/bash"];
    if !cfg.full_name.trim().is_empty() {
        add.extend(["-c", cfg.full_name.trim()]);
    }
    add.push(&cfg.user);
    chroot(&root, &add, None)?;
    chroot(&root, &["chpasswd"], Some(&format!("{}:{}\n", cfg.user, cfg.password)))?;
    // The login screen shows a user's wallpaper from what cosmic-bg noted in their last session (per
    // screen name), and COSMIC's own picture before the first one. The live session ran on this
    // PC's screens, so its note goes to the new user: Iskra's wallpaper at the very first login.
    let note = ".local/state/cosmic/com.system76.CosmicBackground/v1/wallpapers";
    if let Ok(text) = fs::read_to_string(format!("/home/iskra/{note}")) {
        let rel = format!("home/{}/{note}", cfg.user);
        write(&root, &rel, &text)?;
        chroot(&root, &["chown", "-R", &format!("{0}:{0}", cfg.user), &format!("/home/{}/.local", cfg.user)], None)?;
    }
    if let Some(toml) = ai_toml(&cfg) {
        let rel = format!("home/{}/.config/iskra", cfg.user);
        write(&root, &format!("{rel}/ai.toml"), toml)?;
        let dir = format!("/{rel}");
        chroot(&root, &["chown", "-R", &format!("{0}:{0}", cfg.user), &dir], None)?;
        chroot(&root, &["chmod", "600", &format!("{dir}/ai.toml")], None)?;
    }
    if !cfg.bring.is_empty() {
        step("bring", 0.0);
        bring(cfg, &root, &mut |f| step("bring", f))?;
    }
    chroot(&root, &["systemd-machine-id-setup"], None)?;
    // The panel's clock adds a fixed offset (iskra-desktop: /etc/iskra/utc-offset): the zone's now.
    let offset = chroot(&root, &["date", "+%:z"], None)?;
    write(&root, "etc/iskra/utc-offset", &format!("{}\n", offset.trim()))?;
    chroot(&root, &["mkinitcpio", "-P"], None)?;

    step("bootloader", 0.0);
    let mut bootctl = vec!["bootctl", "install"];
    if plan.reused_esp.is_some() {
        bootctl.extend(["--esp-path=/efi", "--boot-path=/boot"]);
    } else {
        bootctl.push("--esp-path=/boot");
    }
    // On a PC this also puts "Linux Boot Manager" first in the firmware's boot order.
    if !Path::new("/sys/firmware/efi/efivars").is_dir() {
        bootctl.push("--no-variables");
    }
    chroot(&root, &bootctl, None)?;
    let loader_dir = if plan.reused_esp.is_some() { "efi" } else { "boot" };
    // With another system on the disk, show the menu (systemd-boot lists Windows by itself).
    write(&root, &format!("{loader_dir}/loader/loader.conf"), if plan.alongside { "timeout 5\n" } else { "timeout 0\n" })?;
    // UTM/QEMU's virtio GPU: the full Retina size, for sharp text. Not on a PC.
    let video = if sh("systemd-detect-virt", &["--vm", "--quiet"], None).is_ok() { " video=Virtual-1:2560x1600@60" } else { "" };
    // The passphrase prompt goes to /dev/console: on arm64 (ACPI SPCR) that is the serial port
    // unless told otherwise, which leaves the screen black. There is no plymouth.
    let console = if cfg.encrypt { "console=tty1 " } else { "" };
    // Wait at the passphrase prompt as long as it takes: the initramfs otherwise gives up on the
    // root device after 90 s and drops to an emergency shell nobody can use (root is locked).
    let wait = if cfg.encrypt { ",x-systemd.device-timeout=0" } else { "" };
    write(
        &root,
        "boot/loader/entries/iskra.conf",
        &format!(
            "title Iskra Linux\n{}\nsort-key iskra\noptions {console}root=UUID={fs_uuid} rootflags=subvol=@{wait} rw quiet loglevel=3 vt.global_cursor_default=0{video}\n",
            kernel_lines.join("\n")
        ),
    )?;

    // Graphics drivers for this PC's GPUs (apps/iskra-hw, docs/GPU.md): NVIDIA's driver from the
    // image's offline cache, its kernel parameters and early KMS. Not fatal: iskra-hw.service retries at first boot.
    if Path::new(&format!("{root}/usr/bin/iskra-hw")).exists() {
        if let Err(e) = chroot(&root, &["iskra-hw", "apply"], None) {
            eprintln!("iskra-install: drivers: {e}");
        }
    }

    // Secure Boot (docs/SECURE-BOOT.md), on a PC: a key of this computer's own signs systemd-boot
    // and the kernel, and shim (signed by Microsoft) starts them. With Secure Boot on, the key is
    // queued for MokManager, which asks for MOK_CODE once at the next start; the window shows it.
    let _ = fs::remove_file(MOK_CODE);
    if Path::new(&format!("{root}/usr/share/iskra/secureboot/shimx64.efi")).exists() {
        chroot(&root, &["iskra-secureboot", "setup"], None)?;
        if secure_boot_on() {
            let code = sh("iskra-secureboot", &["enroll", &format!("{root}/etc/iskra/secureboot/db.der")], None)?;
            fs::write(MOK_CODE, code.trim()).map_err(|e| format!("{MOK_CODE}: {e}"))?;
        }
    }

    // Snapshot 1, "as installed", with its boot entry (iskra-snap, docs/ROLLBACK.md).
    step("snapshot", 0.0);
    chroot(&root, &["iskra-snap", "create", "--desc", "as installed"], None)?;
    let _ = chroot(&root, &["umount", "/run/iskra-snap/top"], None);

    step("finish", 0.0);
    let _ = sh("sync", &[], None);
    step("finish", 1.0);
    Ok(())
}

/// The firmware's SecureBoot variable: 4 bytes of attributes, then 1 when Secure Boot is on.
fn secure_boot_on() -> bool {
    fs::read("/sys/firmware/efi/efivars/SecureBoot-8be4df61-93ca-11d2-aa0d-00e098032b8c").is_ok_and(|v| v.get(4) == Some(&1))
}

/// The user's home folder for a Windows one, in the system's language, as xdg-user-dirs names them.
pub fn home_folder<'a>(name: &'a str, language: &str) -> &'a str {
    if !language.starts_with("pl") {
        return name;
    }
    match name {
        "Desktop" => "Pulpit",
        "Documents" => "Dokumenty",
        "Downloads" => "Pobrane",
        "Music" => "Muzyka",
        "Pictures" => "Obrazy",
        "Videos" => "Wideo",
        n => n,
    }
}

/// Copy the chosen Windows folders into the new home, from the partition mounted read-only.
/// A file that cannot be read is skipped, not fatal: the install is not lost over one file.
fn bring(cfg: &Config, root: &str, on: &mut dyn FnMut(f32)) -> R<()> {
    let home = format!("{root}/home/{}", cfg.user);
    let skipped = windows::with_mounted(&cfg.bring_from, |win| {
        let mut skipped = 0;
        let mut used: Vec<String> = vec![];
        for (i, b) in cfg.bring.iter().enumerate() {
            on(i as f32 / cfg.bring.len() as f32);
            let mut parts = b.rsplit('/');
            let (name, user) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
            // A second Windows user's Documents goes next to the first's: "Dokumenty (Jan)".
            let mut to = home_folder(name, &cfg.language).to_string();
            if used.contains(&to) {
                to = format!("{to} ({user})");
            }
            used.push(to.clone());
            skipped += bring_tree(&win.join(b), Path::new(&format!("{home}/{to}")));
        }
        skipped
    })
    .ok_or_else(|| format!("{}: cannot be read (is Windows hibernated, or Fast Startup on?)", cfg.bring_from))?;
    if skipped > 0 {
        eprintln!("iskra-install: {skipped} Windows files could not be read and were skipped");
    }
    chroot(root, &["chown", "-R", &format!("{0}:{0}", cfg.user), &format!("/home/{}", cfg.user)], None)?;
    Ok(())
}

/// Copy a tree, not following links; returns how many entries could not be copied.
fn bring_tree(from: &Path, to: &Path) -> usize {
    let Ok(m) = fs::symlink_metadata(from) else { return 1 };
    if m.is_dir() {
        if fs::create_dir_all(to).is_err() {
            return 1;
        }
        let Ok(rd) = fs::read_dir(from) else { return 1 };
        rd.flatten().map(|e| bring_tree(&e.path(), &to.join(e.file_name()))).sum()
    } else if m.is_file() {
        usize::from(fs::copy(from, to).is_err())
    } else {
        0
    }
}

/// Unmount everything this installer mounted and close the LUKS volume.
pub fn cleanup() {
    for d in ["win", "root", "top", "srcboot", "src"] {
        let p = format!("{RUN}/{d}");
        if sh("umount", &["-R", &p], None).is_err() {
            let _ = sh("umount", &["-R", "-l", &p], None);
        }
    }
    if Path::new(&format!("/dev/mapper/{MAPPER}")).exists() {
        let _ = sh("cryptsetup", &["close", MAPPER], None);
    }
}

/// btrfs send | btrfs receive, counting the stream for progress (about `total` bytes).
fn send_receive(src: &str, dst: &str, total: u64, on: &mut dyn FnMut(f32)) -> R<()> {
    let mut send = Command::new("btrfs")
        .args(["send", "-q", "--compressed-data", src])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("btrfs send: {e}"))?;
    let mut recv = Command::new("btrfs")
        .args(["receive", "-q", dst])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("btrfs receive: {e}"))?;
    let (mut from, mut to) = (send.stdout.take().unwrap(), recv.stdin.take().unwrap());
    let mut buf = vec![0u8; 1 << 20];
    let (mut done, mut last) = (0u64, 0u32);
    let copied = loop {
        match from.read(&mut buf) {
            Ok(0) => break Ok(()),
            Ok(n) => {
                if let Err(e) = to.write_all(&buf[..n]) {
                    break Err(format!("btrfs receive: {e}"));
                }
                done += n as u64;
                let pm = (done * 1000 / total.max(1)).min(990) as u32;
                if pm != last {
                    last = pm;
                    on(pm as f32 / 1000.0);
                }
            }
            Err(e) => break Err(format!("btrfs send: {e}")),
        }
    };
    drop(to);
    let stderr = |c: &mut std::process::Child| {
        let mut s = String::new();
        c.stderr.take().map(|mut e| e.read_to_string(&mut s));
        s.trim().to_string()
    };
    let (s_ok, r_ok) = (send.wait().map_err(err)?.success(), recv.wait().map_err(err)?.success());
    copied?;
    if !s_ok {
        return Err(format!("btrfs send: {}", stderr(&mut send)));
    }
    if !r_ok {
        return Err(format!("btrfs receive: {}", stderr(&mut recv)));
    }
    Ok(())
}

/// "/dev/nvme0n1p5" → "5".
fn part_number(p: &str) -> &str {
    &p[p.trim_end_matches(|c: char| c.is_ascii_digit()).len()..]
}

/// The partition of `disk` that starts at sector `start`, once udev has made its node.
fn part_at(disk: &str, start: u64) -> R<String> {
    for _ in 0..50 {
        let v: Value = serde_json::from_str(&sh("sfdisk", &["-J", disk], None)?).map_err(err)?;
        let node = v["partitiontable"]["partitions"].as_array().into_iter().flatten().find(|p| num(&p["start"]) == start).map(|p| st(&p["node"]));
        if let Some(n) = node.filter(|n| Path::new(n).exists()) {
            return Ok(n);
        }
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
    Err(format!("{disk}: no partition at sector {start} after partitioning"))
}

fn format_fat(dev: &str, label: &[u8; 11]) -> R<()> {
    let mut f = fs::OpenOptions::new().read(true).write(true).open(dev).map_err(|e| format!("{dev}: {e}"))?;
    let id = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.subsec_nanos() ^ d.as_secs() as u32);
    let opts = fatfs::FormatVolumeOptions::new().fat_type(fatfs::FatType::Fat32).volume_label(*label).volume_id(id);
    fatfs::format_volume(&mut f, opts).map_err(|e| format!("formatting {dev}: {e}"))?;
    f.sync_all().map_err(err)
}

fn copy_tree(from: &Path, to: &Path, skip: &[&str]) -> R<()> {
    for e in fs::read_dir(from).map_err(|e| format!("{}: {e}", from.display()))?.flatten() {
        let name = e.file_name();
        if skip.iter().any(|s| name.to_string_lossy().eq_ignore_ascii_case(s)) {
            continue;
        }
        let (src, dst) = (e.path(), to.join(&name));
        if e.file_type().map_err(err)?.is_dir() {
            fs::create_dir_all(&dst).map_err(err)?;
            copy_tree(&src, &dst, &[])?;
        } else {
            fs::copy(&src, &dst).map_err(|e| format!("{}: {e}", dst.display()))?;
        }
    }
    Ok(())
}

fn chroot_mounts(root: &str) -> R<()> {
    sh("mount", &["-t", "proc", "proc", &format!("{root}/proc")], None)?;
    for d in ["sys", "dev"] {
        sh("mount", &["--rbind", &format!("/{d}"), &format!("{root}/{d}")], None)?;
        sh("mount", &["--make-rslave", &format!("{root}/{d}")], None)?;
    }
    for d in ["run", "tmp"] {
        sh("mount", &["-t", "tmpfs", "tmpfs", &format!("{root}/{d}")], None)?;
    }
    Ok(())
}

fn chroot(root: &str, args: &[&str], input: Option<&str>) -> R<String> {
    let mut all = vec![root];
    all.extend_from_slice(args);
    sh("chroot", &all, input)
}

fn write(root: &str, rel: &str, text: &str) -> R<()> {
    let p = Path::new(root).join(rel);
    if let Some(d) = p.parent() {
        fs::create_dir_all(d).map_err(err)?;
    }
    fs::write(&p, text).map_err(|e| format!("{}: {e}", p.display()))
}

fn mkdirs(dirs: &[&str]) -> R<()> {
    dirs.iter().try_for_each(|d| fs::create_dir_all(d).map_err(|e| format!("{d}: {e}")))
}

/// Run a command; `input` goes to its stdin. Errors carry its stderr.
fn sh(prog: &str, args: &[&str], input: Option<&str>) -> R<String> {
    let mut c = Command::new(prog)
        .args(args)
        .env("LC_ALL", "C")
        .env("PATH", "/usr/local/sbin:/usr/local/bin:/usr/bin")
        .stdin(if input.is_some() { Stdio::piped() } else { Stdio::null() })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("{prog}: {e}"))?;
    if let Some(i) = input {
        c.stdin.take().unwrap().write_all(i.as_bytes()).map_err(|e| format!("{prog}: {e}"))?;
    }
    let o = c.wait_with_output().map_err(|e| format!("{prog}: {e}"))?;
    if !o.status.success() {
        let shown: Vec<&str> = args.iter().map(|a| if a.contains('\n') { "…" } else { a }).collect();
        return Err(format!("{prog} {}: {}", shown.join(" "), String::from_utf8_lossy(&o.stderr).trim()));
    }
    Ok(String::from_utf8_lossy(&o.stdout).into_owned())
}

fn st(v: &Value) -> String {
    v.as_str().unwrap_or("").to_string()
}

/// lsblk gives numbers as numbers or strings, depending on its version.
fn num(v: &Value) -> u64 {
    v.as_u64().or_else(|| v.as_str().and_then(|s| s.parse().ok())).unwrap_or(0)
}

fn truthy(v: &Value) -> bool {
    v.as_bool().unwrap_or(false) || v.as_u64() == Some(1) || v.as_str() == Some("1")
}

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ai_toml_only_when_eu_only_is_ticked() {
        let mut c = Config::default();
        assert_eq!(ai_toml(&c), None);
        c.ai_eu_only = true;
        assert_eq!(ai_toml(&c), Some("[use]\neu_only = true\n"));
    }

    #[test]
    fn early_bits() {
        assert_eq!((part_number("/dev/nvme0n1p12"), part_number("/dev/vdb3")), ("12", "3"));
        assert_eq!((home_folder("Pictures", "pl_PL.UTF-8"), home_folder("Pictures", "en_US.UTF-8")), ("Obrazy", "Pictures"));
        let ok = Config { user: "ania".into(), password: "x".into(), bring_from: "/dev/sda3".into(), ..Default::default() }.filled();
        assert!(Config { bring: vec!["Users/Anna/Documents".into()], ..ok.clone() }.check().is_ok());
        assert!(Config { bring: vec!["Users/../../etc".into()], ..ok.clone() }.check().is_err());
        assert!(Config { bring: vec!["Windows/System32".into()], ..ok.clone() }.check().is_err());
        assert!(Config { bring: vec!["Users/A/Documents".into()], bring_from: String::new(), ..ok }.check().is_err());
        // A copy skips links (Windows' junctions loop back) and goes on past what it cannot read.
        let t = std::env::temp_dir().join(format!("iskra-bring-{}", std::process::id()));
        let _ = fs::remove_dir_all(&t);
        fs::create_dir_all(t.join("from/sub")).unwrap();
        fs::write(t.join("from/sub/a"), "a").unwrap();
        std::os::unix::fs::symlink("..", t.join("from/loop")).unwrap();
        assert_eq!(bring_tree(&t.join("from"), &t.join("to")), 0);
        assert_eq!(fs::read_to_string(t.join("to/sub/a")).unwrap(), "a");
        assert!(!t.join("to/loop").exists());
        assert_eq!(bring_tree(&t.join("missing"), &t.join("to2")), 1);
        fs::remove_dir_all(&t).unwrap();
    }

    #[test]
    fn sizes() {
        assert_eq!(size_text(272_629_760), "273 MB");
        assert_eq!(size_text(17_179_869_184), "17 GB");
    }

    #[test]
    fn gaps() {
        let gib = 2097152; // sectors
        // A blank 16 GiB disk: all of it after the first MiB, minus GPT's backup header.
        let total = 16 * gib;
        assert_eq!(largest_gap(total, vec![]), Some((2048, (total - 33 - 2048) / 2048 * 2048)));
        // ESP + Windows with 6 GiB left at the end: the gap starts where Windows ends.
        let used = vec![(2048, 204800), (206848, 9 * gib)];
        let (s, l) = largest_gap(total, used).unwrap();
        assert_eq!(s, 206848 + 9 * gib);
        assert!(l > 6 * gib && l < 7 * gib);
        // A hole in the middle wins when it is larger.
        assert_eq!(largest_gap(total, vec![(2048, gib), (4 * gib, 12 * gib - 2048 - 40)]), Some((2048 + gib, 4 * gib - 2048 - gib)));
        // A full disk has no gap.
        assert_eq!(largest_gap(total, vec![(2048, total - 2048 - 33)]), None);
    }

    #[test]
    fn quick_picks_only_an_obvious_disk() {
        let d = |path: &str, removable: bool, refused: bool| Disk {
            path: path.into(),
            model: String::new(),
            size: 64 << 30,
            removable,
            table: String::new(),
            parts: vec![],
            free: None,
            refused: refused.then(|| "live".into()),
            no_alongside: None,
        };
        // The live USB stick is refused; the laptop's NVMe is the one.
        assert_eq!(quick_disk(&[d("/dev/sda", true, true), d("/dev/nvme0n1", false, false)]).as_deref(), Some("/dev/nvme0n1"));
        // A usable USB disk next to it does not count against the internal one.
        assert_eq!(quick_disk(&[d("/dev/sdb", true, false), d("/dev/nvme0n1", false, false)]).as_deref(), Some("/dev/nvme0n1"));
        // Two internal disks: the user chooses.
        assert_eq!(quick_disk(&[d("/dev/nvme0n1", false, false), d("/dev/nvme1n1", false, false)]), None);
        // Only one usable disk at all, removable: that one.
        assert_eq!(quick_disk(&[d("/dev/sdb", true, false)]).as_deref(), Some("/dev/sdb"));
        assert_eq!(quick_disk(&[]), None);
    }

    #[test]
    fn checks() {
        let ok = Config { user: "ania".into(), password: "x".into(), ..Default::default() }.filled();
        assert!(ok.check().is_ok(), "{:?}", ok.check());
        assert_eq!(ok.timezone, "UTC");
        assert!(Config { user: "Ania".into(), ..ok.clone() }.check().is_err());
        assert!(Config { user: "root".into(), ..ok.clone() }.check().is_err());
        assert!(Config { hostname: "a b".into(), ..ok.clone() }.check().is_err());
        assert!(Config { encrypt: true, passphrase: "short".into(), ..ok.clone() }.check().is_err());
        assert!(Config { timezone: "../../etc/passwd".into(), ..ok.clone() }.check().is_err());
        let pl = Config { language: "pl_PL.UTF-8".into(), ..Default::default() }.filled();
        assert_eq!((pl.keymap.as_str(), pl.timezone.as_str()), ("pl", "Europe/Warsaw"));
    }
}
