//! iskra-info: the spark and what this computer is, for the terminal (like fastfetch).
//! With --auto (ion's startup file) it only prints in a user's interactive terminal.

use std::io::IsTerminal;

const VIOLET: (u8, u8, u8) = (0x8f, 0x8c, 0xff);
const PINK: (u8, u8, u8) = (0xf2, 0x8f, 0xbf);
const PEACH: (u8, u8, u8) = (0xff, 0xc4, 0x9b);

fn rgb((r, g, b): (u8, u8, u8)) -> String {
    format!("\x1b[38;2;{r};{g};{b}m")
}

fn mix(a: (u8, u8, u8), b: (u8, u8, u8), t: f32) -> (u8, u8, u8) {
    let m = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * t) as u8;
    (m(a.0, b.0), m(a.1, b.1), m(a.2, b.2))
}

/// The spark, two pixels to a character.
fn spark(cols: usize, rows: usize) -> Vec<String> {
    let pixel = |x: usize, y: usize| {
        let (w, h) = (cols as f32, rows as f32 * 2.0);
        let (u, v) = ((x as f32 + 0.5) / w * 2.0 - 1.0, (y as f32 + 0.5) / h * 2.0 - 1.0);
        let inside = u.abs().powf(0.55) + v.abs().powf(0.55) < 1.0;
        let t = (u + v + 1.2) / 2.4;
        inside.then(|| if t < 0.5 { mix(VIOLET, PINK, t.max(0.0) * 2.0) } else { mix(PINK, PEACH, t.min(1.0) * 2.0 - 1.0) })
    };
    let line = |row: usize| {
        let mut out = String::new();
        for x in 0..cols {
            out += &match (pixel(x, row * 2), pixel(x, row * 2 + 1)) {
                (None, None) => " ".to_string(),
                (Some(a), None) => format!("{}▀\x1b[0m", rgb(a)),
                (None, Some(b)) => format!("{}▄\x1b[0m", rgb(b)),
                (Some(a), Some(b)) => format!("{}\x1b[48;2;{};{};{}m▀\x1b[0m", rgb(a), b.0, b.1, b.2),
            };
        }
        out
    };
    (0..rows).map(line).collect()
}

fn read(path: &str) -> String {
    std::fs::read_to_string(path).unwrap_or_default()
}

fn memory() -> Option<String> {
    let s = libredox::Fd::open("/scheme/memory", libredox::flag::O_PATH, 0).ok()?.statvfs().ok()?;
    let gib = |blocks: u64| (blocks * s.f_bsize as u64) as f64 / (1u64 << 30) as f64;
    let (total, used) = (s.f_blocks as u64, (s.f_blocks - s.f_bfree) as u64);
    Some(format!("{:.1} / {:.1} GiB ({}%)", gib(used), gib(total), used * 100 / total.max(1)))
}

fn uptime() -> Option<String> {
    let t = libredox::call::clock_gettime(libredox::flag::CLOCK_MONOTONIC).ok()?;
    let minutes = t.tv_sec as u64 / 60;
    Some(match (minutes / 60, minutes % 60) {
        (0, m) => format!("{m} min"),
        (h, m) => format!("{h} h {m} min"),
    })
}

fn main() {
    if std::env::args().any(|a| a == "--auto") {
        let terminal = std::io::stdin().is_terminal() && std::io::stdout().is_terminal();
        if !terminal || std::env::var("USER").map_or(true, |u| u == "root") || std::env::var_os("ISKRA_INFO").is_some() {
            return;
        }
    }
    let release = read("/usr/lib/os-release");
    let os = release.lines().find_map(|l| l.strip_prefix("PRETTY_NAME=")).map_or("Iskra", |v| v.trim_matches('"')).to_string();
    let uname = read("/scheme/sys/uname");
    let mut kernel = uname.lines();
    let kernel = format!("{} {}", kernel.next().unwrap_or("Redox"), kernel.next().unwrap_or(""));
    let cpu = read("/scheme/sys/cpu");
    let count = cpu.lines().find_map(|l| l.strip_prefix("CPUs: ")).unwrap_or("?").to_string();
    let model = cpu.lines().find_map(|l| l.strip_prefix("Model: ")).unwrap_or("").trim().to_string();
    let cpu = if model.is_empty() { format!("{count} CPUs") } else { format!("{model} ({count})") };
    let screen = orbclient::get_display_size().map(|(w, h)| format!("{w} × {h}")).ok();

    let sections: [(&str, (u8, u8, u8), Vec<(&str, Option<String>)>); 3] = [
        ("Hardware", VIOLET, vec![("CPU", Some(cpu)), ("Memory", memory()), ("Screen", screen)]),
        (
            "Software",
            PINK,
            vec![
                ("System", Some(os)),
                ("Kernel", Some(kernel.trim().to_string())),
                ("Desktop", Some("Iskra (Smithay + iced)".into())),
                ("Shell", Some("ion".into())),
            ],
        ),
        ("Uptime", PEACH, vec![("Running for", uptime())]),
    ];
    let mut info = Vec::new();
    for (title, color, rows) in &sections {
        let rows: Vec<_> = rows.iter().filter_map(|(k, v)| v.as_ref().map(|v| (k, v))).collect();
        if rows.is_empty() {
            continue;
        }
        let c = rgb(*color);
        info.push(format!("{c}╭─ \x1b[1m{title}\x1b[0m"));
        for (k, v) in rows {
            info.push(format!("{c}│\x1b[0m  {c}{k:<12}\x1b[0m{v}"));
        }
        info.push(format!("{c}╰─\x1b[0m"));
    }
    let dots: String = (1..7).map(|i| format!("\x1b[3{i}m●\x1b[0m ")).collect();
    info.push(format!("   {dots}"));

    let (cols, rows) = (30, 15);
    let spark = spark(cols, rows);
    let height = info.len().max(rows);
    println!();
    for i in 0..height {
        // The spark in the middle of the text's height.
        let row = i.checked_sub((height - rows) / 2);
        let left = row.and_then(|r| spark.get(r)).cloned().unwrap_or_else(|| " ".repeat(cols));
        println!("  {left}   {}", info.get(i).map_or("", |s| s.as_str()));
    }
    println!();
}
