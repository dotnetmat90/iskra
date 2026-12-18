//! T14.2: what the smart installer suggests, from rules alone: the same every time, with no
//! network and no model. Each choice carries a `Why` the window turns into one sentence. No AI
//! changes a choice (D11: no model on the stick yet).

use crate::detect::Detected;
use crate::windows::{Folder, Windows};
use crate::quick_disk;
use iskra_hw::Nvidia;
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layout {
    /// The disk has no other system: all of it.
    Whole,
    NextToWindows,
    ReplaceWindows,
}

/// Why a choice was made: the window says it in one sentence.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub enum Why {
    NoOtherSystem,
    /// Free space outside Windows, in bytes.
    WindowsHasRoom(u64),
    /// No room outside Windows; it has this much free inside (shrinking it would make room).
    WindowsNoRoom(u64),
    /// BitLocker: Windows stays as it is and none of its files can be brought over.
    BitLocker,
    /// Replacing Windows erases its files before they could be copied.
    ReplaceErases,
    NoFilesFound,
    /// The local model: a GPU that runs it (its name), or the memory (bytes).
    Gpu(String),
    Ram(u64),
    TooLittleRam(u64),
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Suggestion {
    pub disk: Option<String>,
    pub layout: Layout,
    pub layout_why: Why,
    /// The Windows on that disk, when there is one.
    pub windows: Option<Windows>,
    /// Folders to bring over (all ticked), and why there are none.
    pub bring: Vec<Folder>,
    pub bring_why: Option<Why>,
    /// The local model Settings › AI offers when AI is turned on (D6: downloaded then, not now).
    pub model: Option<String>,
    pub model_why: Why,
    pub nvidia: Option<Nvidia>,
    /// (what was used on Windows, its Iskra equivalent).
    pub apps: Vec<(String, String)>,
    /// The language Windows was in, as Iskra names it, when Iskra has it.
    pub language: Option<String>,
}

/// (part of an uninstall name, lower case; the Windows app; the Iskra one). Fixed.
pub const APPS: &[(&str, &str, &str)] = &[
    ("microsoft office", "Word", "Writer"),
    ("microsoft office", "Excel", "Grid"),
    ("microsoft office", "PowerPoint", "Stage"),
    ("microsoft 365", "Word", "Writer"),
    ("microsoft 365", "Excel", "Grid"),
    ("microsoft 365", "PowerPoint", "Stage"),
    ("libreoffice", "LibreOffice", "Writer, Grid, Stage"),
    ("google chrome", "Chrome", "Chromium"),
    ("microsoft edge", "Edge", "Chromium"),
    ("mozilla firefox", "Firefox", "Chromium"),
    ("steam", "Steam", "Steam"),
    ("adobe acrobat", "Acrobat Reader", "PDF"),
    ("foxit", "Foxit PDF", "PDF"),
    ("vlc media player", "VLC", "Player"),
    ("irfanview", "IrfanView", "Photos"),
];

/// The disk the suggestion is for: the one the user picked, else the obvious one.
pub fn suggest(d: &Detected, disk: Option<&str>) -> Suggestion {
    let disk = disk.map(String::from).or_else(|| quick_disk(&d.disks));
    let the_disk = d.disks.iter().find(|x| Some(&x.path) == disk.as_ref());
    let windows = d.windows.iter().find(|w| Some(&w.disk) == disk.as_ref()).cloned();
    let room = the_disk.and_then(|x| x.no_alongside.is_none().then(|| x.free.map_or(0, |f| f.1 * 512)));
    let (layout, layout_why) = match (&windows, room) {
        (None, _) => (Layout::Whole, Why::NoOtherSystem),
        (Some(w), Some(_)) if w.bitlocker => (Layout::NextToWindows, Why::BitLocker),
        (Some(_), Some(free)) => (Layout::NextToWindows, Why::WindowsHasRoom(free)),
        (Some(w), None) => (Layout::ReplaceWindows, if w.bitlocker { Why::BitLocker } else { Why::WindowsNoRoom(w.free) }),
    };
    let (bring, bring_why) = bring(windows.as_ref(), layout);
    let (model, model_why) = model(d);
    let apps = windows.as_ref().map_or(vec![], |w| apps(&w.apps));
    let language = windows.as_ref().and_then(|w| match w.language.split('-').next() {
        Some("pl") => Some("pl_PL.UTF-8".into()),
        Some("en") => Some("en_US.UTF-8".into()),
        _ => None,
    });
    Suggestion { disk, layout, layout_why, windows, bring, bring_why, model, model_why, nvidia: d.nvidia, apps, language }
}

