//! Golden tests: spreadsheets written by Excel and LibreOffice carry the value each formula
//! produced. Load one, drop those values, recalculate with our engine and compare. The files
//! live in tests/golden/ (sources in SOURCES.md); `GOLDEN_DIR=<dir> cargo test survey -- --ignored
//! --nocapture` runs the same comparison over a whole corpus (tools/corpus-fetch.sh grid).

use crate::model::{Cell, ErrKind, Formula, Pos, Sheet, Value, Workbook};
use calamine::{CellErrorType, Data, Reader, open_workbook_auto};
use std::collections::BTreeMap;
use std::path::Path;

const VOLATILE: [&str; 6] = ["TODAY(", "NOW(", "RAND(", "RANDBETWEEN(", "INDIRECT(", "INFO("];

fn from_calamine(d: &Data) -> Option<Value> {
    Some(match d {
        Data::Empty => Value::Empty,
        Data::Int(i) => Value::Num(*i as f64),
        Data::Float(f) => Value::Num(*f),
        Data::String(s) | Data::DateTimeIso(s) | Data::DurationIso(s) => Value::text(s.clone()),
        Data::Bool(b) => Value::Bool(*b),
        Data::DateTime(t) => Value::Num(t.as_f64()),
        Data::Error(e) => Value::Err(match e {
            CellErrorType::Div0 => ErrKind::Div0,
            CellErrorType::NA => ErrKind::Na,
            CellErrorType::Name => ErrKind::Name,
            CellErrorType::Null => ErrKind::Null,
            CellErrorType::Num => ErrKind::Num,
            CellErrorType::Ref => ErrKind::Ref,
            CellErrorType::Value => ErrKind::Value,
            _ => return None,
        }),
    })
}

fn same(got: &Value, want: &Value) -> bool {
    match (got, want) {
        (Value::Num(a), Value::Num(b)) => (a - b).abs() <= 1e-9 * a.abs().max(b.abs()) || (a - b).abs() < 1e-12,
        (Value::Empty, Value::Text(t)) | (Value::Text(t), Value::Empty) => t.is_empty(),
        (Value::Empty, Value::Num(n)) | (Value::Num(n), Value::Empty) => *n == 0.0,
        _ => got == want,
    }
}

/// Function names used by a formula (an identifier directly followed by an opening bracket).
fn functions(f: &str) -> Vec<String> {
    let (mut out, mut word, mut quote) = (vec![], String::new(), false);
    for c in f.chars() {
        if c == '"' {
            quote = !quote;
        }
        if quote || !(c.is_ascii_alphanumeric() || c == '.' || c == '_') {
            if c == '(' && !quote && word.chars().next().is_some_and(|c| c.is_ascii_alphabetic()) {
                out.push(word.trim_start_matches("_xlfn.").to_uppercase());
            }
            word.clear();
        } else {
            word.push(c);
        }
    }
    out
}

#[derive(Default)]
pub struct Report {
    pub cells: usize,
    pub fails: Vec<String>,
    pub funcs: BTreeMap<String, usize>,
    pub skipped: usize,
}

