//! Input routing and keybindings. Generic over the backend, so libinput can reuse it.

use smithay::{
    backend::input::{
        AbsolutePositionEvent, Axis, AxisSource, ButtonState, Event, InputBackend, InputEvent,
        KeyState, KeyboardKeyEvent, PointerAxisEvent, PointerButtonEvent,
    },
    input::{
        keyboard::{FilterResult, Keysym, ModifiersState},
        pointer::{AxisFrame, ButtonEvent, MotionEvent},
    },
    utils::SERIAL_COUNTER,
};

use crate::state::Strata;

/// The modifier used for compositor shortcuts. Set `STRATA_MOD=alt` if the
/// host desktop steals Super combinations while running nested.
#[derive(Debug, Clone, Copy)]
pub enum ModKey {
    Super,
    Alt,
}

impl ModKey {
    pub fn from_env() -> Self {
        match std::env::var("STRATA_MOD").as_deref() {
            Ok("alt") => Self::Alt,
            _ => Self::Super,
        }
    }

    fn is_held(self, mods: &ModifiersState) -> bool {
        match self {
            Self::Super => mods.logo,
            Self::Alt => mods.alt,
        }
    }
}

#[derive(Debug, Clone, Copy)]
enum Action {
    SpawnTerminal,
    Close,
    FocusNext,
    FocusPrev,
    Quit,
}

fn keybinding(mod_key: ModKey, mods: &ModifiersState, sym: Keysym) -> Option<Action> {
    if !mod_key.is_held(mods) {
        return None;
    }
    // `sym` is the unshifted keysym, so Shift is checked separately.
    match (mods.shift, sym) {
        (false, Keysym::Return) => Some(Action::SpawnTerminal),
        (false, Keysym::q) => Some(Action::Close),
        (false, Keysym::j) => Some(Action::FocusNext),
        (false, Keysym::k) => Some(Action::FocusPrev),
        (true, Keysym::e) => Some(Action::Quit),
        _ => None,
    }
}

impl Strata {
    pub fn process_input_event<I: InputBackend>(&mut self, event: InputEvent<I>) {
        match event {
            InputEvent::Keyboard { event, .. } => self.on_key::<I>(event),
            InputEvent::PointerMotionAbsolute { event, .. } => {
                let Some(output) = self.space.outputs().next() else {
                    return;
                };
                let Some(geo) = self.space.output_geometry(output) else {
                    return;
                };
                let location = event.position_transformed(geo.size) + geo.loc.to_f64();
                let under = self.surface_under(location);
                let Some(pointer) = self.seat.get_pointer() else {
                    return;
                };
                pointer.motion(
                    self,
                    under,
                    &MotionEvent {
                        location,
                        serial: SERIAL_COUNTER.next_serial(),
                        time: event.time_msec(),
                    },
                );
                pointer.frame(self);
            }
            InputEvent::PointerButton { event, .. } => {
                let Some(pointer) = self.seat.get_pointer() else {
                    return;
                };
                // Click to focus.
                if event.state() == ButtonState::Pressed && !pointer.is_grabbed() {
                    let clicked = self
                        .space
                        .element_under(pointer.current_location())
                        .map(|(w, _)| w.clone());
                    if clicked.is_some() {
                        self.focus_window(clicked);
                    }
                }
                pointer.button(
                    self,
                    &ButtonEvent {
                        button: event.button_code(),
                        state: event.state(),
                        serial: SERIAL_COUNTER.next_serial(),
                        time: event.time_msec(),
                    },
                );
                pointer.frame(self);
            }
            InputEvent::PointerAxis { event, .. } => {
                let mut frame = AxisFrame::new(event.time_msec()).source(event.source());
                for axis in [Axis::Horizontal, Axis::Vertical] {
                    let v120 = event.amount_v120(axis);
                    let amount = event
                        .amount(axis)
                        .unwrap_or_else(|| v120.unwrap_or(0.0) * 15.0 / 120.0);
                    if amount != 0.0 {
                        frame = frame.value(axis, amount);
                        if let Some(steps) = v120 {
                            frame = frame.v120(axis, steps as i32);
                        }
                    } else if event.source() == AxisSource::Finger {
                        frame = frame.stop(axis);
                    }
                }
                if let Some(pointer) = self.seat.get_pointer() {
                    pointer.axis(self, frame);
                    pointer.frame(self);
                }
            }
            _ => {}
        }
    }

    fn on_key<I: InputBackend>(&mut self, event: I::KeyboardKeyEvent) {
        let Some(keyboard) = self.seat.get_keyboard() else {
            return;
        };
        let code = event.key_code();
        let key_state = event.state();

        // The filter decides whether the focused client sees the key at all.
        let action = keyboard.input(
            self,
            code,
            key_state,
            SERIAL_COUNTER.next_serial(),
            event.time_msec(),
            |state, mods, handle| match key_state {
                KeyState::Pressed => {
                    let sym = handle.raw_latin_sym_or_raw_current_sym();
                    match sym.and_then(|sym| keybinding(state.mod_key, mods, sym)) {
                        Some(action) => {
                            state.suppressed_keys.push(code);
                            FilterResult::Intercept(Some(action))
                        }
                        None => FilterResult::Forward,
                    }
                }
                KeyState::Released => {
                    if let Some(i) = state.suppressed_keys.iter().position(|k| *k == code) {
                        state.suppressed_keys.remove(i);
                        FilterResult::Intercept(None)
                    } else {
                        FilterResult::Forward
                    }
                }
            },
        );

        if let Some(action) = action.flatten() {
            self.run_action(action);
        }
    }

    fn run_action(&mut self, action: Action) {
        tracing::debug!(?action, "keybinding");
        match action {
            Action::SpawnTerminal => {
                let terminal = std::env::var("STRATA_TERMINAL").unwrap_or_else(|_| "foot".into());
                self.spawn(&terminal, &[]);
            }
            Action::Close => {
                if let Some(i) = self.focused_index()
                    && let Some(toplevel) = self.windows[i].toplevel()
                {
                    toplevel.send_close(); // a polite request; the client decides
                }
            }
            Action::FocusNext | Action::FocusPrev => {
                let len = self.windows.len();
                if len == 0 {
                    return;
                }
                let current = self.focused_index().unwrap_or(0);
                let step = if matches!(action, Action::FocusNext) {
                    1
                } else {
                    len - 1
                };
                let next = self.windows[(current + step) % len].clone();
                self.focus_window(Some(next));
            }
            Action::Quit => self.loop_signal.stop(),
        }
    }
}
