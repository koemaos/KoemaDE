// Portions derived from Smithay's anvil example (MIT, Copyright (c) 2017 Victor Berger and Victoria Brekenfeld); see LICENSES/MIT-smithay.txt

//! A window as Koema Comp's space holds it, a Wayland or an X11 one: the app's window plus, when
//! Koema Comp draws it, the frame around it. The window's position and size count the frame; the
//! size asked of the app is its content's.

use std::{
    borrow::Cow,
    cell::Cell,
    ops::Deref,
    sync::atomic::{AtomicU64, Ordering},
};

use smithay::{
    backend::input::{InputTime, KeyState},
    desktop::{Window, WindowSurface, WindowSurfaceType, space::SpaceElement},
    input::{
        Seat,
        keyboard::{KeyboardTarget, KeysymHandle, ModifiersState},
    },
    output::Output,
    reexports::{
        wayland_protocols::xdg::{
            decoration::zv1::server::zxdg_toplevel_decoration_v1::Mode as DecorationMode,
            shell::server::xdg_toplevel,
        },
        wayland_server::{Resource, protocol::wl_surface::WlSurface},
    },
    utils::{IsAlive, Logical, Point, Rectangle, Serial, Size},
    wayland::{
        compositor::with_states,
        seat::WaylandFocus,
        shell::xdg::{SurfaceCachedState, XdgToplevelSurfaceData, dialog::ToplevelDialogHint},
    },
    xwayland::xwm::WmWindowType,
};

use crate::{
    State,
    frame::{self, RESIZE_STRIP, SHADOW_SIZE, TITLE_BAR_HEIGHT},
};

/// What [`WindowElement::asks_attention`] reads, kept with the window.
struct Attention(Cell<bool>);

/// Derefs to the app's [`Window`], whose own `geometry` is the content's.
#[derive(Debug, Clone, PartialEq)]
pub struct WindowElement(pub Window);

impl Deref for WindowElement {
    type Target = Window;

    fn deref(&self) -> &Window {
        &self.0
    }
}

impl WindowElement {
    /// Which window it is in the socket's queries and commands: a number no other window gets
    /// while Koema Comp runs, given when first asked for.
    pub fn number(&self) -> u64 {
        struct Number(u64);
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let new = || Number(NEXT.fetch_add(1, Ordering::Relaxed));
        self.user_data().get_or_insert(new).0
    }

    /// Whether the window's app asked for the user's attention (it had no focus and asked to be
    /// activated, or an X11 window set its urgency hint) and the window has not got the focus
    /// since.
    pub fn asks_attention(&self) -> bool {
        self.user_data().get::<Attention>().is_some_and(|a| a.0.get())
    }

    /// Marks the window as asking for the user's attention, or as no longer asking.
    pub fn set_asks_attention(&self, asks: bool) {
        if asks || self.asks_attention() {
            self.user_data()
                .get_or_insert(|| Attention(Cell::new(false)))
                .0
                .set(asks);
        }
    }

    /// Koema Comp draws this window's frame: the app accepted it and has acked that, so the
    /// frame and the content size change together; a common X11 window gets it unless it
    /// asked for none. A fullscreen window has none.
    pub fn has_frame(&self) -> bool {
        if let Some(surface) = self.x11_surface() {
            // only windows of the kinds people move around: not menus, splash screens, docks
            let common = matches!(
                self.window_type(),
                None | Some(
                    WmWindowType::Normal
                        | WmWindowType::Dialog
                        | WmWindowType::Utility
                        | WmWindowType::Toolbar
                )
            );
            return common
                && !self.asks_for_no_frame()
                && !self.is_override_redirect()
                && !surface.is_fullscreen();
        }
        self.toplevel().is_some_and(|toplevel| {
            toplevel.with_committed_state(|state| {
                state.is_some_and(|s| {
                    s.decoration_mode == Some(DecorationMode::ServerSide)
                        && !s.states.contains(xdg_toplevel::State::Fullscreen)
                })
            })
        })
    }

    /// The title bar's, or a Pilha's tab bar's, which a window without a frame has too.
    pub fn title_bar_height(&self) -> i32 {
        if self.has_frame() || self.has_tab_bar() {
            TITLE_BAR_HEIGHT
        } else {
            0
        }
    }

    /// The content plus the title bar above it, relative to where the app's surface is drawn.
    pub fn geometry(&self) -> Rectangle<i32, Logical> {
        let mut geometry = self.0.geometry();
        let bar = self.title_bar_height();
        geometry.loc.y -= bar;
        geometry.size.h += bar;
        geometry
    }

