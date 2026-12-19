// Portions derived from Smithay's smallvil example (MIT, Copyright (c) 2017 Victor Berger and Victoria Brekenfeld); see LICENSES/MIT-smithay.txt

//! Input handling. `process_input_event` only translates backend events; the behavior lives in
//! the backend-agnostic `key`/`pointer_*` methods, which the headless tests call directly.

use std::borrow::Cow;

use smithay::{
    backend::input::{
        AbsolutePositionEvent, Axis, AxisSource, ButtonState, Event, InputBackend, InputEvent, InputTime,
        KeyState, KeyboardKeyEvent, PointerAxisEvent, PointerButtonEvent, PointerMotionEvent,
    },
    desktop::PopupManager,
    input::{
        keyboard::{KeyboardSource, Keycode},
        pointer::{AxisFrame, ButtonEvent, GrabStartData, MotionEvent},
    },
    reexports::wayland_server::{Resource, protocol::wl_surface::WlSurface},
    utils::{Logical, Physical, Point, SERIAL_COUNTER, Serial, Size},
    wayland::seat::WaylandFocus,
};

use crate::{
    ClientState, focus::KeyboardFocusTarget, grabs::ResizeEdge, state::State, window::WindowElement,
    workspaces::WindowMode,
};

/// Linux evdev button codes (linux/input-event-codes.h).
pub const BTN_LEFT: u32 = 0x110;
pub const BTN_RIGHT: u32 = 0x111;

impl State {
    pub fn process_input_event<I: InputBackend>(&mut self, event: InputEvent<I>) {
        // here, where what the user does comes in, and not where Koema Comp moves the pointer itself
        if !matches!(
            event,
            InputEvent::DeviceAdded { .. } | InputEvent::DeviceRemoved { .. }
        ) {
            self.note_activity();
            // monitors turned off come on at a press, a movement or a touch, not as one ends;
            // the event then goes to whoever would get it
            let ending = match &event {
                InputEvent::Keyboard { event, .. } => event.state() == KeyState::Released,
                InputEvent::PointerButton { event, .. } => event.state() == ButtonState::Released,
                InputEvent::TouchUp { .. } | InputEvent::TouchCancel { .. } => true,
                _ => false,
            };
            if !ending {
                self.power_on_monitors();
            }
        }
        match event {
            InputEvent::Keyboard { event, .. } => {
                self.key(event.key_code(), event.state(), Event::time(&event));
            }
            InputEvent::PointerMotion { event, .. } => {
                self.pointer_motion_by(event.delta(), event.delta_unaccel(), event.time())
            }
            InputEvent::PointerMotionAbsolute { event, .. } => {
                let size = self.window_size();
                let pos = (event.x_transformed(size.w), event.y_transformed(size.h));
                if let Some(pos) = self.window_point(pos.into()) {
                    self.pointer_motion_to(pos, event.time());
                }
            }
            InputEvent::PointerButton { event, .. } => {
                self.pointer_button(event.button_code(), event.state(), event.time());
            }
            InputEvent::PointerAxis { event, .. } => {
                let source = event.source();

                let horizontal_amount = event
                    .amount(Axis::Horizontal)
                    .unwrap_or_else(|| event.amount_v120(Axis::Horizontal).unwrap_or(0.0) * 15.0 / 120.);
                let vertical_amount = event
                    .amount(Axis::Vertical)
                    .unwrap_or_else(|| event.amount_v120(Axis::Vertical).unwrap_or(0.0) * 15.0 / 120.);
                let horizontal_amount_discrete = event.amount_v120(Axis::Horizontal);
                let vertical_amount_discrete = event.amount_v120(Axis::Vertical);

                let mut frame = AxisFrame::new(event.time()).source(source);
                if horizontal_amount != 0.0 {
                    frame = frame.value(Axis::Horizontal, horizontal_amount);
                    if let Some(discrete) = horizontal_amount_discrete {
                        frame = frame.v120(Axis::Horizontal, discrete as i32);
                    }
                }
                if vertical_amount != 0.0 {
                    frame = frame.value(Axis::Vertical, vertical_amount);
                    if let Some(discrete) = vertical_amount_discrete {
                        frame = frame.v120(Axis::Vertical, discrete as i32);
                    }
                }

                if source == AxisSource::Finger {
                    if event.amount(Axis::Horizontal) == Some(0.0) {
                        frame = frame.stop(Axis::Horizontal);
                    }
                    if event.amount(Axis::Vertical) == Some(0.0) {
                        frame = frame.stop(Axis::Vertical);
                    }
                }

                self.pointer_axis(frame);
            }
            _ => {}
        }
    }

