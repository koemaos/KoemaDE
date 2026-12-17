//! Tiling: an Área de Trabalho in this Modo de Janelas keeps its windows in an ordered list,
//! the first being the main one, and a layout gives each a rectangle of the usable area, with
//! no overlap.

use std::{
    cell::{Cell, RefCell},
    time::Duration,
};

use smithay::{
    backend::input::InputTime,
    input::pointer::{Focus, GrabStartData},
    output::Output,
    reexports::{
        calloop::timer::{TimeoutAction, Timer},
        wayland_server::{Resource, protocol::wl_surface::WlSurface},
    },
    utils::{IsAlive, Logical, Point, Rectangle, SERIAL_COUNTER, Serial, Size},
    wayland::{
        compositor::{Barrier, CompositorHandler, add_blocker, with_states},
        seat::WaylandFocus,
        shell::xdg::XdgToplevelSurfaceData,
    },
};

use gettextrs::gettext;
use koema_config::koema_comp::RuleAction;

use crate::{
    animation::monotonic_now,
    focus::KeyboardFocusTarget,
    frame::{TITLE_BAR_HEIGHT, pending_title_bar_height},
    grabs::MoveSurfaceGrab,
    state::{State, floating_geometry},
    window::WindowElement,
    workspaces::{Resized, WindowMode, Workspace},
};

pub mod layout;

use layout::Direction;

/// An Área de Trabalho: its monitor and its place in that monitor's list.
pub(crate) type Area = (Output, usize);

/// How long a layout change waits at most for its windows to draw their new size.
const LAYOUT_WAIT: Duration = Duration::from_millis(300);

/// A layout change waiting for the windows it resized to draw their new size: until all have,
/// or its time is up, the screen keeps the old arrangement whole, the commits that draw the
/// new size held by `barrier`.
pub(crate) struct LayoutWait {
    barrier: Barrier,
    /// On the animations' clock, or the monotonic one with the animations off. A second
    /// change during the wait keeps it, so a stream of changes never holds the screen longer.
    deadline: Duration,
    /// The Wayland windows yet to draw their new size, with the serial of the configure that
    /// asks it; `None` for a new window, whose first configure is still to go out.
    awaited: Vec<(WindowElement, Option<Serial>)>,
    /// The surfaces whose commits are held.
    held: Vec<WlSurface>,
    /// The windows of the latest arrangement, to put in their rectangles, each hidden behind
    /// a monóculo or not, and with its Pilha's tab bar or not.
    places: Vec<(WindowElement, bool, bool)>,
}

/// A window's place in a layout.
#[derive(Default)]
struct Tile {
    /// It is in the list of an Área de Trabalho in Tiling.
    listed: Cell<bool>,
    /// The rectangle the layout gave it, in the space; the app may not have drawn that size
    /// yet, or ever.
    rect: Cell<Option<Rectangle<i32, Logical>>>,
    /// The user took it out of a layout with the shortcut (`Some(true)`) or put it in
    /// (`Some(false)`), which outweighs [`WindowElement::floats_alone`].
    floating: Cell<Option<bool>>,
    /// Its rectangle, relative to the window's top left corner where it was put in it: what
    /// shows of a window bigger than its rectangle, and takes clicks.
    clip: Cell<Option<Rectangle<i32, Logical>>>,
    /// Another window of its layout is in monóculo, or of its Pilha is shown: it is neither
    /// drawn nor clicked.
    hidden: Cell<bool>,
    /// It is drawn with the tab bar of its Pilha, which takes the title bar's place, and above
    /// a window without Koema Comp's frame as well. Set as it is put in its rectangle, so it
    /// changes together with the size the app draws.
    tabs: Cell<bool>,
    /// The width of its border, outside its rectangle, when it was put in it; floating, the
    /// width of the border of its Área de Trabalho in Tiling, 0 in one in Floating.
    border: Cell<i32>,
    /// The user drags it with the pointer: it stays under the pointer until dropped.
    dragged: Cell<bool>,
    /// The layout gave it another rectangle, not by the pointer: it glides there once the new
    /// arrangement shows.
    glides: Cell<bool>,
    /// It opened floating and goes to its place (see [`State::centre_opened`]) once its size is
    /// known: a Wayland one's at its first drawing.
    to_centre: Cell<bool>,
    /// Where [`State::centre_opened`] put it: a window still there is part of the cascade a new
    /// one goes on from, one the user moved is not.
    opened_at: Cell<Option<Point<i32, Logical>>>,
    /// What the file's first rule matching it said as it opened; a rule changed later leaves
    /// it as it is.
    rule: Cell<Option<RuleAction>>,
    /// When a rule sent it, as it opened, to an Área de Trabalho not shown.
    sent_by_rule: Cell<Option<std::time::Instant>>,
}

/// The keyboard focus when a Wayland window opened: on an Área de Trabalho in Tiling it enters
/// the layout after the window that had it, once its first commit tells whether it floats
/// alone; sent elsewhere by a rule, it gives the focus back to it.
struct OpensAfter(RefCell<Option<KeyboardFocusTarget>>);

/// The front one of `windows`, given from back to front, to take the focus as the focused one
/// leaves: one that is `hidden` in a Pilha only when no other is left.
pub(crate) fn front_in_sight<'a>(
    windows: impl Iterator<Item = &'a WindowElement>,
    hidden: impl Fn(&WindowElement) -> bool,
) -> Option<WindowElement> {
    let windows: Vec<_> = windows.collect();
    let in_sight = windows.iter().rev().find(|w| !hidden(w));
    in_sight.or(windows.last()).map(|w| (*w).clone())
}

impl WindowElement {
    /// It is in the layout of an Área de Trabalho in Tiling, even while maximised, in tela
    /// cheia or minimised, when it takes no rectangle of it.
    pub fn is_tiled(&self) -> bool {
        self.user_data()
            .get::<Tile>()
            .is_some_and(|tile| tile.listed.get())
    }

    /// The rectangle the layout of its Área de Trabalho gave it; `None` for a window that
    /// takes none now.
    pub fn tile(&self) -> Option<Rectangle<i32, Logical>> {
        self.user_data().get::<Tile>().and_then(|tile| tile.rect.get())
    }

    fn set_tile(&self, listed: bool, rect: Option<Rectangle<i32, Logical>>) {
        if !listed {
            self.frame_in_layout(false);
        }
        let tile = self.user_data().get_or_insert(Tile::default);
        tile.listed.set(listed);
        tile.rect.set(rect);
        // with a new rectangle, the old one is cut to until the window is put in the new one
        if rect.is_none() {
            tile.clip.set(None);
            tile.hidden.set(false);
            tile.tabs.set(false);
        }
    }

    /// It is drawn with the tab bar of its Pilha (see [`Tile::tabs`]).
    pub fn has_tab_bar(&self) -> bool {
        self.user_data().get::<Tile>().is_some_and(|tile| tile.tabs.get())
    }

    /// While it is drawn with its Pilha's tab bar, the rectangle of its layout it was put in,
    /// relative to its top left corner, even when it is smaller: the bar goes across its top.
    pub fn tab_bar_piece(&self) -> Option<Rectangle<i32, Logical>> {
        let tile = self.user_data().get::<Tile>()?;
        tile.clip.get().filter(|_| tile.tabs.get())
    }

    /// A rule sent it to a hidden Área de Trabalho after `asked`, when an activation token was
    /// asked for: the token is the one its app was launched with, which apps activate their
    /// window with as it opens, and must not undo the rule.
    pub(crate) fn sent_by_rule_since(&self, asked: std::time::Instant) -> bool {
        let tile = self.user_data().get::<Tile>();
        tile.and_then(|tile| tile.sent_by_rule.get())
            .is_some_and(|sent| sent >= asked)
    }

    /// The width of its border in a layout, outside its rectangle; none for one a rule ignores.
    pub fn tile_border(&self) -> i32 {
        let tile = self.user_data().get::<Tile>();
        tile.filter(|_| !self.ignored())
            .map_or(0, |tile| tile.border.get())
    }

    /// A rule of the file left it out of Tiling: it always floats, without the border.
    pub(crate) fn ignored(&self) -> bool {
        self.user_data()
            .get::<Tile>()
            .is_some_and(|tile| tile.rule.get() == Some(RuleAction::Ignore))
    }

    /// Another window of its layout is in monóculo, or of its Pilha is shown: it is neither
    /// drawn nor clicked.
    pub fn behind_monocle(&self) -> bool {
        self.user_data()
            .get::<Tile>()
            .is_some_and(|tile| tile.hidden.get())
    }

    /// The rectangle of its layout it is cut to, relative to its top left corner, while it is
    /// bigger than that; popups are not cut.
    pub fn tile_clip(&self) -> Option<Rectangle<i32, Logical>> {
        let whole = Rectangle::from_size(self.geometry().size);
        let clip = self.user_data().get::<Tile>()?.clip.get()?;
        (!clip.contains_rect(whole)).then_some(clip)
    }

    /// It goes into the layout of an Área de Trabalho in Tiling: never when a rule ignores it,
    /// else as the user last chose with the shortcut, or else unless a rule floats it or it
    /// floats alone.
    fn goes_in_layout(&self) -> bool {
        let tile = self.user_data().get::<Tile>();
        let rule = tile.and_then(|tile| tile.rule.get());
        let chosen = tile.and_then(|tile| tile.floating.get());
        match (rule, chosen) {
            (Some(RuleAction::Ignore), _) => false,
            (_, Some(floating)) => !floating,
            (Some(RuleAction::Float), None) => false,
            (None, None) => !self.floats_alone(),
        }
    }
}

impl Workspace {
    /// `window` is in its layout, shown or hidden in a Pilha.
    pub(crate) fn lists(&self, window: &WindowElement) -> bool {
        self.tiled.contains(window) || self.stacks.iter().flatten().any(|w| w == window)
    }

    /// What the Koema Shell is told of `window`, of this Área de Trabalho: whether it floats
    /// out of its layout, its Pilha (0 for none, else one more than its place among the
    /// Pilhas), its place in it and whether it is the one shown. A Pilha is the tabs of its
    /// tab bar (see [`tabbed`](Self::tabbed)).
    pub(crate) fn told_of(&self, window: &WindowElement) -> [u32; 4] {
        let floating = self.mode == WindowMode::Tiling && !self.lists(window);
        let alone = [floating.into(), 0, 0, 1];
        let Some(stack) = self.stack_of(window) else {
            return alone;
        };
        let Some(shown) = self.tiled.iter().find(|w| self.stacks[stack].contains(w)) else {
            return alone;
        };
        let tabs = self.tabbed(shown);
        match tabs.iter().position(|w| w == window) {
            Some(index) if tabs.len() > 1 => [0, stack as u32 + 1, index as u32, (window == shown).into()],
            _ => alone,
        }
    }

    /// The Pilha `window` is in, shown or not.
    fn stack_of(&self, window: &WindowElement) -> Option<usize> {
        self.stacks.iter().position(|stack| stack.contains(window))
    }

    /// The windows of its layout in its order, those of each Pilha in theirs.
    pub(crate) fn unstacked(&self) -> Vec<WindowElement> {
        let stack = |w: &WindowElement| {
            self.stack_of(w)
                .map_or(vec![w.clone()], |i| self.stacks[i].clone())
        };
        self.tiled.iter().flat_map(stack).collect()
    }

