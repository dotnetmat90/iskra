//! The daemon's long-lived Wayland connection: tracks every window through ext-foreign-toplevel-list
//! and COSMIC's toplevel-info, and acts on them through COSMIC's toplevel-management.
//! Other threads read `Shared` and call `Shared::act`; the proxies are thread-safe.

use std::sync::{Arc, Condvar, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use cosmic_protocols::toplevel_info::v1::client::{zcosmic_toplevel_handle_v1 as cth, zcosmic_toplevel_info_v1 as cti};
use cosmic_protocols::toplevel_management::v1::client::zcosmic_toplevel_manager_v1 as ctm;
use serde_json::{json, Value};
use wayland_client::globals::{registry_queue_init, GlobalListContents};
use wayland_client::protocol::{wl_output, wl_registry, wl_seat};
use wayland_client::{delegate_noop, event_created_child, Connection, Dispatch, QueueHandle};
use wayland_protocols::xdg::xdg_output::zv1::client::{zxdg_output_manager_v1 as xom, zxdg_output_v1 as xo};
use wayland_protocols::ext::foreign_toplevel_list::v1::client::{
    ext_foreign_toplevel_handle_v1 as eth, ext_foreign_toplevel_list_v1 as etl,
};

#[derive(Clone, Debug, PartialEq)]
pub struct Win {
    pub id: u64,
    /// The compositor's stable identifier (ext-foreign-toplevel), used to find it again.
    pub identifier: String,
    pub app_id: String,
    pub title: String,
    pub active: bool,
    pub minimized: bool,
    pub maximized: bool,
    pub fullscreen: bool,
}

impl Win {
    pub fn json(&self) -> Value {
        json!({"id": self.id, "app_id": self.app_id, "title": self.title, "active": self.active,
               "minimized": self.minimized, "maximized": self.maximized, "fullscreen": self.fullscreen})
    }
}

/// What the user (or anyone) did, as seen from the window list. Agents read these.
#[derive(Clone, Debug)]
pub struct Change {
    pub seq: u64,
    pub time: u64,
    pub what: &'static str,
    pub win: Win,
}

#[derive(Default)]
pub struct Snapshot {
    pub gen: u64,
    pub windows: Vec<Win>,
    pub screen: (i32, i32),
    pub changes: Vec<Change>,
    pub seq: u64,
}

struct Ctl {
    conn: Connection,
    manager: ctm::ZcosmicToplevelManagerV1,
    seat: wl_seat::WlSeat,
    handles: Vec<(u64, cth::ZcosmicToplevelHandleV1)>,
}

#[derive(Default)]
pub struct Shared {
    pub snap: Mutex<Snapshot>,
    pub changed: Condvar,
    ctl: Mutex<Option<Ctl>>,
}

impl Shared {
    pub fn act(&self, id: u64, what: &str) -> Result<(), String> {
        let ctl = self.ctl.lock().unwrap();
        let ctl = ctl.as_ref().ok_or("not connected to the compositor")?;
        let h = ctl.handles.iter().find(|(i, _)| *i == id).map(|(_, h)| h).ok_or(format!("no window {id}"))?;
        let m = &ctl.manager;
        match what {
            "activate" => {
                m.unset_minimized(h);
                m.activate(h, &ctl.seat);
            }
            "minimize" => m.set_minimized(h),
            "restore" => {
                m.unset_minimized(h);
                m.activate(h, &ctl.seat);
            }
            "close" => m.close(h),
            "maximize" => m.set_maximized(h),
            "unmaximize" => m.unset_maximized(h),
            "fullscreen" => m.set_fullscreen(h, None),
            "unfullscreen" => m.unset_fullscreen(h),
            _ => return Err(format!("unknown window action {what}")),
        }
        ctl.conn.flush().map_err(|e| e.to_string())
    }

    pub fn windows(&self) -> Vec<Win> {
        self.snap.lock().unwrap().windows.clone()
    }

    pub fn identifier(&self, id: u64) -> Option<String> {
        self.windows().into_iter().find(|w| w.id == id).map(|w| w.identifier)
    }
}

struct Top {
    id: u64,
    ext: eth::ExtForeignToplevelHandleV1,
    cosmic: cth::ZcosmicToplevelHandleV1,
    win: Win,
}

struct State {
    shared: Arc<Shared>,
    info: cti::ZcosmicToplevelInfoV1,
    tops: Vec<Top>,
    next: u64,
    screen: (i32, i32),
}

impl State {
    fn publish(&mut self) {
        let windows: Vec<Win> = self.tops.iter().map(|t| t.win.clone()).filter(|w| !w.identifier.is_empty()).collect();
        let mut snap = self.shared.snap.lock().unwrap();
        if snap.windows == windows && snap.screen == self.screen {
            return;
        }
        let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
        let mut log = Vec::new();
        for w in &windows {
            match snap.windows.iter().find(|o| o.id == w.id) {
                None => log.push(("opened", w.clone())),
                Some(o) => {
                    if w.active && !o.active {
                        log.push(("focused", w.clone()));
                    }
                    if w.minimized != o.minimized {
                        log.push((if w.minimized { "minimized" } else { "restored" }, w.clone()));
                    }
                    if w.title != o.title {
                        log.push(("title", w.clone()));
                    }
                }
            }
        }
        for o in &snap.windows {
            if !windows.iter().any(|w| w.id == o.id) {
                log.push(("closed", o.clone()));
            }
        }
        for (what, win) in log {
            snap.seq += 1;
            let seq = snap.seq;
            snap.changes.push(Change { seq, time: now, what, win });
        }
        let excess = snap.changes.len().saturating_sub(500);
        snap.changes.drain(..excess);
        snap.windows = windows;
        snap.screen = self.screen;
        snap.gen += 1;
        drop(snap);
        self.shared.changed.notify_all();
        let mut ctl = self.shared.ctl.lock().unwrap();
        if let Some(ctl) = ctl.as_mut() {
            ctl.handles = self.tops.iter().map(|t| (t.id, t.cosmic.clone())).collect();
        }
    }
}

pub fn run(shared: Arc<Shared>) -> Result<(), Box<dyn std::error::Error>> {
    let conn = Connection::connect_to_env()?;
    let (globals, mut queue) = registry_queue_init::<State>(&conn)?;
    let qh = queue.handle();
    let info: cti::ZcosmicToplevelInfoV1 = globals.bind(&qh, 2..=3, ())?;
    let manager: ctm::ZcosmicToplevelManagerV1 = globals.bind(&qh, 1..=4, ())?;
    let seat: wl_seat::WlSeat = globals.bind(&qh, 1..=9, ())?;
    let _list: etl::ExtForeignToplevelListV1 = globals.bind(&qh, 1..=1, ())?;
    // The logical size (what 200% makes of 2560×1600 is 1280×800) is what the pointer and screenshots use.
    let output: wl_output::WlOutput = globals.bind(&qh, 1..=4, ())?;
    let outputs: xom::ZxdgOutputManagerV1 = globals.bind(&qh, 1..=3, ())?;
    let _xdg_output = outputs.get_xdg_output(&output, &qh, ());
    *shared.ctl.lock().unwrap() = Some(Ctl { conn: conn.clone(), manager, seat, handles: Vec::new() });
    let mut state = State { shared, info, tops: Vec::new(), next: 1, screen: (0, 0) };
    loop {
        queue.blocking_dispatch(&mut state)?;
    }
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for State {
    fn event(_: &mut Self, _: &wl_registry::WlRegistry, _: wl_registry::Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<Self>) {}
}

impl Dispatch<wl_seat::WlSeat, ()> for State {
    fn event(_: &mut Self, _: &wl_seat::WlSeat, _: wl_seat::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}

impl Dispatch<xo::ZxdgOutputV1, ()> for State {
    fn event(state: &mut Self, _: &xo::ZxdgOutputV1, event: xo::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let xo::Event::LogicalSize { width, height } = event {
            state.screen = (width, height);
            state.publish();
        }
    }
}

delegate_noop!(State: ignore wl_output::WlOutput);
delegate_noop!(State: xom::ZxdgOutputManagerV1);

impl Dispatch<ctm::ZcosmicToplevelManagerV1, ()> for State {
    fn event(_: &mut Self, _: &ctm::ZcosmicToplevelManagerV1, _: ctm::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}

impl Dispatch<cti::ZcosmicToplevelInfoV1, ()> for State {
    fn event(state: &mut Self, _: &cti::ZcosmicToplevelInfoV1, event: cti::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let cti::Event::Done = event {
            state.publish();
        }
    }
    event_created_child!(State, cti::ZcosmicToplevelInfoV1, [
        cti::EVT_TOPLEVEL_OPCODE => (cth::ZcosmicToplevelHandleV1, ()),
    ]);
}

impl Dispatch<etl::ExtForeignToplevelListV1, ()> for State {
    fn event(state: &mut Self, _: &etl::ExtForeignToplevelListV1, event: etl::Event, _: &(), _: &Connection, qh: &QueueHandle<Self>) {
        if let etl::Event::Toplevel { toplevel } = event {
            let cosmic = state.info.get_cosmic_toplevel(&toplevel, qh, ());
            let id = state.next;
            state.next += 1;
            let win = Win { id, identifier: String::new(), app_id: String::new(), title: String::new(),
                            active: false, minimized: false, maximized: false, fullscreen: false };
            state.tops.push(Top { id, ext: toplevel, cosmic, win });
        }
    }
    event_created_child!(State, etl::ExtForeignToplevelListV1, [
        etl::EVT_TOPLEVEL_OPCODE => (eth::ExtForeignToplevelHandleV1, ()),
    ]);
}

impl Dispatch<eth::ExtForeignToplevelHandleV1, ()> for State {
    fn event(state: &mut Self, handle: &eth::ExtForeignToplevelHandleV1, event: eth::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        let Some(i) = state.tops.iter().position(|t| &t.ext == handle) else { return };
        match event {
            eth::Event::Title { title } => state.tops[i].win.title = title,
            eth::Event::AppId { app_id } => state.tops[i].win.app_id = app_id,
            eth::Event::Identifier { identifier } => state.tops[i].win.identifier = identifier,
            eth::Event::Done => state.publish(),
            eth::Event::Closed => {
                let top = state.tops.remove(i);
                top.cosmic.destroy();
                top.ext.destroy();
                state.publish();
            }
            _ => {}
        }
    }
}

impl Dispatch<cth::ZcosmicToplevelHandleV1, ()> for State {
    fn event(state: &mut Self, handle: &cth::ZcosmicToplevelHandleV1, event: cth::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        let Some(t) = state.tops.iter_mut().find(|t| &t.cosmic == handle) else { return };
        if let cth::Event::State { state: raw } = event {
            let states: Vec<u32> = raw.chunks_exact(4).map(|c| u32::from_ne_bytes([c[0], c[1], c[2], c[3]])).collect();
            let has = |s: cth::State| states.contains(&(s as u32));
            t.win.maximized = has(cth::State::Maximized);
            t.win.minimized = has(cth::State::Minimized);
            t.win.active = has(cth::State::Activated);
            t.win.fullscreen = has(cth::State::Fullscreen);
        }
    }
}

