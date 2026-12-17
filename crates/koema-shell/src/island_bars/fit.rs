//! What a bar of the Ilha does when its Widgets do not fit its monitor, after the title of the
//! media has shrunk to its floor: the last Widgets that do not fit are hidden, and come back by
//! themselves when there is room. The bar scrolling is what is left for a monitor too narrow even
//! for the first Widget.
//!
//! A Widget is hidden by the box it sits in, never by its own visibility: a Widget that comes and
//! goes (the media, with no player) keeps its say on it, and what the room hid is not forgotten.
//! A hidden Widget is unmapped, so the keyboard and a screen reader do not reach it, and the keyboard
//! on it goes to the neighbour that is left ([`crate::bar::island_keys`]).

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

use gtk4::{self as gtk, glib, prelude::*};

/// How often a bar with a hidden Widget looks for room to bring it back.
const POLL: std::time::Duration = std::time::Duration::from_millis(250);

/// A Widget of a bar and the box it sits in.
struct Slot {
    slot: gtk::Box,
    view: gtk::Widget,
    /// Hidden by the room.
    squeezed: Cell<bool>,
    /// The width it took when it was hidden, which it needs again to come back.
    width: Cell<i32>,
}

impl Slot {
    /// The box shows what the Widget wants shown, unless the room hid it.
    fn follow(&self) {
        if self.squeezed.get() && !self.view.get_visible() {
            self.squeezed.set(false);
        }
        self.slot
            .set_visible(self.view.get_visible() && !self.squeezed.get());
    }

    /// Hidden, remembering the `width` that left with it.
    fn squeeze(&self, width: impl Fn() -> i32) {
        let before = width();
        self.squeezed.set(true);
        self.slot.set_visible(false);
        self.width.set(before - width());
    }

    fn release(&self) {
        self.squeezed.set(false);
        self.slot.set_visible(self.view.get_visible());
    }
}

#[derive(Clone)]
pub struct Fit(Rc<Inner>);

struct Inner {
    content: gtk::Box,
    held: gtk::ScrolledWindow,
    slots: RefCell<Vec<Rc<Slot>>>,
    /// A check on its way, before the next frame.
    waking: Cell<bool>,
    /// The look every [`POLL`] is running.
    polling: Cell<bool>,
}

impl Fit {
    /// For the Widgets of `content`, which `held` shows up to its `max_content_width`.
    pub fn new(content: &gtk::Box, held: &gtk::ScrolledWindow) -> Self {
        let fit = Self(Rc::new(Inner {
            content: content.clone(),
            held: held.clone(),
            slots: RefCell::default(),
            waking: Cell::new(false),
            polling: Cell::new(false),
        }));
        // the bar grew past its monitor, or the monitor changed
        let weak = Rc::downgrade(&fit.0);
        let wake = move || {
            if let Some(inner) = weak.upgrade() {
                Fit(inner).wake();
            }
        };
        let on_change = wake.clone();
        held.hadjustment().connect_changed(move |_| on_change());
        held.connect_max_content_width_notify(move |_| wake());
        fit
    }

    /// The bar's content.
    pub fn content(&self) -> gtk::Box {
        self.0.content.clone()
    }

    /// Forgets the Widgets it knew, for the ones the bar is filled with next.
    pub fn clear(&self) {
        self.0.slots.borrow_mut().clear();
    }

    /// The box `view` sits in on the bar, to be put in a Zona in its place.
    pub fn place(&self, view: gtk::Widget) -> gtk::Widget {
        let slot = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        slot.append(&view);
        let slot = Rc::new(Slot {
            slot,
            view: view.clone(),
            squeezed: Cell::new(false),
            width: Cell::new(0),
        });
        slot.follow();
        let weak = Rc::downgrade(&slot);
        let fit = Rc::downgrade(&self.0);
        view.connect_visible_notify(move |_| {
            if let (Some(slot), Some(inner)) = (weak.upgrade(), fit.upgrade()) {
                slot.follow();
                Fit(inner).wake();
            }
        });
        let shown = slot.slot.clone().upcast();
        self.0.slots.borrow_mut().push(slot);
        shown
    }

    /// Checks the bar before the next frame, once however many times it is asked.
    pub fn wake(&self) {
        if self.0.waking.replace(true) {
            return;
        }
        let fit = self.clone();
        glib::idle_add_local_full(glib::Priority::HIGH, move || {
            fit.0.waking.set(false);
            fit.settle();
            glib::ControlFlow::Break
        });
    }

    /// While a Widget is hidden, looks again every so often: what freed room for it (a title that
    /// got shorter) tells nothing to wake the check, and a frame clock that ticks for it would
    /// never let a small machine idle.
    fn poll(&self) {
        let slots = self.0.slots.borrow();
        if !slots.iter().any(|slot| slot.squeezed.get()) || self.0.polling.replace(true) {
            return;
        }
        // weak: a bar taken off the screen with a Widget hidden would be kept, and looked at, for ever
        let fit = Rc::downgrade(&self.0);
        glib::timeout_add_local(POLL, move || {
            let Some(fit) = fit.upgrade().map(Fit) else {
                return glib::ControlFlow::Break;
            };
            fit.settle();
            let squeezed = fit.0.slots.borrow().iter().any(|slot| slot.squeezed.get());
            if !squeezed {
                fit.0.polling.set(false);
            }
            if squeezed {
                glib::ControlFlow::Continue
            } else {
                glib::ControlFlow::Break
            }
        });
    }

    /// Hides the last Widgets until the bar fits its room at its narrowest (the media's title at its
    /// floor), and brings the first hidden one back if it fits with all it has now. The same rule
    /// both ways: what hides a Widget is what keeps the next check from showing it again.
    pub fn settle(&self) {
        let Inner {
            content, held, slots, ..
        } = &*self.0;
        let room = held.max_content_width();
        let width = || content.measure(gtk::Orientation::Horizontal, -1).0;
        let slots = slots.borrow();
        for slot in slots.iter() {
            slot.follow();
        }
        // the first Widget stays, for the bar to scroll when not even it fits
        while width() > room && slots.iter().filter(|slot| slot.slot.get_visible()).count() > 1 {
            let Some(last) = slots.iter().rev().find(|slot| slot.slot.get_visible()) else {
                break;
            };
            last.squeeze(width);
        }
        if let Some(first) = slots.iter().find(|slot| slot.squeezed.get())
            && width() + first.width.get() <= room
        {
            first.release();
            let with = width();
            if with > room {
                first.squeeze(width);
            }
        }
        drop(slots);
        self.poll();
    }
}
