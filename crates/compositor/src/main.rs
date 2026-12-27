//! Strata: a minimal nested tiling compositor (Phase 1).
//!
//! main.rs only wires things together:
//!   * a calloop event loop (everything is single threaded),
//!   * a Wayland display + listening socket (where our clients connect),
//!   * the winit backend (a window on your *current* desktop).

mod handlers;
mod input;
mod layout;
mod state;
mod winit;

use smithay::reexports::{calloop::EventLoop, wayland_server::Display};
use tracing_subscriber::EnvFilter;

use crate::state::Strata;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let filter =
        EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("warn,strata=info"));
    tracing_subscriber::fmt().with_env_filter(filter).init();

    let mut event_loop: EventLoop<Strata> = EventLoop::try_new()?;
    let display: Display<Strata> = Display::new()?;

    // Opens the host window, creates our globals and the socket.
    let mut state = winit::init(&mut event_loop, display)?;

    tracing::info!(socket = ?state.socket_name, modifier = ?state.mod_key, "Strata is running");

    // `strata -c <program> [args...]` starts a client immediately.
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let [flag, program, rest @ ..] = args.as_slice()
        && flag == "-c"
    {
        state.spawn(program, rest);
    }

    // The closure runs after every dispatch: push queued events out to clients.
    event_loop.run(None, &mut state, |state| {
        state.space.refresh();
        state.popups.cleanup();
        if let Err(err) = state.display_handle.flush_clients() {
            tracing::warn!(%err, "failed to flush clients");
        }
    })?;

    Ok(())
}
