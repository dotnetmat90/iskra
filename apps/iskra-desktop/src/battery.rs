//! The battery in the tray: `/sys/class/power_supply/BAT*`, read every 30 s (no daemon, no upower).
//! At 10% or less while discharging one notification goes out; at 5% or less the laptop sleeps.
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Battery {
    pub percent: u8,
    pub discharging: bool,
}

/// `ISKRA_BATTERY_DIR` replaces the sysfs folder, for tests only (a fake battery in a VM).
pub fn dir() -> (PathBuf, bool) {
    match std::env::var_os("ISKRA_BATTERY_DIR") {
        Some(d) => (d.into(), true),
        None => ("/sys/class/power_supply".into(), false),
    }
}

/// The first `BAT*` under `dir`, if the machine has one.
pub fn read(dir: &Path) -> Option<Battery> {
    let mut bats: Vec<PathBuf> = std::fs::read_dir(dir).ok()?.flatten().map(|e| e.path())
        .filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("BAT"))).collect();
    bats.sort();
    bats.into_iter().find_map(|b| {
        let get = |f: &str| std::fs::read_to_string(b.join(f)).ok().map(|s| s.trim().to_string());
        Some(Battery { percent: get("capacity")?.parse::<u8>().ok()?.min(100), discharging: get("status").as_deref() == Some("Discharging") })
    })
}

/// What was already done at this low level, so each happens once per discharge.
#[derive(Default)]
pub struct Alerts {
    warned: bool,
    slept: bool,
}

impl Alerts {
    /// (warn now, sleep now)
    pub fn step(&mut self, b: Battery) -> (bool, bool) {
        if !b.discharging || b.percent > 10 {
            *self = Self::default();
            return (false, false);
        }
        let warn = !std::mem::replace(&mut self.warned, true);
        let sleep = b.percent <= 5 && !std::mem::replace(&mut self.slept, true);
        (warn, sleep)
    }
}

/// One notification, over D-Bus (`busctl`, as quick.rs does for the backlight).
pub fn warn(percent: u8, polish: bool) {
    let (title, body) = if polish {
        ("Słaba bateria", format!("Zostało {percent}%. Podłącz ładowarkę."))
    } else {
        ("Battery low", format!("{percent}% left. Plug in the charger."))
    };
    let _ = Command::new("busctl")
        .args(["--user", "call", "org.freedesktop.Notifications", "/org/freedesktop/Notifications", "org.freedesktop.Notifications", "Notify",
            "susssasa{sv}i", "Iskra", "0", "battery-caution", title, &body, "0", "0", "-1"])
        .output();
}

pub fn suspend() {
    let _ = Command::new("sh").args(["-c", "loginctl lock-session; sleep 1; systemctl suspend"]).output();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fake(root: &Path, name: &str, capacity: &str, status: &str) {
        let d = root.join(name);
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("capacity"), format!("{capacity}\n")).unwrap();
        std::fs::write(d.join("status"), format!("{status}\n")).unwrap();
    }

    #[test]
    fn reads_the_first_battery_and_ignores_the_charger() {
        let root = std::env::temp_dir().join(format!("iskra-bat-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("AC")).unwrap();
        assert_eq!(read(&root), None);
        fake(&root, "BAT0", "9", "Discharging");
        assert_eq!(read(&root), Some(Battery { percent: 9, discharging: true }));
        fake(&root, "BAT0", "100", "Full");
        assert_eq!(read(&root), Some(Battery { percent: 100, discharging: false }));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn warns_once_at_10_and_sleeps_once_at_5() {
        let (mut a, b) = (Alerts::default(), |percent, discharging| Battery { percent, discharging });
        assert_eq!(a.step(b(40, true)), (false, false));
        assert_eq!(a.step(b(10, true)), (true, false));
        assert_eq!(a.step(b(9, true)), (false, false));
        assert_eq!(a.step(b(5, true)), (false, true));
        assert_eq!(a.step(b(4, true)), (false, false));
        assert_eq!(a.step(b(4, false)), (false, false)); // plugged in: starts over
        assert_eq!(a.step(b(4, true)), (true, true));
    }
}
