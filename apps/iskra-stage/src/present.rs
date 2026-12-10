//! Presenting: the state of a show and its keys, with no windows in it so it is tested headless.
//! The windows (full screen on one output, the presenter view on another) are in `ui/present.rs`.

use cosmic::iced::keyboard::{Key, key::Named};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    Next,
    Prev,
    First,
    Last,
    Black,
    Exit,
}

/// What a key does in a show. Clickers send Page Up and Page Down (and sometimes `.` for black).
pub fn act(key: &Key) -> Option<Act> {
    match key.as_ref() {
        Key::Named(Named::ArrowRight | Named::ArrowDown | Named::PageDown | Named::Enter) => Some(Act::Next),
        Key::Character(" ") => Some(Act::Next),
        Key::Named(Named::ArrowLeft | Named::ArrowUp | Named::PageUp | Named::Backspace) => Some(Act::Prev),
        Key::Named(Named::Home) => Some(Act::First),
        Key::Named(Named::End) => Some(Act::Last),
        Key::Named(Named::Escape) => Some(Act::Exit),
        Key::Character("b" | "B" | ".") => Some(Act::Black),
        Key::Character("n" | "N") => Some(Act::Next),
        Key::Character("p" | "P") => Some(Act::Prev),
        _ => None,
    }
}

#[derive(Clone, Debug)]
pub struct Show {
    pub idx: usize,
    pub n: usize,
    pub black: bool,
    pub started: Instant,
}

impl Show {
    pub fn new(idx: usize, n: usize) -> Show {
        Show { idx, n, black: false, started: Instant::now() }
    }

    /// Applies a key; false when the show is over.
    pub fn apply(&mut self, a: Act) -> bool {
        match a {
            Act::Next => {
                self.black = false;
                // Past the last slide the show stays on it (PowerPoint shows an end screen; Stage does not).
                self.idx = (self.idx + 1).min(self.n - 1);
            }
            Act::Prev => {
                self.black = false;
                self.idx = self.idx.saturating_sub(1);
            }
            Act::First => {
                self.black = false;
                self.idx = 0;
            }
            Act::Last => {
                self.black = false;
                self.idx = self.n - 1;
            }
            Act::Black => self.black = !self.black,
            Act::Exit => return false,
        }
        true
    }

    pub fn next(&self) -> Option<usize> {
        (self.idx + 1 < self.n).then_some(self.idx + 1)
    }
}

/// "07:05" or "1:02:03".
pub fn timer(d: Duration) -> String {
    let s = d.as_secs();
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s % 3600 / 60, s % 60) } else { format!("{:02}:{:02}", s / 60, s % 60) }
}

/// The local time of day, from the UTC seconds and an offset like "+0530" (from `date +%z`).
pub fn clock(utc_secs: u64, offset: &str) -> String {
    let sign = if offset.starts_with('-') { -1i64 } else { 1 };
    let digits: String = offset.chars().filter(|c| c.is_ascii_digit()).collect();
    let (h, m) = if digits.len() == 4 { (digits[..2].parse::<i64>().unwrap_or(0), digits[2..].parse::<i64>().unwrap_or(0)) } else { (0, 0) };
    let t = (utc_secs as i64 + sign * (h * 3600 + m * 60)).rem_euclid(86400);
    format!("{:02}:{:02}", t / 3600, t % 3600 / 60)
}

/// Frame-time log for `ISKRA_FPS=1`: the gaps between frames, reported once a second.
#[derive(Default)]
pub struct Fps {
    last: Option<Instant>,
    gaps: Vec<f32>,
    since: Option<Instant>,
}

impl Fps {
    /// Notes a frame at `now`; returns a log line when a second has passed.
    pub fn frame(&mut self, now: Instant) -> Option<String> {
        if let Some(l) = self.last {
            self.gaps.push(now.duration_since(l).as_secs_f32() * 1000.0);
        }
        self.last = Some(now);
        let since = *self.since.get_or_insert(now);
        if now.duration_since(since) < Duration::from_secs(1) || self.gaps.is_empty() {
            return None;
        }
        let mut g = std::mem::take(&mut self.gaps);
        self.since = Some(now);
        g.sort_by(|a, b| a.total_cmp(b));
        let avg = g.iter().sum::<f32>() / g.len() as f32;
        let p99 = g[(g.len() * 99 / 100).min(g.len() - 1)];
        Some(format!("fps: {:.1} fps, frame avg {:.1} ms, p99 {:.1} ms, worst {:.1} ms, {} frames", 1000.0 / avg, avg, p99, g[g.len() - 1], g.len()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clicker_keys() {
        assert_eq!(act(&Key::Named(Named::PageDown)), Some(Act::Next));
        assert_eq!(act(&Key::Named(Named::PageUp)), Some(Act::Prev));
        assert_eq!(act(&Key::Character(" ".into())), Some(Act::Next));
        assert_eq!(act(&Key::Character("b".into())), Some(Act::Black));
        assert_eq!(act(&Key::Named(Named::Escape)), Some(Act::Exit));
        assert_eq!(act(&Key::Character("x".into())), None);
    }

    #[test]
    fn the_show_stops_at_the_ends_and_black_clears_on_move() {
        let mut s = Show::new(0, 3);
        assert!(s.apply(Act::Prev));
        assert_eq!(s.idx, 0);
        s.apply(Act::Black);
        assert!(s.black);
        s.apply(Act::Next);
        assert!(!s.black);
        s.apply(Act::Next);
        s.apply(Act::Next);
        assert_eq!((s.idx, s.next()), (2, None));
        assert!(!s.apply(Act::Exit));
    }

    #[test]
    fn timer_and_clock() {
        assert_eq!(timer(Duration::from_secs(65)), "01:05");
        assert_eq!(timer(Duration::from_secs(3723)), "1:02:03");
        // 12:00 UTC in Warsaw in winter (+0100) and in New York (-0500).
        assert_eq!(clock(12 * 3600, "+0100"), "13:00");
        assert_eq!(clock(12 * 3600, "-0500"), "07:00");
        assert_eq!(clock(23 * 3600 + 1800, "+0530"), "05:00");
    }

    #[test]
    fn fps_reports_each_second() {
        let mut f = Fps::default();
        let t = Instant::now();
        let mut line = None;
        for i in 0..80u32 {
            if let Some(l) = f.frame(t + Duration::from_micros(16_667 * i as u64)) {
                line = Some(l);
            }
        }
        let l = line.expect("a line after one second");
        assert!(l.contains("60.0 fps"), "{l}");
    }
}
