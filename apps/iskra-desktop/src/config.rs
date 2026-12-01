//! The user's choices for the desktop: ~/.config/iskra/desktop.conf, "key=value" lines.

use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq)]
pub struct Config {
    /// The dock's height, its corners' radius, and its tint: a colour and how opaque it is (%).
    pub size: u32,
    pub radius: u32,
    pub opacity: u32,
    pub color: u32,
    /// Blur what is behind the dock and the top bar.
    pub blur: bool,
    /// Away from the screen's edges.
    pub floating: bool,
    /// As wide as the screen.
    pub wide: bool,
    /// The top bar's opacity (%), and whether it shows CPU and memory use.
    pub top_opacity: u32,
    pub stats: bool,
}

/// Tints to choose from.
pub const COLORS: [u32; 6] = [0x22213e, 0x14151f, 0x1d3350, 0x3d2350, 0x4d2440, 0x1f3d3c];

impl Default for Config {
    fn default() -> Self {
        Config {
            size: 50,
            radius: 14,
            opacity: 80,
            color: COLORS[0],
            blur: true,
            floating: true,
            wide: false,
            top_opacity: 80,
            stats: true,
        }
    }
}

/// A file in the user's Iskra settings.
pub fn path(name: &str) -> PathBuf {
    PathBuf::from(std::env::var_os("HOME").unwrap_or_else(|| "/".into())).join(".config/iskra").join(name)
}

impl Config {
    /// Missing and damaged values are the defaults; numbers stay in their range.
    pub fn parse(text: &str) -> Self {
        let mut c = Config::default();
        for (key, value) in text.lines().filter_map(|l| l.split_once('=')) {
            let (key, value) = (key.trim(), value.trim());
            let number = |old: u32, min: u32, max: u32| value.parse::<u32>().map_or(old, |n| n.clamp(min, max));
            let flag = value == "1";
            match key {
                "size" => c.size = number(c.size, 40, 88),
                "radius" => c.radius = number(c.radius, 0, 28),
                "opacity" => c.opacity = number(c.opacity, 0, 100),
                "color" => c.color = u32::from_str_radix(value, 16).map_or(c.color, |n| n & 0xff_ffff),
                "blur" => c.blur = flag,
                "floating" => c.floating = flag,
                "wide" => c.wide = flag,
                "top_opacity" => c.top_opacity = number(c.top_opacity, 0, 100),
                "stats" => c.stats = flag,
                _ => {}
            }
        }
        c
    }

    pub fn load() -> Self {
        Self::parse(&std::fs::read_to_string(path("desktop.conf")).unwrap_or_default())
    }

    fn text(&self) -> String {
        format!(
            "size={}\nradius={}\nopacity={}\ncolor={:06x}\nblur={}\nfloating={}\nwide={}\ntop_opacity={}\nstats={}\n",
            self.size, self.radius, self.opacity, self.color, self.blur as u8, self.floating as u8, self.wide as u8,
            self.top_opacity, self.stats as u8
        )
    }

    pub fn save(&self) {
        let file = path("desktop.conf");
        let _ = std::fs::create_dir_all(file.parent().unwrap());
        if let Err(err) = std::fs::write(&file, self.text()) {
            eprintln!("iskra-desktop: cannot save {}: {err}", file.display());
        }
    }

    /// For iskra-comp (its glass_radius): the corners, and whether to blur.
    pub fn namespace(&self, name: &str, radius: u32) -> String {
        format!("{name}:r{radius}{}", if self.blur { "" } else { ":clear" })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn survives_a_round_trip_and_damage() {
        let c = Config { size: 64, color: 0x3d2350, wide: true, stats: false, ..Config::default() };
        assert_eq!(Config::parse(&c.text()), c);
        let damaged = Config::parse("size=9999\nradius=x\ncolor=zz\n???\nopacity=-4");
        assert_eq!(damaged, Config { size: 88, ..Config::default() });
    }
}
