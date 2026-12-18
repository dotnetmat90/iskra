pub mod odp;
pub mod pptx;
pub mod write;
#[cfg(test)]
mod tests;

use crate::model::Deck;
use std::path::Path;

fn ext(path: &Path) -> String {
    path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase()
}

/// Opens a .pptx (also .pptm, .potx, .ppsx: the same package).
pub fn open(path: &Path) -> Result<Deck, String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    match ext(path).as_str() {
        "pptx" | "pptm" | "potx" | "ppsx" => pptx::open(&bytes),
        "odp" | "otp" => odp::open(&bytes),
        "ppt" | "pps" | "pot" => Err(crate::i18n::tr("Old .ppt files cannot be opened yet. Save the file as .pptx in PowerPoint or LibreOffice, then open that.").to_string()),
        e => Err(crate::i18n::trf("cannot open .{} files yet", &[e])),
    }
}

/// Writes `bytes` to `path` through a temporary file in the same folder, so a crash or a full
/// disk never leaves half a file where the user's deck was.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let tmp = path.with_extension("iskra-tmp");
    std::fs::write(&tmp, bytes).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        e.to_string()
    })
}

/// Saves the deck as .pptx at `path`.
pub fn save(deck: &Deck, path: &Path) -> Result<(), String> {
    write_atomic(path, &write::save(deck)?)
}
