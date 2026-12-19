//! The frame Koema Comp draws around the windows that accept it: a title bar with the title on
//! the left and the minimise, maximise and close buttons on the right, rounded corners that cut the
//! app's content too, a 1 px border and a shadow. A Pilha's tab bar takes the title bar's place.

use std::{
    cell::{Cell, RefCell},
    ops::Range,
};

use gettextrs::gettext;
use koema_config::appearance::{Color, Frame};
use pangocairo::{cairo, pango};
use smithay::{
    backend::{
        allocator::Fourcc,
        input::InputTime,
        renderer::{
            Frame as _,
            element::{
                Element, Id, Kind, RenderElement, UnderlyingStorage,
                memory::{MemoryRenderBuffer, MemoryRenderBufferRenderElement},
                surface::{WaylandSurfaceRenderElement, render_elements_from_surface_tree},
                utils::{Relocate, RelocateRenderElement},
            },
            gles::{
                GlesError, GlesFrame, GlesPixelProgram, GlesRenderer, GlesTexProgram, Uniform, UniformName,
                UniformType, element::PixelShaderElement,
            },
            utils::{CommitCounter, DamageSet, OpaqueRegions},
        },
    },
    desktop::PopupManager,
    input::pointer::{AxisFrame, CursorIcon, GrabStartData},
    reexports::wayland_protocols::xdg::{
        decoration::zv1::server::zxdg_toplevel_decoration_v1::Mode as DecorationMode,
        shell::server::xdg_toplevel,
    },
    utils::{
        Buffer, Logical, Physical, Point, Rectangle, Scale, Serial, Size, Transform, user_data::UserDataMap,
    },
    wayland::{
        compositor::with_states,
        seat::WaylandFocus,
        shell::xdg::{ToplevelSurface, decoration::XdgDecorationHandler},
    },
};

use crate::{
    BTN_LEFT, State, blur, failed, grabs::ResizeEdge, handlers::xdg_shell::window_for, render::OutputElement,
    tiling::layout::Direction, window::WindowElement,
};

// The measures of the frame, in logical pixels. Its colours and the radius of its corners are
// the configuration's: `koema_config::appearance::Frame`, by claro ou escuro, with the radius
// and the shadow of `koema-comp.toml` (`State::frame`).

/// The height of the title bar, which sits above the app's content.
pub const TITLE_BAR_HEIGHT: i32 = 32;
/// The width of each button, as tall as the bar, at its right end.
pub const BUTTON_WIDTH: i32 = 46;
/// The space left of the title, and right of a tab's.
const TITLE_PADDING: i32 = 12;
/// The narrowest a tab of a Pilha's tab bar gets: those that do not fit are left out.
const MIN_TAB_WIDTH: i32 = 100;
/// Inter, with the system's sans-serif font when Inter is not installed.
const TITLE_FONT: &str = "Inter, sans-serif 10";
/// The side of the square the button icons are drawn in.
const ICON_SIZE: f64 = 10.0;
/// Two presses on a title closer than this make a double click.
// shortcut: fixed, the mouse options have no double click time; read it from
// `[mouse]` when an option for it is added
const DOUBLE_CLICK_MS: u32 = 400;
/// The width of the strip around the window, outside it, that resizes it.
pub const RESIZE_STRIP: i32 = 8;
/// How far from a corner, along the sides, the strip resizes from the corner.
const RESIZE_CORNER: i32 = 24;

/// How far the shadow fades out, outside the border.
pub(crate) const SHADOW_SIZE: i32 = 16;

/// The title bar height a window will have once the app acks its pending configure: the size
/// sent with that configure is the content's.
pub(crate) fn pending_title_bar_height(toplevel: &ToplevelSurface) -> i32 {
    if toplevel.with_pending_state(|state| {
        state.decoration_mode == Some(DecorationMode::ServerSide)
            && !state.states.contains(xdg_toplevel::State::Fullscreen)
    }) {
        TITLE_BAR_HEIGHT
    } else {
        0
    }
}

impl XdgDecorationHandler for State {
    fn new_decoration(&mut self, toplevel: ToplevelSurface) {
        self.set_decoration_mode(&toplevel, Some(DecorationMode::ServerSide));
    }

    /// An app that insists on drawing its own frame keeps it, but in a layout, where it gets
    /// Koema Comp's until it leaves.
    fn request_mode(&mut self, toplevel: ToplevelSurface, mode: DecorationMode) {
        asks_for_own_frame(&toplevel, mode == DecorationMode::ClientSide);
        let in_layout = window_for(&self.space, toplevel.wl_surface()).is_some_and(|w| w.is_tiled());
        let mode = if in_layout {
            DecorationMode::ServerSide
        } else {
            mode
        };
        self.set_decoration_mode(&toplevel, Some(mode));
    }

    fn unset_mode(&mut self, toplevel: ToplevelSurface) {
        asks_for_own_frame(&toplevel, false);
        self.set_decoration_mode(&toplevel, Some(DecorationMode::ServerSide));
    }

    fn decoration_destroyed(&mut self, toplevel: ToplevelSurface) {
        asks_for_own_frame(&toplevel, false);
        self.set_decoration_mode(&toplevel, None);
    }
}

/// The app asked to draw its own frame.
#[derive(Default)]
struct OwnFrame(Cell<bool>);

fn asks_for_own_frame(toplevel: &ToplevelSurface, own: bool) {
    with_states(toplevel.wl_surface(), |states| {
        states.data_map.insert_if_missing(OwnFrame::default);
        states.data_map.get::<OwnFrame>().unwrap().0.set(own);
    });
}

impl WindowElement {
    /// A Wayland window that draws its own frame gets Koema Comp's in a layout, and its own back
    /// out of it, for the app to hear with its next configure. One with no decoration object
    /// cannot be asked, and an X11 one is not: those keep their own frame, with a straight
    /// border in a layout.
    pub(crate) fn frame_in_layout(&self, in_layout: bool) {
        let Some(toplevel) = self.toplevel() else {
            return;
        };
        let own = with_states(toplevel.wl_surface(), |states| {
            states.data_map.get::<OwnFrame>().is_some_and(|own| own.0.get())
        });
        if own {
            let mode = if in_layout {
                DecorationMode::ServerSide
            } else {
                DecorationMode::ClientSide
            };
            toplevel.with_pending_state(|state| state.decoration_mode = Some(mode));
        }
    }
}

