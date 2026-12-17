//! What the search finds on the pages, and the way to it. A page's lines are read off the page
//! itself, once mounted: each `layout::line` (its name, its description) in the `layout::section`
//! that holds it (its title). So a line of any page, the Galeria's and the Tiling's among them,
//! is found without a table to keep, and the page and the section a result says are the ones the
//! page drew. The few options a page does not draw until it needs them (the gear of a Widget)
//! are named by the model and added by the page that has them.
//!
//! Leading to a line: its page is chosen, the page is scrolled so that the line has room above
//! and under it, the line blinks once (still, with "Menos movimento", see [`koema_painel::blink`])
//! and the keyboard goes to its control.

use std::cell::{Cell, RefCell};

use gtk4::{self as gtk, glib, prelude::*};
use koema_painel::blink;

use crate::layout;

/// A line of a page as the page mounted it.
#[derive(Clone)]
pub(super) struct Line {
    pub page: usize,
    /// The title of its section; none for a line mounted outside any.
    pub section: Option<String>,
    pub name: String,
    pub description: String,
    pub target: Target,
}

#[derive(Clone)]
pub(super) enum Target {
    /// What `layout::line` made, by its root.
    Line(gtk::Widget),
    /// An option inside the gear of the Galeria's row of a type of Widget: its `row`, the type,
    /// and the option's key (see `koema_painel::island::gallery::options_of`).
    Gear {
        row: gtk::Widget,
        type_name: &'static str,
        key: &'static str,
    },
}

/// A result: a page found by its name, or a line.
#[derive(Clone)]
pub(super) enum Found {
    Page(usize),
    Line(Line),
}

/// The lines under `page`, the stack's child of a page: in the order they are on it, each with
/// the section it is in.
pub(super) fn lines(page_index: usize, page: &gtk::Widget) -> Vec<Line> {
    let mut found = Vec::new();
    walk(page_index, page, None, &mut found);
    found
}

fn walk(page: usize, parent: &gtk::Widget, section: Option<&str>, found: &mut Vec<Line>) {
    let mut child = parent.first_child();
    while let Some(widget) = child {
        child = widget.next_sibling();
        // what is hidden is not there to lead to
        if !widget.is_visible() {
            continue;
        }
        if widget.has_css_class(layout::LINE) {
            // a line holds no other line; one with no name says nothing to find it by; and what a
            // service lists is no option
            if let Some(name) = text_of(&widget, "card-name")
                .filter(|name| !name.is_empty() && !widget.has_css_class(layout::ITEM))
            {
                found.push(Line {
                    page,
                    section: section.map(str::to_owned),
                    name,
                    description: text_of(&widget, "card-description").unwrap_or_default(),
                    target: Target::Line(widget),
                });
            }
            continue;
        }
        // a section's title is its first child
        let title = widget
            .has_css_class(layout::SECTION)
            .then(|| widget.first_child().and_downcast::<gtk::Label>())
            .flatten()
            .map(|title| title.text().to_string());
        walk(page, &widget, title.as_deref().or(section), found);
    }
}

/// The text of the first label of `class` under `parent`.
pub(super) fn text_of(parent: &gtk::Widget, class: &str) -> Option<String> {
    label_of(parent, class).map(|label| label.text().to_string())
}

/// The first label of `class` under `parent`.
pub(super) fn label_of(parent: &gtk::Widget, class: &str) -> Option<gtk::Label> {
    let mut child = parent.first_child();
    while let Some(widget) = child {
        child = widget.next_sibling();
        if widget.has_css_class(class)
            && let Ok(label) = widget.clone().downcast::<gtk::Label>()
        {
            return Some(label);
        }
        if let Some(label) = label_of(&widget, class) {
            return Some(label);
        }
    }
    None
}

/// The keyboard on the control of a line the page mounted: the first thing in it that takes the
/// keyboard, but its gear, its reset and the way to what unlocks it (which are no control of the
/// option). `false` when nothing in it can, as a line that is dimmed.
pub(super) fn focus_control(line: &gtk::Widget) -> bool {
    let mut child = line.first_child();
    while let Some(widget) = child {
        child = widget.next_sibling();
        if !widget.is_visible() || ["gear", "reset", "lead"].iter().any(|c| widget.has_css_class(c)) {
            continue;
        }
        if widget.is_focusable() && widget.is_sensitive() && widget.grab_focus() {
            return true;
        }
        if focus_control(&widget) {
            return true;
        }
    }
    false
}

/// The keyboard on a line the search led to: its control; or, when the line is off, the way to what
/// turns it on that the page gives (the line's own "Ir até lá"); or, when the page gives none, the
/// line itself, which takes the keyboard for as long as it has it. `false` when nothing can.
pub(super) fn focus_in(line: &gtk::Widget) -> bool {
    focus_control(line) || focus_lead(line) || focus_line(line)
}

/// The keyboard on the way a line gives to what turns it on, if it gives one.
fn focus_lead(line: &gtk::Widget) -> bool {
    let mut child = line.first_child();
    while let Some(widget) = child {
        child = widget.next_sibling();
        if widget.has_css_class("lead") && widget.is_visible() && widget.is_sensitive() && widget.grab_focus()
        {
            return true;
        }
        if focus_lead(&widget) {
            return true;
        }
    }
    false
}

