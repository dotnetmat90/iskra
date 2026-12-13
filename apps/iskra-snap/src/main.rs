//! iskra-snap: a read-only btrfs snapshot of the system before every pacman transaction, a
//! systemd-boot entry per snapshot (with the kernel and initramfs it was taken with, kept on the
//! ESP), rollback, and hourly snapshots of /home. Design and layout: docs/ROLLBACK.md.

mod i18n;

use i18n::{tr, trf};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::process::{exit, Command};
use std::time::{SystemTime, UNIX_EPOCH};

/// The btrfs top level (subvolid 5), mounted by root commands; @, @home, @snapshots live in it.
const TOP: &str = "/run/iskra-snap/top";
/// @snapshots as fstab mounts it, readable by everyone: <id> (a subvolume) and <id>.json.
const SNAPS: &str = "/.snapshots";
const ESP: &str = "/boot";
/// Kernel and initramfs copies on the ESP, named by content: k-<sha256/16>, i-<sha256/16>.
const STORE: &str = "iskra-snap";
const ENTRIES: &str = "/boot/loader/entries";
/// The system's own boot entry: iskra.conf, or iskra+N[-M].conf while boot counting runs.
const MAIN: &str = "iskra";
/// Boots an updated system gets before systemd-boot falls back to the newest snapshot.
const TRIES: u32 = 3;

type R<T> = Result<T, String>;

const HELP: &str = "iskra-snap: system snapshots and rollback (add --json to any command)
  list                    snapshots, newest first, and which one is running
  create [--desc TEXT]    snapshot the system now (kept until deleted)
  create --home           snapshot /home now (a timer does this every hour)
  diff <id>               packages added, removed and changed since snapshot <id>
  rollback <id>           make snapshot <id> the system again, from the next boot
  delete <id>             delete a snapshot
  boot <id>               start snapshot <id> (read-only) on the next boot only
  restore <id> <path>     copy a file or folder under /home back from /home snapshot <id>
pacman hooks: create --pre-pacman (targets on stdin), post-update";

struct Args {
    pos: Vec<String>,
    flags: Vec<String>,
    desc: Option<String>,
}

fn main() {
    let mut a = Args { pos: vec![], flags: vec![], desc: None };
    let mut it = std::env::args().skip(1);
    while let Some(s) = it.next() {
        match s.as_str() {
            "--desc" => a.desc = it.next(),
            f if f.starts_with("--") => a.flags.push(s),
            _ => a.pos.push(s),
        }
    }
    let json_out = a.flags.iter().any(|f| f == "--json");
    match run(&a) {
        Ok(v) if json_out => println!("{v}"),
        Ok(v) => human(&a, &v),
        Err(e) if json_out => {
            println!("{}", json!({ "error": e }));
            exit(1)
        }
        Err(e) => {
            eprintln!("iskra-snap: {e}");
            exit(1)
        }
    }
}

fn run(a: &Args) -> R<Value> {
    let flag = |f: &str| a.flags.iter().any(|x| x == f);
    let id = |i: usize| -> R<u64> {
        a.pos.get(i).and_then(|s| s.parse().ok()).ok_or_else(|| "give a snapshot id (see iskra-snap list)".to_string())
    };
    let cmd = a.pos.first().map(String::as_str);
    // Commands that change something take the lock (pacman hook and hourly timer may overlap).
    let _lock = match cmd {
        Some("create" | "rollback" | "delete" | "post-update") => Some(lock()?),
        _ => None,
    };
    match cmd {
        Some("list") => list(),
        Some("create") => {
            let r = if flag("--home") {
                create("home", a.desc.clone().unwrap_or_else(|| "hourly".into()), vec![])?
            } else if flag("--pre-pacman") {
                pre_pacman()?
            } else {
                create("manual", a.desc.clone().unwrap_or_else(|| "snapshot now".into()), vec![])?
            };
            prune()?;
            sync_entries()?;
            Ok(r)
        }
        Some("post-update") => arm().map(|_| json!({ "armed": TRIES })),
        Some("diff") => diff(id(1)?),
        Some("rollback") => rollback(id(1)?),
        Some("delete") => {
            let n = id(1)?;
            record(n)?;
            top()?;
            delete(n)?;
            prune()?;
            sync_entries()?;
            Ok(json!({ "deleted": n }))
        }
        Some("boot") => {
            let n = id(1)?;
            let entry = format!("iskra-snap-{n}.conf");
            if !Path::new(ENTRIES).join(&entry).exists() {
                return Err(format!("snapshot {n} has no boot entry (a /home snapshot, or its kernel copy is missing)"));
            }
            sh("bootctl", &["set-oneshot", &entry])?;
            Ok(json!({ "next_boot": n }))
        }
        Some("restore") => restore(id(1)?, a.pos.get(2).ok_or("give the path to restore")?),
        _ => Err(HELP.into()),
    }
}

