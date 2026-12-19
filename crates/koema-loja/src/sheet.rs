//! The question the Loja puts in its own window: a card over the page, with the page out of reach
//! until it is answered. It is not a window of its own, so that nothing piles up and nothing takes
//! the keyboard from another program: whoever asks from outside (an address, a file) can only make
//! this card appear, and only when none is up.
//!
//! Against a click or a key that was on its way when the card came up (T14): the buttons that
//! answer yes are out of reach for [`GUARD_MS`] ms after the card shows and until what it asks about
//! is known; the keyboard lands on "Cancelar", the last button, which only closes the card. A
//! card answered is followed by [`COOLDOWN`] in which no address from outside makes another.

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::{Duration, Instant},
};

use gettextrs::gettext;
use gtk4::{self as gtk, gdk, glib, prelude::*};
use koema_painel::layout;

use crate::{loja::Loja, views::text};

pub const GUARD_MS: u64 = 700;
pub const COOLDOWN: Duration = Duration::from_secs(3);

/// What the Loja keeps of the card that is up.
#[derive(Default)]
pub struct Shared {
    pub overlay: RefCell<Option<gtk::Overlay>>,
    current: RefCell<Option<Rc<Card>>>,
    closed: Cell<Option<Instant>>,
}

pub struct Card {
    scrim: gtk::Box,
    guarded: RefCell<Vec<gtk::Button>>,
    elapsed: Cell<bool>,
    ready: Cell<bool>,
    cancel: Box<dyn Fn()>,
    came_from: glib::WeakRef<gtk::Widget>,
}

impl Card {
    /// What the card asks about is known: the guarded buttons come within reach (after the guard).
    pub fn ready(&self) {
        self.ready.set(true);
        self.enable();
    }

    /// Whether what the card asks is in order: the guarded buttons are within reach only then (and
    /// after the guard), as often as it changes.
    pub fn allow(&self, ok: bool) {
        self.ready.set(ok);
        for button in self.guarded.borrow().iter() {
            button.set_sensitive(ok && self.elapsed.get());
        }
    }

    fn enable(&self) {
        if self.elapsed.get() && self.ready.get() {
            for button in self.guarded.borrow().iter() {
                button.set_sensitive(true);
            }
        }
    }
}

pub struct Choice {
    pub label: String,
    pub primary: bool,
    /// Out of reach until the card is ready and the guard has passed.
    pub guarded: bool,
    pub act: Box<dyn Fn()>,
}

impl Choice {
    pub fn new(label: &str, act: impl Fn() + 'static) -> Self {
        Self { label: label.to_owned(), primary: false, guarded: false, act: Box::new(act) }
    }

    pub fn yes(label: &str, act: impl Fn() + 'static) -> Self {
        Self { primary: true, guarded: true, ..Self::new(label, act) }
    }
}

impl Loja {
    /// Whether a request from outside may make a card now: none is up and the last was not just
    /// answered.
    pub fn may_ask_from_outside(&self) -> bool {
        self.sheets.current.borrow().is_none() && self.sheets.closed.get().is_none_or(|at| at.elapsed() >= COOLDOWN)
    }

    /// Whether a card is up now.
    pub fn card_is_up(&self) -> bool {
        self.sheets.current.borrow().is_some()
    }

