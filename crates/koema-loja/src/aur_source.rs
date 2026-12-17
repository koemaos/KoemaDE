//! The AUR as a Fonte: its switch in Configurações, what turning it on says (and asks, with Cancelar
//! as the default), the tools the build needs, and the `Aur` the window talks to. Nothing is asked of
//! the network while the source is off: every other AUR page and search checks `source_on` first.

use std::{cell::{Cell, OnceCell}, rc::Rc};

use gettextrs::{gettext, ngettext};
use gtk4::{self as gtk, glib, prelude::*};
use koema_aur::Aur;
use koema_config::store::{Store, Switch, save};
use koema_loja::{
    aur_run::{TOOLS, key},
    install::Kind,
    queue::{End, Handle, Run, Spec},
    repo::{self, Request},
};
use koema_painel::layout;

use crate::{loja::{Loja, Packages}, views::{switch_keys, text}};

thread_local! {
    static AUR: OnceCell<Aur> = const { OnceCell::new() };
}

/// The AUR the window talks to: the real one, or (only in a test build, which a release build cannot
/// be) the tests' own server named by `KOEMA_LOJA_AUR`.
pub fn aur() -> Aur {
    AUR.with(|cell| cell.get_or_init(make).clone())
}

fn make() -> Aur {
    #[cfg(feature = "test-server")]
    if let Ok(host) = std::env::var("KOEMA_LOJA_AUR") {
        let client = koema_aur::Client::local([(host.as_str(), "http://127.0.0.1:1"); 3]);
        return Aur::with(client, format!("http://{host}"), glib::user_data_dir(), glib::user_cache_dir().join("koema").join("aur-work"));
    }
    Aur::new()
}

/// Whether this account may use the AUR at all: the answer is the AppImages' too (`policy`). A
/// Controle parental that forbids it leaves the switch off and out of reach.
pub fn allowed() -> bool {
    koema_loja::policy::outside_sources_allowed()
}

/// Whether the person turned the AUR on (and the tools are there: it only counts as on after that).
pub fn source_on(config_dir: &std::path::Path) -> bool {
    allowed() && koema_config::load(config_dir, &Store::default()).config.aur
}

impl Loja {
    /// The line of the AUR in Configurações: its words, its switch and, under them, the question
    /// that turning it on asks and what stays when it is turned off.
    pub fn aur_line(self: &Rc<Self>) -> gtk::Box {
        let on = source_on(&self.config_dir);
        let line = layout::line(
            Some("dialog-warning-symbolic"),
            &gettext("AUR"),
            &gettext("Pacotes feitos por pessoas da comunidade, que ninguém do KoemaOS revisou."),
        );
        line.text.append(&text(
            &gettext(
                "Cuidado: qualquer pessoa pode publicar no AUR, e um pacote pode trazer código malicioso. Ligue só se souber avaliar a receita.",
            ),
            &["warning"],
        ));
        if !allowed() {
            line.text.append(&text(&crate::settings::outside_reason(), &["card-description"]));
        }
        let panel = gtk::Box::new(gtk::Orientation::Vertical, 8);
        panel.set_visible(false);
        panel.set_margin_top(8);
        line.text.append(&panel);
        let switch = gtk::Switch::builder().active(on).valign(gtk::Align::Center).sensitive(allowed()).build();
        switch.update_property(&[gtk::accessible::Property::Label(&gettext("AUR"))]);
        if !allowed() {
            switch.update_property(&[gtk::accessible::Property::Description(&crate::settings::outside_reason())]);
        }
        switch_keys(&switch);
        let (weak, guard) = (Rc::downgrade(self), Rc::new(Cell::new(false)));
        let panel_of = panel.clone();
        switch.connect_active_notify(move |switch| {
            let (Some(loja), false) = (weak.upgrade(), guard.get()) else { return };
            if switch.is_active() {
                // it only counts as on once the tools are there: the switch goes back once this handler is over
                let (weak_switch, guard) = (switch.downgrade(), guard.clone());
                glib::idle_add_local_once(move || {
                    if let Some(switch) = weak_switch.upgrade() {
                        guard.set(true);
                        switch.set_active(false);
                        guard.set(false);
                    }
                });
                loja.aur_ask(&panel_of);
            } else {
                loja.aur_off(&panel_of);
            }
        });
        line.end.append(&switch);
        line.root
    }

