//! Font lookup: documents name fonts that may not be installed (Calibri, Times New Roman), so
//! each name resolves to an installed family, preferring metric-compatible ones.

use cosmic_text::FontSystem;
use std::collections::HashMap;

const SANS: &[&str] = &["Inter", "Noto Sans", "DejaVu Sans", "Liberation Sans", "Arimo", "Helvetica Neue", "Helvetica", "Arial"];
const SERIF: &[&str] = &["Noto Serif", "Liberation Serif", "Tinos", "DejaVu Serif", "Times New Roman", "Times"];
const MONO: &[&str] = &["JetBrains Mono", "Noto Sans Mono", "DejaVu Sans Mono", "Liberation Mono", "Cousine", "Menlo", "Courier New"];

/// Metric-compatible stand-ins first, then the look-alike class.
fn substitutes(name: &str) -> (&'static [&'static str], &'static [&'static str]) {
    let n = name.to_lowercase();
    let exact: &'static [&'static str] = match n.as_str() {
        "calibri" | "calibri light" => &["Carlito"],
        "cambria" | "cambria math" => &["Caladea"],
        "arial" | "helvetica" | "arial nova" => &["Liberation Sans", "Arimo", "Helvetica", "Arial"],
        "times new roman" | "times" => &["Liberation Serif", "Tinos", "Times New Roman", "Times"],
        "courier new" | "courier" => &["Liberation Mono", "Cousine", "Courier New"],
        "georgia" => &["Gelasio"],
        "aptos" | "segoe ui" | "verdana" | "tahoma" => &["Inter", "Noto Sans"],
        _ => &[],
    };
    let class = if ["mono", "courier", "consol", "code"].iter().any(|k| n.contains(k)) {
        MONO
    } else if ["serif", "times", "roman", "garamond", "book", "cambria", "georgia", "palatino", "minion", "caladea"].iter().any(|k| n.contains(k)) && !n.contains("sans") {
        SERIF
    } else {
        SANS
    };
    (exact, class)
}

#[derive(Default)]
pub struct FontMap {
    resolved: HashMap<String, String>,
    families: Option<Vec<String>>,
}

impl FontMap {
    fn families(&mut self, fs: &FontSystem) -> &Vec<String> {
        self.families.get_or_insert_with(|| {
            let mut v: Vec<String> = fs.db().faces().flat_map(|f| f.families.iter().map(|(n, _)| n.clone())).collect();
            v.sort();
            v.dedup();
            v
        })
    }

    /// Installed families, for the font picker.
    pub fn list(&mut self, fs: &FontSystem) -> Vec<String> {
        self.families(fs).clone()
    }

    pub fn resolve(&mut self, fs: &FontSystem, name: &str) -> String {
        if let Some(r) = self.resolved.get(name) {
            return r.clone();
        }
        let fams = self.families(fs);
        let has = |n: &str| fams.iter().any(|f| f.eq_ignore_ascii_case(n));
        let r = if has(name) {
            fams.iter().find(|f| f.eq_ignore_ascii_case(name)).unwrap().clone()
        } else {
            let (exact, class) = substitutes(name);
            exact.iter().chain(class.iter()).chain(SANS.iter()).find(|n| has(n)).map(|s| s.to_string()).unwrap_or_else(|| fams.first().cloned().unwrap_or_default())
        };
        self.resolved.insert(name.to_string(), r.clone());
        r
    }
}