    fn minimizes(&self, window: &WindowElement) -> bool {
        self.minimized.iter().any(|(w, _)| w == window)
    }

    /// `window` is in a Pilha whose shown window is another one, still open.
    pub(crate) fn hides_in_stack(&self, window: &WindowElement) -> bool {
        self.stack_of(window).is_some_and(|i| {
            let stack = &self.stacks[i];
            self.tiled
                .iter()
                .any(|w| w != window && w.alive() && stack.contains(w))
        })
    }

    /// The windows of `window`'s Pilha that take its piece, in its order, each with a tab on
    /// its tab bar: `window` and those neither minimised, maximised nor in tela cheia. Just
    /// `window` when it is in none.
    pub(crate) fn tabbed(&self, window: &WindowElement) -> Vec<WindowElement> {
        let Some(index) = self.stack_of(window) else {
            return vec![window.clone()];
        };
        let stack = self.stacks[index].iter();
        stack
            .filter(|w| *w == window || self.takes_piece(w))
            .cloned()
            .collect()
    }

    /// `window`, of a Pilha, would fill its piece: it is not minimised, maximised or in tela
    /// cheia.
    fn takes_piece(&self, window: &WindowElement) -> bool {
        !(self.minimizes(window) || window.is_maximized() || window.is_fullscreen())
    }

    /// The window shown in place of `window`, shown in its Pilha, as it leaves the screen: the
    /// one before it there, or the one after it when it was the first (note 01, §6), passing
    /// over the minimised, maximised and fullscreen ones, as [`tabbed`](Self::tabbed) does.
    /// `None` when it is in none, or no other one takes the piece.
    pub(crate) fn shown_instead(&self, window: &WindowElement) -> Option<WindowElement> {
        let stack = &self.stacks[self.stack_of(window)?];
        let at = stack.iter().position(|w| w == window).unwrap();
        let others = (0..at).rev().chain(at + 1..stack.len());
        others.map(|i| &stack[i]).find(|w| self.takes_piece(w)).cloned()
    }

    /// `window` leaves its layout. Shown in a Pilha, another of it takes its place (see
    /// [`shown_instead`](Self::shown_instead)), else the one before it; a Pilha left with
    /// one window is a window as any other.
    pub(crate) fn unlist(&mut self, window: &WindowElement) {
        let Some(index) = self.stack_of(window) else {
            self.tiled.retain(|w| w != window);
            return;
        };
        let at = self.stacks[index].iter().position(|w| w == window).unwrap();
        let instead = self.shown_instead(window);
        let stack = &mut self.stacks[index];
        stack.remove(at);
        if let Some(place) = self.tiled.iter_mut().find(|w| *w == window) {
            *place = instead.unwrap_or_else(|| stack[at.saturating_sub(1)].clone());
        }
        if stack.len() < 2 {
            self.stacks.remove(index);
        }
    }

    /// `window` was just minimised: shown in a Pilha, another of it is shown instead, and it
    /// stays in the Pilha to come back to it.
    pub(crate) fn minimized_in_stack(&mut self, window: &WindowElement) {
        let Some(instead) = self.shown_instead(window) else {
            return;
        };
        if let Some(place) = self.tiled.iter_mut().find(|w| *w == window) {
            *place = instead;
        }
    }

    /// `window` is back from minimised: in a Pilha whose shown window is minimised, it is
    /// shown; else it comes back hidden there.
    pub(crate) fn unminimized_in_stack(&mut self, window: &WindowElement) {
        let Some(index) = self.stack_of(window) else {
            return;
        };
        let (stack, minimized) = (&self.stacks[index], &self.minimized);
        let place = self.tiled.iter_mut().find(|w| stack.contains(w));
        if let Some(place) = place.filter(|w| minimized.iter().any(|(m, _)| m == &**w)) {
            *place = window.clone();
        }
    }

    /// Moves `window` to the end of the Pilha of `onto`, a window shown in its layout, where it
    /// is shown in its stead; a place left empty goes.
    fn stack_onto(&mut self, window: &WindowElement, onto: &WindowElement) {
        self.unlist(window);
        match self.stack_of(onto) {
            Some(index) => self.stacks[index].push(window.clone()),
            None => self.stacks.push(vec![onto.clone(), window.clone()]),
        }
        if let Some(place) = self.tiled.iter_mut().find(|w| *w == onto) {
            *place = window.clone();
        }
    }
}

impl State {
    /// [`toggle_tiling_in`](Self::toggle_tiling_in) the Área de Trabalho `output` shows.
    pub(crate) fn toggle_tiling_on(&mut self, output: &Output) {
        if let Some(area) = self.area_shown_on(output) {
            self.toggle_tiling_in(&area);
        }
    }

    /// Turns Tiling on in `area`, its windows going into the layout from the front one, which
    /// becomes the main; or off, each going back to where it floated. The windows of a hidden
    /// one get their places there, for when it shows.
    pub(crate) fn toggle_tiling_in(&mut self, area: &Area) {
        let (output, index) = area.clone();
        let shown = self.is_shown(area);
        let on_it = self.windows_in(area);
        let workspaces = self.workspaces.get_mut(&output).unwrap();
        let workspace = &mut workspaces.list[index];
        match workspace.mode {
            WindowMode::Floating => {
                workspace.mode = WindowMode::Tiling;
                // the file's default only for an Área that never had a layout
                workspace
                    .layout
                    .get_or_insert_with(|| self.config.tiling.default_layout.clone());
                // the minimised ones come back into the layout, at its end
                let minimized = workspace.minimized.iter().map(|(w, _)| w.clone());
                let windows: Vec<_> = on_it
                    .into_iter()
                    .rev()
                    .chain(minimized)
                    .filter(|w| w.goes_in_layout())
                    .collect();
                workspace.tiled.clone_from(&windows);
                workspace.stacks.clear();
                for window in &windows {
                    if !shown {
                        // its commits while hidden were not looked at
                        window.on_commit();
                    }
                    // a maximised one keeps the place it floated at before, and goes to its piece
                    self.remember_floating_geometry(window);
                    window.set_maximized_state(false);
                }
            }
            WindowMode::Tiling => {
                workspace.mode = WindowMode::Floating;
                workspace.monocle = None;
                // its Pilhas come apart, each window back where it floated
                let tiled = workspace.unstacked();
                workspace.tiled.clear();
                workspace.stacks.clear();
                // shortcut: turning Tiling off waits for no app, so each window jumps to where
                // it floated before it draws that size; wait as a layout change does if it shows
                let waited = self.layout_wait.as_ref().is_some_and(|wait| {
                    tiled.iter().any(|w| {
                        wait.awaited.iter().any(|(awaited, _)| awaited == w)
                            || w.wl_surface().is_some_and(|s| wait.held.contains(s.as_ref()))
                    })
                });
                // one for the windows of another monitor goes on
                if waited {
                    self.end_layout_wait();
                }
                let origin = self.space.output_geometry(&output).unwrap().loc;
                for window in tiled {
                    if !window.alive() {
                        continue;
                    }
                    window.set_tile(false, None);
                    window.set_tiled_state(None);
                    if shown && on_it.contains(&window) {
                        self.restore(&window, Some(output.clone()));
                        continue;
                    }
                    // one off screen comes back later where it floated, at that size; hidden
                    // with its Área and maximised, it keeps that for when it is unmaximised
                    let workspace = &mut self.workspaces.get_mut(&output).unwrap().list[index];
                    let hidden = workspace.hidden.iter_mut();
                    let hidden = hidden.filter(|(w, _)| !(w.is_maximized() || w.is_fullscreen()));
                    let kept = hidden.chain(&mut workspace.minimized).find(|(w, _)| *w == window);
                    if let (Some((_, location)), Some(saved)) = (kept, floating_geometry(&window)) {
                        *location = saved.loc;
                        window.request_size(origin + saved.loc, Some(saved.size));
                    }
                }
            }
        }
        if !shown {
            return self.arrange_hidden(area);
        }
        self.fit_maximized_windows();
        if let Some(focused) = self.focused_window() {
            self.keep_floating_in_front(&focused);
        }
        self.redraw_queued = true;
    }

    /// `area` gets `layout`: at once in Tiling, and in Flutuante for when Tiling is turned on
    /// in it.
    pub(crate) fn set_tiling_layout_in(
        &mut self,
        area: &Area,
        layout: koema_config::koema_comp::TilingLayout,
    ) {
        let workspace = &mut self.workspaces.get_mut(&area.0).unwrap().list[area.1];
        workspace.layout = Some(layout);
        if workspace.mode == WindowMode::Tiling {
            self.arrange(area);
        }
    }

    /// [`set_tiling_layout_in`](Self::set_tiling_layout_in) for the Área de Trabalho `output`
    /// shows.
    pub(crate) fn set_tiling_layout_on(
        &mut self,
        output: &Output,
        layout: koema_config::koema_comp::TilingLayout,
    ) {
        if let Some(area) = self.area_shown_on(output) {
            self.set_tiling_layout_in(&area, layout);
        }
    }

    /// Gives `area`, if in Tiling, the layout `step` places after its own (before it when
    /// negative), going round.
    pub(crate) fn cycle_tiling_layout(&mut self, area: &Area, step: isize) {
        let workspace = &mut self.workspaces.get_mut(&area.0).unwrap().list[area.1];
        if workspace.mode != WindowMode::Tiling {
            return;
        }
        let custom = &self.config.tiling.layouts;
        workspace.layout = workspace
            .layout
            .as_ref()
            .map(|kind| layout::cycle(kind, custom, step));
        self.arrange(area);
    }

    /// `window` just opened: on an Área de Trabalho in Tiling it enters the layout right after
    /// the window with the keyboard focus, or at the end, unless it floats alone. An X11 one
    /// is known now; a Wayland one at its first commit (see
    /// [`tile_at_first_commit`](Self::tile_at_first_commit)). Called before it takes the focus.
    pub(crate) fn tile_new_window(&mut self, window: &WindowElement) {
        let focused = self.focused_window();
        let tiling = self.output_of(window).and_then(|output| {
            let workspaces = self.workspaces.get(&output)?;
            Some(workspaces.list[workspaces.visible].mode == WindowMode::Tiling)
        });
        // the screen keeps the old arrangement whole until the new one shows: with one already
        // opening, the window focused before both
        let kept = self.kept_focus_look.as_ref().map(|(kept, _)| kept.clone());
        match (tiling, kept.or_else(|| focused.clone())) {
            (Some(true), Some(kept)) => self.kept_focus_look = Some((kept, window.clone())),
            _ => self.release_focus_look(),
        }
        let had = self.keyboard().current_focus();
        if window.toplevel().is_some() {
            window
                .user_data()
                .insert_if_missing(|| OpensAfter(RefCell::new(had)));
            return;
        }
        self.enter_layout(window, had);
        self.arranged_with_new_window();
    }

    /// The first commit of the Wayland `window`, before its first configure: its parent and
    /// size limits are known now, not when it opened.
    pub(crate) fn tile_at_first_commit(&mut self, window: &WindowElement) {
        let had = window.user_data().get::<OpensAfter>().and_then(|a| a.0.take());
        self.enter_layout(window, had);
        self.arranged_with_new_window();
        // the login screen is whole, not a tile
        if self.login_mode {
            self.set_fullscreen(window, true, None);
        }
    }

