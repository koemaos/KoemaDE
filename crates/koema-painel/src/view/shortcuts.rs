//! The Atalhos page's controls: the shortcut recorder, the lists of terminals and browsers, the
//! user's shortcuts that run a command, and putting every shortcut back to its default. What each
//! shows and what a recorded combination writes come from `koema_painel::shortcuts`.
//!
//! While the recorder waits for a combination it takes every key of its window before the
//! window's own handling (search, Ctrl+F, Tab), and asks the compositor for the keys of its
//! shortcuts too (`gdk::Toplevel::inhibit_system_shortcuts`, the standard
//! keyboard-shortcuts-inhibit protocol, which Koema Comp grants only to the Painel de
//! Configurações). Esc, the button losing the keyboard (a click on a field, another button) or
//! the window losing the focus stops it. A key alone is taken only if no app types or moves
//! with it (`Keys::written`): typing a letter while it waits does nothing.

use std::{
    cell::{Cell, RefCell},
    rc::{Rc, Weak},
};

use gettextrs::gettext;
use gtk4::{self as gtk, gdk, glib, glib::translate::IntoGlib, prelude::*};
use koema_config::{
    shortcuts::{Action, Keys, Keysym, Modifier, matched_key},
    toml_edit::value,
};
use koema_painel::{
    App, Control, Setting,
    shortcuts::{self, Change, Recorded, Target},
};

use super::{Painel, Write, clear};

impl Painel {
    /// The run mode of the files as last read, which the Atalhos page's buttons act for: never
    /// the one their page was built with, which an unanswered question leaves outside Koema Comp's.
    pub(super) fn mode(&self) -> Modifier {
        (self.pages.borrow().iter().flat_map(|page| &page.settings))
            .find_map(|setting| match setting.control {
                Control::ResetShortcuts { mode, .. } => Some(mode),
                _ => None,
            })
            .unwrap_or(Modifier::Super)
    }

    /// Writes `changes` to `koema-comp.toml` in one step and shows the files as they are then.
    fn apply(self: &Rc<Self>, mode: Modifier, changes: &[Change]) {
        if self.updating.get() {
            return;
        }
        if let Err(error) = shortcuts::apply(&self.dir, mode, changes) {
            // shortcut: only logged, as `Painel::write` does; show it in the window when a write
            // the Painel cannot redo by itself fails for users
            eprintln!(
                "{} {error}",
                gettext("Painel de Configurações: o atalho não foi gravado:")
            );
        }
        self.reload();
    }

    /// Records `keys` for `target`, asking first when another shortcut has them; `then` runs
    /// once they are written.
    fn record(self: &Rc<Self>, mode: Modifier, target: Target, keys: Keys, then: impl Fn() + 'static) {
        let in_force = shortcuts::in_force(&self.dir, Some(mode));
        self.decide(mode, keys, shortcuts::record(&in_force, &target, keys), then);
    }

    /// Puts `action` back to its default combination, asking first as [`Painel::record`] does.
    pub(super) fn reset_action(self: &Rc<Self>, mode: Modifier, action: Action) {
        let in_force = shortcuts::in_force(&self.dir, Some(mode));
        let recorded = shortcuts::reset(&in_force, action);
        match action.default_keys(mode) {
            Some(keys) => self.decide(mode, keys, recorded, || {}),
            None => {
                if let Recorded::Write(changes) = recorded {
                    self.apply(mode, &changes);
                }
            }
        }
    }

    /// Writes what recording `keys` does, asking first when another shortcut has them.
    fn decide(self: &Rc<Self>, mode: Modifier, keys: Keys, recorded: Recorded, then: impl Fn() + 'static) {
        match recorded {
            Recorded::Write(changes) => {
                self.apply(mode, &changes);
                then();
            }
            Recorded::Clash { other, replace } => {
                let message = gettext("A combinação {keys} já é de: {other}.")
                    .replace("{keys}", &keys.resolved(mode).to_string())
                    .replace("{other}", &other);
                let (detail, buttons) = match &replace {
                    Ok(_) => (
                        gettext("Trocar passa a combinação para cá, e {other} fica sem atalho.")
                            .replace("{other}", &other),
                        vec![gettext("Cancelar"), gettext("Trocar")],
                    ),
                    Err(why) => (why.clone(), vec![gettext("Cancelar")]),
                };
                let dialog = gtk::AlertDialog::builder()
                    .modal(true)
                    .message(message)
                    .detail(detail)
                    .buttons(buttons)
                    .cancel_button(0)
                    .default_button(0)
                    .build();
                let painel = Rc::downgrade(self);
                let parent = self.window.clone().upcast::<gtk::Window>();
                dialog.choose(Some(&parent), None::<&gtk::gio::Cancellable>, move |chosen| {
                    if let (Ok(1), Ok(changes), Some(painel)) = (chosen, &replace, painel.upgrade()) {
                        painel.apply(mode, changes);
                        then();
                    }
                });
            }
        }
    }
}

