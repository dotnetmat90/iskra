//! The daemon's Wayland connection (after apps/iskra-agent/src/wl.rs): every window through
//! ext-foreign-toplevel-list and COSMIC's toplevel-info v3 (state, workspace), workspaces through
//! ext-workspace, and acting on windows through COSMIC's toplevel-management v4.

use std::sync::{Arc, Mutex};

use cosmic_protocols::toplevel_info::v1::client::{zcosmic_toplevel_handle_v1 as cth, zcosmic_toplevel_info_v1 as cti};
use cosmic_protocols::toplevel_management::v1::client::zcosmic_toplevel_manager_v1 as ctm;
use wayland_client::globals::{registry_queue_init, GlobalListContents};
use wayland_client::protocol::{wl_output, wl_registry, wl_seat};
use wayland_client::{event_created_child, Connection, Dispatch, Proxy, QueueHandle};
use wayland_protocols::ext::foreign_toplevel_list::v1::client::{
    ext_foreign_toplevel_handle_v1 as eth, ext_foreign_toplevel_list_v1 as etl,
};
use wayland_protocols::ext::workspace::v1::client::{
    ext_workspace_group_handle_v1 as ewg, ext_workspace_handle_v1 as ews, ext_workspace_manager_v1 as ewm,
};

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Win {
    /// The compositor's stable identifier (ext-foreign-toplevel).
    pub identifier: String,
    pub app_id: String,
    pub title: String,
    pub workspace: String,
    pub active: bool,
    pub minimized: bool,
    pub maximized: bool,
    pub fullscreen: bool,
}

struct Ctl {
    conn: Connection,
    manager: ctm::ZcosmicToplevelManagerV1,
    seat: wl_seat::WlSeat,
    output: Option<wl_output::WlOutput>,
    handles: Vec<(String, cth::ZcosmicToplevelHandleV1)>,
    workspaces: Vec<(String, ews::ExtWorkspaceHandleV1)>,
}

#[derive(Default)]
pub struct Shared {
    pub windows: Mutex<Vec<Win>>,
    ctl: Mutex<Option<Ctl>>,
}

impl Shared {
    /// activate (un-minimizing it; the compositor switches to its workspace), maximize, fullscreen.
    pub fn act(&self, identifier: &str, what: &str) -> Result<(), String> {
        let ctl = self.ctl.lock().unwrap();
        let ctl = ctl.as_ref().ok_or("not connected to the compositor")?;
        let h = ctl.handles.iter().find(|(i, _)| i == identifier).map(|(_, h)| h).ok_or("that window is gone")?;
        let m = &ctl.manager;
        match what {
            "activate" => {
                m.unset_minimized(h);
                m.activate(h, &ctl.seat);
            }
            "maximize" => m.set_maximized(h),
            "fullscreen" => m.set_fullscreen(h, None),
            _ => return Err(format!("unknown action {what}")),
        }
        ctl.conn.flush().map_err(|e| e.to_string())
    }

    pub fn move_to(&self, identifier: &str, workspace: &str) -> Result<(), String> {
        let ctl = self.ctl.lock().unwrap();
        let ctl = ctl.as_ref().ok_or("not connected to the compositor")?;
        let h = ctl.handles.iter().find(|(i, _)| i == identifier).map(|(_, h)| h).ok_or("that window is gone")?;
        let ws = ctl.workspaces.iter().find(|(n, _)| n == workspace).map(|(_, w)| w).ok_or("no such workspace")?;
        let out = ctl.output.as_ref().ok_or("no output")?;
        if ctl.manager.version() < 4 {
            return Err("the compositor can't move windows between workspaces".into());
        }
        ctl.manager.move_to_ext_workspace(h, ws, out);
        ctl.conn.flush().map_err(|e| e.to_string())
    }
}

struct Top {
    ext: eth::ExtForeignToplevelHandleV1,
    cosmic: cth::ZcosmicToplevelHandleV1,
    ws: Option<ews::ExtWorkspaceHandleV1>,
    win: Win,
}

pub type OnChange = Box<dyn FnMut(&[Win], &[Win]) + Send>;

struct State {
    shared: Arc<Shared>,
    info: cti::ZcosmicToplevelInfoV1,
    tops: Vec<Top>,
    workspaces: Vec<(ews::ExtWorkspaceHandleV1, String)>,
    on_change: OnChange,
}

