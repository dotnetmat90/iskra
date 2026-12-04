//! Spell check with spellbook (pure Rust Hunspell) and the system's Hunspell dictionaries.
//!
//! Dictionaries load on first use of a language, on a background thread; until one is ready
//! nothing is marked. Words the user adds go to ~/.config/iskra/writer/words.txt.

use crate::doc::{Document, Para};
use spellbook::Dictionary;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use unicode_segmentation::UnicodeSegmentation;

enum Slot {
    Loading,
    Ready(Arc<Dictionary>),
    Missing,
}

#[derive(Clone, Default)]
pub struct Spell {
    dicts: Arc<Mutex<HashMap<String, Slot>>>,
    user: Arc<Mutex<HashSet<String>>>,
    /// Bumped when a dictionary finishes loading or the user dictionary changes: cached results
    /// from before are stale.
    pub generation: Arc<std::sync::atomic::AtomicU64>,
    /// Called (from the loader thread) when a dictionary becomes ready.
    on_ready: Option<Arc<dyn Fn() + Send + Sync>>,
}

fn dirs() -> Vec<PathBuf> {
    let mut v = Vec::new();
    if let Some(d) = std::env::var_os("ISKRA_HUNSPELL_DIR") {
        v.push(PathBuf::from(d));
    }
    if let Some(h) = std::env::var_os("HOME") {
        v.push(PathBuf::from(h).join(".local/share/hunspell"));
    }
    v.extend(["/usr/share/hunspell", "/usr/share/myspell/dicts", "/usr/share/myspell"].map(PathBuf::from));
    v
}

/// "pl-PL" → "pl_PL"; a bare "pl" picks the first pl_* dictionary found.
fn find(lang: &str) -> Option<(PathBuf, PathBuf)> {
    let tag = lang.replace('-', "_");
    let base = tag.split('_').next().unwrap_or(&tag).to_lowercase();
    for d in dirs() {
        let exact = (d.join(format!("{tag}.aff")), d.join(format!("{tag}.dic")));
        if exact.0.exists() && exact.1.exists() {
            return Some(exact);
        }
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        let mut names: Vec<String> = rd.flatten().filter_map(|e| e.file_name().to_str().map(String::from)).collect();
        names.sort();
        for n in names {
            if let Some(stem) = n.strip_suffix(".aff") {
                if stem.to_lowercase().split('_').next() == Some(base.as_str()) && d.join(format!("{stem}.dic")).exists() {
                    return Some((d.join(&n), d.join(format!("{stem}.dic"))));
                }
            }
        }
    }
    None
}

fn user_file() -> PathBuf {
    let base = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".config"));
    base.join("iskra/writer/words.txt")
}

/// Hunspell files are UTF-8 nowadays; older ones (ISO-8859-2 Polish) are converted.
fn read_text(p: &PathBuf, aff: &str) -> Option<String> {
    let bytes = std::fs::read(p).ok()?;
    match String::from_utf8(bytes) {
        Ok(s) => Some(s),
        Err(e) => {
            let b = e.into_bytes();
            let latin2 = aff.contains("ISO8859-2") || aff.contains("ISO-8859-2");
            Some(b.iter().map(|&c| if latin2 { latin2_char(c) } else { c as char }).collect())
        }
    }
}

fn latin2_char(c: u8) -> char {
    const HI: [char; 96] = [
        '\u{A0}', 'Ą', '˘', 'Ł', '¤', 'Ľ', 'Ś', '§', '¨', 'Š', 'Ş', 'Ť', 'Ź', '\u{AD}', 'Ž', 'Ż', '°', 'ą', '˛', 'ł', '´', 'ľ', 'ś', 'ˇ', '¸', 'š', 'ş', 'ť', 'ź', '˝', 'ž', 'ż', 'Ŕ', 'Á', 'Â',
        'Ă', 'Ä', 'Ĺ', 'Ć', 'Ç', 'Č', 'É', 'Ę', 'Ë', 'Ě', 'Í', 'Î', 'Ď', 'Đ', 'Ń', 'Ň', 'Ó', 'Ô', 'Ő', 'Ö', '×', 'Ř', 'Ů', 'Ú', 'Ű', 'Ü', 'Ý', 'Ţ', 'ß', 'ŕ', 'á', 'â', 'ă', 'ä', 'ĺ', 'ć',
        'ç', 'č', 'é', 'ę', 'ë', 'ě', 'í', 'î', 'ď', 'đ', 'ń', 'ň', 'ó', 'ô', 'ő', 'ö', '÷', 'ř', 'ů', 'ú', 'ű', 'ü', 'ý', 'ţ', '˙',
    ];
    if c < 0xA0 { c as char } else { HI[(c - 0xA0) as usize] }
}

pub fn load(lang: &str) -> Option<Dictionary> {
    let (aff_p, dic_p) = find(lang)?;
    let aff_raw = String::from_utf8_lossy(&std::fs::read(&aff_p).ok()?).into_owned();
    let aff = read_text(&aff_p, &aff_raw)?;
    let dic = read_text(&dic_p, &aff_raw)?;
    Dictionary::new(&aff, &dic).ok()
}

impl Spell {
    pub fn stamp(&self) -> u64 {
        self.generation.load(std::sync::atomic::Ordering::Relaxed)
    }

    pub fn new(on_ready: impl Fn() + Send + Sync + 'static) -> Spell {
        let user = std::fs::read_to_string(user_file()).unwrap_or_default().lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect();
        Spell { dicts: Default::default(), user: Arc::new(Mutex::new(user)), generation: Default::default(), on_ready: Some(Arc::new(on_ready)) }
    }

