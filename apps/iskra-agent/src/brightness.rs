//! `brightness`: the screen's backlight, for the brightness keys (`step=+5`) and the assistant.
//! Read from sysfs; set through logind, which lets the session's user do it without root.
//! It never goes below 1%: a black OLED looks like a dead laptop.
use serde_json::{json, Value};
use std::path::Path;
use std::process::Command;

/// The raw value to write: `percent` if given, else the current level moved by `step` percent.
/// Always 1..=max, and 1% of the range at least.
fn target(now: u32, max: u32, step: Option<i64>, percent: Option<i64>) -> u32 {
    let max = max.max(1);
    let pct = match (percent, step) {
        (Some(p), _) => p,
        (None, Some(s)) => (now as i64 * 100 + max as i64 / 2) / max as i64 + s,
        (None, None) => now as i64 * 100 / max as i64,
    }
    .clamp(1, 100);
    (max as i64 * pct / 100).clamp(1, max as i64) as u32
}

pub fn call(dir: &Path, step: Option<i64>, percent: Option<i64>) -> Result<Value, String> {
    let bl = std::fs::read_dir(dir).ok().and_then(|mut d| d.find_map(|e| e.ok())).ok_or("no backlight")?.path();
    let read = |f: &str| std::fs::read_to_string(bl.join(f)).ok().and_then(|s| s.trim().parse::<u32>().ok());
    let (now, max) = (read("brightness").ok_or("no backlight")?, read("max_brightness").ok_or("no backlight")?.max(1));
    if step.is_some() || percent.is_some() {
        let name = bl.file_name().unwrap().to_string_lossy().into_owned();
        let value = target(now, max, step, percent).to_string();
        let out = Command::new("busctl")
            .args(["call", "org.freedesktop.login1", "/org/freedesktop/login1/session/auto", "org.freedesktop.login1.Session", "SetBrightness", "ssu", "backlight", &name, &value])
            .output().map_err(|e| format!("busctl: {e}"))?;
        if !out.status.success() {
            return Err(format!("busctl: {}", String::from_utf8_lossy(&out.stderr).trim()));
        }
        return Ok(json!({"brightness": value.parse::<u32>().unwrap() * 100 / max}));
    }
    Ok(json!({"brightness": now * 100 / max}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_clamp_and_never_reach_zero() {
        assert_eq!(target(50, 100, Some(5), None), 55);
        assert_eq!(target(50, 100, Some(-5), None), 45);
        assert_eq!(target(3, 100, Some(-5), None), 1);
        assert_eq!(target(1, 100, Some(-5), None), 1);
        assert_eq!(target(100, 100, Some(5), None), 100);
        assert_eq!(target(0, 100, Some(-5), None), 1);
        assert_eq!(target(0, 100, None, Some(0)), 1);
        assert_eq!(target(50, 100, None, Some(250)), 100);
        // a big raw range: 96000 at 50% -> 55%
        assert_eq!(target(48000, 96000, Some(5), None), 52800);
        // a tiny raw range never rounds to 0
        assert_eq!(target(5, 7, Some(-100), None), 1);
        assert_eq!(target(0, 0, None, None), 1);
    }

    #[test]
    fn no_backlight() {
        assert_eq!(call(Path::new("/nonexistent-iskra"), Some(5), None).unwrap_err(), "no backlight");
    }
}
