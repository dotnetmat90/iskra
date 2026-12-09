//! The monthly quota: an append-only JSON-lines file per month (`usage-YYYY-MM.jsonl`), and an
//! in-memory index of each user's totals. No database (decision D7: no C on the server).
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::Write;
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Usage {
    #[serde(rename = "in", default)]
    pub input: u64,
    #[serde(rename = "out", default)]
    pub output: u64,
    #[serde(default)]
    pub secs: u64,
}

impl Usage {
    pub fn tokens(&self) -> u64 {
        self.input.saturating_add(self.output)
    }
}

#[derive(Serialize, Deserialize)]
struct Line {
    ts: u64,
    email: String,
    #[serde(flatten)]
    usage: Usage,
}

pub struct Quota {
    dir: PathBuf,
    index: HashMap<String, HashMap<String, Usage>>, // month -> email -> totals
}

impl Quota {
    pub fn open(dir: PathBuf) -> Quota {
        Quota { dir, index: HashMap::new() }
    }

    fn file(&self, month: &str) -> PathBuf {
        self.dir.join(format!("usage-{month}.jsonl"))
    }

    /// Loads a month's file the first time it is asked for.
    fn month(&mut self, month: &str) -> &mut HashMap<String, Usage> {
        if !self.index.contains_key(month) {
            let mut m: HashMap<String, Usage> = HashMap::new();
            if let Ok(text) = std::fs::read_to_string(self.file(month)) {
                for l in text.lines().filter_map(|l| serde_json::from_str::<Line>(l).ok()) {
                    add(m.entry(l.email).or_default(), l.usage);
                }
            }
            self.index.insert(month.to_string(), m);
        }
        self.index.get_mut(month).unwrap()
    }

    pub fn used(&mut self, month: &str, email: &str) -> Usage {
        self.month(month).get(email).copied().unwrap_or_default()
    }

    pub fn add(&mut self, month: &str, email: &str, ts: u64, u: Usage) -> std::io::Result<()> {
        let mut line = serde_json::to_string(&Line { ts, email: email.to_string(), usage: u }).unwrap_or_default();
        line.push('\n');
        std::fs::OpenOptions::new().create(true).append(true).open(self.file(month))?.write_all(line.as_bytes())?;
        add(self.month(month).entry(email.to_string()).or_default(), u);
        Ok(())
    }
}

fn add(to: &mut Usage, u: Usage) {
    to.input = to.input.saturating_add(u.input);
    to.output = to.output.saturating_add(u.output);
    to.secs = to.secs.saturating_add(u.secs);
}

/// (year, month, day) in UTC of a Unix time (Howard Hinnant's days-to-civil).
fn ymd(ts: u64) -> (i64, i64, i64) {
    let z = (ts / 86400) as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

/// "2026-12": the quota month of a Unix time (UTC).
pub fn month_key(ts: u64) -> String {
    let (y, m, _) = ymd(ts);
    format!("{y:04}-{m:02}")
}

/// "2027-01-01": the day the quota of the month of `ts` resets.
pub fn resets(ts: u64) -> String {
    let (y, m, _) = ymd(ts);
    if m == 12 { format!("{:04}-01-01", y + 1) } else { format!("{y:04}-{:02}-01", m + 1) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn month_maths() {
        assert_eq!(month_key(0), "1970-01");
        assert_eq!(month_key(1_798_761_599), "2026-12"); // 2026-12-31 23:59:59
        assert_eq!(resets(1_798_761_599), "2027-01-01");
        assert_eq!(month_key(1_798_761_600), "2027-01");
        assert_eq!(resets(1_709_164_800), "2024-03-01"); // 2024-02-29 (leap day)
        assert_eq!(month_key(1_709_164_800), "2024-02");
    }

    #[test]
    fn totals_survive_a_restart_and_months_are_separate() {
        let dir = std::env::temp_dir().join(format!("iskra-plus-quota-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut q = Quota::open(dir.clone());
        q.add("2026-12", "a@x.org", 1, Usage { input: 10, output: 5, secs: 0 }).unwrap();
        q.add("2026-12", "a@x.org", 2, Usage { input: 1, output: 1, secs: 7 }).unwrap();
        q.add("2027-01", "a@x.org", 3, Usage { input: 100, output: 0, secs: 0 }).unwrap();
        let mut again = Quota::open(dir.clone());
        assert_eq!(again.used("2026-12", "a@x.org"), Usage { input: 11, output: 6, secs: 7 });
        assert_eq!(again.used("2027-01", "a@x.org").tokens(), 100);
        assert_eq!(again.used("2026-12", "b@x.org"), Usage::default());
        // A torn last line is skipped.
        std::fs::OpenOptions::new().append(true).open(dir.join("usage-2026-12.jsonl")).unwrap().write_all(b"{\"ts\":9,\"em").unwrap();
        assert_eq!(Quota::open(dir.clone()).used("2026-12", "a@x.org").tokens(), 17);
        let _ = std::fs::remove_dir_all(dir);
    }
}
