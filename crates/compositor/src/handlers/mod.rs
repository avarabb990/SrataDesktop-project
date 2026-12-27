//! Smithay handler traits: one `impl` + `delegate_*!` per protocol.

mod compositor;
mod xdg_shell;

use smithay::{
    backend::{
        allocator::dmabuf::Dmabuf,
        renderer::{ImportDma, gles::GlesRenderer},
    },
    delegate_data_device, delegate_dmabuf, delegate_output, delegate_seat,
    input::{Seat, SeatHandler, SeatState, pointer::CursorImageStatus},
    reexports::wayland_server::{DisplayHandle, Resource, protocol::wl_surface::WlSurface},
    wayland::{
        dmabuf::{DmabufGlobal, DmabufHandler, DmabufState, ImportNotifier},
        output::OutputHandler,
        selection::{
            SelectionHandler,
            data_device::{
                ClientDndGrabHandler, DataDeviceHandler, DataDeviceState, ServerDndGrabHandler,
                set_data_device_focus,
            },
        },
    },
};

use crate::state::Strata;

// ---- wl_seat ---------------------------------------------------------------

impl SeatHandler for Strata {
    type KeyboardFocus = WlSurface;
    type PointerFocus = WlSurface;
    type TouchFocus = WlSurface;

    fn seat_state(&mut self) -> &mut SeatState<Self> {
        &mut self.seat_state
    }

    // The host draws the mouse cursor while nested. The DRM backend must draw its own.
    fn cursor_image(&mut self, _seat: &Seat<Self>, _image: CursorImageStatus) {}

    fn focus_changed(&mut self, seat: &Seat<Self>, focused: Option<&WlSurface>) {
        let dh = &self.display_handle;
        let client = focused.and_then(|s| dh.get_client(s.id()).ok());
        set_data_device_focus(dh, seat, client); // clipboard follows keyboard focus
    }
}
delegate_seat!(Strata);

// ---- clipboard / drag and drop ---------------------------------------------

impl SelectionHandler for Strata {
    type SelectionUserData = ();
}
impl DataDeviceHandler for Strata {
    fn data_device_state(&self) -> &DataDeviceState {
        &self.data_device_state
    }
}
impl ClientDndGrabHandler for Strata {}
impl ServerDndGrabHandler for Strata {}
delegate_data_device!(Strata);

// ---- wl_output -------------------------------------------------------------

impl OutputHandler for Strata {}
delegate_output!(Strata);

// ---- linux-dmabuf (GPU clients such as Alacritty and GTK4) -----------------

pub fn init_dmabuf(
    dh: &DisplayHandle,
    renderer: &GlesRenderer,
) -> (DmabufState, Option<DmabufGlobal>) {
    let mut state = DmabufState::new();
    let formats = renderer.dmabuf_formats();
    // Software rendering may offer no formats; clients then use wl_shm.
    let global =
        (formats.iter().next().is_some()).then(|| state.create_global::<Strata>(dh, formats));
    (state, global)
}

impl DmabufHandler for Strata {
    fn dmabuf_state(&mut self) -> &mut DmabufState {
        &mut self.dmabuf_state
    }

    fn dmabuf_imported(&mut self, _: &DmabufGlobal, dmabuf: Dmabuf, notifier: ImportNotifier) {
        if self.backend.renderer().import_dmabuf(&dmabuf, None).is_ok() {
            let _ = notifier.successful::<Strata>();
        } else {
            notifier.failed();
        }
    }
}
delegate_dmabuf!(Strata);