impl State {
    fn publish(&mut self) {
        for t in &mut self.tops {
            t.win.workspace = t
                .ws
                .as_ref()
                .and_then(|w| self.workspaces.iter().find(|(h, _)| h == w))
                .map(|(_, n)| n.clone())
                .unwrap_or_default();
        }
        let windows: Vec<Win> = self.tops.iter().map(|t| t.win.clone()).filter(|w| !w.identifier.is_empty()).collect();
        let old = std::mem::replace(&mut *self.shared.windows.lock().unwrap(), windows.clone());
        if let Some(ctl) = self.shared.ctl.lock().unwrap().as_mut() {
            ctl.handles = self.tops.iter().map(|t| (t.win.identifier.clone(), t.cosmic.clone())).collect();
            ctl.workspaces = self.workspaces.iter().map(|(h, n)| (n.clone(), h.clone())).collect();
        }
        if old != windows {
            (self.on_change)(&old, &windows);
        }
    }
}

pub fn run(shared: Arc<Shared>, on_change: OnChange) -> Result<(), Box<dyn std::error::Error>> {
    let conn = Connection::connect_to_env()?;
    let (globals, mut queue) = registry_queue_init::<State>(&conn)?;
    let qh = queue.handle();
    let info: cti::ZcosmicToplevelInfoV1 = globals.bind(&qh, 2..=3, ())?;
    let manager: ctm::ZcosmicToplevelManagerV1 = globals.bind(&qh, 1..=4, ())?;
    let seat: wl_seat::WlSeat = globals.bind(&qh, 1..=9, ())?;
    let _list: etl::ExtForeignToplevelListV1 = globals.bind(&qh, 1..=1, ())?;
    let _ws: Option<ewm::ExtWorkspaceManagerV1> = globals.bind(&qh, 1..=1, ()).ok();
    let output: Option<wl_output::WlOutput> = globals.bind(&qh, 1..=4, ()).ok();
    *shared.ctl.lock().unwrap() =
        Some(Ctl { conn: conn.clone(), manager, seat, output, handles: Vec::new(), workspaces: Vec::new() });
    let mut state = State { shared, info, tops: Vec::new(), workspaces: Vec::new(), on_change };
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

impl Dispatch<wl_output::WlOutput, ()> for State {
    fn event(_: &mut Self, _: &wl_output::WlOutput, _: wl_output::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}

impl Dispatch<ctm::ZcosmicToplevelManagerV1, ()> for State {
    fn event(_: &mut Self, _: &ctm::ZcosmicToplevelManagerV1, _: ctm::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}

impl Dispatch<ewm::ExtWorkspaceManagerV1, ()> for State {
    fn event(state: &mut Self, _: &ewm::ExtWorkspaceManagerV1, event: ewm::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match event {
            ewm::Event::Workspace { workspace } => state.workspaces.push((workspace, String::new())),
            ewm::Event::Done => state.publish(),
            _ => {}
        }
    }
    event_created_child!(State, ewm::ExtWorkspaceManagerV1, [
        ewm::EVT_WORKSPACE_GROUP_OPCODE => (ewg::ExtWorkspaceGroupHandleV1, ()),
        ewm::EVT_WORKSPACE_OPCODE => (ews::ExtWorkspaceHandleV1, ()),
    ]);
}

impl Dispatch<ewg::ExtWorkspaceGroupHandleV1, ()> for State {
    fn event(_: &mut Self, _: &ewg::ExtWorkspaceGroupHandleV1, _: ewg::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}

impl Dispatch<ews::ExtWorkspaceHandleV1, ()> for State {
    fn event(state: &mut Self, h: &ews::ExtWorkspaceHandleV1, event: ews::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match event {
            ews::Event::Name { name } => {
                if let Some(w) = state.workspaces.iter_mut().find(|(w, _)| w == h) {
                    w.1 = name;
                }
            }
            ews::Event::Removed => state.workspaces.retain(|(w, _)| w != h),
            _ => {}
        }
    }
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
            state.tops.push(Top { ext: toplevel, cosmic, ws: None, win: Win::default() });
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
        match event {
            cth::Event::State { state: raw } => {
                let states: Vec<u32> = raw.chunks_exact(4).map(|c| u32::from_ne_bytes([c[0], c[1], c[2], c[3]])).collect();
                let has = |s: cth::State| states.contains(&(s as u32));
                t.win.maximized = has(cth::State::Maximized);
                t.win.minimized = has(cth::State::Minimized);
                t.win.active = has(cth::State::Activated);
                t.win.fullscreen = has(cth::State::Fullscreen);
            }
            cth::Event::ExtWorkspaceEnter { workspace } => t.ws = Some(workspace),
            cth::Event::ExtWorkspaceLeave { workspace } if t.ws.as_ref() == Some(&workspace) => t.ws = None,
            _ => {}
        }
    }
}
