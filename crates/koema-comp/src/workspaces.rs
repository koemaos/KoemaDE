//! Áreas de Trabalho: each monitor has its own ordered list and shows one at a time.
//!
//! The space holds the windows of every visible Área de Trabalho, so drawing, input and frame
//! callbacks only ever see those. A mapped window belongs to the visible Área de Trabalho of
//! the monitor its parent-most window belongs to; a hidden Área de Trabalho keeps its windows
//! out of the space, each at its place relative to the monitor. Minimised windows are kept
//! the same way by their Área de Trabalho, shown or hidden.

use std::sync::atomic::{AtomicU64, Ordering};

use smithay::{
    backend::input::InputTime,
    output::Output,
    utils::{IsAlive, Logical, Point, SERIAL_COUNTER, Size},
};

use koema_config::koema_comp::{MonitorId, TilingLayout};

use crate::{
    arrangement::monitor_id,
    focus::KeyboardFocusTarget,
    state::State,
    tiling::{Area, front_in_sight},
    window::WindowElement,
};

mod minimize;

/// How an Área de Trabalho places its windows.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum WindowMode {
    /// The user places and sizes each window.
    #[default]
    Floating,
    /// A layout gives each window its rectangle, with no overlap.
    Tiling,
}

/// Which Área de Trabalho one is, the same while it lives, on whatever monitor it goes to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WorkspaceId(u64);

impl WorkspaceId {
    /// It in the socket's queries and commands.
    pub fn number(self) -> u64 {
        self.0
    }
}

impl Default for WorkspaceId {
    /// A new one, never given before.
    fn default() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        Self(NEXT.fetch_add(1, Ordering::Relaxed))
    }
}

/// How far the user moved each edge of each place of a layout, one set for each layout, by
/// [`TilingLayout`]'s name (see [`crate::tiling::layout::resize`]).
pub(crate) type Resized = std::collections::HashMap<String, Vec<[i32; 4]>>;

/// An Área de Trabalho as "mostrar a área de trabalho" found it.
#[derive(Debug)]
pub(crate) struct ShownDesktop {
    /// The windows it minimised, from back to front, and the one that had the keyboard.
    windows: Vec<WindowElement>,
    focus: Option<WindowElement>,
    /// The minimised windows right after: any other list now, and something changed since.
    minimized: Vec<WindowElement>,
    /// The layout's windows, for each Pilha to show the one it showed, and the monóculo.
    tiled: Vec<WindowElement>,
    monocle: Option<WindowElement>,
}

/// An Área de Trabalho.
#[derive(Debug, Default)]
pub struct Workspace {
    pub id: WorkspaceId,
    pub mode: WindowMode,
    /// Its Tiling layout, kept while it floats; `None` until Tiling is first turned on in it.
    pub layout: Option<TilingLayout>,
    /// In Tiling, its windows in the layout's order, the first the main one, shown, hidden or
    /// minimised; empty in Floating.
    pub(crate) tiled: Vec<WindowElement>,
    /// In Tiling, its Pilhas: the windows of each place of its layout that holds more than one,
    /// in their order; the one shown is the one in `tiled`, the others neither drawn nor clicked.
    pub(crate) stacks: Vec<Vec<WindowElement>>,
    /// In Tiling, a new window that goes in its layout joins the Pilha of the focused window
    /// instead of taking a place of its own.
    pub(crate) stack_new_windows: bool,
    /// In Tiling, the window of its layout shown alone over the whole usable area, in
    /// monóculo, the others of the layout keeping their rectangles unseen; `None` when off.
    pub(crate) monocle: Option<WindowElement>,
    /// Its resizes, kept with the place and not with the window there, while it floats too.
    pub(crate) resized: Resized,
    /// In Tiling, the gap between its windows and their margin, in logical pixels, when set for
    /// it alone; `None` follows `koema-comp.toml`.
    pub gap: Option<u32>,
    pub margin: Option<u32>,
    /// While hidden, its windows from back to front, each at its location relative to the
    /// monitor. Empty while visible: the space holds them.
    pub(crate) hidden: Vec<(WindowElement, Point<i32, Logical>)>,
    /// While hidden, the window that had the keyboard focus when it was hidden, if any.
    pub(crate) active: Option<WindowElement>,
    /// Its minimised windows, visible or not, in the order they were minimised, each at its
    /// location relative to the monitor; they are never in the space.
    pub(crate) minimized: Vec<(WindowElement, Point<i32, Logical>)>,
    /// What "mostrar a área de trabalho" minimised here, to bring back when it is asked again.
    pub(crate) shown_desktop: Option<ShownDesktop>,
    /// The monitor it was on when that monitor went away: it goes back there when the
    /// monitor comes back.
    home: Option<Home>,
}