/// A recorder waiting for a combination, in some window.
struct Waiting {
    window: gtk::Window,
    keys: gtk::EventControllerKey,
    focus: glib::SignalHandlerId,
    /// The button losing the keyboard.
    blur: glib::SignalHandlerId,
    button: gtk::Button,
    label: String,
}

thread_local! {
    /// The one recorder waiting, if any.
    static WAITING: RefCell<Option<Waiting>> = const { RefCell::new(None) };
}

fn toplevel(window: &gtk::Window) -> Option<gdk::Toplevel> {
    window.surface().and_downcast::<gdk::Toplevel>()
}

/// Stops the recorder waiting, if any: its window has its keys and the compositor's back.
/// Whether one was waiting.
fn stop() -> bool {
    let Some(waiting) = WAITING.take() else {
        return false;
    };
    waiting.window.remove_controller(&waiting.keys);
    waiting.window.disconnect(waiting.focus);
    waiting.button.disconnect(waiting.blur);
    if let Some(toplevel) = toplevel(&waiting.window) {
        toplevel.restore_system_shortcuts();
    }
    waiting.button.set_label(&waiting.label);
    waiting.button.remove_css_class("recording");
    true
}

/// `label` on `button`, or for after its recorder stops while it waits.
fn set_label(button: &gtk::Button, label: &str) {
    WAITING.with_borrow_mut(|waiting| match waiting {
        Some(waiting) if waiting.button == *button => waiting.label = label.to_owned(),
        _ => button.set_label(label),
    });
}

/// Makes `button` wait for a combination, given to `done` as the file writes it for `mode`.
fn start(button: &gtk::Button, mode: Modifier, done: impl Fn(Keys) + 'static) {
    stop();
    let Some(window) = button.root().and_downcast::<gtk::Window>() else {
        return;
    };
    let label = button.label().unwrap_or_default().to_string();
    button.set_label(&gettext("Aperte a combinação… (Esc cancela)"));
    button.add_css_class("recording");
    let keys = gtk::EventControllerKey::new();
    // before the window's search, Ctrl+F and Tab
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    let done = Rc::new(done);
    keys.connect_key_pressed(move |controller, keyval, keycode, state| {
        let held = state
            & (gdk::ModifierType::SHIFT_MASK
                | gdk::ModifierType::CONTROL_MASK
                | gdk::ModifierType::ALT_MASK
                | gdk::ModifierType::SUPER_MASK);
        let pressed = match keyval == gdk::Key::Escape && held.is_empty() {
            true => None,
            false => match pressed(controller, keyval, keycode, held, mode) {
                Some(keys) => Some(keys),
                // no combination yet (a modifier alone, a letter alone): wait
                None => return glib::Propagation::Stop,
            },
        };
        // not inside the handler of the controller it takes away; a key repeated meanwhile
        // finds it stopped
        let done = done.clone();
        glib::idle_add_local_once(move || {
            if stop()
                && let Some(keys) = pressed
            {
                done(keys);
            }
        });
        glib::Propagation::Stop
    });
    window.add_controller(keys.clone());
    let focus = window.connect_is_active_notify(|window| {
        if !window.is_active() {
            stop();
        }
    });
    // a click on anything else that takes the keyboard stops it
    button.grab_focus();
    let blur = button.connect_has_focus_notify(|button| {
        if !button.has_focus() {
            stop();
        }
    });
    if let Some(toplevel) = toplevel(&window) {
        toplevel.inhibit_system_shortcuts(None::<&gdk::Event>);
    }
    WAITING.set(Some(Waiting {
        window,
        keys,
        focus,
        blur,
        button: button.clone(),
        label,
    }));
}

