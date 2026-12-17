//! The Tiling page's preview: four windows with the room between them, the margin around them
//! and each state's border, as `[tiling]` has them. And its rules by app: the list, and the
//! window that makes or edits one.

use std::{
    cell::{Cell, RefCell},
    rc::{Rc, Weak},
};

use gettextrs::gettext;
use gtk4::{self as gtk, gdk, glib, prelude::*};
use koema_config::koema_comp::{COMPARISONS, RuleAction, RuleChange, RuleDraft, Tiling};
use koema_painel::{
    Control, Setting,
    tiling::{RuleRow, action_name, change, comparisons},
};

use super::{Painel, clear};

/// Only shown: the pointer and the keyboard pass it by.
pub(super) struct Sample {
    pub(super) root: gtk::Box,
    windows: gtk::Grid,
    /// The borders, which only a style sheet draws.
    provider: gtk::CssProvider,
    shown: RefCell<Option<Tiling>>,
}

impl Sample {
    pub(super) fn new() -> Self {
        let root = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .accessible_role(gtk::AccessibleRole::Group)
            .build();
        root.add_css_class("bar-stage");
        root.add_css_class("bar-preview");
        root.add_css_class("island-stage");
        root.set_overflow(gtk::Overflow::Hidden);
        root.update_property(&[gtk::accessible::Property::Label(&gettext("Prévia do Tiling"))]);
        let windows = gtk::Grid::builder()
            .column_homogeneous(true)
            .hexpand(true)
            .can_target(false)
            .can_focus(false)
            .build();
        let states = [
            ("active", gettext("Em foco")),
            ("unfocused", gettext("Sem foco")),
            ("monocle", gettext("Monóculo")),
            ("floating", gettext("Flutuante")),
        ];
        for (i, (state, name)) in states.iter().enumerate() {
            let window = gtk::Label::builder().label(name).hexpand(true).build();
            window.add_css_class("tiling-window");
            window.add_css_class(state);
            windows.attach(&window, i as i32 % 2, i as i32 / 2, 1, 1);
        }
        // the widest room scrolls inside its frame: unframed, it set the window's smallest width
        let scrolled = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Automatic)
            .vscrollbar_policy(gtk::PolicyType::Never)
            .can_focus(false)
            .child(&windows)
            .build();
        root.append(&scrolled);
        let provider = gtk::CssProvider::new();
        if let Some(display) = gdk::Display::default() {
            // over the Painel's own style sheet
            gtk::style_context_add_provider_for_display(
                &display,
                &provider,
                gtk::STYLE_PROVIDER_PRIORITY_APPLICATION + 1,
            );
        }
        Self {
            root,
            windows,
            provider,
            shown: RefCell::default(),
        }
    }

    /// Draws `tiling`: a logical pixel of the file is one here.
    pub(super) fn show(&self, tiling: &Tiling) {
        if self.shown.borrow().as_ref() == Some(tiling) {
            return;
        }
        let (gap, margin) = (tiling.gap as i32, tiling.margin as i32);
        self.windows.set_row_spacing(gap as u32);
        self.windows.set_column_spacing(gap as u32);
        self.windows.set_margin_top(margin);
        self.windows.set_margin_bottom(margin);
        self.windows.set_margin_start(margin);
        self.windows.set_margin_end(margin);
        let border = |state: &str, [r, g, b]: [u8; 3]| {
            format!(
                ".koema-painel .tiling-window.{state} {{ border: {}px solid #{r:02x}{g:02x}{b:02x}; }}\n",
                tiling.border_width
            )
        };
        self.provider.load_from_string(&format!(
            "{}{}{}{}",
            border("active", tiling.border_active),
            border("unfocused", tiling.border_unfocused),
            border("monocle", tiling.border_monocle),
            border("floating", tiling.border_floating),
        ));
        *self.shown.borrow_mut() = Some(tiling.clone());
    }
}

impl Drop for Sample {
    fn drop(&mut self) {
        if let Some(display) = gdk::Display::default() {
            gtk::style_context_remove_provider_for_display(&display, &self.provider);
        }
    }
}

impl Painel {
    /// Makes `change` in the rules of the file and shows the files as they are then; the reason
    /// when it is not made.
    fn rules(self: &Rc<Self>, rule: RuleChange) -> Result<(), String> {
        let result = change(&self.dir, rule).map_err(|error| error.reason);
        self.reload();
        result
    }
}

/// The rules of [`Control::Rules`], in the file's order: each to move up or down (the first that
/// matches a window decides), edit and take out, and the button that makes a new one.
pub(super) struct RuleList {
    pub(super) root: gtk::Box,
    rows: gtk::Box,
    painel: Weak<Painel>,
    /// The row and the button the keyboard goes to once the list is shown again after a change.
    refocus: Rc<Cell<Option<(usize, usize)>>>,
    /// The rules the rows show: made again only when they change, so a reload of the same file
    /// leaves the keyboard where it is.
    shown: RefCell<Option<Vec<RuleRow>>>,
}

