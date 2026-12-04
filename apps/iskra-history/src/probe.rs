//! What can bring a window back: its process (found through /proc, since cosmic-comp doesn't tell
//! clients a window's pid), command line, working directory, open file, a terminal's cwd and
//! running command, and Chromium's URL (from its session file).

use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use crate::history::{kind, Saved};

fn home() -> PathBuf {
    PathBuf::from(std::env::var_os("HOME").unwrap_or_else(|| "/".into()))
}

fn argv(pid: u32) -> Vec<String> {
    let a: Vec<String> = fs::read(format!("/proc/{pid}/cmdline"))
        .map(|b| b.split(|c| *c == 0).filter(|a| !a.is_empty()).map(|a| String::from_utf8_lossy(a).into_owned()).collect())
        .unwrap_or_default();
    // Chromium rewrites its command line as one string with spaces.
    match a.as_slice() {
        [one] if one.contains(' ') => one.split(' ').filter(|x| !x.is_empty()).map(String::from).collect(),
        _ => a,
    }
}

fn link(pid: u32, what: &str) -> Option<String> {
    fs::read_link(format!("/proc/{pid}/{what}")).ok().map(|p| p.to_string_lossy().into_owned())
}

/// (ppid, tpgid, start time) from /proc/<pid>/stat.
fn stat(pid: u32) -> Option<(u32, i32, u64)> {
    let s = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let f: Vec<&str> = s[s.rfind(')')? + 2..].split(' ').collect();
    Some((f[1].parse().ok()?, f[5].parse().ok()?, f[19].parse().ok()?))
}

fn my_pids() -> Vec<u32> {
    let uid = fs::metadata("/proc/self").map_or(0, |m| m.uid());
    fs::read_dir("/proc")
        .into_iter()
        .flatten()
        .flatten()
        .filter(|d| d.metadata().is_ok_and(|m| m.uid() == uid))
        .filter_map(|d| d.file_name().to_str()?.parse().ok())
        .collect()
}

fn squash(s: &str) -> String {
    s.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect()
}

fn base(p: &str) -> &str {
    p.rsplit('/').next().unwrap_or(p)
}

/// The Exec line of the app's .desktop file, without field codes (%f, %U, ...).
pub fn desktop_exec(app_id: &str) -> Vec<String> {
    let dirs = [home().join(".local/share/applications"), PathBuf::from("/usr/share/applications")];
    for d in dirs {
        if let Ok(text) = fs::read_to_string(d.join(format!("{app_id}.desktop"))) {
            if let Some(exec) = text.lines().find_map(|l| l.strip_prefix("Exec=")) {
                return exec.split_whitespace().filter(|a| !a.starts_with('%')).map(String::from).collect();
            }
        }
    }
    vec![]
}

/// The app's main process: one of ours whose program matches the app id or its .desktop Exec,
/// and which isn't a helper of another (Chromium's --type=renderer and such). With several
/// (two windows of one app in two processes), the one whose arguments the title names, else
/// the newest. ponytail: a guess when one app runs as several processes; a pid from the
/// compositor would make it exact (see docs/LINUX-HISTORY.md).
pub fn find_pid(app_id: &str, title: &str) -> Option<u32> {
    let exec = desktop_exec(app_id);
    let want: Vec<String> = [exec.first().map(|e| squash(base(e))), app_id.rsplit('.').next().map(squash)]
        .into_iter()
        .flatten()
        .filter(|s| !s.is_empty())
        .collect();
    let mut found: Vec<(u32, u64, bool)> = my_pids()
        .into_iter()
        .filter_map(|pid| {
            let a = argv(pid);
            let prog = squash(base(a.first()?));
            if !want.contains(&prog) || a.iter().any(|x| x.starts_with("--type=")) {
                return None;
            }
            let (_, _, start) = stat(pid)?;
            let named = a.iter().skip(1).any(|x| !base(x).is_empty() && title.contains(base(x)));
            Some((pid, start, named))
        })
        .collect();
    found.sort_by_key(|(_, start, named)| (*named, *start));
    found.last().map(|(pid, ..)| *pid)
}

/// Everything we can find for this window now.
pub fn probe(app_id: &str, title: &str) -> Saved {
    let pid = find_pid(app_id, title);
    let mut s = match pid {
        Some(pid) => Saved { pid: Some(pid), argv: argv(pid), cwd: link(pid, "cwd"), ..Default::default() },
        None => Saved { argv: desktop_exec(app_id), ..Default::default() },
    };
    if kind(app_id) == "browser" {
        s.url = chromium_url(title);
        // Its launcher (/usr/bin/chromium reads the user's flags), not the URLs it started with.
        s.argv = desktop_exec(app_id).into_iter().take(1).collect();
    }
    match (kind(app_id), pid) {
        ("terminal", Some(pid)) => terminal(pid, title, &mut s),
        ("editor" | "files", Some(pid)) => s.file = open_path(pid, &s, title),
        ("editor" | "files", None) => s.file = open_path(0, &s, title),
        _ => {}
    }
    s
}

/// Names in a title: "notes.txt — COSMIC Text Editor" -> "notes.txt"; a leading "*"/"●" (unsaved) goes.
fn title_name(title: &str) -> &str {
    let t = [" — ", " – ", " - "].iter().filter_map(|sep| title.split_once(sep).map(|(a, _)| a)).next().unwrap_or(title);
    t.trim_start_matches(['*', '●', ' ']).trim()
}