/// What the pointer is doing on the title bars.
#[derive(Debug, Default)]
pub struct TitleBarPointer {
    /// The part under the pointer.
    hovered: Option<(WindowElement, TitleBarPart)>,
    /// The button pressed and not yet released; it acts on release over it.
    pressed: Option<(WindowElement, TitleBarPart)>,
    /// The window and time (ms) of the last press on a title, for the double click.
    last_title_press: Option<(WindowElement, u32)>,
    /// The shape the resize strip under the pointer imposes.
    resize_shape: Option<CursorIcon>,
    /// The wheel's turn over a tab bar not yet a whole notch, in 120ths of one.
    wheel: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TitleBarPart {
    /// The title, or the part of a tab bar no tab takes.
    Title,
    /// The tab of the window at this index of a Pilha's tabs.
    Tab(usize),
    Minimize,
    Maximize,
    Close,
}

impl TitleBarPart {
    fn is_button(self) -> bool {
        matches!(self, Self::Minimize | Self::Maximize | Self::Close)
    }
}

/// How wide the title bar of a window `width` wide is: the window's width, or its piece's when
/// it is cut to a narrower one of a layout (`clip`), so its buttons stay in sight.
fn bar_width(width: i32, clip: Option<Rectangle<i32, Logical>>) -> i32 {
    clip.map_or(width, |clip| clip.size.w.min(width))
}

/// Where the title bar of `window` is, relative to its top left corner: across its top, as
/// wide as [`bar_width`]; a Pilha's tab bar across the top of its piece, whatever size the
/// window is in it, so it stays put from one window to the next.
pub(crate) fn bar_place(window: &WindowElement) -> Rectangle<i32, Logical> {
    match window.tab_bar_piece() {
        Some(piece) => Rectangle::new(piece.loc, (piece.size.w, TITLE_BAR_HEIGHT).into()),
        None => {
            let width = bar_width(window.geometry().size.w, window.tile_clip());
            Rectangle::from_size((width, TITLE_BAR_HEIGHT).into())
        }
    }
}

/// The tabs of a tab bar `width` wide with `count` of them, `shown` the shown one's index: how
/// wide each is, and which are in sight. They share the room left of the buttons alike, down
/// to [`MIN_TAB_WIDTH`]; those left out are the furthest from the first that keep the shown
/// one in sight.
fn tabs_in_sight(width: i32, count: usize, shown: usize) -> (i32, Range<usize>) {
    let room = (width - 3 * BUTTON_WIDTH).max(0);
    let fit = usize::try_from(room / MIN_TAB_WIDTH)
        .unwrap_or(0)
        .max(1)
        .min(count);
    let first = (shown + 1).saturating_sub(fit);
    (room / fit.max(1) as i32, first..first + fit)
}

/// The part of a title bar `width` wide at `point`, relative to the bar's top left corner; a
/// tab bar's has `tabs`, the count of its tabs and the shown one's index.
fn part_at(width: i32, tabs: Option<(usize, usize)>, point: Point<f64, Logical>) -> Option<TitleBarPart> {
    let bar = Rectangle::from_size((width, TITLE_BAR_HEIGHT).into()).to_f64();
    if !bar.contains(point) {
        return None;
    }
    let from_right = f64::from(width) - point.x;
    Some(if from_right <= f64::from(BUTTON_WIDTH) {
        TitleBarPart::Close
    } else if from_right <= f64::from(2 * BUTTON_WIDTH) {
        TitleBarPart::Maximize
    } else if from_right <= f64::from(3 * BUTTON_WIDTH) {
        TitleBarPart::Minimize
    } else if let Some((count, shown)) = tabs {
        let (tab_width, sight) = tabs_in_sight(width, count, shown);
        let index = sight.start + (point.x / f64::from(tab_width.max(1))) as usize;
        if sight.contains(&index) {
            TitleBarPart::Tab(index)
        } else {
            TitleBarPart::Title
        }
    } else {
        TitleBarPart::Title
    })
}

/// The edges a drag from `point` resizes a window of `size` from, `point` relative to the
/// window's top left corner; none inside the window. Near a corner it is the corner.
fn edges_at(size: Size<i32, Logical>, point: Point<f64, Logical>) -> ResizeEdge {
    let (w, h) = (f64::from(size.w), f64::from(size.h));
    let corner = f64::from(RESIZE_CORNER);
    let beside = point.x < 0.0 || point.x >= w;
    let above_or_below = point.y < 0.0 || point.y >= h;
    let mut edges = ResizeEdge::empty();
    if point.x < 0.0 || (above_or_below && point.x < corner) {
        edges |= ResizeEdge::LEFT;
    } else if point.x >= w || (above_or_below && point.x >= w - corner) {
        edges |= ResizeEdge::RIGHT;
    }
    if point.y < 0.0 || (beside && point.y < corner) {
        edges |= ResizeEdge::TOP;
    } else if point.y >= h || (beside && point.y >= h - corner) {
        edges |= ResizeEdge::BOTTOM;
    }
    edges
}

/// The pointer shape over the strip that resizes from `edges`.
fn resize_shape(edges: ResizeEdge) -> CursorIcon {
    match edges {
        ResizeEdge::TOP_LEFT => CursorIcon::NwResize,
        ResizeEdge::TOP_RIGHT => CursorIcon::NeResize,
        ResizeEdge::BOTTOM_LEFT => CursorIcon::SwResize,
        ResizeEdge::BOTTOM_RIGHT => CursorIcon::SeResize,
        ResizeEdge::TOP => CursorIcon::NResize,
        ResizeEdge::BOTTOM => CursorIcon::SResize,
        ResizeEdge::LEFT => CursorIcon::WResize,
        _ => CursorIcon::EResize,
    }
}

impl State {
    /// The window whose resize strip is under `pos` and the edges a drag from there resizes;
    /// `None` where a surface (a popup, the Barra de Tarefas) covers the strip.
    pub(crate) fn resize_strip_under(&self, pos: Point<f64, Logical>) -> Option<(WindowElement, ResizeEdge)> {
        if self.surface_under(pos).is_some() {
            return None;
        }
        let (window, _) = self.space.element_under(pos)?;
        let geometry = self.space.element_geometry(window)?;
        // nor does a Pilha's tab bar wider than its window
        let bar = bar_place(window);
        if Rectangle::new(geometry.loc + bar.loc, bar.size)
            .to_f64()
            .contains(pos)
        {
            return None;
        }
        let edges = edges_at(geometry.size, pos - geometry.loc.to_f64());
        (!edges.is_empty()).then(|| (window.clone(), edges))
    }