#[derive(Debug)]
struct Home {
    monitor: MonitorId,
    /// It was the one that monitor showed.
    shown: bool,
}

impl Workspace {
    fn is_from(&self, monitor: &MonitorId) -> bool {
        self.home.as_ref().is_some_and(|home| &home.monitor == monitor)
    }

    /// Moves its hidden and minimised windows from a monitor of size `from` to one of size
    /// `to`, each centre at the same place relative to the monitor, as sending a window to
    /// another monitor does: it stays on the monitor it belongs to.
    fn rescale(&mut self, from: Size<i32, Logical>, to: Size<i32, Logical>) {
        for (window, location) in self.hidden.iter_mut().chain(&mut self.minimized) {
            let centre = *location + window.geometry().size.downscale(2);
            let moved = Point::from((centre.x * to.w / from.w.max(1), centre.y * to.h / from.h.max(1)));
            *location = *location + moved - centre;
            // a window wider than the new monitor keeps its centre but not its title bar there
            *location = crate::state::inside(
                *location,
                window.geometry().size,
                smithay::utils::Rectangle::from_size(to),
            );
        }
    }
}

/// A monitor's Áreas de Trabalho in order, and the one it shows. Moving a whole Área de
/// Trabalho to another monitor is moving it between two of these `list`s while it is hidden.
#[derive(Debug)]
pub struct Workspaces {
    pub list: Vec<Workspace>,
    pub visible: usize,
}

/// `window` and, of `windows`, its parents and children: those under the same window at the
/// top of its parents.
fn family_among<'a>(
    windows: impl Iterator<Item = &'a WindowElement> + Clone,
    window: &WindowElement,
) -> Vec<WindowElement> {
    let root = |window: &WindowElement| {
        let mut root = window.clone();
        // an X11 app may make two windows each other's parent
        for _ in 0..16 {
            match windows.clone().find(|w| root.is_child_of(w)) {
                Some(parent) => root = parent.clone(),
                None => break,
            }
        }
        root
    };
    let top = root(window);
    windows.clone().filter(|w| root(w) == top).cloned().collect()
}

impl State {
    /// Creates an Área de Trabalho after `area`: after the one its monitor shows, it is shown;
    /// after a hidden one, the screen and the focus stay.
    pub(crate) fn new_workspace_after(&mut self, (output, index): &Area, time: InputTime) {
        let workspaces = self.workspaces.get_mut(output).unwrap();
        if workspaces.visible == *index {
            return self.new_workspace_on(output, time);
        }
        workspaces.list.insert(index + 1, Workspace::default());
        if *index < workspaces.visible {
            workspaces.visible += 1;
        }
        // the Áreas move in the list: whatever slides stops
        self.slides.remove(output);
    }

    /// Creates an Área de Trabalho on `output` after the one it shows, and shows it.
    pub(crate) fn new_workspace_on(&mut self, output: &Output, time: InputTime) {
        self.hide_workspace(output);
        let workspaces = self.workspaces.get_mut(output).unwrap();
        let from = workspaces.visible;
        workspaces.visible += 1;
        workspaces.list.insert(workspaces.visible, Workspace::default());
        self.show_workspace(output, time);
        self.workspace_slides(output, from, from + 1, &[]);
    }

    /// Shows the Área de Trabalho `step` places after the current one (before it when
    /// negative); past the first or the last nothing changes.
    pub(crate) fn switch_workspace(&mut self, step: isize, time: InputTime) {
        let Some(output) = self.workspace_output() else {
            return;
        };
        if let Some(to) = self.neighbour(&output, step) {
            self.show_workspace_at(&output, to, time);
        }
    }

    /// Shows `output`'s Área de Trabalho at `index`, which must exist.
    pub(crate) fn show_workspace_at(&mut self, output: &Output, index: usize, time: InputTime) {
        let from = self.workspaces[output].visible;
        if from == index {
            return;
        }
        self.hide_workspace(output);
        self.workspaces.get_mut(output).unwrap().visible = index;
        self.show_workspace(output, time);
        self.workspace_slides(output, from, index, &[]);
    }