fn human(a: &Args, v: &Value) {
    let s = |v: &Value| v.as_str().unwrap_or("").to_string();
    match a.pos.first().map(String::as_str) {
        Some("list") => {
            for r in v["snapshots"].as_array().into_iter().flatten() {
                let mark = if r["booted"] == true { "*" } else { " " };
                println!("{:>5}{mark} {}  {:<10} {}", r["id"], s(&r["when"]), s(&r["kind"]), s(&r["description"]));
            }
            if let Some(n) = v["booted_snapshot"].as_u64() {
                println!("* running now, read-only: `sudo iskra-snap rollback {n}` makes it the system");
            }
        }
        Some("create") => println!("snapshot {}: {}", v["id"], s(&v["description"])),
        Some("diff") => {
            for p in v["added"].as_array().into_iter().flatten() {
                println!("+ {} {}", s(&p["name"]), s(&p["version"]));
            }
            for p in v["removed"].as_array().into_iter().flatten() {
                println!("- {} {}", s(&p["name"]), s(&p["version"]));
            }
            for p in v["changed"].as_array().into_iter().flatten() {
                println!("~ {} {} -> {}", s(&p["name"]), s(&p["from"]), s(&p["to"]));
            }
        }
        Some("rollback") => println!(
            "Snapshot {} is the system from the next boot; the one before is kept as snapshot {}. Reboot now.",
            v["rolled_back_to"], v["saved_previous_as"]
        ),
        Some("delete") => println!("deleted snapshot {}", v["deleted"]),
        Some("boot") => println!("the next boot (only) starts snapshot {}, read-only", v["next_boot"]),
        Some("restore") => println!("restored {} from snapshot {}", s(&v["restored"]), v["from"]),
        _ => {}
    }
}

// --- snapshots ---------------------------------------------------------------------------------

fn create(kind: &str, desc: String, packages: Vec<String>) -> R<Value> {
    top()?;
    let home = kind == "home";
    let id = next_id()?;
    let dst = format!("{TOP}/@snapshots/{id}");
    sh("btrfs", &["-q", "subvolume", "snapshot", "-r", &format!("{TOP}/{}", if home { "@home" } else { "@" }), &dst])?;
    let now = now();
    let when = sh("date", &["+%Y-%m-%d %H:%M"]).map(|s| s.trim().to_string()).unwrap_or_default();
    let mut rec = json!({ "id": id, "kind": kind, "subvol": if home { "@home" } else { "@" }, "time": now,
                          "when": when, "description": desc, "packages": packages });
    if !home {
        // The kernel the system boots now belongs to the snapshot just taken (pre-transaction).
        // A full ESP must not stop the update: the snapshot is still there, without a boot entry.
        match main_kernel().and_then(|(k, i)| Ok((keep(&k, "k")?, keep(&i, "i")?))) {
            Ok((k, i)) => {
                rec["kernel"] = k.into();
                rec["initrd"] = i.into();
            }
            Err(e) => eprintln!("iskra-snap: snapshot {id} gets no boot entry: {e}"),
        }
    }
    write_atomic(&format!("{dst}.json"), &serde_json::to_string_pretty(&rec).map_err(err)?)?;
    Ok(rec)
}

fn pre_pacman() -> R<Value> {
    if let Some(n) = booted() {
        return Err(format!(
            "this is snapshot {n}, started read-only: whatever pacman changes is gone at the next boot. \
             Make it the system first: sudo iskra-snap rollback {n}"
        ));
    }
    let mut targets = String::new();
    std::io::stdin().read_to_string(&mut targets).ok();
    let packages = targets.split_whitespace().map(String::from).collect();
    create("pre-update", pacman_command().unwrap_or_else(|| "pacman".into()), packages)
}

