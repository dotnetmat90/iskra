//! The pointer, as a virtual absolute tablet on /dev/uinput (the compositor maps 0..32767 onto the
//! screen, as for a VM's tablet), and a keyboard for key combinations: input as from real devices,
//! so the compositor's own shortcuts (Super, Super+Q) and Ctrl/Alt work everywhere. (Text goes
//! through the virtual keyboard protocol instead: any character, whatever the layout.)
//! Needs write access to /dev/uinput (udev rule, group iskra-agent).

use std::sync::Mutex;
use std::time::Duration;

use evdev::uinput::VirtualDevice;
use evdev::{AbsInfo, AbsoluteAxisCode, AttributeSet, EventType, InputEvent, KeyCode, RelativeAxisCode, UinputAbsSetup};

const MAX: i32 = 32767;

pub struct Pointer(Mutex<VirtualDevice>, Mutex<VirtualDevice>);

impl Pointer {
    pub fn new() -> std::io::Result<Self> {
        let mut keys = AttributeSet::<KeyCode>::new();
        for k in [KeyCode::BTN_LEFT, KeyCode::BTN_RIGHT, KeyCode::BTN_MIDDLE] {
            keys.insert(k);
        }
        let mut rel = AttributeSet::<RelativeAxisCode>::new();
        rel.insert(RelativeAxisCode::REL_WHEEL);
        let abs = |axis| UinputAbsSetup::new(axis, AbsInfo::new(0, 0, MAX, 0, 0, 0));
        let dev = VirtualDevice::builder()?
            .name("Iskra agent pointer")
            .with_keys(&keys)?
            .with_relative_axes(&rel)?
            .with_absolute_axis(&abs(AbsoluteAxisCode::ABS_X))?
            .with_absolute_axis(&abs(AbsoluteAxisCode::ABS_Y))?
            .build()?;
        let mut all = AttributeSet::<KeyCode>::new();
        for code in 1..=248u16 {
            all.insert(KeyCode::new(code));
        }
        let kbd = VirtualDevice::builder()?.name("Iskra agent keyboard").with_keys(&all)?.build()?;
        Ok(Pointer(Mutex::new(dev), Mutex::new(kbd)))
    }

    /// Presses a combination like "ctrl+shift+t" or "super": false if a key in it has no fixed
    /// place on a keyboard (then the caller types it through the virtual keyboard).
    pub fn press(&self, spec: &str) -> Result<bool, String> {
        let Some(keys) = spec.split('+').map(|k| key_code(k.trim())).collect::<Option<Vec<_>>>() else { return Ok(false) };
        let dev = &mut *self.1.lock().unwrap();
        let send = |dev: &mut VirtualDevice, k: KeyCode, v| dev.emit(&[InputEvent::new(EventType::KEY.0, k.0, v)]).map_err(|e| e.to_string());
        for &k in &keys {
            send(dev, k, 1)?;
            std::thread::sleep(Duration::from_millis(15));
        }
        for &k in keys.iter().rev() {
            send(dev, k, 0)?;
            std::thread::sleep(Duration::from_millis(15));
        }
        Ok(true)
    }

    fn emit(&self, events: &[InputEvent]) -> Result<(), String> {
        self.0.lock().unwrap().emit(events).map_err(|e| e.to_string())
    }

    /// Moves to (x, y) on a screen of `size`, both in logical pixels.
    pub fn move_to(&self, x: i32, y: i32, size: (i32, i32)) -> Result<(), String> {
        self.emit(&[
            InputEvent::new(EventType::ABSOLUTE.0, AbsoluteAxisCode::ABS_X.0, to_abs(x, size.0)),
            InputEvent::new(EventType::ABSOLUTE.0, AbsoluteAxisCode::ABS_Y.0, to_abs(y, size.1)),
        ])
    }

    pub fn click(&self, button: &str, count: u32) -> Result<(), String> {
        let code = match button {
            "right" => KeyCode::BTN_RIGHT,
            "middle" => KeyCode::BTN_MIDDLE,
            _ => KeyCode::BTN_LEFT,
        };
        for _ in 0..count.max(1) {
            self.emit(&[InputEvent::new(EventType::KEY.0, code.0, 1)])?;
            std::thread::sleep(Duration::from_millis(30));
            self.emit(&[InputEvent::new(EventType::KEY.0, code.0, 0)])?;
            std::thread::sleep(Duration::from_millis(60));
        }
        Ok(())
    }

    /// Scrolls `clicks` wheel steps: positive is down.
    pub fn scroll(&self, clicks: i32) -> Result<(), String> {
        self.emit(&[InputEvent::new(EventType::RELATIVE.0, RelativeAxisCode::REL_WHEEL.0, -clicks)])
    }
}

/// A screen coordinate (0..size) as the tablet's 0..MAX.
fn to_abs(v: i32, size: i32) -> i32 {
    (v.clamp(0, size.max(1) - 1) as i64 * MAX as i64 / (size.max(2) - 1) as i64) as i32
}

