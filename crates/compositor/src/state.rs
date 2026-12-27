//! The single state struct that every Smithay handler is implemented on.

use std::{ffi::OsString, process::Command, sync::Arc, time::Instant};

use smithay::{
    backend::{renderer::gles::GlesRenderer, winit::WinitGraphicsBackend},
    desktop::{PopupManager, Space, Window, WindowSurfaceType},
    input::{Seat, SeatState, keyboard::Keycode},
    reexports::{
        calloop::{EventLoop, Interest, LoopSignal, Mode, PostAction, generic::Generic},
        wayland_protocols::xdg::shell::server::xdg_toplevel,
        wayland_server::{
            Display, DisplayHandle,
            backend::{ClientData, ClientId, DisconnectReason},
            protocol::wl_surface::WlSurface,
        },
    },
    utils::{Logical, Point, SERIAL_COUNTER},
    wayland::{
        compositor::{CompositorClientState, CompositorState},
        dmabuf::{DmabufGlobal, DmabufState},
        output::OutputManagerState,
        selection::data_device::DataDeviceState,
        shell::xdg::{XdgShellState, decoration::XdgDecorationState},
        shm::ShmState,
        socket::ListeningSocketSource,
    },
};

use crate::{input::ModKey, layout};

/// Pixels between tiles and around the screen edge.
const GAP: i32 = 8;

pub struct Strata {
    pub start_time: Instant,
    pub socket_name: OsString,
    pub display_handle: DisplayHandle,
    pub loop_signal: LoopSignal,
    pub backend: WinitGraphicsBackend<GlesRenderer>,

    /// Where windows and outputs live; used for rendering and hit testing.
    pub space: Space<Window>,
    /// Tiling order (index 0 = master). `Space` reorders on raise, so we keep our own.
    pub windows: Vec<Window>,
    /// New windows that have not drawn yet, so must not receive focus.
    pub awaiting_map: Vec<Window>,
    pub popups: PopupManager,

    // Protocol state, one per Wayland global we advertise.
    pub compositor_state: CompositorState, // wl_compositor, wl_subcompositor
    pub xdg_shell_state: XdgShellState,    // xdg_wm_base
    pub shm_state: ShmState,               // wl_shm (CPU buffers)
    pub dmabuf_state: DmabufState,         // zwp_linux_dmabuf_v1 (GPU buffers)
    pub _dmabuf_global: Option<DmabufGlobal>,
    pub seat_state: SeatState<Strata>,             // wl_seat
    pub data_device_state: DataDeviceState,        // clipboard / drag and drop
    pub _output_manager_state: OutputManagerState, // xdg_output
    pub _xdg_decoration_state: XdgDecorationState, // lets us disable client title bars

    pub seat: Seat<Strata>,
    pub mod_key: ModKey,
    /// Keys swallowed by a keybinding, so their release is swallowed too.
    pub suppressed_keys: Vec<Keycode>,
}

impl Strata {
    pub fn new(
        event_loop: &mut EventLoop<Strata>,
        display: Display<Strata>,
        mut backend: WinitGraphicsBackend<GlesRenderer>,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        let dh = display.handle();

        let compositor_state = CompositorState::new::<Self>(&dh);
        let xdg_shell_state = XdgShellState::new::<Self>(&dh);
        let shm_state = ShmState::new::<Self>(&dh, vec![]);
        let output_manager_state = OutputManagerState::new_with_xdg_output::<Self>(&dh);
        let data_device_state = DataDeviceState::new::<Self>(&dh);
        let xdg_decoration_state = XdgDecorationState::new::<Self>(&dh);
        let (dmabuf_state, dmabuf_global) = crate::handlers::init_dmabuf(&dh, backend.renderer());

        let mut seat_state = SeatState::new();
        let mut seat: Seat<Self> = seat_state.new_wl_seat(&dh, "seat0");
        seat.add_keyboard(Default::default(), 300, 30)?; // repeat delay (ms), rate (Hz)
        seat.add_pointer();

        let socket_name = Self::init_socket(event_loop, display)?;

        Ok(Self {
            start_time: Instant::now(),
            socket_name,
            display_handle: dh,
            loop_signal: event_loop.get_signal(),
            backend,
            space: Space::default(),
            windows: Vec::new(),
            awaiting_map: Vec::new(),
            popups: PopupManager::default(),
            compositor_state,
            xdg_shell_state,
            shm_state,
            dmabuf_state,
            _dmabuf_global: dmabuf_global,
            seat_state,
            data_device_state,
            _output_manager_state: output_manager_state,
            _xdg_decoration_state: xdg_decoration_state,
            seat,
            mod_key: ModKey::from_env(),
            suppressed_keys: Vec::new(),
        })
    }

