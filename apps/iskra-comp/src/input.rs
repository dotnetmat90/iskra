//! Orbital and inputd events (the same type) -> the Wayland seat.

use std::time::{Duration, Instant};

use orbclient::EventOption;
use smithay::{
    backend::input::{Axis, AxisSource, ButtonState, KeyState},
    input::{
        keyboard::FilterResult,
        pointer::{AxisFrame, ButtonEvent, Focus, GrabStartData, MotionEvent},
    },
    utils::{Point, SERIAL_COUNTER},
    wayland::shell::wlr_layer::Layer,
};

use crate::{
    decor::Button,
    grabs::{MoveSurfaceGrab, ResizeSurfaceGrab},
    shell::{win, Hit, LRect},
    Comp,
};

pub const TOP_LAYERS: [Layer; 2] = [Layer::Overlay, Layer::Top];

enum Shortcut {
    Maximize,
    Minimize,
    Tile(bool),
    Next,
    Close,
}

/// Orbital scancodes are PC set 1, which Linux key codes follow, except where Orbital puts the
/// extended keys on the numeric keypad's codes.
fn linux_key(sc: u8) -> Option<u32> {
    Some(match sc {
        orbclient::K_HOME => 102,
        orbclient::K_UP => 103,
        orbclient::K_PGUP => 104,
        orbclient::K_LEFT => 105,
        orbclient::K_RIGHT => 106,
        orbclient::K_END => 107,
        orbclient::K_DOWN => 108,
        orbclient::K_PGDN => 109,
        orbclient::K_INS => 110,
        orbclient::K_DEL => 111,
        orbclient::K_LEFT_SUPER => 125,
        orbclient::K_RIGHT_SUPER => 126,
        orbclient::K_APP => 127,
        orbclient::K_ALT_GR => 100,
        1..=0x46 | orbclient::K_F11 | orbclient::K_F12 => sc as u32,
        _ => return None,
    })
}

const BUTTONS: [u32; 3] = [0x110, 0x112, 0x111]; // left, middle, right

impl Comp {
    fn now_ms(&self) -> u32 {
        self.start_time.elapsed().as_millis() as u32
    }

    pub fn input_event(&mut self, event: EventOption) {
        let serial = SERIAL_COUNTER.next_serial();
        let time = self.now_ms();
        match event {
            EventOption::Key(key) => {
                let Some(code) = linux_key(key.scancode) else { return };
                let key_state = if key.pressed { KeyState::Pressed } else { KeyState::Released };
                let keyboard = self.seat.get_keyboard().unwrap();
                // XKB key codes are Linux ones + 8.
                let is_super = code == 125 || code == 126;
                if is_super && !key.pressed && self.super_alone {
                    self.super_taps += 1;
                }
                self.super_alone = is_super && key.pressed;
                let swallowed = self.swallowed;
                let shortcut = keyboard.input(self, (code + 8).into(), key_state, serial, time, |_, mods, _| {
                    if key_state == KeyState::Released {
                        return match swallowed == Some(code) {
                            true => FilterResult::Intercept(None),
                            false => FilterResult::Forward,
                        };
                    }
                    // Plasma's shortcuts.
                    let action = match code {
                        104 if mods.logo => Shortcut::Maximize, // Super+PageUp
                        109 if mods.logo => Shortcut::Minimize, // Super+PageDown
                        105 if mods.logo => Shortcut::Tile(false), // Super+Left
                        106 if mods.logo => Shortcut::Tile(true), // Super+Right
                        15 if mods.alt => Shortcut::Next, // Alt+Tab
                        62 if mods.alt => Shortcut::Close, // Alt+F4
                        _ => return FilterResult::Forward,
                    };
                    FilterResult::Intercept(Some(action))
                });
                match shortcut {
                    Some(Some(action)) => {
                        self.swallowed = Some(code);
                        self.shortcut(action);
                    }
                    Some(None) => self.swallowed = None,
                    None => {}
                }
            }
            EventOption::Mouse(m) => {
                let (w, h) = self.screen;
                if self.absolute_input {
                    self.move_pointer((m.x * w / 65536) as f64, (m.y * h / 65536) as f64, time);
                } else {
                    self.move_pointer(m.x as f64, m.y as f64, time);
                }
            }
            EventOption::MouseRelative(m) => {
                let at = self.seat.get_pointer().unwrap().current_location();
                self.move_pointer(at.x + m.dx as f64, at.y + m.dy as f64, time);
            }
            EventOption::Quit(_) => self.loop_signal.stop(),
            EventOption::Button(b) => {
                let now = [b.left, b.middle, b.right];
                let before = std::mem::replace(&mut self.buttons, now);
                for i in 0..3 {
                    if now[i] != before[i] {
                        self.button(BUTTONS[i], now[i], time);
                    }
                }
            }
            EventOption::Scroll(s) => {
                let mut frame = AxisFrame::new(time).source(AxisSource::Wheel);
                for (axis, v) in [(Axis::Horizontal, s.x), (Axis::Vertical, -s.y)] {
                    if v != 0 {
                        frame = frame.value(axis, v as f64 * 15.0).v120(axis, v * 120);
                    }
                }
                let pointer = self.seat.get_pointer().unwrap();
                pointer.axis(self, frame);
                pointer.frame(self);
            }
            _ => {}
        }
    }