    /// A key went down or up: a shortcut's key runs it, any other is delivered to the window
    /// with keyboard focus only.
    pub fn key(&mut self, keycode: Keycode, state: KeyState, time: InputTime) {
        // the screen reader's nudge has the keyboard away for a moment: the key waits for it
        if self.hold_key_of_the_nudge(keycode, state, time) {
            return;
        }
        let serial = SERIAL_COUNTER.next_serial();
        let keyboard = self.keyboard();
        let mut modifier_only = false;
        let action = keyboard.input(self, keycode, state, serial, time, |this, mods, keysym| {
            modifier_only = keysym.raw_syms().iter().any(|sym| sym.is_modifier_key())
                || keysym.modified_sym().is_modifier_key();
            this.filter_shortcut(keycode, state, mods, keysym)
        });
        match action {
            Some(Some(shortcut)) => self.run_shortcut(shortcut, time),
            // intercepted, no shortcut to run
            Some(None) => {}
            None if state == KeyState::Pressed => {
                // it reached a surface that has the keyboard: the user is at the keys. Not a
                // lone modifier (the Super and Alt of a shortcut type nothing), and not a key
                // with no surface to get it (one at boot, before the login window)
                if !modifier_only && keyboard.current_focus().is_some() {
                    self.screen_reader_keys = true;
                }
                let focus = keyboard
                    .current_focus()
                    .and_then(|f| f.wl_surface().map(Cow::into_owned));
                self.note_press(focus, serial);
            }
            None => {}
        }
        // the modifier of the window switcher was let go: its window comes, after the release
        self.finish_switcher();
        // the release still reaches the app, as the press did
        if state == KeyState::Released && self.super_tap == Some(keycode) {
            self.super_tap = None;
            self.ask_for_start_menu();
        }
    }

    /// The nested Koema Comp window lost the host's keyboard focus (Alt+Tab, for example): the
    /// host will not send the releases of the keys and pointer buttons still held, so release
    /// them here. A button left held would keep the pointer's grab for good: no press would
    /// reach a window nor focus it again, and a window unfocused by a press on the background
    /// would stay so.
    pub fn host_focus_lost(&mut self) {
        // the host took the modifier of the window switcher: no release will tell it is over
        self.cancel_switcher();
        let keyboard = self.keyboard();
        keyboard.release_source(self, KeyboardSource::MAIN);
        for button in std::mem::take(&mut self.buttons_down) {
            self.pointer_button(button, ButtonState::Released, InputTime::now());
        }
    }

    /// The size of the Koema Comp window, which shows all monitors side by side, each in its own
    /// pixels.
    fn window_size(&self) -> Size<i32, Physical> {
        self.space
            .outputs()
            .filter_map(|output| output.current_mode())
            .fold((0, 0).into(), |size: Size<i32, Physical>, mode| {
                (size.w + mode.size.w, size.h.max(mode.size.h)).into()
            })
    }

    /// The point in the space shown at `pos`, in pixels of the Koema Comp window: on the monitor
    /// drawn there, at that monitor's scale. `None` with no monitor.
    pub fn window_point(&self, pos: Point<f64, Physical>) -> Option<Point<f64, Logical>> {
        let mut left = 0.0;
        let mut last = None;
        for output in self.space.outputs() {
            let (Some(geometry), Some(mode)) = (self.space.output_geometry(output), output.current_mode())
            else {
                continue;
            };
            let scale = output.current_scale().fractional_scale();
            let point = geometry.loc.to_f64() + (pos - Point::from((left, 0.0))).to_logical(scale);
            left += mode.size.w as f64;
            last = Some(point);
            if pos.x < left {
                break;
            }
        }
        last
    }

