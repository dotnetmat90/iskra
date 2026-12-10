//! File handling the apps share: atomic writes, crash-recovery files and the user's template folder.

use std::path::{Path, PathBuf};

fn ext(path: &Path) -> String {
    path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase()
}

/// Writes next to the target, then renames: a crash mid-write never leaves half a file.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let tmp = path.with_extension(format!("{}.part", ext(path)));
    std::fs::write(&tmp, bytes).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, path).map_err(|e| e.to_string())
}

/// The crash-recovery files of one app: `~/.local/share/iskra/<app>/recovery/`.
#[derive(Clone, Copy)]
pub struct Recovery {
    /// Directory name under `iskra/` ("writer", "grid").
    pub app: &'static str,
    /// Extension of the recovery files ("docx", "xlsx").
    pub ext: &'static str,
    /// Prefix of the owner process's name in /proc/<pid>/comm ("iskra-writer").
    pub comm: &'static str,
}

impl Recovery {
    pub fn dir(&self) -> PathBuf {
        let base = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".local/share"));
        base.join("iskra").join(self.app).join("recovery")
    }

    /// The recovery file for a document: one per original path (or per untitled window).
    pub fn path(&self, original: Option<&Path>, id: u32) -> PathBuf {
        let name = match original {
            Some(p) => {
                use std::hash::{Hash, Hasher};
                let mut h = std::collections::hash_map::DefaultHasher::new();
                p.hash(&mut h);
                format!("{}-{:08x}.{}", p.file_stem().and_then(|s| s.to_str()).unwrap_or("doc"), h.finish() as u32, self.ext)
            }
            None => format!("untitled-{id}.{}", self.ext),
        };
        self.dir().join(name)
    }

    /// Recovery files left by a crash: (file, original path if known).
    pub fn recoverable(&self) -> Vec<(PathBuf, Option<PathBuf>)> {
        let Ok(rd) = std::fs::read_dir(self.dir()) else { return Vec::new() };
        let mut v: Vec<_> = rd
            .flatten()
            .map(|e| e.path())
            .filter(|p| ext(p) == self.ext && !self.owner_alive(p))
            .map(|p| {
                let orig = std::fs::read_to_string(p.with_extension("path")).ok().map(PathBuf::from);
                (p, orig)
            })
            .collect();
        v.sort();
        v
    }

    /// Whether the app that keeps this recovery file is still running (its file is not ours to
    /// offer then). The owner's pid is in `<file>.pid`; older files carry it in "untitled-<pid>".
    fn owner_alive(&self, p: &Path) -> bool {
        let pid = std::fs::read_to_string(p.with_extension("pid"))
            .ok()
            .and_then(|s| s.trim().parse::<u32>().ok())
            .or_else(|| p.file_stem()?.to_str()?.strip_prefix("untitled-")?.parse().ok());
        let Some(pid) = pid else { return false };
        pid != std::process::id() && std::fs::read_to_string(format!("/proc/{pid}/comm")).is_ok_and(|c| c.starts_with(self.comm))
    }

    /// Writes the document's bytes as its recovery file, with the owner's pid and original path.
    pub fn write(&self, bytes: &[u8], original: Option<&Path>, id: u32) -> Result<PathBuf, String> {
        let p = self.path(original, id);
        std::fs::create_dir_all(self.dir()).map_err(|e| e.to_string())?;
        write_atomic(&p, bytes)?;
        let _ = std::fs::write(p.with_extension("pid"), std::process::id().to_string());
        if let Some(o) = original {
            let _ = std::fs::write(p.with_extension("path"), o.to_string_lossy().as_bytes());
        }
        Ok(p)
    }

    pub fn drop_file(file: &Path) {
        let _ = std::fs::remove_file(file);
        let _ = std::fs::remove_file(file.with_extension("path"));
        let _ = std::fs::remove_file(file.with_extension("pid"));
    }
}

/// `~/Templates/Iskra`: the user's own templates, for every Iskra app.
pub fn user_templates_dir() -> PathBuf {
    PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join("Templates/Iskra")
}

/// Files with one of `exts` (lowercase) in [`user_templates_dir`] (empty if it is missing), as
/// (name, path), sorted.
pub fn user_templates(exts: &[&str]) -> Vec<(String, PathBuf)> {
    let Ok(rd) = std::fs::read_dir(user_templates_dir()) else { return Vec::new() };
    let mut v: Vec<_> = rd.flatten().map(|e| e.path()).filter(|p| exts.contains(&ext(p).as_str())).filter_map(|p| Some((p.file_stem()?.to_str()?.to_string(), p))).collect();
    v.sort();
    v
}