    /// [`geometry`](Self::geometry) grown by the strip around it that resizes the window; a
    /// window without a frame or maximised has none.
    fn with_resize_strip(&self) -> Rectangle<i32, Logical> {
        self.grown_unless_maximized(RESIZE_STRIP)
    }

    /// [`geometry`](Self::geometry) grown by `by` on each side when the window has a frame and
    /// is neither maximised nor in a layout.
    fn grown_unless_maximized(&self, by: i32) -> Rectangle<i32, Logical> {
        let by = if self.has_frame() && !self.is_maximized() && !self.drawn_tiled() {
            by
        } else {
            0
        };
        let geometry = self.geometry();
        Rectangle::new(
            geometry.loc - Point::from((by, by)),
            geometry.size + Size::from((2 * by, 2 * by)),
        )
    }

    /// Everything drawn for the window: its surfaces, the resize strip and the shadow, or its
    /// border in a layout or, without a frame, floating in an Área de Trabalho in Tiling.
    pub fn bbox(&self) -> Rectangle<i32, Logical> {
        let outside = self.drawn_tiled() || !self.has_frame();
        let border = match outside && !self.is_maximized() && !self.is_fullscreen() {
            true => self.tile_border(),
            false => 0,
        };
        let mut geometry = self.geometry();
        // a Pilha's tab bar may be wider than its window
        let bar = frame::bar_place(self);
        geometry = geometry.merge(Rectangle::new(geometry.loc + bar.loc, bar.size));
        let bordered = Rectangle::new(
            geometry.loc - Point::from((border, border)),
            geometry.size + Size::from((2 * border, 2 * border)),
        );
        SpaceElement::bbox(&self.0)
            .merge(self.grown_unless_maximized(RESIZE_STRIP.max(SHADOW_SIZE)))
            .merge(bordered)
    }

    /// The title the app gave its window.
    pub fn title(&self) -> String {
        if let Some(surface) = self.x11_surface() {
            return surface.title();
        }
        self.toplevel()
            .and_then(|toplevel| {
                with_states(toplevel.wl_surface(), |states| {
                    states
                        .data_map
                        .get::<XdgToplevelSurfaceData>()?
                        .lock()
                        .unwrap()
                        .title
                        .clone()
                })
            })
            .unwrap_or_default()
    }

    /// What app the window is from: the X11 window class, or the Wayland app id.
    pub fn class(&self) -> String {
        match self.underlying_surface() {
            WindowSurface::Wayland(toplevel) => with_states(toplevel.wl_surface(), |states| {
                states
                    .data_map
                    .get::<XdgToplevelSurfaceData>()
                    .and_then(|data| data.lock().unwrap().app_id.clone())
            })
            .unwrap_or_default(),
            WindowSurface::X11(surface) => surface.class(),
        }
    }

    /// An X11 menu, list or tooltip, which XWayland shows without asking Koema Comp: it never
    /// gets the keyboard focus.
    pub fn is_override_redirect(&self) -> bool {
        self.x11_surface().is_some_and(|s| s.is_override_redirect())
    }

    /// The type an X11 app gave its window (dialog, menu, tooltip…); `None` for Wayland.
    pub fn window_type(&self) -> Option<WmWindowType> {
        self.x11_surface()?.window_type()
    }

    /// The X11 app asked for no window manager frame. A Wayland app negotiates its frame
    /// instead (see [`has_frame`](Self::has_frame)).
    pub fn asks_for_no_frame(&self) -> bool {
        // Smithay's `is_decorated` is true when the app draws its own decorations or none
        self.x11_surface().is_some_and(|s| s.is_decorated())
    }

    pub fn is_maximized(&self) -> bool {
        match self.x11_surface() {
            Some(surface) => surface.is_maximized(),
            None => self.has_state(xdg_toplevel::State::Maximized),
        }
    }

    pub fn is_fullscreen(&self) -> bool {
        match self.x11_surface() {
            Some(surface) => surface.is_fullscreen(),
            None => self.has_state(xdg_toplevel::State::Fullscreen),
        }
    }

    pub fn is_activated(&self) -> bool {
        match self.x11_surface() {
            Some(surface) => surface.is_activated(),
            None => self.has_state(xdg_toplevel::State::Activated),
        }
    }