    /// Over a resize strip the pointer takes the shape of its edges, over the divide between two
    /// windows of a layout the shape of moving it, and loses it elsewhere.
    /// Not while a button is held, so a drag keeps the shape it started with. Only a change
    /// is imposed, so a shape other code imposes stays until the strip's own changes.
    pub(crate) fn refresh_resize_shape(&mut self) {
        let pointer = self.seat.get_pointer().unwrap();
        if pointer.is_grabbed() || self.choosing_area() {
            return;
        }
        let pos = pointer.current_location();
        let shape = (!self.is_locked())
            .then(|| self.resize_strip_under(pos))
            .flatten()
            .map(|(_, edges)| resize_shape(edges))
            .or_else(|| {
                self.divide_under(pos).map(|(_, side)| match side {
                    Direction::Right => CursorIcon::ColResize,
                    _ => CursorIcon::RowResize,
                })
            });
        if shape != self.title_bar_pointer.resize_shape {
            self.title_bar_pointer.resize_shape = shape;
            self.impose_cursor(shape);
        }
    }

    /// The title bar under `pos` and which part of it; `None` where a surface (a popup, the
    /// Barra de Tarefas) covers it.
    fn title_bar_under(&self, pos: Point<f64, Logical>) -> Option<(WindowElement, TitleBarPart)> {
        if self.surface_under(pos).is_some() {
            return None;
        }
        let (window, _) = self.space.element_under(pos)?;
        let geometry = self.space.element_geometry(window)?;
        if window.title_bar_height() == 0 {
            return None;
        }
        let bar = bar_place(window);
        let tabs = self.tabs(window).map(|tabs| {
            let shown = tabs.iter().position(|w| w == window).unwrap_or(0);
            (tabs.len(), shown)
        });
        let part = part_at(bar.size.w, tabs, pos - (geometry.loc + bar.loc).to_f64())?;
        Some((window.clone(), part))
    }

    /// Finds the button under the pointer, which lights up, and whether it is on a resize
    /// strip. Called before each redraw, as the pointer or the windows under it may have moved.
    pub(crate) fn refresh_title_bar_hover(&mut self) {
        let pos = self.pointer_location();
        self.title_bar_pointer.hovered = self.title_bar_under(pos);
        self.refresh_resize_shape();
    }

    /// A left press at `pos`: on a title it starts a move, or maximises or restores when it
    /// follows another press there quickly; on a tab it shows the tab's window, with the
    /// focus, and does the same from there; on a button it arms it.
    pub(crate) fn title_bar_pressed(&mut self, pos: Point<f64, Logical>, time: InputTime, serial: Serial) {
        let Some((window, part)) = self.title_bar_under(pos) else {
            return;
        };
        let window = match part {
            TitleBarPart::Title => window,
            TitleBarPart::Tab(index) => {
                let Some(tab) = self.tabs(&window).and_then(|tabs| tabs.get(index).cloned()) else {
                    return;
                };
                // the focus shows it (see `stack_follows_focus`)
                self.focus_window(Some(tab.clone()), serial);
                tab
            }
            _ => {
                self.title_bar_pointer.pressed = Some((window, part));
                return;
            }
        };
        let now = time.millis();
        let last = self
            .title_bar_pointer
            .last_title_press
            .replace((window.clone(), now));
        if last.is_some_and(|(w, t)| w == window && now.wrapping_sub(t) <= DOUBLE_CLICK_MS) {
            self.title_bar_pointer.last_title_press = None;
            self.toggle_maximized(&window);
        } else {
            let start_data = GrabStartData {
                focus: None,
                button: BTN_LEFT,
                location: pos,
            };
            self.start_move(window, start_data, serial);
        }
    }

    /// A scroll over a Pilha's tab bar goes round the Pilha, a notch of the wheel a window: the
    /// next one down, the one before up. `false` elsewhere, where the scroll is the app's.
    pub(crate) fn tab_bar_scrolled(&mut self, frame: &AxisFrame) -> bool {
        let pos = self.pointer_location();
        let Some((window, _)) = self.title_bar_under(pos).filter(|(w, _)| w.has_tab_bar()) else {
            self.title_bar_pointer.wheel = 0;
            return false;
        };
        // shortcut: only a wheel's notches go round, and a touchpad has none; sum its scroll
        // into steps if a touchpad should go round too
        let wheel = &mut self.title_bar_pointer.wheel;
        *wheel += frame.v120.map_or(0, |(_, vertical)| vertical);
        let steps = *wheel / 120;
        *wheel %= 120;
        if steps != 0 {
            self.cycle_stack_of(&window, steps as isize);
        }
        true
    }

    /// The left button went up at `pos`: a pressed button acts if the pointer is still on it.
    pub(crate) fn title_bar_released(&mut self, pos: Point<f64, Logical>) {
        let Some(pressed) = self.title_bar_pointer.pressed.take() else {
            return;
        };
        if self.title_bar_under(pos).as_ref() != Some(&pressed) {
            return;
        }
        match pressed {
            (window, TitleBarPart::Minimize) => self.minimize_window(&window),
            (window, TitleBarPart::Maximize) => self.toggle_maximized(&window),
            (window, TitleBarPart::Close) => window.close(),
            (_, TitleBarPart::Title | TitleBarPart::Tab(_)) => {}
        }
    }

    /// The Moldura as it is drawn: the palette of claro ou escuro, with the corners and the
    /// shadow of `koema-comp.toml`. Without the shadow the border stays.
    fn frame(&self) -> Frame {
        let options = &self.config.frame;
        let mut frame = self.appearance.frame(self.color_scheme);
        frame.corner_radius = f64::from(options.corner_radius);
        if !options.shadow {
            frame.shadow = [0.0; 4];
        }
        frame
    }

    fn toggle_maximized(&mut self, window: &WindowElement) {
        self.set_maximized(window, !window.is_maximized());
    }

    fn set_decoration_mode(&mut self, toplevel: &ToplevelSurface, mode: Option<DecorationMode>) {
        toplevel.with_pending_state(|state| state.decoration_mode = mode);
        // a maximised window's content grows or shrinks by the title bar
        self.fit_maximized_windows();
        if toplevel.is_initial_configure_sent() {
            toplevel.send_pending_configure();
        }
    }

    /// The render elements of `window`, front to back, with its top left corner (title bar
    /// included) at `location` on the output: its popups, its content and its frame; and how
    /// many of them are its popups. The content and the title bar have their corners cut unless
    /// the window is maximised.
    pub(crate) fn window_elements(
        &self,
        renderer: &mut GlesRenderer,
        window: &WindowElement,
        location: Point<i32, Logical>,
        scale: f64,
    ) -> (Vec<OutputElement>, usize) {
        self.window_elements_as(renderer, window, location, scale, false)
    }

