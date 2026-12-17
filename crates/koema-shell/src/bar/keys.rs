//! The Barra de Tarefas from the keyboard. The bar never asks for the
//! keyboard, so a click on it never takes it; Koema Comp's taskbar gesture (Mod+B) tells the Koema
//! Shell, which makes that monitor's bar ask for it, and Koema Comp gives it then. The arrows go
//! along the bar's items in screen order, Home and End to its ends; Enter and Space do what a
//! click does; the menu key and Shift+F10 open an item's menu, Up an app's prévia de janela; Esc
//! lets the keyboard go, and Koema Comp gives it back to the window.
//!
//! An item is a button on the bar, or a widget made one by [`item`]; [`action`] gives an item
//! its menu or its preview.

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::{Duration, Instant},
};

use gtk4::{self as gtk, gdk, gio, glib, prelude::*};
use gtk4_layer_shell::{KeyboardMode, LayerShell};

/// The Tema's name for an item that is not a button, which the keyboard reaches too.
const ITEM: &str = "taskbar-item";
/// Where an item keeps its actions.
const ACTIONS: &str = "koema-taskbar-item";

/// Makes `widget`, on a bar, an item the keyboard reaches: Enter or Space on it does `activate`.
/// A button is one already, its click being its activation.
pub fn item(widget: &impl IsA<gtk::Widget>, activate: impl Fn(&gtk::Widget) + 'static) {
    widget.add_css_class(ITEM);
    widget.set_focusable(true);
    action(widget, "activate", activate);
}

/// Gives the item `widget` another action for the keyboard: `menu` (the menu key and Shift+F10)
/// or `preview` (Up).
pub fn action(widget: &impl IsA<gtk::Widget>, name: &str, act: impl Fn(&gtk::Widget) + 'static) {
    let action = gio::SimpleAction::new(name, None);
    let on = widget.upcast_ref::<gtk::Widget>().downgrade();
    action.connect_activate(move |_, _| {
        if let Some(widget) = on.upgrade() {
            act(&widget);
        }
    });
    actions(widget.upcast_ref()).add_action(&action);
}

fn actions(widget: &gtk::Widget) -> gio::SimpleActionGroup {
    // Safety: this key is this module's alone, and always holds a SimpleActionGroup
    unsafe {
        if let Some(group) = widget.data::<gio::SimpleActionGroup>(ACTIONS) {
            return group.as_ref().clone();
        }
        let group = gio::SimpleActionGroup::new();
        widget.set_data(ACTIONS, group.clone());
        group
    }
}

/// Does the item's action `name`, if it has one: whether it had.
pub(super) fn act(widget: &gtk::Widget, name: &str) -> bool {
    // Safety: as in `actions`
    let group = unsafe {
        widget
            .data::<gio::SimpleActionGroup>(ACTIONS)
            .map(|g| g.as_ref().clone())
    };
    match group.and_then(|group| group.lookup_action(name)) {
        Some(action) => {
            action.activate(None);
            true
        }
        None if name == "activate" => match widget.downcast_ref::<gtk::Button>() {
            Some(button) => {
                button.emit_clicked();
                true
            }
            None => false,
        },
        None => false,
    }
}

/// The items of the bar in `window`, in screen order: its buttons and its [`item`]s that are
/// shown, not those of a menu or a preview open from it.
pub(super) fn items(window: &gtk::Window) -> Vec<gtk::Widget> {
    fn walk(widget: &gtk::Widget, found: &mut Vec<gtk::Widget>) {
        if widget.is::<gtk::Popover>() || !widget.is_mapped() {
            return;
        }
        // a label with no text (the title of no window) has nothing for the keyboard to read
        let blank = widget
            .downcast_ref::<gtk::Label>()
            .is_some_and(|label| label.text().is_empty());
        if (widget.is::<gtk::Button>() || widget.has_css_class(ITEM)) && widget.is_sensitive() && !blank {
            found.push(widget.clone());
            return;
        }
        let mut child = widget.first_child();
        while let Some(widget) = child {
            walk(&widget, found);
            child = widget.next_sibling();
        }
    }
    let mut found = Vec::new();
    if let Some(child) = window.child() {
        walk(&child, &mut found);
    }
    found
}

/// The item the keyboard was last on, to find it again once the bar made its items anew.
#[derive(Default)]
pub(super) struct Last {
    at: usize,
    name: Option<String>,
}

fn name(widget: &gtk::Widget) -> Option<String> {
    widget.tooltip_text().map(Into::into)
}

