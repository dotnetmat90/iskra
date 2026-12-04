//! wlr-layer-shell: panels, launchers, wallpapers. Smithay's `render_output` draws the layer map.

use smithay::{
    delegate_layer_shell,
    desktop::{layer_map_for_output, LayerSurface, PopupKind, WindowSurfaceType},
    output::Output,
    reexports::wayland_server::protocol::{wl_output::WlOutput, wl_surface::WlSurface},
    utils::SERIAL_COUNTER,
    wayland::{
        compositor::with_states,
        shell::{
            wlr_layer::{
                KeyboardInteractivity, Layer, LayerSurface as WlrLayerSurface, LayerSurfaceData,
                WlrLayerShellHandler, WlrLayerShellState,
            },
            xdg::PopupSurface,
        },
    },
};

use crate::Comp;

impl WlrLayerShellHandler for Comp {
    fn shell_state(&mut self) -> &mut WlrLayerShellState {
        &mut self.layer_shell_state
    }

    fn new_layer_surface(
        &mut self,
        surface: WlrLayerSurface,
        output: Option<WlOutput>,
        _layer: Layer,
        namespace: String,
    ) {
        let output = output
            .as_ref()
            .and_then(Output::from_resource)
            .or_else(|| self.space.outputs().next().cloned());
        let Some(output) = output else { return };
        let layer = LayerSurface::new(surface, namespace);
        let mapped = layer_map_for_output(&output).map_layer(&layer);
        if let Err(err) = mapped {
            eprintln!("iskra-comp: layer surface: {err}");
        }
    }

    fn new_popup(&mut self, _parent: WlrLayerSurface, popup: PopupSurface) {
        let _ = self.popups.track_popup(PopupKind::Xdg(popup));
    }

    fn layer_destroyed(&mut self, surface: WlrLayerSurface) {
        for output in self.space.outputs() {
            let mut map = layer_map_for_output(output);
            let layer = map.layers().find(|l| l.layer_surface() == &surface).cloned();
            if let Some(layer) = layer {
                map.unmap_layer(&layer);
            }
        }
    }
}

delegate_layer_shell!(Comp);

impl Comp {
    /// Call on commit: places the surface and sends its first configure (its size).
    pub fn layer_commit(&mut self, surface: &WlSurface) {
        let mut exclusive = false;
        for output in self.space.outputs() {
            let mut map = layer_map_for_output(output);
            let Some(layer) = map.layer_for_surface(surface, WindowSurfaceType::TOPLEVEL).cloned() else {
                continue;
            };
            let configured = with_states(surface, |states| {
                states.data_map.get::<LayerSurfaceData>().unwrap().lock().unwrap().initial_configure_sent
            });
            map.arrange();
            if !configured {
                layer.layer_surface().send_configure();
                exclusive = layer.cached_state().keyboard_interactivity == KeyboardInteractivity::Exclusive;
            }
        }
        if exclusive {
            let serial = SERIAL_COUNTER.next_serial();
            self.seat.get_keyboard().unwrap().set_focus(self, Some(surface.clone()), serial);
        }
    }
}
