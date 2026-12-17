//! What turning the AppImages on or off says, and the Extensão da Loja in Configurações: one line
//! per browser that has a menu entry. The Loja opens the browser's own pages and nothing else: it
//! never reads a browser's folders (so it does not know whether the extension is in it), never
//! writes a policy and never touches a profile.

use std::{path::PathBuf, rc::Rc};

use gettextrs::{gettext, ngettext};
use gtk4::{self as gtk, gio, glib, prelude::*};
use koema_appimage::Store;
use koema_loja::browsers::{self, Found};
use koema_painel::layout;

use crate::{
    loja::{Loja, Route},
    sheet::Choice,
    views::text,
};

/// Where the Loja looks for menu entries: this machine's, or a test's own folder.
fn dirs() -> Vec<PathBuf> {
    browsers::application_dirs(std::env::var_os("KOEMA_LOJA_APLICATIVOS").map(PathBuf::from))
}

/// The offer is state, not configuration (ADR 0008): a file in the state folder, written when the
/// person says "Agora não" and never removed.
fn declined_file() -> PathBuf {
    let state = std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .filter(|dir| dir.is_absolute())
        .unwrap_or_else(|| glib::home_dir().join(".local/state"));
    state.join("koema").join("loja-extensao-recusada")
}

fn open_in(found: &Found, address: &str) {
    // the entry is found by its id among the menu entries, as the system lists them
    let id = found.entry.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    match gio::AppInfo::all().into_iter().find(|info| info.id().is_some_and(|have| have == id)) {
        Some(info) => {
            if let Err(error) = info.launch_uris(&[address], None::<&gio::AppLaunchContext>) {
                eprintln!("koema-loja: {} {error}", gettext("não abriu o navegador:"));
            }
        }
        None => eprintln!("koema-loja: {}", gettext("o navegador não tem entrada no menu")),
    }
}

impl Loja {
    /// The AppImages switch was written: the sidebar follows, and the person is told what it means.
    pub fn appimage_switched(self: &Rc<Self>, on: bool) {
        self.build_nav();
        // the page of Configurações shows the extension's section only with the AppImages on
        if *self.route.borrow() == Route::Settings {
            let weak = Rc::downgrade(self);
            glib::idle_add_local_once(move || {
                if let Some(loja) = weak.upgrade() {
                    loja.refresh();
                }
            });
        }
        if !on && *self.route.borrow() == Route::AppImages {
            self.go_top(Route::Home);
        }
        match on {
            true => self.explain_on(),
            false => self.explain_off(),
        }
    }

    fn explain_on(self: &Rc<Self>) {
        let body = gtk::Box::new(gtk::Orientation::Vertical, 8);
        body.append(&text(
            &gettext(
                "Um AppImage é um programa num só arquivo, de um site. Ninguém do KoemaOS o conferiu, e ele roda com o seu \
                 acesso: pode ler e mudar tudo o que é seu. Antes de cada um, a Loja mostra de que site vem e pergunta.",
            ),
            &["description-text"],
        ));
        let offer = browsers::installed(&dirs()).len() > 0 && !declined_file().exists();
        let mut choices = Vec::new();
        if offer {
            body.append(&text(
                &gettext(
                    "Quer a extensão da Loja no seu navegador? Ela segura o download de um AppImage e entrega o link à Loja, \
                     que pergunta antes de baixar. Ela só vê os downloads, não as páginas.",
                ),
                &["description-text"],
            ));
            let weak = Rc::downgrade(self);
            choices.push(Choice::new(&gettext("Ver a extensão"), move || {
                if let Some(loja) = weak.upgrade() {
                    loja.go_top(Route::Settings);
                }
            }));
            choices.push(Choice::new(&gettext("Agora não"), || {
                let file = declined_file();
                if let Some(dir) = file.parent() {
                    let _ = std::fs::create_dir_all(dir);
                }
                let _ = std::fs::write(file, "");
            }));
        } else {
            choices.push(Choice::new(&gettext("Entendi"), || {}));
        }
        if let Some(card) = self.open_card(&gettext("AppImages ligados"), &body, choices) {
            card.ready();
        }
    }