    /// Moves `window`, with its parents and children, to the Área de Trabalho `step` places
    /// after the current one (before it when negative), in front there, and shows that one when
    /// `follow`; past the first or the last nothing changes.
    pub(crate) fn move_to_workspace(
        &mut self,
        window: &WindowElement,
        step: isize,
        follow: bool,
        time: InputTime,
    ) {
        if let Some((from, minimized)) = self.kept_in(window) {
            // one off screen steps from its own Área de Trabalho, and stays as it is
            let len = self.workspaces[&from.0].list.len();
            let Some(index) = from.1.checked_add_signed(step).filter(|index| *index < len) else {
                return;
            };
            let to = (from.0.clone(), index);
            self.move_kept(window, &from, &to);
            if minimized {
                // the screen goes with it all the same
            } else if !self.is_shown(&to) {
                self.workspaces.get_mut(&to.0).unwrap().list[index].active = Some(window.clone());
            } else if follow {
                self.activate_window(window);
            }
            if follow {
                self.show_workspace_at(&to.0, index, time);
            }
            return;
        }
        let root = self.root_of(window);
        let Some(output) = self.output_of(&root) else {
            return;
        };
        let Some(to) = self.neighbour(&output, step) else {
            return;
        };
        let family: Vec<WindowElement> = self
            .space
            .elements()
            .filter(|w| self.root_of(w) == root)
            .cloned()
            .collect();
        // into the layout there after the window focused there last, or out of this one
        let after = self.workspaces[&output].list[to].active.clone();
        let from = &self.workspaces[&output].list[self.workspaces[&output].visible];
        let instead = from
            .tiled
            .contains(&root)
            .then(|| from.shown_instead(&root))
            .flatten();
        for member in &family {
            self.put_in_workspace(member, &output, to, after.clone());
        }
        let focused = self.focused_window();
        self.hide_workspace(&output);
        let workspaces = self.workspaces.get_mut(&output).unwrap();
        let from = &mut workspaces.list[workspaces.visible];
        let (moved, stay): (Vec<_>, _) = from.hidden.drain(..).partition(|(w, _)| family.contains(w));
        // what is left in front becomes active, as when a window closes; but the one shown in
        // its Pilha instead, rather than a hidden one of it in front
        let front = front_in_sight(stay.iter().map(|(w, _)| w), |w| from.hides_in_stack(w));
        // a window that was not the focused one (a command's) leaves the focus where it is
        let focused = focused.filter(|focused| stay.iter().any(|(w, _)| w == focused));
        from.active = focused.or(instead).or(front);
        from.hidden = stay;
        let target = &mut workspaces.list[to];
        target.hidden.extend(moved);
        target.active = Some(window.clone());
        let shown = workspaces.visible;
        if follow {
            workspaces.visible = to;
        }
        self.show_workspace(&output, time);
        if follow {
            self.workspace_slides(&output, shown, to, &family);
        }
    }

    /// Where `window` is kept off screen: its Área de Trabalho, and whether minimised there or
    /// else hidden with it. None for one on screen, or kept while there is no monitor.
    pub(crate) fn kept_in(&self, window: &WindowElement) -> Option<(Area, bool)> {
        self.workspaces.iter().find_map(|(output, workspaces)| {
            let mut list = workspaces.list.iter().enumerate();
            list.find_map(|(index, workspace)| {
                let has =
                    |kept: &[(WindowElement, Point<i32, Logical>)]| kept.iter().any(|(w, _)| w == window);
                let minimized = has(&workspace.minimized);
                (minimized || has(&workspace.hidden)).then(|| ((output.clone(), index), minimized))
            })
        })
    }

