//! iskra-hw: the Drivers window (no arguments) or the CLI (the installer, the boot service,
//! iskra-agent, the launcher). See docs/GPU.md.

mod gui;
mod i18n;
mod power;

use iskra_hw::{self as hw, Gpu, Nvidia};
use serde_json::json;
use std::os::unix::process::CommandExt;
use std::process::Command;

const HELP: &str = "iskra-hw                          the Drivers window
iskra-hw detect                   the GPUs, the NVIDIA driver in use and what can be chosen (JSON)
iskra-hw plan [--nvidia proprietary|open]    the packages, kernel parameters and modules (JSON)
iskra-hw apply [--nvidia proprietary|open]   install them (root); says whether to reboot
iskra-hw boot                     at boot (iskra-hw.service): apply when the GPUs changed
iskra-hw power                    org.freedesktop.UPower's OnBattery (iskra-power.service)
iskra-hw run-dgpu COMMAND...      run an app on the discrete GPU (PRIME offload)
--pci 10de:2684,8086:a7a0         pretend these GPUs are present (testing)";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() {
        return gui::run();
    }
    if let Err(e) = cli(&args) {
        println!("{}", json!({ "error": e }));
        std::process::exit(1);
    }
}

fn flag<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).map(String::as_str)
}

fn cli(args: &[String]) -> hw::R<()> {
    let gpus = || match flag(args, "--pci") {
        Some(ids) => hw::fake(ids),
        None => Ok(hw::detect()),
    };
    let choice = || flag(args, "--nvidia").map(str::parse::<Nvidia>).transpose();
    match args[0].as_str() {
        "detect" => println!("{}", detect(&gpus()?)),
        "plan" => {
            let gpus = gpus()?;
            let c = choice()?.or_else(|| hw::state().nvidia);
            println!("{}", serde_json::to_string(&hw::plan(&gpus, c)).unwrap());
        }
        "apply" => {
            let gpus = gpus()?;
            let c = choice()?.or_else(|| hw::state().nvidia);
            let reboot = apply(&gpus, c)?;
            println!("{}", json!({ "ok": true, "reboot": reboot }));
        }
        "boot" => boot(&gpus()?)?,
        "power" => power::serve()?,
        "run-dgpu" => {
            let cmd = args.get(1).ok_or("run-dgpu needs a command")?;
            // A launcher's Exec line arrives as one argument: let sh split it.
            let mut c = if args.len() == 2 { Command::new("sh") } else { Command::new(cmd) };
            if args.len() == 2 { c.args(["-c", cmd]) } else { c.args(&args[2..]) };
            for (k, v) in dgpu_env() {
                c.env(k, v);
            }
            return Err(format!("{cmd}: {}", c.exec()));
        }
        "help" | "--help" | "-h" => println!("{HELP}"),
        other => return Err(format!("unknown command {other}\n{HELP}")),
    }
    Ok(())
}

/// The NVIDIA driver in effect: the user's choice, else what is installed.
fn current(gpus: &[Gpu]) -> Option<Nvidia> {
    hw::default_nvidia(gpus)?;
    hw::state().nvidia.or_else(|| Some(if installed("nvidia-utils") { Nvidia::Proprietary } else { Nvidia::Open }))
}

fn installed(pkg: &str) -> bool {
    Command::new("pacman").args(["-Q", pkg]).output().is_ok_and(|o| o.status.success())
}

pub fn detect(gpus: &[Gpu]) -> serde_json::Value {
    let version = hw::nvidia_version();
    let major = version.as_deref().and_then(|v| v.split('.').next()?.parse::<u32>().ok());
    json!({
        "gpus": gpus.iter().map(|g| json!({
            "slot": g.slot, "vendor": g.vendor_name(), "id": format!("{:04x}:{:04x}", g.vendor, g.device),
            "name": g.name, "driver": g.driver, "boot_vga": g.boot_vga, "nvidia_turing_plus": g.nvidia_turing_plus(),
        })).collect::<Vec<_>>(),
        "hybrid": hw::hybrid(gpus),
        "nvidia": hw::default_nvidia(gpus).map(|d| json!({
            "choice": current(gpus),
            "recommended": d,
            "proprietary_available": gpus.iter().any(Gpu::nvidia_turing_plus),
            "loaded_version": version,
            // cosmic-comp: GBM and explicit sync.
            "version_ok": major.map(|m| m >= hw::NVIDIA_MIN),
        })),
    })
}

fn apply(gpus: &[Gpu], choice: Option<Nvidia>) -> hw::R<bool> {
    let plan = hw::plan(gpus, choice);
    let reboot = hw::apply(&plan, &mut |l| eprintln!("iskra-hw: {l}"))?;
    hw::save_state(&hw::State { fingerprint: hw::fingerprint(gpus), nvidia: plan.nvidia.or(hw::state().nvidia) })?;
    Ok(reboot)
}

/// iskra-hw.service, before the login: note a hybrid for the launcher; when the GPUs differ
/// from the last boot (first boot, a new card, the disk in another PC), install their drivers
/// (NVIDIA's from the image's cache, offline) and reboot once into them.
fn boot(gpus: &[Gpu]) -> hw::R<()> {
    let _ = std::fs::create_dir_all("/run/iskra-hw");
    let _ = std::fs::write("/run/iskra-hw/gpus.json", detect(gpus).to_string());
    if hw::hybrid(gpus) {
        let _ = std::fs::write("/run/iskra-hw/dgpu", "");
    }
    // The live medium forgets everything at shutdown: it runs on the open drivers.
    if std::fs::read_to_string("/proc/cmdline").unwrap_or_default().split_whitespace().any(|w| w == "iskra.live") {
        return Ok(());
    }
    let state = hw::state();
    if state.fingerprint == hw::fingerprint(gpus) {
        return Ok(());
    }
    eprintln!("iskra-hw: GPUs now {} (were {:?})", hw::fingerprint(gpus), state.fingerprint);
    if apply(gpus, state.nvidia)? {
        eprintln!("iskra-hw: the graphics driver changed, rebooting into it");
        Command::new("systemctl").args(["--no-block", "reboot"]).status().map_err(|e| e.to_string())?;
    } else {
        // New hardware, same drivers: an initramfs for this PC (the image's is generic and big).
        Command::new("mkinitcpio").arg("-P").status().map_err(|e| format!("mkinitcpio: {e}"))?;
    }
    Ok(())
}

/// PRIME render offload: NVIDIA's driver reads its own variables, Mesa (nouveau/NVK, amdgpu)
/// DRI_PRIME (OpenGL and Vulkan).
fn dgpu_env() -> Vec<(&'static str, &'static str)> {
    if std::path::Path::new("/sys/module/nvidia_drm").exists() {
        vec![
            ("__NV_PRIME_RENDER_OFFLOAD", "1"),
            ("__GLX_VENDOR_LIBRARY_NAME", "nvidia"),
            ("__VK_LAYER_NV_optimus", "NVIDIA_only"),
            ("__EGL_VENDOR_LIBRARY_FILENAMES", "/usr/share/glvnd/egl_vendor.d/10_nvidia.json"),
        ]
    } else {
        vec![("DRI_PRIME", "1")]
    }
}