    /// Drawn as a window of a layout, with no shadow nor resize strip: a Wayland one once the
    /// app drew itself told so, as with [`has_frame`](Self::has_frame), so the frame does not
    /// change before the content while a layout change waits for it.
    pub fn drawn_tiled(&self) -> bool {
        match self.toplevel() {
            Some(toplevel) => toplevel.with_committed_state(|state| {
                state.is_some_and(|s| s.states.contains(xdg_toplevel::State::TiledLeft))
            }),
            None => self.is_tiled(),
        }
    }

    fn has_state(&self, state: xdg_toplevel::State) -> bool {
        self.toplevel()
            .is_some_and(|toplevel| toplevel.with_pending_state(|s| s.states.contains(state)))
    }

    /// Tells an X11 app where its window is, with the frame's top left corner at `location` in
    /// the space, and its content's `size`; it places its menus from that. Nothing for Wayland.
    pub(crate) fn configure_x11(&self, location: Point<i32, Logical>, size: Size<i32, Logical>) {
        if let Some(surface) = self.x11_surface() {
            // where the space draws the app's surface
            let _ = surface.configure(Rectangle::new(location - self.geometry().loc, size));
        }
    }

    /// Asks the app for a content `size`, with the frame's top left corner at `location`: an
    /// X11 app takes it at once, a Wayland app answers with a commit. `None` lets a Wayland app
    /// pick its own and leaves an X11 one as it is. Returns the serial of the configure sent to
    /// a Wayland app, if one was.
    pub(crate) fn request_size(
        &self,
        location: Point<i32, Logical>,
        size: Option<Size<i32, Logical>>,
    ) -> Option<Serial> {
        match self.underlying_surface() {
            WindowSurface::Wayland(toplevel) => {
                toplevel.with_pending_state(|state| state.size = size);
                // before its first commit a window must not get a configure
                toplevel
                    .is_initial_configure_sent()
                    .then(|| toplevel.send_pending_configure())
                    .flatten()
            }
            WindowSurface::X11(_) => {
                if let Some(size) = size {
                    self.configure_x11(location, size);
                }
                None
            }
        }
    }

    /// Asks the app to fill `area` of the space, its frame included, as a maximised or
    /// fullscreen window does; a fullscreen Wayland app is told `output` too, through its own
    /// wl_output. Returns the serial of the configure sent to a Wayland app, if one was.
    pub(crate) fn request_area(&self, area: Rectangle<i32, Logical>, output: &Output) -> Option<Serial> {
        let Some(toplevel) = self.toplevel() else {
            self.configure_x11(area.loc, area.size - (0, self.title_bar_height()).into());
            return None;
        };
        if self.is_fullscreen() {
            let wl_output = toplevel
                .wl_surface()
                .client()
                .and_then(|client| output.client_outputs(&client).next());
            toplevel.with_pending_state(|state| state.fullscreen_output = wl_output);
        }
        // the content goes below the title bar the app is about to be told it gets
        let bar = frame::pending_title_bar_height(toplevel);
        self.request_size(area.loc, Some(area.size - (0, bar).into()))
    }

    /// Asks the app to fill `tile` of a layout, its frame included, as near as the smallest and
    /// largest size it accepts let it; the smallest wins. With `tab_bar`, a Pilha's tab bar
    /// takes the top of `tile`, frame or not. Returns the serial of the configure sent to a
    /// Wayland app, if one was.
    pub(crate) fn request_tile(&self, tile: Rectangle<i32, Logical>, tab_bar: bool) -> Option<Serial> {
        let bar = match self.toplevel() {
            _ if tab_bar => TITLE_BAR_HEIGHT,
            Some(toplevel) => frame::pending_title_bar_height(toplevel),
            None if self.has_frame() => TITLE_BAR_HEIGHT,
            None => 0,
        };
        let (min, max) = self.size_limits();
        // 0 is no limit
        let fit = |wanted: i32, min: i32, max: i32| match max {
            0 => wanted.max(min),
            max => wanted.min(max).max(min),
        };
        let size = tile.size - (0, bar).into();
        // 0 is the app's own choice to Wayland, and X11 refuses it
        let size = Size::from((fit(size.w, min.w, max.w).max(1), fit(size.h, min.h, max.h).max(1)));
        self.request_size(tile.loc, Some(size))
    }