    /// `window` is drawn focused: it has the keyboard focus, or had it when a window opened
    /// in an Área de Trabalho in Tiling, until the arrangement with that one shows.
    pub(crate) fn looks_activated(&self, window: &WindowElement) -> bool {
        let kept = self.kept_focus_look.as_ref();
        window.is_activated() || kept.is_some_and(|(kept, _)| kept == window)
    }

    /// The window that had the focus before a window opened takes the look of its state.
    pub(crate) fn release_focus_look(&mut self) {
        if self.kept_focus_look.take().is_some() {
            self.redraw_queued = true;
        }
    }

    /// A new window entered a layout, or floats: with no layout change waiting, the new
    /// arrangement already shows.
    fn arranged_with_new_window(&mut self) {
        if self.layout_wait.is_none() {
            self.release_focus_look();
        }
    }

    /// An app's own request to be maximised: nothing for a window of a layout, which only its
    /// user maximises (found on 2026-12-02: a browser that asks for it as
    /// it opens covered the whole layout).
    pub(crate) fn app_asks_maximized(&mut self, window: &WindowElement) {
        // shortcut: the app that asked hears no configure in answer; send one if an app
        // is seen waiting for it
        if !window.is_tiled() {
            self.set_maximized(window, true);
        }
    }

    /// Puts the new `window`, if it goes in one, in the layout of its Área de Trabalho in
    /// Tiling right after the window that `had` the keyboard focus as it opened, or at the end.
    fn enter_layout(&mut self, window: &WindowElement, had: Option<KeyboardFocusTarget>) {
        // in any Modo de Janelas: Tiling turned on later follows it too
        let rule = self.config.tiling.rule_for(&window.class(), &window.title());
        let (action, workspace) = rule.map_or((None, None), |rule| (rule.action, rule.workspace));
        window.user_data().get_or_insert(Tile::default).rule.set(action);
        let Some(output) = self.output_of(window) else {
            return;
        };
        if workspace.is_some_and(|number| self.open_on_workspace(window, &output, number, had.clone())) {
            return;
        }
        let after = match had {
            Some(KeyboardFocusTarget::Window(after)) => Some(after),
            _ => None,
        };
        let laid_out = self.laid_out(&output);
        let workspaces = self.workspaces.get_mut(&output).unwrap();
        let workspace = &mut workspaces.list[workspaces.visible];
        if workspace.mode == WindowMode::Tiling {
            // floating there it has the Área's border too, before any arrangement
            let border = self.config.tiling.border_width as i32;
            window.user_data().get_or_insert(Tile::default).border.set(border);
        }
        // the Área turned to Tiling since it opened, or a menu of an X11 app
        if window.is_override_redirect() || workspace.lists(window) {
            return;
        }
        if workspace.mode != WindowMode::Tiling || !window.goes_in_layout() {
            window
                .user_data()
                .get_or_insert(Tile::default)
                .to_centre
                .set(true);
            self.limit_to_area(window);
            self.centre_opened(window);
            return;
        }
        match after
            .clone()
            .filter(|after| workspace.stack_new_windows && laid_out.contains(after))
        {
            Some(onto) => workspace.stack_onto(window, &onto),
            None => {
                let after = after.and_then(|after| workspace.tiled.iter().position(|w| *w == after));
                let at = after.map_or(workspace.tiled.len(), |index| index + 1);
                workspace.tiled.insert(at, window.clone());
            }
        }
        // one that asked to be maximised as it opened goes to its piece all the same
        window.set_maximized_state(false);
        // it is shown with the others
        workspace.monocle = None;
        self.fit_maximized_windows();
        self.keep_floating_in_front(window);
    }

    /// Sends `window`, just opened on `output` and focused if it took the focus from `had`,
    /// to `output`'s Área de Trabalho `number` (from 1), as a rule of the file says, unless that
    /// is the one shown: it waits there in front, as a window sent there, and the focus goes
    /// back. False when it stays on the one shown: that one is asked, it is the child of a
    /// window (it goes with that one), or the Área is not there.
    fn open_on_workspace(
        &mut self,
        window: &WindowElement,
        output: &Output,
        number: u32,
        had: Option<KeyboardFocusTarget>,
    ) -> bool {
        let workspaces = &self.workspaces[output];
        let index = number as usize - 1;
        if index >= workspaces.list.len() {
            // a rule matching again and again would fill the log
            if !self.missing_workspaces_told.contains(&number) {
                self.missing_workspaces_told.push(number);
                eprintln!(
                    "{}",
                    gettext("Koema Comp: a regra manda a janela para a Área de Trabalho {number}, que não existe; ela abre na Área que está na tela")
                        .replace("{number}", &number.to_string())
                );
            }
            return false;
        }
        if index == workspaces.visible || self.root_of(window) != *window {
            return false;
        }
        let after = workspaces.list[index].active.clone();
        self.put_in_workspace(window, output, index, after);
        // floating there, it goes to its place as the Área shows
        let tile = window.user_data().get_or_insert(Tile::default);
        tile.to_centre.set(!window.is_tiled());
        if self.workspaces[output].list[index].mode == WindowMode::Tiling {
            // as on the Área shown, one that asked to be maximised goes to its piece
            if window.is_tiled() {
                window.set_maximized_state(false);
                // it floated nowhere yet: out of the layout it stays where its piece was, as one
                // opened in the layout of the Área shown
                floating_geometry(window);
            }
        }
        // a Wayland one took the focus before it could be matched; deactivated while in the space
        if self.focused_window().as_ref() == Some(window) {
            let in_space = |w: &WindowElement| self.space.elements().any(|s| s == w);
            let serial = SERIAL_COUNTER.next_serial();
            match had {
                // a Painel gets it back, the window it gives it back to looking active again
                Some(KeyboardFocusTarget::Surface(surface)) => {
                    let before = self.focus_before_layer.clone().filter(in_space);
                    self.focus_window(before, serial);
                    let painel = Some(KeyboardFocusTarget::Surface(surface));
                    self.set_keyboard_focus(painel, serial);
                }
                Some(KeyboardFocusTarget::Window(focused)) if in_space(&focused) => {
                    self.focus_window(Some(focused), serial);
                }
                _ => self.focus_window(None, serial),
            }
        }
        // out of the space it would never be sent its first configure
        if let Some(toplevel) = window.toplevel()
            && !toplevel.is_initial_configure_sent()
        {
            toplevel.send_configure();
        }
        let origin = self.space.output_geometry(output).unwrap().loc;
        let location = self.space.element_location(window).unwrap() - origin;
        // its opening is forgotten off screen, so it is at rest when its Área shows
        self.space.unmap_elem(window);
        let target = &mut self.workspaces.get_mut(output).unwrap().list[index];
        target.hidden.push((window.clone(), location));
        target.active = Some(window.clone());
        let tile = window.user_data().get_or_insert(Tile::default);
        tile.sent_by_rule.set(Some(std::time::Instant::now()));
        true
    }

    /// Puts `window`, which opened floating, where it opens once its size is known, only once:
    /// in the centre of its parent, or of the usable area of the monitor it opened on without
    /// one. One that asks for more than the area is asked for the area, its frame counted, and
    /// one that would hide the window in front goes down and right of that one, while it fits:
    /// the centre again, a little off it if it would cover whole a window the last round put
    /// there (see [`start_of_round`](Self::start_of_round)), when it does not.
    pub(crate) fn centre_opened(&mut self, window: &WindowElement) {
        let Some(tile) = window.user_data().get::<Tile>() else {
            return;
        };
        if !tile.to_centre.get() || window.0.geometry().size.is_empty() {
            return;
        }
        tile.to_centre.set(false);
        // one that opened maximised or in tela cheia fills what that gives it
        if window.is_maximized() || window.is_fullscreen() {
            return;
        }
        // shortcut: one whose Área leaves Tiling, or that enters a layout, before its first
        // drawing is still placed then; clear `to_centre` there if that shows
        let Some(mapped) = self.space.element_location(window) else {
            return;
        };
        // where it was mapped, not where its centre is, which a window bigger than its monitor
        // has on the next one
        let opened_on = self.space.output_under(mapped.to_f64()).next().cloned();
        let opened_on = opened_on.or_else(|| self.output_of(window));
        let parent = self.space.elements().find(|p| window.is_child_of(p));
        let over = parent.and_then(|parent| self.space.element_geometry(parent));
        let over = over.or_else(|| Some(self.usable_area(opened_on.as_ref()?)));
        let Some(over) = over else {
            return;
        };
        let centre = over.loc + over.size.downscale(2);
        // a parent in a small piece must not push its dialog off the monitor
        let output = self.space.output_under(centre.to_f64()).next().cloned();
        let Some(output) = output.or(opened_on) else {
            return;
        };
        let area = self.usable_area(&output);
        let size = window.geometry().size;
        let mut fitted = Size::from((size.w.min(area.size.w), size.h.min(area.size.h)));
        if fitted != size {
            window.request_tile(Rectangle::new(mapped, fitted), false);
            // it keeps what it cannot be made smaller than
            let (least, _) = window.size_limits();
            let bar = size.h - window.0.geometry().size.h;
            fitted = Size::from((fitted.w.max(least.w), fitted.h.max(least.h + bar)));
        }
        // the left or top edge wins when the window is bigger than the area
        let fit = |at: i32, start: i32, room: i32, len: i32| at.min(start + room - len).max(start);
        let centred = |size: Size<i32, Logical>| {
            Point::from((
                fit(centre.x - size.w / 2, area.loc.x, area.size.w, size.w),
                fit(centre.y - size.h / 2, area.loc.y, area.size.h, size.h),
            ))
        };
        let place = centred(fitted);
        let mut at = place;
        if parent.is_none() {
            // a step down and right of the window in front, if this one would cover where its
            // title bar begins, as one the same size does, and fits there whole; else the
            // centre, where a new round of the cascade begins
            let step = Point::from((TITLE_BAR_HEIGHT, TITLE_BAR_HEIGHT));
            let stepped = self.cascade_front(window, &output).map(|front| front + step);
            let stepped = stepped.filter(|at| {
                Rectangle::new(place, fitted).contains(*at) && area.contains_rect(Rectangle::new(*at, fitted))
            });
            at = stepped.unwrap_or_else(|| self.start_of_round(window, &output, area, fitted, place));
        }
        tile.opened_at.set(Some(at));
        self.relocate_window(window, at);
    }

    /// A floating window that Koema Comp placed, and not the person, that a strip reserved since
    /// covers its top (the Ilha came after it) is opened again in what is left, by the same
    /// rule: its title bar is in sight. One the person moved is never touched.
    pub(crate) fn reopen_under_strips(&mut self) {
        let covered: Vec<WindowElement> = (self.space.elements())
            .filter(|window| !window.is_tiled() && !window.is_maximized() && !window.is_fullscreen())
            .filter(|window| {
                let (at, area) = (self.space.element_geometry(window), self.output_of(window));
                let placed = window
                    .user_data()
                    .get::<Tile>()
                    .and_then(|tile| tile.opened_at.get());
                let (Some(at), Some(area)) = (at, area.map(|output| self.usable_area(&output))) else {
                    return false;
                };
                placed == Some(at.loc) && at.loc.y < area.loc.y
            })
            .cloned()
            .collect();
        for window in covered {
            if let Some(tile) = window.user_data().get::<Tile>() {
                tile.to_centre.set(true);
            }
            self.centre_opened(&window);
        }
    }