    /// [`window_elements`](Self::window_elements), with `square` the corners of the window are
    /// not rounded and it has no shadow: the Moldura and the content go to the tip.
    pub(crate) fn window_elements_as(
        &self,
        renderer: &mut GlesRenderer,
        window: &WindowElement,
        location: Point<i32, Logical>,
        scale: f64,
        square: bool,
    ) -> (Vec<OutputElement>, usize) {
        let Some(surface) = window.wl_surface() else {
            return (Vec::new(), 0);
        };
        let surface_origin = (location - window.geometry().loc).to_physical_precise_round(scale);
        let facts = self.facts(window);
        // as Smithay's `Window::render_elements`, which draws popups and content together
        let elements: Vec<OutputElement> = PopupManager::popups_for_surface(&surface)
            .flat_map(|(popup, offset)| {
                let offset = (window.0.geometry().loc + offset - popup.geometry().loc)
                    .to_physical_precise_round(scale);
                render_elements_from_surface_tree(
                    renderer,
                    popup.wl_surface(),
                    surface_origin + offset,
                    scale,
                    1.0,
                    Kind::Unspecified,
                )
            })
            .collect();
        let content: Vec<WaylandSurfaceRenderElement<GlesRenderer>> = render_elements_from_surface_tree(
            renderer,
            &surface,
            surface_origin,
            scale,
            // each surface on its own: a subsurface lets its parent show through it; the popups
            // stay whole
            facts.opacity,
            Kind::Unspecified,
        );
        self.decorated(renderer, window, &facts, location, scale, square, (elements, content))
    }

    /// A window's popups and content, followed by its Moldura as `facts` say it is, with its
    /// top left corner at `location` on the output: the elements of
    /// [`window_elements`](Self::window_elements), and how many of them are popups. `window`
    /// only keeps what was drawn of its Moldura, so it may be gone.
    pub(crate) fn decorated<E>(
        &self,
        renderer: &mut GlesRenderer,
        window: &WindowElement,
        facts: &Facts,
        location: Point<i32, Logical>,
        scale: f64,
        square_corners: bool,
        (mut elements, content): (Vec<OutputElement>, Vec<E>),
    ) -> (Vec<OutputElement>, usize)
    where
        OutputElement: From<E> + From<Rounded<E>>,
    {
        let popups = elements.len();
        let physical = location.to_physical_precise_round(scale);
        let frame = self.frame();
        let at: Point<i32, Physical> = (location + facts.bar.loc).to_physical_precise_round(scale);
        let bar = self.title_bar_element(renderer, window, facts, at.to_f64(), scale, frame);
        // a tab bar wider than a window smaller than its piece is not cut to the window's corners
        let whole = Rectangle::from_size(facts.geometry.size);
        let bar_outside = !whole.contains_rect(facts.bar);

        let rounded = facts.has_frame && !facts.maximized;
        // in a layout the border goes around the window with or without Koema Comp's frame, and
        // the shadow nowhere; floating in an Área in Tiling, one without the frame has it too
        let in_layout = facts.tiled && facts.border.is_some();
        let programs = (rounded || facts.border.is_some() || facts.clip.is_some())
            .then(|| FramePrograms::get(renderer))
            .flatten();
        match programs {
            Some(programs) => {
                let clip = match facts.clip {
                    // cut square at the edges of its rectangle of a layout, with no shadow
                    Some(cut) => Clip {
                        window: Rectangle::new(
                            (location + cut.loc).to_physical_precise_round(scale),
                            cut.size.to_physical_precise_round(scale),
                        ),
                        radius: 0.0,
                        program: programs.clip,
                    },
                    None => Clip {
                        window: Rectangle::new(
                            physical,
                            facts.geometry.size.to_physical_precise_round(scale),
                        ),
                        radius: if square_corners { 0.0 } else { frame.corner_radius * scale },
                        program: programs.clip,
                    },
                };
                if rounded || facts.clip.is_some() {
                    let round = |inner| Rounded {
                        inner,
                        clip: clip.clone(),
                    };
                    elements.extend(content.into_iter().map(round).map(OutputElement::from));
                    elements.extend(match bar_outside {
                        true => bar.map(OutputElement::Memory),
                        false => bar.map(|inner| OutputElement::RoundedMemory(Rounded { inner, clip })),
                    });
                } else {
                    elements.extend(content.into_iter().map(OutputElement::from));
                    elements.extend(bar.map(OutputElement::Memory));
                }
                // alto contraste: a thicker border, in the colours of its frame
                let border_width = if self.appearance.accessibility.high_contrast {
                    2
                } else {
                    1
                };
                let (width, color) = match facts.border {
                    Some((width, [r, g, b])) => (width, [r, g, b, 255].map(|c| f64::from(c) / 255.0)),
                    None if facts.activated => (border_width, frame.active_border),
                    None => (border_width, frame.border),
                };
                let square = facts.clip.is_some() || !rounded || square_corners;
                let look = Border {
                    width: f64::from(width),
                    color,
                    radius: if square { 0.0 } else { frame.corner_radius },
                    shadow: if in_layout || facts.clip.is_some() || !rounded || square_corners {
                        [0.0; 4]
                    } else {
                        frame.shadow
                    },
                };
                if look.shadow == [0.0; 4] && width == 0 {
                    return (elements, popups);
                }
                // what shows of the window: the part of its rectangle of a layout, when cut, and
                // its tab bar
                let shown = facts
                    .clip
                    .map_or(whole, |cut| cut.intersection(whole).unwrap_or(cut))
                    .merge(facts.bar);
                // kept in the space's coordinates and moved onto each output, so a window on
                // two monitors keeps one still element
                let in_space = self.space.element_location(window).unwrap_or(location);
                let shadow = shadow_element(
                    window,
                    look,
                    programs.shadow,
                    Rectangle::new(in_space + shown.loc, shown.size),
                    scale,
                    square_corners,
                );
                elements.push(OutputElement::Shadow(RelocateRenderElement::from_element(
                    shadow,
                    // each end rounded as the window is, so at a fractional scale the border
                    // meets the content without a pixel's gap
                    physical - in_space.to_physical_precise_round(scale),
                    Relocate::Relative,
                )));
            }
            None => {
                elements.extend(content.into_iter().map(OutputElement::from));
                elements.extend(bar.map(OutputElement::Memory));
            }
        }
        (elements, popups)
    }