    /// The pointer moved to `pos`, in the space's coordinates, kept on the monitors.
    pub fn pointer_motion(&mut self, pos: Point<f64, Logical>, time: InputTime) {
        let pos = self.clamp_to_outputs(pos);
        // the drawn pointer moves, and a grab may move a window
        self.redraw_queued = true;
        let serial = SERIAL_COUNTER.next_serial();
        let pointer = self.seat.get_pointer().unwrap();
        // choosing a screenshot's area, no app has the pointer
        let choosing = self.choosing_area();
        // only the capture bar, where it is shown, gets the pointer
        let under = if choosing {
            self.capture_bar_under(pos)
                .map(|(surface, location)| (self.pointer_focus_of(surface), location))
        } else {
            self.pointer_focus_under(pos)
        };
        self.choosing_moved(pos);
        let event = MotionEvent {
            location: pos,
            serial,
            time,
        };
        let grabbed = pointer.is_grabbed();
        let before = pointer.current_focus();
        pointer.motion(self, under.clone(), &event);
        // the grab of a menu already closed (by Esc, say) ends on this motion and swallows it,
        // leaving the app with the pointer where it was: a click right after would land there.
        // And an app the pointer came into is told the place again, as a motion (wlroots does
        // the same): XWayland, told of a relative motion and of the pointer coming in but of
        // no motion, adds the one to the other and takes the click somewhere else
        if (grabbed && !pointer.is_grabbed()) || (under.is_some() && pointer.current_focus() != before) {
            pointer.motion(self, under, &event);
        }
        pointer.frame(self);
        self.sync_pointer_constraint();
        self.refresh_resize_shape();
    }

    /// The pointer moved to `pos` by the user's hand, on a mouse or a touchpad: with
    /// `focus_follows_mouse`, a window of an Área de Trabalho in Tiling it went into gets the
    /// keyboard focus, staying where it is in front of or behind the others. Never through
    /// [`pointer_motion`](Self::pointer_motion) alone, which also says again where a still
    /// pointer is once the windows changed under it.
    pub fn pointer_moved_by_user(&mut self, pos: Point<f64, Logical>, time: InputTime) {
        // locked, the pointer only goes over the lock screen
        if self.is_locked() {
            return self.pointer_motion(pos, time);
        }
        let pointer = self.seat.get_pointer().unwrap();
        // a window or a divide being dragged, a button held, a Painel's menu
        let free = !pointer.is_grabbed();
        let was = self.window_to_follow(pointer.current_location());
        self.pointer_motion(pos, time);
        if !free || !self.config.tiling.focus_follows_mouse {
            return;
        }
        // only into another window: one that opened or moved under the pointer is not gone into
        let Some(window) = self
            .window_to_follow(pointer.current_location())
            .filter(|now| Some(now) != was.as_ref())
        else {
            return;
        };
        let focus = self.keyboard().current_focus();
        let menu_open = |window: &WindowElement| {
            (window.wl_surface())
                .is_some_and(|surface| PopupManager::popups_for_surface(&surface).next().is_some())
        };
        // shortcut: an X11 app's menu is a window of its own, and whose it is is not known
        // here: with the focus on an X11 window, any such window (a menu, but also a tooltip or
        // a toast of another X11 app) keeps the focus where it is. Follow the X11 transient
        // chain if that ever stops the focus for someone.
        let x11_menu_open = |state: &Self, focused: &WindowElement| {
            focused.x11_surface().is_some() && state.space.elements().any(|w| w.is_override_redirect())
        };
        let stays = match &focus {
            // a Painel of the Koema Shell, such as the Menu Iniciar, or a menu of the bar
            Some(KeyboardFocusTarget::Surface(_)) => true,
            // its menu would be left open with the keyboard elsewhere
            Some(KeyboardFocusTarget::Window(focused)) => {
                *focused == window || menu_open(focused) || x11_menu_open(self, focused)
            }
            None => false,
        };
        if stays {
            return;
        }
        self.give_focus(Some(window), SERIAL_COUNTER.next_serial(), false);
    }

