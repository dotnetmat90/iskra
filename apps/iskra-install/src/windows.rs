//! What is on a Windows partition, read-only: its version, language, free space, the apps it has
//! installed and the user folders worth bringing over. Shared by the smart installer (P14) and
//! Ghost Move (P10 G2). The partition is only ever mounted `ro` (ntfs3); nothing here writes to it.
//! The registry hives are parsed in Rust (nt-hive), never by a C tool.

use crate::{sh, Disk, R};
use nt_hive::{Hive, KeyNode};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;

/// Where a Windows partition is mounted while it is read.
pub const MNT: &str = "/run/iskra-install/win";

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Windows {
    /// The partition, e.g. /dev/nvme0n1p3, and the disk it is on.
    pub part: String,
    pub disk: String,
    pub size: u64,
    /// BitLocker: nothing below this can be read.
    pub bitlocker: bool,
    /// "Windows 11 Home", "24H2", 26100.
    pub name: String,
    pub version: String,
    pub build: u32,
    /// The language it was installed in, e.g. "pl-PL".
    pub language: String,
    /// Free space inside Windows (what shrinking it could give).
    pub free: u64,
    /// Installed programs, as their uninstall entries name them.
    pub apps: Vec<String>,
    /// The user folders worth bringing over, with their sizes.
    pub folders: Vec<Folder>,
    /// Why it could not be read (Fast Startup, a damaged file system), when it could not.
    pub error: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct Folder {
    /// The Windows user ("Anna") and the folder ("Documents").
    pub user: String,
    pub name: String,
    /// From the partition's root, e.g. "Users/Anna/Documents".
    pub path: String,
    pub size: u64,
}

/// The folders brought over, by their Windows (English, on disk) names.
pub const FOLDERS: [&str; 6] = ["Desktop", "Documents", "Downloads", "Music", "Pictures", "Videos"];

/// Every Windows on these disks. NTFS partitions are mounted read-only one at a time; a BitLocker
/// partition is reported as an encrypted Windows without being opened.
pub fn find(disks: &[Disk]) -> Vec<Windows> {
    let mut found = vec![];
    for d in disks {
        for p in &d.parts {
            let base = Windows { part: p.path.clone(), disk: d.path.clone(), size: p.size, ..Default::default() };
            match p.fstype.as_str() {
                // ponytail: any BitLocker volume over 20 GB counts as Windows: it cannot be looked into.
                "BitLocker" if p.size > 20_000_000_000 => found.push(Windows { bitlocker: true, ..base }),
                "ntfs" => {
                    if let Some(w) = with_mounted(&p.path, |root| read(root, base.clone())) {
                        found.extend(w);
                    }
                }
                _ => {}
            }
        }
    }
    found
}

/// Mount `part` read-only at MNT, run `f` on it, unmount. None when it cannot be mounted.
pub fn with_mounted<T>(part: &str, f: impl FnOnce(&Path) -> T) -> Option<T> {
    fs::create_dir_all(MNT).ok()?;
    // ro, and noatime so not even an access time is written; ntfs3 refuses a hibernated volume.
    sh("mount", &["-t", "ntfs3", "-o", "ro,noatime,nodev,nosuid,noexec", part, MNT], None).ok()?;
    let r = f(Path::new(MNT));
    if sh("umount", &[MNT], None).is_err() {
        let _ = sh("umount", &["-l", MNT], None);
    }
    Some(r)
}

/// A mounted NTFS root: Some when it holds Windows.
pub fn read(root: &Path, mut w: Windows) -> Option<Windows> {
    let config = root.join("Windows/System32/config");
    let software = fs::read(config.join("SOFTWARE")).ok()?;
    let system = fs::read(config.join("SYSTEM")).unwrap_or_default();
    if let Err(e) = from_hives(&software, &system, &mut w) {
        w.error = Some(e);
    }
    w.free = sh("df", &["-B1", "--output=avail", &root.to_string_lossy()], None)
        .ok()
        .and_then(|s| s.lines().nth(1)?.trim().parse().ok())
        .unwrap_or(0);
    w.folders = folders(root);
    Some(w)
}

/// The version, the language and the installed programs, from the SOFTWARE and SYSTEM hives.
pub fn from_hives(software: &[u8], system: &[u8], w: &mut Windows) -> R<()> {
    // Without validation: a hive Windows did not flush (hibernation, Fast Startup) still reads.
    let hive = Hive::without_validation(software).map_err(|e| format!("SOFTWARE: {e}"))?;
    let root = hive.root_key_node().map_err(|e| format!("SOFTWARE: {e}"))?;
    if let Some(Ok(cv)) = root.subpath("Microsoft\\Windows NT\\CurrentVersion") {
        w.name = string(&cv, "ProductName");
        w.version = string(&cv, "DisplayVersion");
        w.build = string(&cv, "CurrentBuild").parse().unwrap_or(0);
        // Windows 11 still calls itself "Windows 10" here; the build number tells.
        if w.build >= 22000 {
            w.name = w.name.replace("Windows 10", "Windows 11");
        }
    }
    for path in ["Microsoft\\Windows\\CurrentVersion\\Uninstall", "WOW6432Node\\Microsoft\\Windows\\CurrentVersion\\Uninstall"] {
        let Some(Ok(un)) = root.subpath(path) else { continue };
        let Some(Ok(keys)) = un.subkeys() else { continue };
        for k in keys.flatten() {
            let name = string(&k, "DisplayName");
            // Components and updates hide themselves from "Apps & features"; so do we.
            if !name.is_empty() && dword(&k, "SystemComponent") != 1 && string(&k, "ParentKeyName").is_empty() {
                w.apps.push(name);
            }
        }
    }
    w.apps.sort();
    w.apps.dedup();
    if !system.is_empty() {
        let hive = Hive::without_validation(system).map_err(|e| format!("SYSTEM: {e}"))?;
        let root = hive.root_key_node().map_err(|e| format!("SYSTEM: {e}"))?;
        if let Some(Ok(l)) = root.subpath("ControlSet001\\Control\\Nls\\Language") {
            w.language = lcid(&string(&l, "InstallLanguage")).to_string();
        }
    }
    Ok(())
}

fn string(k: &KeyNode<&[u8]>, name: &str) -> String {
    let Some(Ok(v)) = k.value(name) else { return String::new() };
    let Ok(bytes) = v.data().and_then(|d| d.into_vec()) else { return String::new() };
    let u: Vec<u16> = bytes.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|c| *c != 0).collect();
    String::from_utf16_lossy(&u).trim().to_string()
}