    /// The title bar of `window`, if `facts` say it has one, with its top left corner at
    /// `location` on an output at `scale`, drawn pixel for pixel. The bar is drawn again only
    /// when its [`Look`] changes.
    fn title_bar_element(
        &self,
        renderer: &mut GlesRenderer,
        window: &WindowElement,
        facts: &Facts,
        location: Point<f64, Physical>,
        scale: f64,
        frame: Frame,
    ) -> Option<MemoryRenderBufferRenderElement<GlesRenderer>> {
        if !facts.has_frame && facts.tabs.is_none() {
            return None;
        }
        let look = Look {
            title: facts.title.clone(),
            tabs: facts.tabs.clone(),
            width: facts.bar.size.w,
            activated: facts.activated,
            maximized: facts.maximized,
            hovered: facts.hovered,
            pressed: facts.pressed,
            scale,
            frame,
        };

        // one bar per scale, so a window across two monitors keeps a still bar on each
        window
            .user_data()
            .insert_if_missing(|| RefCell::new(Vec::<TitleBar>::new()));
        let mut bars = window.user_data().get::<RefCell<Vec<TitleBar>>>()?.borrow_mut();
        if !bars.iter().any(|bar| bar.look == look) {
            bars.retain(|bar| bar.look.scale != scale);
            bars.extend(TitleBar::draw(look.clone()));
        }
        let bar = bars.iter().find(|bar| bar.look == look)?;
        let logical = Size::from((look.width, TITLE_BAR_HEIGHT));
        MemoryRenderBufferRenderElement::from_buffer(
            renderer,
            location,
            &bar.buffer,
            (facts.opacity < 1.0).then_some(facts.opacity),
            // the whole buffer, in its own pixels, over the bar's logical size
            Some(Rectangle::from_size(bar.pixels.into()).to_f64()),
            Some(logical),
            Kind::Unspecified,
        )
        // a bar that fails to upload is left out of this frame
        .ok()
    }
}

/// What a window's Moldura and picture are drawn from, read while the window is alive: once
/// its surface is gone, reading them may find nothing.
#[derive(Debug, Clone)]
pub(crate) struct Facts {
    /// [`WindowElement::geometry`]: the title bar and content, relative to the app's surface.
    pub geometry: Rectangle<i32, Logical>,
    /// [`WindowElement::bbox`]: everything drawn for it, popups and shadow included.
    pub bbox: Rectangle<i32, Logical>,
    pub has_frame: bool,
    pub maximized: bool,
    /// In a layout: it has no shadow, and its border goes around it even without a frame.
    pub tiled: bool,
    /// [`State::tiling_border`]: its border's width and colour in an Área de Trabalho in
    /// Tiling, instead of the palette's 1 px one.
    pub border: Option<(i32, [u8; 3])>,
    /// [`WindowElement::tile_clip`]: the rectangle of its layout it is cut to.
    pub clip: Option<Rectangle<i32, Logical>>,
    /// [`bar_place`]: where its title bar or tab bar is, relative to its top left corner.
    pub bar: Rectangle<i32, Logical>,
    pub activated: bool,
    /// [`State::tiling_opacity`]: of its content and its title bar, not of its border.
    pub opacity: f32,
    pub title: String,
    /// The tab bar it has in its title bar's place, as the shown window of a Pilha.
    pub tabs: Option<Tabs>,
    /// The title bar's button under the pointer, and the one pressed.
    pub hovered: Option<TitleBarPart>,
    pub pressed: Option<TitleBarPart>,
}

/// A Pilha's tab bar: the titles of the windows with a tab, in the Pilha's order, the shown
/// one's index, and its tab's colour and its title's, from `[tiling]`.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Tabs {
    pub titles: Vec<String>,
    pub shown: usize,
    pub colours: [[u8; 3]; 2],
}

impl State {
    pub(crate) fn facts(&self, window: &WindowElement) -> Facts {
        let has_frame = window.has_frame();
        // the title and the tabs take no hover look: crossing them must not draw the bar again
        let on_window = |part: &Option<(WindowElement, TitleBarPart)>| {
            part.as_ref()
                .filter(|(w, part)| w == window && part.is_button())
                .map(|(_, part)| *part)
        };
        let tiling = &self.config.tiling;
        let tabs = self.tabs(window).map(|windows| Tabs {
            shown: windows.iter().position(|w| w == window).unwrap_or(0),
            titles: windows.iter().map(WindowElement::title).collect(),
            colours: [tiling.tab_active, tiling.tab_active_text],
        });
        let hovered = on_window(&self.title_bar_pointer.hovered);
        Facts {
            geometry: window.geometry(),
            bbox: window.bbox(),
            has_frame,
            maximized: window.is_maximized(),
            tiled: window.drawn_tiled(),
            clip: window.tile_clip(),
            bar: bar_place(window),
            border: self.tiling_border(window),
            activated: self.looks_activated(window),
            opacity: self.tiling_opacity(window),
            title: if has_frame { window.title() } else { String::new() },
            tabs,
            hovered,
            pressed: on_window(&self.title_bar_pointer.pressed).filter(|part| hovered == Some(*part)),
        }
    }
}

/// Everything a title bar's pixels depend on.
#[derive(Debug, Clone, PartialEq)]
struct Look {
    title: String,
    tabs: Option<Tabs>,
    width: i32,
    activated: bool,
    maximized: bool,
    hovered: Option<TitleBarPart>,
    pressed: Option<TitleBarPart>,
    /// The monitor's: the bar is drawn in its pixels.
    scale: f64,
    /// Its colours, by claro ou escuro.
    frame: Frame,
}

/// A window's title bar as last drawn, kept in the window's user data.
struct TitleBar {
    look: Look,
    buffer: MemoryRenderBuffer,
    /// The buffer's size.
    pixels: (i32, i32),
}

/// Loads the title font, which Pango does on the first title drawn: done at start, so the
/// first window does not wait for it while it opens (9 ms measured in window mode).
/// Pango keeps it per thread: call it on the thread that draws.
pub fn load_title_font() {
    let Ok(surface) = cairo::ImageSurface::create(cairo::Format::ARgb32, 1, 1) else {
        return;
    };
    let Ok(cr) = cairo::Context::new(&surface) else {
        return;
    };
    let layout = pangocairo::functions::create_layout(&cr);
    layout.set_font_description(Some(&pango::FontDescription::from_string(TITLE_FONT)));
    layout.set_text("Konsole");
    pangocairo::functions::show_layout(&cr, &layout);
}

