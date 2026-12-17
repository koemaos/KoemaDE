//! The Flatpak switch of Configurações. Turning it on does not write the key: a task of the Fila
//! says what it will do and what it costs, asks, installs `flatpak` if it is not there, adds Flathub,
//! fetches the catalogue, and only when all of that is done writes the key. Turning it off writes the
//! key at once and removes nothing: it says what stays installed and asks whether to remove it.

use std::{cell::{Cell, RefCell}, rc::Rc};

use gettextrs::{gettext, ngettext};
use gtk4::{self as gtk, glib, prelude::*};
use koema_config::store::{Store, Switch, save};
use koema_loja::{
    flatpak_source::{self as source, Enable},
    install::Kind,
    queue::{Icon, Spec},
};
use koema_painel::layout;

use crate::{loja::{Loja, Packages}, views::{switch_keys, text}};

/// The Fila's key of the task that turns the Fonte on (`flatpak:` and no id: it cannot be an app's).
const ENABLE_KEY: &str = "flatpak:ligar";

impl Loja {
    /// The line of the Flatpak switch, with what hangs from it under it.
    pub(crate) fn flatpak_line(self: &Rc<Self>, group: &layout::Group, on: bool, notice: &gtk::Label) {
        let line = layout::line(
            Some("package-x-generic-symbolic"),
            &gettext("Flatpak"),
            &gettext(
                "Aplicativos do Flathub, uma loja na internet. Ligado, a Loja passa a mostrar também esses aplicativos. \
                 Ligar instala o programa flatpak, se faltar, e acrescenta o Flathub para todas as contas do computador; \
                 cada aplicativo traz os seus próprios arquivos.",
            ),
        );
        let switch = gtk::Switch::builder().active(on).valign(gtk::Align::Center).build();
        switch.update_property(&[gtk::accessible::Property::Label(&gettext("Flatpak"))]);
        switch_keys(&switch);
        line.end.append(&switch);
        line.strip.set_visible(true);
        let guard = Rc::new(Cell::new(false));
        let (weak, notice_ref) = (Rc::downgrade(self), notice.clone());
        switch.connect_active_notify({
            let guard = guard.clone();
            move |switch| {
                let Some(loja) = weak.upgrade() else { return };
                if guard.get() {
                    return;
                }
                match switch.is_active() {
                    // on counts only when the work is done: the switch stays off until the key is written
                    true => {
                        // after this signal, as the page's other switches are put back
                        let (switch, guard) = (switch.downgrade(), guard.clone());
                        glib::idle_add_local_once(move || {
                            if let Some(switch) = switch.upgrade() {
                                guard.set(true);
                                switch.set_active(false);
                                guard.set(false);
                            }
                        });
                        loja.flatpak_turn_on(&notice_ref);
                    }
                    false => {
                        match save(&loja.config_dir.join(Store::FILE_NAME), Switch::Flatpak, false) {
                            Ok(()) => {
                                notice_ref.set_visible(false);
                                let weak = Rc::downgrade(&loja);
                                glib::idle_add_local_once(move || {
                                    if let Some(loja) = weak.upgrade() {
                                        loja.store_changed();
                                    }
                                });
                            }
                            Err(error) => {
                                notice_ref.set_label(&gettext("Não consegui gravar a escolha: {}").replace("{}", &error.to_string()));
                                notice_ref.set_visible(true);
                                guard.set(true);
                                switch.set_active(true);
                                guard.set(false);
                            }
                        }
                    }
                }
            }
        });
        // under the line: the task that turns it on, or the question of what stays after it is off
        let shown: Rc<RefCell<String>> = Rc::default();
        let fill = {
            let (weak, strip, switch) = (Rc::downgrade(self), line.strip.downgrade(), switch.downgrade());
            move || -> bool {
                let (Some(loja), Some(strip), Some(switch)) = (weak.upgrade(), strip.upgrade(), switch.upgrade()) else { return false };
                let task = loja.queue.of(ENABLE_KEY);
                let busy = task.as_ref().is_some_and(|task| task.state().active());
                // the keyboard was on the switch: it goes on to the question
                let had_focus = switch.is_focus() || strip.focus_child().is_some();
                switch.set_sensitive(!busy);
                let failed = loja.flatpak_on() && loja.flatpak_failed();
                let now = format!("{:?}", (task.as_ref().map(|task| task.id), loja.flatpak.left.borrow().len(), loja.flatpak_on(), failed));
                if *shown.borrow() == now {
                    return true;
                }
                *shown.borrow_mut() = now;
                while let Some(child) = strip.first_child() {
                    strip.remove(&child);
                }
                match task {
                    Some(task) => strip.append(&loja.task_line(&task, had_focus)),
                    None if !loja.flatpak_on() && !loja.flatpak.left.borrow().is_empty() => strip.append(&loja.flatpak_left_question()),
                    // on, and Flatpak does not answer
                    None if failed => strip.append(&loja.flatpak_failed_text()),
                    None => {}
                }
                true
            }
        };
        fill();
        self.watch_page(fill);
        group.append(&line.root);
    }