/// The folders for a layout: all of them next to a readable Windows, else none and why.
pub fn bring(w: Option<&Windows>, layout: Layout) -> (Vec<Folder>, Option<Why>) {
    match (w, layout) {
        (None, _) => (vec![], None),
        (Some(w), _) if w.bitlocker => (vec![], Some(Why::BitLocker)),
        (Some(_), Layout::ReplaceWindows) => (vec![], Some(Why::ReplaceErases)),
        (Some(w), _) if w.folders.is_empty() => (vec![], Some(Why::NoFilesFound)),
        (Some(w), _) => (w.folders.clone(), None),
    }
}

/// Whether a layout is possible on this disk: next to Windows needs room outside it.
pub fn layout_possible(d: &Detected, disk: &str, l: Layout) -> bool {
    let has_win = d.windows.iter().any(|w| w.disk == disk);
    let room = d.disks.iter().find(|x| x.path == disk).is_some_and(|x| x.no_alongside.is_none());
    match l {
        Layout::Whole => !has_win,
        Layout::NextToWindows => has_win && room,
        Layout::ReplaceWindows => has_win,
    }
}

const GB: u64 = 1 << 30;

/// Qwen3.5-4B where a GPU or 16 GB runs it, 2B from 8 GB (as the PC reports it, a little under).
fn model(d: &Detected) -> (Option<String>, Why) {
    if let Some(g) = d.gpus.iter().find(|g| g.nvidia_turing_plus()) {
        return (Some("Qwen3.5-4B".into()), Why::Gpu(if g.name.is_empty() { "NVIDIA".into() } else { g.name.clone() }));
    }
    match d.ram {
        r if r >= 15 * GB => (Some("Qwen3.5-4B".into()), Why::Ram(r)),
        r if r >= 7 * GB => (Some("Qwen3.5-2B".into()), Why::Ram(r)),
        r => (None, Why::TooLittleRam(r)),
    }
}