impl TitleBar {
    /// Draws the bar with Cairo and Pango; `None` if Cairo cannot (a bar of no width).
    fn draw(look: Look) -> Option<Self> {
        let _timed = crate::animation::Timed::new(crate::animation::Part::Title);
        let (width, height) = (look.width, TITLE_BAR_HEIGHT);
        // the size the bar takes on the monitor, rounded as the renderer rounds it
        let pixels = |logical: i32| (f64::from(logical) * look.scale).round() as i32;
        let (pixel_width, pixel_height) = (pixels(width), pixels(height));
        let mut surface =
            cairo::ImageSurface::create(cairo::Format::ARgb32, pixel_width, pixel_height).ok()?;
        {
            let cr = cairo::Context::new(&surface).ok()?;
            cr.scale(
                f64::from(pixel_width) / f64::from(width),
                f64::from(pixel_height) / f64::from(height),
            );
            let frame = look.frame;
            set_color(&cr, frame.bar);
            cr.paint().ok()?;

            let foreground = if look.activated {
                frame.title
            } else {
                frame.inactive_title
            };
            let buttons = [
                (TitleBarPart::Minimize, width - 3 * BUTTON_WIDTH),
                (TitleBarPart::Maximize, width - 2 * BUTTON_WIDTH),
                (TitleBarPart::Close, width - BUTTON_WIDTH),
            ];
            for (part, x) in buttons {
                let close = part == TitleBarPart::Close;
                let background = match (look.pressed == Some(part), look.hovered == Some(part)) {
                    (true, _) if close => Some(frame.close_pressed),
                    (true, _) => Some(frame.button_pressed),
                    (false, true) if close => Some(frame.close_hover),
                    (false, true) => Some(frame.button_hover),
                    (false, false) => None,
                };
                if let Some(background) = background {
                    set_color(&cr, background);
                    cr.rectangle(f64::from(x), 0.0, f64::from(BUTTON_WIDTH), f64::from(height));
                    cr.fill().ok()?;
                }
                let icon = if close && background.is_some() {
                    frame.close_icon
                } else {
                    foreground
                };
                set_color(&cr, icon);
                draw_icon(&cr, part, look.maximized, f64::from(x));
                cr.stroke().ok()?;
            }

            match &look.tabs {
                None => draw_title(&cr, &look.title, 0, width - 3 * BUTTON_WIDTH, foreground),
                Some(tabs) => draw_tabs(&cr, tabs, width, foreground, frame.inactive_title)?,
            }
        }
        surface.flush();

        // Cairo's ARGB32 is premultiplied native-endian ARGB, which is DRM's Argb8888 on
        // little-endian machines, and its stride is width * 4 like the buffer's
        let mut buffer = MemoryRenderBuffer::new(
            Fourcc::Argb8888,
            (pixel_width, pixel_height),
            1,
            Transform::Normal,
            None,
        );
        let data = surface.data().ok()?;
        let whole = Rectangle::from_size((pixel_width, pixel_height).into());
        let mut context = buffer.render();
        context
            .draw(|memory| {
                memory.copy_from_slice(&data);
                Ok::<_, ()>(vec![whole])
            })
            .ok()?;
        context.update_opaque_regions(Some(vec![whole]));
        drop(context);
        Some(Self {
            look,
            buffer,
            pixels: (pixel_width, pixel_height),
        })
    }
}

fn set_color(cr: &cairo::Context, [r, g, b, a]: Color) {
    cr.set_source_rgba(r, g, b, a);
}

/// Draws `title` in `colour` in the room `width` wide whose left edge is at `x`, with the
/// padding on both sides, cut with an ellipsis where it does not fit.
fn draw_title(cr: &cairo::Context, title: &str, x: i32, width: i32, colour: Color) {
    let title_width = width - 2 * TITLE_PADDING;
    if title_width <= 0 {
        return;
    }
    let layout = pangocairo::functions::create_layout(cr);
    layout.set_font_description(Some(&pango::FontDescription::from_string(TITLE_FONT)));
    layout.set_text(title);
    layout.set_width(title_width * pango::SCALE);
    layout.set_ellipsize(pango::EllipsizeMode::End);
    layout.set_single_paragraph_mode(true);
    let (_, text_height) = layout.pixel_size();
    set_color(cr, colour);
    cr.move_to(
        f64::from(x + TITLE_PADDING),
        f64::from(TITLE_BAR_HEIGHT - text_height) / 2.0,
    );
    pangocairo::functions::show_layout(cr, &layout);
}

/// Draws the tabs of a tab bar `width` wide left of its buttons: the shown one's in its
/// colours, the others' titles in `foreground`, with a line in `line` between two tabs.
fn draw_tabs(cr: &cairo::Context, tabs: &Tabs, width: i32, foreground: Color, line: Color) -> Option<()> {
    let (tab_width, sight) = tabs_in_sight(width, tabs.titles.len(), tabs.shown);
    let left = |index: usize| (index - sight.start) as i32 * tab_width;
    set_color(cr, line);
    for index in sight.clone().skip(1) {
        // on a half pixel, so the 1 px line falls on whole pixels, short of the bar's edges
        let x = f64::from(left(index)) + 0.5;
        cr.move_to(x, f64::from(TITLE_PADDING / 2));
        cr.line_to(x, f64::from(TITLE_BAR_HEIGHT - TITLE_PADDING / 2));
    }
    cr.stroke().ok()?;
    let [background, text] = tabs
        .colours
        .map(|[r, g, b]| [r, g, b, 255].map(|c| f64::from(c) / 255.0));
    if sight.contains(&tabs.shown) {
        set_color(cr, background);
        let x = f64::from(left(tabs.shown));
        cr.rectangle(x, 0.0, f64::from(tab_width), f64::from(TITLE_BAR_HEIGHT));
        cr.fill().ok()?;
    }
    for index in sight.clone() {
        let colour = if index == tabs.shown { text } else { foreground };
        draw_title(cr, &tabs.titles[index], left(index), tab_width, colour);
    }
    Some(())
}