    /// Marks the window maximised or not, for the app to hear with its next configure.
    pub(crate) fn set_maximized_state(&self, maximized: bool) {
        match self.underlying_surface() {
            WindowSurface::Wayland(toplevel) => toplevel.with_pending_state(|state| {
                if maximized {
                    state.states.set(xdg_toplevel::State::Maximized);
                } else {
                    state.states.unset(xdg_toplevel::State::Maximized);
                }
            }),
            WindowSurface::X11(surface) => {
                let _ = surface.set_maximized(maximized);
            }
        }
    }

    /// Marks the window as held on its four sides by a layout, within `bounds`, or free again,
    /// for a Wayland app to hear with its next configure: tiled, it draws the exact size asked,
    /// where a terminal would otherwise round it to whole cells.
    pub(crate) fn set_tiled_state(&self, bounds: Option<Size<i32, Logical>>) {
        use xdg_toplevel::State::{TiledBottom, TiledLeft, TiledRight, TiledTop};
        let Some(toplevel) = self.toplevel() else {
            return;
        };
        toplevel.with_pending_state(|state| {
            for side in [TiledLeft, TiledRight, TiledTop, TiledBottom] {
                if bounds.is_some() {
                    state.states.set(side);
                } else {
                    state.states.unset(side);
                }
            }
            state.bounds = bounds;
        });
    }

    /// Marks the window in tela cheia or not, for the app to hear with its next configure.
    pub(crate) fn set_fullscreen_state(&self, fullscreen: bool) {
        match self.underlying_surface() {
            WindowSurface::Wayland(toplevel) => toplevel.with_pending_state(|state| {
                if fullscreen {
                    state.states.set(xdg_toplevel::State::Fullscreen);
                } else {
                    state.states.unset(xdg_toplevel::State::Fullscreen);
                    state.fullscreen_output = None;
                }
            }),
            WindowSurface::X11(surface) => {
                let _ = surface.set_fullscreen(fullscreen);
            }
        }
    }

    /// The smallest and largest content size the app accepts; 0 means no limit.
    pub(crate) fn size_limits(&self) -> (Size<i32, Logical>, Size<i32, Logical>) {
        match self.underlying_surface() {
            WindowSurface::Wayland(toplevel) => with_states(toplevel.wl_surface(), |states| {
                let mut guard = states.cached_state.get::<SurfaceCachedState>();
                let data = guard.current();
                (data.min_size, data.max_size)
            }),
            WindowSurface::X11(surface) => (
                surface.min_size().unwrap_or_default(),
                surface.max_size().unwrap_or_default(),
            ),
        }
    }

    /// `parent` is this window's parent: its Wayland parent, or the X11 window it is
    /// transient for.
    pub(crate) fn is_child_of(&self, parent: &WindowElement) -> bool {
        match self.underlying_surface() {
            WindowSurface::Wayland(toplevel) => toplevel
                .parent()
                .is_some_and(|surface| parent.wl_surface().as_deref() == Some(&surface)),
            WindowSurface::X11(surface) => surface
                .is_transient_for()
                .is_some_and(|id| parent.x11_surface().is_some_and(|s| s.window_id() == id)),
        }
    }

    /// A Wayland child that told, through `xdg_dialog_v1`, that it is modal. (An X11 modal is
    /// left out: its transient-for may name a window of any program.)
    pub(crate) fn is_modal_child(&self) -> bool {
        match self.underlying_surface() {
            WindowSurface::Wayland(toplevel) => {
                toplevel.parent().is_some()
                    && with_states(toplevel.wl_surface(), |states| {
                        states
                            .data_map
                            .get::<XdgToplevelSurfaceData>()
                            .is_some_and(|data| data.lock().unwrap().dialog_hint == ToplevelDialogHint::Modal)
                    })
            }
            WindowSurface::X11(_) => false,
        }
    }

    /// Opens floating, out of a layout: it has a parent, or a fixed size, or it is an X11
    /// modal or of a kind made to float (dialog, utility, toolbar, splash screen).
    pub(crate) fn floats_alone(&self) -> bool {
        let (min, max) = self.size_limits();
        // no limits is 0x0 for both
        let fixed = min.w > 0 && min.h > 0 && min == max;
        fixed
            || match self.underlying_surface() {
                WindowSurface::Wayland(toplevel) => toplevel.parent().is_some(),
                WindowSurface::X11(surface) => {
                    surface.is_transient_for().is_some()
                        || surface.is_modal()
                        || matches!(
                            surface.window_type(),
                            Some(
                                WmWindowType::Dialog
                                    | WmWindowType::Utility
                                    | WmWindowType::Toolbar
                                    | WmWindowType::Splash
                            )
                        )
                }
            }
    }