/// The table's matches for Windows' installed programs, each once.
pub fn apps(installed: &[String]) -> Vec<(String, String)> {
    let mut v: Vec<(String, String)> = vec![];
    for (needle, win, iskra) in APPS {
        let hit = installed.iter().any(|a| {
            let a = a.to_lowercase();
            // "Steam" itself, not "Steamworks Common Redistributables".
            if *needle == "steam" { a == "steam" } else { a.contains(needle) }
        });
        if hit && !v.iter().any(|(w, _)| w == win) {
            v.push((win.to_string(), iskra.to_string()));
        }
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Disk, Part};
    use iskra_hw::Gpu;

    fn disk(path: &str, parts: Vec<Part>, free_gb: u64) -> Disk {
        Disk {
            path: path.into(),
            model: "NVMe".into(),
            size: 512 << 30,
            removable: false,
            table: if parts.is_empty() { String::new() } else { "gpt".into() },
            no_alongside: if parts.is_empty() { Some("the disk is empty".into()) } else if free_gb < 30 { Some("no room".into()) } else { None },
            free: Some((2048, free_gb << 21)),
            parts,
            refused: None,
        }
    }
    fn part(path: &str, fstype: &str, gb: u64) -> Part {
        Part { path: path.into(), size: gb << 30, fstype: fstype.into(), label: String::new(), esp: fstype == "vfat" }
    }
    fn win(part: &str, bitlocker: bool) -> Windows {
        Windows {
            part: part.into(),
            disk: "/dev/nvme0n1".into(),
            bitlocker,
            name: "Windows 11 Home".into(),
            language: "pl-PL".into(),
            free: 120 << 30,
            apps: if bitlocker { vec![] } else { vec!["Microsoft 365 - pl-pl".into(), "Steam".into(), "Steamworks Common Redistributables".into(), "Google Chrome".into(), "7-Zip".into()] },
            folders: if bitlocker { vec![] } else { vec![Folder { user: "Anna".into(), name: "Documents".into(), path: "Users/Anna/Documents".into(), size: 12 << 30 }] },
            ..Default::default()
        }
    }
    fn nvidia() -> Gpu {
        Gpu { slot: "0000:01:00.0".into(), vendor: 0x10de, device: 0x25a2, name: "GA107M [GeForce RTX 3050 Mobile]".into(), ..Default::default() }
    }
    fn windows_disk(free_gb: u64) -> Disk {
        disk("/dev/nvme0n1", vec![part("/dev/nvme0n1p1", "vfat", 0), part("/dev/nvme0n1p3", "ntfs", 400)], free_gb)
    }

    #[test]
    fn nvidia_gaming_pc() {
        let d = Detected { gpus: vec![nvidia()], nvidia: Some(Nvidia::Proprietary), ram: 16 << 30, disks: vec![windows_disk(100)], windows: vec![win("/dev/nvme0n1p3", false)], ..Default::default() };
        let s = suggest(&d, None);
        assert_eq!(s.disk.as_deref(), Some("/dev/nvme0n1"));
        assert_eq!((s.layout, s.layout_why), (Layout::NextToWindows, Why::WindowsHasRoom(100 << 30)));
        assert_eq!(s.model.as_deref(), Some("Qwen3.5-4B"));
        assert_eq!(s.model_why, Why::Gpu("GA107M [GeForce RTX 3050 Mobile]".into()));
        assert_eq!(s.nvidia, Some(Nvidia::Proprietary));
        assert_eq!(s.bring.len(), 1);
        assert_eq!(s.bring_why, None);
        let apps: Vec<(&str, &str)> = s.apps.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
        assert_eq!(apps, [("Word", "Writer"), ("Excel", "Grid"), ("PowerPoint", "Stage"), ("Chrome", "Chromium"), ("Steam", "Steam")]);
        assert_eq!(s.language.as_deref(), Some("pl_PL.UTF-8"));
    }

    #[test]
    fn thinkpad_with_8_gb_and_no_room() {
        // 7.6 GiB as the kernel reports 8 GB; Windows fills the disk.
        let d = Detected { ram: 7_990_000 * 1024, battery: true, disks: vec![windows_disk(2)], windows: vec![win("/dev/nvme0n1p3", false)], ..Default::default() };
        let s = suggest(&d, None);
        assert_eq!((s.layout, s.layout_why), (Layout::ReplaceWindows, Why::WindowsNoRoom(120 << 30)));
        assert_eq!((s.bring.len(), s.bring_why), (0, Some(Why::ReplaceErases)));
        assert_eq!((s.model.as_deref(), s.model_why), (Some("Qwen3.5-2B"), Why::Ram(7_990_000 * 1024)));
        assert_eq!(s.nvidia, None);
        assert!(!layout_possible(&d, "/dev/nvme0n1", Layout::NextToWindows));
    }

    #[test]
    fn bitlocker_pc() {
        let mut w = win("/dev/nvme0n1p3", true);
        w.language.clear();
        let d = Detected { ram: 32 << 30, disks: vec![windows_disk(80)], windows: vec![w], ..Default::default() };
        let s = suggest(&d, None);
        assert_eq!((s.layout, s.layout_why), (Layout::NextToWindows, Why::BitLocker));
        assert_eq!((s.bring.len(), s.bring_why), (0, Some(Why::BitLocker)));
        assert_eq!(s.apps, vec![]);
        assert_eq!(s.language, None);
        assert_eq!(s.model.as_deref(), Some("Qwen3.5-4B"));
        // With no room, replacing is the only way, and it says why nothing comes over.
        let d = Detected { disks: vec![windows_disk(1)], ..d };
        assert_eq!((suggest(&d, None).layout, suggest(&d, None).layout_why), (Layout::ReplaceWindows, Why::BitLocker));
    }

    #[test]
    fn the_demo_pc_parses() {
        let d: Detected = serde_json::from_str(include_str!("../data/demo-pc.json")).unwrap();
        let s = suggest(&d, None);
        assert_eq!((s.layout, s.model.as_deref(), s.bring.len(), s.language.as_deref()), (Layout::NextToWindows, Some("Qwen3.5-4B"), 3, Some("pl_PL.UTF-8")));
    }

    #[test]
    fn no_windows_pc() {
        let d = Detected { ram: 4 << 30, disks: vec![disk("/dev/sda", vec![], 0)], ..Default::default() };
        let s = suggest(&d, None);
        assert_eq!((s.disk.as_deref(), s.layout, s.layout_why), (Some("/dev/sda"), Layout::Whole, Why::NoOtherSystem));
        assert_eq!((s.bring.len(), s.bring_why, s.windows), (0, None, None));
        assert_eq!((s.model, s.model_why), (None, Why::TooLittleRam(4 << 30)));
        assert!(layout_possible(&d, "/dev/sda", Layout::Whole) && !layout_possible(&d, "/dev/sda", Layout::ReplaceWindows));
    }

    #[test]
    fn a_second_empty_disk_is_chosen_by_the_user() {
        // Two internal disks: none is guessed; picking the empty one leaves Windows alone.
        let d = Detected { disks: vec![windows_disk(0), disk("/dev/nvme1n1", vec![], 0)], windows: vec![win("/dev/nvme0n1p3", false)], ..Default::default() };
        assert_eq!(suggest(&d, None).disk, None);
        let s = suggest(&d, Some("/dev/nvme1n1"));
        assert_eq!((s.layout, s.windows), (Layout::Whole, None));
    }
}
