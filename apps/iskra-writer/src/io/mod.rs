pub mod docx;
pub mod omml;
pub mod odt;
pub mod rtf;
pub mod text;
pub use iskra_office_core::xml;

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

pub use iskra_office_core::files::write_atomic;
use iskra_office_core::files::Recovery;

/// Crash recovery: ~/.local/share/iskra/writer/recovery.
const RECOVERY: Recovery = Recovery { app: "writer", ext: "docx", comm: "iskra-writer" };

/// Recovery files left by a crash: (file, original path if known).
pub fn recoverable() -> Vec<(PathBuf, Option<PathBuf>)> {
    RECOVERY.recoverable()
}

pub fn write_recovery(doc: &Document, original: Option<&Path>, id: u32) -> Result<PathBuf, String> {
    RECOVERY.write(&docx::write(doc)?, original, id)
}

pub fn drop_recovery(file: &Path) {
    Recovery::drop_file(file)
}
