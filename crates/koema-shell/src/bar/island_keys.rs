//! The Ilha from the keyboard. A bar of the Ilha never asks for the keyboard, so a click on it
//! never takes it; Koema Comp's Ilha gesture (Mod+Shift+B) tells the Koema Shell, which makes the
//! first bar of that monitor's Ilha that has something for the keyboard ask for it, and Koema Comp
//! gives it within a second.
//!
//! Tab, Shift+Tab and the arrows left and right go along the Widgets in screen order, from a bar
//! to the next (which asks for the keyboard before the one it leaves lets go: Koema Comp hands the
//! keyboard between the bars of one Ilha); Home and End go to the first and the last. Enter and
//! Space do what a click does; up and down do what a turn of the wheel does, on a Widget that
//! has one. Esc lets the keyboard go, and Koema Comp gives it back to the window. A Painel a Widget
//! opens takes the keyboard, and Koema Comp gives it back to the bar, on the Widget, when it goes.
//!
//! What the keyboard reaches is [`super::keys`]'s: the buttons of a bar and the [`keys::item`]s.

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::{Duration, Instant},
};

use gtk4::{self as gtk, gdk, glib, prelude::*};
use gtk4_layer_shell::{KeyboardMode, LayerShell};

use super::{
    keys::{self, Last},
    panel,
};

/// How long after the gesture a bar without the keyboard asks for it still.
const FORGET_AFTER: Duration = Duration::from_millis(1500);

/// The bar's own name in the Tema for what a bar draws, the one that holds the Widgets.
const BAR: &str = "island";

/// The Tema's name for a Widget of the Ilha that is not a button, which the keyboard reaches too.
pub const ITEM: &str = "island-item";

/// How long a bar that stopped asking for the keyboard is given, before it is asked to ask again:
/// GTK sends what it changed at its next frame, and a bar asked at once would never be seen to
/// have stopped, which is how Koema Comp knows a bar starts asking.
const SETTLE: Duration = Duration::from_millis(100);

thread_local! {
    /// How many times a bar has been asked to ask for the keyboard: a timer that was set before
    /// the last of them is of an older ask, and leaves the bars alone.
    static ASKS: Cell<u64> = const { Cell::new(0) };
    /// When a bar of the Ilha last stopped asking for the keyboard.
    static RELEASED: Cell<Option<Instant>> = const { Cell::new(None) };
    /// When Koema Comp's Ilha gesture last came: a leave of the keyboard sooner than
    /// [`FORGET_AFTER`] after it may be an older one's, which came late.
    static LAST_TAKE: Cell<Option<Instant>> = const { Cell::new(None) };
    /// Whether the bar that gets the keyboard next puts it on its first Widget: since a gesture.
    static PLACE: Cell<bool> = const { Cell::new(false) };
    /// The Widget the keyboard goes to once the next bar has it.
    static WALK: RefCell<Option<Walk>> = const { RefCell::new(None) };
}

/// A walk from one bar of the Ilha to the next: `to` asked for the keyboard, and will put it on
/// `widget` when it has it, and `from` stops asking.
struct Walk {
    from: glib::WeakRef<gtk::ApplicationWindow>,
    to: glib::WeakRef<gtk::ApplicationWindow>,
    widget: glib::WeakRef<gtk::Widget>,
}

/// The bars of the Ilha on the monitor of `window`, top to bottom, with what the keyboard reaches
/// on each.
fn bars_of(window: &gtk::ApplicationWindow) -> Vec<(gtk::ApplicationWindow, Vec<gtk::Widget>)> {
    let bars = window
        .monitor()
        .map(|monitor| crate::island_bars::windows_on(&monitor))
        .filter(|bars| bars.contains(window))
        .unwrap_or_else(|| vec![window.clone()]);
    bars.into_iter()
        .map(|bar| {
            let items = keys::items(bar.upcast_ref());
            (bar, items)
        })
        .collect()
}

/// The bar `window` asks for the keyboard no more.
fn forget(window: &gtk::ApplicationWindow) {
    window.set_keyboard_mode(KeyboardMode::None);
    RELEASED.set(Some(Instant::now()));
    GtkWindowExt::set_focus(window, gtk::Widget::NONE);
    window.set_focus_visible(false);
    WALK.with_borrow_mut(|walk| {
        if walk
            .as_ref()
            .is_some_and(|walk| walk.to.upgrade().as_ref() == Some(window))
        {
            walk.take();
        }
    });
}

