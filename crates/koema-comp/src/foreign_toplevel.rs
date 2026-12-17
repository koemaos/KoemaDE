//! `wlr-foreign-toplevel-management`, server side: the windows the user has, with their states,
//! to any client that asks, such as a Barra de Tarefas, which also activates, closes, minimises
//! and maximises them through it.
//!
//! Nothing hooks the places where a window changes: once per loop, before the replies go out,
//! [`State::refresh_foreign_toplevels`] compares every window with what the clients were last
//! told and sends the difference, as niri does.

use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use smithay::{
    desktop::layer_map_for_output,
    output::Output,
    reexports::{
        wayland_protocols_wlr::foreign_toplevel::v1::server::{
            zwlr_foreign_toplevel_handle_v1::{self, ZwlrForeignToplevelHandleV1},
            zwlr_foreign_toplevel_manager_v1::{self, ZwlrForeignToplevelManagerV1},
        },
        wayland_server::{
            Client, DataInit, DisplayHandle, New, Resource,
            backend::{ClientId, GlobalId},
            protocol::{wl_output::WlOutput, wl_surface::WlSurface},
        },
    },
    utils::{Logical, Rectangle},
    wayland::{Dispatch2, GlobalDispatch2},
};

use crate::{State, window::WindowElement};

/// The bound window lists and the windows they were told of.
#[derive(Default)]
pub struct ForeignToplevels {
    managers: Vec<ZwlrForeignToplevelManagerV1>,
    /// in the order they were first seen, which is the order they opened
    toplevels: Vec<Toplevel>,
}

struct Toplevel {
    window: WindowElement,
    /// what the handles were last told
    sent: Snapshot,
    /// one per bound list, with the `wl_output`s it was told the window entered
    handles: Vec<(ZwlrForeignToplevelHandleV1, Vec<WlOutput>)>,
    /// where a list shows it, relative to one of its surfaces: the last `set_rectangle`
    rectangle: Option<(WlSurface, Rectangle<i32, Logical>)>,
}

/// What a list shows of a window.
#[derive(Clone, PartialEq)]
struct Snapshot {
    title: String,
    app_id: String,
    states: Vec<zwlr_foreign_toplevel_handle_v1::State>,
    /// the monitor it belongs to; none while no monitor is connected
    output: Option<Output>,
}

impl ForeignToplevels {
    /// The open window `handle` stands for.
    pub(crate) fn window_of(&self, handle: &ZwlrForeignToplevelHandleV1) -> Option<WindowElement> {
        self.toplevels
            .iter()
            .find(|t| t.handles.iter().any(|(h, _)| h == handle))
            .map(|t| t.window.clone())
    }

    /// Every handle given out, of any client, with the open window it stands for.
    pub(crate) fn handles(&self) -> impl Iterator<Item = (&WindowElement, &ZwlrForeignToplevelHandleV1)> {
        let toplevels = self.toplevels.iter();
        toplevels.flat_map(|t| t.handles.iter().map(move |(handle, _)| (&t.window, handle)))
    }
}

impl Toplevel {
    /// Announces the window to `manager`'s client with everything about it.
    fn announce(&mut self, manager: &ZwlrForeignToplevelManagerV1, dh: &DisplayHandle) {
        // the client may be gone already
        let Some(client) = manager.client() else {
            return;
        };
        let Ok(handle) =
            client.create_resource::<ZwlrForeignToplevelHandleV1, _, State>(dh, manager.version(), Handle)
        else {
            return;
        };
        manager.toplevel(&handle);
        let mut entered = Vec::new();
        send(&handle, &mut entered, None, &self.sent);
        self.handles.push((handle, entered));
    }
}

/// Sends `handle` what differs from `old` in `new` (everything without `old`), and `done` if
/// anything did. The monitor is checked against the `wl_output`s the client has bound now, so
/// one bound after the window was announced is told too.
fn send(
    handle: &ZwlrForeignToplevelHandleV1,
    entered: &mut Vec<WlOutput>,
    old: Option<&Snapshot>,
    new: &Snapshot,
) {
    let mut changed = old.is_none();
    if old.is_none_or(|old| old.title != new.title) {
        handle.title(new.title.clone());
        changed = true;
    }
    if old.is_none_or(|old| old.app_id != new.app_id) {
        handle.app_id(new.app_id.clone());
        changed = true;
    }
    if old.is_none_or(|old| old.states != new.states) {
        let states = new.states.iter().filter(|state| {
            // tela cheia came in version 2
            **state != zwlr_foreign_toplevel_handle_v1::State::Fullscreen || handle.version() >= 2
        });
        handle.state(states.flat_map(|state| (*state as u32).to_ne_bytes()).collect());
        changed = true;
    }
    // only the client's own wl_outputs may be sent to it
    let wanted: Vec<WlOutput> = match (&new.output, handle.client()) {
        (Some(output), Some(client)) => output.client_outputs(&client).collect(),
        _ => Vec::new(),
    };
    changed |= tell_outputs(
        entered,
        wanted,
        |output| handle.output_enter(output),
        |output| handle.output_leave(output),
    );
    if changed {
        handle.done();
    }
}