    /// `other` is a window a new `window` on `output` is placed against: floating and shown on
    /// it, not one with a parent (centred over it) nor one that fills the area.
    fn cascades_with(&self, other: &WindowElement, window: &WindowElement, output: &Output) -> bool {
        other != window
            && !other.is_tiled()
            && !other.is_maximized()
            && !other.is_fullscreen()
            && !other.is_override_redirect()
            && !other.0.geometry().size.is_empty()
            && self.root_of(other) == *other
            && self.output_of(other).as_ref() == Some(output)
    }

    /// The top left corner of the window in front on `output` that a new one cascades from, if
    /// it is where [`centre_opened`](Self::centre_opened) put it: `None` for one the user moved.
    fn cascade_front(&self, window: &WindowElement, output: &Output) -> Option<Point<i32, Logical>> {
        let in_front = (self.space.elements().rev()).find(|w| self.cascades_with(w, window, output))?;
        let at = self.space.element_geometry(in_front)?.loc;
        let tile = in_front.user_data().get::<Tile>()?;
        (tile.opened_at.get() == Some(at)).then_some(at)
    }

    /// Where a window of `size` goes when the cascade has no room for another step and begins a
    /// new round: the centre of `area`, `place`, unless that would cover whole a window where
    /// [`centre_opened`](Self::centre_opened) put it; then half a title bar's height down and
    /// right of it, so that the left and the top of such a window show, and the quarters around
    /// that, when each covers one too. The centre when none fits or none is free of that.
    fn start_of_round(
        &self,
        window: &WindowElement,
        output: &Output,
        area: Rectangle<i32, Logical>,
        size: Size<i32, Logical>,
        place: Point<i32, Logical>,
    ) -> Point<i32, Logical> {
        let covers_whole = |at: Point<i32, Logical>| {
            self.space.elements().any(|w| {
                let geometry = self.space.element_geometry(w);
                let opened_at = w.user_data().get::<Tile>().and_then(|tile| tile.opened_at.get());
                self.cascades_with(w, window, output)
                    && geometry.is_some_and(|g| {
                        opened_at == Some(g.loc) && Rectangle::new(at, size).contains_rect(g)
                    })
            })
        };
        let half = TITLE_BAR_HEIGHT / 2;
        [0, half, half / 2, half + half / 2]
            .into_iter()
            .map(|by| place + Point::from((by, by)))
            .find(|at| area.contains_rect(Rectangle::new(*at, size)) && !covers_whole(*at))
            .unwrap_or(place)
    }

    /// A floating `window` is told, with its first configure, the most it may have: the usable
    /// area of its monitor less its frame, for an app that sizes itself by that to draw within
    /// the area at first (see [`centre_opened`](Self::centre_opened), for one that does not).
    fn limit_to_area(&self, window: &WindowElement) {
        let (Some(toplevel), Some(output)) = (window.toplevel(), self.output_of(window)) else {
            return;
        };
        let bar = pending_title_bar_height(toplevel);
        let most = self.usable_area(&output).size - Size::from((0, bar));
        toplevel.with_pending_state(|state| state.bounds = Some(most));
    }

    /// Shows `window`, of a layout, alone over the whole usable area, hiding the others of the
    /// layout, or shows the layout again; that also with no window, in `area`.
    pub(crate) fn toggle_monocle(&mut self, window: Option<&WindowElement>, area: Option<Area>) {
        let tile = window.and_then(|window| self.tile_of(window));
        let of_tile = tile.as_ref().map(|(area, ..)| area.clone());
        // a window out of the layout shows the layout again only in its own Área
        let own = window.map(|window| self.area_of(window));
        let area = area.filter(|area| own.is_none_or(|own| own.as_ref() == Some(area)));
        let Some(area) = of_tile.or(area) else {
            return;
        };
        let monocle = &mut self.workspaces.get_mut(&area.0).unwrap().list[area.1].monocle;
        *monocle = match (monocle.take(), &tile) {
            (None, Some((_, laid_out, index))) => Some(laid_out[*index].clone()),
            _ => None,
        };
        // the focus, on another window of the layout, goes with it: never on one out of sight
        if let (Some(shown), Some((_, laid_out, _))) = (monocle.clone(), tile) {
            let workspace = &mut self.workspaces.get_mut(&area.0).unwrap().list[area.1];
            let behind =
                |w: &Option<WindowElement>| w.as_ref().is_some_and(|w| *w != shown && laid_out.contains(w));
            if behind(&workspace.active) {
                workspace.active = Some(shown.clone());
            }
            if behind(&self.focused_window()) {
                self.focus_window(Some(shown), SERIAL_COUNTER.next_serial());
            }
        }
        self.arrange(&area);
    }

    /// Shows one window of the layout of the Área de Trabalho `output` shows alone, the focused
    /// one if it is of that layout and else the layout's one in front; or the layout again.
    pub(crate) fn set_monocle_on(&mut self, output: &Output, on: bool) {
        let laid_out = self.laid_out(output);
        let focused = self.focused_window().filter(|w| laid_out.contains(w));
        let front = self.space.elements().rev().find(|w| laid_out.contains(w));
        let window = focused.or(front.cloned()).filter(|_| on);
        let Some(workspaces) = self.workspaces.get_mut(output) else {
            return;
        };
        let monocle = &mut workspaces.list[workspaces.visible].monocle;
        if monocle.is_some() != window.is_some() {
            *monocle = window;
            self.arrange_tiled();
        }
    }

    /// `window` got the keyboard focus: if another window of its layout is in monóculo, it
    /// takes its place there.
    pub(crate) fn monocle_follows_focus(&mut self, window: &WindowElement) {
        let Some(output) = self.output_of(window) else {
            return;
        };
        let laid_out = self.laid_out(&output);
        // a monitor plugged in gets its Áreas de Trabalho after the others show theirs again
        let Some(workspaces) = self.workspaces.get_mut(&output) else {
            return;
        };
        let monocle = &mut workspaces.list[workspaces.visible].monocle;
        // one that left the layout's rectangles ends the monóculo instead
        if monocle
            .as_ref()
            .is_some_and(|m| m != window && laid_out.contains(m))
            && laid_out.contains(window)
        {
            *monocle = Some(window.clone());
            self.arrange_tiled();
        }
    }

    /// Takes `window`, of an Área de Trabalho in Tiling, out of its layout, back to where and
    /// how big it floated, or puts it in the layout right after the layout's window in front,
    /// the one focused last. Nothing for one a rule ignores. One on a hidden Área de Trabalho
    /// gets its place there, for when it shows.
    pub(crate) fn toggle_floating_of(&mut self, window: &WindowElement) {
        let window = window.clone();
        let Some(area) = self.area_of(&window) else {
            return;
        };
        let (output, index) = area.clone();
        let shown = self.is_shown(&area);
        let workspace = &self.workspaces[&output].list[index];
        if workspace.mode != WindowMode::Tiling || window.ignored() {
            return;
        }
        let listed = workspace.lists(&window);
        let on_it = self.windows_in(&area);
        let in_front = on_it.iter().rev().find(|w| workspace.tiled.contains(w)).cloned();
        if listed {
            let workspace = &mut self.workspaces.get_mut(&output).unwrap().list[index];
            workspace.unlist(&window);
            window.set_tile(false, None);
            window.set_tiled_state(None);
            if shown {
                // the monitor of its list: one bigger than its rectangle may have its centre past it
                self.restore(&window, Some(output));
                // one that has no focus (the Koema Shell's request) floats in front of the layout too
                if self.focused_window().as_ref() != Some(&window) {
                    self.space.raise_element(&window, false);
                }
            } else if let Some(at) = workspace.hidden.iter().position(|(w, _)| *w == window) {
                // back where it floated, at that size, in front of the layout
                let (_, mut location) = workspace.hidden.remove(at);
                let origin = self.space.output_geometry(&output).unwrap().loc;
                if let Some(saved) = floating_geometry(&window)
                    && !(window.is_maximized() || window.is_fullscreen())
                {
                    location = saved.loc;
                    window.request_size(origin + saved.loc, Some(saved.size));
                }
                workspace.hidden.push((window.clone(), location));
            }
        } else {
            if !shown {
                // its commits while hidden were not looked at: the size it floats at is its last
                window.on_commit();
            }
            self.remember_floating_geometry(&window);
            let workspace = &mut self.workspaces.get_mut(&output).unwrap().list[index];
            let tiled = &mut workspace.tiled;
            let after = in_front.and_then(|after| tiled.iter().position(|w| *w == after));
            tiled.insert(after.map_or(tiled.len(), |index| index + 1), window.clone());
            // it is shown with the others, as a new window
            workspace.monocle = None;
        }
        let tile = window.user_data().get_or_insert(Tile::default);
        tile.floating.set(Some(listed));
        if !shown {
            return self.arrange_hidden(&area);
        }
        self.fit_maximized_windows();
        self.keep_floating_in_front(&window);
        self.redraw_queued = true;
    }

    /// Raises the windows floating in the Área de Trabalho in Tiling of `window`, focused,
    /// over it, in their order: one of the layout never covers them. Not over one in tela
    /// cheia, which goes in front of the bars only while it is the front window.
    pub(crate) fn keep_floating_in_front(&mut self, window: &WindowElement) {
        if !window.is_tiled() || window.is_fullscreen() {
            return;
        }
        let Some(output) = self.output_of(window) else {
            return;
        };
        for floating in self.windows_on(&output).into_iter().filter(|w| !w.is_tiled()) {
            self.space.raise_element(&floating, false);
            if let (Some(xwm), Some(surface)) = (self.xwm.as_mut(), floating.x11_surface()) {
                let _ = xwm.raise_window(surface);
            }
        }
    }

    /// The Área de Trabalho `output` shows.
    pub(crate) fn area_shown_on(&self, output: &Output) -> Option<Area> {
        Some((output.clone(), self.workspaces.get(output)?.visible))
    }

    pub(crate) fn is_shown(&self, (output, index): &Area) -> bool {
        self.workspaces.get(output).is_some_and(|w| w.visible == *index)
    }

    /// The Área de Trabalho the shortcuts act on (see
    /// [`workspace_output`](Self::workspace_output)).
    pub(crate) fn active_area(&self) -> Option<Area> {
        self.area_shown_on(&self.workspace_output()?)
    }

    /// The Área de Trabalho `window` is on, on screen or hidden with it; none for a minimised
    /// one, which takes no place.
    pub(crate) fn area_of(&self, window: &WindowElement) -> Option<Area> {
        if let Some(output) = self.output_of(window) {
            return self.area_shown_on(&output);
        }
        self.workspaces.iter().find_map(|(output, workspaces)| {
            let mut list = workspaces.list.iter();
            let index = list.position(|w| w.hidden.iter().any(|(h, _)| h == window))?;
            Some((output.clone(), index))
        })
    }

