//! "Manter por cima": a window the person keeps in front of the ordinary ones, and the tag that
//! makes Onda's small window start so.

use std::cell::Cell;

use smithay::wayland::{
    compositor::with_states, seat::WaylandFocus, xdg_toplevel_tag::XdgToplevelTagSurfaceData,
};

use crate::{State, window::WindowElement};

/// The windows that start kept on top: an app id and, when it is set, the tag the window must carry.
/// Onda's small window, by the tag, or by an app id of its own (GTK gives a program no way to set the
/// tag). Any program can claim them; the most it gains is a window in front that the person can turn
/// off, and that takes no input it is not given.
const STARTS_ON_TOP: [(&str, Option<&str>); 2] = [("org.koema.Onda", Some("mini-player")), ("org.koema.Onda.MiniPlayer", None)];

/// What [`WindowElement::is_kept_on_top`] reads, kept with the window.
#[derive(Default)]
struct OnTop {
    kept: Cell<bool>,
    /// The tag has had its say, or the person has: a tag set later does not turn it on again.
    decided: Cell<bool>,
}

impl WindowElement {
    /// The window stays in front of the ordinary ones.
    pub fn is_kept_on_top(&self) -> bool {
        self.user_data().get::<OnTop>().is_some_and(|t| t.kept.get())
    }

    fn on_top(&self) -> &OnTop {
        self.user_data().get_or_insert(OnTop::default)
    }
}

impl State {
    /// The person's shortcut: turns "Manter por cima" on or off on `window`.
    pub(crate) fn toggle_kept_on_top(&mut self, window: &WindowElement) {
        // an override-redirect window (an X11 menu) is not one to keep
        if window.is_override_redirect() {
            return;
        }
        let on_top = window.on_top();
        on_top.decided.set(true);
        on_top.kept.set(!on_top.kept.get());
        // the one the person just kept is the front one of those kept
        if window.is_kept_on_top() && self.space.elements().any(|w| w == window) {
            self.space.raise_element(window, false);
        }
        self.after_on_top_change(window);
    }

    /// Raises the windows kept on top, and their dialogs, over the ordinary ones, in their order.
    /// Not over `focus`, the window that has or gets the focus, when it is in tela cheia: a game
    /// or a video is never covered.
    pub(crate) fn raise_kept_on_top(&mut self, focus: Option<&WindowElement>) {
        if focus.is_some_and(|w| w.is_fullscreen()) {
            return;
        }
        // the elements go from back to front
        let kept: Vec<_> = self.space.elements().filter(|w| w.is_kept_on_top()).cloned().collect();
        for window in kept {
            let mut raised = Vec::new();
            let mut to_raise = vec![window];
            while let Some(next) = to_raise.pop() {
                if raised.contains(&next) {
                    continue; // an app may make two windows each other's parent
                }
                self.space.raise_element(&next, false);
                if let (Some(xwm), Some(surface)) = (self.xwm.as_mut(), next.x11_surface()) {
                    let _ = xwm.raise_window(surface);
                }
                to_raise.extend(self.space.elements().rev().filter(|w| w.is_child_of(&next)).cloned());
                raised.push(next);
            }
        }
    }

    fn after_on_top_change(&mut self, window: &WindowElement) {
        if window.is_kept_on_top() && self.space.elements().any(|w| w == window) {
            self.raise_kept_on_top(self.focused_window().as_ref());
        }
        self.redraw_queued = true;
    }

    /// The window's app id or tag was set: the one that is Onda's small window starts kept on
    /// top, once.
    pub(crate) fn rule_on_top_by_tag(&mut self, window: &WindowElement) {
        let Some(surface) = window.wl_surface() else {
            return;
        };
        let tag = with_states(&surface, |states| {
            states.data_map.get::<XdgToplevelTagSurfaceData>().and_then(|data| data.tag())
        });
        let on_top = window.on_top();
        let class = window.class();
        let starts = STARTS_ON_TOP.iter().any(|(app_id, wanted)| class == *app_id && (wanted.is_none() || tag.as_deref() == *wanted));
        if on_top.decided.get() || !starts {
            return;
        }
        on_top.decided.set(true);
        on_top.kept.set(true);
        self.after_on_top_change(window);
    }
}