impl RuleList {
    pub(super) fn new(painel: &Rc<Painel>) -> Self {
        let root = gtk::Box::new(gtk::Orientation::Vertical, 8);
        let rows = gtk::Box::new(gtk::Orientation::Vertical, 4);
        root.append(&rows);
        let add = gtk::Button::with_label(&gettext("Nova regra"));
        add.set_halign(gtk::Align::Start);
        let weak = Rc::downgrade(painel);
        add.connect_clicked(move |_| {
            if let Some(painel) = weak.upgrade() {
                // most rules name an app and float its windows
                let draft = RuleDraft {
                    app_id: Some((COMPARISONS[0].to_owned(), String::new())),
                    action: Some(RuleAction::Float),
                    ..RuleDraft::default()
                };
                edit_rule(&painel, None, &draft);
            }
        });
        root.append(&add);
        Self {
            root,
            rows,
            painel: Rc::downgrade(painel),
            refocus: Rc::default(),
            shown: RefCell::default(),
        }
    }

    pub(super) fn set(&self, model: &Setting) {
        let Control::Rules(rules) = &model.control else {
            return;
        };
        if self.shown.borrow().as_ref() == Some(rules) {
            return;
        }
        *self.shown.borrow_mut() = Some(rules.clone());
        clear(&self.rows);
        let last = rules.len().saturating_sub(1);
        for (i, rule) in rules.iter().enumerate() {
            let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
            row.add_css_class("app-row");
            let text = gtk::Box::new(gtk::Orientation::Vertical, 2);
            text.set_hexpand(true);
            text.append(
                &gtk::Label::builder()
                    .label(&rule.shown)
                    .xalign(0.0)
                    .wrap(true)
                    .build(),
            );
            if let Some(error) = &rule.error {
                let why = gtk::Label::builder()
                    .label(format!(
                        "{} {error}",
                        gettext("O Koema Comp deixa esta regra de fora:")
                    ))
                    .xalign(0.0)
                    .wrap(true)
                    .build();
                why.add_css_class("card-why");
                text.append(&why);
            }
            row.append(&text);
            let buttons = [
                ("go-up-symbolic", gettext("Mover para cima"), i > 0),
                ("go-down-symbolic", gettext("Mover para baixo"), i < last),
                ("document-edit-symbolic", gettext("Editar"), true),
                ("user-trash-symbolic", gettext("Apagar"), true),
            ];
            for (kind, (icon, label, sensitive)) in buttons.into_iter().enumerate() {
                let button = gtk::Button::from_icon_name(icon);
                button.add_css_class("flat");
                button.set_valign(gtk::Align::Start);
                button.set_sensitive(sensitive);
                button.set_tooltip_text(Some(&label));
                button.update_property(&[gtk::accessible::Property::Label(&format!(
                    "{label}: {}",
                    rule.shown
                ))]);
                let (painel, focus, draft) = (self.painel.clone(), self.refocus.clone(), rule.draft.clone());
                button.connect_clicked(move |_| {
                    let Some(painel) = painel.upgrade() else { return };
                    // the moved rule's button, or the next rule's after one taken out
                    let (rule, target) = match kind {
                        0 => (RuleChange::Swap(i, i - 1), (i - 1, 0)),
                        1 => (RuleChange::Swap(i, i + 1), (i + 1, 1)),
                        2 => return edit_rule(&painel, Some(i), &draft),
                        _ => (RuleChange::Remove(i), (i.min(last.saturating_sub(1)), 3)),
                    };
                    focus.set(Some(target));
                    if let Err(reason) = painel.rules(rule) {
                        // shortcut: only logged, as `Painel::write` does: the list shown again is
                        // the file's
                        eprintln!(
                            "{} {reason}",
                            gettext("Painel de Configurações: a regra não foi gravada:")
                        );
                    }
                });
                row.append(&button);
            }
            self.rows.append(&row);
        }
        // another of the row's buttons when that one cannot be used there
        let Some((index, kind)) = self.refocus.take() else {
            return;
        };
        let row = std::iter::successors(self.rows.first_child(), |row| row.next_sibling()).nth(index);
        let buttons: Vec<gtk::Widget> =
            std::iter::successors(row.and_then(|row| row.first_child()), |w| w.next_sibling())
                .filter(|w| w.is::<gtk::Button>())
                .collect();
        if let Some(button) = buttons
            .get(kind)
            .filter(|b| b.is_sensitive())
            .or(buttons.iter().find(|b| b.is_sensitive()))
        {
            button.grab_focus();
        }
    }
}