    /// The dictionary for a language, if loaded; starts loading it otherwise.
    fn dict(&self, lang: &str) -> Option<Arc<Dictionary>> {
        let key = lang.to_string();
        let mut m = self.dicts.lock().unwrap();
        match m.get(&key) {
            Some(Slot::Ready(d)) => return Some(d.clone()),
            Some(_) => return None,
            None => {}
        }
        m.insert(key.clone(), Slot::Loading);
        let dicts = self.dicts.clone();
        let ready = self.on_ready.clone();
        let generation = self.generation.clone();
        std::thread::spawn(move || {
            let slot = match load(&key) {
                Some(d) => Slot::Ready(Arc::new(d)),
                None => Slot::Missing,
            };
            let ok = matches!(slot, Slot::Ready(_));
            dicts.lock().unwrap().insert(key, slot);
            generation.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            if let (true, Some(f)) = (ok, ready) {
                f();
            }
        });
        None
    }

    /// Whether a word needs no mark (unknown languages count as correct).
    pub fn ok(&self, word: &str, lang: &str) -> bool {
        if skip(word) || self.user.lock().unwrap().contains(word) {
            return true;
        }
        match self.dict(lang) {
            Some(d) => d.check(word),
            None => true,
        }
    }

    pub fn suggest(&self, word: &str, lang: &str) -> Vec<String> {
        let mut v = Vec::new();
        if let Some(d) = self.dict(lang) {
            d.suggest(word, &mut v);
        }
        v.truncate(8);
        v
    }

    pub fn add_word(&self, word: &str) {
        self.user.lock().unwrap().insert(word.to_string());
        self.generation.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let f = user_file();
        let _ = std::fs::create_dir_all(f.parent().unwrap());
        use std::io::Write;
        if let Ok(mut fh) = std::fs::OpenOptions::new().create(true).append(true).open(f) {
            let _ = writeln!(fh, "{word}");
        }
    }

    /// Misspelled words in a paragraph: byte ranges.
    ///
    /// Text without a language of its own (only the document default) is checked in Polish or
    /// English, whichever knows more of the paragraph's words.
    pub fn para(&self, doc: &Document, p: &Para) -> Vec<(usize, usize)> {
        let (_, base) = doc.resolve_para(p);
        let words: Vec<(usize, &str, String, bool)> = p
            .text
            .unicode_word_indices()
            .filter_map(|(off, w)| {
                let props = p.props_at(off);
                if props.rev != 0 && doc.set.revisions.get(props.rev as usize - 1).is_some_and(|r| r.kind == crate::doc::RevKind::Delete) {
                    return None;
                }
                let own = props.lang.is_some() || base.lang.as_deref() != doc.set.defaults_char.lang.as_deref();
                let c = doc.resolve_char(&base, &props);
                Some((off, w, c.lang.as_deref().unwrap_or("pl-PL").to_string(), own))
            })
            .collect();
        let default = words.iter().find(|w| !w.3).map(|w| w.2.clone());
        let guess = default.map(|d| {
            let other = if d.starts_with("en") { "pl-PL" } else { "en-US" };
            let score = |lang: &str| words.iter().filter(|w| !w.3 && !skip(w.1)).filter(|w| self.ok(w.1, lang)).count();
            if score(other) > score(&d) { other.to_string() } else { d }
        });
        words
            .iter()
            .filter(|(_, w, lang, own)| !self.ok(w, if *own { lang } else { guess.as_deref().unwrap_or(lang) }))
            .map(|(off, w, _, _)| (*off, off + w.len()))
            .collect()
    }
}

/// Numbers, single letters, codes with digits, ALL-CAPS abbreviations and links are not checked.
fn skip(w: &str) -> bool {
    let n = w.chars().count();
    n < 2 || w.chars().any(|c| c.is_ascii_digit() || c == '_' || c == '@') || (n <= 6 && w.chars().all(|c| !c.is_lowercase())) || w.contains("://")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs where the Hunspell dictionaries are installed (the Arch build chroot, Iskra Linux).
    #[test]
    fn polish_and_english() {
        let t = std::time::Instant::now();
        let Some(pl) = load("pl-PL") else { return eprintln!("no pl dictionary: skipped") };
        eprintln!("pl load {:?}", t.elapsed());
        let t = std::time::Instant::now();
        for w in ["zażółć", "gęślą", "jaźń", "Kraków", "dokumentów", "pisałem"] {
            assert!(pl.check(w), "{w}");
        }
        assert!(!pl.check("dokumnetów"));
        let mut s = Vec::new();
        pl.suggest("dokumnetów", &mut s);
        assert!(s.iter().any(|x| x == "dokumentów"), "{s:?}");
        eprintln!("pl suggest {:?}", t.elapsed());
        let en = load("en-US").expect("en dictionary");
        assert!(en.check("colour") || en.check("color"));
        assert!(!en.check("recieve"));
        assert!(skip("NATO") && skip("2026") && !skip("word"));
        assert_eq!(latin2_char(0xB1), 'ą');

        // Paragraph language is guessed when the text has none of its own.
        let sp = Spell::default();
        let _ = (sp.dict("pl-PL"), sp.dict("en-US"));
        while sp.dict("pl-PL").is_none() || sp.dict("en-US").is_none() {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let doc = Document::new();
        let marked = |t: &str| {
            let p = Para::new(t);
            sp.para(&doc, &p).into_iter().map(|(a, b)| t[a..b].to_string()).collect::<Vec<_>>()
        };
        assert_eq!(marked("This sentence has a speling mistake and recieve is wrong too."), ["speling", "recieve"]);
        assert_eq!(marked("To jest dokumnet z kilkoma błendami."), ["dokumnet", "błendami"]);
    }
}