fn dword(k: &KeyNode<&[u8]>, name: &str) -> u32 {
    k.value(name).and_then(Result::ok).and_then(|v| v.dword_data().ok()).unwrap_or(0)
}

/// Windows' language ID (hex, as InstallLanguage has it) as a language tag.
pub fn lcid(id: &str) -> &'static str {
    match id.to_ascii_uppercase().as_str() {
        "0415" => "pl-PL",
        "0409" => "en-US",
        "0809" => "en-GB",
        "0407" => "de-DE",
        "040C" => "fr-FR",
        "0C0A" => "es-ES",
        "0410" => "it-IT",
        "0405" => "cs-CZ",
        "041B" => "sk-SK",
        "0422" => "uk-UA",
        "0413" => "nl-NL",
        _ => "",
    }
}

/// Each user's Desktop, Documents, … with their sizes. Not the built-in profiles.
pub fn folders(root: &Path) -> Vec<Folder> {
    let mut out = vec![];
    let Ok(users) = fs::read_dir(root.join("Users")) else { return out };
    let mut users: Vec<String> = users.flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_dir())).map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    users.sort();
    for user in users.into_iter().filter(|u| !["Public", "Default", "Default User", "All Users", "defaultuser0", "WDAGUtilityAccount"].contains(&u.as_str())) {
        for name in FOLDERS {
            let path = format!("Users/{user}/{name}");
            let size = du(&root.join(&path));
            if size > 0 {
                out.push(Folder { user: user.clone(), name: name.into(), path, size });
            }
        }
    }
    out
}

