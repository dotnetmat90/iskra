use std::{ffi::OsString, sync::Arc};

use crate::shell::Hit;
use smithay::{
    desktop::{layer_map_for_output, LayerSurface, PopupManager, Space, Window, WindowSurfaceType},
    input::{Seat, SeatState},
    reexports::{
        calloop::{generic::Generic, EventLoop, Interest, Mode, PostAction},
        wayland_server::{
            backend::{ClientData, ClientId, DisconnectReason},
            protocol::wl_surface::WlSurface,
            Display, DisplayHandle,
        },
    },
    utils::{Logical, Point},
    wayland::{
        compositor::{CompositorClientState, CompositorState},
        output::OutputManagerState,
        selection::data_device::DataDeviceState,
        shell::{
            wlr_layer::{Layer, WlrLayerShellState},
            xdg::{decoration::XdgDecorationState, XdgShellState},
        },
        shm::ShmState,
        socket::ListeningSocketSource,
    },
};

pub struct Comp {
    pub start_time: std::time::Instant,
    pub socket_name: OsString,
    pub display_handle: DisplayHandle,

    pub space: Space<Window>,
    /// Something may have changed what is on the screen: draw (output.rs).
    pub dirty: bool,
    pub quit: bool,
    /// A picture to use as the wallpaper from the next frame on.
    pub new_wallpaper: Option<String>,
    /// How often the panel's settings were asked for (Settings asks; the shell opens them).
    pub panel_settings: u32,
    /// The work area that maximised windows were last fitted to.
    pub fitted: Option<crate::shell::LRect>,
    /// The window list as last told to the shell, its number, and who waits for the next one.
    pub list: (u64, String),
    pub waiters: Vec<std::sync::mpsc::Sender<String>>,

    // Smithay State
    pub compositor_state: CompositorState,
    pub xdg_shell_state: XdgShellState,
    pub shm_state: ShmState,
    pub output_manager_state: OutputManagerState,
    pub seat_state: SeatState<Comp>,
    pub data_device_state: DataDeviceState,
    pub popups: PopupManager,

    pub seat: Seat<Self>,
    /// Left, middle, right: Orbital reports all three on every change.
    pub buttons: [bool; 3],
    pub screen: (i32, i32),
    pub layer_shell_state: WlrLayerShellState,
    /// Key whose press a shortcut used; its release is kept from clients too.
    pub swallowed: Option<u32>,
    pub decoration_state: XdgDecorationState,
    pub minimized: Vec<Window>,
    pub had_focus: bool,
    /// Super is down and no other key or button has been used since.
    pub super_alone: bool,
    pub super_taps: u32,
    /// Last press on a title bar (for double clicks).
    pub last_title_press: Option<(std::time::Instant, u64)>,
    /// The pointer's picture.
    pub pointer: crate::decor::Pointer,
    /// Pointer positions are 0..65536 across the screen (inputd), not pixels (Orbital).
    pub absolute_input: bool,
}

impl Comp {
    pub fn new(event_loop: &mut EventLoop<Self>, display: Display<Self>) -> Self {
        let start_time = std::time::Instant::now();

        let dh = display.handle();

        // Here we initialize implementations of some wayland protocols
        // Some of them require us to implement traits on the Comp state,
        // you can find those implementations in the `crate::handlers` module

        // Initialize protocols needed for displaying windows
        let compositor_state = CompositorState::new::<Self>(&dh);
        let xdg_shell_state = XdgShellState::new::<Self>(&dh);
        let shm_state = ShmState::new::<Self>(&dh, vec![]);
        let decoration_state = XdgDecorationState::new::<Self>(&dh);
        let layer_shell_state = WlrLayerShellState::new::<Self>(&dh);
        let popups = PopupManager::default();

        let output_manager_state = OutputManagerState::new_with_xdg_output::<Self>(&dh);

        // Data device is responsible for clipboard and drag-and-drop
        let data_device_state = DataDeviceState::new::<Self>(&dh);

        // A seat is a group of keyboards, pointer and touch devices.
        // A seat typically has a pointer and maintains a keyboard focus and a pointer focus.
        let mut seat_state = SeatState::new();
        let mut seat: Seat<Self> = seat_state.new_wl_seat(&dh, "seat0");

        // Notify clients that we have a keyboard, for the sake of the example we assume that keyboard is always present.
        // You may want to track keyboard hot-plug in real compositor.
        seat.add_keyboard(Default::default(), 200, 25).unwrap();

        // Notify clients that we have a pointer (mouse)
        // Here we assume that there is always pointer plugged in
        seat.add_pointer();

        // A space represents a two-dimensional plane. Windows and Outputs can be mapped onto it.
        //
        // Windows get a position and stacking order through mapping.
        // Outputs become views of a part of the Space and can be rendered via Space::render_output.
        let space = Space::default();

        // Setup a wayland socket that will be used to accept clients
        let socket_name = Self::init_wayland_listener(display, event_loop);

        Self {
            start_time,
            display_handle: dh,

            space,
            dirty: true,
            quit: false,
            new_wallpaper: None,
            panel_settings: 0,
            fitted: None,
            list: (0, String::new()),
            waiters: Vec::new(),
            socket_name,

            compositor_state,
            xdg_shell_state,
            shm_state,
            output_manager_state,
            seat_state,
            data_device_state,
            popups,
            seat,
            buttons: [false; 3],
            screen: (0, 0),
            layer_shell_state,
            swallowed: None,
            decoration_state,
            minimized: Vec::new(),
            had_focus: false,
            super_alone: false,
            super_taps: 0,
            last_title_press: None,
            pointer: Default::default(),
            absolute_input: false,
        }
    }