/// The keyboard on `line` itself. A line is no stop of the keyboard, so it is made one while the
/// keyboard is on it, and no more once the keyboard leaves it.
fn focus_line(line: &gtk::Widget) -> bool {
    line.set_focusable(true);
    if !line.grab_focus() {
        line.set_focusable(false);
        return false;
    }
    let leaving = gtk::EventControllerFocus::new();
    leaving.connect_leave(glib::clone!(
        #[weak]
        line,
        move |controller| {
            // not inside the signal of the controller that is taken away
            let controller = controller.clone();
            glib::idle_add_local_once(move || {
                line.set_focusable(false);
                line.remove_controller(&controller);
            });
        }
    ));
    line.add_controller(leaving);
    true
}

thread_local! {
    /// The line that blinks now, with the class it has and what takes it away: one at a time.
    static BLINKING: RefCell<Option<(glib::WeakRef<gtk::Widget>, &'static str, glib::SourceId)>> =
        const { RefCell::new(None) };
}

/// Brings `line` into view with room around it, makes `blinking` blink and then runs `then`, once
/// the page has been laid out: what has just been shown has no place before. `sliding`: something
/// in the line is sliding open (the gear's options), and the keyboard going to it before it has
/// its place would have the page scroll back to wherever it thinks the control is; so all of it
/// waits for the slide to end (when GTK animates).
pub(super) fn arrive(
    line: &gtk::Widget,
    blinking: &gtk::Widget,
    sliding: bool,
    then: impl FnOnce() + 'static,
) {
    let (blinking, then, frames) = (blinking.clone(), Cell::new(Some(then)), Cell::new(0));
    line.add_tick_callback(move |line, _| {
        frames.set(frames.get() + 1);
        if frames.get() < 2 {
            return glib::ControlFlow::Continue;
        }
        let (line, blinking, then) = (line.clone(), blinking.clone(), then.take());
        let arrived = move || {
            // the keyboard goes where it goes without the page following it: it is scrolled here
            let viewport = line
                .ancestor(gtk::ScrolledWindow::static_type())
                .and_downcast::<gtk::ScrolledWindow>()
                .and_then(|scrolled| scrolled.child().and_downcast::<gtk::Viewport>());
            if let Some(viewport) = &viewport {
                viewport.set_scroll_to_focus(false);
            }
            if let Some(then) = then {
                then();
            }
            scroll_with_room(&line);
            if let Some(viewport) = &viewport {
                viewport.set_scroll_to_focus(true);
            }
            blink(&blinking);
        };
        match sliding && animates() {
            true => {
                // the slide's time, and a frame to lay the end of it out
                let wait = koema_config::movement::NORMAL + std::time::Duration::from_millis(50);
                glib::timeout_add_local_once(wait, arrived);
            }
            false => arrived(),
        }
        glib::ControlFlow::Break
    });
}

/// Whether GTK animates: not with "Menos movimento".
fn animates() -> bool {
    gtk::Settings::default().is_some_and(|settings| settings.is_gtk_enable_animations())
}

/// The least room a line has above and under it, in pixels, to count as in view.
const EDGE: f32 = 24.0;

/// Scrolls the page `line` is on, unless it is in view already with [`EDGE`] around it, so that it
/// has a third of what the window leaves over above it, and never less than [`EDGE`]: in view, not
/// against an edge. A page that cannot scroll so far (the end of a long one) goes as far as it can.
fn scroll_with_room(line: &gtk::Widget) {
    let Some(scrolled) = line
        .ancestor(gtk::ScrolledWindow::static_type())
        .and_downcast::<gtk::ScrolledWindow>()
    else {
        return;
    };
    let Some(at) = line.compute_bounds(&scrolled) else {
        return;
    };
    let room = f64::from(scrolled.height());
    // already in view with room around it: the page stays as it is
    if at.y() >= EDGE && f64::from(at.y() + at.height()) <= room - f64::from(EDGE) {
        return;
    }
    let above = ((room - f64::from(at.height())) / 3.0).max(f64::from(EDGE));
    let adjustment = scrolled.vadjustment();
    adjustment.set_value(adjustment.value() + f64::from(at.y()) - above);
}

/// Makes `widget` blink once, or be highlighted still for a while when GTK does not animate.
fn blink(widget: &gtk::Widget) {
    let how = blink::of(animates(), koema_shell::accessibility::speed());
    // the one before ends where this one starts
    end_blinking(true);
    widget.add_css_class(how.class);
    let source = glib::timeout_add_local_once(how.lasts, || end_blinking(false));
    BLINKING.with(|blinking| *blinking.borrow_mut() = Some((widget.downgrade(), how.class, source)));
}

/// Takes the class off the line that blinks; `cancel`: its timer is still waiting.
fn end_blinking(cancel: bool) {
    if let Some((widget, class, source)) = BLINKING.with(|blinking| blinking.take()) {
        if cancel {
            source.remove();
        }
        if let Some(widget) = widget.upgrade() {
            widget.remove_css_class(class);
        }
    }
}