/// The pacman command line this hook runs under, e.g. "pacman -Syu".
fn pacman_command() -> Option<String> {
    let mut pid = std::process::id();
    for _ in 0..8 {
        let stat = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
        pid = stat.rsplit(") ").next()?.split(' ').nth(1)?.parse().ok()?;
        let line = String::from_utf8_lossy(&fs::read(format!("/proc/{pid}/cmdline")).ok()?).replace('\0', " ");
        let line = line.trim();
        if line.split(' ').next()?.rsplit('/').next() == Some("pacman") {
            return Some(line.rsplit_once("/pacman ").map_or(line.to_string(), |(_, r)| format!("pacman {r}")));
        }
    }
    None
}

fn next_id() -> R<u64> {
    let max = fs::read_dir(format!("{TOP}/@snapshots"))
        .map_err(err)?
        .flatten()
        .filter_map(|e| e.file_name().to_string_lossy().trim_end_matches(".json").parse::<u64>().ok())
        .max();
    Ok(max.unwrap_or(0) + 1)
}

fn records() -> R<Vec<Value>> {
    let mut v: Vec<Value> = fs::read_dir(SNAPS)
        .map_err(|e| format!("{SNAPS}: {e}"))?
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().ends_with(".json"))
        .filter_map(|e| serde_json::from_str(&fs::read_to_string(e.path()).ok()?).ok())
        .collect();
    v.sort_by_key(|r| std::cmp::Reverse(r["id"].as_u64()));
    Ok(v)
}

fn record(id: u64) -> R<Value> {
    records()?.into_iter().find(|r| r["id"] == id).ok_or(format!("no snapshot {id}"))
}

/// The snapshot this boot runs from, if it is one (rootflags=subvol=@snapshots/<id>).
fn booted() -> Option<u64> {
    let c = fs::read_to_string("/proc/cmdline").ok()?;
    c.split_whitespace()
        .filter_map(|o| o.strip_prefix("rootflags="))
        .flat_map(|f| f.split(','))
        .find_map(|x| x.strip_prefix("subvol=@snapshots/"))
        .and_then(|n| n.parse().ok())
}

fn list() -> R<Value> {
    let b = booted();
    let mut recs = records()?;
    for r in &mut recs {
        r["booted"] = (r["id"].as_u64() == b).into();
        r["bootable"] = r["kernel"].is_string().into();
    }
    Ok(json!({ "booted_snapshot": b, "snapshots": recs }))
}

fn delete(id: u64) -> R<()> {
    if booted() == Some(id) {
        return Err(format!("snapshot {id} is running now"));
    }
    let p = format!("{TOP}/@snapshots/{id}");
    if Path::new(&p).exists() {
        sh("btrfs", &["-q", "subvolume", "delete", &p])?;
    }
    let _ = fs::remove_file(format!("{p}.json"));
    Ok(())
}

/// Keep the newest `keep` system snapshots (manual ones until deleted) and /home snapshots for
/// `home_keep_hours`; drop systems replaced by a rollback once they no longer run, and kernel
/// copies nothing uses.
fn prune() -> R<()> {
    let (keep, home_hours) = config();
    let (b, now) = (booted(), now());
    let mut systems = 0;
    for r in records()? {
        let old = match r["kind"].as_str().unwrap_or("") {
            "manual" => false,
            "home" => now.saturating_sub(r["time"].as_u64().unwrap_or(0)) > home_hours * 3600,
            _ => {
                systems += 1;
                systems > keep
            }
        };
        let id = r["id"].as_u64().unwrap_or(0);
        if old && Some(id) != b {
            delete(id)?;
        }
    }
    let boot_id = boot_id();
    for e in fs::read_dir(TOP).map_err(err)?.flatten() {
        let n = e.file_name().to_string_lossy().into_owned();
        if n.starts_with("@old-") && !n.starts_with(&format!("@old-{boot_id}")) {
            sh("btrfs", &["-q", "subvolume", "delete", "--recursive", &e.path().to_string_lossy()])?;
        }
    }
    let used: Vec<String> =
        records()?.iter().flat_map(|r| [r["kernel"].as_str(), r["initrd"].as_str()]).flatten().map(String::from).collect();
    for e in fs::read_dir(format!("{ESP}/{STORE}")).into_iter().flatten().flatten() {
        if !used.contains(&e.file_name().to_string_lossy().into_owned()) {
            let _ = fs::remove_file(e.path());
        }
    }
    Ok(())
}