    /// Asks the app to close the window. An X11 app that does not take the request has its
    /// window destroyed.
    pub fn close(&self) {
        match self.underlying_surface() {
            WindowSurface::Wayland(toplevel) => toplevel.send_close(),
            WindowSurface::X11(surface) => {
                let _ = surface.close();
            }
        }
    }
}

/// The keyboard goes to the app's surface; an X11 window also gets the X11 input focus.
impl KeyboardTarget<State> for WindowElement {
    fn enter(&self, seat: &Seat<State>, data: &mut State, keys: Vec<KeysymHandle<'_>>, serial: Serial) {
        match self.underlying_surface() {
            WindowSurface::Wayland(t) => KeyboardTarget::enter(t.wl_surface(), seat, data, keys, serial),
            WindowSurface::X11(s) => KeyboardTarget::enter(s, seat, data, keys, serial),
        }
    }

    fn leave(&self, seat: &Seat<State>, data: &mut State, serial: Serial) {
        match self.underlying_surface() {
            WindowSurface::Wayland(t) => KeyboardTarget::leave(t.wl_surface(), seat, data, serial),
            WindowSurface::X11(s) => KeyboardTarget::leave(s, seat, data, serial),
        }
    }

    fn key(
        &self,
        seat: &Seat<State>,
        data: &mut State,
        key: KeysymHandle<'_>,
        state: KeyState,
        serial: Serial,
        time: InputTime,
    ) {
        match self.underlying_surface() {
            WindowSurface::Wayland(t) => {
                KeyboardTarget::key(t.wl_surface(), seat, data, key, state, serial, time)
            }
            WindowSurface::X11(s) => KeyboardTarget::key(s, seat, data, key, state, serial, time),
        }
    }

    fn modifiers(&self, seat: &Seat<State>, data: &mut State, modifiers: ModifiersState, serial: Serial) {
        match self.underlying_surface() {
            WindowSurface::Wayland(t) => {
                KeyboardTarget::modifiers(t.wl_surface(), seat, data, modifiers, serial)
            }
            WindowSurface::X11(s) => KeyboardTarget::modifiers(s, seat, data, modifiers, serial),
        }
    }
}

impl IsAlive for WindowElement {
    fn alive(&self) -> bool {
        self.0.alive()
    }
}

impl WaylandFocus for WindowElement {
    /// An X11 window has none until XWayland associates it.
    fn wl_surface(&self) -> Option<Cow<'_, WlSurface>> {
        self.0.wl_surface()
    }
}

impl SpaceElement for WindowElement {
    fn geometry(&self) -> Rectangle<i32, Logical> {
        WindowElement::geometry(self)
    }

    fn bbox(&self) -> Rectangle<i32, Logical> {
        WindowElement::bbox(self)
    }

    fn is_in_input_region(&self, point: &Point<f64, Logical>) -> bool {
        if self.behind_monocle() {
            return false;
        }
        // a Pilha's tab bar, also where it is wider than its window
        let bar = frame::bar_place(self);
        let geometry = self.geometry();
        if self.has_tab_bar()
            && Rectangle::new(geometry.loc + bar.loc, bar.size)
                .to_f64()
                .contains(*point)
        {
            return true;
        }
        // what is cut at the edge of its rectangle of a layout takes no clicks, but its popups
        if let Some(clip) = self.tile_clip()
            && !clip.to_f64().contains(*point - self.geometry().loc.to_f64())
        {
            return self.0.surface_under(*point, WindowSurfaceType::POPUP).is_some();
        }
        // in a layout, an app's own shadow around the window takes no clicks either: it would
        // cover the divide
        if self.drawn_tiled() && !self.geometry().to_f64().contains(*point) {
            return self.0.surface_under(*point, WindowSurfaceType::POPUP).is_some();
        }
        // the frame: the title bar and the resize strip, everything around the content
        let on_frame = self.with_resize_strip().to_f64().contains(*point)
            && !self.0.geometry().to_f64().contains(*point);
        on_frame || self.0.is_in_input_region(point)
    }

    fn z_index(&self) -> u8 {
        self.0.z_index()
    }

    fn set_activate(&self, activated: bool) {
        self.0.set_activate(activated);
    }

    fn output_enter(&self, output: &Output, overlap: Rectangle<i32, Logical>) {
        self.0.output_enter(output, overlap);
    }

    fn output_leave(&self, output: &Output) {
        self.0.output_leave(output);
    }

    fn refresh(&self) {
        self.0.refresh();
    }
}
