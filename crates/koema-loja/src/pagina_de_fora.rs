//! A page of the Loja opened by another program of ours: `koema-loja --aplicativo <id>` (the Menu
//! Iniciar) and `koema-loja --aur <name>` (the Painel de Configurações). They only open a page: the
//! person sees it and answers there; nothing is installed, clicked or answered from outside.

use std::{
    rc::{Rc, Weak},
    time::Duration,
};

use gettextrs::gettext;
use gtk4::glib;

use crate::{
    aur_source::source_on,
    loja::{Catalog, Loja, Route},
    sheet::Choice,
};

/// The window once the catalogue is not being read any more (a first start): reading it shows the
/// first page again, which would take the one opened here. Not waited for ever.
async fn after_the_catalog(weak: &Weak<Loja>) -> Option<Rc<Loja>> {
    for _ in 0..80 {
        if !matches!(*weak.upgrade()?.catalog.borrow(), Catalog::Loading) {
            break;
        }
        glib::timeout_future(Duration::from_millis(250)).await;
    }
    weak.upgrade()
}

impl Loja {
    /// The page of the app with the AppStream id `id`. The catalogue may still be loading on a first
    /// start: it waits for it, not for ever.
    pub fn open_app_page(self: &Rc<Self>, id: String) {
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let Some(loja) = after_the_catalog(&weak).await else { return };
            let title = gettext("Aplicativo da Loja");
            // of the whole catalogue: the page of an app this account may not see says so
            let found = loja.loaded_all().map(|loaded| {
                let key = koema_shell::loja_index::key(&id);
                loaded.apps.iter().find(|app| app.key() == key).map(|app| app.id.clone())
            });
            match found {
                Some(Some(app)) if !loja.card_is_up() => loja.go(Route::App(app)),
                Some(Some(_)) => {}
                Some(None) => {
                    loja.say(&title, &gettext("A Loja não achou este aplicativo no catálogo. Nada foi feito."), None);
                }
                None => {
                    loja.say(&title, &gettext("A Loja ainda não leu o catálogo. Tente de novo daqui a pouco. Nada foi feito."), None);
                }
            }
        });
    }

    /// The page of the AUR package `name` (the name is already checked); with the AUR off, a card
    /// that says so and offers the settings.
    pub fn open_aur_page(self: &Rc<Self>, name: String) {
        if source_on(&self.config_dir) {
            let weak = Rc::downgrade(self);
            glib::spawn_future_local(async move {
                if let Some(loja) = after_the_catalog(&weak).await.filter(|loja| !loja.card_is_up()) {
                    loja.go(Route::Aur(name));
                }
            });
            return;
        }
        let weak = Rc::downgrade(self);
        let settings = Choice::new(&gettext("Ver as configurações"), move || {
            if let Some(loja) = weak.upgrade() {
                loja.go_top(Route::Settings);
            }
        });
        self.say(
            &gettext("O AUR está desligado"),
            &gettext("Para ver este pacote do AUR, ligue o AUR nas configurações da Loja e peça de novo. Nada foi feito."),
            Some(settings),
        );
    }
}