    /// A card with `title`, the `body` and the `choices` (the last one is "Cancelar": the keyboard
    /// starts on it and Esc is it). Nothing when a card is already up.
    pub fn open_card(self: &Rc<Self>, title: &str, body: &gtk::Box, choices: Vec<Choice>) -> Option<Rc<Card>> {
        if self.sheets.current.borrow().is_some() {
            return None;
        }
        let overlay = self.sheets.overlay.borrow().clone()?;
        let scrim = gtk::Box::new(gtk::Orientation::Vertical, 0);
        scrim.add_css_class("sheet-scrim");
        scrim.set_valign(gtk::Align::Fill);
        let card = gtk::Box::new(gtk::Orientation::Vertical, 16);
        card.add_css_class("sheet");
        card.set_accessible_role(gtk::AccessibleRole::Dialog);
        card.update_property(&[gtk::accessible::Property::Label(title), gtk::accessible::Property::Modal(true)]);
        let head = text(title, &["sheet-title"]);
        head.set_accessible_role(gtk::AccessibleRole::Heading);
        card.append(&head);
        card.append(body);
        let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        buttons.set_halign(gtk::Align::End);
        buttons.set_margin_top(8);
        card.append(&buttons);
        scrim.append(&{
            let clamp = layout::Clamp::new(&card, 640);
            clamp.set_valign(gtk::Align::Center);
            clamp.set_vexpand(true);
            clamp
        });

        let weak = Rc::downgrade(self);
        let mut acts: Vec<Rc<dyn Fn()>> = Vec::new();
        let mut guarded = Vec::new();
        let mut last = None;
        for choice in choices {
            let button = gtk::Button::with_label(&choice.label);
            if choice.primary {
                button.add_css_class("primary");
            }
            if choice.guarded {
                button.set_sensitive(false);
                guarded.push(button.clone());
            }
            let act: Rc<dyn Fn()> = Rc::from(choice.act);
            acts.push(act.clone());
            let weak = weak.clone();
            button.connect_clicked(move |_| {
                if let Some(loja) = weak.upgrade() {
                    loja.close_card();
                }
                act();
            });
            buttons.append(&button);
            last = Some(button);
        }
        let cancel = acts.last().cloned().unwrap_or_else(|| Rc::new(|| {}));
        let this = Rc::new(Card {
            scrim: scrim.clone(),
            guarded: RefCell::new(guarded),
            elapsed: Cell::new(false),
            ready: Cell::new(false),
            cancel: Box::new({
                let cancel = cancel.clone();
                move || cancel()
            }),
            came_from: gtk::prelude::GtkWindowExt::focus(&self.window).map(|w| w.downgrade()).unwrap_or_default(),
        });
        // Esc is "Cancelar", before the window's own Esc (which goes back a page)
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let weak_loja = Rc::downgrade(self);
        keys.connect_key_pressed(move |_, key, _, _| {
            if key != gdk::Key::Escape {
                return glib::Propagation::Proceed;
            }
            if let Some(loja) = weak_loja.upgrade() {
                // an open list inside the card (the AUR's "Trocar") closes first, and the card stays
                let mut focus = gtk::prelude::GtkWindowExt::focus(&loja.window);
                while let Some(widget) = focus {
                    if widget.has_css_class("closes-on-esc") && widget.is_visible() {
                        let _ = widget.activate_action("pick.close", None);
                        return glib::Propagation::Stop;
                    }
                    focus = widget.parent();
                }
                let card = loja.sheets.current.borrow().clone();
                loja.close_card();
                if let Some(card) = card {
                    (card.cancel)();
                }
            }
            glib::Propagation::Stop
        });
        scrim.add_controller(keys);
        // the page behind is out of reach: neither the pointer nor the keyboard gets to it
        if let Some(page) = overlay.child() {
            page.set_sensitive(false);
        }
        overlay.add_overlay(&scrim);
        *self.sheets.current.borrow_mut() = Some(this.clone());
        if let Some(button) = last {
            button.grab_focus();
        }
        let weak_card = Rc::downgrade(&this);
        glib::timeout_add_local_once(Duration::from_millis(GUARD_MS), move || {
            if let Some(card) = weak_card.upgrade() {
                card.elapsed.set(true);
                card.enable();
            }
        });
        Some(this)
    }

    /// Takes the card down and gives the page back, the keyboard where it was.
    pub fn close_card(&self) {
        let Some(card) = self.sheets.current.borrow_mut().take() else { return };
        self.sheets.closed.set(Some(Instant::now()));
        if let Some(overlay) = &*self.sheets.overlay.borrow() {
            overlay.remove_overlay(&card.scrim);
            if let Some(page) = overlay.child() {
                page.set_sensitive(true);
            }
        }
        if let Some(widget) = card.came_from.upgrade() {
            widget.grab_focus();
        }
    }

    /// A card that only says something: "Entendi", or the one choice besides.
    pub fn say(self: &Rc<Self>, title: &str, said: &str, extra: Option<Choice>) -> Option<Rc<Card>> {
        let body = gtk::Box::new(gtk::Orientation::Vertical, 8);
        body.append(&text(said, &["description-text"]));
        let mut choices: Vec<Choice> = extra.into_iter().collect();
        choices.push(Choice::new(&gettext("Fechar"), || {}));
        let card = self.open_card(title, &body, choices)?;
        card.ready();
        Some(card)
    }
}

/// A question that is not a card, as one thing for a screen reader: `question` holds the words and
/// the buttons, so that the keyboard entering it (on "Cancelar") makes the reader say the question
/// (the name) and then what comes with it, such as the list of accesses (the description), as it
/// says a card's. It is a `Dialog` like the card's; it is not marked modal, because the page
/// around it is still there. Role first: it can only be set on a box not yet shown.
pub fn as_question(question: &gtk::Box, name: &str, said: &[String]) {
    question.set_accessible_role(gtk::AccessibleRole::Dialog);
    question.update_property(&[gtk::accessible::Property::Label(name)]);
    describe(question, said);
}

/// The lines that go with a question's name, one to a line; none, none.
pub fn describe(question: &gtk::Box, said: &[String]) {
    if !said.is_empty() {
        question.update_property(&[gtk::accessible::Property::Description(&said.join("\n"))]);
    }
}

/// The last button of `parent`, however deep: where the keyboard lands on a question.
pub fn last_button(parent: &gtk::Widget) -> Option<gtk::Button> {
    let mut child = parent.last_child();
    while let Some(widget) = child {
        if let Some(button) = widget.downcast_ref::<gtk::Button>() {
            return Some(button.clone());
        }
        if let Some(button) = last_button(&widget) {
            return Some(button);
        }
        child = widget.prev_sibling();
    }
    None
}
