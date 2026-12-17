//! Minimising: a window taken off screen and out of the focus order, kept in its Área de
//! Trabalho with its place, size and state, and brought back.

use super::*;

impl State {
    /// `window` is minimised: off screen and out of the focus order, still in its Área de
    /// Trabalho.
    pub fn is_minimized(&self, window: &WindowElement) -> bool {
        self.all_workspaces()
            .any(|workspace| workspace.minimized.iter().any(|(w, _)| w == window))
    }

    /// The minimised window that `matches`, for an app's request about it.
    pub(crate) fn minimized_window(&self, matches: impl Fn(&WindowElement) -> bool) -> Option<WindowElement> {
        self.all_workspaces()
            .flat_map(|workspace| &workspace.minimized)
            .map(|(w, _)| w)
            .find(|w| matches(w))
            .cloned()
    }

    /// Takes `window` off screen and out of the focus order. It stays in its Área de Trabalho
    /// with its place, size and state, and in its Pilha, where another is shown instead; if it
    /// had the focus, the window taking its place in its layout gets it, or else the front
    /// window of that Área de Trabalho, or none. Nothing for a window not on screen, nor for a
    /// Wayland one before its first commit, which would then never get its first configure.
    pub fn minimize_window(&mut self, window: &WindowElement) {
        if window.toplevel().is_some_and(|t| !t.is_initial_configure_sent()) {
            return;
        }
        // a drag would put it back on screen
        self.end_grab();
        let Some(location) = self.space.element_location(window) else {
            return;
        };
        let Some(output) = self.output_of(&self.root_of(window)) else {
            return;
        };
        let origin = self.space.output_geometry(&output).unwrap().loc;
        let focused = self.focused_window().as_ref() == Some(window);
        let successor = self.tile_taking_place_of(window);
        if focused {
            // deactivated while still in the space, so it is told
            self.focus_window(None, SERIAL_COUNTER.next_serial());
        }
        self.window_minimizes(window);
        self.space.unmap_elem(window);
        if let Some(surface) = window.x11_surface() {
            let _ = surface.set_hidden(true);
        }
        let workspaces = self.workspaces.get_mut(&output).unwrap();
        let workspace = &mut workspaces.list[workspaces.visible];
        workspace.minimized.push((window.clone(), location - origin));
        workspace.minimized_in_stack(window);
        self.minimized_order.push(window.clone());
        if focused {
            let front = || {
                let on_it = |w: &&WindowElement| {
                    !w.is_override_redirect() && self.output_of(&self.root_of(w)).as_ref() == Some(&output)
                };
                front_in_sight(self.space.elements().filter(on_it), |w| self.hidden_in_stack(w))
            };
            let next = successor.or_else(front);
            self.focus_window(next, SERIAL_COUNTER.next_serial());
        }
        // the others of its layout take its room
        self.arrange_tiled();
        self.redraw_queued = true;
        let pointer = self.pointer_location();
        self.pointer_motion(pointer, InputTime::now());
    }

    /// Brings the minimised `window` back where it was, with its size and state, in front and
    /// with the focus. On an Área de Trabalho not shown it goes in front there, and comes back
    /// with that one.
    pub fn unminimize_window(&mut self, window: &WindowElement) {
        self.restore_minimized(window, true);
    }

    /// As [`unminimize_window`](Self::unminimize_window), but when not `focus` the active
    /// window keeps the keyboard and stays in front of it.
    pub(super) fn restore_minimized(&mut self, window: &WindowElement, focus: bool) {
        let shown = self.workspaces.iter_mut().flat_map(|(output, workspaces)| {
            let visible = workspaces.visible;
            let list = workspaces.list.iter_mut().enumerate();
            list.map(move |(index, workspace)| ((index == visible).then_some(output), workspace))
        });
        let parked = self.parked.iter_mut().map(|(workspace, _)| (None, workspace));
        let found = shown.chain(parked).find_map(|(output, workspace)| {
            let index = workspace.minimized.iter().position(|(w, _)| w == window)?;
            let (minimized, location) = workspace.minimized.remove(index);
            workspace.unminimized_in_stack(&minimized);
            if output.is_none() {
                workspace.hidden.push((minimized.clone(), location));
                if focus {
                    workspace.active = Some(minimized);
                }
            }
            Some((output.cloned(), location))
        });
        let Some((output, location)) = found else {
            return;
        };
        self.minimized_order.retain(|w| w != window);
        if let Some(surface) = window.x11_surface() {
            let _ = surface.set_hidden(false);
        }
        let Some(output) = output else {
            return;
        };
        let location = self.space.output_geometry(&output).unwrap().loc + location;
        // its commits while minimised were not looked at
        window.on_commit();
        self.space.map_element(window.clone(), location, false);
        self.relocate_window(window, location);
        // the usable area may have changed meanwhile
        self.fit_maximized_windows();
        self.window_restores(window);
        if focus {
            self.focus_window(Some(window.clone()), SERIAL_COUNTER.next_serial());
        } else if let Some(active) = self.active_window() {
            self.space.raise_element(&active, true);
            self.keep_floating_in_front(&active);
        }
        self.redraw_queued = true;
        let pointer = self.pointer_location();
        self.pointer_motion(pointer, InputTime::now());
    }