    /// Moves `window`, kept off screen in `from`, to the Área de Trabalho `to`, as it is:
    /// minimised still, or in front of the windows hidden with `to`, or on screen behind the
    /// focused window when `to` is shown. One hidden with its Área takes along its parents and
    /// children hidden with it. Each centre keeps its place relative to the monitor, and each
    /// goes into the layout there, or out of the one it was in, as a window sent there.
    pub(crate) fn move_kept(&mut self, window: &WindowElement, from: &Area, to: &Area) {
        let size = |output: &Output| self.space.output_geometry(output).map(|geometry| geometry.size);
        let (Some(before), Some(after)) = (size(&from.0), size(&to.0)) else {
            return;
        };
        let origin = self.space.output_geometry(&to.0).unwrap().loc;
        let shown = self.is_shown(to);
        let source = &mut self.workspaces.get_mut(&from.0).unwrap().list[from.1];
        let minimized = source.minimized.iter().any(|(w, _)| w == window);
        let family = match minimized {
            true => vec![window.clone()],
            false => family_among(source.hidden.iter().map(|(w, _)| w), window),
        };
        let kept = if minimized {
            &mut source.minimized
        } else {
            &mut source.hidden
        };
        let (moved, stay) = std::mem::take(kept)
            .into_iter()
            .partition::<Vec<_>, _>(|(w, _)| family.contains(w));
        *kept = stay;
        // into the layout there after the window in front, the one focused last
        let target = &self.workspaces[&to.0].list[to.1];
        let in_front = match shown {
            true => self.front_tile(&to.0),
            false => target.active.clone(),
        };
        for (member, mut location) in moved {
            let centre = location + member.geometry().size.downscale(2);
            let there = Point::from((
                centre.x * after.w / before.w.max(1),
                centre.y * after.h / before.h.max(1),
            ));
            location = location + there - centre;
            let target = &mut self.workspaces.get_mut(&to.0).unwrap().list[to.1];
            if minimized {
                target.minimized.push((member.clone(), location));
            } else if !shown {
                target.hidden.push((member.clone(), location));
            } else {
                // its commits while hidden were not looked at
                member.on_commit();
                self.space.map_element(member.clone(), origin + location, false);
                self.relocate_window(&member, origin + location);
            }
            self.put_in_workspace(&member, &to.0, to.1, in_front.clone());
        }
        // what is left in front becomes active there, as when a window closes
        let source = &mut self.workspaces.get_mut(&from.0).unwrap().list[from.1];
        if source
            .active
            .as_ref()
            .is_some_and(|active| family.contains(active))
        {
            let hidden = source.hidden.iter().map(|(w, _)| w);
            source.active = front_in_sight(hidden, |w| source.hides_in_stack(w));
        }
        self.arrange(from);
        if !shown {
            return self.arrange(to);
        }
        self.fit_maximized_windows();
        if let Some(focused) = self.focused_window() {
            self.space.raise_element(&focused, true);
            self.keep_floating_in_front(&focused);
        }
        self.redraw_queued = true;
        // the pointer focus goes to a window that came under the pointer
        let pointer = self.pointer_location();
        self.pointer_motion(pointer, InputTime::now());
    }

    /// Maximises `window`, kept off screen in `area`, or restores it, for when it comes back:
    /// it is asked the size now, and one hidden with its Área de Trabalho is in place when
    /// that one shows.
    pub(crate) fn set_kept_maximized(&mut self, window: &WindowElement, area: &Area, maximized: bool) {
        let (output, index) = area;
        let Some(origin) = self.space.output_geometry(output).map(|geometry| geometry.loc) else {
            return;
        };
        if maximized == window.is_maximized() {
            return;
        }
        // its commits while hidden were not looked at: the size it floats at is its last
        window.on_commit();
        let mut place = None;
        if maximized {
            self.remember_floating_geometry(window);
            window.set_maximized_state(true);
            let usable = self.usable_area(output);
            // it is put over the usable area as it comes back to the screen
            window.request_area(usable, output);
        } else {
            window.set_maximized_state(false);
            // one in a layout goes back to its rectangle
            if !window.is_tiled()
                && let Some(saved) = crate::state::floating_geometry(window)
            {
                window.request_size(origin + saved.loc, Some(saved.size));
                place = Some(saved.loc);
            }
        }
        let workspace = &mut self.workspaces.get_mut(output).unwrap().list[*index];
        let mut kept = workspace.hidden.iter_mut().chain(&mut workspace.minimized);
        if let (Some(place), Some((_, location))) = (place, kept.find(|(w, _)| w == window)) {
            *location = place;
        }
        self.arrange(area);
    }

    /// Removes the current Área de Trabalho, unless it is the monitor's last: its windows go
    /// in front of those of the one before it, or of the one after the first.
    pub(crate) fn remove_workspace(&mut self, time: InputTime) {
        if let Some(output) = self.workspace_output() {
            let visible = self.workspaces[&output].visible;
            self.remove_workspace_at(&output, visible, time);
        }
    }

