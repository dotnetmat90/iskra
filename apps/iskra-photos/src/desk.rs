//! The desktop around a picture: the trash, the wallpaper (cosmic-bg), other apps for a file.

use crate::i18n::{self, tr, trf};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

fn home() -> PathBuf {
    PathBuf::from(std::env::var_os("HOME").unwrap_or_else(|| "/".into()))
}

/// Moves a file to the trash (freedesktop.org Trash spec, the one cosmic-files shows).
pub fn trash(p: &Path) -> Result<(), String> {
    let t = home().join(".local/share/Trash");
    let (files, info) = (t.join("files"), t.join("info"));
    std::fs::create_dir_all(&files).and_then(|_| std::fs::create_dir_all(&info)).map_err(|e| e.to_string())?;
    let name = p.file_name().ok_or(tr("no file name"))?.to_string_lossy().into_owned();
    let abs = std::path::absolute(p).map_err(|e| e.to_string())?;
    let enc: String = abs
        .to_string_lossy()
        .bytes()
        .map(|b| if b.is_ascii_alphanumeric() || b"/-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") })
        .collect();
    let s = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    // ponytail: DeletionDate in UTC (the spec asks for local time); file managers only sort by it.
    let (y, m, d) = civil(s / 86400);
    let date = format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}", s / 3600 % 24, s / 60 % 60, s % 60);
    for n in 1.. {
        let tn = if n == 1 { name.clone() } else { format!("{n}.{name}") };
        let Ok(mut f) = std::fs::File::create_new(info.join(format!("{tn}.trashinfo"))) else { continue };
        f.write_all(format!("[Trash Info]\nPath={enc}\nDeletionDate={date}\n").as_bytes()).map_err(|e| e.to_string())?;
        let to = files.join(&tn);
        return std::fs::rename(p, &to)
            .or_else(|_| std::fs::copy(p, &to).and_then(|_| std::fs::remove_file(p)))
            .map_err(|e| {
                let _ = std::fs::remove_file(info.join(format!("{tn}.trashinfo")));
                e.to_string()
            });
    }
    unreachable!()
}

/// Days since 1970-01-01 to (year, month, day).
fn civil(z: u64) -> (i64, u32, u32) {
    let z = z as i64 + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + (m <= 2) as i64, m, d)
}

/// cosmic-bg draws the wallpaper and reloads its config when it changes (as iskra-agent does).
pub fn set_wallpaper(file: &Path) -> Result<(), String> {
    // cosmic-bg shows still JPEG/PNG/WebP/BMP/TIFF; a GIF, SVG or ICO left the desktop plain grey.
    let ext = file.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    if !["jpg", "jpeg", "png", "webp", "bmp", "tif", "tiff"].contains(&ext.as_str()) {
        return Err(trf("the desktop cannot show .{} pictures as wallpaper (use JPEG, PNG or WebP)", &[&ext]));
    }
    let entry = format!(
        "(\n    output: \"all\",\n    source: Path({file:?}),\n    filter_by_theme: false,\n    rotation_frequency: 3600,\n    \
         transition_duration: 500,\n    filter_method: Lanczos,\n    scaling_mode: Zoom,\n    sampling_method: Alphanumeric,\n)\n"
    );
    for name in ["CosmicBackground", "CosmicBackground.Dark", "CosmicBackground.Light"] {
        let dir = home().join(format!(".config/cosmic/com.system76.{name}/v1"));
        std::fs::create_dir_all(&dir).and_then(|_| std::fs::write(dir.join("all"), &entry)).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// (name, Exec) of the apps whose .desktop file lists this MIME type, ours left out.
pub fn apps_for(mime: &str, me: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = vec![];
    for dir in [home().join(".local/share/applications"), "/usr/share/applications".into()] {
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let Ok(s) = std::fs::read_to_string(e.path()) else { continue };
            if e.file_name().to_string_lossy() == me {
                continue;
            }
            let (mut name, mut exec, mut mimes, mut hidden) = (None, None, "", false);
            let mut name_pl = None;
            for l in s.lines().skip_while(|l| l.trim() != "[Desktop Entry]").skip(1).take_while(|l| !l.starts_with('[')) {
                match l.split_once('=') {
                    Some(("Name", v)) => name = Some(v),
                    Some(("Name[pl]", v)) if i18n::polish() => name_pl = Some(v),
                    Some(("Exec", v)) => exec = Some(v),
                    Some(("MimeType", v)) => mimes = v,
                    Some(("NoDisplay" | "Hidden", "true")) => hidden = true,
                    _ => {}
                }
            }
            if let (Some(n), Some(x), false) = (name_pl.or(name), exec, hidden)
                && mimes.split(';').any(|m| m == mime)
                && !out.iter().any(|(o, _)| o == n)
            {
                out.push((n.into(), x.into()));
            }
        }
    }
    out.sort();
    out
}

/// Starts a .desktop Exec line with this file.
pub fn launch(exec: &str, file: &Path) -> Result<(), String> {
    let q = format!("'{}'", file.to_string_lossy().replace('\'', r"'\''"));
    let mut cmd = String::new();
    let mut it = exec.chars().peekable();
    let mut used = false;
    while let Some(c) = it.next() {
        if c == '%' {
            match it.next() {
                Some('f' | 'F' | 'u' | 'U') => {
                    cmd += &q;
                    used = true;
                }
                Some('%') => cmd.push('%'),
                _ => {}
            }
        } else {
            cmd.push(c);
        }
    }
    if !used {
        cmd = format!("{cmd} {q}");
    }
    use std::os::unix::process::CommandExt;
    std::process::Command::new("sh").arg("-c").arg(format!("exec {cmd}")).process_group(0).spawn().map(|_| ()).map_err(|e| e.to_string())
}

#[test]
fn civil_dates() {
    assert_eq!(civil(0), (1970, 1, 1));
    assert_eq!(civil(20423), (2025, 12, 1));
    assert_eq!(civil(11016), (2000, 2, 29));
}