    /// Does `asked`, what the user asked for by a shortcut or a command of the socket, and, with
    /// `mouse_follows_focus`, takes the pointer to the middle of the window with the keyboard
    /// focus if the focus went to it or it changed place and the pointer is not in it. Never
    /// during a drag, with a menu open, with the keyboard in a Painel of the Koema Shell, nor in
    /// the window mode.
    pub(crate) fn followed_by_the_pointer<T>(&mut self, asked: impl FnOnce(&mut Self) -> T) -> T {
        // where the window is asked to be, which its app may not have drawn yet: its tile in a
        // layout, or else where it is with the size last asked of it
        let place = |state: &Self, window: &WindowElement| {
            if let Some(tile) = window.tile().filter(|_| window.is_tiled()) {
                return Some(tile);
            }
            let mut place = state.space.element_geometry(window)?;
            let asked = window
                .toplevel()
                .and_then(|toplevel| toplevel.with_pending_state(|state| state.size));
            if let Some(size) = asked.filter(|size| size.w > 0 && size.h > 0) {
                place.size = size;
            }
            Some(place)
        };
        let before = self.focused_window();
        let was = before
            .as_ref()
            .map(|window| (window.clone(), place(self, window)));
        let done = asked(self);
        // in the window mode the pointer is the host's, which says where it is at its next move:
        // taken elsewhere here, it would come back from there
        if !self.config.tiling.mouse_follows_focus || self.window_mode {
            return done;
        }
        let pointer = self.seat.get_pointer().unwrap();
        // a menu of the window that had the focus; an X11 one is a window of its own (see
        // `pointer_moved_by_user`)
        let menu_open = before.as_ref().is_some_and(|window| {
            let own = window.wl_surface();
            own.is_some_and(|surface| PopupManager::popups_for_surface(&surface).next().is_some())
                || (window.x11_surface().is_some() && self.space.elements().any(|w| w.is_override_redirect()))
        });
        let now = (self.focused_window()).map(|window| (window.clone(), place(self, &window)));
        let Some((_, Some(to))) = now.clone().filter(|now| Some(now) != was.as_ref()) else {
            return done;
        };
        if pointer.is_grabbed() || menu_open || to.to_f64().contains(pointer.current_location()) {
            return done;
        }
        let middle = to.loc + to.size.downscale(2);
        self.pointer_motion(middle.to_f64(), InputTime::now());
        done
    }

    /// The window under `pos` that `focus_follows_mouse` would focus: one of an Área de Trabalho
    /// in Tiling, not under the Barra de Tarefas or another layer surface.
    fn window_to_follow(&self, pos: Point<f64, Logical>) -> Option<WindowElement> {
        if self.front_layer_surface_under(pos).is_some() {
            return None;
        }
        let output = self.space.output_under(pos).next()?;
        let workspaces = self.workspaces.get(output)?;
        if workspaces.list[workspaces.visible].mode != WindowMode::Tiling {
            return None;
        }
        let (window, _) = self.space.element_under(pos)?;
        (!window.is_override_redirect()).then(|| window.clone())
    }

    /// The pointer moved by `delta`, as a mouse or touchpad reports it, kept on the monitors.
    pub fn pointer_motion_relative(&mut self, delta: Point<f64, Logical>, time: InputTime) {
        self.pointer_motion_by(delta, delta, time);
    }