    /// The windows of `area`, on screen or hidden with it, from back to front, but for X11
    /// menus and those closed while hidden.
    fn windows_in(&self, area: &Area) -> Vec<WindowElement> {
        if self.is_shown(area) {
            return self.windows_on(&area.0);
        }
        let hidden = self.workspaces[&area.0].list[area.1].hidden.iter();
        hidden
            .map(|(w, _)| w)
            .filter(|w| w.alive() && !w.is_override_redirect())
            .cloned()
            .collect()
    }

    /// Gives the windows of `area` their rectangles after its layout changed.
    pub(crate) fn arrange(&mut self, area: &Area) {
        if self.is_shown(area) {
            self.arrange_tiled();
        } else {
            self.arrange_hidden(area);
        }
    }

    /// The windows on screen that belong to `output`, from back to front, but for X11 menus.
    fn windows_on(&self, output: &Output) -> Vec<WindowElement> {
        self.space
            .elements()
            .filter(|w| !w.is_override_redirect())
            .filter(|w| self.output_of(w).as_ref() == Some(output))
            .cloned()
            .collect()
    }

    /// The windows that take a rectangle in the layout of the Área de Trabalho `output` shows,
    /// in its order: those of its list on screen, neither maximised nor fullscreen. None when
    /// it floats.
    fn laid_out(&self, output: &Output) -> Vec<WindowElement> {
        let area = self.area_shown_on(output);
        area.map_or_else(Vec::new, |area| self.laid_out_in(&area))
    }

    /// [`laid_out`](Self::laid_out) for `area`, shown or hidden: there, those hidden with it.
    fn laid_out_in(&self, area: &Area) -> Vec<WindowElement> {
        let workspace = &self.workspaces[&area.0].list[area.1];
        if workspace.mode != WindowMode::Tiling {
            return Vec::new();
        }
        let on_it = self.windows_in(area);
        let takes_one = |w: &&WindowElement| on_it.contains(w) && !w.is_maximized() && !w.is_fullscreen();
        workspace.tiled.iter().filter(takes_one).cloned().collect()
    }

    /// The Área de Trabalho of `window`, the windows of the layout it is in and its place among
    /// them; `None` when it takes no rectangle of a layout: it floats, alone or in an Área de
    /// Trabalho in Floating, or is maximised, minimised or hidden in a Pilha.
    fn tile_of(&self, window: &WindowElement) -> Option<(Area, Vec<WindowElement>, usize)> {
        let area = self.area_of(window)?;
        let laid_out = self.laid_out_in(&area);
        let index = laid_out.iter().position(|w| w == window)?;
        Some((area, laid_out, index))
    }

    /// [`tile_of`](Self::tile_of) the focused window, on its monitor.
    fn focused_tile(&self) -> Option<(Output, Vec<WindowElement>, usize)> {
        let ((output, _), laid_out, index) = self.tile_of(&self.focused_window()?)?;
        Some((output, laid_out, index))
    }

    /// The window that gets the focus when the focused `window` leaves its layout, closed or
    /// minimised: shown in a Pilha, the one shown there instead; else the one that takes its
    /// place in the list, or the one before it when it was the last. `None` when `window` has
    /// no focus or takes no rectangle of a layout, or is alone there.
    pub(crate) fn tile_taking_place_of(&self, window: &WindowElement) -> Option<WindowElement> {
        if self.focused_window().as_ref() == Some(window)
            && let Some(output) = self.output_of(window)
            && let Some(workspaces) = self.workspaces.get(&output)
        {
            let workspace = &workspaces.list[workspaces.visible];
            // also maximised or in tela cheia: the front window could be a hidden one of it
            if workspace.tiled.contains(window)
                && let Some(instead) = workspace.shown_instead(window)
            {
                return Some(instead);
            }
        }
        let (_, laid_out, index) = self.focused_tile().filter(|(_, l, i)| l[*i] == *window)?;
        let before = index.checked_sub(1).and_then(|i| laid_out.get(i));
        laid_out.get(index + 1).or(before).cloned()
    }

    /// `window`'s neighbour in `direction` in its layout, if it has one, and their Área.
    fn tile_beside(&self, window: &WindowElement, direction: Direction) -> Option<(Area, WindowElement)> {
        let (area, laid_out, index) = self.tile_of(window)?;
        let kind = self.workspaces[&area.0].list[area.1].layout.clone();
        let to = layout::neighbour(&kind.unwrap_or_default(), laid_out.len(), index, direction)?;
        Some((area, laid_out[to].clone()))
    }

    /// Gives the focus to the focused window's neighbour in `direction` in its layout, which
    /// comes to the front; without one nothing changes.
    pub(crate) fn focus_tile_beside(&mut self, direction: Direction) {
        let focused = self.focused_window();
        if let Some((_, to)) = focused.and_then(|focused| self.tile_beside(&focused, direction)) {
            self.focus_window(Some(to), SERIAL_COUNTER.next_serial());
        }
    }

    /// Swaps `window` with its neighbour in `direction` in the list of its layout, the focus
    /// staying where it is; without one nothing changes.
    pub(crate) fn move_tile(&mut self, window: &WindowElement, direction: Direction) {
        let Some((area, to)) = self.tile_beside(window, direction) else {
            return;
        };
        let tiled = &mut self.workspaces.get_mut(&area.0).unwrap().list[area.1].tiled;
        let place = |window: &WindowElement| tiled.iter().position(|w| w == window).unwrap();
        let (from, to) = (place(window), place(&to));
        tiled.swap(from, to);
        self.arrange(&area);
    }

    /// Stacks `window`, of a layout, with its neighbour in `direction`, as note 01 (§6)
    /// infers Komorebi does: one of the two shown windows goes to the other's Pilha, at its end,
    /// shown there, with the focus if one of the two had it, and a place left empty goes. It goes to a
    /// neighbour before it in the list, or anywhere in the grid and the Pilha para ultrawide; the
    /// neighbour comes to it otherwise; but a window alone always goes to a Pilha beside it.
    /// Without a neighbour nothing changes.
    pub(crate) fn stack_tile(&mut self, window: &WindowElement, direction: Direction) {
        let Some((area, laid_out, index)) = self.tile_of(window) else {
            return;
        };
        let workspace = &mut self.workspaces.get_mut(&area.0).unwrap().list[area.1];
        let kind = workspace.layout.clone().unwrap_or_default();
        let Some(to) = layout::neighbour(&kind, laid_out.len(), index, direction) else {
            return;
        };
        let (focused, neighbour) = (&laid_out[index], &laid_out[to]);
        let goes = match (workspace.stack_of(focused), workspace.stack_of(neighbour)) {
            (Some(_), None) => false,
            (None, Some(_)) => true,
            _ => {
                to < index
                    || matches!(
                        kind,
                        layout::TilingLayout::Grid | layout::TilingLayout::UltrawideVerticalStack
                    )
            }
        };
        let (window, onto) = if goes {
            (focused, neighbour)
        } else {
            (neighbour, focused)
        };
        workspace.stack_onto(window, onto);
        self.stacks_changed(&area, window);
    }

    /// Takes `window`, of a layout, out of its Pilha to a place of its own right after it;
    /// nothing for one alone.
    pub(crate) fn unstack_tile(&mut self, window: &WindowElement) {
        let Some((area, ..)) = self.tile_of(window) else {
            return;
        };
        let workspace = &mut self.workspaces.get_mut(&area.0).unwrap().list[area.1];
        if workspace.stack_of(window).is_none() {
            return;
        }
        let at = workspace.tiled.iter().position(|w| w == window).unwrap();
        workspace.unlist(window);
        workspace.tiled.insert(at + 1, window.clone());
        self.arrange(&area);
    }

    /// Gives each window of each Pilha of `area` a place of its own, in the order of its Pilha.
    pub(crate) fn unstack_all(&mut self, area: &Area) {
        let workspace = &mut self.workspaces.get_mut(&area.0).unwrap().list[area.1];
        if workspace.stacks.is_empty() {
            return;
        }
        workspace.tiled = workspace.unstacked();
        workspace.stacks.clear();
        self.arrange(area);
    }

    /// Puts every window that takes a place in the layout of `area` in one Pilha, in the order
    /// of the list, at the first of their places; a minimised, maximised or fullscreen window
    /// keeps its own. The one shown is the focused one, and nothing changes while the focus is
    /// on a window of `area` out of its layout; with the focus elsewhere, the one the Área
    /// had in front.
    pub(crate) fn stack_all(&mut self, area: &Area) {
        let laid_out = self.laid_out_in(area);
        if laid_out.len() < 2 {
            return;
        }
        let place = |window: &WindowElement| laid_out.iter().position(|w| w == window);
        let focused = self.focused_window();
        let index = match focused.filter(|focused| self.area_of(focused).as_ref() == Some(area)) {
            Some(focused) => place(&focused),
            None => {
                let on_it = self.windows_in(area);
                let active = self.workspaces[&area.0].list[area.1].active.as_ref();
                let front = on_it.iter().rev().find_map(place);
                active.and_then(place).or(front)
            }
        };
        let Some(index) = index else {
            return;
        };
        let workspace = &mut self.workspaces.get_mut(&area.0).unwrap().list[area.1];
        let mut all = Vec::new();
        for shown in &laid_out {
            match workspace.stack_of(shown) {
                Some(stack) => all.extend(workspace.stacks.remove(stack)),
                None => all.push(shown.clone()),
            }
        }
        let first = workspace.tiled.iter().position(|w| *w == laid_out[0]).unwrap();
        workspace.tiled.retain(|w| !laid_out.contains(w));
        workspace.tiled.insert(first, laid_out[index].clone());
        workspace.stacks.push(all);
        self.stacks_changed(area, &laid_out[index]);
    }

    /// Shows the window `step` places after `shown`, the one shown in its Pilha (before it when
    /// negative), going round and passing over the minimised, maximised and fullscreen ones;
    /// nothing for a window alone. It takes the focus if a window of that Pilha had it.
    pub(crate) fn cycle_stack(&mut self, shown: &WindowElement, step: isize) {
        let Some((area, next)) = self.next_in_stack(shown, step) else {
            return;
        };
        self.show_in_stack(&area, &next);
    }

    /// Shows the window `step` places after `shown`, the window shown in its Pilha, as
    /// [`cycle_stack`](Self::cycle_stack) does, and gives it the focus: the wheel over a tab
    /// bar goes round its Pilha so, focused or not.
    pub(crate) fn cycle_stack_of(&mut self, shown: &WindowElement, step: isize) {
        // the focus shows it (see `stack_follows_focus`)
        if let Some((_, next)) = self.next_in_stack(shown, step) {
            self.focus_window(Some(next), SERIAL_COUNTER.next_serial());
        }
    }

    /// The window `step` places after `shown` among those with a tab in its Pilha, going
    /// round, and their Área de Trabalho.
    fn next_in_stack(&self, shown: &WindowElement, step: isize) -> Option<(Area, WindowElement)> {
        let (area, ..) = self.tile_of(shown)?;
        let workspace = &self.workspaces[&area.0].list[area.1];
        let stack = workspace.stack_of(shown)?;
        let stack = &workspace.stacks[stack];
        let at = stack.iter().position(|w| w == shown).unwrap() as isize;
        let len = stack.len() as isize;
        // those with a tab: not a minimised, maximised or fullscreen one
        let tabbed = workspace.tabbed(shown);
        let next = (1..len)
            .map(|i| &stack[(at + step * i).rem_euclid(len) as usize])
            .find(|w| tabbed.contains(w))
            .cloned();
        Some((area, next?))
    }