    /// Creates `$XDG_RUNTIME_DIR/wayland-N` and hooks client traffic into the loop.
    fn init_socket(
        event_loop: &mut EventLoop<Strata>,
        display: Display<Strata>,
    ) -> Result<OsString, Box<dyn std::error::Error>> {
        let socket = ListeningSocketSource::new_auto()?;
        let socket_name = socket.socket_name().to_os_string();
        let handle = event_loop.handle();

        // New connections.
        handle.insert_source(socket, |stream, _, state| {
            if let Err(err) = state
                .display_handle
                .insert_client(stream, Arc::new(ClientState::default()))
            {
                tracing::warn!(%err, "failed to add client");
            }
        })?;

        // Requests from connected clients.
        handle.insert_source(
            Generic::new(display, Interest::READ, Mode::Level),
            |_, display, state| {
                // SAFETY: the display is owned by this source and never dropped early.
                unsafe { display.get_mut().dispatch_clients(state)? };
                Ok(PostAction::Continue)
            },
        )?;

        Ok(socket_name)
    }

    /// Launch a program as a client of *this* compositor, not the host.
    pub fn spawn(&self, program: &str, args: &[String]) {
        let child = Command::new(program)
            .args(args)
            .env("WAYLAND_DISPLAY", &self.socket_name)
            .env("XDG_SESSION_TYPE", "wayland")
            .env_remove("DISPLAY") // don't let apps fall back to the host's X server
            .spawn();

        match child {
            // Wait on a helper thread so exited programs don't linger as zombies.
            Ok(mut child) => {
                std::thread::spawn(move || child.wait());
            }
            Err(err) => tracing::error!(program, %err, "failed to spawn"),
        }
    }

    pub fn surface_under(
        &self,
        pos: Point<f64, Logical>,
    ) -> Option<(WlSurface, Point<f64, Logical>)> {
        let (window, location) = self.space.element_under(pos)?;
        window
            .surface_under(pos - location.to_f64(), WindowSurfaceType::ALL)
            .map(|(surface, offset)| (surface, (offset + location).to_f64()))
    }

    /// Give keyboard focus to a window and mark it activated.
    pub fn focus_window(&mut self, window: Option<Window>) {
        if window
            .as_ref()
            .is_some_and(|w| self.awaiting_map.contains(w))
        {
            return; // it gets focus when it maps, see handlers/compositor.rs
        }
        for w in &self.windows {
            w.set_activated(Some(w) == window.as_ref());
            if let Some(toplevel) = w.toplevel()
                && toplevel.is_initial_configure_sent()
            {
                toplevel.send_pending_configure();
            }
        }
        if let Some(w) = &window {
            self.space.raise_element(w, false);
        }

        let surface = window.and_then(|w| w.toplevel().map(|t| t.wl_surface().clone()));
        if let Some(keyboard) = self.seat.get_keyboard() {
            keyboard.set_focus(self, surface, SERIAL_COUNTER.next_serial());
        }
    }

    pub fn focused_index(&self) -> Option<usize> {
        let focus = self.seat.get_keyboard()?.current_focus()?;
        self.windows
            .iter()
            .position(|w| w.toplevel().is_some_and(|t| t.wl_surface() == &focus))
    }

    /// Recompute every tile and tell clients their new size.
    pub fn arrange(&mut self) {
        let Some(output) = self.space.outputs().next().cloned() else {
            return;
        };
        let Some(area) = self.space.output_geometry(&output) else {
            return;
        };

        let tiles = layout::master_stack(area, self.windows.len(), GAP);
        for (window, tile) in self.windows.iter().zip(tiles) {
            if let Some(toplevel) = window.toplevel() {
                toplevel.with_pending_state(|s| {
                    s.size = Some(tile.size);
                    // "Tiled" tells clients to drop rounded corners and shadows.
                    s.states.set(xdg_toplevel::State::TiledLeft);
                    s.states.set(xdg_toplevel::State::TiledRight);
                    s.states.set(xdg_toplevel::State::TiledTop);
                    s.states.set(xdg_toplevel::State::TiledBottom);
                });
                // The first configure must wait for the client's first commit.
                if toplevel.is_initial_configure_sent() {
                    toplevel.send_pending_configure();
                }
            }
            self.space.map_element(window.clone(), tile.loc, false);
        }
    }
}

/// Per-client data required by Smithay.
#[derive(Default)]
pub struct ClientState {
    pub compositor_state: CompositorClientState,
}

impl ClientData for ClientState {
    fn initialized(&self, _: ClientId) {}
    fn disconnected(&self, _: ClientId, _: DisconnectReason) {}
}
