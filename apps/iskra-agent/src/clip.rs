//! The clipboard through ext-data-control: read the current text, or own the clipboard with new
//! text (served from a thread until something else is copied).

use std::io::{Read, Write};
use std::os::fd::{AsFd, OwnedFd};

use wayland_client::globals::{registry_queue_init, GlobalListContents};
use wayland_client::protocol::{wl_registry, wl_seat};
use wayland_client::{delegate_noop, event_created_child, Connection, Dispatch, QueueHandle};
use wayland_protocols::ext::data_control::v1::client::{
    ext_data_control_device_v1 as dev, ext_data_control_manager_v1 as mgr, ext_data_control_offer_v1 as offer,
    ext_data_control_source_v1 as source,
};

const TEXT: [&str; 4] = ["text/plain;charset=utf-8", "text/plain", "UTF8_STRING", "STRING"];

#[derive(Default)]
struct State {
    offers: Vec<(offer::ExtDataControlOfferV1, Vec<String>)>,
    selection: Option<Option<offer::ExtDataControlOfferV1>>,
    text: String,
    cancelled: bool,
}

type Conn = (Connection, wayland_client::EventQueue<State>, mgr::ExtDataControlManagerV1, dev::ExtDataControlDeviceV1);

fn connect() -> Result<Conn, String> {
    let e = |e: &dyn std::fmt::Display| e.to_string();
    let conn = Connection::connect_to_env().map_err(|x| e(&x))?;
    let (globals, queue) = registry_queue_init::<State>(&conn).map_err(|x| e(&x))?;
    let qh = queue.handle();
    let seat: wl_seat::WlSeat = globals.bind(&qh, 1..=9, ()).map_err(|x| e(&x))?;
    let manager: mgr::ExtDataControlManagerV1 = globals.bind(&qh, 1..=1, ()).map_err(|x| e(&x))?;
    let device = manager.get_data_device(&seat, &qh, ());
    Ok((conn, queue, manager, device))
}

pub fn get() -> Result<String, String> {
    let (conn, mut queue, _manager, _device) = connect()?;
    let mut state = State::default();
    while state.selection.is_none() {
        queue.blocking_dispatch(&mut state).map_err(|e| e.to_string())?;
    }
    let Some(Some(sel)) = state.selection.take() else { return Ok(String::new()) };
    let mimes = state.offers.iter().find(|(o, _)| *o == sel).map(|(_, m)| m.clone()).unwrap_or_default();
    let Some(mime) = TEXT.iter().find(|t| mimes.iter().any(|m| m == *t)) else {
        return Err(format!("the clipboard holds no text (types: {})", mimes.join(", ")));
    };
    let (read, write) = rustix::pipe::pipe().map_err(|e| e.to_string())?;
    sel.receive(mime.to_string(), write.as_fd());
    drop(write);
    conn.flush().map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    std::fs::File::from(read).read_to_end(&mut out).map_err(|e| e.to_string())?;
    Ok(String::from_utf8_lossy(&out).into_owned())
}

/// Owns the clipboard with `text` on a thread of its own; returns once it is set.
pub fn set(text: String) -> Result<(), String> {
    let (conn, mut queue, manager, device) = connect()?;
    let qh = queue.handle();
    let src = manager.create_data_source(&qh, ());
    for m in TEXT {
        src.offer(m.to_string());
    }
    device.set_selection(Some(&src));
    conn.flush().map_err(|e| e.to_string())?;
    std::thread::spawn(move || {
        let mut state = State { text, ..Default::default() };
        while !state.cancelled {
            if queue.blocking_dispatch(&mut state).is_err() {
                break;
            }
        }
    });
    Ok(())
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for State {
    fn event(_: &mut Self, _: &wl_registry::WlRegistry, _: wl_registry::Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<Self>) {}
}
delegate_noop!(State: ignore wl_seat::WlSeat);
delegate_noop!(State: mgr::ExtDataControlManagerV1);

impl Dispatch<dev::ExtDataControlDeviceV1, ()> for State {
    fn event(state: &mut Self, _: &dev::ExtDataControlDeviceV1, event: dev::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match event {
            dev::Event::DataOffer { id } => state.offers.push((id, Vec::new())),
            dev::Event::Selection { id } => state.selection = Some(id),
            _ => {}
        }
    }
    event_created_child!(State, dev::ExtDataControlDeviceV1, [
        dev::EVT_DATA_OFFER_OPCODE => (offer::ExtDataControlOfferV1, ()),
    ]);
}

impl Dispatch<offer::ExtDataControlOfferV1, ()> for State {
    fn event(state: &mut Self, o: &offer::ExtDataControlOfferV1, event: offer::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let offer::Event::Offer { mime_type } = event {
            if let Some(entry) = state.offers.iter_mut().find(|(x, _)| x == o) {
                entry.1.push(mime_type);
            }
        }
    }
}

impl Dispatch<source::ExtDataControlSourceV1, ()> for State {
    fn event(state: &mut Self, _: &source::ExtDataControlSourceV1, event: source::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match event {
            source::Event::Send { fd, .. } => {
                let fd: OwnedFd = fd;
                let _ = std::fs::File::from(fd).write_all(state.text.as_bytes());
            }
            source::Event::Cancelled => state.cancelled = true,
            _ => {}
        }
    }
}