    /// Swaps `window`, shown in its Pilha, with the one `step` places after it there (before it
    /// when negative), shown still; at either end nothing changes.
    pub(crate) fn move_in_stack(&mut self, window: &WindowElement, step: isize) {
        let Some((area, ..)) = self.tile_of(window) else {
            return;
        };
        let shown = self.is_shown(&area);
        let workspace = &mut self.workspaces.get_mut(&area.0).unwrap().list[area.1];
        let Some(stack) = workspace.stack_of(window) else {
            return;
        };
        let stack = &mut workspace.stacks[stack];
        let at = stack.iter().position(|w| w == window).unwrap();
        if let Some(to) = at.checked_add_signed(step).filter(|to| *to < stack.len()) {
            stack.swap(at, to);
            // its tabs change places
            self.redraw_queued |= shown;
        }
    }

    /// The windows with a tab on the tab bar `window` is drawn with, in the order of its
    /// Pilha; `None` without one. Read where the window is, shown or sliding away; while a
    /// layout change waits, a bar whose Pilha is already gone shows `window` alone.
    pub(crate) fn tabs(&self, window: &WindowElement) -> Option<Vec<WindowElement>> {
        if !window.has_tab_bar() {
            return None;
        }
        let workspace = self.all_workspaces().find(|w| w.lists(window));
        Some(workspace.map_or_else(|| vec![window.clone()], |w| w.tabbed(window)))
    }

    /// Turns on or off, in `area` in Tiling, the mode in which a new window joins the Pilha of
    /// the focused one.
    pub(crate) fn toggle_stack_new_windows(&mut self, area: &Area) {
        let workspace = &mut self.workspaces.get_mut(&area.0).unwrap().list[area.1];
        if workspace.mode == WindowMode::Tiling {
            workspace.stack_new_windows = !workspace.stack_new_windows;
        }
    }

    /// The Pilhas of the layout of `area` changed, `shown` shown in its own: it takes the
    /// monóculo if there is one, and the focus if a window of its Pilha had it; in a hidden
    /// Área, it is the one to have the focus there if one of its Pilha was.
    fn stacks_changed(&mut self, area: &Area, shown: &WindowElement) {
        let workspace = &mut self.workspaces.get_mut(&area.0).unwrap().list[area.1];
        if workspace.monocle.is_some() {
            workspace.monocle = Some(shown.clone());
        }
        let stack = workspace.tabbed(shown);
        let in_it = |window: &Option<WindowElement>| window.as_ref().is_some_and(|w| stack.contains(w));
        if in_it(&workspace.active) {
            workspace.active = Some(shown.clone());
        }
        let focused = self.focused_window();
        if in_it(&focused) && focused.as_ref() != Some(shown) {
            self.focus_window(Some(shown.clone()), SERIAL_COUNTER.next_serial());
        }
        self.arrange(area);
    }

    /// `window` got the keyboard focus: hidden in a Pilha, it is shown there instead, and takes
    /// the monóculo of the one it hides.
    pub(crate) fn stack_follows_focus(&mut self, window: &WindowElement) {
        // a monitor plugged in gets its Áreas de Trabalho after the others show theirs again
        let area = self
            .output_of(window)
            .and_then(|output| self.area_shown_on(&output));
        if let Some(area) = area {
            self.show_in_stack(&area, window);
        }
    }

    /// Shows `window`, hidden in a Pilha of `area`, there instead: it takes the monóculo of
    /// the one it hides, and its focus, now or when a hidden Área shows.
    pub(crate) fn show_in_stack(&mut self, area: &Area, window: &WindowElement) {
        let focused = self.focused_window();
        let workspace = &mut self.workspaces.get_mut(&area.0).unwrap().list[area.1];
        let Some(stack) = workspace.stacks.iter().find(|stack| stack.contains(window)) else {
            return;
        };
        let Some(place) = workspace.tiled.iter_mut().find(|w| stack.contains(w)) else {
            return;
        };
        if *place == *window {
            return;
        }
        if workspace.monocle.as_ref() == Some(place) {
            workspace.monocle = Some(window.clone());
        }
        if workspace.active.as_ref() == Some(place) {
            workspace.active = Some(window.clone());
        }
        let had_focus = focused.as_ref() == Some(place);
        *place = window.clone();
        if had_focus {
            self.focus_window(Some(window.clone()), SERIAL_COUNTER.next_serial());
        }
        self.arrange(area);
    }

    /// Grows `window`, of a layout, by one step on both sides across the `vertical` axis or the
    /// horizontal one, or shrinks it when `grow` is false; a side without a neighbour stays.
    pub(crate) fn resize_tile(&mut self, window: &WindowElement, vertical: bool, grow: bool) {
        let Some((of, laid_out, index)) = self.tile_of(window) else {
            return;
        };
        let area = self.layout_area_in(&of);
        let workspace = &mut self.workspaces.get_mut(&of.0).unwrap().list[of.1];
        let kind = workspace.layout.clone().unwrap_or_default();
        let sides = match vertical {
            true => [Direction::Up, Direction::Down],
            false => [Direction::Left, Direction::Right],
        };
        // a custom layout's horizontal resize is its primary column's, from any window
        let edges = match layout::primary_divide(&kind, laid_out.len()) {
            Some(divide) if !vertical => vec![divide],
            _ => sides.map(|side| (index, side)).to_vec(),
        };
        let step = if grow {
            layout::RESIZE_STEP
        } else {
            -layout::RESIZE_STEP
        };
        let resized = workspace.resized.entry(kind.name().to_owned()).or_default();
        for (index, side) in edges {
            layout::resize(&kind, area, laid_out.len(), resized, index, side, step);
        }
        self.arrange(&of);
    }

    /// The usable area of `output` less the margin of the Área de Trabalho it shows, which its
    /// layout shares out.
    fn layout_area(&self, output: &Output) -> layout::Rect {
        self.layout_area_in(&(output.clone(), self.workspaces[output].visible))
    }

    /// [`layout_area`](Self::layout_area) for the Área de Trabalho `of`, shown or hidden.
    fn layout_area_in(&self, of: &Area) -> layout::Rect {
        let (output, index) = of;
        let area = self.usable_area(output);
        let area = layout::Rect {
            x: area.loc.x,
            y: area.loc.y,
            w: area.size.w,
            h: area.size.h,
        };
        let margin = self.workspaces[output].list[*index].margin;
        layout::within_margin(area, margin.unwrap_or(self.config.tiling.margin) as i32)
    }

    /// The width and colour of `window`'s border in an Área de Trabalho in Tiling: by whether
    /// it is focused, in monóculo, in the layout or floating; `None` elsewhere, maximised or in
    /// tela cheia, for one a rule ignores, and for one entering the layout until it draws itself
    /// there.
    pub(crate) fn tiling_border(&self, window: &WindowElement) -> Option<(i32, [u8; 3])> {
        if window.is_maximized()
            || window.is_fullscreen()
            || window.is_override_redirect()
            || window.ignored()
            || (window.is_tiled() && !window.drawn_tiled())
        {
            return None;
        }
        // also on an Área de Trabalho hidden or sliding away
        let id = self.workspace_of(window)?;
        let workspace = self.all_workspaces().find(|w| w.id == id)?;
        if workspace.mode != WindowMode::Tiling {
            return None;
        }
        let tiling = &self.config.tiling;
        let colour = if !self.looks_activated(window) {
            tiling.border_unfocused
        } else if workspace.monocle.as_ref() == Some(window) {
            tiling.border_monocle
        } else if window.is_tiled() {
            tiling.border_active
        } else {
            tiling.border_floating
        };
        Some((tiling.border_width as i32, colour))
    }

    /// How opaque `window`'s content and title bar are drawn, by `transparent_unfocused`: less
    /// than whole only in a layout, bordered as [`tiling_border`](Self::tiling_border) says,
    /// without the look of the focus and not in monóculo.
    pub(crate) fn tiling_opacity(&self, window: &WindowElement) -> f32 {
        let tiling = &self.config.tiling;
        let see_through = tiling.transparent_unfocused
            && window.is_tiled()
            && !self.looks_activated(window)
            && self.tiling_border(window).is_some()
            && (self.all_workspaces()).all(|workspace| workspace.monocle.as_ref() != Some(window));
        // exactly whole otherwise: the opaque regions and the picture are today's
        if see_through {
            tiling.unfocused_opacity as f32 / 100.0
        } else {
            1.0
        }
    }

    /// Gives each window of every Área de Trabalho shown in Tiling its rectangle of the
    /// usable area, and puts it there once every window whose size changed drew the new one
    /// (see [`LayoutWait`]). A maximised, fullscreen or minimised one keeps its place in the
    /// list and takes no rectangle meanwhile. Changes nothing when nothing changed.
    pub(crate) fn arrange_tiled(&mut self) {
        let mut places = Vec::new();
        let outputs: Vec<Output> = self.space.outputs().cloned().collect();
        let border = self.config.tiling.border_width as i32;
        for output in outputs {
            let Some(workspaces) = self.workspaces.get(&output) else {
                continue;
            };
            let tiling = workspaces.list[workspaces.visible].mode == WindowMode::Tiling;
            // a floating window there has the Área's border too, drawn outside one with no frame
            for window in self.windows_on(&output).iter().filter(|w| !w.is_tiled()) {
                let floating = window.user_data().get_or_insert(Tile::default);
                floating.border.set(if tiling { border } else { 0 });
            }
            if let Some(area) = self.area_shown_on(&output).filter(|_| tiling) {
                self.arrange_area(&area, &mut places);
            }
        }
        match &mut self.layout_wait {
            Some(wait) => wait.places = places,
            None => self.place(places),
        }
    }

    /// Gives the windows of the hidden Área de Trabalho `area` their rectangles at once, as
    /// [`arrange_tiled`](Self::arrange_tiled) does for one shown: none is on screen to wait
    /// for or to glide, and each is where its rectangle is when the Área shows.
    fn arrange_hidden(&mut self, area: &Area) {
        let mut places = Vec::new();
        self.arrange_area(area, &mut places);
        let Some(origin) = self.space.output_geometry(&area.0) else {
            return;
        };
        let workspace = &mut self.workspaces.get_mut(&area.0).unwrap().list[area.1];
        for (window, hidden, tabs) in places {
            let tile = window.user_data().get_or_insert(Tile::default);
            tile.hidden.set(hidden);
            tile.tabs.set(tabs);
            let kept = workspace.hidden.iter_mut().find(|(w, _)| *w == window);
            if let (Some(rect), Some((_, location))) = (tile.rect.get(), kept) {
                *location = rect.loc - origin.loc;
            }
        }
    }