/// The window that makes a rule, or edits the one at `index` of the file's list, from `draft`:
/// what it compares of a window and what it does with it. A rule Koema Comp would not take is not
/// written: the window stays, with the reason.
fn edit_rule(painel: &Rc<Painel>, index: Option<usize>, draft: &RuleDraft) {
    let dialog = gtk::Window::builder()
        .title(gettext("Regra por aplicativo"))
        .modal(true)
        .transient_for(&painel.window)
        .default_width(460)
        .build();
    dialog.add_css_class("koema-painel");
    let column = gtk::Box::new(gtk::Orientation::Vertical, 12);
    column.add_css_class("card");
    let label = |text: &str| {
        let label = gtk::Label::builder().label(text).xalign(0.0).build();
        label.add_css_class("card-name");
        label
    };
    let list = |name: &str, choices: &[String], chosen: usize| {
        let choices: Vec<&str> = choices.iter().map(String::as_str).collect();
        let list = gtk::DropDown::from_strings(&choices);
        list.set_selected(chosen as u32);
        list.update_property(&[gtk::accessible::Property::Label(name)]);
        list
    };
    // a text of a window: how it is compared, and with what
    let mut compared = Vec::new();
    for (name, pattern) in [
        (gettext("Aplicativo (app_id)"), &draft.app_id),
        (gettext("Título da janela"), &draft.title),
    ] {
        column.append(&label(&name));
        let mut choices = vec![gettext("Qualquer")];
        choices.extend(comparisons().into_iter().map(|(_, words)| words));
        let chosen = (pattern.as_ref())
            .and_then(|(comparison, _)| COMPARISONS.iter().position(|c| c == comparison))
            .map_or(0, |at| at + 1);
        let comparison = list(&format!("{name}: {}", gettext("comparação")), &choices, chosen);
        let entry = gtk::Entry::builder()
            .text(
                pattern
                    .as_ref()
                    .map(|(_, text)| text.as_str())
                    .unwrap_or_default(),
            )
            .hexpand(true)
            .sensitive(chosen > 0)
            .build();
        entry.update_property(&[gtk::accessible::Property::Label(&name)]);
        comparison.connect_selected_notify(glib::clone!(
            #[weak]
            entry,
            move |comparison| entry.set_sensitive(comparison.selected() > 0)
        ));
        let line = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        line.append(&comparison);
        line.append(&entry);
        column.append(&line);
        compared.push((comparison, entry));
    }
    let what = gettext("O que fazer com a janela");
    column.append(&label(&what));
    let mut actions = vec![gettext("Nada")];
    actions.extend(RuleAction::VALUES.iter().map(|(action, _)| action_name(*action)));
    let chosen = (draft.action)
        .and_then(|action| RuleAction::VALUES.iter().position(|(a, _)| *a == action))
        .map_or(0, |at| at + 1);
    let action = list(&what, &actions, chosen);
    action.set_halign(gtk::Align::Start);
    column.append(&action);
    let area = gettext("Abrir na Área de Trabalho");
    column.append(&label(&area));
    let mut areas = vec![gettext("Onde ela abriria")];
    areas.extend((1..=10).map(|n| n.to_string()));
    let workspace = list(&area, &areas, draft.workspace.unwrap_or(0) as usize);
    workspace.set_halign(gtk::Align::Start);
    column.append(&workspace);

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
    // the text of the first comparison in use, or the app's comparison when none is
    let first: gtk::Widget = (compared.iter().find(|(_, entry)| entry.is_sensitive())).map_or_else(
        || compared[0].0.clone().upcast(),
        |(_, entry)| entry.clone().upcast(),
    );
    save.connect_clicked(glib::clone!(
        #[weak]
        dialog,
        #[weak]
        why,
        move |_| {
            let Some(painel) = weak.upgrade() else { return };
            let pattern = |(comparison, entry): &(gtk::DropDown, gtk::Entry)| {
                let comparison = COMPARISONS.get((comparison.selected() as usize).checked_sub(1)?)?;
                Some((comparison.to_string(), entry.text().to_string()))
            };
            let draft = RuleDraft {
                app_id: pattern(&compared[0]),
                title: pattern(&compared[1]),
                action: (action.selected() as usize)
                    .checked_sub(1)
                    .and_then(|at| RuleAction::VALUES.get(at))
                    .map(|(action, _)| *action),
                workspace: Some(workspace.selected()).filter(|area| *area > 0),
            };
            // shortcut: the place the rule had when its window opened; a file changed by hand
            // meanwhile, with the rules in another order, has another rule there. Compare the
            // rule at the place with the one opened if that ever happens to someone.
            let rule = match index {
                Some(index) => RuleChange::Replace(index, draft),
                None => RuleChange::Add(draft),
            };
            match painel.rules(rule) {
                Ok(()) => dialog.close(),
                Err(reason) => {
                    why.set_label(&reason);
                    why.set_visible(true);
                }
            }
        }
    ));
    buttons.append(&cancel);
    buttons.append(&save);
    column.append(&buttons);
    dialog.set_child(Some(&column));
    dialog.present();
    // the keyboard on the text: a new rule needs only it typed
    first.grab_focus();
}