pub fn run(path: &Path) -> Result<Report, String> {
    let mut book = open_workbook_auto(path).map_err(|e| format!("{e}"))?;
    let mut wb = Workbook::new();
    wb.sheets.clear();
    let mut want: Vec<(usize, Pos, String, Value)> = vec![];
    for name in book.sheet_names() {
        let mut sh = Sheet::new(name.clone());
        let vals = book.worksheet_range(&name).map_err(|e| format!("{e}"))?;
        let forms = book.worksheet_formula(&name).map_err(|e| format!("{e}"))?;
        let si = wb.sheets.len();
        let at = |start: Option<(u32, u32)>, i: usize, j: usize| {
            let (r0, c0) = start.unwrap_or((0, 0));
            Pos::new(r0 + i as u32, c0 + j as u32)
        };
        let mut cells = vec![];
        for (i, row) in vals.rows().enumerate() {
            for (j, d) in row.iter().enumerate() {
                if let Some(v) = from_calamine(d)
                    && !v.is_empty()
                {
                    cells.push((at(vals.start(), i, j), Cell { value: v, style: 0 }));
                }
            }
        }
        sh.load(cells);
        for (i, row) in forms.rows().enumerate() {
            for (j, f) in row.iter().enumerate() {
                let f = f.trim_start_matches('=');
                if f.is_empty() {
                    continue;
                }
                let p = at(forms.start(), i, j);
                let cached = from_calamine(&vals.get_value((p.row - vals.start().map_or(0, |s| s.0), p.col - vals.start().map_or(0, |s| s.1))).cloned().unwrap_or(Data::Empty));
                match cached {
                    Some(v) if !VOLATILE.iter().any(|w| f.to_uppercase().contains(w)) => {
                        // The cell has to exist so that recalculation has somewhere to write.
                        sh.load([(p, Cell { value: Value::Empty, style: 0 })]);
                        sh.load_formula(p, Formula::new(f.to_string()));
                        want.push((si, p, f.to_string(), v));
                    }
                    _ => {}
                }
            }
        }
        wb.sheets.push(sh);
    }
    for (n, r) in book.defined_names() {
        wb.names.insert(n.clone(), r.clone());
    }
    wb.now = Some(45458.4375);
    wb.recalc_all();
    let mut rep = Report::default();
    for (si, p, f, w) in want {
        let got = wb.sheets[si].value(p).clone();
        rep.cells += 1;
        if same(&got, &w) {
            for name in functions(&f) {
                *rep.funcs.entry(name).or_default() += 1;
            }
        } else {
            rep.fails.push(format!("{}!{}!{}: ={f} got {got:?} want {w:?}", path.file_name().unwrap().to_string_lossy(), wb.sheets[si].name, p.a1()));
        }
    }
    Ok(rep)
}

fn files(dir: &Path) -> Vec<std::path::PathBuf> {
    let mut v: Vec<_> = std::fs::read_dir(dir)
        .map(|d| d.filter_map(|e| e.ok()).map(|e| e.path()).filter(|p| matches!(p.extension().and_then(|e| e.to_str()), Some("xlsx" | "xls" | "ods"))).collect())
        .unwrap_or_default();
    v.sort();
    v
}

/// T5.3 acceptance: every formula cell of the files in tests/golden reproduces the cached value,
/// across at least 300 cells and 60 different functions.
#[test]
fn golden_files_reproduce_their_cached_values() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden");
    let (mut cells, mut fails, mut funcs) = (0, vec![], BTreeMap::<String, usize>::new());
    for f in files(&dir) {
        let r = run(&f).unwrap_or_else(|e| panic!("{}: {e}", f.display()));
        eprintln!("{}: {}/{} cells", f.file_name().unwrap().to_string_lossy(), r.cells - r.fails.len(), r.cells);
        cells += r.cells;
        fails.extend(r.fails);
        for (k, n) in r.funcs {
            *funcs.entry(k).or_default() += n;
        }
    }
    eprintln!("{cells} formula cells, {} functions: {}", funcs.len(), funcs.keys().cloned().collect::<Vec<_>>().join(" "));
    assert!(fails.is_empty(), "{} of {cells} cells differ:\n{}", fails.len(), fails.join("\n"));
    assert!(cells >= 300, "only {cells} formula cells");
    assert!(funcs.len() >= 60, "only {} functions", funcs.len());
}

/// Survey over a corpus directory, for choosing golden files. Not a test of anything.
#[test]
#[ignore]
fn survey() {
    let Ok(dir) = std::env::var("GOLDEN_DIR") else { return };
    for f in files(Path::new(&dir)) {
        let name = f.file_name().unwrap().to_string_lossy().to_string();
        match std::panic::catch_unwind(|| run(&f)) {
            Ok(Ok(r)) if r.cells > 0 => {
                println!("{name}\t{}\t{}\t{}", r.cells, r.fails.len(), r.funcs.keys().cloned().collect::<Vec<_>>().join(","));
                for x in r.fails.iter().take(3) {
                    println!("  FAIL {x}");
                }
            }
            Ok(Ok(_)) => {}
            Ok(Err(e)) => println!("{name}\tERR {e}"),
            Err(_) => println!("{name}\tPANIC"),
        }
    }
}