/// The bar `window`, inactive `after` from now, forgets it asked for the keyboard once it is clear
/// the keyboard left it: not while a Painel of its own is open, which has the keyboard and gives
/// it back, nor sooner than [`FORGET_AFTER`] after a gesture, whose own timer sees to it.
fn forget_once_left(window: glib::WeakRef<gtk::ApplicationWindow>, after: Duration) {
    let asked = ASKS.get();
    glib::timeout_add_local_once(after, move || {
        let Some(bar) = window.upgrade() else {
            return;
        };
        let recent = LAST_TAKE.get().is_some_and(|at| at.elapsed() < FORGET_AFTER);
        if bar.is_active() || bar.keyboard_mode() == KeyboardMode::None || recent || ASKS.get() != asked {
            return;
        }
        // the next bar of a walk still on its way is not one the keyboard left
        let walking = WALK.with_borrow(|walk| {
            walk.as_ref()
                .is_some_and(|walk| walk.to.upgrade().as_ref() == Some(&bar))
        });
        if walking && after.is_zero() {
            return;
        }
        if panel::open_from(&bar) || keys::popover_open(bar.upcast_ref()) {
            return forget_once_left(window, Duration::from_millis(300));
        }
        forget(&bar);
    });
}

/// The keyboard, new on the bar `window`, on its first Widget, with its outline.
fn place(window: &gtk::ApplicationWindow) {
    window.set_focus_visible(true);
    if let Some(first) = keys::items(window.upcast_ref()).first() {
        keys::focus_on(first);
    }
}

