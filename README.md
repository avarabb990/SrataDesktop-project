# Strata: Phase 1, nested tiling compositor

## 1. System setup (Ubuntu 26.04 LTS)

```bash
sudo apt update
# Toolchain, Wayland, input and GPU headers
sudo apt install -y build-essential pkg-config curl git \
  libwayland-dev wayland-protocols libxkbcommon-dev libxkbcommon-x11-0 \
  libegl-dev libgles-dev libgl1-mesa-dri libegl-mesa0 libgbm-dev libdrm-dev
# For the later DRM/KMS phase
sudo apt install -y libudev-dev libinput-dev libseat-dev libpixman-1-dev libdisplay-info-dev
# Test clients and tools
sudo apt install -y foot alacritty weston wayland-utils

# Rust via rustup (needs 1.88 or newer for edition 2024 let-chains)
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
source "$HOME/.cargo/env"
```

GTK4 headers (`libgtk-4-dev libgtk4-layer-shell-dev`) are only needed for the panel phase.

## 2. Layout

```
strata/
├── Cargo.toml                  workspace; shared dependency versions
├── crates/
│   └── compositor/             Phase 1
│       └── src/
│           ├── main.rs         wiring: event loop, display, backend
│           ├── state.rs        shared state, socket, spawn, focus, arrange
│           ├── winit.rs        nested backend (drm.rs will sit beside it)
│           ├── input.rs        keybindings and pointer routing
│           ├── layout.rs       pure tiling math, unit tested
│           └── handlers/       one impl per Wayland protocol
└── session/
    └── run-nested.sh           dev launcher (login session script comes later)
```

Planned, not created yet: `crates/panel` (GTK4 + gtk4-layer-shell) and `crates/ipc`
(panel-to-compositor messages).

## 3. Build, test, run

```bash
cargo build
cargo test
./session/run-nested.sh            # opens a window; click it, then Super+Enter
./session/run-nested.sh -c foot    # or start with a terminal already open
```

Launch a client from another host terminal, using the socket name Strata logs
(`socket="wayland-1"`; it differs if other sockets exist):

```bash
WAYLAND_DISPLAY=wayland-1 foot
WAYLAND_DISPLAY=wayland-1 alacritty
WAYLAND_DISPLAY=wayland-1 wayland-info     # lists the globals we advertise
```

Inside Weston instead of GNOME: start `weston`, then run the script from a terminal in Weston.

| Keys | Action |
|---|---|
| Super+Enter | spawn terminal (`STRATA_TERMINAL`, default `foot`) |
| Super+J / Super+K | focus next / previous |
| Super+Q | close focused window |
| Super+Shift+E | quit |

If GNOME swallows a Super combination: `STRATA_MOD=alt ./session/run-nested.sh`.

## 4. Protocol notes

**The xdg-shell handshake** is the thing to understand first:

1. Client creates `wl_surface` -> `xdg_surface` -> `xdg_toplevel`, then commits with no buffer.
2. We send `configure` with the tile size (`handlers/compositor.rs`).
3. Client acks, draws, attaches its first buffer and commits. The window is now mapped.
4. Only now do we give it keyboard focus. `foot` 1.16 segfaults if focused earlier.

Other globals: `wl_shm` (CPU buffers), `linux-dmabuf` (GPU buffers), `wl_seat` (input),
`wl_output`, `xdg-decoration` (we request no client title bars), `wl_data_device` (clipboard).

## 5. Debugging

```bash
RUST_LOG=strata=debug,smithay=debug ./session/run-nested.sh    # compositor side
WAYLAND_DEBUG=1 WAYLAND_DISPLAY=wayland-1 foot                 # every protocol message
```

- Client vanishes: run it by hand with `WAYLAND_DEBUG=1` and read the last messages.
- Window stays blank: check that `configure` was sent and frame callbacks are firing.
- App opens on the host instead: single-instance / D-Bus apps (GNOME Terminal, browsers
  already running) hand off to the existing process. Test with `foot`.

## Known gaps in Phase 1

Popup grabs (menus don't dismiss on outside click), HiDPI scaling (fixed at 1),
drag-and-drop icons, client cursor images (the host cursor is shown), and
`wlr-layer-shell`, which the panel will need.