/// The document or folder a window shows: the title as a path, or a path in the process's
/// arguments or open files that the title names, or the name under the cwd or home.
fn open_path(pid: u32, s: &Saved, title: &str) -> Option<String> {
    let name = title_name(title);
    let name = name.strip_prefix("~/").map(|r| home().join(r).to_string_lossy().into_owned()).unwrap_or(name.to_string());
    if name.starts_with('/') && Path::new(&name).exists() {
        return Some(name);
    }
    if name.is_empty() {
        return None;
    }
    let fds = fs::read_dir(format!("/proc/{pid}/fd"))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|d| fs::read_link(d.path()).ok())
        .map(|p| p.to_string_lossy().into_owned());
    let cands = s.argv.iter().skip(1).cloned().chain(fds);
    let mut by_name = cands.filter(|p| p.starts_with('/') && base(p) == name);
    if let Some(p) = by_name.next() {
        return Some(p);
    }
    let h = home();
    let mut tries = vec![h.join(&name)];
    if let Some(c) = &s.cwd {
        tries.insert(0, Path::new(c).join(&name));
    }
    if h.file_name().is_some_and(|n| n.to_string_lossy() == name) {
        tries.push(h.clone());
    }
    tries.into_iter().find(|p| p.exists()).map(|p| p.to_string_lossy().into_owned())
}

/// A terminal: its shells are its children. The one whose cwd the title shows (bash on Arch sets
/// "user@host:~/dir"), else the newest; what runs in it is its terminal's foreground group.
fn terminal(pid: u32, title: &str, s: &mut Saved) {
    let mut shells: Vec<(u32, u64, String)> = my_pids()
        .into_iter()
        .filter_map(|c| {
            let (ppid, _, start) = stat(c)?;
            (ppid == pid).then_some((c, start, link(c, "cwd")?))
        })
        .collect();
    let h = home().to_string_lossy().into_owned();
    let shown = title_name(title).rsplit_once(':').map(|(_, d)| d.trim().replacen('~', &h, 1));
    shells.sort_by_key(|(_, start, cwd)| (Some(cwd) == shown.as_ref(), *start));
    let Some((shell, _, cwd)) = shells.pop() else { return };
    s.cwd = Some(cwd);
    if let Some((_, tpgid, _)) = stat(shell) {
        if tpgid > 0 && tpgid as u32 != shell {
            s.command = Some(argv(tpgid as u32).join(" ")).filter(|c| !c.is_empty());
        }
    }
}

/// Chromium's URL for a window title, from the newest session file
/// (~/.config/chromium/Default/Sessions/Session_*): SNSS records, of which UpdateTabNavigation
/// (id 6) carries a pickle of tab id, index, URL and UTF-16 title. Chromium writes it a few
/// seconds after a page loads.
pub fn chromium_url(title: &str) -> Option<String> {
    let page = title.strip_suffix(" - Chromium").unwrap_or(title);
    let dir = home().join(".config/chromium/Default/Sessions");
    let newest = fs::read_dir(dir)
        .ok()?
        .flatten()
        .filter(|d| d.file_name().to_string_lossy().starts_with("Session_"))
        .max_by_key(|d| d.metadata().and_then(|m| m.modified()).ok())?;
    let navs = snss_navigations(&fs::read(newest.path()).ok()?);
    // Chromium often saves a navigation before its title is known: then the newest one.
    // ponytail: with several windows that may be another window's page; DevTools would be exact.
    let by_title = navs.iter().rev().find(|(_, t)| t == page).map(|(u, _)| u.clone());
    by_title.or_else(|| navs.last().map(|(u, _)| u.clone())).filter(|u| !u.is_empty())
}

/// (url, title) of each UpdateTabNavigation record, in file order.
pub fn snss_navigations(b: &[u8]) -> Vec<(String, String)> {
    let mut out = vec![];
    if b.len() < 8 || &b[..4] != b"SNSS" {
        return out;
    }
    let u32at = |p: usize| b.get(p..p + 4).map(|x| u32::from_le_bytes([x[0], x[1], x[2], x[3]]) as usize);
    let mut p = 8;
    while p + 3 <= b.len() {
        let size = u16::from_le_bytes([b[p], b[p + 1]]) as usize;
        let (id, body) = (b[p + 2], p + 3);
        p += 2 + size;
        if id != 6 || size < 1 || p > b.len() {
            continue;
        }
        // pickle: payload size, tab id, index, then the URL and the title.
        let q = body + 12;
        let Some(ulen) = u32at(q) else { continue };
        let Some(url) = b.get(q + 4..q + 4 + ulen) else { continue };
        let t = q + 4 + ulen.div_ceil(4) * 4;
        let Some(tlen) = u32at(t) else { continue };
        let Some(tb) = b.get(t + 4..t + 4 + tlen * 2) else { continue };
        let title: Vec<u16> = tb.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        out.push((String::from_utf8_lossy(url).into_owned(), String::from_utf16_lossy(&title)));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snss() {
        // One UpdateTabNavigation: pickle(size, tab 1, index 0, "http://a/", "A").
        let mut pickle = vec![];
        for v in [0u32, 1, 0, 9] {
            pickle.extend(v.to_le_bytes());
        }
        pickle.extend(b"http://a/\0\0\0");
        pickle.extend(1u32.to_le_bytes());
        pickle.extend([b'A', 0, 0, 0]);
        let mut f = b"SNSS".to_vec();
        f.extend(3u32.to_le_bytes());
        f.extend(((pickle.len() + 1) as u16).to_le_bytes());
        f.push(6);
        f.extend(pickle);
        assert_eq!(snss_navigations(&f), [("http://a/".to_string(), "A".to_string())]);
    }

    #[test]
    fn titles() {
        assert_eq!(title_name("*notes.txt — COSMIC Text Editor"), "notes.txt");
        assert_eq!(title_name("Documents"), "Documents");
    }
}
