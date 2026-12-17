//! Configurações: the three Fontes as switches, each with a plain sentence on what it means, and
//! the AppImages' switch for the Painel. A switch only writes `store.toml` (one key, comments kept):
//! the Fontes themselves come with the work that brings each.

use std::{cell::Cell, rc::Rc};

use gettextrs::gettext;
use gtk4::{self as gtk, glib, prelude::*};
use koema_config::store::{Store, Switch, save};
use koema_painel::layout;

use crate::{
    loja::Loja,
    views::{column, scrolled, text},
};

/// Why AppImage and the AUR are off and out of reach in an account with a Controle parental.
pub(crate) fn outside_reason() -> String {
    gettext("Quem administra o computador escolheu que esta conta não usa AppImage nem AUR.")
}

impl Loja {
    pub fn settings_page(self: &Rc<Self>) -> gtk::Widget {
        let store = koema_config::load(&self.config_dir, &Store::default()).config;
        let column = column();
        column.append(&layout::page_head(
            &gettext("Configurações"),
            &gettext("De onde a Loja traz aplicativos. Só o que você ligar aqui aparece nela."),
        ));
        let notice = layout::notice();
        column.append(&notice);
        let (section, group) = layout::section(&gettext("Fontes"));

        let always = layout::line(
            Some("network-server-symbolic"),
            &gettext("Repositórios"),
            &gettext("Os aplicativos do Arch Linux e os do próprio KoemaOS, com a assinatura conferida."),
        );
        always.end.append(&crate::views::tag(&gettext("Sempre ligado"), &["card-badge"]));
        group.append(&always.root);

        // the switches of the sources; the Painel's switch for the AppImages hangs from theirs
        let appimage_painel = layout::line(
            Some("view-refresh-symbolic"),
            &gettext("Atualizar os AppImages pelo Painel de Configurações"),
            &gettext(
                "Ligado, a página Atualizações do Painel de Configurações atualiza também os AppImages. \
                 Desligado, eles ficam como estão. Só vale com os AppImages ligados.",
            ),
        );
        let painel_switch = gtk::Switch::builder().active(store.appimages_update_in_painel).build();
        painel_switch.set_valign(gtk::Align::Center);
        // a store.toml with them on does not turn them on for an account that may not have them
        let allowed = koema_loja::policy::outside_sources_allowed();
        let appimage_on = store.appimage && allowed;
        let lines = [
            (
                Switch::Appimage,
                "application-x-executable-symbolic",
                gettext("AppImage"),
                gettext(
                    "Programas que vêm num único arquivo, baixados do site de quem os faz. \
                     Ligado, a Loja deixa você instalar esses arquivos.",
                ),
                store.appimage && allowed,
            ),
        ];
        // Flatpak has its own line: turning it on is work for the Fila (flatpak_settings.rs)
        self.flatpak_line(&group, store.flatpak, &notice);
        let mut switches: Vec<(Switch, gtk::Switch)> = Vec::new();
        for (which, icon, name, about, on) in lines {
            let line = layout::line(Some(icon), &name, &about);
            let switch = self.source_switch(which, &name, on, &notice, &painel_switch);
            if which == Switch::Appimage && !allowed {
                line.text.append(&text(&outside_reason(), &["card-description"]));
                switch.update_property(&[gtk::accessible::Property::Description(&outside_reason())]);
            }
            line.end.append(&switch);
            group.append(&line.root);
            switches.push((which, switch));
            if which == Switch::Appimage {
                group.append(&appimage_painel.root);
            }
        }
        // the AUR: its own switch, which asks first (aur_source.rs)
        group.append(&self.aur_line());

        // the Painel's switch: on only while the AppImages are
        painel_switch.set_sensitive(appimage_on);
        painel_switch.set_active(painel_switch.is_active() && allowed);
        painel_switch.update_property(&[gtk::accessible::Property::Label(&gettext(
            "Atualizar os AppImages pelo Painel de Configurações",
        ))]);
        let (weak, notice_ref, guard) = (Rc::downgrade(self), notice.clone(), Rc::new(Cell::new(false)));
        painel_switch.connect_active_notify(move |switch| {
            if let Some(loja) = weak.upgrade() {
                loja.write_switch(Switch::AppimagesUpdateInPainel, switch, &notice_ref, &guard);
            }
        });
        crate::views::switch_keys(&painel_switch);
        appimage_painel.end.append(&painel_switch);
        column.append(&section);
        if appimage_on {
            column.append(&self.extension_section());
        }
        scrolled(&column, crate::views::WIDE).upcast()
    }

    /// The switch of a Fonte: it writes its key; the AppImages' also puts the Painel's switch in
    /// or out of reach.
    fn source_switch(
        self: &Rc<Self>,
        which: Switch,
        name: &str,
        on: bool,
        notice: &gtk::Label,
        painel_switch: &gtk::Switch,
    ) -> gtk::Switch {
        let switch = gtk::Switch::builder().active(on).valign(gtk::Align::Center).build();
        switch.update_property(&[gtk::accessible::Property::Label(name)]);
        crate::views::switch_keys(&switch);
        // the account may not have it (the Controle parental answers in `policy`): out of reach
        if which == Switch::Appimage && !koema_loja::policy::appimages_allowed() {
            switch.set_sensitive(false);
        }
        let (weak, notice, painel_switch) = (Rc::downgrade(self), notice.clone(), painel_switch.clone());
        let guard = Rc::new(Cell::new(false));
        switch.connect_active_notify(move |switch| {
            let Some(loja) = weak.upgrade() else { return };
            if loja.write_switch(which, switch, &notice, &guard) && which == Switch::Appimage {
                painel_switch.set_sensitive(switch.is_active());
                loja.appimage_switched(switch.is_active());
            }
        });
        switch
    }

    /// Writes `switch` as `which`; when the file cannot be written the switch goes back and the
    /// page says why.
    fn write_switch(&self, which: Switch, switch: &gtk::Switch, notice: &gtk::Label, guard: &Rc<Cell<bool>>) -> bool {
        // the switch put back is not a choice
        if guard.get() {
            return false;
        }
        let on = switch.is_active();
        match save(&self.config_dir.join(Store::FILE_NAME), which, on) {
            Ok(()) => {
                notice.set_visible(false);
                true
            }
            Err(error) => {
                notice.set_label(&gettext("Não consegui gravar a escolha: {}").replace("{}", &error.to_string()));
                notice.set_visible(true);
                // back where it was, without writing again
                let (weak, guard) = (switch.downgrade(), guard.clone());
                glib::idle_add_local_once(move || {
                    if let Some(switch) = weak.upgrade() {
                        guard.set(true);
                        switch.set_active(!on);
                        guard.set(false);
                    }
                });
                false
            }
        }
    }
}