/// A key's evdev code (US positions, as layouts keep Ctrl/Alt/letters for shortcuts).
fn key_code(name: &str) -> Option<KeyCode> {
    use KeyCode as K;
    let lower = name.to_lowercase();
    let letters = [K::KEY_A, K::KEY_B, K::KEY_C, K::KEY_D, K::KEY_E, K::KEY_F, K::KEY_G, K::KEY_H, K::KEY_I,
        K::KEY_J, K::KEY_K, K::KEY_L, K::KEY_M, K::KEY_N, K::KEY_O, K::KEY_P, K::KEY_Q, K::KEY_R, K::KEY_S,
        K::KEY_T, K::KEY_U, K::KEY_V, K::KEY_W, K::KEY_X, K::KEY_Y, K::KEY_Z];
    let digits = [K::KEY_0, K::KEY_1, K::KEY_2, K::KEY_3, K::KEY_4, K::KEY_5, K::KEY_6, K::KEY_7, K::KEY_8, K::KEY_9];
    let f = [K::KEY_F1, K::KEY_F2, K::KEY_F3, K::KEY_F4, K::KEY_F5, K::KEY_F6, K::KEY_F7, K::KEY_F8, K::KEY_F9,
        K::KEY_F10, K::KEY_F11, K::KEY_F12];
    let mut chars = lower.chars();
    if let (Some(c), None) = (chars.next(), chars.next()) {
        return match c {
            'a'..='z' => Some(letters[c as usize - 'a' as usize]),
            '0'..='9' => Some(digits[c as usize - '0' as usize]),
            '-' => Some(K::KEY_MINUS),
            '=' => Some(K::KEY_EQUAL),
            '[' => Some(K::KEY_LEFTBRACE),
            ']' => Some(K::KEY_RIGHTBRACE),
            ';' => Some(K::KEY_SEMICOLON),
            '\'' => Some(K::KEY_APOSTROPHE),
            ',' => Some(K::KEY_COMMA),
            '.' => Some(K::KEY_DOT),
            '/' => Some(K::KEY_SLASH),
            '\\' => Some(K::KEY_BACKSLASH),
            '`' => Some(K::KEY_GRAVE),
            _ => None,
        };
    }
    if let Some(n) = lower.strip_prefix('f').and_then(|n| n.parse::<usize>().ok()).filter(|n| (1..=12).contains(n)) {
        return Some(f[n - 1]);
    }
    Some(match lower.as_str() {
        "ctrl" | "control" => K::KEY_LEFTCTRL,
        "shift" => K::KEY_LEFTSHIFT,
        "alt" => K::KEY_LEFTALT,
        "super" | "meta" | "win" | "logo" => K::KEY_LEFTMETA,
        "enter" | "return" => K::KEY_ENTER,
        "esc" | "escape" => K::KEY_ESC,
        "backspace" => K::KEY_BACKSPACE,
        "del" | "delete" => K::KEY_DELETE,
        "insert" => K::KEY_INSERT,
        "tab" => K::KEY_TAB,
        "space" => K::KEY_SPACE,
        "up" => K::KEY_UP,
        "down" => K::KEY_DOWN,
        "left" => K::KEY_LEFT,
        "right" => K::KEY_RIGHT,
        "home" => K::KEY_HOME,
        "end" => K::KEY_END,
        "pageup" | "prior" => K::KEY_PAGEUP,
        "pagedown" | "next" => K::KEY_PAGEDOWN,
        "print" => K::KEY_SYSRQ,
        "xf86audiomute" => K::KEY_MUTE,
        "xf86audioraisevolume" => K::KEY_VOLUMEUP,
        "xf86audiolowervolume" => K::KEY_VOLUMEDOWN,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::{key_code, to_abs, MAX};
    use evdev::KeyCode as K;

    #[test]
    fn logical_coordinates_span_the_tablet() {
        // 2560×1600 at 200% is 1280×800 logical: the middle of that is the middle of the screen,
        // wherever the compositor's scale puts the pixels.
        assert_eq!((to_abs(0, 1280), to_abs(1279, 1280), to_abs(799, 800)), (0, MAX, MAX));
        assert!((to_abs(640, 1280) - MAX / 2).abs() <= 20);
        assert!((to_abs(400, 800) - MAX / 2).abs() <= 25);
        assert_eq!((to_abs(-5, 800), to_abs(5000, 800)), (0, MAX));
    }

    #[test]
    fn names_to_keys() {
        assert_eq!(key_code("q"), Some(K::KEY_Q));
        assert_eq!(key_code("Super"), Some(K::KEY_LEFTMETA));
        assert_eq!(key_code("F4"), Some(K::KEY_F4));
        assert_eq!(key_code("Return"), Some(K::KEY_ENTER));
        assert_eq!(key_code("ą"), None); // typed through the virtual keyboard instead
    }
}
