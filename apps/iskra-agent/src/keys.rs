//! Typing through zwp-virtual-keyboard: any Unicode text (Polish letters too) and key combos like
//! "ctrl+shift+t". As wtype does, it uploads a keymap with exactly the keys it needs.

use std::io::Write;
use std::os::fd::AsFd;
use std::time::Duration;

use wayland_client::globals::{registry_queue_init, GlobalListContents};
use wayland_client::protocol::{wl_keyboard, wl_registry, wl_seat};
use wayland_client::{delegate_noop, Connection, Dispatch, QueueHandle};
use wayland_protocols_misc::zwp_virtual_keyboard_v1::client::{
    zwp_virtual_keyboard_manager_v1 as vkm, zwp_virtual_keyboard_v1 as vk,
};

struct State;

/// One key press: its keysym name and the modifier mask held with it.
struct Press {
    sym: String,
    mods: u32,
}

const SHIFT: u32 = 1;
const CTRL: u32 = 4;
const ALT: u32 = 8;
const SUPER: u32 = 64;

fn sym_of(c: char) -> String {
    match c {
        '\n' => "Return".into(),
        '\t' => "Tab".into(),
        ' ' => "space".into(),
        c if c.is_ascii_alphanumeric() => c.to_string(),
        c => format!("U{:04X}", c as u32),
    }
}

/// "ctrl+shift+t", "Return", "alt+F4", "super".
fn combo(spec: &str) -> Result<Press, String> {
    let mut mods = 0;
    let mut key = None;
    for part in spec.split('+').map(str::trim) {
        match part.to_lowercase().as_str() {
            "ctrl" | "control" => mods |= CTRL,
            "shift" => mods |= SHIFT,
            "alt" => mods |= ALT,
            "super" | "meta" | "win" | "logo" => mods |= SUPER,
            _ => key = Some(part.to_string()),
        }
    }
    let sym = match key.as_deref() {
        None if mods == SUPER => "Super_L".to_string(),
        None => return Err(format!("no key in {spec:?}")),
        Some(k) => match k.to_lowercase().as_str() {
            "enter" | "return" => "Return".into(),
            "esc" | "escape" => "Escape".into(),
            "backspace" => "BackSpace".into(),
            "del" | "delete" => "Delete".into(),
            "tab" => "Tab".into(),
            "space" => "space".into(),
            "up" => "Up".into(),
            "down" => "Down".into(),
            "left" => "Left".into(),
            "right" => "Right".into(),
            "home" => "Home".into(),
            "end" => "End".into(),
            "pageup" => "Prior".into(),
            "pagedown" => "Next".into(),
            "print" => "Print".into(),
            k if k.len() == 1 => sym_of(k.chars().next().unwrap()),
            _ => k.to_string(), // a keysym name as is: F4, XF86AudioMute, ...
        },
    };
    Ok(Press { sym, mods })
}

fn send(presses: &[Press]) -> Result<(), String> {
    let e = |x: &dyn std::fmt::Display| x.to_string();
    let conn = Connection::connect_to_env().map_err(|x| e(&x))?;
    let (globals, mut queue) = registry_queue_init::<State>(&conn).map_err(|x| e(&x))?;
    let qh = queue.handle();
    let seat: wl_seat::WlSeat = globals.bind(&qh, 1..=9, ()).map_err(|x| e(&x))?;
    let manager: vkm::ZwpVirtualKeyboardManagerV1 = globals.bind(&qh, 1..=1, ()).map_err(|x| e(&x))?;
    let kb = manager.create_virtual_keyboard(&seat, &qh, ());

    // Keycodes 9.. for the distinct keysyms, plus the four modifiers.
    let mut syms: Vec<String> = ["Shift_L", "Control_L", "Alt_L", "Super_L"].map(String::from).to_vec();
    for p in presses {
        if !syms.contains(&p.sym) {
            syms.push(p.sym.clone());
        }
    }
    let mut map = String::from("xkb_keymap {\nxkb_keycodes \"iskra\" {\nminimum = 8;\nmaximum = 255;\n");
    for (i, _) in syms.iter().enumerate() {
        map += &format!("<K{i}> = {};\n", i + 9);
    }
    map += "};\nxkb_types \"iskra\" { include \"complete\" };\nxkb_compatibility \"iskra\" { include \"complete\" };\nxkb_symbols \"iskra\" {\n";
    for (i, s) in syms.iter().enumerate() {
        map += &format!("key <K{i}> {{[ {s} ]}};\n");
    }
    map += "modifier_map Shift { <K0> };\nmodifier_map Control { <K1> };\nmodifier_map Mod1 { <K2> };\nmodifier_map Mod4 { <K3> };\n};\n};\n";
    let fd = rustix::fs::memfd_create("iskra-keymap", rustix::fs::MemfdFlags::CLOEXEC).map_err(|x| e(&x))?;
    let mut file = std::fs::File::from(fd);
    file.write_all(map.as_bytes()).and_then(|_| file.write_all(&[0])).map_err(|x| e(&x))?;
    kb.keymap(wl_keyboard::KeymapFormat::XkbV1 as u32, file.as_fd(), map.len() as u32 + 1);
    queue.roundtrip(&mut State).map_err(|x| e(&x))?;

    let mut t = 0u32;
    let mut tick = |kb: &vk::ZwpVirtualKeyboardV1, key: usize, down: bool| {
        t += 2;
        kb.key(t, key as u32 + 1, if down { 1 } else { 0 }); // evdev code = xkb code - 8
    };
    // The modifier keys K0..K3 are pressed as well as announced: cosmic-comp works out the
    // modifiers from the keys held, and ignores a bare modifiers request.
    for p in presses {
        let key = syms.iter().position(|s| *s == p.sym).unwrap();
        let mods: Vec<usize> = (0..4).filter(|&i| p.mods & [SHIFT, CTRL, ALT, SUPER][i] != 0).collect();
        for &m in &mods {
            tick(&kb, m, true);
        }
        if p.mods != 0 {
            kb.modifiers(p.mods, 0, 0, 0);
        }
        tick(&kb, key, true);
        tick(&kb, key, false);
        for &m in mods.iter().rev() {
            tick(&kb, m, false);
        }
        if p.mods != 0 {
            kb.modifiers(0, 0, 0, 0);
        }
        conn.flush().map_err(|x| e(&x))?;
        std::thread::sleep(Duration::from_millis(4));
    }
    queue.roundtrip(&mut State).map_err(|x| e(&x))?;
    kb.destroy();
    queue.roundtrip(&mut State).map_err(|x| e(&x))?;
    Ok(())
}

pub fn type_text(text: &str) -> Result<(), String> {
    let presses: Vec<Press> = text.chars().filter(|c| *c != '\r').map(|c| Press { sym: sym_of(c), mods: 0 }).collect();
    send(&presses)
}

pub fn press(spec: &str) -> Result<(), String> {
    send(&[combo(spec)?])
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for State {
    fn event(_: &mut Self, _: &wl_registry::WlRegistry, _: wl_registry::Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<Self>) {}
}
delegate_noop!(State: ignore wl_seat::WlSeat);
delegate_noop!(State: vkm::ZwpVirtualKeyboardManagerV1);
delegate_noop!(State: vk::ZwpVirtualKeyboardV1);
