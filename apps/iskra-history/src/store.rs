//! The history on disk: `history.jsonl`, an append-only log. Each line is an entry as it was last
//! changed (the newest line for an id wins) or `{"del":ID}`. Appending the entries that changed
//! costs a few hundred bytes; the old `history.json` rewrote the whole history on every change.
//! The log is compacted (rewritten with one line per live entry) when it holds mostly stale lines.
//! A `history.json` from an older version is read once and replaced by the log.

use std::io::Write;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::history::Entry;

pub struct Store {
    log: PathBuf,
    lines: usize,
}

impl Store {
    /// Reads the log (or the old history.json) in `dir`.
    pub fn load(dir: &Path) -> (Vec<Entry>, Store) {
        let log = dir.join("history.jsonl");
        let mut st = Store { log, lines: 0 };
        let mut entries: Vec<Entry> = vec![];
        let mut at = std::collections::HashMap::new();
        match std::fs::read_to_string(&st.log) {
            Ok(text) => {
                for line in text.lines() {
                    st.lines += 1;
                    // A line cut short by a crash or a full disk is skipped.
                    let Ok(v) = serde_json::from_str::<Value>(line) else { continue };
                    if let Some(id) = v.get("del").and_then(Value::as_u64) {
                        if let Some(i) = at.remove(&id) {
                            entries[i] = Entry::default(); // id 0 marks a hole, removed below
                        }
                    } else if let Ok(e) = serde_json::from_value::<Entry>(v) {
                        match at.get(&e.id) {
                            Some(&i) => entries[i] = e,
                            None => {
                                at.insert(e.id, entries.len());
                                entries.push(e);
                            }
                        }
                    }
                }
                entries.retain(|e| e.id != 0);
                entries.sort_by_key(|e| e.id);
            }
            Err(_) => {
                if let Some(old) = std::fs::read(dir.join("history.json")).ok().and_then(|b| serde_json::from_slice::<Vec<Entry>>(&b).ok()) {
                    entries = old;
                    st.compact(&entries);
                    let _ = std::fs::remove_file(dir.join("history.json"));
                }
            }
        }
        (entries, st)
    }

    /// Appends the changed entries and the deleted ids, in one write.
    pub fn append(&mut self, changed: &[&Entry], deleted: &[u64]) {
        let mut buf = Vec::new();
        for e in changed {
            let _ = serde_json::to_writer(&mut buf, e);
            buf.push(b'\n');
        }
        for id in deleted {
            let _ = writeln!(buf, "{{\"del\":{id}}}");
        }
        if buf.is_empty() {
            return;
        }
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&self.log) {
            let _ = f.write_all(&buf);
            self.lines += changed.len() + deleted.len();
        }
    }

    /// True when the log is more than half stale lines.
    pub fn wants_compact(&self, live: usize) -> bool {
        self.lines > 2 * live + 500
    }

    /// Rewrites the log with one line per entry, atomically.
    pub fn compact(&mut self, entries: &[Entry]) {
        let tmp = self.log.with_extension("jsonl.new");
        let mut buf = Vec::new();
        for e in entries {
            let _ = serde_json::to_writer(&mut buf, e);
            buf.push(b'\n');
        }
        if std::fs::write(&tmp, &buf).is_ok() && std::fs::rename(&tmp, &self.log).is_ok() {
            self.lines = entries.len();
        }
    }

    pub fn size(&self) -> u64 {
        std::fs::metadata(&self.log).map_or(0, |m| m.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn e(id: u64, title: &str) -> Entry {
        Entry { id, title: title.into(), ..Default::default() }
    }

    #[test]
    fn log_replays_changes_and_deletes() {
        let dir = std::env::temp_dir().join(format!("iskra-history-store-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (none, mut st) = Store::load(&dir);
        assert!(none.is_empty());
        st.append(&[&e(1, "a"), &e(2, "b")], &[]);
        st.append(&[&e(2, "b2"), &e(3, "c")], &[1]);
        // A half-written last line (a crash) is ignored.
        std::fs::OpenOptions::new().append(true).open(dir.join("history.jsonl")).unwrap().write_all(b"{\"id\":9,\"ti").unwrap();
        let (got, mut st) = Store::load(&dir);
        assert_eq!(got.iter().map(|x| (x.id, x.title.as_str())).collect::<Vec<_>>(), [(2, "b2"), (3, "c")]);
        assert!(st.wants_compact(0) || st.lines > 0);
        st.compact(&got);
        let (again, st) = Store::load(&dir);
        assert_eq!(again, got);
        assert_eq!(st.lines, 2);
        // An old history.json is taken over once.
        let old = std::env::temp_dir().join(format!("iskra-history-store-old-{}", std::process::id()));
        std::fs::create_dir_all(&old).unwrap();
        std::fs::write(old.join("history.json"), serde_json::to_vec(&[e(5, "old")]).unwrap()).unwrap();
        let (migrated, _) = Store::load(&old);
        assert_eq!(migrated.len(), 1);
        assert!(old.join("history.jsonl").exists() && !old.join("history.json").exists());
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&old);
    }
}