    /// Puts the task that turns the Fonte on in the Fila (the live session only shows).
    fn flatpak_turn_on(self: &Rc<Self>, notice: &gtk::Label) {
        if self.flatpak.live {
            notice.set_label(&gettext("Na sessão ao vivo não dá para ligar o Flatpak: ele precisa instalar programas. Instale o KoemaOS e ligue depois."));
            notice.set_visible(true);
            return;
        }
        notice.set_visible(false);
        if self.queue.of(ENABLE_KEY).is_some_and(|task| task.state().active()) {
            return;
        }
        let names: std::collections::HashSet<String> = match &*self.packages.borrow() {
            Packages::Ready(map) => map.keys().cloned().collect(),
            _ => Default::default(),
        };
        self.queue.add(Spec {
            title: gettext("Ligar o Flatpak"),
            icon: Icon { file: None, name: Some("system-software-install".to_owned()) },
            source: source::source_name(),
            key: ENABLE_KEY.to_owned(),
            removing: false,
            from: koema_loja::queue::Origin::Flatpak,
            run: source::enable(Enable {
                installation: self.flatpak.installation.clone(),
                pk: self.pk.clone(),
                config_file: self.config_dir.join(Store::FILE_NAME),
                installed: Rc::new(move |name| names.contains(name)),
                protection: self.protection.borrow().clone(),
            }),
        });
    }

    /// "O Flatpak foi desligado": the apps that stay, and whether to remove them. Never by itself.
    fn flatpak_left_question(self: &Rc<Self>) -> gtk::Widget {
        let left = self.flatpak.left.borrow().clone();
        let names: Vec<String> = left.iter().take(8).map(|(_, _, name)| name.clone()).collect();
        let more = left.len().saturating_sub(names.len());
        let mut said = ngettext(
            "O Flatpak foi desligado. {} aplicativo continua instalado e abre como antes, mas a Loja não o mostra mais: {}.",
            "O Flatpak foi desligado. {} aplicativos continuam instalados e abrem como antes, mas a Loja não os mostra mais: {}.",
            left.len() as u32,
        )
        .replacen("{}", &left.len().to_string(), 1)
        .replacen("{}", &names.join(", "), 1);
        if more > 0 {
            said += &gettext(" E mais {}.").replace("{}", &more.to_string());
        }
        let page = gtk::Box::new(gtk::Orientation::Vertical, 8);
        let sentence = text(&said, &["description-text"]);
        sentence.set_max_width_chars(80);
        page.append(&sentence);
        let ask = text(&gettext("Quer remover esses aplicativos agora? Cada um pergunta antes de sair."), &["card-description"]);
        page.append(&ask);
        let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        buttons.set_halign(gtk::Align::End);
        let keep = gtk::Button::with_label(&gettext("Deixar como estão"));
        let remove = gtk::Button::with_label(&gettext("Remover esses aplicativos"));
        let weak = Rc::downgrade(self);
        keep.connect_clicked({
            let weak = weak.clone();
            move |_| {
                if let Some(loja) = weak.upgrade() {
                    loja.flatpak.left.borrow_mut().clear();
                    loja.refresh();
                }
            }
        });
        remove.connect_clicked(move |_| {
            let Some(loja) = weak.upgrade() else { return };
            let left = std::mem::take(&mut *loja.flatpak.left.borrow_mut());
            for (id, branch, name) in left {
                let icon = Icon { file: None, name: Some("application-x-executable".to_owned()) };
                loja.request_flatpak(Kind::Remove, &id, &branch, &name, icon);
            }
            loja.refresh();
        });
        // "Deixar como estão" is the default: the keyboard lands on it
        buttons.append(&remove);
        buttons.append(&keep);
        page.append(&buttons);
        page.upcast()
    }
}