/// Bytes under `p`, not following links (Windows' "My Music" junctions point back up).
pub fn du(p: &Path) -> u64 {
    let Ok(m) = fs::symlink_metadata(p) else { return 0 };
    if m.is_dir() {
        fs::read_dir(p).map(|r| r.flatten().map(|e| du(&e.path())).sum()).unwrap_or(0)
    } else if m.is_file() {
        m.len()
    } else {
        0
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A minimal regf hive: (path with \, [(value name, REG_SZ text | REG_DWORD)]). Keys are made
    /// as the path needs them; subkey lists are sorted, as Windows keeps them (nt-hive searches).
    pub enum V<'a> {
        S(&'a str),
        D(u32),
    }

    pub fn hive(keys: &[(&str, &[(&str, V)])]) -> Vec<u8> {
        #[derive(Default)]
        struct K {
            name: String,
            kids: Vec<K>,
            vals: Vec<(String, u32, Vec<u8>)>,
        }
        let mut root = K { name: "ROOT".into(), ..Default::default() };
        for (path, vals) in keys {
            let mut k = &mut root;
            for part in path.split('\\').filter(|p| !p.is_empty()) {
                let i = match k.kids.iter().position(|c| c.name == part) {
                    Some(i) => i,
                    None => {
                        k.kids.push(K { name: part.into(), ..Default::default() });
                        k.kids.len() - 1
                    }
                };
                k = &mut k.kids[i];
            }
            for (n, v) in vals.iter() {
                k.vals.push(match v {
                    V::S(s) => (n.to_string(), 1, s.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect()),
                    V::D(d) => (n.to_string(), 4, d.to_le_bytes().to_vec()),
                });
            }
        }
        // Cells, appended to `data` (offsets from the first hbin), 8-byte aligned, size negative.
        fn cell(data: &mut Vec<u8>, body: &[u8]) -> u32 {
            let off = data.len() as u32;
            let size = (body.len() + 4).div_ceil(8) * 8;
            data.extend((-(size as i32)).to_le_bytes());
            data.extend(body);
            data.resize(off as usize + size, 0);
            off
        }
        fn put(data: &mut Vec<u8>, k: &mut K, parent: u32, is_root: bool) -> u32 {
            k.kids.sort_by_key(|c| c.name.to_uppercase());
            let mut val_offs = vec![];
            for (n, t, d) in &k.vals {
                let (size, off) = if d.len() <= 4 {
                    let mut b = [0u8; 4];
                    b[..d.len()].copy_from_slice(d);
                    (d.len() as u32 | 0x8000_0000, u32::from_le_bytes(b))
                } else {
                    (d.len() as u32, cell(data, d))
                };
                let mut vk = b"vk".to_vec();
                vk.extend((n.len() as u16).to_le_bytes());
                vk.extend(size.to_le_bytes());
                vk.extend(off.to_le_bytes());
                vk.extend(t.to_le_bytes());
                vk.extend(1u16.to_le_bytes()); // ASCII name
                vk.extend(0u16.to_le_bytes());
                vk.extend(n.as_bytes());
                val_offs.push(cell(data, &vk));
            }
            let vlist = if val_offs.is_empty() { u32::MAX } else { cell(data, &val_offs.iter().flat_map(|o| o.to_le_bytes()).collect::<Vec<_>>()) };
            // The key node first (its offset is the children's parent), patched once they exist.
            let mut nk = b"nk".to_vec();
            nk.extend((0x20u16 | if is_root { 0x04 } else { 0 }).to_le_bytes());
            nk.resize(76, 0);
            nk.extend(k.name.as_bytes());
            let me = cell(data, &nk);
            let kid_offs: Vec<u32> = k.kids.iter_mut().map(|c| put(data, c, me, false)).collect();
            let slist = if kid_offs.is_empty() {
                u32::MAX
            } else {
                let mut li = b"li".to_vec();
                li.extend((kid_offs.len() as u16).to_le_bytes());
                li.extend(kid_offs.iter().flat_map(|o| o.to_le_bytes()));
                cell(data, &li)
            };
            let at = me as usize + 4;
            let w = |data: &mut Vec<u8>, field: usize, v: u32| data[at + field..at + field + 4].copy_from_slice(&v.to_le_bytes());
            w(data, 16, parent);
            w(data, 20, kid_offs.len() as u32);
            w(data, 28, slist);
            w(data, 32, u32::MAX);
            w(data, 36, k.vals.len() as u32);
            w(data, 40, vlist);
            w(data, 44, u32::MAX);
            w(data, 48, u32::MAX);
            data[at + 72..at + 74].copy_from_slice(&(k.name.len() as u16).to_le_bytes());
            me
        }
        let mut data = vec![0u8; 32]; // the hbin header, cells after it
        let root_off = put(&mut data, &mut root, 0, true);
        let bin = data.len().div_ceil(4096) * 4096;
        data.resize(bin, 0);
        data[..4].copy_from_slice(b"hbin");
        data[8..12].copy_from_slice(&(bin as u32).to_le_bytes());
        let mut base = vec![0u8; 4096];
        base[..4].copy_from_slice(b"regf");
        for (at, v) in [(4, 1u32), (8, 1), (20, 1), (24, 5), (28, 0), (32, 1), (36, root_off), (40, bin as u32), (44, 1)] {
            base[at..at + 4].copy_from_slice(&v.to_le_bytes());
        }
        let sum = base[..508].chunks(4).fold(0u32, |a, c| a ^ u32::from_le_bytes(c.try_into().unwrap()));
        base[508..512].copy_from_slice(&sum.to_le_bytes());
        base.extend(data);
        base
    }

    pub fn fake_software(apps: &[&str]) -> Vec<u8> {
        let mut keys: Vec<(String, Vec<(&str, V)>)> = vec![(
            "Microsoft\\Windows NT\\CurrentVersion".into(),
            vec![("ProductName", V::S("Windows 10 Home")), ("DisplayVersion", V::S("24H2")), ("CurrentBuild", V::S("26100"))],
        )];
        for (i, a) in apps.iter().enumerate() {
            keys.push((format!("Microsoft\\Windows\\CurrentVersion\\Uninstall\\{{app-{i}}}"), vec![("DisplayName", V::S(a))]));
        }
        // An update that hides itself, and a 32-bit app.
        keys.push(("Microsoft\\Windows\\CurrentVersion\\Uninstall\\KB5034441".into(), vec![("DisplayName", V::S("Security Update")), ("SystemComponent", V::D(1))]));
        keys.push(("WOW6432Node\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\Steam".into(), vec![("DisplayName", V::S("Steam"))]));
        let refs: Vec<(&str, &[(&str, V)])> = keys.iter().map(|(p, v)| (p.as_str(), v.as_slice())).collect();
        hive(&refs)
    }

    pub fn fake_system(lang: &str) -> Vec<u8> {
        hive(&[("ControlSet001\\Control\\Nls\\Language", &[("InstallLanguage", V::S(lang))])])
    }

    #[test]
    fn reads_a_fake_hive() {
        let soft = fake_software(&["Microsoft 365 - pl-pl", "Google Chrome", "VLC media player"]);
        // nt-hive's own checks pass: the fake is a well-formed hive, not just one we can read.
        Hive::new(soft.as_slice()).unwrap();
        let mut w = Windows::default();
        from_hives(&soft, &fake_system("0415"), &mut w).unwrap();
        assert_eq!((w.name.as_str(), w.version.as_str(), w.build, w.language.as_str()), ("Windows 11 Home", "24H2", 26100, "pl-PL"));
        assert_eq!(w.apps, ["Google Chrome", "Microsoft 365 - pl-pl", "Steam", "VLC media player"]);
    }

    #[test]
    fn garbage_is_an_error_not_a_panic() {
        let mut w = Windows::default();
        assert!(from_hives(b"not a hive", b"", &mut w).is_err());
        assert!(from_hives(&[0u8; 8192], b"", &mut w).is_err());
    }

    #[test]
    fn reads_a_fake_windows_tree() {
        let root = std::env::temp_dir().join(format!("iskra-win-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let cfg = root.join("Windows/System32/config");
        fs::create_dir_all(&cfg).unwrap();
        fs::write(cfg.join("SOFTWARE"), fake_software(&["Steam"])).unwrap();
        fs::write(cfg.join("SYSTEM"), fake_system("0409")).unwrap();
        for (p, n) in [("Users/Anna/Documents/a.txt", 1000), ("Users/Anna/Documents/sub/b.txt", 500), ("Users/Anna/Pictures/c.jpg", 3000), ("Users/Public/Documents/x", 9), ("Users/Default/Desktop/y", 9)] {
            fs::create_dir_all(root.join(p).parent().unwrap()).unwrap();
            fs::write(root.join(p), vec![0u8; n]).unwrap();
        }
        fs::create_dir_all(root.join("Users/Anna/Music")).unwrap(); // empty: not offered
        std::os::unix::fs::symlink("..", root.join("Users/Anna/Documents/My Music")).unwrap(); // a junction loop
        let w = read(&root, Windows::default()).unwrap();
        assert_eq!(w.language, "en-US");
        assert_eq!(w.folders.iter().map(|f| (f.path.as_str(), f.size)).collect::<Vec<_>>(), [("Users/Anna/Documents", 1500), ("Users/Anna/Pictures", 3000)]);
        assert!(w.free > 0);
        // No Windows on a plain data partition.
        assert!(read(&root.join("Users"), Windows::default()).is_none());
        fs::remove_dir_all(&root).unwrap();
    }
}