fn rollback(id: u64) -> R<Value> {
    let r = record(id)?;
    if r["kind"] == "home" {
        return Err(format!("{id} is a /home snapshot: copy files back with iskra-snap restore {id} <path>"));
    }
    let (Some(k), Some(i)) = (r["kernel"].as_str(), r["initrd"].as_str()) else {
        return Err(format!("snapshot {id} has no copy of its kernel, so it cannot be the system safely"));
    };
    let (klive, ilive) = main_kernel()?;
    top()?;
    // The system as it is now becomes a snapshot too, so the rollback can be undone.
    let saved = create("rollback", format!("before rollback to {id}"), vec![])?;
    // @ may be the running root: rename it (allowed while mounted) and delete it after a reboot.
    fs::rename(format!("{TOP}/@"), format!("{TOP}/@old-{}-{}", boot_id(), now())).map_err(err)?;
    sh("btrfs", &["-q", "subvolume", "snapshot", &format!("{TOP}/@snapshots/{id}"), &format!("{TOP}/@")])?;
    // Snapshots are taken inside a pacman transaction, so they hold its lock file.
    let _ = fs::remove_file(format!("{TOP}/@/var/lib/pacman/db.lck"));
    copy_synced(&format!("{ESP}/{STORE}/{k}"), &format!("{ESP}{klive}"))?;
    copy_synced(&format!("{ESP}/{STORE}/{i}"), &format!("{ESP}{ilive}"))?;
    arm()?;
    prune()?;
    sync_entries()?;
    Ok(json!({ "rolled_back_to": id, "saved_previous_as": saved["id"], "reboot_required": true }))
}

fn diff(id: u64) -> R<Value> {
    let r = record(id)?;
    if r["kind"] == "home" {
        return Err("diff compares system snapshots (packages); browse /home snapshots in /.snapshots/<id>".into());
    }
    let (then, now) = (packages(&format!("{SNAPS}/{id}"))?, packages("")?);
    let (mut added, mut removed, mut changed) = (vec![], vec![], vec![]);
    for (n, v) in &now {
        match then.get(n) {
            None => added.push(json!({ "name": n, "version": v })),
            Some(old) if old != v => changed.push(json!({ "name": n, "from": old, "to": v })),
            _ => {}
        }
    }
    for (n, v) in then.iter().filter(|(n, _)| !now.contains_key(*n)) {
        removed.push(json!({ "name": n, "version": v }));
    }
    Ok(json!({ "id": id, "added": added, "removed": removed, "changed": changed }))
}

/// Installed packages under a root: name → version, from pacman's local db (name-ver-rel).
fn packages(root: &str) -> R<BTreeMap<String, String>> {
    let dir = format!("{root}/var/lib/pacman/local");
    Ok(fs::read_dir(&dir)
        .map_err(|e| format!("{dir}: {e}"))?
        .flatten()
        .filter_map(|e| {
            let n = e.file_name().into_string().ok()?;
            let mut p = n.rsplitn(3, '-');
            let (rel, ver, name) = (p.next()?, p.next()?, p.next()?);
            Some((name.to_string(), format!("{ver}-{rel}")))
        })
        .collect())
}

fn restore(id: u64, path: &str) -> R<Value> {
    if record(id)?["kind"] != "home" {
        return Err(format!("{id} is not a /home snapshot (iskra-snap list)"));
    }
    let p = Path::new(path);
    let rel = p.strip_prefix("/home").map_err(|_| "give an absolute path under /home".to_string())?;
    if rel.as_os_str().is_empty() || rel.components().any(|c| !matches!(c, Component::Normal(_))) {
        return Err("give a file or folder inside /home, without . or ..".into());
    }
    let src = Path::new(SNAPS).join(id.to_string()).join(rel);
    if !src.exists() {
        return Err(format!("{path} is not in snapshot {id}"));
    }
    // Whatever is there now is kept as path.~1~.
    sh("cp", &["-a", "-T", "--backup=numbered", "--", &src.to_string_lossy(), path])?;
    Ok(json!({ "restored": path, "from": id }))
}

// --- boot entries ------------------------------------------------------------------------------

fn main_entry() -> R<PathBuf> {
    fs::read_dir(ENTRIES)
        .map_err(|e| format!("{ENTRIES}: {e}"))?
        .flatten()
        .map(|e| e.path())
        .find(|p| {
            let n = p.file_name().unwrap_or_default().to_string_lossy();
            n.ends_with(".conf") && n.trim_end_matches(".conf").split('+').next() == Some(MAIN)
        })
        .ok_or(format!("no {MAIN}.conf in {ENTRIES}"))
}

fn field(text: &str, key: &str) -> Option<String> {
    text.lines().find_map(|l| {
        let (k, v) = l.trim().split_once(char::is_whitespace)?;
        (k == key).then(|| v.trim().to_string())
    })
}