/// Makes the bar `window` follow the keyboard once Koema Comp gives it: the keys, the item that
/// gets it first, and letting it go when it leaves.
pub fn follow(window: &gtk::ApplicationWindow) {
    let last = Rc::new(RefCell::new(Last::default()));

    // the outline stays as long as the keyboard is there: the session tells GTK not to take it off
    // after a few seconds (`koema_shell::accessibility::apply_to_gtk_with`)
    window.connect_is_active_notify({
        move |window| {
            // a menu or the preview taking the keyboard makes the bar inactive and active again:
            // the keyboard stays where it was then; only a new gesture puts it on the first item
            let fresh = window.is_active() && window.keyboard_mode() != KeyboardMode::None;
            if fresh && PLACE.replace(false) {
                place(window);
            } else if !window.is_active() {
                forget_once_left(window.downgrade(), Duration::ZERO);
            }
        }
    });

    // the item under the keyboard made anew: the same item again, or the one at its place
    window.connect_focus_widget_notify({
        let last = last.clone();
        move |window| {
            if !window.is_active() || window.keyboard_mode() == KeyboardMode::None {
                return;
            }
            let items = items(window.upcast_ref());
            if let Some(focus) = GtkWindowExt::focus(window).filter(|f| items.contains(f)) {
                // a menu or the preview closed: GTK puts the keyboard on the first item of the
                // zone it hung from, and the bar back on the item it was opened from
                let back = BACK_TO.take().and_then(|back| again(&back, &items));
                if let Some(back) = back.map(|at| items[at].clone()).filter(|back| back != &focus) {
                    glib::idle_add_local_once(move || focus_on(&back));
                    return;
                }
                remember(&last, &items, &focus);
                return;
            }
            if GtkWindowExt::focus(window).is_some_and(|f| in_popover(&f)) {
                return;
            }
            // on no item, or on what holds the items (as the row of icons): back on an item
            let (window, last) = (window.clone(), last.clone());
            glib::idle_add_local_once(move || {
                let items = self::items(window.upcast_ref());
                let focus = GtkWindowExt::focus(&window);
                let lost = focus.is_none_or(|f| !items.contains(&f) && !in_popover(&f));
                if !lost || window.keyboard_mode() == KeyboardMode::None {
                    return;
                }
                // not borrowed while the focus moves: that notifies the handler above
                let again = again(&last.borrow(), &items);
                if let Some(again) = again {
                    focus_on(&items[again]);
                }
            });
        }
    });

    // a menu or the preview closed may leave the keyboard on no item: the keys go on from the last
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    keys.connect_key_pressed(move |keys, key, _, modifiers| {
        let Some(window) = keys.widget().and_downcast::<gtk::ApplicationWindow>() else {
            return glib::Propagation::Proceed;
        };
        if window.keyboard_mode() == KeyboardMode::None {
            return glib::Propagation::Proceed;
        }
        let items = items(window.upcast_ref());
        // a key on the bar itself: any menu or preview it opened is closed
        BACK_TO.take();
        let focus = GtkWindowExt::focus(&window);
        let at = focus.as_ref().and_then(|f| items.iter().position(|w| w == f));
        let at = at.or_else(|| again(&last.borrow(), &items));
        let go = |to: Option<usize>| {
            if let Some(to) = to.and_then(|to| items.get(to)) {
                focus_on(to);
            }
            glib::Propagation::Stop
        };
        let shift = modifiers.contains(gdk::ModifierType::SHIFT_MASK);
        match key {
            gdk::Key::Escape => {
                forget(&window);
                glib::Propagation::Stop
            }
            gdk::Key::Left | gdk::Key::KP_Left => go(at.map_or(Some(0), |at| at.checked_sub(1))),
            gdk::Key::Right | gdk::Key::KP_Right => go(Some(at.map_or(0, |at| at + 1))),
            gdk::Key::Tab if !shift => go(Some(at.map_or(0, |at| at + 1))),
            gdk::Key::ISO_Left_Tab | gdk::Key::Tab => go(at.map_or(Some(0), |at| at.checked_sub(1))),
            gdk::Key::Home | gdk::Key::KP_Home => go(Some(0)),
            gdk::Key::End | gdk::Key::KP_End => go(items.len().checked_sub(1)),
            gdk::Key::Return | gdk::Key::KP_Enter | gdk::Key::space | gdk::Key::KP_Space => {
                if let Some(focus) = at.map(|at| &items[at]) {
                    act(focus, "activate");
                }
                glib::Propagation::Stop
            }
            gdk::Key::Menu | gdk::Key::F10 | gdk::Key::Up | gdk::Key::KP_Up => {
                let action = if matches!(key, gdk::Key::Up | gdk::Key::KP_Up) {
                    "preview"
                } else {
                    "menu"
                };
                if key == gdk::Key::F10 && !shift {
                    return glib::Propagation::Proceed;
                }
                if let Some(at) = at
                    && act(&items[at], action)
                {
                    BACK_TO.set(Some(Last {
                        at,
                        name: name(&items[at]),
                    }));
                }
                glib::Propagation::Stop
            }
            _ => glib::Propagation::Proceed,
        }
    });
    window.add_controller(keys);
}

/// The keyboard, new on the bar `window`, on the active app's icon or else the first item, the
/// Menu Iniciar button, with its outline. The handler of focus changes remembers it.
fn place(window: &gtk::ApplicationWindow) {
    window.set_focus_visible(true);
    let items = items(window.upcast_ref());
    let first = items
        .iter()
        .find(|w| w.has_css_class("taskbar-app") && w.has_css_class("active"))
        .or(items.first());
    if let Some(first) = first {
        focus_on(first);
    }
}