    /// Turning it off removes nothing: the page says what stays.
    fn aur_off(self: &Rc<Self>, panel: &gtk::Box) {
        clear(panel);
        match save(&self.config_dir.join(Store::FILE_NAME), Switch::Aur, false) {
            Ok(()) => {
                panel.append(&text(
                    &gettext(
                        "O AUR está desligado. Nada foi removido: os programas que você instalou do AUR continuam no computador, \
                         e as ferramentas de montagem também. Para tirar um programa, use Instalados.",
                    ),
                    &["description-text"],
                ));
            }
            Err(error) => {
                panel.append(&text(&gettext("Não consegui gravar a escolha: {}").replace("{}", &error.to_string()), &["warning"]));
            }
        }
        panel.set_visible(true);
    }

    /// What the AUR is, what it costs, and the question: Ligar or Cancelar (the default).
    fn aur_ask(self: &Rc<Self>, panel: &gtk::Box) {
        clear(panel);
        panel.set_visible(true);
        if koema_painel::atualizacoes::live_session() {
            panel.append(&text(
                &gettext("Na sessão ao vivo a Loja não instala nada. Instale o KoemaOS primeiro; depois você liga o AUR aqui."),
                &["description-text"],
            ));
            let close = gtk::Button::with_label(&gettext("Fechar"));
            close.set_halign(gtk::Align::Start);
            let panel_ref = panel.downgrade();
            close.connect_clicked(move |_| {
                if let Some(panel) = panel_ref.upgrade() {
                    panel.set_visible(false);
                }
            });
            panel.append(&close);
            return;
        }
        // the words and the buttons are one thing for a screen reader: the first sentence is the
        // question's name, the others and the size what comes with it
        let question = gtk::Box::new(gtk::Orientation::Vertical, 8);
        let said = [
            gettext("O AUR é uma coleção de receitas que qualquer pessoa pode enviar. Ninguém do KoemaOS nem do Arch Linux conferiu o que há nelas."),
            gettext("Os programas do AUR rodam com o mesmo acesso que você tem aos seus arquivos, e são instalados com a senha de administrador."),
            gettext("Um programa do AUR demora mais: ele é montado neste computador, e não baixado pronto."),
            gettext("Com o AUR ligado, o que você digita na busca também vai para o site aur.archlinux.org."),
        ];
        crate::sheet::as_question(&question, &said[0], &said[1..]);
        for line in &said {
            question.append(&text(line, &["description-text"]));
        }
        panel.append(&question);
        let size = text(&gettext("Calculando o tamanho das ferramentas de montagem…"), &["description-text"]);
        question.append(&size);
        let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        buttons.set_halign(gtk::Align::Start);
        let turn_on = gtk::Button::with_label(&gettext("Ligar o AUR"));
        turn_on.set_sensitive(false);
        let cancel = gtk::Button::with_label(&gettext("Cancelar"));
        buttons.append(&turn_on);
        buttons.append(&cancel);
        question.append(&buttons);
        let panel_ref = panel.downgrade();
        cancel.connect_clicked(move |_| {
            if let Some(panel) = panel_ref.upgrade() {
                panel.set_visible(false);
            }
        });
        // Cancelar is the default: the keyboard lands on it
        cancel.grab_focus();
        let missing: Vec<String> = match &*self.packages.borrow() {
            Packages::Ready(have) => TOOLS.iter().filter(|name| !have.contains_key(**name)).map(|name| (*name).to_owned()).collect(),
            _ => TOOLS.iter().map(|name| (*name).to_owned()).collect(),
        };
        let (weak, pk) = (Rc::downgrade(self), self.pk.clone());
        let (size_ref, turn_ref, panel_ref, missing_now) = (size.downgrade(), turn_on.downgrade(), panel.downgrade(), missing.clone());
        let (question_ref, mut described) = (question.downgrade(), said[1..].to_vec());
        glib::spawn_future_local(async move {
            let said = tools_size(&pk, &missing_now).await;
            let (Some(size), Some(turn_on)) = (size_ref.upgrade(), turn_ref.upgrade()) else { return };
            size.set_label(&said);
            if let Some(question) = question_ref.upgrade() {
                described.push(said);
                crate::sheet::describe(&question, &described);
            }
            turn_on.set_sensitive(true);
            let (weak, panel_ref, missing) = (weak.clone(), panel_ref.clone(), missing_now.clone());
            turn_on.connect_clicked(move |_| {
                if let (Some(loja), Some(panel)) = (weak.upgrade(), panel_ref.upgrade()) {
                    loja.aur_turn_on(&panel, missing.clone());
                }
            });
        });
    }

