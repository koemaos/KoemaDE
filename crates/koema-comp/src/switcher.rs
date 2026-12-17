//! The window switcher: the modifier held and the key pressed, the windows of every
//! Área de Trabalho, the most recently used first and the current Área's before the others;
//! each press of the key moves the selection, Shift goes back, letting the modifier go brings
//! the window and Esc changes nothing.
//!
//! Koema Comp sees every key first, so it runs all of it (what is selected, when the modifier is
//! let go) and tells the Koema Shell the list and the selection to draw
//! (`koema_shell_v1.switcher_*`, from version 15); the Shell never takes the keyboard. Without a
//! Shell, or with an older one, it still switches, only without the picture.

use smithay::{input::keyboard::ModifiersState, output::Output, utils::IsAlive};

use crate::{State, window::WindowElement};

/// How many windows the history of use keeps.
const HISTORY: usize = 256;

/// The switcher while it is open.
pub(crate) struct Switcher {
    pub(crate) windows: Vec<WindowElement>,
    pub(crate) selected: usize,
    /// The monitor the user is on, where the Shell draws it.
    pub(crate) output: Option<Output>,
    /// The modifiers held when it opened, those of its chord (Shift apart): it ends when one of
    /// them is let go.
    held: [bool; 3],
}

impl State {
    /// `window` has the focus now: the first of the history of use.
    pub(crate) fn note_focus(&mut self, window: &WindowElement) {
        let root = self.root_of(window);
        self.focus_history.retain(|w| *w != root);
        self.focus_history.insert(0, root);
        self.focus_history.truncate(HISTORY);
    }

    /// The windows the switcher lists: every window of the user's, those of the current Área de
    /// Trabalho first, each group the most recently used first; one never used goes last.
    pub(crate) fn switcher_windows(&self) -> Vec<WindowElement> {
        let current = self.active_area().and_then(|(output, index)| {
            let workspaces = self.workspaces.get(&output)?;
            Some(workspaces.list[index].id)
        });
        let mut windows: Vec<_> = self
            .listed_windows()
            .into_iter()
            .map(|(window, _)| window)
            // a dialog goes with its window
            .filter(|window| self.root_of(window) == *window)
            .collect();
        windows.sort_by_key(|window| {
            let here = current.is_some() && self.workspace_of(window) == current;
            let used = self.focus_history.iter().position(|w| w == window);
            (!here, used.unwrap_or(usize::MAX))
        });
        windows
    }

    /// The key of the switcher was pressed: opens it, or moves the selection one place, back
    /// when `back`.
    pub(crate) fn switch_windows(&mut self, back: bool) {
        if self.is_locked() || self.login_mode {
            return;
        }
        if let Some(open) = &mut self.switcher {
            let count = open.windows.len();
            open.selected = (open.selected + if back { count - 1 } else { 1 }) % count;
            return self.tell_switcher();
        }
        let windows = self.switcher_windows();
        // the first is the one in use; with none in use, it is the first to go to
        let in_use = self.active_window().map(|w| self.root_of(&w));
        let start = usize::from(in_use.is_some() && windows.first() == in_use.as_ref());
        if start >= windows.len() {
            return;
        }
        let mods = self.keyboard().modifier_state();
        let held = [mods.logo, mods.alt, mods.ctrl];
        let selected = if back { windows.len() - 1 } else { start };
        // shortcut: a chord with no modifier to let go (the user's own) goes to the window
        // before at each press, with no list; upgrade if someone wants the list there too
        if !held.contains(&true) {
            let to = windows[selected].clone();
            return self.activate_window(&to);
        }
        self.switcher = Some(Switcher {
            windows,
            selected,
            output: self.active_output(),
            held,
        });
        self.tell_switcher();
    }

    /// A key was let go with `mods` still held: if one of the switcher's modifiers is gone, it
    /// ends, once the key has reached the focused window as any other.
    pub(crate) fn note_switcher_release(&mut self, mods: &ModifiersState) {
        let Some(open) = &self.switcher else {
            return;
        };
        let now = [mods.logo, mods.alt, mods.ctrl];
        self.switcher_ends = open.held.iter().zip(now).any(|(was, now)| *was && !now);
    }

    /// Brings the selected window if [`note_switcher_release`](Self::note_switcher_release)
    /// found the end.
    pub(crate) fn finish_switcher(&mut self) {
        if !std::mem::take(&mut self.switcher_ends) {
            return;
        }
        let Some(open) = self.switcher.take() else {
            return;
        };
        let window = open.windows.get(open.selected).filter(|w| w.alive()).cloned();
        if let Some(window) = window {
            self.followed_by_the_pointer(|state| state.activate_window(&window));
        }
        self.tell_switcher_gone();
    }

    /// Esc, the lock, another TTY: the switcher closes and nothing changes.
    pub(crate) fn cancel_switcher(&mut self) {
        self.switcher_ends = false;
        if self.switcher.take().is_some() {
            self.tell_switcher_gone();
        }
    }
}