    fn init_wayland_listener(display: Display<Comp>, event_loop: &mut EventLoop<Self>) -> OsString {
        // Creates a new listening socket, automatically choosing the next available `wayland` socket name.
        let listening_socket = ListeningSocketSource::new_auto().unwrap();

        // Get the name of the listening socket.
        // Clients will connect to this socket.
        let socket_name = listening_socket.socket_name().to_os_string();

        let loop_handle = event_loop.handle();

        loop_handle
            .insert_source(listening_socket, move |client_stream, _, state| {
                // Inside the callback, you should insert the client into the display.
                //
                // You may also associate some data with the client when inserting the client.
                state
                    .display_handle
                    .insert_client(client_stream, Arc::new(ClientState::default()))
                    .unwrap();
            })
            .expect("Failed to init the wayland event source.");

        // You also need to add the display itself to the event loop, so that client events will be processed by wayland-server.
        loop_handle
            .insert_source(
                Generic::new(display, Interest::READ, Mode::Level),
                |_, display, state| {
                    state.dirty = true;
                    // Safety: we don't drop the display
                    unsafe {
                        display.get_mut().dispatch_clients(state).unwrap();
                    }
                    Ok(PostAction::Continue)
                },
            )
            .unwrap();

        socket_name
    }

    pub fn surface_under(&self, pos: Point<f64, Logical>) -> Option<(WlSurface, Point<f64, Logical>)> {
        let layer = |layers: &[Layer]| self.layer_under(pos, layers).map(|(_, s, p)| (s, p));
        layer(&[Layer::Overlay, Layer::Top])
            .or_else(|| {
                match self.window_hit(pos) {
                    Some(Hit::Surface(_, s, p)) => Some((s, p)),
                    // A title bar is ours, and covers what is behind it.
                    Some(Hit::Title(..) | Hit::Edge(..)) => None,
                    None => layer(&[Layer::Bottom, Layer::Background]),
                }
            })
    }

    /// The front layer surface at `pos` in the first of `layers` that has one there.
    pub fn layer_under(
        &self,
        pos: Point<f64, Logical>,
        layers: &[Layer],
    ) -> Option<(LayerSurface, WlSurface, Point<f64, Logical>)> {
        // ponytail: one output at (0, 0), so output and global positions are the same.
        let map = layer_map_for_output(self.space.outputs().next()?);
        layers.iter().find_map(|l| {
            map.layers_on(*l).rev().find_map(|layer| {
                let at = map.layer_geometry(layer)?.loc;
                let (s, p) = layer.surface_under(pos - at.to_f64(), WindowSurfaceType::ALL)?;
                Some((layer.clone(), s, (p + at).to_f64()))
            })
        })
    }
}

/// Data associated with a wayland client that connects to Comp.
/// One instance of this type per client.
#[derive(Default)]
pub struct ClientState {
    pub compositor_state: CompositorClientState,
}

impl ClientData for ClientState {
    fn initialized(&self, _client_id: ClientId) {}
    fn disconnected(&self, _client_id: ClientId, _reason: DisconnectReason) {}
}
