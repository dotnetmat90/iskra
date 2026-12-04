//! Nested mode: the output is an Orbital window, which draws the pointer itself.

use orbclient::{Color, Event, Renderer, Window, WindowFlag};

use crate::decor::Pointer;
use crate::output::{Rect, Screen};

pub struct OrbitalScreen(Window);

impl OrbitalScreen {
    pub fn open() -> Result<Self, String> {
        Window::new_flags(-1, -1, 1024, 640, "iskra-comp", &[WindowFlag::Async])
            .map(Self)
            .ok_or("cannot open an Orbital window".into())
    }
}

impl Screen for OrbitalScreen {
    fn size(&self) -> (i32, i32) {
        (self.0.width() as i32, self.0.height() as i32)
    }

    fn events(&mut self) -> (Vec<Event>, bool) {
        (self.0.events().collect(), false)
    }

    fn present(&mut self, src: &[u32], stride: usize, damage: Option<Rect>, _: (i32, i32), _: Pointer) -> bool {
        if damage.is_none() {
            return false;
        }
        let w = self.0.width() as usize;
        for (row, out) in src.chunks_exact(stride).zip(self.0.data_mut().chunks_exact_mut(w)) {
            for (s, d) in row.iter().zip(out) {
                *d = Color { data: s | 0xff00_0000 };
            }
        }
        self.0.sync();
        true
    }
}