impl State {
    /// Where the button of `window`, on screen, is on its monitor's Barra de Tarefas, in the
    /// space: the rectangle a window list last set for it, when it is on a layer surface of
    /// that monitor. A minimised window minimises toward it and comes back from it.
    pub fn minimize_target(&self, window: &WindowElement) -> Option<Rectangle<i32, Logical>> {
        let toplevel = self
            .foreign_toplevels
            .toplevels
            .iter()
            .find(|t| t.window == *window);
        let (surface, rectangle) = toplevel?.rectangle.as_ref()?;
        let (output, layer) = self.layer_for(surface)?;
        if self.output_of(&self.root_of(window))? != output {
            return None;
        }
        let origin = self.space.output_geometry(&output)?.loc
            + layer_map_for_output(&output).layer_geometry(&layer)?.loc;
        Some(Rectangle::new(origin + rectangle.loc, rectangle.size))
    }

    /// Tells the bound window lists what changed since the last time: windows that opened or
    /// closed, titles, app ids, states and monitors.
    pub(crate) fn refresh_foreign_toplevels(&mut self) {
        let focused = self.active_window();
        let mut windows: Vec<(WindowElement, Snapshot)> = self
            .listed_windows()
            .into_iter()
            .map(|(window, output)| {
                use zwlr_foreign_toplevel_handle_v1::State as S;
                let states = [
                    (window.is_maximized(), S::Maximized),
                    (self.is_minimized(&window), S::Minimized),
                    // the keyboard focus, so at most one window is active
                    (focused.as_ref() == Some(&window), S::Activated),
                    (window.is_fullscreen(), S::Fullscreen),
                ];
                let snapshot = Snapshot {
                    title: window.title(),
                    app_id: window.class(),
                    states: states.into_iter().filter(|(on, _)| *on).map(|(_, s)| s).collect(),
                    output,
                };
                (window, snapshot)
            })
            .collect();
        // the active one last, so lists see the window it replaces deactivated first
        windows.sort_by_key(|(window, _)| focused.as_ref() == Some(window));

        let dh = self.display_handle.clone();
        let lists = &mut self.foreign_toplevels;
        lists.toplevels.retain(|toplevel| {
            let open = windows.iter().any(|(window, _)| *window == toplevel.window);
            if !open {
                for (handle, _) in &toplevel.handles {
                    handle.closed();
                }
            }
            open
        });
        for toplevel in &mut lists.toplevels {
            if toplevel.rectangle.as_ref().is_some_and(|(s, _)| !s.is_alive()) {
                toplevel.rectangle = None;
            }
        }
        for (window, snapshot) in windows {
            match lists.toplevels.iter_mut().find(|t| t.window == window) {
                Some(toplevel) => {
                    for (handle, entered) in &mut toplevel.handles {
                        send(handle, entered, Some(&toplevel.sent), &snapshot);
                    }
                    toplevel.sent = snapshot;
                }
                None => {
                    let mut toplevel = Toplevel {
                        window,
                        sent: snapshot,
                        handles: Vec::new(),
                        rectangle: None,
                    };
                    for manager in &lists.managers {
                        toplevel.announce(manager, &dh);
                    }
                    lists.toplevels.push(toplevel);
                }
            }
        }
    }
}

/// The `zwlr_foreign_toplevel_manager_v1` global, the Koema Shell's only unless
/// Koema Comp was started with `--lists-for-all-apps`.
pub struct ManagerGlobal(Arc<AtomicBool>);

pub fn create_global(dh: &DisplayHandle, for_all_apps: Arc<AtomicBool>) -> GlobalId {
    dh.create_global::<State, ZwlrForeignToplevelManagerV1, _>(3, ManagerGlobal(for_all_apps))
}