/// Adds the path of `part`'s icon, centred in the button whose left edge is at `x`: a line to
/// minimise, a square to maximise, two overlapping squares to restore, a cross to close.
fn draw_icon(cr: &cairo::Context, part: TitleBarPart, maximized: bool, x: f64) {
    cr.set_line_width(1.0);
    // on half pixels, so 1 px lines fall on whole pixels
    let left = (x + (f64::from(BUTTON_WIDTH) - ICON_SIZE) / 2.0).floor() + 0.5;
    let top = ((f64::from(TITLE_BAR_HEIGHT) - ICON_SIZE) / 2.0).floor() + 0.5;
    let size = ICON_SIZE - 1.0;
    match part {
        TitleBarPart::Close => {
            cr.move_to(left, top);
            cr.line_to(left + size, top + size);
            cr.move_to(left + size, top);
            cr.line_to(left, top + size);
        }
        TitleBarPart::Maximize if maximized => {
            let offset = 2.0;
            cr.rectangle(left, top + offset, size - offset, size - offset);
            cr.move_to(left + offset, top + offset);
            cr.line_to(left + offset, top);
            cr.line_to(left + size, top);
            cr.line_to(left + size, top + size - offset);
            cr.line_to(left + size - offset, top + size - offset);
        }
        TitleBarPart::Maximize => cr.rectangle(left, top, size, size),
        TitleBarPart::Minimize => {
            let middle = top + (size / 2.0).floor();
            cr.move_to(left, middle);
            cr.line_to(left + size, middle);
        }
        TitleBarPart::Title | TitleBarPart::Tab(_) => {}
    }
}

/// The signed distance from `p` to the edge of a rounded box centred on the origin, negative
/// inside.
const ROUNDED_BOX: &str = r#"
float rounded_box(vec2 p, vec2 half_size, float radius) {
    vec2 q = abs(p) - (half_size - vec2(radius));
    return length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - radius;
}
"#;

/// Draws a texture with what falls outside the window's rounded box cut away, antialiased
/// over one pixel. It works in framebuffer pixels (`gl_FragCoord`), so it cuts every element
/// of the window alike, whatever its texture.
const CLIP: &str = r#"
uniform vec2 center;
uniform vec2 half_size;
uniform float radius;
void main() {
    float coverage = clamp(0.5 - rounded_box(gl_FragCoord.xy - center, half_size, radius), 0.0, 1.0);
    gl_FragColor = fetch(v_coords) * (alpha * coverage);
}
"#;

/// Behind the window, laid out in logical pixels (`size`) and antialiased in the monitor's
/// (`scale` of them to one logical pixel): its border `width` wide right outside it, then the
/// shadow fading out over `spread`.
const BORDER_AND_SHADOW: &str = r#"
varying vec2 v_coords;
uniform vec2 size;
uniform float alpha;
#if defined(DEBUG_FLAGS)
uniform float tint;
#endif
uniform float spread;
uniform float radius;
uniform float scale;
uniform float width;
uniform vec4 border;
uniform vec4 shadow;
void main() {
    vec2 half_area = size * 0.5;
    // snapped to the pixel's centre: the interpolated v_coords differ in the last bits with
    // how the damage cuts the element, and a part drawn again as the window moves must match
    vec2 p = (floor(v_coords * size * scale) + 0.5) / scale;
    // in the monitor's pixels, out from the window's edge
    float d = rounded_box(p - half_area, half_area - vec2(spread), radius) * scale;
    float window = clamp(0.5 - d, 0.0, 1.0);
    float outer = clamp(0.5 + width * scale - d, 0.0, 1.0);
    float fade = 1.0 - clamp(d / (spread * scale), 0.0, 1.0);
    gl_FragColor = (border * (outer - window) + shadow * (fade * fade * (1.0 - outer))) * alpha;
}
"#;

/// How a window's border and shadow are drawn.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Border {
    /// In logical pixels, at most [`SHADOW_SIZE`], the element's room around the window.
    width: f64,
    color: Color,
    radius: f64,
    shadow: Color,
}

/// The element drawing `window`'s border and shadow as `look` says around `area`, the window
/// on the output, for a monitor at `scale`. One per scale is kept in the window's user data,
/// so it keeps its id and is drawn again only when the window moves, resizes or changes look,
/// as when it gains or loses the focus.
// shortcut: the element holds the program of the renderer that made it; key it by renderer
// if one window is ever drawn by two renderers (one per video card)
fn shadow_element(
    window: &WindowElement,
    look: Border,
    program: GlesPixelProgram,
    area: Rectangle<i32, Logical>,
    scale: f64,
    square: bool,
) -> PixelShaderElement {
    let premultiplied = |[r, g, b, a]: Color| ((r * a) as f32, (g * a) as f32, (b * a) as f32, a as f32);
    let uniforms = |look: Border| {
        vec![
            Uniform::new("spread", SHADOW_SIZE as f32),
            Uniform::new("radius", look.radius as f32),
            Uniform::new("scale", scale as f32),
            Uniform::new("width", look.width as f32),
            Uniform::new("border", premultiplied(look.color)),
            Uniform::new("shadow", premultiplied(look.shadow)),
        ]
    };
    let area = Rectangle::new(
        area.loc - Point::from((SHADOW_SIZE, SHADOW_SIZE)),
        area.size + (2 * SHADOW_SIZE, 2 * SHADOW_SIZE).into(),
    );

    // one for the screen and one for the capture, which draws it square: sharing one would
    // change it at every draw of either and damage the monitor for it
    type Kept = RefCell<Vec<((f64, bool), PixelShaderElement, Border)>>;
    window.user_data().insert_if_missing(Kept::default);
    let mut elements = window.user_data().get::<Kept>().unwrap().borrow_mut();
    let key = (scale, square);
    if !elements.iter().any(|(s, ..)| *s == key) {
        let element = PixelShaderElement::new(program, area, None, 1.0, uniforms(look), Kind::Unspecified);
        elements.push((key, element, look));
    }
    let (_, element, drawn) = elements.iter_mut().find(|(s, ..)| *s == key).unwrap();
    element.resize(area, None);
    // a new commit, so only on a change
    if *drawn != look {
        element.update_uniforms(uniforms(look));
        *drawn = look;
    }
    element.clone()
}

/// The frame's shaders, compiled once per renderer and kept in its EGL context.
#[derive(Debug, Clone)]
struct FramePrograms {
    clip: GlesTexProgram,
    shadow: GlesPixelProgram,
}

impl FramePrograms {
    /// `None` if they do not compile: windows then go without corners, printed once.
    fn get(renderer: &mut GlesRenderer) -> Option<Self> {
        if let Some(programs) = renderer.egl_context().user_data().get::<Option<Self>>() {
            return programs.clone();
        }
        let programs = Self::compile(renderer)
            .inspect_err(|err| {
                eprintln!(
                    "{}",
                    failed(
                        gettext("Koema Comp: os cantos e a sombra das janelas ficam desligados ({error})"),
                        err
                    )
                )
            })
            .ok();
        let kept = programs.clone();
        renderer.egl_context().user_data().insert_if_missing(|| kept);
        programs
    }

