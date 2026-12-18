//! API keys: ~/.config/iskra/keys/<provider id>, file 0600, folder 0700 (AI Plus's sign-in token is
//! the same, in ~/.config/iskra/ai-plus-token). Nothing else in Iskra
//! reads or writes a key file. A key never goes into ai.toml, a log, a command line or another
//! program's config.
use crate::i18n::{tr, trf};
use std::io::Write;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

pub fn home() -> PathBuf {
    PathBuf::from(std::env::var_os("HOME").unwrap_or_default())
}

pub fn config_dir() -> PathBuf {
    home().join(".config/iskra")
}

fn dir() -> PathBuf {
    config_dir().join("keys")
}

/// Provider ids are file names: letters, digits, '-' and '_' only (no "../").
pub fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// Where the Iskra AI Plus sign-in token lives: the one key that is not in `keys/`. Nothing else in
/// Iskra names this file.
pub fn plus_token_path() -> PathBuf {
    config_dir().join("ai-plus-token")
}

fn file(id: &str) -> Result<PathBuf, String> {
    if id == "plus" {
        return Ok(plus_token_path());
    }
    if valid_id(id) { Ok(dir().join(id)) } else { Err(trf("bad provider id {}", &[&format!("{id:?}")])) }
}

/// Writes `bytes` to `path` with mode 0600 from the first byte (a temp file, then a rename, so an
/// old file's looser mode cannot stay and a crash cannot leave half a file).
pub(crate) fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let tmp = path.with_extension(format!("tmp{}", std::process::id()));
    let _ = std::fs::remove_file(&tmp);
    let mut out = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&tmp)?;
    let done = out.write_all(bytes).and_then(|_| out.sync_all());
    drop(out);
    match done.and_then(|_| std::fs::rename(&tmp, path)) {
        Ok(()) => Ok(()),
        Err(e) => {
            let _ = std::fs::remove_file(&tmp);
            Err(e)
        }
    }
}

pub fn get(id: &str) -> Option<String> {
    let key = std::fs::read_to_string(file(id).ok()?).ok()?;
    let key = key.trim();
    (!key.is_empty()).then(|| key.to_string())
}

pub fn has(id: &str) -> bool {
    get(id).is_some()
}

pub fn set(id: &str, key: &str) -> Result<(), String> {
    let path = file(id)?;
    let key = key.trim();
    if key.is_empty() || key.contains(['\n', '\r']) {
        return Err(tr("The key is empty or has more than one line.").into());
    }
    let d = path.parent().map(Path::to_path_buf).unwrap_or_else(dir);
    std::fs::create_dir_all(&d).map_err(|e| format!("{}: {e}", d.display()))?;
    std::fs::set_permissions(&d, std::fs::Permissions::from_mode(0o700)).map_err(|e| e.to_string())?;
    write_private(&path, key.as_bytes()).map_err(|e| format!("{}: {e}", path.display()))
}

pub fn remove(id: &str) {
    if let Ok(p) = file(id) {
        let _ = std::fs::remove_file(p);
    }
}

/// Replaces every occurrence of the key in `text` (error strings, logs).
pub fn scrub(text: &str, key: &str) -> String {
    if key.len() < 4 { text.to_string() } else { text.replace(key, "***") }
}