/// The key pressed with `held`, as the file writes it for `mode`: the key Koema Comp matches in any
/// layout ([`matched_key`]), from the unshifted keysym of the key in each layout of the keymap.
fn pressed(
    controller: &gtk::EventControllerKey,
    keyval: gdk::Key,
    keycode: u32,
    held: gdk::ModifierType,
    mode: Modifier,
) -> Option<Keys> {
    let layout = controller
        .current_event()
        .and_then(|event| event.downcast::<gdk::KeyEvent>().ok())
        .map_or(0, |event| event.layout() as usize);
    let mut by_layout = Vec::new();
    let display = controller.widget().map(|widget| widget.display());
    for (key, sym) in display.and_then(|d| d.map_keycode(keycode)).unwrap_or_default() {
        if key.level() == 0 {
            let group = key.group() as usize;
            if by_layout.len() <= group {
                by_layout.resize(group + 1, Keysym::NoSymbol);
            }
            by_layout[group] = Keysym::new(sym.into_glib());
        }
    }
    let key = match matched_key(&by_layout, layout) {
        Keysym::NoSymbol => Keysym::new(keyval.to_lower().into_glib()),
        key => key,
    };
    Keys {
        main: false,
        logo: held.contains(gdk::ModifierType::SUPER_MASK),
        alt: held.contains(gdk::ModifierType::ALT_MASK),
        ctrl: held.contains(gdk::ModifierType::CONTROL_MASK),
        shift: held.contains(gdk::ModifierType::SHIFT_MASK),
        key,
    }
    .written(mode)
}

/// The controls of the Atalhos page.
pub(super) enum Input {
    /// An action's combination: the recorder, and the button that leaves it without one.
    Keys {
        root: gtk::Box,
        record: gtk::Button,
        remove: gtk::Button,
    },
    Program {
        list: gtk::DropDown,
        /// Each row's app file id.
        ids: Rc<RefCell<Vec<String>>>,
    },
    Commands {
        root: gtk::Box,
        rows: gtk::Box,
        painel: Weak<Painel>,
    },
    ResetShortcuts(gtk::Button),
}

impl Input {
    /// The control of `model`, if it is one of this page's.
    pub(super) fn new(painel: &Rc<Painel>, model: &Setting, write: &Write) -> Option<Self> {
        let weak = Rc::downgrade(painel);
        Some(match &model.control {
            &Control::Keys { action, .. } => {
                let root = gtk::Box::new(gtk::Orientation::Horizontal, 6);
                let record = gtk::Button::new();
                record.add_css_class("keys");
                record.set_tooltip_text(Some(&gettext("Gravar outra combinação")));
                let painel = weak.clone();
                record.connect_clicked(move |button| {
                    let Some(mode) = painel.upgrade().map(|painel| painel.mode()) else {
                        return;
                    };
                    let painel = painel.clone();
                    start(button, mode, move |keys| {
                        if let Some(painel) = painel.upgrade() {
                            painel.record(mode, Target::Action(action), keys, || {});
                        }
                    });
                });
                let remove = gtk::Button::from_icon_name("edit-clear-symbolic");
                remove.add_css_class("flat");
                remove.set_tooltip_text(Some(&gettext("Deixar sem atalho")));
                remove.update_property(&[gtk::accessible::Property::Label(&format!(
                    "{}: {}",
                    gettext("Deixar sem atalho"),
                    model.name
                ))]);
                remove.connect_clicked(move |_| {
                    if let Some(painel) = weak.upgrade() {
                        painel.apply(painel.mode(), &shortcuts::remove(action));
                    }
                });
                root.append(&record);
                root.append(&remove);
                Self::Keys { root, record, remove }
            }
            Control::Program(_) => {
                let list = gtk::DropDown::from_strings(&[]);
                let ids: Rc<RefCell<Vec<String>>> = Rc::default();
                let (chosen, write) = (ids.clone(), write.clone());
                list.connect_selected_notify(move |list| {
                    if let Some(id) = chosen.borrow().get(list.selected() as usize) {
                        write(Some(value(id.as_str())));
                    }
                });
                Self::Program { list, ids }
            }
            Control::Commands { .. } => {
                let root = gtk::Box::new(gtk::Orientation::Vertical, 8);
                let rows = gtk::Box::new(gtk::Orientation::Vertical, 4);
                root.append(&rows);
                let add = gtk::Button::with_label(&gettext("Novo atalho"));
                add.set_halign(gtk::Align::Start);
                let painel = weak.clone();
                add.connect_clicked(move |_| {
                    if let Some(painel) = painel.upgrade() {
                        edit_command(&painel, painel.mode(), None);
                    }
                });
                root.append(&add);
                Self::Commands {
                    root,
                    rows,
                    painel: weak,
                }
            }
            Control::ResetShortcuts { .. } => {
                let button = gtk::Button::with_label(&gettext("Voltar todos ao padrão"));
                button.connect_clicked(move |_| {
                    let Some(painel) = weak.upgrade() else { return };
                    let mode = painel.mode();
                    match shortcuts::reset_all(&shortcuts::in_force(&painel.dir, Some(mode))) {
                        Ok(changes) => painel.apply(mode, &changes),
                        Err(why) => gtk::AlertDialog::builder()
                            .modal(true)
                            .message(gettext("Os atalhos não voltaram ao padrão."))
                            .detail(why)
                            .buttons([gettext("Fechar")])
                            .build()
                            .show(Some(&painel.window)),
                    }
                });
                Self::ResetShortcuts(button)
            }
            _ => return None,
        })
    }