    fn compile(renderer: &mut GlesRenderer) -> Result<Self, GlesError> {
        let clip = [
            UniformName::new("center", UniformType::_2f),
            UniformName::new("half_size", UniformType::_2f),
            UniformName::new("radius", UniformType::_1f),
        ];
        let shadow = [
            UniformName::new("spread", UniformType::_1f),
            UniformName::new("radius", UniformType::_1f),
            UniformName::new("scale", UniformType::_1f),
            UniformName::new("width", UniformType::_1f),
            UniformName::new("border", UniformType::_4f),
            UniformName::new("shadow", UniformType::_4f),
        ];
        Ok(Self {
            clip: renderer
                .compile_custom_texture_shader(format!("{}{ROUNDED_BOX}{CLIP}", blur::HEADER), &clip)?,
            shadow: renderer.compile_custom_pixel_shader(
                format!("precision highp float;\n{ROUNDED_BOX}{BORDER_AND_SHADOW}"),
                &shadow,
            )?,
        })
    }
}

/// The window's rounded box an element is cut to.
#[derive(Debug, Clone)]
struct Clip {
    /// The window, title bar included, on the output.
    window: Rectangle<i32, Physical>,
    radius: f64,
    program: GlesTexProgram,
}

/// A render element of a window's content or title bar, with what falls outside the window's
/// rounded corners cut away. It is the inner element for damage tracking: same id, same
/// commits.
#[derive(Debug)]
pub struct Rounded<E> {
    inner: E,
    clip: Clip,
}

impl<E> Rounded<E> {
    pub(crate) fn inner(&self) -> &E {
        &self.inner
    }

    /// `inner` with what falls outside `window` (on the output, in pixels), its corners rounded
    /// by `radius` pixels, cut away; `None` when the corners' shader does not compile.
    pub(crate) fn around(
        renderer: &mut GlesRenderer,
        inner: E,
        window: Rectangle<i32, Physical>,
        radius: f64,
    ) -> Option<Self> {
        let programs = FramePrograms::get(renderer)?;
        Some(Self {
            inner,
            clip: Clip {
                window,
                radius,
                program: programs.clip,
            },
        })
    }
}

impl<E: Element> Element for Rounded<E> {
    fn id(&self) -> &Id {
        self.inner.id()
    }

    fn current_commit(&self) -> CommitCounter {
        self.inner.current_commit()
    }

    fn location(&self, scale: Scale<f64>) -> Point<i32, Physical> {
        self.inner.location(scale)
    }

    fn src(&self) -> Rectangle<f64, Buffer> {
        self.inner.src()
    }

    fn transform(&self) -> Transform {
        self.inner.transform()
    }

    fn geometry(&self, scale: Scale<f64>) -> Rectangle<i32, Physical> {
        self.inner.geometry(scale)
    }

    fn damage_since(&self, scale: Scale<f64>, commit: Option<CommitCounter>) -> DamageSet<i32, Physical> {
        self.inner.damage_since(scale, commit)
    }

    /// The inner element's inside the window, but for the corner squares, so what shows
    /// through the cut corners, or past the edge of a window cut to its rectangle of a layout,
    /// is drawn.
    fn opaque_regions(&self, scale: Scale<f64>) -> OpaqueRegions<i32, Physical> {
        let window = self.clip.window;
        let side = self.clip.radius.ceil() as i32;
        let (right, bottom) = (window.size.w - side, window.size.h - side);
        let origin = window.loc - self.inner.geometry(scale).loc;
        let corners = [(0, 0), (right, 0), (0, bottom), (right, bottom)]
            .map(|corner| Rectangle::new(origin + Point::from(corner), (side, side).into()));
        let inside = Rectangle::new(origin, window.size);
        self.inner
            .opaque_regions(scale)
            .into_iter()
            .filter_map(|region| region.intersection(inside))
            .flat_map(|region| region.subtract_rects(corners))
            .collect()
    }

    fn alpha(&self) -> f32 {
        self.inner.alpha()
    }

    fn kind(&self) -> Kind {
        self.inner.kind()
    }
}

impl<E: RenderElement<GlesRenderer>> RenderElement<GlesRenderer> for Rounded<E> {
    fn draw(
        &self,
        frame: &mut GlesFrame<'_, '_>,
        src: Rectangle<f64, Buffer>,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        opaque_regions: &[Rectangle<i32, Physical>],
        cache: Option<&UserDataMap>,
    ) -> Result<(), GlesError> {
        let _timed = crate::animation::Timed::new(crate::animation::Part::Rounded);
        // gl_FragCoord counts framebuffer pixels: bring the window there as the Desfoque's
        // capture does
        let window = frame
            .transformation()
            .transform_rect_in(self.clip.window, &frame.output_size())
            .to_f64();
        let half = (window.size.w / 2.0, window.size.h / 2.0);
        let center = (window.loc.x + half.0, window.loc.y + half.1);
        frame.override_default_tex_program(
            self.clip.program.clone(),
            vec![
                Uniform::new("center", (center.0 as f32, center.1 as f32)),
                Uniform::new("half_size", (half.0 as f32, half.1 as f32)),
                Uniform::new("radius", self.clip.radius as f32),
            ],
        );
        let result = self.inner.draw(frame, src, dst, damage, opaque_regions, cache);
        frame.clear_tex_program_override();
        result
    }

    /// None: put straight on a plane, the content would keep its corners.
    fn underlying_storage(&self, _renderer: &mut GlesRenderer) -> Option<UnderlyingStorage<'_>> {
        None
    }
}

/// How many drawings of `window`'s title bar are kept, one per scale it was drawn at: for the
/// tests of what a thumbnail costs.
pub fn title_bars_kept(window: &WindowElement) -> usize {
    let bars = window.user_data().get::<RefCell<Vec<TitleBar>>>();
    bars.map_or(0, |bars| bars.borrow().len())
}

#[cfg(test)]
mod tests {
    use super::tabs_in_sight;

    #[test]
    fn the_tabs_share_the_room_left_of_the_buttons_down_to_the_narrowest() {
        // 624 wide less three buttons of 46: 486
        assert_eq!(tabs_in_sight(624, 2, 1), (243, 0..2));
        assert_eq!(tabs_in_sight(624, 4, 0), (121, 0..4));
        // five do not fit at 100 each: four do, those up to the shown one
        assert_eq!(tabs_in_sight(624, 5, 0), (121, 0..4));
        assert_eq!(tabs_in_sight(624, 5, 4), (121, 1..5));
        assert_eq!(tabs_in_sight(624, 9, 5), (121, 2..6));
        // no room for one: the shown one's, of no width
        assert_eq!(tabs_in_sight(138, 3, 2), (0, 2..3));
    }
}