    fn shortcut(&mut self, action: Shortcut) {
        if let Shortcut::Next = action {
            // The window furthest back, so repeating it goes through all of them.
            let next = self.space.elements().next().cloned();
            return self.focus_window(next.as_ref());
        }
        let Some(window) = self.focused_window() else { return };
        match action {
            Shortcut::Maximize => self.toggle_maximized(&window),
            Shortcut::Minimize => self.minimize(&window),
            Shortcut::Tile(right) => self.tile(&window, right),
            Shortcut::Close => window.toplevel().unwrap().send_close(),
            Shortcut::Next => {}
        }
    }

    fn move_pointer(&mut self, x: f64, y: f64, time: u32) {
        let (w, h) = self.screen;
        let location = Point::from((x.clamp(0.0, (w - 1) as f64), y.clamp(0.0, (h - 1) as f64)));
        let serial = SERIAL_COUNTER.next_serial();
        let under = self.surface_under(location);
        let pointer = self.seat.get_pointer().unwrap();
        pointer.motion(self, under, &MotionEvent { location, serial, time });
        pointer.frame(self);
        self.update_hover(location);
    }

    fn button(&mut self, button: u32, pressed: bool, time: u32) {
        let serial = SERIAL_COUNTER.next_serial();
        let pointer = self.seat.get_pointer().unwrap();
        let at = pointer.current_location();
        let (mut drag, mut resize) = (None, None);
        self.super_alone = false;
        if pressed && !pointer.is_grabbed() {
            let hit = match self.layer_under(at, &TOP_LAYERS) {
                Some((layer, ..)) => Err(Some(layer)),
                None => match self.window_hit(at) {
                    Some(hit) => Ok(hit),
                    None => Err(self.layer_under(at, &[Layer::Bottom, Layer::Background]).map(|l| l.0)),
                },
            };
            match hit {
                Ok(Hit::Surface(window, ..)) => self.focus_window(Some(&window)),
                Ok(Hit::Title(window, on)) if button == BUTTONS[0] => {
                    self.focus_window(Some(&window));
                    match on {
                        Some(Button::Close) => window.toplevel().unwrap().send_close(),
                        Some(Button::Maximize) => self.toggle_maximized(&window),
                        Some(Button::Minimize) => self.minimize(&window),
                        None => {
                            let id = win(&window).id;
                            let double = self.last_title_press.take().is_some_and(|(when, last)| {
                                last == id && when.elapsed() < Duration::from_millis(400)
                            });
                            if double {
                                self.toggle_maximized(&window);
                            } else {
                                self.last_title_press = Some((Instant::now(), id));
                                drag = Some(window).filter(|w| win(w).snapped.is_none());
                            }
                        }
                    }
                }
                Ok(Hit::Edge(window, edges)) if button == BUTTONS[0] => {
                    self.focus_window(Some(&window));
                    resize = Some((window, edges));
                }
                Ok(Hit::Title(window, _) | Hit::Edge(window, _)) => self.focus_window(Some(&window)),
                Err(Some(layer)) if layer.can_receive_keyboard_focus() => {
                    let focus = Some(layer.wl_surface().clone());
                    self.seat.get_keyboard().unwrap().set_focus(self, focus, serial);
                }
                Err(Some(_)) => {} // the panel: windows keep their focus
                Err(None) => self.focus_window(None),
            }
        }
        let state = if pressed { ButtonState::Pressed } else { ButtonState::Released };
        pointer.button(self, &ButtonEvent { button, state, serial, time });
        pointer.frame(self);

        // After the press, so the grab ends with this button's release.
        if let Some(window) = drag {
            if let Some(initial_window_location) = self.space.element_location(&window) {
                let start_data = GrabStartData { focus: None, button, location: at };
                let grab = MoveSurfaceGrab { start_data, window, initial_window_location };
                pointer.set_grab(self, grab, serial, Focus::Clear);
            }
        }
        if let Some((window, edges)) = resize {
            if let Some(loc) = self.space.element_location(&window) {
                let start_data = GrabStartData { focus: None, button, location: at };
                let rect = LRect::new(loc, window.geometry().size);
                let grab = ResizeSurfaceGrab::start(start_data, window, edges, rect);
                pointer.set_grab(self, grab, serial, Focus::Clear);
            }
        }
    }
}
