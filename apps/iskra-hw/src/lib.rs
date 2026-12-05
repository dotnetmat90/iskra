//! iskra-hw: which graphics drivers this PC needs, from the GPUs' PCI IDs, and making it so.
//!
//! - AMD (amdgpu) and Intel (i915/xe): Mesa (radeonsi/RADV, iris/ANV), VA-API, firmware. Open, built
//!   into the image, nothing to choose.
//! - NVIDIA Turing (GTX 16xx, RTX 20xx) and newer: NVIDIA's driver (nvidia-open kernel module and
//!   nvidia-utils, early KMS, suspend services) by default, or nouveau + NVK (Mesa) if chosen.
//!   Older NVIDIA cards: nouveau + NVK only (Arch's NVIDIA driver supports Turing and newer).
//! - Hybrid laptops: the desktop stays on the integrated GPU (cosmic-comp takes the boot VGA one);
//!   apps can run on the discrete one with `iskra-hw run-dgpu`.
//!
//! The pure part (`plan`, `edit_options`, `initcpio_conf`) is unit-tested; `apply` runs pacman,
//! systemctl and mkinitcpio. See docs/GPU.md.

use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;
use std::process::Command;

pub const AMD: u16 = 0x1002;
pub const NVIDIA: u16 = 0x10de;
pub const INTEL: u16 = 0x8086;

/// NVIDIA's driver, as Arch packages it for the `linux` kernel.
pub const NVIDIA_PKGS: [&str; 2] = ["nvidia-open", "nvidia-utils"];
/// Kernel parameters iskra-hw owns: removed from the boot entries when not planned.
pub const MANAGED_PARAMS: [&str; 2] = ["nvidia_drm.modeset=1", "nvidia_drm.fbdev=1"];
pub const NVIDIA_SERVICES: [&str; 3] = ["nvidia-suspend.service", "nvidia-hibernate.service", "nvidia-resume.service"];
/// NVIDIA's packages, downloaded at image build time, so the driver installs offline.
pub const PKG_CACHE: &str = "/var/lib/iskra-hw/pkg";
pub const STATE: &str = "/var/lib/iskra-hw/state.json";
pub const INITCPIO_CONF: &str = "/etc/mkinitcpio.conf.d/iskra-hw.conf";
pub const ENTRIES: &str = "/boot/loader/entries";
/// Kept until mkinitcpio has finished: an apply cut short (power, a crash) redoes it next time.
// ponytail: a failed apply also leaves it, so the next one rebuilds the initramfs (and reboots at
// boot) once even if nothing changed; track the changes made if that ever bothers anyone.
pub const PENDING: &str = "/var/lib/iskra-hw/initramfs-pending";
/// cosmic-comp needs GBM and explicit sync (linux-drm-syncobj) from NVIDIA's driver: 560 or newer.
pub const NVIDIA_MIN: u32 = 560;

pub type R<T> = Result<T, String>;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Gpu {
    /// PCI address, e.g. 0000:01:00.0.
    pub slot: String,
    pub vendor: u16,
    pub device: u16,
    /// The one the firmware showed its screen on: the integrated GPU on a hybrid laptop.
    pub boot_vga: bool,
    /// The kernel driver bound to it now (amdgpu, nvidia, nouveau, i915, xe, virtio-pci, ...).
    pub driver: Option<String>,
    /// From the udev hardware database, e.g. "AD102 [GeForce RTX 4090]".
    pub name: String,
}