/// Makes the bar `window` follow the keyboard once Koema Comp gives it: the keys, the Widget that
/// gets it first, and letting it go when it leaves.
pub fn follow(window: &gtk::ApplicationWindow) {
    let last = Rc::new(RefCell::new(Last::default()));

    window.connect_is_active_notify(|window| {
        if window.keyboard_mode() == KeyboardMode::None {
            return;
        }
        if !window.is_active() {
            forget_once_left(window.downgrade(), Duration::ZERO);
            return;
        }
        // a Painel of this bar closing gives the keyboard back to it: the outline with it
        window.set_focus_visible(true);
        let walk = WALK.with_borrow_mut(|walk| {
            let mine = walk
                .as_ref()
                .is_some_and(|walk| walk.to.upgrade().as_ref() == Some(window));
            if mine { walk.take() } else { None }
        });
        if let Some(walk) = walk {
            // the bar the keyboard left stops asking, and the Widget it was walked to has it
            if let Some(from) = walk.from.upgrade() {
                forget(&from);
            }
            if let Some(widget) = walk.widget.upgrade() {
                keys::focus_on(&widget);
            }
        } else if PLACE.replace(false) {
            place(window);
        }
    });

    // the Widget under the keyboard made anew or gone: the same again, the one at its place, the
    // next bar's, or, with nothing left on the Ilha, the window
    let before: Rc<RefCell<Option<glib::WeakRef<gtk::Widget>>>> = Rc::default();
    // a recovery on its way: where it goes (none: nothing left on this bar)
    let recovering: Rc<RefCell<Option<Option<glib::WeakRef<gtk::Widget>>>>> = Rc::default();
    window.connect_focus_widget_notify({
        let (last, before) = (last.clone(), before.clone());
        move |window| {
            if !window.is_active() || window.keyboard_mode() == KeyboardMode::None {
                return;
            }
            // GTK moves the keyboard by itself to the first Widget it finds when the one it was
            // on goes, and that must not be taken for where the user was
            if recovering.borrow().is_some() {
                return;
            }
            let items = keys::items(window.upcast_ref());
            let gone = (before.borrow().as_ref()).is_some_and(|w| w.upgrade().is_none_or(|w| !w.is_mapped()));
            if let Some(focus) = GtkWindowExt::focus(window).filter(|f| items.contains(f) && !gone) {
                keys::remember(&last, &items, &focus);
                before.replace(Some(focus.downgrade()));
                reveal(&focus);
                return;
            }
            // gone, or on none: the same Widget made anew, or the one at its place
            before.replace(None);
            let target = keys::again(&last.borrow(), &items).map(|at| items[at].downgrade());
            recovering.replace(Some(target));
            // not while the focus moves: that notifies this handler
            let (window, last, before, recovering) =
                (window.clone(), last.clone(), before.clone(), recovering.clone());
            glib::idle_add_local_once(move || {
                let Some(target) = recovering.take() else {
                    return;
                };
                if !window.is_active() || window.keyboard_mode() == KeyboardMode::None {
                    return;
                }
                match target
                    .and_then(|target| target.upgrade())
                    .filter(|target| target.is_mapped())
                {
                    Some(target) => {
                        keys::focus_on(&target);
                        // already there: the focus did not change, and nothing told so
                        let items = keys::items(window.upcast_ref());
                        keys::remember(&last, &items, &target);
                        before.replace(Some(target.downgrade()));
                    }
                    None => nothing_left(&window),
                }
            });
        }
    });

    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    keys.connect_key_pressed(move |keys, key, _, modifiers| {
        let Some(window) = keys.widget().and_downcast::<gtk::ApplicationWindow>() else {
            return glib::Propagation::Proceed;
        };
        if window.keyboard_mode() == KeyboardMode::None {
            return glib::Propagation::Proceed;
        }
        let bars = bars_of(&window);
        // every Widget of the Ilha, top to bottom and left to right, with its bar
        let all: Vec<(&gtk::ApplicationWindow, &gtk::Widget)> = bars
            .iter()
            .flat_map(|(bar, items)| items.iter().map(move |item| (bar, item)))
            .collect();
        // a walk to the next bar still on its way: the keys go on from where it is going
        let pending = WALK.with_borrow(|walk| {
            let walk = walk.as_ref()?;
            Some((walk.to.upgrade()?, walk.widget.upgrade()?))
        });
        let focus = pending
            .as_ref()
            .map(|(_, widget)| widget.clone())
            .or_else(|| GtkWindowExt::focus(&window));
        let at = focus
            .as_ref()
            .and_then(|f| all.iter().position(|(_, item)| *item == f));
        // on none (the Widget under it gone, not yet replaced): where it was
        let at = at.or_else(|| {
            let items = bars
                .iter()
                .find(|(bar, _)| *bar == window)
                .map(|(_, items)| items)?;
            let again = keys::again(&last.borrow(), items)?;
            all.iter().position(|(_, item)| *item == &items[again])
        });
        let go = |to: Option<usize>| {
            if let Some((bar, item)) = to.and_then(|to| all.get(to)) {
                match &pending {
                    // back to the bar it is on: the walk is called off
                    Some((walking, _)) if **bar == window => {
                        forget(walking);
                        keys::focus_on(item);
                    }
                    // on to another Widget of the bar it is walking to
                    Some((walking, _)) if *walking == **bar => WALK.with_borrow_mut(|walk| {
                        if let Some(walk) = walk {
                            walk.widget = item.downgrade();
                        }
                    }),
                    _ if **bar == window => keys::focus_on(item),
                    _ => hand_over(&window, bar, item),
                }
            }
            glib::Propagation::Stop
        };
        let shift = modifiers.contains(gdk::ModifierType::SHIFT_MASK);
        match key {
            gdk::Key::Escape => {
                for (bar, _) in &bars {
                    forget(bar);
                }
                glib::Propagation::Stop
            }
            gdk::Key::Left | gdk::Key::KP_Left => go(at.map_or(Some(0), |at| at.checked_sub(1))),
            gdk::Key::Right | gdk::Key::KP_Right => go(Some(at.map_or(0, |at| at + 1))),
            gdk::Key::Tab if !shift => go(Some(at.map_or(0, |at| at + 1))),
            gdk::Key::ISO_Left_Tab | gdk::Key::Tab => go(at.map_or(Some(0), |at| at.checked_sub(1))),
            gdk::Key::Home | gdk::Key::KP_Home => go(Some(0)),
            gdk::Key::End | gdk::Key::KP_End => go(all.len().checked_sub(1)),
            gdk::Key::Return | gdk::Key::KP_Enter | gdk::Key::space | gdk::Key::KP_Space => {
                if let Some((_, item)) = at.and_then(|at| all.get(at)) {
                    keys::act(item, "activate");
                }
                glib::Propagation::Stop
            }
            gdk::Key::Up | gdk::Key::KP_Up | gdk::Key::Down | gdk::Key::KP_Down => {
                // GTK counts up as the negative way
                let up = matches!(key, gdk::Key::Up | gdk::Key::KP_Up);
                if let Some((_, item)) = at.and_then(|at| all.get(at)) {
                    turn_the_wheel(item, if up { -1.0 } else { 1.0 });
                }
                glib::Propagation::Stop
            }
            _ => glib::Propagation::Proceed,
        }
    });
    window.add_controller(keys);
}

/// How far from the edge of the bar a Widget the keyboard goes to is brought, in px.
const EDGE: f64 = 8.0;

/// Brings `item` into view if its bar scrolls (it does not fit its monitor) and it is out of it.
fn reveal(item: &gtk::Widget) {
    let Some(viewport) = item
        .ancestor(gtk::Viewport::static_type())
        .and_downcast::<gtk::Viewport>()
    else {
        return;
    };
    let Some(scrolled) = viewport.parent().and_downcast::<gtk::ScrolledWindow>() else {
        return;
    };
    let Some(bounds) = viewport.child().and_then(|content| item.compute_bounds(&content)) else {
        return;
    };
    let across = scrolled.hadjustment();
    let (left, right) = (f64::from(bounds.x()), f64::from(bounds.x() + bounds.width()));
    if left < across.value() {
        across.set_value(left - EDGE);
    } else if right > across.value() + across.page_size() {
        across.set_value(right - across.page_size() + EDGE);
    }
}

