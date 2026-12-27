//! Nested backend: our "monitor" is a window on the host desktop.
//! In Phase 2 a `drm.rs` sits next to this file.

use std::time::Duration;

use smithay::{
    backend::{
        renderer::{
            damage::OutputDamageTracker, element::surface::WaylandSurfaceRenderElement,
            gles::GlesRenderer,
        },
        winit::{self, WinitEvent},
    },
    desktop::space::render_output,
    output::{Mode, Output, PhysicalProperties, Subpixel},
    reexports::{calloop::EventLoop, wayland_server::Display},
    utils::{Rectangle, Transform},
};

use crate::state::Strata;

pub fn init(
    event_loop: &mut EventLoop<Strata>,
    display: Display<Strata>,
) -> Result<Strata, Box<dyn std::error::Error>> {
    let (backend, winit) = winit::init::<GlesRenderer>()?;
    let size = backend.window_size();

    let mut state = Strata::new(event_loop, display, backend)?;

    let output = Output::new(
        "winit".into(),
        PhysicalProperties {
            size: (0, 0).into(),
            subpixel: Subpixel::Unknown,
            make: "Strata".into(),
            model: "Nested".into(),
        },
    );
    output.create_global::<Strata>(&state.display_handle); // wl_output
    let mode = Mode {
        size,
        refresh: 60_000,
    };
    // GL's origin is bottom-left inside a winit window, hence Flipped180.
    output.change_current_state(
        Some(mode),
        Some(Transform::Flipped180),
        None,
        Some((0, 0).into()),
    );
    output.set_preferred(mode);
    state.space.map_output(&output, (0, 0));

    let mut damage_tracker = OutputDamageTracker::from_output(&output);

    event_loop
        .handle()
        .insert_source(winit, move |event, _, state| match event {
            WinitEvent::Resized { size, .. } => {
                let mode = Mode {
                    size,
                    refresh: 60_000,
                };
                output.change_current_state(Some(mode), None, None, None);
                output.set_preferred(mode);
                state.arrange();
            }
            WinitEvent::Input(event) => state.process_input_event(event),
            WinitEvent::Redraw => {
                let damage = Rectangle::from_size(state.backend.window_size());
                {
                    let (renderer, mut framebuffer) = match state.backend.bind() {
                        Ok(bound) => bound,
                        Err(err) => {
                            tracing::error!(%err, "failed to bind the backend");
                            return;
                        }
                    };
                    if let Err(err) =
                        render_output::<_, WaylandSurfaceRenderElement<GlesRenderer>, _, _>(
                            &output,
                            renderer,
                            &mut framebuffer,
                            1.0, // alpha
                            0,   // buffer age: 0 = repaint everything (simple, not optimal)
                            [&state.space],
                            &[],
                            &mut damage_tracker,
                            [0.10, 0.11, 0.15, 1.0],
                        )
                    {
                        tracing::error!(?err, "render failed");
                    }
                }
                if let Err(err) = state.backend.submit(Some(&[damage])) {
                    tracing::error!(%err, "failed to present the frame");
                }

                // Frame callbacks: "now is a good time to draw your next frame".
                for window in state.space.elements() {
                    window.send_frame(
                        &output,
                        state.start_time.elapsed(),
                        Some(Duration::ZERO),
                        |_, _| Some(output.clone()),
                    );
                }
                state.backend.window().request_redraw();
            }
            WinitEvent::CloseRequested => state.loop_signal.stop(),
            _ => {}
        })?;

    Ok(state)
}