    pub(super) fn widget(&self) -> gtk::Widget {
        match self {
            Self::Keys { root, .. } => root.clone().upcast(),
            Self::Program { list, .. } => list.clone().upcast(),
            Self::Commands { root, .. } => root.clone().upcast(),
            Self::ResetShortcuts(button) => button.clone().upcast(),
        }
    }

    pub(super) fn focus(&self) {
        match self {
            Self::Keys { record, .. } => record.grab_focus(),
            other => other.widget().child_focus(gtk::DirectionType::TabForward),
        };
    }

    /// Shows the option as the files have it now.
    pub(super) fn set(&self, model: &Setting) {
        match (self, &model.control) {
            (Self::Keys { record, remove, .. }, Control::Keys { shown, removable, .. }) => {
                set_label(record, shown);
                record.update_property(&[gtk::accessible::Property::Label(&format!(
                    "{}: {shown}",
                    model.name
                ))]);
                let none = model.value.as_str() == Some("");
                remove.set_sensitive(*removable && !none);
            }
            (Self::Program { list, ids }, Control::Program(apps)) => {
                let new: Vec<String> = apps.iter().map(|app| app.id.clone()).collect();
                if *ids.borrow() != new {
                    let names: Vec<&str> = apps.iter().map(|app: &App| app.name.as_str()).collect();
                    // the ids first: the new model selects its first row, read by the handler
                    *ids.borrow_mut() = new;
                    list.set_model(Some(&gtk::StringList::new(&names)));
                }
                let chosen = model.value.as_str().unwrap_or_default();
                if let Some(i) = ids.borrow().iter().position(|id| id == chosen)
                    && list.selected() != i as u32
                {
                    list.set_selected(i as u32);
                }
            }
            (Self::Commands { rows, painel, .. }, Control::Commands { rows: shown, mode }) => {
                clear(rows);
                for (index, (keys, command)) in shown.iter().enumerate() {
                    rows.append(&command_row(painel, *mode, index, keys, command));
                }
            }
            (Self::ResetShortcuts(button), Control::ResetShortcuts { changed, .. }) => {
                button.set_sensitive(*changed);
            }
            _ => {}
        }
    }
}

