//! T14.1: everything the installer can find out about this PC before it asks anything.
//! `iskra-install detect --json` prints it. Mounting Windows needs root: as a user, the Windows
//! partitions are still listed by type (NTFS, BitLocker), just not looked into.

use crate::windows::{self, Windows};
use crate::{detected_timezone, disks, Disk};
use iskra_hw::{Gpu, Nvidia};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Detected {
    pub gpus: Vec<Gpu>,
    /// The NVIDIA driver iskra-hw installs: proprietary (Turing and newer) or open.
    pub nvidia: Option<Nvidia>,
    /// Memory in bytes.
    pub ram: u64,
    pub battery: bool,
    pub disks: Vec<Disk>,
    pub windows: Vec<Windows>,
    pub timezone: Option<String>,
    /// How long detecting took.
    pub millis: u64,
}

pub fn detect() -> Detected {
    // ponytail: a stand-in PC from a file, for screenshots and agent tests (data/demo-pc.json).
    if let Some(d) = std::env::var("ISKRA_INSTALL_DETECTED").ok().and_then(|p| fs::read(p).ok()).and_then(|b| serde_json::from_slice(&b).ok()) {
        return d;
    }
    let t = std::time::Instant::now();
    let gpus = iskra_hw::detect();
    let disks = disks().unwrap_or_default();
    let root = Path::new("/");
    let windows = if is_root() { windows::find(&disks) } else { listed_only(&disks) };
    Detected {
        nvidia: iskra_hw::default_nvidia(&gpus),
        gpus,
        ram: ram(root),
        battery: battery(root),
        windows,
        disks,
        timezone: detected_timezone(),
        millis: t.elapsed().as_millis() as u64,
    }
}

fn is_root() -> bool {
    fs::read_to_string("/proc/self/status").unwrap_or_default().lines().any(|l| l.starts_with("Uid:\t0\t"))
}

/// Without root: the partitions that look like Windows, unread.
fn listed_only(disks: &[Disk]) -> Vec<Windows> {
    let mut v = vec![];
    for d in disks {
        for p in d.parts.iter().filter(|p| p.fstype == "ntfs" || p.fstype == "BitLocker") {
            if p.fstype == "BitLocker" || p.size > 20_000_000_000 {
                v.push(Windows { part: p.path.clone(), disk: d.path.clone(), size: p.size, bitlocker: p.fstype == "BitLocker", error: Some("not read: needs root".into()), ..Default::default() });
            }
        }
    }
    v
}

/// MemTotal, in bytes, from `root`/proc/meminfo.
pub fn ram(root: &Path) -> u64 {
    let m = fs::read_to_string(root.join("proc/meminfo")).unwrap_or_default();
    m.lines().find_map(|l| l.strip_prefix("MemTotal:")).and_then(|v| v.trim().trim_end_matches("kB").trim().parse::<u64>().ok()).map_or(0, |kb| kb * 1024)
}

/// Whether `root`/sys/class/power_supply has a battery (a laptop).
pub fn battery(root: &Path) -> bool {
    let Ok(d) = fs::read_dir(root.join("sys/class/power_supply")) else { return false };
    d.flatten().any(|e| fs::read_to_string(e.path().join("type")).is_ok_and(|t| t.trim() == "Battery"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fake_tree() {
        let root = std::env::temp_dir().join(format!("iskra-detect-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        assert_eq!((ram(&root), battery(&root)), (0, false));
        fs::create_dir_all(root.join("proc")).unwrap();
        fs::write(root.join("proc/meminfo"), "MemTotal:        7990000 kB\nMemFree:  100 kB\n").unwrap();
        for (n, t) in [("AC", "Mains"), ("BAT0", "Battery")] {
            fs::create_dir_all(root.join("sys/class/power_supply").join(n)).unwrap();
            fs::write(root.join("sys/class/power_supply").join(n).join("type"), format!("{t}\n")).unwrap();
        }
        assert_eq!((ram(&root), battery(&root)), (7990000 * 1024, true));
        fs::remove_dir_all(&root).unwrap();
    }
}