    /// Removes `output`'s Área de Trabalho at `index`, which must exist, unless it is the
    /// monitor's last, as [`remove_workspace`](Self::remove_workspace) does. Removing a hidden
    /// one leaves the keyboard focus where it was.
    pub(crate) fn remove_workspace_at(&mut self, output: &Output, index: usize, time: InputTime) {
        let workspaces = &self.workspaces[output];
        if workspaces.list.len() == 1 {
            return;
        }
        let shown = workspaces.visible;
        let visible = if shown >= index {
            shown.saturating_sub(1)
        } else {
            shown
        };
        let into = index.saturating_sub(1);
        // only windows going to or leaving the screen need it hidden and shown again
        let on_screen = index == shown || into == visible;
        let focused = self.keyboard().current_focus();
        // the Áreas move in the list: whatever slides stops
        self.slides.remove(output);
        if on_screen {
            self.hide_workspace(output);
        }
        let workspaces = self.workspaces.get_mut(output).unwrap();
        let mut removed = workspaces.list.remove(index);
        // a window closed while it was hidden is still listed: the shown one of a Pilha leaves
        // another shown in its stead, so the Pilha goes whole
        for gone in removed.unstacked().iter().filter(|w| !w.alive()) {
            removed.unlist(gone);
        }
        workspaces.visible = visible;
        let neighbour = &mut workspaces.list[into];
        // its layout's windows go after the window focused there, as a window sent there does
        let mut after = neighbour.active.clone();
        let tiled = removed.tiled;
        neighbour.hidden.extend(removed.hidden);
        neighbour.minimized.extend(removed.minimized);
        neighbour.active = if index == shown {
            removed.active.or(neighbour.active.take())
        } else {
            neighbour.active.take().or(removed.active)
        };
        // each place goes there with its Pilha whole, or each window of it floats there
        for window in tiled.into_iter().filter(|w| w.alive()) {
            let stack = removed.stacks.iter().find(|stack| stack.contains(&window));
            let hidden = stack.into_iter().flatten().filter(|w| **w != window && w.alive());
            for member in std::iter::once(&window).chain(hidden) {
                self.put_in_workspace(member, output, into, after.replace(window.clone()));
            }
            let neighbour = &mut self.workspaces.get_mut(output).unwrap().list[into];
            if let Some(stack) = stack.filter(|_| neighbour.tiled.contains(&window)) {
                let stack: Vec<_> = stack.iter().filter(|w| w.alive()).cloned().collect();
                neighbour.tiled.retain(|w| *w == window || !stack.contains(w));
                if stack.len() > 1 {
                    neighbour.stacks.push(stack);
                }
            }
        }
        if on_screen {
            self.show_workspace(output, time);
            if index != shown {
                // a Painel keeps it too
                let serial = SERIAL_COUNTER.next_serial();
                match focused.filter(|f| f.alive()) {
                    Some(KeyboardFocusTarget::Window(window)) => self.focus_window(Some(window), serial),
                    other => self.set_keyboard_focus(other, serial),
                }
            }
        }
    }

    /// `output` is going away: its Áreas de Trabalho, the visible one hidden, go to the end of
    /// the list of the first monitor that stays, or are kept until a monitor comes. `output`
    /// must still be in the space.
    pub(crate) fn move_workspaces_away(&mut self, output: &Output) {
        self.slides.remove(output);
        self.hide_workspace(output);
        let from = self.space.output_geometry(output).unwrap().size;
        let monitor = monitor_id(output);
        let Workspaces { mut list, visible } = self.workspaces.remove(output).unwrap();
        for (index, workspace) in list.iter_mut().enumerate() {
            // one that came from another monitor still goes back to that one
            workspace.home.get_or_insert(Home {
                monitor: monitor.clone(),
                shown: index == visible,
            });
        }
        match self.outputs_left_to_right().into_iter().find(|o| o != output) {
            Some(to) => {
                let size = self.space.output_geometry(&to).unwrap().size;
                for workspace in &mut list {
                    workspace.rescale(from, size);
                }
                self.workspaces.get_mut(&to).unwrap().list.extend(list);
            }
            None => self.parked.extend(list.into_iter().map(|w| (w, from))),
        }
    }