impl GlobalDispatch2<ZwlrForeignToplevelManagerV1, State> for ManagerGlobal {
    fn bind(
        &self,
        state: &mut State,
        dh: &DisplayHandle,
        _client: &Client,
        resource: New<ZwlrForeignToplevelManagerV1>,
        data_init: &mut DataInit<'_, State>,
    ) {
        let manager = data_init.init(resource, Manager);
        // windows opened since the last refresh are announced by the next one
        for toplevel in &mut state.foreign_toplevels.toplevels {
            toplevel.announce(&manager, dh);
        }
        state.foreign_toplevels.managers.push(manager);
    }

    /// Any app holding it could raise and focus its own window past the activation rules, close
    /// or minimise other apps' windows and switch Áreas de Trabalho.
    fn can_view(&self, client: &Client) -> bool {
        self.0.load(Ordering::Relaxed) || crate::koema_shell::is_koema_shell(client)
    }
}

pub struct Manager;

impl Dispatch2<ZwlrForeignToplevelManagerV1, State> for Manager {
    fn request(
        &self,
        state: &mut State,
        _client: &Client,
        manager: &ZwlrForeignToplevelManagerV1,
        request: zwlr_foreign_toplevel_manager_v1::Request,
        _dh: &DisplayHandle,
        _data_init: &mut DataInit<'_, State>,
    ) {
        if let zwlr_foreign_toplevel_manager_v1::Request::Stop = request {
            state.foreign_toplevels.managers.retain(|m| m != manager);
            manager.finished();
        }
    }

    fn destroyed(&self, state: &mut State, _client: ClientId, manager: &ZwlrForeignToplevelManagerV1) {
        state.foreign_toplevels.managers.retain(|m| m != manager);
    }
}

pub struct Handle;

impl Dispatch2<ZwlrForeignToplevelHandleV1, State> for Handle {
    fn request(
        &self,
        state: &mut State,
        _client: &Client,
        handle: &ZwlrForeignToplevelHandleV1,
        request: zwlr_foreign_toplevel_handle_v1::Request,
        _dh: &DisplayHandle,
        _data_init: &mut DataInit<'_, State>,
    ) {
        use zwlr_foreign_toplevel_handle_v1::Request;
        // a closed window's handle is inert
        let Some(window) = state.foreign_toplevels.window_of(handle) else {
            return;
        };
        // shortcut: maximising acts only on a window on screen, not on one on a hidden Área
        // de Trabalho or minimised; upgrade if a Barra de Tarefas offers it there
        let on_screen = state.space.elements().any(|w| *w == window);
        match request {
            Request::Activate { .. } => state.activate_window(&window),
            Request::Close => window.close(),
            Request::SetMinimized => state.minimize_window(&window),
            Request::UnsetMinimized => state.unminimize_window(&window),
            Request::SetMaximized if on_screen => state.set_maximized(&window, true),
            Request::UnsetMaximized if on_screen => state.set_maximized(&window, false),
            Request::SetRectangle {
                surface,
                x,
                y,
                width,
                height,
            } => {
                if width < 0 || height < 0 {
                    handle.post_error(
                        zwlr_foreign_toplevel_handle_v1::Error::InvalidRectangle,
                        "a negative width or height",
                    );
                    return;
                }
                let toplevels = &mut state.foreign_toplevels.toplevels;
                if let Some(toplevel) = toplevels.iter_mut().find(|t| t.window == window) {
                    let rectangle = Rectangle::new((x, y).into(), (width, height).into());
                    toplevel.rectangle = (!rectangle.is_empty()).then_some((surface, rectangle));
                }
            }
            // Tela cheia is not asked of a list; an app asks for it itself
            _ => {}
        }
    }

    fn destroyed(&self, state: &mut State, _client: ClientId, handle: &ZwlrForeignToplevelHandleV1) {
        for toplevel in &mut state.foreign_toplevels.toplevels {
            toplevel.handles.retain(|(h, _)| h != handle);
        }
    }
}

/// Tells an object of a list the `wl_outputs` it is on now, `wanted`, against those it was told,
/// `entered`, which it keeps up to date: `leave` for each one it left that still exists, `enter`
/// for each new one. Whether it told anything.
pub(crate) fn tell_outputs(
    entered: &mut Vec<WlOutput>,
    wanted: Vec<WlOutput>,
    enter: impl Fn(&WlOutput),
    leave: impl Fn(&WlOutput),
) -> bool {
    let mut changed = false;
    entered.retain(|output| {
        let stays = wanted.contains(output);
        if !stays && output.is_alive() {
            leave(output);
            changed = true;
        }
        stays
    });
    for output in wanted {
        if !entered.contains(&output) {
            enter(&output);
            entered.push(output);
            changed = true;
        }
    }
    changed
}