    /// Brings back the window minimised last on the monitor the shortcuts act on, from any of
    /// its Áreas de Trabalho, which is then shown. Áreas that came from a monitor unplugged
    /// count as the monitor's that took them.
    pub(crate) fn unminimize_last(&mut self) {
        let Some(output) = self.workspace_output() else {
            return;
        };
        let list = &self.workspaces[&output].list;
        let on_monitor = |window: &&WindowElement| {
            let mut minimized = list.iter().flat_map(|workspace| &workspace.minimized);
            minimized.any(|(w, _)| w == *window)
        };
        if let Some(window) = self.minimized_order.iter().rev().find(on_monitor).cloned() {
            self.activate_window(&window);
        }
    }

    /// The windows in sight on `output`, from back to front.
    fn in_sight(&self, output: &Output) -> Vec<WindowElement> {
        (self.space.elements())
            .filter(|w| {
                !w.is_override_redirect() && self.output_of(&self.root_of(w)).as_ref() == Some(output)
            })
            .cloned()
            .collect()
    }

    /// "Mostrar a área de trabalho", asked again on `output`, would bring windows back: it
    /// minimised some of the Área de Trabalho shown there, and since then none was opened,
    /// closed, minimised, brought back or moved to another Área.
    pub fn desktop_is_shown(&self, output: &Output) -> bool {
        let Some(workspaces) = self.workspaces.get(output) else {
            return false;
        };
        let workspace = &workspaces.list[workspaces.visible];
        workspace.shown_desktop.as_ref().is_some_and(|shown| {
            workspace.minimized.iter().map(|(w, _)| w).eq(&shown.minimized)
                && self.in_sight(output).is_empty()
        })
    }

    /// "Mostrar a área de trabalho" on `output`: minimises every window in sight of the Área de
    /// Trabalho it shows. Asked again with nothing changed since (see
    /// [`desktop_is_shown`](Self::desktop_is_shown)), it brings them back as they were: their
    /// order, the keyboard, and what each Pilha showed.
    pub fn show_desktop(&mut self, output: &Output) {
        let back = self.desktop_is_shown(output);
        let Some(workspaces) = self.workspaces.get_mut(output) else {
            return;
        };
        let workspace = &mut workspaces.list[workspaces.visible];
        let shown = workspace.shown_desktop.take();
        if let Some(shown) = shown.filter(|_| back) {
            for window in &shown.windows {
                self.restore_minimized(window, false);
            }
            let workspaces = self.workspaces.get_mut(output).unwrap();
            let workspace = &mut workspaces.list[workspaces.visible];
            (workspace.tiled, workspace.monocle) = (shown.tiled, shown.monocle);
            self.arrange_tiled();
            for window in &shown.windows {
                self.space.raise_element(window, false);
            }
            if let Some(window) = shown.focus.or_else(|| shown.windows.last().cloned()) {
                self.focus_window(Some(window), SERIAL_COUNTER.next_serial());
            }
            return;
        }
        let (tiled, monocle) = (workspace.tiled.clone(), workspace.monocle.clone());
        let windows = self.in_sight(output);
        let focus = self.focused_window().filter(|f| windows.contains(f));
        // the one with the keyboard last, so that no other is given it on the way
        let order = windows
            .iter()
            .filter(|w| Some(*w) != focus.as_ref())
            .chain(&focus);
        for window in order.cloned().collect::<Vec<_>>() {
            self.minimize_window(&window);
        }
        let workspaces = self.workspaces.get_mut(output).unwrap();
        let workspace = &mut workspaces.list[workspaces.visible];
        let minimized: Vec<_> = workspace.minimized.iter().map(|(w, _)| w.clone()).collect();
        let windows: Vec<_> = windows.into_iter().filter(|w| minimized.contains(w)).collect();
        if !windows.is_empty() {
            workspace.shown_desktop = Some(ShownDesktop {
                windows,
                focus,
                minimized,
                tiled,
                monocle,
            });
        }
    }

    /// `window` closed: it is no longer kept as minimised.
    pub(crate) fn forget_minimized(&mut self, window: &WindowElement) {
        let parked = self.parked.iter_mut().map(|(workspace, _)| workspace);
        for workspace in self
            .workspaces
            .values_mut()
            .flat_map(|w| &mut w.list)
            .chain(parked)
        {
            workspace.minimized.retain(|(w, _)| w != window);
        }
        self.minimized_order.retain(|w| w != window);
    }
}