/// The keyboard on the item `widget`. A label, as the clock, refuses to take it unless its text
/// can be selected: the bar gives it to it then.
pub(super) fn focus_on(widget: &gtk::Widget) {
    if !widget.grab_focus()
        && let Some(root) = widget.root()
    {
        RootExt::set_focus(&root, Some(widget));
    }
}

/// Where the item the keyboard was last on is now: itself, or the one at its place.
pub(super) fn again(last: &Last, items: &[gtk::Widget]) -> Option<usize> {
    let named = items
        .iter()
        .position(|w| last.name.is_some() && name(w) == last.name);
    named.or_else(|| items.len().checked_sub(1).map(|end| last.at.min(end)))
}

pub(super) fn remember(last: &RefCell<Last>, items: &[gtk::Widget], focus: &gtk::Widget) {
    let at = items.iter().position(|w| w == focus).unwrap_or_default();
    *last.borrow_mut() = Last {
        at,
        name: name(focus),
    };
}

/// How long after Koema Comp's taskbar gesture a bar without the keyboard asks for it still.
const FORGET_AFTER: Duration = Duration::from_millis(1500);

thread_local! {
    /// When Koema Comp's taskbar gesture last came. A leave of the keyboard sooner than
    /// [`FORGET_AFTER`] after it may be an older one's, which came late: the bar asks still, and
    /// the gesture's own timer forgets it if Koema Comp gave it nothing.
    static LAST_TAKE: Cell<Option<Instant>> = const { Cell::new(None) };
    /// The item a menu or the preview open now was opened from, for the keyboard to go back to.
    static BACK_TO: RefCell<Option<Last>> = const { RefCell::new(None) };
    /// Whether the bar that gets the keyboard next puts it on its first item: since a gesture.
    static PLACE: Cell<bool> = const { Cell::new(false) };
}

/// The bar `window` asks for the keyboard no more.
fn forget(window: &gtk::ApplicationWindow) {
    window.set_keyboard_mode(KeyboardMode::None);
    GtkWindowExt::set_focus(window, gtk::Widget::NONE);
    window.set_focus_visible(false);
}

/// The bar `window`, inactive `after` from now, forgets it asked for the keyboard once it is clear
/// the keyboard left it: not while a menu or the preview of its own is open, which makes it
/// inactive, nor sooner than [`FORGET_AFTER`] after a gesture, whose own timer sees to it.
fn forget_once_left(window: glib::WeakRef<gtk::ApplicationWindow>, after: Duration) {
    glib::timeout_add_local_once(after, move || {
        let Some(bar) = window.upgrade() else {
            return;
        };
        let recent = LAST_TAKE.get().is_some_and(|at| at.elapsed() < FORGET_AFTER);
        if bar.is_active() || bar.keyboard_mode() == KeyboardMode::None || recent {
            return;
        }
        if popover_open(bar.upcast_ref()) {
            return forget_once_left(window, Duration::from_millis(300));
        }
        forget(&bar);
    });
}

fn in_popover(widget: &gtk::Widget) -> bool {
    widget.ancestor(gtk::Popover::static_type()).is_some()
}

/// Whether a menu or the preview hangs open from `widget` or within it.
pub(super) fn popover_open(widget: &gtk::Widget) -> bool {
    let mut child = widget.first_child();
    while let Some(widget) = child {
        if (widget.is::<gtk::Popover>() && widget.is_visible()) || popover_open(&widget) {
            return true;
        }
        child = widget.next_sibling();
    }
    false
}

/// Koema Comp's taskbar gesture, on `monitor`: its bar asks for the keyboard, which Koema Comp then
/// gives it, within a second.
pub fn take(monitor: &gdk::Monitor) {
    LAST_TAKE.set(Some(Instant::now()));
    PLACE.set(true);
    // a menu closed some other way, a click, left no item to go back to
    BACK_TO.take();
    let bars = gtk::Window::list_toplevels()
        .into_iter()
        .filter_map(|w| w.downcast::<gtk::ApplicationWindow>().ok());
    for bar in bars.filter(|bar| bar.namespace().as_deref() == Some("koema-taskbar")) {
        if bar.monitor().is_none_or(|m| &m != monitor) {
            // another monitor's bar, asked a moment ago, must not take the keyboard for this one
            if bar.keyboard_mode() != KeyboardMode::None && !bar.is_active() {
                forget(&bar);
            }
            continue;
        }
        // still asking, from a gesture the bar had no time to forget: asked anew, for Koema Comp to
        // see it asked after this gesture
        if bar.keyboard_mode() != KeyboardMode::None {
            bar.set_keyboard_mode(KeyboardMode::None);
        }
        bar.set_keyboard_mode(KeyboardMode::OnDemand);
        forget_once_left(bar.downgrade(), FORGET_AFTER);
        // a bar GTK holds active still, the keyboard's leave not seen, is told of no change when
        // Koema Comp gives the keyboard: placed now
        if bar.is_active() && PLACE.replace(false) {
            place(&bar);
        }
    }
}