    /// Gives each window of the layout of `area`, in Tiling, its rectangle, and adds to `places`
    /// those to put there, each hidden or not and with its Pilha's tab bar or not. The windows
    /// of an Área shown are waited for and glide.
    fn arrange_area(&mut self, area: &Area, places: &mut Vec<(WindowElement, bool, bool)>) {
        let (output, index) = area.clone();
        let shown_area = self.is_shown(area);
        let border = self.config.tiling.border_width as i32;
        let workspace = &mut self.workspaces.get_mut(&output).unwrap().list[index];
        if workspace.mode != WindowMode::Tiling {
            return;
        }
        for gone in workspace.unstacked().iter().filter(|w| !w.alive()) {
            workspace.unlist(gone);
        }
        let kind = workspace.layout.clone().unwrap_or_default();
        let tiled = workspace.tiled.clone();
        let stacks = workspace.stacks.clone();
        let resized = workspace.resized.get(kind.name()).cloned().unwrap_or_default();
        let laid_out = self.laid_out_in(area);
        // one that takes no rectangle now gets one anew when it comes back
        for window in tiled.iter().filter(|w| !laid_out.contains(w)) {
            window.set_tile(true, None);
        }
        let monocle = &mut self.workspaces.get_mut(&output).unwrap().list[index].monocle;
        // its window closed, was minimised, maximised or taken out of the layout
        if monocle.as_ref().is_some_and(|m| !laid_out.contains(m)) {
            *monocle = None;
        }
        let monocle = monocle.clone();
        let workspace = &self.workspaces[&output].list[index];
        let on_it = self.windows_in(area);
        // a Pilha with two windows or more in its piece shows its tab bar
        let tab_bars: Vec<bool> = laid_out.iter().map(|w| workspace.tabbed(w).len() > 1).collect();
        let area = self.layout_area_in(area);
        let gap = workspace.gap.unwrap_or(self.config.tiling.gap) as i32;
        for ((shown, tile), tabs) in laid_out
            .iter()
            .zip(layout::arrange(&kind, area, laid_out.len(), &resized))
            .zip(tab_bars)
        {
            let tile = match monocle.as_ref() {
                Some(monocle) if monocle == shown => area,
                _ => tile,
            };
            let tile = layout::room(tile, area, gap, border);
            let tile = Rectangle::new((tile.x, tile.y).into(), (tile.w, tile.h).into());
            let behind = monocle.as_ref().is_some_and(|m| m != shown);
            // the others of its Pilha take its rectangle unseen: showing one waits for none
            let stack = stacks.iter().find(|stack| stack.contains(shown));
            for window in stack.map_or(std::slice::from_ref(shown), Vec::as_slice) {
                // a minimised one is neither asked a size nor waited for
                let off_screen = match shown_area {
                    true => self.space.element_location(window).is_none(),
                    false => !on_it.contains(window),
                };
                if off_screen || window.is_maximized() || window.is_fullscreen() {
                    window.set_tile(true, None);
                    continue;
                }
                places.push((window.clone(), behind || window != shown, tabs));
                let entry = window.user_data().get_or_insert(Tile::default);
                entry.border.set(border);
                // a window without Koema Comp's frame gets the tab bar above its content
                if window.tile() == Some(tile) && window.has_tab_bar() == tabs {
                    continue;
                }
                // one coming back hidden, as from minimised, is never drawn over the shown one
                if window != shown && window.tile().is_none() {
                    entry.hidden.set(true);
                }
                // a tab bar that comes or goes alone moves nothing
                entry
                    .glides
                    .set(shown_area && window.tile() != Some(tile) && !self.by_pointer);
                window.set_tile(true, Some(tile));
                window.frame_in_layout(true);
                window.set_tiled_state(Some(tile.size));
                let serial = window.request_tile(tile, tabs);
                match window.toplevel() {
                    _ if !shown_area => {}
                    // X11 has no serial that tells which commit draws the size asked
                    None => self.glide_to_tile(window),
                    Some(toplevel) if serial.is_some() || !toplevel.is_initial_configure_sent() => {
                        self.await_new_size(window, serial);
                    }
                    Some(_) => {}
                }
            }
        }
    }

    /// Puts each window in its rectangle of the layout, shown or hidden behind a monóculo, with
    /// its Pilha's tab bar or not.
    fn place(&mut self, places: Vec<(WindowElement, bool, bool)>) {
        let mut shown_or_hidden = false;
        for (window, hidden, tabs) in places {
            let tile = window.user_data().get_or_insert(Tile::default);
            shown_or_hidden |= tile.hidden.replace(hidden) != hidden;
            if tile.tabs.replace(tabs) != tabs {
                // without Koema Comp's frame, its content moves below the bar or up: an X11 app
                // is told where it is now
                if let Some(at) = self.space.element_location(&window) {
                    self.relocate_window(&window, at);
                }
                self.redraw_queued = true;
            }
            self.glide_to_tile(&window);
        }
        if shown_or_hidden {
            self.redraw_queued = true;
            // the pointer leaves a window hidden from under it
            let pointer = self.pointer_location();
            self.pointer_motion(pointer, InputTime::now());
        }
    }

    /// [`place_in_tile`](Self::place_in_tile) as a new arrangement shows: a window the layout
    /// gave another rectangle glides there from how it is drawn, unless it is not drawn.
    fn glide_to_tile(&mut self, window: &WindowElement) {
        let tile = window.user_data().get::<Tile>();
        let glides = tile.is_some_and(|tile| tile.glides.replace(false) && !tile.hidden.get());
        let before = (self.clock.now().filter(|_| glides)).and_then(|now| self.window_shown(window, now));
        self.place_in_tile(window);
        self.window_glides(window, before);
    }

    /// Puts `window` in its rectangle of the layout at the size it last drew: centred where it
    /// is smaller, at the rectangle's top or left edge where bigger, and cut at its edges.
    fn place_in_tile(&mut self, window: &WindowElement) {
        let (Some(tile), Some(at)) = (window.tile(), self.space.element_location(window)) else {
            return;
        };
        if window
            .user_data()
            .get::<Tile>()
            .is_some_and(|tile| tile.dragged.get())
        {
            return;
        }
        let size = window.geometry().size;
        let offset = Point::from((
            (tile.size.w - size.w).max(0) / 2,
            (tile.size.h - size.h).max(0) / 2,
        ));
        if let Some(cut) = window.user_data().get::<Tile>() {
            cut.clip
                .set(Some(Rectangle::new(Point::default() - offset, tile.size)));
        }
        if at != tile.loc + offset {
            // an X11 app is told its new place
            self.relocate_window(window, tile.loc + offset);
            self.redraw_queued = true;
        }
    }

    /// The user starts dragging `window` with the pointer: one of a layout stays under the
    /// pointer until dropped (see [`tile_dropped`](Self::tile_dropped)).
    pub(crate) fn tile_dragged(&self, window: &WindowElement) {
        if window.tile().is_some() {
            window.user_data().get_or_insert(Tile::default).dragged.set(true);
        }
    }

    /// The user dropped `window`, dragged from `from`, at `at`, or the drag ended otherwise
    /// (`None`): one of a layout dropped on another window of its layout swaps places with it,
    /// and goes back to its place anywhere else.
    pub(crate) fn tile_dropped(
        &mut self,
        window: &WindowElement,
        from: Point<i32, Logical>,
        at: Option<Point<f64, Logical>>,
    ) {
        let Some(tile) = window.user_data().get::<Tile>() else {
            return;
        };
        // one that left the layout while dragged, as when it took a parent, stays where it is
        if !tile.dragged.replace(false) || !window.is_tiled() || window.tile().is_none() {
            return;
        }
        // shortcut: this runs inside the pointer's grab, where feeding the pointer would lock;
        // `place` only feeds it when a monóculo or a Pilha hides or shows a window, which a
        // drop does not; defer the
        // arrangement to an idle callback if a drop ever changes one
        // back on its monitor, so it is still in its layout
        self.relocate_window(window, from);
        let Some(output) = self.output_of(window) else {
            return;
        };
        let target = at.and_then(|at| {
            let laid_out = self.laid_out(&output);
            laid_out.into_iter().find(|w| {
                w != window && !w.behind_monocle() && w.tile().is_some_and(|tile| tile.to_f64().contains(at))
            })
        });
        if let Some(target) = target {
            let workspaces = self.workspaces.get_mut(&output).unwrap();
            let tiled = &mut workspaces.list[workspaces.visible].tiled;
            let place = |window: &WindowElement| tiled.iter().position(|w| w == window);
            if let (Some(from), Some(to)) = (place(window), place(&target)) {
                tiled.swap(from, to);
            }
        }
        self.by_pointer = true;
        self.arrange_tiled();
        self.by_pointer = false;
    }

    /// Under `pos`, between two windows of the layout of the Área de Trabalho shown there, in
    /// the gap and their borders: the window left of it or above it, and its side the divide
    /// is on. None in the grid, which takes no adjustment, nor in monóculo.
    pub(crate) fn divide_under(&self, pos: Point<f64, Logical>) -> Option<(WindowElement, Direction)> {
        // the wallpaper, a Background surface, is under every divide and does not cover it
        if self.front_layer_surface_under(pos).is_some() || self.space.element_under(pos).is_some() {
            return None;
        }
        let output = self.space.output_under(pos).next()?;
        let workspaces = self.workspaces.get(output)?;
        let workspace = &workspaces.list[workspaces.visible];
        if workspace.monocle.is_some() || workspace.layout == Some(layout::TilingLayout::Grid) {
            return None;
        }
        // shortcut: with no gap nor border two windows touch and there is no divide to take;
        // give the divide a few pixels of the windows' edges if that is missed
        let reach = workspace.gap.unwrap_or(self.config.tiling.gap) as i32
            + 2 * self.config.tiling.border_width as i32;
        let laid_out = self.laid_out(output);
        let kind = workspace.layout.clone().unwrap_or_default();
        let tiles: Vec<_> = (laid_out.iter().enumerate())
            .filter_map(|(index, w)| Some((w.tile()?.to_f64(), w, index)))
            .collect();
        let reach = f64::from(reach);
        let across = |tile: &Rectangle<f64, Logical>, x: f64, y: f64| {
            (tile.loc.x..tile.loc.x + tile.size.w).contains(&x)
                && (tile.loc.y..tile.loc.y + tile.size.h).contains(&y)
        };
        tiles.iter().find_map(|(tile, window, index)| {
            let (right, bottom) = (tile.loc.x + tile.size.w, tile.loc.y + tile.size.h);
            tiles.iter().find_map(|(other, _, _)| {
                let beside = other.loc.x > right
                    && other.loc.x <= right + reach
                    && (right..other.loc.x).contains(&pos.x)
                    && across(tile, tile.loc.x, pos.y)
                    && across(other, other.loc.x, pos.y);
                let below = other.loc.y > bottom
                    && other.loc.y <= bottom + reach
                    && (bottom..other.loc.y).contains(&pos.y)
                    && across(tile, pos.x, tile.loc.y)
                    && across(other, pos.x, other.loc.y);
                let side = match (beside, below) {
                    (true, _) => Direction::Right,
                    (_, true) => Direction::Down,
                    _ => return None,
                };
                // in a custom layout only the primary column's divides move
                layout::moves(&kind, laid_out.len(), *index, side).then(|| ((*window).clone(), side))
            })
        })
    }