/// The kernel and initramfs the system boots, as paths on the ESP (e.g. /Image).
fn main_kernel() -> R<(String, String)> {
    let entry = main_entry()?;
    let text = fs::read_to_string(&entry).map_err(err)?;
    kernel_of(&entry.to_string_lossy(), &text)
}

/// The kernel and initramfs of one boot entry's text. Exactly one `initrd` line: with more (e.g.
/// microcode images first) the first would be taken as the initramfs and every snapshot entry
/// would not boot.
fn kernel_of(name: &str, text: &str) -> R<(String, String)> {
    let n = text.lines().filter(|l| l.split_whitespace().next() == Some("initrd")).count();
    if n > 1 {
        return Err(format!("boot entry {name} has {n} initrd lines; iskra-snap needs exactly one"));
    }
    Ok((field(text, "linux").ok_or("no linux line")?, field(text, "initrd").ok_or("no initrd line")?))
}

/// One entry per system snapshot whose kernel copy is on the ESP, listed after the system's own,
/// newest first. They boot the snapshot read-only, with a RAM overlay (systemd.volatile=overlay);
/// the overlay takes no remount options, so systemd-remount-fs (fstab's / options) is masked.
fn sync_entries() -> R<()> {
    let main = main_entry()?;
    let mut text = fs::read_to_string(&main).map_err(err)?;
    if field(&text, "sort-key").is_none() {
        text = format!("{}\nsort-key {MAIN}\n", text.trim_end());
        write_atomic(&main.to_string_lossy(), &text)?;
    }
    let opts = field(&text, "options").unwrap_or_default();
    let base: Vec<&str> = opts
        .split_whitespace()
        .filter(|o| !matches!(*o, "rw" | "ro") && !o.starts_with("rootflags=") && !o.starts_with("systemd.volatile="))
        .collect();
    let mut wanted = vec![];
    for r in records()?.iter().filter(|r| r["kind"] != "home") {
        let (Some(k), Some(i)) = (r["kernel"].as_str(), r["initrd"].as_str()) else { continue };
        if ![k, i].iter().all(|f| Path::new(&format!("{ESP}/{STORE}/{f}")).exists()) {
            continue;
        }
        let id = r["id"].as_u64().unwrap_or(0);
        let name = format!("iskra-snap-{id}.conf");
        write_atomic(
            &format!("{ENTRIES}/{name}"),
            &format!(
                "title {}\nsort-key {MAIN}-snap\nversion {id}\nlinux /{STORE}/{k}\ninitrd /{STORE}/{i}\n\
                 options {} rootflags=subvol=@snapshots/{id} ro systemd.volatile=overlay systemd.mask=systemd-remount-fs.service\n",
                title(id, r["when"].as_str().unwrap_or(""), r["description"].as_str().unwrap_or("")),
                base.join(" ")
            ),
        )?;
        wanted.push(name);
    }
    for e in fs::read_dir(ENTRIES).map_err(err)?.flatten() {
        let n = e.file_name().to_string_lossy().into_owned();
        if n.starts_with("iskra-snap-") && !wanted.contains(&n) {
            let _ = fs::remove_file(e.path());
        }
    }
    Ok(())
}

/// The boot menu's line for a snapshot. Our own descriptions are translated (the records keep
/// English); others (a pacman command line, the user's text) stay as they are.
// ponytail: the Polish has no diacritics on purpose: firmware menu fonts often lack
// them, so check that before rewording.
fn title(id: u64, when: &str, desc: &str) -> String {
    let desc = match desc {
        "snapshot now" => tr("snapshot now").to_string(),
        "as installed" => tr("as installed").to_string(),
        "from Settings" => tr("from Settings").to_string(),
        d => d.strip_prefix("before rollback to ").map_or_else(|| d.to_string(), |n| trf("before rollback to {}", &[n])),
    };
    trf("Snapshot {}, {}: {}", &[&id.to_string(), when, &desc.chars().take(48).collect::<String>()])
}

/// Boot assessment: the system's entry gets TRIES boots; systemd-bless-boot clears the counter
/// once a boot succeeds, and after TRIES failed ones systemd-boot starts the newest snapshot.
fn arm() -> R<()> {
    let main = main_entry()?;
    let to = main.with_file_name(format!("{MAIN}+{TRIES}.conf"));
    if main != to {
        fs::rename(&main, &to).map_err(err)?;
    }
    Ok(())
}

