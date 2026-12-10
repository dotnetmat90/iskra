//! Files: .xlsx (our own package code), .ods (calamine to read, our own writer), .csv/.tsv. Nothing
//! here touches the UI.

pub mod csv;
pub mod ods;
pub mod xlsx;

use crate::model::{Cell, Formula, Pos, Sheet, Style, Value, Workbook};
use std::path::Path;

fn ext(path: &Path) -> String {
    path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase()
}

/// Opens .xlsx/.xlsm, .ods or .csv/.tsv/.txt by extension, and recalculates every formula.
pub fn open(path: &Path) -> Result<Workbook, String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    let mut wb = match ext(path).as_str() {
        "ods" => ods::read(&bytes)?,
        "csv" | "tsv" | "txt" => csv::read(&bytes, path.file_stem().and_then(|s| s.to_str()).unwrap_or("Sheet1"))?,
        _ => xlsx::read(&bytes)?,
    };
    wb.recalc_all();
    Ok(wb)
}

/// Saves by extension: .xlsx (the default), .ods, .csv or .tsv (the first sheet).
pub fn save(wb: &Workbook, path: &Path) -> Result<(), String> {
    let bytes = match ext(path).as_str() {
        "ods" => ods::write(wb)?,
        "csv" => csv::write(wb, 0, None).into_bytes(),
        "tsv" => csv::write(wb, 0, Some('\t')).into_bytes(),
        _ => xlsx::write(wb)?,
    };
    iskra_office_core::files::write_atomic(path, &bytes)
}

/// A cell as the file formats carry it: the value (for a formula, its last result), the
/// formula, and the style.
pub struct FileCell {
    pub pos: Pos,
    pub value: Value,
    pub formula: Option<String>,
    pub style: Style,
}

/// Puts cells into a sheet, interning their styles.
pub fn fill(wb: &mut Workbook, sheet: &mut Sheet, cells: Vec<FileCell>) {
    let mut plain = Vec::with_capacity(cells.len());
    for c in cells {
        let style = wb.styles.intern(c.style);
        if let Some(f) = c.formula {
            sheet.load_formula(c.pos, Formula::new(f));
        }
        if !c.value.is_empty() || style != 0 {
            plain.push((c.pos, Cell { value: c.value, style }));
        } else if sheet.formula(c.pos).is_some() {
            plain.push((c.pos, Cell { value: Value::Empty, style }));
        }
    }
    plain.sort_by_key(|(p, _)| p.key());
    sheet.load(plain);
}