fn command_row(painel: &Weak<Painel>, mode: Modifier, index: usize, keys: &str, command: &str) -> gtk::Box {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    row.add_css_class("app-row");
    let keys_label = gtk::Label::builder()
        .label(keys)
        .xalign(0.0)
        .width_chars(16)
        .build();
    keys_label.add_css_class("keys");
    row.append(&keys_label);
    row.append(
        &gtk::Label::builder()
            .label(command)
            .xalign(0.0)
            .hexpand(true)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .build(),
    );
    for (icon, label, delete) in [
        ("document-edit-symbolic", gettext("Editar"), false),
        ("user-trash-symbolic", gettext("Apagar"), true),
    ] {
        let button = gtk::Button::from_icon_name(icon);
        button.add_css_class("flat");
        button.set_tooltip_text(Some(&label));
        button.update_property(&[gtk::accessible::Property::Label(&format!("{label}: {command}"))]);
        let painel = painel.clone();
        button.connect_clicked(move |_| {
            let Some(painel) = painel.upgrade() else { return };
            match delete {
                true => {
                    let in_force = shortcuts::in_force(&painel.dir, Some(mode));
                    painel.apply(mode, &shortcuts::delete_custom(&in_force, index));
                }
                false => edit_command(&painel, mode, Some(index)),
            }
        });
        row.append(&button);
    }
    row
}

/// The window that makes a shortcut of the user's, or edits the one at `index`: its combination,
/// recorded, and its command, typed.
fn edit_command(painel: &Rc<Painel>, mode: Modifier, index: Option<usize>) {
    let in_force = shortcuts::in_force(&painel.dir, Some(mode));
    let old = index.and_then(|i| in_force.custom.get(i).cloned());
    let dialog = gtk::Window::builder()
        .title(gettext("Atalho que roda um comando"))
        .modal(true)
        .transient_for(&painel.window)
        .default_width(420)
        .build();
    dialog.add_css_class("koema-painel");
    let column = gtk::Box::new(gtk::Orientation::Vertical, 12);
    column.add_css_class("card");
    let keys: Rc<Cell<Option<Keys>>> = Rc::new(Cell::new(old.as_ref().map(|old| old.keys)));
    let shown = move |keys: Option<Keys>| match keys {
        Some(keys) => keys.resolved(mode).to_string(),
        None => gettext("Gravar a combinação"),
    };
    let label = |text: String| {
        let label = gtk::Label::builder().label(text).xalign(0.0).build();
        label.add_css_class("card-name");
        label
    };
    column.append(&label(gettext("Combinação")));
    let record = gtk::Button::with_label(&shown(keys.get()));
    record.add_css_class("keys");
    record.set_halign(gtk::Align::Start);
    record.connect_clicked(glib::clone!(
        #[strong]
        keys,
        move |button| {
            let (keys, button_after) = (keys.clone(), button.clone());
            // `done` runs once the recorder stopped and put the old label back
            start(button, mode, move |recorded| {
                keys.set(Some(recorded));
                button_after.set_label(&shown(Some(recorded)));
            });
        }
    ));
    column.append(&record);
    column.append(&label(gettext("Comando")));
    let entry = gtk::Entry::builder()
        .placeholder_text(gettext("Por exemplo: firefox --new-window"))
        .text(
            old.map(|old| shortcuts::command_text(&old.command))
                .unwrap_or_default(),
        )
        .build();
    entry.update_property(&[gtk::accessible::Property::Label(&gettext("Comando"))]);
    column.append(&entry);
    let why = gtk::Label::builder()
        .xalign(0.0)
        .wrap(true)
        .visible(false)
        .build();
    why.add_css_class("card-why");
    column.append(&why);
    let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    buttons.set_halign(gtk::Align::End);
    let cancel = gtk::Button::with_label(&gettext("Cancelar"));
    cancel.connect_clicked(glib::clone!(
        #[weak]
        dialog,
        move |_| dialog.close()
    ));
    let save = gtk::Button::with_label(&gettext("Gravar"));
    save.add_css_class("suggested-action");
    let weak = Rc::downgrade(painel);
    save.connect_clicked(glib::clone!(
        #[weak]
        dialog,
        #[weak]
        entry,
        #[weak]
        why,
        move |_| {
            let Some(painel) = weak.upgrade() else { return };
            let command = shortcuts::parse_command(&entry.text());
            let problem = match (keys.get(), command) {
                (None, _) => gettext("Grave a combinação."),
                (_, Err(reason)) => reason,
                (Some(keys), Ok(command)) => {
                    let target = Target::Custom { index, command };
                    painel.record(mode, target, keys, move || dialog.close());
                    return;
                }
            };
            why.set_label(&problem);
            why.set_visible(true);
        }
    ));
    buttons.append(&cancel);
    buttons.append(&save);
    column.append(&buttons);
    dialog.set_child(Some(&column));
    dialog.present();
}
