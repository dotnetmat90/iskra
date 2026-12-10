//! `iskra-history gen-test-data [days=365] [per_day=150]`: a made-up history for benchmarks
//! (tools/vm/history-bench.sh). Hidden subcommand. Writes history.json and one fake thumbnail per
//! entry into the state dir, so stop the daemon first. Deterministic, no `rand`.

use std::time::{SystemTime, UNIX_EPOCH};

use crate::history::{Entry, Saved};

const APPS: [(&str, &str); 6] = [
    ("com.system76.CosmicTerm", "~/iskra — COSMIC Terminal"),
    ("com.system76.CosmicEdit", "notes.txt — COSMIC Text Editor"),
    ("com.system76.CosmicFiles", "Documents"),
    ("chromium", "Iskra Linux - Chromium"),
    ("org.iskra.Writer", "Raport.docx — Iskra Writer"),
    ("org.iskra.Player", "film.mkv — Iskra Player"),
];

struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        self.0 >> 33
    }
}

/// A window-like picture: a pale page with bars of "text" in various greys (a few KB as JPEG,
/// like a real shot of a document; a flat fill would be unrealistically small).
fn fake_thumb(seed: u64) -> Vec<u8> {
    let mut r = Lcg(seed);
    let (w, h) = (crate::THUMB.0 as usize, crate::THUMB.1 as usize);
    let mut rgb = [240 - (seed % 20) as u8, 238, 232].repeat(w * h);
    for line in 0..24 {
        let (y, x0) = (8 + line * 7, 12 + (r.next() % 40) as usize);
        let len = 80 + (r.next() % 200) as usize;
        let grey = (40 + r.next() % 120) as u8;
        for dy in 0..5 {
            if y + dy >= h {
                break;
            }
            for x in x0..(x0 + len).min(w - 8) {
                // words: a gap every few pixels
                if (x / 7 + line) % 5 != 0 {
                    let i = ((y + dy) * w + x) * 3;
                    rgb[i..i + 3].copy_from_slice(&[grey, grey, grey]);
                }
            }
        }
    }
    let mut jpeg = Vec::new();
    jpeg_encoder::Encoder::new(&mut jpeg, 70).encode(&rgb, w as u16, h as u16, jpeg_encoder::ColorType::Rgb).unwrap();
    jpeg
}

pub fn run(args: &[String]) {
    let arg = |k: &str, d: u64| args.iter().find_map(|a| a.strip_prefix(&format!("{k}="))?.parse().ok()).unwrap_or(d);
    let (days, per_day) = (arg("days", 365), arg("per_day", 150));
    let dir = crate::state_dir();
    std::fs::create_dir_all(dir.join("thumbs")).expect("state dir");
    let templates: Vec<Vec<u8>> = (0..16).map(fake_thumb).collect();
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
    let mut r = Lcg(7);
    let (mut entries, mut id) = (vec![], 0u64);
    for day in (0..days).rev() {
        // An 8-hour working day starting at 09:00 UTC, entries back to back.
        let mut t = now - day * 86_400_000 - (now % 86_400_000) + 9 * 3_600_000;
        for _ in 0..per_day {
            id += 1;
            let (app_id, title) = APPS[(r.next() % APPS.len() as u64) as usize];
            let used = 8 * 3_600_000 / per_day.max(1);
            std::fs::write(dir.join(format!("thumbs/{id}.jpg")), &templates[(id % 16) as usize]).expect("write thumb");
            entries.push(Entry {
                id,
                time: t,
                until: t + used - 1000,
                app_id: app_id.into(),
                title: format!("{title} {}", r.next() % 50),
                workspace: "1".into(),
                window: format!("test-{id}"),
                saved: Saved::default(),
                thumb: true,
                ..Default::default()
            });
            t += used;
        }
    }
    std::fs::write(dir.join("history.json"), serde_json::to_vec(&entries).unwrap()).expect("write history.json");
    println!("{} entries, {} days, in {}", entries.len(), days, dir.display());
}