/// The keyboard from the bar `from` to `widget` on the bar `to`: `to` asks for it, while `from`
/// still has it, which Koema Comp allows between the bars of one Ilha; and puts it on `widget` when
/// it has it, `from` then letting go.
fn hand_over(from: &gtk::ApplicationWindow, to: &gtk::ApplicationWindow, widget: &gtk::Widget) {
    // the same walk asked for again (a key held down): it is on its way
    let on_its_way = WALK.with_borrow(|walk| {
        walk.as_ref().is_some_and(|walk| {
            walk.to.upgrade().as_ref() == Some(to) && walk.widget.upgrade().as_ref() == Some(widget)
        })
    });
    if on_its_way {
        return;
    }
    WALK.set(Some(Walk {
        from: from.downgrade(),
        to: to.downgrade(),
        widget: widget.downgrade(),
    }));
    // a bar still asking is asked to stop first, and one that stopped a moment ago is given the
    // time to be seen to have: only then does it ask, for Koema Comp to see it start
    let wait = if to.keyboard_mode() != KeyboardMode::None {
        to.set_keyboard_mode(KeyboardMode::None);
        SETTLE
    } else {
        RELEASED
            .get()
            .map_or(Duration::ZERO, |at| SETTLE.saturating_sub(at.elapsed()))
    };
    let ask = {
        let to = to.downgrade();
        move || {
            if let Some(to) = to.upgrade() {
                ASKS.set(ASKS.get() + 1);
                to.set_keyboard_mode(KeyboardMode::OnDemand);
                forget_once_left(to.downgrade(), FORGET_AFTER);
            }
        }
    };
    if wait.is_zero() {
        ask();
    } else {
        glib::timeout_add_local_once(wait, ask);
    }
}

/// The bar `window` has nothing left for the keyboard (what it was on went, with the rest of the
/// bar): the nearest bar that has, or the window.
fn nothing_left(window: &gtk::ApplicationWindow) {
    let bars = bars_of(window);
    let here = bars.iter().position(|(bar, _)| bar == window).unwrap_or_default();
    let near = (bars.iter().enumerate())
        .filter(|(_, (bar, items))| bar != window && !items.is_empty())
        .min_by_key(|(at, _)| at.abs_diff(here));
    match near {
        Some((_, (bar, items))) => {
            let item = if bars.iter().position(|(b, _)| b == bar) > Some(here) {
                items.first()
            } else {
                items.last()
            };
            if let Some(item) = item {
                hand_over(window, bar, item);
            }
        }
        None => {
            for (bar, _) in &bars {
                forget(bar);
            }
        }
    }
}

/// One turn of the wheel on `item`, or on the Widget that holds it, if one has a wheel: what a
/// mouse's wheel does there, from the keyboard. `dy` is the way, GTK's: up is negative.
fn turn_the_wheel(item: &gtk::Widget, dy: f64) {
    let mut at = Some(item.clone());
    while let Some(widget) = at {
        // the bar itself turns sideways on a wheel, which is not a value
        if widget.has_css_class(BAR) {
            return;
        }
        for controller in widget.observe_controllers().iter::<glib::Object>().flatten() {
            if let Some(scroll) = controller.downcast_ref::<gtk::EventControllerScroll>()
                && scroll.flags().contains(gtk::EventControllerScrollFlags::VERTICAL)
            {
                scroll.emit_by_name::<bool>("scroll", &[&0.0f64, &dy]);
                return;
            }
        }
        at = widget.parent();
    }
}

/// Koema Comp's Ilha gesture, on `monitor`: the first bar of its Ilha with something for the keyboard
/// asks for it, which Koema Comp then gives it, within a second. With nothing there, the window keeps
/// it.
pub fn take(monitor: &gdk::Monitor) {
    let bars = crate::island_bars::windows_on(monitor);
    let Some(first) = bars.iter().find(|bar| !keys::items(bar.upcast_ref()).is_empty()) else {
        return;
    };
    LAST_TAKE.set(Some(Instant::now()));
    ASKS.set(ASKS.get() + 1);
    PLACE.set(true);
    WALK.take();
    // another bar asked a moment ago, or an older gesture's, must not take the keyboard
    for bar in crate::island_bars::all_windows() {
        if &bar != first && bar.keyboard_mode() != KeyboardMode::None && !bar.is_active() {
            forget(&bar);
        }
    }
    // still asking, from a gesture the bar had no time to forget: asked anew, for Koema Comp to see
    // it asked after this gesture
    if first.keyboard_mode() != KeyboardMode::None {
        first.set_keyboard_mode(KeyboardMode::None);
    }
    first.set_keyboard_mode(KeyboardMode::OnDemand);
    forget_once_left(first.downgrade(), FORGET_AFTER);
    // a bar GTK holds active still, the keyboard's leave not seen, is told of no change when
    // Koema Comp gives the keyboard: placed now
    if first.is_active() && PLACE.replace(false) {
        place(first);
    }
}