    /// The side of `window`, of a layout, nearest to `pos` among those with a divide to drag,
    /// that is with a neighbour; none in the grid, which takes no adjustment, in monóculo, for
    /// a window alone or taking no rectangle.
    pub(crate) fn divide_beside(
        &self,
        window: &WindowElement,
        pos: Point<f64, Logical>,
    ) -> Option<Direction> {
        let output = self.output_of(window)?;
        let laid_out = self.laid_out(&output);
        let index = laid_out.iter().position(|w| w == window)?;
        let workspaces = &self.workspaces[&output];
        let workspace = &workspaces.list[workspaces.visible];
        let kind = workspace.layout.clone().unwrap_or_default();
        if workspace.monocle.is_some() {
            return None;
        }
        let tile = window.tile()?.to_f64();
        let distance = |side: &Direction| match side {
            Direction::Left => pos.x - tile.loc.x,
            Direction::Right => tile.loc.x + tile.size.w - pos.x,
            Direction::Up => pos.y - tile.loc.y,
            Direction::Down => tile.loc.y + tile.size.h - pos.y,
        };
        [Direction::Left, Direction::Down, Direction::Up, Direction::Right]
            .into_iter()
            .filter(|&side| layout::moves(&kind, laid_out.len(), index, side))
            .min_by(|a, b| distance(a).abs().total_cmp(&distance(b).abs()))
    }

    /// Starts dragging the divide on the `side` of `window`, in its layout, with the pointer;
    /// with no side, the press is only swallowed.
    pub(crate) fn start_divide(
        &mut self,
        window: WindowElement,
        side: Option<Direction>,
        start_data: GrabStartData<State>,
        serial: Serial,
    ) {
        let (Some(output), Some(initial_window_location)) =
            (self.output_of(&window), self.space.element_location(&window))
        else {
            return;
        };
        let workspaces = &self.workspaces[&output];
        // every layout's: a new layout during the drag starts from its own
        let from = workspaces.list[workspaces.visible].resized.clone();
        let grab = MoveSurfaceGrab {
            start_data,
            window,
            initial_window_location,
            divide: Some((side, from)),
            released_at: None,
        };
        let pointer = self.seat.get_pointer().unwrap();
        pointer.set_grab(self, grab, serial, Focus::Clear);
    }

    /// The divide on the `side` of `window` in its layout was dragged `by` pixels from where
    /// it was with the adjustments `from`, every layout's: both windows beside it take the
    /// change, as far as the tenth of the area each keeps lets them.
    pub(crate) fn drag_divide(&mut self, window: &WindowElement, side: Direction, from: &Resized, by: i32) {
        let Some(output) = self.output_of(window) else {
            return;
        };
        let laid_out = self.laid_out(&output);
        let Some(index) = laid_out.iter().position(|w| w == window) else {
            return;
        };
        let area = self.layout_area(&output);
        let workspaces = self.workspaces.get_mut(&output).unwrap();
        let workspace = &mut workspaces.list[workspaces.visible];
        let kind = workspace.layout.clone().unwrap_or_default();
        workspace.resized.clone_from(from);
        // a divide moves half of what an edge is moved
        layout::resize(
            &kind,
            area,
            laid_out.len(),
            workspace.resized.entry(kind.name().to_owned()).or_default(),
            index,
            side,
            2 * by,
        );
        self.by_pointer = true;
        self.arrange_tiled();
        self.by_pointer = false;
    }

    /// `window` goes to the Área de Trabalho at `index` of `output`, leaving any layout it was
    /// in: into its layout right after `after`, or at the end, when it is in Tiling and the
    /// window goes in a layout; else back where and how big it floated.
    pub(crate) fn put_in_workspace(
        &mut self,
        window: &WindowElement,
        output: &Output,
        index: usize,
        after: Option<WindowElement>,
    ) {
        let was_tiled = window.is_tiled();
        for workspace in self.workspaces.values_mut().flat_map(|w| &mut w.list) {
            workspace.unlist(window);
            if workspace.monocle.as_ref() == Some(window) {
                workspace.monocle = None;
            }
        }
        let tiling = self.workspaces[output].list[index].mode == WindowMode::Tiling;
        if tiling && !window.is_override_redirect() && window.goes_in_layout() {
            self.remember_floating_geometry(window);
            let workspace = &mut self.workspaces.get_mut(output).unwrap().list[index];
            let after = after.and_then(|after| workspace.tiled.iter().position(|w| *w == after));
            let at = after.map_or(workspace.tiled.len(), |index| index + 1);
            workspace.tiled.insert(at, window.clone());
            // it is shown with the others, as a new window
            workspace.monocle = None;
            if !was_tiled {
                window.set_tile(true, None);
            }
        } else if was_tiled {
            window.set_tile(false, None);
            window.set_tiled_state(None);
            let origin = self.space.output_geometry(output).unwrap().loc;
            let workspace = &mut self.workspaces.get_mut(output).unwrap().list[index];
            let mut kept = workspace.hidden.iter_mut().chain(&mut workspace.minimized);
            match kept.find(|(w, _)| w == window) {
                // one off screen comes back later where it floated, at that size; maximised it
                // keeps that for when it is unmaximised
                Some(_) if window.is_maximized() || window.is_fullscreen() => {}
                Some((_, location)) => {
                    if let Some(saved) = floating_geometry(window) {
                        *location = saved.loc;
                        window.request_size(origin + saved.loc, Some(saved.size));
                    }
                }
                None => self.restore(window, Some(output.clone())),
            }
        }
    }

    /// `window` closed or, X11, was unmapped, which makes it a new window if mapped again: it
    /// leaves the list of its layout.
    pub(crate) fn leave_layout(&mut self, window: &WindowElement) {
        let parked = self.parked.iter_mut().map(|(workspace, _)| workspace);
        for workspace in self
            .workspaces
            .values_mut()
            .flat_map(|w| &mut w.list)
            .chain(parked)
        {
            workspace.unlist(window);
        }
        window.set_tile(false, None);
    }

    /// `window` is in a Pilha whose shown window is another one, still open.
    pub(crate) fn hidden_in_stack(&self, window: &WindowElement) -> bool {
        self.all_workspaces().any(|w| w.hides_in_stack(window))
    }

    /// The window of the layout of the Área de Trabalho `output` shows that is in front, the
    /// one focused last.
    pub(crate) fn front_tile(&self, output: &Output) -> Option<WindowElement> {
        let workspaces = self.workspaces.get(output)?;
        let tiled = &workspaces.list[workspaces.visible].tiled;
        self.space.elements().rev().find(|w| tiled.contains(w)).cloned()
    }

    /// `window` drew: in a layout, it goes in its rectangle again at its new size, unless a
    /// layout change is waiting, which puts it there when it ends; an X11 one, which a layout
    /// change puts in its new rectangle at once, goes there now. One that opened floating alone
    /// goes to its centre at its first drawing.
    pub(crate) fn tile_committed(&mut self, window: &WindowElement) {
        self.centre_opened(window);
        if self.layout_wait.is_none() || window.toplevel().is_none() {
            self.place_in_tile(window);
        }
    }

    /// The layout change going on waits for `window` to draw the size asked by the configure
    /// `serial`, or by its first one; one starts if none is going on.
    fn await_new_size(&mut self, window: &WindowElement, serial: Option<Serial>) {
        if self.layout_wait.is_none() {
            let deadline = self.clock.now().unwrap_or_else(monotonic_now) + LAYOUT_WAIT;
            if let Some(handle) = &self.loop_handle {
                // it only wakes the loop until the deadline: `after_dispatch` ends the wait
                let wake = move |_, _: &mut (), state: &mut State| match deadline
                    .checked_sub(state.clock.now().unwrap_or_else(monotonic_now))
                {
                    Some(left) if !left.is_zero() => TimeoutAction::ToDuration(left),
                    _ => TimeoutAction::Drop,
                };
                let _ = handle.insert_source(Timer::from_duration(LAYOUT_WAIT), wake);
            }
            self.layout_wait = Some(LayoutWait {
                barrier: Barrier::new(false),
                deadline,
                awaited: Vec::new(),
                held: Vec::new(),
                places: Vec::new(),
            });
        }
        let wait = self.layout_wait.as_mut().unwrap();
        match wait.awaited.iter_mut().find(|(w, _)| w == window) {
            Some((_, awaited)) => *awaited = serial,
            None => wait.awaited.push((window.clone(), serial)),
        }
    }

    /// Before a commit of `surface` applies: the one that draws the size a layout change waits
    /// for is held until the wait ends, and the surface's later ones behind it, so the old
    /// arrangement stays on screen whole.
    pub(crate) fn hold_layout_commit(&mut self, surface: &WlSurface) {
        let Some(wait) = &mut self.layout_wait else {
            return;
        };
        let Some(index) = wait
            .awaited
            .iter()
            .position(|(w, _)| w.wl_surface().as_deref() == Some(surface))
        else {
            return;
        };
        let acked = with_states(surface, |states| {
            let role = states.data_map.get::<XdgToplevelSurfaceData>()?.lock().unwrap();
            role.last_acked.as_ref().map(|configure| configure.serial)
        });
        // a later configure, as a focus change sends, asks the new size too
        let wanted = wait.awaited[index].1;
        if !acked.is_some_and(|acked| wanted.is_none_or(|wanted| acked >= wanted)) {
            return;
        }
        wait.awaited.swap_remove(index);
        add_blocker(surface, wait.barrier.clone());
        if !wait.held.contains(surface) {
            wait.held.push(surface.clone());
        }
    }

    /// Ends the layout change going on once every window it waits for drew its new size,
    /// closed or left the screen, or its time is up.
    pub(crate) fn end_layout_wait_when_due(&mut self) {
        let now = self.clock.now().unwrap_or_else(monotonic_now);
        let Some(wait) = &mut self.layout_wait else {
            return;
        };
        // nor for one minimised or otherwise gone from the screen since it was asked a size
        let space = &self.space;
        wait.awaited
            .retain(|(w, _)| w.alive() && space.element_location(w).is_some());
        if wait.awaited.is_empty() || now >= wait.deadline {
            self.end_layout_wait();
        }
    }

    /// Shows the arrangement the layout change going on waits to show: each window at its
    /// place, with the commits held applied in the same frame.
    pub(crate) fn end_layout_wait(&mut self) {
        let Some(wait) = self.layout_wait.take() else {
            return;
        };
        // for manual runs: how long the screen kept the old arrangement, and how many
        // windows are shown without having drawn their new size
        if std::env::var_os("KOEMA_COMP_DEBUG_FRAMES").is_some() {
            let now = self.clock.now().unwrap_or_else(monotonic_now);
            let waited = LAYOUT_WAIT.saturating_sub(wait.deadline.saturating_sub(now));
            let silent = wait.awaited.iter().filter(|(w, _)| w.alive()).count();
            eprintln!(
                "Koema Comp: espera do layout: {:.1} ms, {silent} janelas sem responder",
                waited.as_secs_f64() * 1000.0
            );
        }
        self.place(wait.places);
        self.release_focus_look();
        // what was held shows now, though no client may be talking
        self.redraw_queued |= !wait.held.is_empty();
        wait.barrier.signal();
        let display = self.display_handle.clone();
        for surface in wait.held {
            if let Some(client) = surface.client() {
                self.client_compositor_state(&client)
                    .blocker_cleared(self, &display);
            }
        }
    }
}
