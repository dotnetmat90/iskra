//! The action centre's quick settings on Linux: Wi-Fi (NetworkManager), Bluetooth (rfkill),
//! do not disturb (cosmic-notifications' setting) and the screen's brightness (logind). Each is
//! None where the machine has no such thing.

use std::path::{Path, PathBuf};
use std::process::Command;

fn run(program: &str, args: &[&str]) -> Option<String> {
    let out = Command::new(program).args(args).output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
}

pub fn wifi() -> Option<bool> {
    run("nmcli", &["radio", "wifi"]).map(|s| s == "enabled")
}

pub fn set_wifi(on: bool) {
    run("nmcli", &["radio", "wifi", if on { "on" } else { "off" }]);
}

/// The first Bluetooth radio's rfkill entry.
fn bluetooth_radio() -> Option<PathBuf> {
    std::fs::read_dir("/sys/class/rfkill").ok()?.flatten().map(|e| e.path()).find(|p| {
        std::fs::read_to_string(p.join("type")).is_ok_and(|t| t.trim() == "bluetooth")
    })
}

pub fn bluetooth() -> Option<bool> {
    Some(std::fs::read_to_string(bluetooth_radio()?.join("soft")).ok()?.trim() == "0")
}

pub fn set_bluetooth(on: bool) {
    run("rfkill", &[if on { "unblock" } else { "block" }, "bluetooth"]);
}

fn dnd_file() -> PathBuf {
    let home = std::env::var("HOME").unwrap_or_default();
    Path::new(&home).join(".config/cosmic/com.system76.CosmicNotifications/v1/do_not_disturb")
}

pub fn dnd() -> bool {
    std::fs::read_to_string(dnd_file()).is_ok_and(|s| s.trim() == "true")
}

pub fn set_dnd(on: bool) {
    let file = dnd_file();
    let _ = std::fs::create_dir_all(file.parent().unwrap());
    let _ = std::fs::write(file, if on { "true" } else { "false" });
}

/// The first backlight: its name, and its brightness in % of its maximum.
pub fn brightness() -> Option<(String, u8)> {
    let dir = std::fs::read_dir("/sys/class/backlight").ok()?.flatten().next()?.path();
    let read = |f: &str| std::fs::read_to_string(dir.join(f)).ok()?.trim().parse::<u32>().ok();
    let (now, max) = (read("brightness")?, read("max_brightness")?.max(1));
    Some((dir.file_name()?.to_string_lossy().into_owned(), (now * 100 / max) as u8))
}

/// Through logind, which lets the session's user set it without root.
pub fn set_brightness(name: &str, percent: u8) {
    let dir = Path::new("/sys/class/backlight").join(name);
    let Some(max) = std::fs::read_to_string(dir.join("max_brightness")).ok().and_then(|s| s.trim().parse::<u32>().ok())
    else {
        return;
    };
    let value = (max * percent.max(1) as u32 / 100).to_string();
    run(
        "busctl",
        &["call", "org.freedesktop.login1", "/org/freedesktop/login1/session/auto", "org.freedesktop.login1.Session", "SetBrightness", "ssu", "backlight", name, &value],
    );
}
