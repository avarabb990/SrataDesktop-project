//! wl_surface lifecycle. Every visual change a client makes arrives as a `commit`.

use smithay::{
    backend::renderer::utils::{on_commit_buffer_handler, with_renderer_surface_state},
    delegate_compositor, delegate_shm,
    desktop::PopupKind,
    reexports::wayland_server::{
        Client,
        protocol::{wl_buffer::WlBuffer, wl_surface::WlSurface},
    },
    wayland::{
        buffer::BufferHandler,
        compositor::{
            CompositorClientState, CompositorHandler, CompositorState, get_parent,
            is_sync_subsurface,
        },
        shm::{ShmHandler, ShmState},
    },
};

use crate::state::{ClientState, Strata};

impl CompositorHandler for Strata {
    fn compositor_state(&mut self) -> &mut CompositorState {
        &mut self.compositor_state
    }

    fn client_compositor_state<'a>(&self, client: &'a Client) -> &'a CompositorClientState {
        &client
            .get_data::<ClientState>()
            .expect("every client is inserted with ClientState")
            .compositor_state
    }

    fn commit(&mut self, surface: &WlSurface) {
        on_commit_buffer_handler::<Self>(surface);

        if !is_sync_subsurface(surface) {
            let mut root = surface.clone();
            while let Some(parent) = get_parent(&root) {
                root = parent;
            }
            if let Some(window) = self
                .windows
                .iter()
                .find(|w| w.toplevel().is_some_and(|t| t.wl_surface() == &root))
            {
                window.on_commit();
            }
        }

        // xdg-shell handshake: the client commits with no buffer, we answer with a
        // configure (carrying the tile size), then it attaches its first buffer.
        if let Some(toplevel) = self
            .windows
            .iter()
            .filter_map(|w| w.toplevel())
            .find(|t| t.wl_surface() == surface)
            && !toplevel.is_initial_configure_sent()
        {
            toplevel.send_configure();
        }

        // First buffer attached: the window is now mapped and may take focus.
        if let Some(index) = self
            .awaiting_map
            .iter()
            .position(|w| w.toplevel().is_some_and(|t| t.wl_surface() == surface))
            && with_renderer_surface_state(surface, |s| s.buffer().is_some()) == Some(true)
        {
            let window = self.awaiting_map.remove(index);
            self.focus_window(Some(window));
        }

        self.popups.commit(surface);
        if let Some(PopupKind::Xdg(popup)) = self.popups.find_popup(surface)
            && !popup.is_initial_configure_sent()
            && let Err(err) = popup.send_configure()
        {
            tracing::warn!(?err, "popup configure failed");
        }
    }
}
delegate_compositor!(Strata);

impl BufferHandler for Strata {
    fn buffer_destroyed(&mut self, _buffer: &WlBuffer) {}
}

impl ShmHandler for Strata {
    fn shm_state(&self) -> &ShmState {
        &self.shm_state
    }
}
delegate_shm!(Strata);