    /// `output` was just plugged in: the Áreas de Trabalho that left it come back from the
    /// monitors they went to, and those kept while there was no monitor come along, showing
    /// the one it showed. Without any it gets the number `koema-comp.toml` gives a monitor coming
    /// in, showing the first.
    pub(crate) fn bring_workspaces_home(&mut self, output: &Output, time: InputTime) {
        let monitor = monitor_id(output);
        let mut coming = std::mem::take(&mut self.parked);
        let hosts: Vec<Output> = self.space.outputs().filter(|o| *o != output).cloned().collect();
        for host in hosts {
            let workspaces = &self.workspaces[&host];
            if !workspaces.list.iter().any(|w| w.is_from(&monitor)) {
                continue;
            }
            let shown_leaves = workspaces.list[workspaces.visible].is_from(&monitor);
            self.slides.remove(&host);
            if shown_leaves {
                self.end_grab();
                self.hide_workspace(&host);
            }
            let size = self.space.output_geometry(&host).unwrap().size;
            let workspaces = self.workspaces.get_mut(&host).unwrap();
            let before = workspaces.list[..workspaces.visible]
                .iter()
                .filter(|w| w.is_from(&monitor))
                .count();
            let (leaving, staying): (Vec<_>, Vec<_>) =
                workspaces.list.drain(..).partition(|w| w.is_from(&monitor));
            workspaces.list = staying;
            if workspaces.list.is_empty() {
                workspaces.list.push(Workspace::default());
            }
            workspaces.visible = (workspaces.visible - before).min(workspaces.list.len() - 1);
            coming.extend(leaving.into_iter().map(|w| (w, size)));
            if shown_leaves {
                self.show_workspace(&host, time);
            }
        }
        if coming.is_empty() {
            let initial = self.config.workspaces.initial.max(1) as usize;
            let list = std::iter::repeat_with(Workspace::default).take(initial).collect();
            self.workspaces
                .insert(output.clone(), Workspaces { list, visible: 0 });
            return;
        }
        let shown = |w: &Workspace, own: bool| {
            w.home
                .as_ref()
                .is_some_and(|home| home.shown && (!own || home.monitor == monitor))
        };
        let visible = coming
            .iter()
            .position(|(w, _)| shown(w, true))
            .or_else(|| coming.iter().position(|(w, _)| shown(w, false)))
            .unwrap_or(0);
        let size = self.space.output_geometry(output).unwrap().size;
        let list = coming
            .into_iter()
            .map(|(mut workspace, from)| {
                workspace.rescale(from, size);
                if workspace.is_from(&monitor) {
                    workspace.home = None;
                }
                workspace
            })
            .collect();
        self.workspaces
            .insert(output.clone(), Workspaces { list, visible });
        self.show_workspace(output, time);
    }

    /// The index of `output`'s Área de Trabalho `step` places after the visible one, if any.
    fn neighbour(&self, output: &Output, step: isize) -> Option<usize> {
        let workspaces = &self.workspaces[output];
        let to = workspaces.visible.checked_add_signed(step)?;
        (to < workspaces.list.len()).then_some(to)
    }

    /// The monitor the Áreas de Trabalho shortcuts act on: the active window's or, without
    /// one, the pointer's. None while a window is dragged, which its grab would map again.
    pub(crate) fn workspace_output(&self) -> Option<Output> {
        if self.seat.get_pointer().unwrap().is_grabbed() {
            return None;
        }
        match self.focused_window() {
            Some(window) => self.output_of(&self.root_of(&window)),
            None => {
                let pointer = self.pointer_location();
                self.space.output_under(pointer).next().cloned()
            }
        }
    }

    /// The mapped window at the top of `window`'s parents, itself without one: its children
    /// go wherever it goes.
    pub(crate) fn root_of(&self, window: &WindowElement) -> WindowElement {
        let mut root = window.clone();
        let mut below = Vec::new();
        while let Some(parent) = self.parent_of(&root) {
            if below.contains(&parent) {
                break; // an X11 app may make two windows each other's parent
            }
            below.push(std::mem::replace(&mut root, parent));
        }
        root
    }

    /// The mapped window `window` is a child of: its Wayland parent, or the X11 window it is
    /// transient for.
    fn parent_of(&self, window: &WindowElement) -> Option<WindowElement> {
        self.space.elements().find(|w| window.is_child_of(w)).cloned()
    }

    /// Takes the windows of `output`'s visible Área de Trabalho out of the space into it,
    /// unfocused. `output` must still be in the space.
    pub(crate) fn hide_workspace(&mut self, output: &Output) {
        let focused = self.focused_window();
        // deactivated while still in the space, so they are told
        self.focus_window(None, SERIAL_COUNTER.next_serial());
        let origin = self.space.output_geometry(output).unwrap().loc;
        let windows: Vec<_> = self
            .space
            .elements()
            .filter(|w| self.output_of(&self.root_of(w)).as_ref() == Some(output))
            .map(|w| (w.clone(), self.space.element_location(w).unwrap() - origin))
            .collect();
        for (window, _) in &windows {
            self.space.unmap_elem(window);
        }
        let workspaces = self.workspaces.get_mut(output).unwrap();
        let workspace = &mut workspaces.list[workspaces.visible];
        workspace.active = focused.filter(|f| windows.iter().any(|(w, _)| w == f));
        workspace.hidden = windows;
    }