impl Gpu {
    pub fn vendor_name(&self) -> &'static str {
        match self.vendor {
            AMD => "AMD",
            NVIDIA => "NVIDIA",
            INTEL => "Intel",
            _ => "Other",
        }
    }

    /// NVIDIA Turing and newer: every one has a device ID from 0x1e00 up (TU102 is 0x1e02), every
    /// older one (Kepler, Maxwell, Pascal, Volta 0x1d81) is below. nvidia-open needs Turing (GSP).
    pub fn nvidia_turing_plus(&self) -> bool {
        self.vendor == NVIDIA && self.device >= 0x1e00
    }

    pub fn label(&self) -> String {
        let name = if self.name.is_empty() { format!("{:04x}:{:04x}", self.vendor, self.device) } else { self.name.clone() };
        format!("{} {name}", self.vendor_name())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Nvidia {
    /// nvidia-open + nvidia-utils.
    Proprietary,
    /// nouveau + NVK (Mesa).
    Open,
}

impl std::str::FromStr for Nvidia {
    type Err = String;
    fn from_str(s: &str) -> R<Self> {
        match s {
            "proprietary" | "nvidia" => Ok(Nvidia::Proprietary),
            "open" | "nouveau" => Ok(Nvidia::Open),
            _ => Err(format!("unknown NVIDIA driver {s} (proprietary or open)")),
        }
    }
}

/// What a PC needs. `apply` makes the system match it.
#[derive(Debug, Default, PartialEq, Eq, Serialize)]
pub struct Plan {
    pub packages: Vec<&'static str>,
    /// Must not be installed (NVIDIA's driver blacklists nouveau).
    pub remove: Vec<&'static str>,
    pub params: Vec<&'static str>,
    /// Loaded from the initramfs (early KMS).
    pub modules: Vec<&'static str>,
    pub services: Vec<&'static str>,
    /// The NVIDIA driver in effect, when there is an NVIDIA GPU.
    pub nvidia: Option<Nvidia>,
}

/// NVIDIA's driver where it runs (Turing and newer), else the open one.
pub fn default_nvidia(gpus: &[Gpu]) -> Option<Nvidia> {
    if !gpus.iter().any(|g| g.vendor == NVIDIA) {
        return None;
    }
    Some(if gpus.iter().any(Gpu::nvidia_turing_plus) { Nvidia::Proprietary } else { Nvidia::Open })
}

/// Whether the desktop runs on one GPU and apps can be sent to another.
pub fn hybrid(gpus: &[Gpu]) -> bool {
    gpus.len() > 1
}

pub fn plan(gpus: &[Gpu], choice: Option<Nvidia>) -> Plan {
    let mut p = Plan { packages: vec!["mesa"], ..Default::default() };
    let has = |v| gpus.iter().any(|g| g.vendor == v);
    if has(AMD) {
        // radeon firmware too: GCN 1/2 cards (amdgpu drives them since Linux 6.19) load it.
        p.packages.extend(["vulkan-radeon", "linux-firmware-amdgpu", "linux-firmware-radeon"]);
    }
    if has(INTEL) {
        // intel-media-driver: VA-API on Broadwell and newer.
        p.packages.extend(["vulkan-intel", "intel-media-driver", "linux-firmware-intel"]);
    }
    p.nvidia = match (choice, default_nvidia(gpus)) {
        (_, None) => None,
        // NVIDIA's driver only where it runs.
        (Some(Nvidia::Proprietary), Some(_)) if !gpus.iter().any(Gpu::nvidia_turing_plus) => Some(Nvidia::Open),
        (Some(c), Some(_)) => Some(c),
        (None, d) => d,
    };
    match p.nvidia {
        Some(Nvidia::Proprietary) => {
            p.packages.extend(NVIDIA_PKGS);
            p.params.extend(MANAGED_PARAMS);
            p.modules.extend(["nvidia", "nvidia_modeset", "nvidia_uvm", "nvidia_drm"]);
            p.services.extend(NVIDIA_SERVICES);
        }
        Some(Nvidia::Open) => {
            // GSP firmware: nouveau needs it on Turing and newer.
            p.packages.extend(["vulkan-nouveau", "linux-firmware-nvidia"]);
            p.remove.extend(NVIDIA_PKGS);
        }
        None => p.remove.extend(NVIDIA_PKGS),
    }
    p
}

/// A boot entry's options line with iskra-hw's parameters replaced by `params`.
pub fn edit_options(line: &str, params: &[&str]) -> String {
    let mut words: Vec<&str> = line.split_whitespace().filter(|w| !MANAGED_PARAMS.contains(w)).collect();
    words.extend(params);
    words.join(" ")
}

/// /etc/mkinitcpio.conf.d/iskra-hw.conf for a plan, or None for no file. Without the kms hook the
/// initramfs has no nouveau, so it cannot take the GPU before nvidia does.
pub fn initcpio_conf(plan: &Plan) -> Option<String> {
    (!plan.modules.is_empty()).then(|| {
        format!(
            "# iskra-hw: NVIDIA's driver from the initramfs (early KMS), no nouveau there.\nMODULES+=({})\nHOOKS=(${{HOOKS[@]/kms}})\n",
            plan.modules.join(" ")
        )
    })
}

/// Which GPUs a system has, as a string that changes when they do.
pub fn fingerprint(gpus: &[Gpu]) -> String {
    let mut ids: Vec<String> = gpus.iter().map(|g| format!("{:04x}:{:04x}", g.vendor, g.device)).collect();
    ids.sort();
    ids.join(",")
}

/// The display controllers (PCI class 0x03) in /sys, or the ones ISKRA_HW_PCI pretends (testing,
/// as --pci).
pub fn detect() -> Vec<Gpu> {
    if let Ok(ids) = std::env::var("ISKRA_HW_PCI") {
        return fake(&ids).unwrap_or_default();
    }
    let Ok(dir) = fs::read_dir("/sys/bus/pci/devices") else { return Vec::new() };
    let mut gpus: Vec<Gpu> = dir
        .flatten()
        .filter_map(|e| {
            let p = e.path();
            let read = |f: &str| fs::read_to_string(p.join(f)).ok().map(|s| s.trim().to_string());
            let hex = |f: &str| read(f).and_then(|s| u32::from_str_radix(s.trim_start_matches("0x"), 16).ok());
            if hex("class")? >> 16 != 0x03 {
                return None;
            }
            let slot = e.file_name().to_string_lossy().to_string();
            Some(Gpu {
                name: udev_name(&p),
                vendor: hex("vendor")? as u16,
                device: hex("device")? as u16,
                boot_vga: read("boot_vga").as_deref() == Some("1"),
                driver: fs::read_link(p.join("driver")).ok().and_then(|d| d.file_name().map(|n| n.to_string_lossy().to_string())),
                slot,
            })
        })
        .collect();
    gpus.sort_by(|a, b| b.boot_vga.cmp(&a.boot_vga).then(a.slot.cmp(&b.slot)));
    gpus
}

/// GPUs from "10de:2684,8086:9a49" (the first is the boot VGA): to try the logic on a VM.
pub fn fake(ids: &str) -> R<Vec<Gpu>> {
    ids.split(',')
        .enumerate()
        .map(|(i, id)| {
            let (v, d) = id.split_once(':').ok_or(format!("bad PCI ID {id}"))?;
            let h = |s: &str| u16::from_str_radix(s, 16).map_err(|e| format!("bad PCI ID {id}: {e}"));
            Ok(Gpu { slot: format!("fake:{i}"), vendor: h(v)?, device: h(d)?, boot_vga: i == 0, ..Default::default() })
        })
        .collect()
}

fn udev_name(sys: &Path) -> String {
    let out = Command::new("udevadm").args(["info", "-q", "property", "-p"]).arg(sys).output();
    let text = out.map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default();
    text.lines().find_map(|l| l.strip_prefix("ID_MODEL_FROM_DATABASE=")).unwrap_or("").to_string()
}

/// The loaded NVIDIA kernel driver's version (e.g. 620.85.02).
pub fn nvidia_version() -> Option<String> {
    fs::read_to_string("/sys/module/nvidia/version").ok().map(|s| s.trim().to_string())
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct State {
    /// The GPUs last applied for.
    pub fingerprint: String,
    /// The user's NVIDIA choice, kept across boots.
    pub nvidia: Option<Nvidia>,
}

pub fn state() -> State {
    fs::read_to_string(STATE).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}

pub fn save_state(s: &State) -> R<()> {
    fs::create_dir_all("/var/lib/iskra-hw").map_err(|e| e.to_string())?;
    fs::write(STATE, serde_json::to_string(s).unwrap()).map_err(|e| format!("{STATE}: {e}"))
}

/// Which of `pkgs` are not installed (pacman -T: the unsatisfied ones).
fn missing(pkgs: &[&str]) -> R<Vec<String>> {
    if pkgs.is_empty() {
        return Ok(Vec::new());
    }
    let out = Command::new("pacman").arg("-T").args(pkgs).output().map_err(|e| format!("pacman: {e}"))?;
    Ok(String::from_utf8_lossy(&out.stdout).lines().map(str::to_string).collect())
}

fn run(cmd: &str, args: &[&str], log: &mut dyn FnMut(&str)) -> R<()> {
    log(&format!("$ {cmd} {}", args.join(" ")));
    let out = Command::new(cmd).args(args).output().map_err(|e| format!("{cmd}: {e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        Err(format!("{cmd} {}: {}", args.first().unwrap_or(&""), String::from_utf8_lossy(&out.stderr).trim()))
    }
}

/// Make the system match `plan`. Returns whether a reboot is needed (the kernel driver changed).
pub fn apply(plan: &Plan, log: &mut dyn FnMut(&str)) -> R<bool> {
    let mut reboot = Path::new(PENDING).exists();
    let _ = fs::create_dir_all("/var/lib/iskra-hw");
    let _ = fs::write(PENDING, "");
    let add = missing(&plan.packages)?;
    if !add.is_empty() {
        // The image's cache first (offline), then the mirrors. No -y: a newer nvidia-open than
        // the installed kernel would not load; `pacman -Syu` first if this fails.
        let mut args = vec!["-S", "--needed", "--noconfirm", "--cachedir", "/var/cache/pacman/pkg", "--cachedir", PKG_CACHE];
        args.extend(add.iter().map(String::as_str));
        run("pacman", &args, log).map_err(|e| format!("{e}\n(offline? connect to the internet, run `sudo pacman -Syu` and try again)"))?;
        reboot |= add.iter().any(|p| NVIDIA_PKGS.contains(&p.as_str()));
    }
    let missing_remove = missing(&plan.remove)?;
    let drop: Vec<&str> = plan.remove.iter().copied().filter(|p| !missing_remove.iter().any(|m| m == p)).collect();
    if !drop.is_empty() {
        for s in NVIDIA_SERVICES {
            let _ = run("systemctl", &["disable", s], log);
        }
        let mut args = vec!["-Rns", "--noconfirm"];
        args.extend(&drop);
        run("pacman", &args, log)?;
        reboot = true;
    }
    if !plan.services.is_empty() {
        let mut args = vec!["enable"];
        args.extend(&plan.services);
        run("systemctl", &args, log)?;
    }

    let want = initcpio_conf(plan);
    if fs::read_to_string(INITCPIO_CONF).ok() != want {
        match &want {
            Some(text) => fs::write(INITCPIO_CONF, text).map_err(|e| format!("{INITCPIO_CONF}: {e}"))?,
            None => fs::remove_file(INITCPIO_CONF).map_err(|e| format!("{INITCPIO_CONF}: {e}"))?,
        }
        log(&format!("{INITCPIO_CONF}: {}", if want.is_some() { "written" } else { "removed" }));
        reboot = true;
    }

    for entry in fs::read_dir(ENTRIES).into_iter().flatten().flatten() {
        let path = entry.path();
        let Ok(text) = fs::read_to_string(&path) else { continue };
        let new: String = text
            .lines()
            .map(|l| match l.strip_prefix("options ") {
                Some(rest) => format!("options {}\n", edit_options(rest, &plan.params)),
                None => format!("{l}\n"),
            })
            .collect();
        if new != text {
            fs::write(&path, new).map_err(|e| format!("{}: {e}", path.display()))?;
            log(&format!("{}: kernel parameters updated", path.display()));
            reboot = true;
        }
    }
    if reboot {
        run("mkinitcpio", &["-P"], log)?;
    }
    let _ = fs::remove_file(PENDING);
    Ok(reboot)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn g(ids: &str) -> Vec<Gpu> {
        fake(ids).unwrap()
    }

    // Real IDs (pci.ids): every NVIDIA generation either side of Turing.
    const TURING_PLUS: &[(u16, &str)] = &[
        (0x2b85, "RTX 5090 (Blackwell)"),
        (0x2d04, "RTX 5060 Ti (Blackwell)"),
        (0x2684, "RTX 4090 (Ada)"),
        (0x28e0, "RTX 4060 Laptop (Ada)"),
        (0x2206, "RTX 3080 (Ampere)"),
        (0x25a2, "RTX 3050 Mobile (Ampere)"),
        (0x20b0, "A100 (Ampere)"),
        (0x1e04, "RTX 2080 Ti (Turing)"),
        (0x1e02, "TITAN RTX (Turing)"),
        (0x1f08, "RTX 2060 (Turing)"),
        (0x2182, "GTX 1660 Ti (Turing)"),
        (0x1f82, "GTX 1650 (Turing)"),
        (0x1fb8, "Quadro T2000 Mobile (Turing)"),
    ];
    const OLDER: &[(u16, &str)] = &[
        (0x1d81, "TITAN V (Volta)"),
        (0x1b06, "GTX 1080 Ti (Pascal)"),
        (0x1c82, "GTX 1050 Ti (Pascal)"),
        (0x1d10, "MX150 (Pascal)"),
        (0x13c2, "GTX 970 (Maxwell)"),
        (0x1380, "GTX 750 Ti (Maxwell)"),
        (0x1180, "GTX 680 (Kepler)"),
        (0x128b, "GT 710 (Kepler)"),
        (0x0a65, "GT 210 (Tesla)"),
    ];

    #[test]
    fn nvidia_generations() {
        for (id, name) in TURING_PLUS {
            assert!(g(&format!("10de:{id:04x}"))[0].nvidia_turing_plus(), "{name}");
            assert_eq!(plan(&g(&format!("10de:{id:04x}")), None).nvidia, Some(Nvidia::Proprietary), "{name}");
        }
        for (id, name) in OLDER {
            assert!(!g(&format!("10de:{id:04x}"))[0].nvidia_turing_plus(), "{name}");
            // Even when asked for: Arch's NVIDIA driver does not run there.
            assert_eq!(plan(&g(&format!("10de:{id:04x}")), Some(Nvidia::Proprietary)).nvidia, Some(Nvidia::Open), "{name}");
        }
        // AMD and Intel IDs are never NVIDIA Turing.
        assert!(!g("1002:744c")[0].nvidia_turing_plus());
    }

    #[test]
    fn nvidia_proprietary() {
        let p = plan(&g("10de:2684"), None);
        assert_eq!(p.packages, ["mesa", "nvidia-open", "nvidia-utils"]);
        assert_eq!(p.params, ["nvidia_drm.modeset=1", "nvidia_drm.fbdev=1"]);
        assert_eq!(p.modules, ["nvidia", "nvidia_modeset", "nvidia_uvm", "nvidia_drm"]);
        assert_eq!(p.services, NVIDIA_SERVICES);
        assert!(p.remove.is_empty());
        let conf = initcpio_conf(&p).unwrap();
        assert!(conf.contains("MODULES+=(nvidia nvidia_modeset nvidia_uvm nvidia_drm)"));
        assert!(conf.contains("HOOKS=(${HOOKS[@]/kms})"));
    }

    #[test]
    fn nvidia_open() {
        for ids in ["10de:2684", "10de:1b06"] {
            let p = plan(&g(ids), Some(Nvidia::Open));
            assert_eq!(p.packages, ["mesa", "vulkan-nouveau", "linux-firmware-nvidia"]);
            assert_eq!(p.remove, NVIDIA_PKGS);
            assert!(p.params.is_empty() && p.modules.is_empty() && p.services.is_empty());
            assert_eq!(initcpio_conf(&p), None);
        }
    }

    #[test]
    fn amd_and_intel() {
        // RX 7900 XTX, RX 6800, Vega 64, R9 290 (GCN 2), Radeon 780M.
        for id in ["744c", "73bf", "687f", "67b1", "15bf"] {
            let p = plan(&g(&format!("1002:{id}")), Some(Nvidia::Proprietary));
            assert_eq!(p.packages, ["mesa", "vulkan-radeon", "linux-firmware-amdgpu", "linux-firmware-radeon"]);
            assert_eq!(p.nvidia, None);
            assert_eq!(p.remove, NVIDIA_PKGS, "a disk moved from an NVIDIA PC drops its driver");
            assert!(p.params.is_empty());
        }
        // UHD 620, Iris Xe, Arc A770.
        for id in ["5917", "9a49", "56a0"] {
            let p = plan(&g(&format!("8086:{id}")), None);
            assert_eq!(p.packages, ["mesa", "vulkan-intel", "intel-media-driver", "linux-firmware-intel"]);
        }
    }

    #[test]
    fn hybrid_laptops() {
        // Intel iGPU + RTX 4060 Laptop: both stacks, NVIDIA's driver, the desktop on Intel.
        let gpus = g("8086:a7a0,10de:28e0");
        assert!(hybrid(&gpus) && gpus[0].boot_vga && !gpus[1].boot_vga);
        let p = plan(&gpus, None);
        assert_eq!(p.packages, ["mesa", "vulkan-intel", "intel-media-driver", "linux-firmware-intel", "nvidia-open", "nvidia-utils"]);
        assert_eq!(p.nvidia, Some(Nvidia::Proprietary));
        // AMD APU + GTX 1650 Mobile, open driver chosen.
        let p = plan(&g("1002:1638,10de:1f99"), Some(Nvidia::Open));
        assert_eq!(p.packages, ["mesa", "vulkan-radeon", "linux-firmware-amdgpu", "linux-firmware-radeon", "vulkan-nouveau", "linux-firmware-nvidia"]);
        // A VM: no vendor drivers, nothing to choose.
        let p = plan(&g("1af4:1050"), None);
        assert_eq!(p.packages, ["mesa"]);
        assert!(!hybrid(&g("1af4:1050")));
    }

    #[test]
    fn kernel_parameters() {
        let base = "root=UUID=x rw quiet";
        let on = edit_options(base, &MANAGED_PARAMS);
        assert_eq!(on, "root=UUID=x rw quiet nvidia_drm.modeset=1 nvidia_drm.fbdev=1");
        assert_eq!(edit_options(&on, &MANAGED_PARAMS), on, "idempotent");
        assert_eq!(edit_options(&on, &[]), base);
    }

    #[test]
    fn fingerprints_and_parsing() {
        assert_eq!(fingerprint(&g("10de:2684,8086:a7a0")), fingerprint(&g("8086:a7a0,10de:2684")));
        assert_ne!(fingerprint(&g("10de:2684")), fingerprint(&g("10de:2685")));
        assert!(fake("10de").is_err() && fake("zz:1").is_err());
        assert_eq!("nouveau".parse::<Nvidia>(), Ok(Nvidia::Open));
    }
}