    /// Off hides the page and removes nothing: it says what stays and asks about the rest.
    fn explain_off(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let ids: Vec<String> = gio::spawn_blocking(|| {
                Store::user().list().map(|all| all.into_iter().map(|listed| listed.id).collect()).unwrap_or_default()
            })
            .await
            .unwrap_or_default();
            let Some(loja) = weak.upgrade() else { return };
            if ids.is_empty() {
                return;
            }
            let n = ids.len();
            let body = gtk::Box::new(gtk::Orientation::Vertical, 8);
            body.append(&text(
                &ngettext(
                    "A Loja deixou de mostrar a página dos AppImages. O {} AppImage que você instalou continua no computador e continua abrindo pelo menu. Nada foi removido.",
                    "A Loja deixou de mostrar a página dos AppImages. Os {} AppImages que você instalou continuam no computador e continuam abrindo pelo menu. Nada foi removido.",
                    n as u32,
                )
                .replace("{}", &n.to_string()),
                &["description-text"],
            ));
            body.append(&text(&gettext("Quer remover todos agora? Os dados que eles guardaram por conta própria ficam onde estão."), &["description-text"]));
            let weak = Rc::downgrade(&loja);
            if let Some(card) = loja.open_card(
                &gettext("AppImages desligados"),
                &body,
                vec![
                    Choice { primary: false, ..Choice::yes(&gettext("Remover todos"), move || {
                        let weak = weak.clone();
                        let ids = ids.clone();
                        glib::spawn_future_local(async move {
                            let failed = gio::spawn_blocking(move || {
                                let store = Store::user();
                                ids.into_iter().filter_map(|id| store.remove(&id, koema_appimage::Data::Keep).err()).next()
                            })
                            .await;
                            if let Some(loja) = weak.upgrade() {
                                if let Ok(Some(why)) = failed {
                                    loja.say(&gettext("Nem todos foram removidos"), &why.to_string(), None);
                                }
                                loja.refresh();
                            }
                        });
                    }) },
                    Choice::new(&gettext("Manter"), || {}),
                ],
            ) {
                card.ready();
            }
        });
    }

    /// The section of Configurações about the extension: a line per browser that is installed.
    pub fn extension_section(self: &Rc<Self>) -> gtk::Widget {
        let (section, group) = layout::section(&gettext("Extensão da Loja"));
        let found = browsers::installed(&dirs());
        let head = layout::line(
            Some("application-x-addon-symbolic"),
            &gettext("Extensão para o navegador"),
            &gettext(
                "A extensão segura o download de um AppImage e entrega o link à Loja, que pergunta antes de baixar. \
                 Ela só vê os downloads, não as páginas. A Loja nunca mexe nos arquivos do navegador.",
            ),
        );
        group.append(&head.root);
        if found.is_empty() {
            group.append(&layout::line(
                Some("web-browser-symbolic"),
                &gettext("Nenhum navegador compatível"),
                &gettext("A Loja não achou nenhum navegador compatível instalado (Firefox, Brave, Chromium, Chrome, Vivaldi, Edge ou Opera)."),
            ).root);
        }
        for found in found {
            let said = browsers::line(found.browser, found.browser.store_address);
            let line = layout::line(Some("web-browser-symbolic"), found.browser.name, &said.text);
            let found = Rc::new(found);
            if let Some(address) = said.install {
                let install = gtk::Button::with_label(&gettext("Instalar"));
                install.update_property(&[gtk::accessible::Property::Label(&gettext("Instalar a extensão no {}").replacen("{}", found.browser.name, 1))]);
                let found = found.clone();
                install.connect_clicked(move |_| open_in(&found, address));
                line.end.append(&install);
            }
            if said.remove {
                let remove = gtk::Button::with_label(&gettext("Remover"));
                remove.update_property(&[gtk::accessible::Property::Label(&gettext("Remover a extensão do {}").replacen("{}", found.browser.name, 1))]);
                let (weak, found) = (Rc::downgrade(self), found.clone());
                remove.connect_clicked(move |_| {
                    open_in(&found, found.browser.extensions_page);
                    if let Some(loja) = weak.upgrade() {
                        loja.say(&gettext("Remover a extensão"), &browsers::removal_steps(found.browser), None);
                    }
                });
                line.end.append(&remove);
            }
            group.append(&line.root);
        }
        section.upcast()
    }
}