    /// Maps the windows of `output`'s visible Área de Trabalho back as they were and focuses
    /// its active one, or none.
    pub(crate) fn show_workspace(&mut self, output: &Output, time: InputTime) {
        self.redraw_queued = true;
        let origin = self.space.output_geometry(output).unwrap().loc;
        let workspaces = self.workspaces.get_mut(output).unwrap();
        let workspace = &mut workspaces.list[workspaces.visible];
        let windows = std::mem::take(&mut workspace.hidden);
        // a window closed while hidden is gone, and an active one leaves the one in front; X11
        // menus close with their Área de Trabalho, since Koema Comp does not see them unmapped
        // while hidden
        let windows: Vec<_> = windows
            .into_iter()
            .filter(|(w, _)| w.alive() && !w.is_override_redirect())
            .collect();
        let front = front_in_sight(windows.iter().map(|(w, _)| w), |w| workspace.hides_in_stack(w));
        let active = workspace
            .active
            .take()
            .and_then(|w| if w.alive() { Some(w) } else { front });
        for (window, location) in windows {
            // its commits while hidden were not looked at
            window.on_commit();
            self.space.map_element(window.clone(), origin + location, false);
            // an X11 app is told, in case its monitor moved meanwhile
            self.relocate_window(&window, origin + location);
            // one a rule sent here as it opened, floating in Tiling
            self.centre_opened(&window);
        }
        // the usable area may have changed while they were hidden
        self.fit_maximized_windows();
        self.focus_window(active, SERIAL_COUNTER.next_serial());
        // the pointer focus leaves a window that went away from under the pointer
        let pointer = self.pointer_location();
        self.pointer_motion(pointer, time);
    }

    /// Every Área de Trabalho, those kept while there is no monitor included.
    pub(crate) fn all_workspaces(&self) -> impl Iterator<Item = &Workspace> {
        let parked = self.parked.iter().map(|(workspace, _)| workspace);
        self.workspaces.values().flat_map(|w| &w.list).chain(parked)
    }

    /// The Área de Trabalho `window` is on, shown, hidden or minimised; none for one not listed.
    pub(crate) fn workspace_of(&self, window: &WindowElement) -> Option<WorkspaceId> {
        // a window on screen belongs where its Área de Trabalho does, as in `listed_windows`
        if self.space.elements().any(|w| w == window) {
            let workspaces = self.workspaces.get(&self.output_of(&self.root_of(window))?)?;
            return Some(workspaces.list[workspaces.visible].id);
        }
        let kept = |workspace: &&Workspace| {
            let mut windows = workspace.hidden.iter().chain(&workspace.minimized);
            windows.any(|(w, _)| w == window)
        };
        self.all_workspaces().find(kept).map(|workspace| workspace.id)
    }

    /// Takes the window `matches` picks out of the hidden Área de Trabalho keeping it, if any;
    /// the one in front there becomes its active one in its stead, as when a window closes.
    pub(crate) fn take_hidden(&mut self, matches: impl Fn(&WindowElement) -> bool) -> Option<WindowElement> {
        let parked = self.parked.iter_mut().map(|(workspace, _)| workspace);
        let mut all = self
            .workspaces
            .values_mut()
            .flat_map(|w| &mut w.list)
            .chain(parked);
        let workspace = all.find(|w| w.hidden.iter().any(|(w, _)| matches(w)))?;
        let index = workspace.hidden.iter().position(|(w, _)| matches(w)).unwrap();
        let (window, _) = workspace.hidden.remove(index);
        if workspace.active.as_ref() == Some(&window) {
            let hidden = workspace.hidden.iter().map(|(w, _)| w);
            workspace.active = front_in_sight(hidden, |w| workspace.hides_in_stack(w));
        }
        Some(window)
    }

    /// Every window the user has, on screen, on a hidden Área de Trabalho or minimised, with the
    /// monitor it belongs to; none for those kept while there is no monitor.
    pub(crate) fn listed_windows(&self) -> Vec<(WindowElement, Option<Output>)> {
        // a window on screen belongs where its Área de Trabalho does, as when it is hidden
        let on_screen = self
            .space
            .elements()
            .map(|w| (w.clone(), self.output_of(&self.root_of(w))));
        let kept = |workspace: &Workspace, output: Option<&Output>| {
            let windows = workspace.hidden.iter().chain(&workspace.minimized);
            windows
                .map(|(w, _)| (w.clone(), output.cloned()))
                .collect::<Vec<_>>()
        };
        let on_monitors = self.workspaces.iter().flat_map(|(output, w)| {
            w.list
                .iter()
                .flat_map(move |workspace| kept(workspace, Some(output)))
        });
        let parked = self
            .parked
            .iter()
            .flat_map(|(workspace, _)| kept(workspace, None));
        on_screen
            .chain(on_monitors)
            .chain(parked)
            // closed ones linger in a hidden Área de Trabalho until it shows; X11 menus are not windows
            .filter(|(w, _)| w.alive() && !w.is_override_redirect())
            .collect()
    }

