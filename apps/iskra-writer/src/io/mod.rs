pub mod docx;
pub mod omml;
pub mod odt;
pub mod rtf;
pub mod text;
pub mod xml;

use crate::doc::Document;
use std::path::{Path, PathBuf};

fn ext(path: &Path) -> String {
    path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase()
}

/// Opens .docx, .dotx, .odt, .rtf, .md or .txt (by extension; anything else is tried as .docx, then as text).
pub fn open(path: &Path) -> Result<Document, String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    match ext(path).as_str() {
        "md" | "markdown" => Ok(text::import(&String::from_utf8_lossy(&bytes), true)),
        "txt" | "text" => Ok(text::import(&String::from_utf8_lossy(&bytes), false)),
        "odt" => odt::read(&bytes),
        "rtf" => rtf::read(&bytes),
        "docx" | "dotx" | "docm" | "dotm" => docx::read(&bytes),
        _ => docx::read(&bytes).or_else(|e| if bytes.starts_with(b"PK") { Err(e) } else { Ok(text::import(&String::from_utf8_lossy(&bytes), false)) }),
    }
}

/// Saves as .docx, .dotx (Word template), .odt, .rtf, .md or .txt by extension. (PDF needs a layout: see render::pdf.)
pub fn save(doc: &Document, path: &Path) -> Result<(), String> {
    let bytes = match ext(path).as_str() {
        "md" | "markdown" => text::markdown(doc).into_bytes(),
        "txt" | "text" => text::plain(doc).into_bytes(),
        "odt" => odt::write(doc)?,
        "rtf" => rtf::write(doc),
        "dotx" => docx::write_as(doc, true)?,
        _ => docx::write(doc)?,
    };
    write_atomic(path, &bytes)
}

/// Writes next to the target, then renames: a crash mid-write never leaves half a file.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let tmp = path.with_extension(format!("{}.part", ext(path)));
    std::fs::write(&tmp, bytes).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, path).map_err(|e| e.to_string())
}

/// Crash recovery: ~/.local/share/iskra/writer/recovery.
pub fn recovery_dir() -> PathBuf {
    let base = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".local/share"));
    base.join("iskra/writer/recovery")
}

/// The recovery file for a document: one per original path (or per untitled window).
pub fn recovery_path(original: Option<&Path>, id: u32) -> PathBuf {
    let name = match original {
        Some(p) => {
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            p.hash(&mut h);
            format!("{}-{:08x}.docx", p.file_stem().and_then(|s| s.to_str()).unwrap_or("doc"), h.finish() as u32)
        }
        None => format!("untitled-{id}.docx"),
    };
    recovery_dir().join(name)
}

/// Recovery files left by a crash: (file, original path if known).
pub fn recoverable() -> Vec<(PathBuf, Option<PathBuf>)> {
    let Ok(rd) = std::fs::read_dir(recovery_dir()) else { return Vec::new() };
    let mut v: Vec<_> = rd
        .flatten()
        .map(|e| e.path())
        .filter(|p| ext(p) == "docx" && !owner_alive(p))
        .map(|p| {
            let orig = std::fs::read_to_string(p.with_extension("path")).ok().map(PathBuf::from);
            (p, orig)
        })
        .collect();
    v.sort();
    v
}

/// Whether the Writer that keeps this recovery file is still running (its file is not ours to
/// offer then). The owner's pid is in `<file>.pid`; older files carry it in "untitled-<pid>".
fn owner_alive(p: &Path) -> bool {
    let pid = std::fs::read_to_string(p.with_extension("pid"))
        .ok()
        .and_then(|s| s.trim().parse::<u32>().ok())
        .or_else(|| p.file_stem()?.to_str()?.strip_prefix("untitled-")?.parse().ok());
    let Some(pid) = pid else { return false };
    pid != std::process::id() && std::fs::read_to_string(format!("/proc/{pid}/comm")).is_ok_and(|c| c.starts_with("iskra-writer"))
}

pub fn write_recovery(doc: &Document, original: Option<&Path>, id: u32) -> Result<PathBuf, String> {
    let p = recovery_path(original, id);
    std::fs::create_dir_all(recovery_dir()).map_err(|e| e.to_string())?;
    write_atomic(&p, &docx::write(doc)?)?;
    let _ = std::fs::write(p.with_extension("pid"), std::process::id().to_string());
    if let Some(o) = original {
        let _ = std::fs::write(p.with_extension("path"), o.to_string_lossy().as_bytes());
    }
    Ok(p)
}

pub fn drop_recovery(file: &Path) {
    let _ = std::fs::remove_file(file);
    let _ = std::fs::remove_file(file.with_extension("path"));
    let _ = std::fs::remove_file(file.with_extension("pid"));
}