// --- helpers -----------------------------------------------------------------------------------

fn lock() -> R<File> {
    let f = File::create("/run/iskra-snap.lock").map_err(|e| format!("needs root (sudo iskra-snap ...): {e}"))?;
    f.lock().map_err(err)?;
    Ok(f)
}

/// Mount the btrfs top level at TOP, from the device /.snapshots is on.
fn top() -> R<()> {
    let mi = fs::read_to_string("/proc/self/mountinfo").map_err(err)?;
    let mut dev = None;
    for l in mi.lines() {
        let f: Vec<&str> = l.split(' ').collect();
        if f.get(4) == Some(&TOP) {
            return Ok(());
        }
        let fs_src: Vec<&str> = l.split(" - ").nth(1).unwrap_or("").split(' ').collect();
        if f.get(4) == Some(&SNAPS) && fs_src.first() == Some(&"btrfs") {
            dev = fs_src.get(1).map(|s| s.to_string());
        }
    }
    let dev = dev.ok_or(format!("{SNAPS} is not a btrfs mount (see docs/ROLLBACK.md)"))?;
    fs::create_dir_all(TOP).map_err(err)?;
    sh("mount", &["-o", "subvolid=5", &dev, TOP]).map(drop)
}

/// /etc/iskra-snap.conf: keep = <system snapshots kept>, home_keep_hours = <hours>.
fn config() -> (usize, u64) {
    let text = fs::read_to_string("/etc/iskra-snap.conf").unwrap_or_default();
    let get = |k: &str| {
        text.lines().find_map(|l| {
            let (a, b) = l.split_once('=')?;
            (a.trim() == k).then(|| b.trim().parse::<u64>().ok()).flatten()
        })
    };
    (get("keep").unwrap_or(10) as usize, get("home_keep_hours").unwrap_or(72))
}

fn keep(esp_path: &str, prefix: &str) -> R<String> {
    let src = format!("{ESP}{esp_path}");
    let sum = sh("sha256sum", &[&src])?;
    let name = format!("{prefix}-{}", sum.get(..16).ok_or("sha256sum")?);
    let dst = format!("{ESP}/{STORE}/{name}");
    if !Path::new(&dst).exists() {
        fs::create_dir_all(format!("{ESP}/{STORE}")).map_err(err)?;
        copy_synced(&src, &dst)?;
    }
    Ok(name)
}

fn copy_synced(src: &str, dst: &str) -> R<()> {
    let tmp = format!("{dst}.new");
    let done = fs::copy(src, &tmp).and_then(|_| File::open(&tmp)?.sync_all()).and_then(|_| fs::rename(&tmp, dst));
    done.map_err(|e| {
        let _ = fs::remove_file(&tmp);
        format!("{dst}: {e}")
    })
}

fn write_atomic(path: &str, text: &str) -> R<()> {
    let tmp = format!("{path}.new");
    fs::write(&tmp, text).and_then(|_| File::open(&tmp)?.sync_all()).and_then(|_| fs::rename(&tmp, path)).map_err(|e| format!("{path}: {e}"))
}

fn sh(prog: &str, args: &[&str]) -> R<String> {
    let o = Command::new(prog).args(args).output().map_err(|e| format!("{prog}: {e}"))?;
    if !o.status.success() {
        return Err(format!("{prog} {}: {}", args.join(" "), String::from_utf8_lossy(&o.stderr).trim()));
    }
    Ok(String::from_utf8_lossy(&o.stdout).into_owned())
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

fn boot_id() -> String {
    fs::read_to_string("/proc/sys/kernel/random/boot_id").unwrap_or_default().trim().to_string()
}

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

#[cfg(test)]
mod tests {
    use super::kernel_of;

    #[test]
    fn one_initrd_is_fine() {
        let t = "title x\nlinux /Image\ninitrd /initramfs-linux.img\n";
        assert_eq!(kernel_of("iskra.conf", t).unwrap(), ("/Image".into(), "/initramfs-linux.img".into()));
    }

    #[test]
    fn several_initrd_lines_are_refused_by_name() {
        let t = "linux /vmlinuz-linux\ninitrd /intel-ucode.img\ninitrd /amd-ucode.img\ninitrd /initramfs-linux.img\n";
        let e = kernel_of("iskra.conf", t).unwrap_err();
        assert_eq!(e, "boot entry iskra.conf has 3 initrd lines; iskra-snap needs exactly one");
    }
}