    /// Brings `window` to the user at its app's or a window list's request: its Área de
    /// Trabalho shown, then back from minimised, or in front with the focus.
    pub(crate) fn activate_window(&mut self, window: &WindowElement) {
        let holder = self.workspaces.iter().find_map(|(output, workspaces)| {
            let index = workspaces.list.iter().position(|workspace| {
                let windows = workspace.hidden.iter().chain(&workspace.minimized);
                windows.map(|(w, _)| w).any(|w| w == window)
            })?;
            (index != workspaces.visible).then(|| (output.clone(), index))
        });
        if let Some((output, index)) = holder {
            // a drag would map its window on the Área de Trabalho shown now
            self.end_grab();
            self.show_workspace_at(&output, index, InputTime::now());
        }
        if self.is_minimized(window) {
            self.unminimize_window(window);
        } else if self.space.elements().any(|w| w == window) {
            self.focus_window(Some(window.clone()), SERIAL_COUNTER.next_serial());
        }
    }

    /// Brings `window` to the user at a launch from the Koema Shell on `launched_on`, as a
    /// single-instance app launched again shows the window it has open: on screen, it gets the
    /// focus; on a hidden Área de Trabalho, it comes to the one shown on that monitor (or, gone,
    /// the one the shortcuts act on), at the same place on it, restored if minimised, in front
    /// and with the focus. The user stays on the Área they are on.
    // shortcut: the window's dialogs stay on its old Área; bring its family as
    // move_to_workspace does if a dialog is seen left behind
    pub(crate) fn bring_to_user(&mut self, window: &WindowElement, launched_on: Option<Output>) {
        if self.space.elements().any(|w| w == window) {
            return self.focus_window(Some(window.clone()), SERIAL_COUNTER.next_serial());
        }
        let minimized_on_screen = self.workspaces.values().any(|workspaces| {
            let shown = &workspaces.list[workspaces.visible];
            shown.minimized.iter().any(|(w, _)| w == window)
        });
        if minimized_on_screen {
            return self.unminimize_window(window);
        }
        let launched_on = launched_on.filter(|output| self.workspaces.contains_key(output));
        let output = launched_on.or_else(|| self.workspace_output());
        let Some(output) = output.or_else(|| self.space.outputs().next().cloned()) else {
            return;
        };
        let parked = self.parked.iter_mut().map(|(workspace, _)| workspace);
        let mut location = None;
        for workspace in self
            .workspaces
            .values_mut()
            .flat_map(|w| &mut w.list)
            .chain(parked)
        {
            for kept in [&mut workspace.hidden, &mut workspace.minimized] {
                if let Some(index) = kept.iter().position(|(w, _)| w == window) {
                    location = Some(kept.remove(index).1);
                }
            }
            // what is left in front becomes active, as when a window closes
            if workspace.active.as_ref() == Some(window) {
                let hidden = workspace.hidden.iter().map(|(w, _)| w);
                workspace.active = front_in_sight(hidden, |w| workspace.hides_in_stack(w));
            }
        }
        let Some(location) = location else {
            return;
        };
        self.minimized_order.retain(|w| w != window);
        if let Some(surface) = window.x11_surface() {
            let _ = surface.set_hidden(false);
        }
        let location = self.space.output_geometry(&output).unwrap().loc + location;
        // its commits while hidden were not looked at
        window.on_commit();
        self.space.map_element(window.clone(), location, false);
        self.relocate_window(window, location);
        // out of the layout it was in, into the one there or floating, as a window sent there
        let (index, after) = (self.workspaces[&output].visible, self.front_tile(&output));
        self.put_in_workspace(window, &output, index, after);
        self.fit_maximized_windows();
        self.focus_window(Some(window.clone()), SERIAL_COUNTER.next_serial());
        self.redraw_queued = true;
        let pointer = self.pointer_location();
        self.pointer_motion(pointer, InputTime::now());
    }

    /// Brings `window` to the user at its own app's request: as [`activate_window`] when the
    /// request is `granted`, otherwise only a minimised window comes back, in its own Área de
    /// Trabalho and behind the active window, so that no app takes the user to another Área or
    /// takes the keyboard (an app may minimise its own window first).
    ///
    /// [`activate_window`]: Self::activate_window
    pub(crate) fn activate_on_request(&mut self, window: &WindowElement, granted: bool) {
        if granted {
            self.activate_window(window);
        } else if self.is_minimized(window) {
            self.restore_minimized(window, false);
        }
    }
}