    /// The tools, through the Fila, trusted and by the judged plan; the source counts as on only
    /// when they are there.
    fn aur_turn_on(self: &Rc<Self>, panel: &gtk::Box, missing: Vec<String>) {
        let path = self.config_dir.join(Store::FILE_NAME);
        if missing.is_empty() {
            match save(&path, Switch::Aur, true) {
                Ok(()) => self.refresh(),
                Err(error) => {
                    clear(panel);
                    panel.append(&text(&gettext("Não consegui gravar a escolha: {}").replace("{}", &error.to_string()), &["warning"]));
                }
            }
            return;
        }
        clear(panel);
        panel.append(&text(
            &gettext("Instalando as ferramentas de montagem. Acompanhe na Fila: o AUR liga sozinho quando elas estiverem prontas."),
            &["description-text"],
        ));
        let have: std::collections::HashSet<String> = match &*self.packages.borrow() {
            Packages::Ready(have) => have.keys().cloned().collect(),
            _ => Default::default(),
        };
        let title = gettext("Ferramentas do AUR");
        let (first, more) = missing.split_first().expect("something is missing");
        let request = Request {
            kind: Kind::Install,
            name: first.clone(),
            title: title.clone(),
            installed_id: None,
            installed: Rc::new(move |name| have.contains(name)),
            protection: self.protection.borrow().clone(),
            also: Vec::new(),
            more: more.to_vec(),
        };
        let client = self.pk.clone();
        let run: Run = Box::new(move |handle: Handle| {
            Box::pin(async move {
                match repo::go(client, request, handle).await {
                    End::Done(_) => match save(&path, Switch::Aur, true) {
                        Ok(()) => End::Done(gettext("As ferramentas estão instaladas, e o AUR está ligado.")),
                        Err(error) => End::Failed {
                            what: gettext("As ferramentas foram instaladas, mas não consegui gravar a escolha: {}").replace("{}", &error.to_string()),
                            todo: gettext("Ligue o AUR de novo em Configurações."),
                        },
                    },
                    other => other,
                }
            })
        });
        self.queue.add(Spec {
            title,
            icon: koema_loja::queue::Icon { file: None, name: Some("package-x-generic".to_owned()) },
            source: gettext("AUR"),
            // no package's key: a name has no colon
            key: key(":ferramentas"),
            removing: false,
            from: koema_loja::queue::Origin::Outside,
            run,
        });
    }
}

fn clear(panel: &gtk::Box) {
    while let Some(child) = panel.first_child() {
        panel.remove(&child);
    }
}

/// What the tools take, from PackageKit's simulation: how many packages and how much to download.
async fn tools_size(pk: &koema_loja::packagekit::Client, missing: &[String]) -> String {
    if missing.is_empty() {
        return gettext("As ferramentas de montagem já estão no computador: não há nada para baixar.");
    }
    let tools = missing.join(", ");
    let mut ids = Vec::new();
    for name in missing {
        match repo::find(pk, name).await {
            Ok(id) => ids.push(id),
            Err(_) => return unknown(&tools),
        }
    }
    match pk.simulate_install_ids(ids, &|_| false).await {
        Ok(plan) => {
            let count = (plan.asked.len() + plan.new.len()) as u32;
            let size = plan.download.map(|bytes| glib::format_size(bytes).to_string());
            let base = ngettext(
                "Para montar, a Loja precisa de ferramentas ({}): {} pacote.",
                "Para montar, a Loja precisa de ferramentas ({}): {} pacotes.",
                count,
            )
            .replacen("{}", &tools, 1)
            .replacen("{}", &count.to_string(), 1);
            match size {
                Some(size) => format!("{base} {}", gettext("Baixam {} no total.").replace("{}", &size)),
                None => format!("{base} {}", gettext("Não consegui saber o tamanho do que baixa.")),
            }
        }
        Err(_) => unknown(&tools),
    }
}

fn unknown(tools: &str) -> String {
    gettext("Para montar, a Loja precisa instalar ferramentas ({}). Não consegui saber o tamanho delas agora.").replace("{}", tools)
}
