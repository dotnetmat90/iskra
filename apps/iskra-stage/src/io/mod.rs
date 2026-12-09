pub mod pptx;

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
        e => Err(format!("cannot open .{e} files yet")),
    }
}