    /// A pointer button went down or up. Pressing on a window focuses and raises it; with the
    /// window modifier held, left starts a move and right a resize, or on a window of a layout
    /// a drag of its divide, instead of reaching the app. Left on a frame's resize strip
    /// resizes from there.
    pub fn pointer_button(&mut self, button: u32, state: ButtonState, time: InputTime) {
        // a press raises a window
        self.redraw_queued = true;
        // choosing a screenshot's area, the buttons are the choice's alone
        if self.choosing_area() {
            let pointer = self.seat.get_pointer().unwrap();
            // over the capture bar (or a click that began there): the bar's
            if pointer.current_focus().is_some() {
                let serial = SERIAL_COUNTER.next_serial();
                pointer.button(
                    self,
                    &ButtonEvent {
                        button,
                        state,
                        serial,
                        time,
                    },
                );
                pointer.frame(self);
                return;
            }
            return self.choosing_button(button, state == ButtonState::Pressed);
        }
        self.buttons_down.retain(|&down| down != button);
        if state == ButtonState::Pressed {
            self.buttons_down.push(button);
        }
        let pointer = self.seat.get_pointer().unwrap();
        let serial = SERIAL_COUNTER.next_serial();

        if state == ButtonState::Pressed {
            // Super + drag or click is not a tap of Super
            self.super_tap = None;
        }
        let location = pointer.current_location();
        // a press on the Barra de Tarefas belongs to it, not to the window it covers
        // locked, a press is the lock screen's alone: no window is focused, moved or resized
        if state == ButtonState::Pressed
            && !pointer.is_grabbed()
            && !self.is_locked()
            && self.front_layer_surface_under(location).is_none()
        {
            let under = self.space.element_under(location).map(|(w, l)| (w.clone(), l));
            match under {
                // an X11 menu: the press only reaches the app
                Some((window, _)) if window.is_override_redirect() => {}
                Some((window, window_location)) => {
                    self.focus_window(Some(window.clone()), serial);
                    let start_data = GrabStartData {
                        focus: None,
                        button,
                        location,
                    };
                    if !self.login_mode
                        && crate::shortcuts::held(self.modifier(), &self.keyboard().modifier_state())
                    {
                        let inside = location - window_location.to_f64();
                        let size = window.geometry().size.to_f64();
                        match button {
                            BTN_LEFT => self.start_move(window, start_data, serial),
                            // as dragging the divide on the pointer's side; with none, the press
                            // is swallowed all the same
                            BTN_RIGHT if window.is_tiled() => {
                                let side = self.divide_beside(&window, location);
                                self.start_divide(window, side, start_data, serial);
                            }
                            BTN_RIGHT => {
                                // resize from the window corner nearest to the pointer
                                let mut edges = ResizeEdge::empty();
                                edges |= if inside.x < size.w / 2.0 {
                                    ResizeEdge::LEFT
                                } else {
                                    ResizeEdge::RIGHT
                                };
                                edges |= if inside.y < size.h / 2.0 {
                                    ResizeEdge::TOP
                                } else {
                                    ResizeEdge::BOTTOM
                                };
                                self.start_resize(window, edges, start_data, serial)
                            }
                            _ => {}
                        }
                    } else if button == BTN_LEFT {
                        match self.resize_strip_under(location) {
                            Some((window, edges)) => self.start_resize(window, edges, start_data, serial),
                            None => self.title_bar_pressed(location, time, serial),
                        }
                    }
                }
                // between two windows of a layout, the divide moves; the focus stays
                None => match self.divide_under(location).filter(|_| button == BTN_LEFT) {
                    Some((window, side)) => {
                        let start_data = GrabStartData {
                            focus: None,
                            button,
                            location,
                        };
                        self.start_divide(window, Some(side), start_data, serial);
                    }
                    None => self.focus_window(None, serial),
                },
            }
        }

        if state == ButtonState::Released && button == BTN_LEFT {
            self.title_bar_released(location);
        }

        // every grab here, a menu's or a move's, still hands the press to the app under it
        if state == ButtonState::Pressed {
            self.note_press(pointer.current_focus().and_then(|focus| focus.surface()), serial);
        }
        pointer.button(
            self,
            &ButtonEvent {
                button,
                state,
                serial,
                time,
            },
        );
        pointer.frame(self);
        // a drag from a resize strip that ended away from it loses its shape
        self.refresh_resize_shape();
    }

    /// A scroll frame, delivered to the window under the pointer; over a Pilha's tab bar it goes
    /// round the Pilha.
    pub fn pointer_axis(&mut self, frame: AxisFrame) {
        if self.choosing_area() && self.seat.get_pointer().unwrap().current_focus().is_none() {
            return;
        }
        if !self.is_locked() && self.tab_bar_scrolled(&frame) {
            return;
        }
        let pointer = self.seat.get_pointer().unwrap();
        pointer.axis(self, frame);
        pointer.frame(self);
    }

    /// Remembers `serial` as the last press of all, and the last delivered to the client of
    /// `surface`.
    fn note_press(&mut self, surface: Option<WlSurface>, serial: Serial) {
        self.last_press = Some(serial);
        let client = surface.and_then(|surface| surface.client());
        if let Some(data) = client.as_ref().and_then(|c| c.get_data::<ClientState>()) {
            *data.last_press.lock().unwrap() = Some(serial);
        }
    }
}
