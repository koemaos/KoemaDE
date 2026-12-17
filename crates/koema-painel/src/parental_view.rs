//! The Usuários page's Controle parental. In an administrator's session: a section for each other
//! account that is not an administrator (an administrator cannot be controlled, and the page says
//! so), with a switch, the highest age, whether the account may install, whether apps with no
//! rating are shown and the blocked apps, chosen from the installed ones. In the session of a
//! controlled account: what is limited, with no controls. What is kept is malcontent's, in
//! AccountsService ([`koema_shell::accounts::parental`]); the administrator's password is asked by
//! the session's own prompt, which polkit then keeps for a few minutes, so that a second switch
//! does not ask again. The page always says that this is no barrier against the terminal or the
//! browser.

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

use gettextrs::{gettext, ngettext};
use gtk4::{self as gtk, gio, prelude::*};
use koema_shell::accounts::{
    Listed, absent_text, clean_name, own_uid,
    parental::{self, AGES, Control, Limits},
    users,
};

use koema_painel::usuarios::{limit_text, missing_text, unreadable_text};

use crate::{
    layout::{self, Group},
    network_view::{note, wrapped},
    service::ServiceLine,
};

/// The age a switch turned on starts with.
const FIRST_AGE: u32 = 12;
/// The height of the list of apps, in pixels: at least three rows, and it scrolls in itself.
const LIST_MIN: i32 = 132;
const LIST_HEIGHT: i32 = 260;

fn shown_name(listed: &Listed) -> String {
    let who = &listed.account;
    clean_name(if who.real_name.is_empty() {
        &who.user_name
    } else {
        &who.real_name
    })
}

struct View {
    users: users::Source,
    own: parental::Source,
    bus: Option<gio::DBusConnection>,
    /// The intro and the sentence, for an administrator.
    intro: (gtk::Box, Group),
    /// What is limited, for the controlled account's own session.
    limited: (gtk::Box, Group),
    /// Where the sections of the accounts go.
    blocks: gtk::Box,
    shown: RefCell<Vec<Listed>>,
    /// The sections' models: their sources call them back, weakly.
    held: RefCell<Vec<Rc<Block>>>,
}

/// Puts the Controle parental on `column`, following AccountsService on `system_bus`.
pub fn attach(column: &gtk::Box, system_bus: Option<&gio::DBusConnection>) {
    let view = Rc::new_cyclic(|weak: &std::rc::Weak<View>| {
        let (a, b) = (weak.clone(), weak.clone());
        View {
            bus: system_bus.cloned(),
            users: users::Source::start(system_bus, move |_| {
                if let Some(view) = a.upgrade() {
                    view.show();
                }
            }),
            own: parental::Source::start(system_bus, own_uid(), move |_| {
                if let Some(view) = b.upgrade() {
                    view.show();
                }
            }),
            intro: layout::section(&gettext("Controle parental")),
            limited: layout::section(&gettext("Limites desta conta")),
            blocks: gtk::Box::new(gtk::Orientation::Vertical, layout::SECTION_GAP),
            shown: RefCell::default(),
            held: RefCell::default(),
        }
    });
    let intro = layout::line(
        Some("security-medium-symbolic"),
        &gettext("Limites para as outras contas"),
        &gettext(
            "O administrador escolhe, conta por conta, a idade dos aplicativos, se a conta pode instalar e quais aplicativos ficam bloqueados. Numa conta com controle, AppImage e AUR ficam desligados e não podem ser ligados. Uma conta de administrador não pode ter controle parental: ela mesma poderia desligá-lo.",
        ),
    );
    view.intro.1.append(&intro.root);
    let limit = layout::line(
        Some("dialog-warning-symbolic"),
        &gettext("Até onde isto vai"),
        &limit_text(),
    );
    view.intro.1.append(&limit.root);
    view.intro.0.set_visible(false);
    view.limited.0.set_visible(false);
    column.append(&view.intro.0);
    column.append(&view.limited.0);
    column.append(&view.blocks);
    view.show();
    column.connect_destroy(move |_| {
        let _ = &view;
    });
}

impl View {
    fn show(self: &Rc<Self>) {
        let accounts = self.users.accounts();
        let own = accounts.iter().find(|listed| listed.uid == u64::from(own_uid()));
        let administrator = own.is_some_and(Listed::is_administrator);
        self.intro.0.set_visible(administrator);
        let others: Vec<Listed> = if administrator {
            accounts
                .iter()
                .filter(|listed| listed.uid != u64::from(own_uid()) && !listed.is_administrator())
                .cloned()
                .collect()
        } else {
            Vec::new()
        };
        if *self.shown.borrow() != others {
            while let Some(child) = self.blocks.first_child() {
                self.blocks.remove(&child);
            }
            let mut held = Vec::new();
            for listed in &others {
                let block = Block::new(self.bus.as_ref(), listed);
                self.blocks.append(&block.root);
                held.push(block);
            }
            *self.held.borrow_mut() = held;
            *self.shown.borrow_mut() = others;
        }
        // the own account, when it is limited: what is limited, and no control
        let control = self.own.control();
        let controlled = !administrator && own.is_some() && control.controlled();
        self.limited.0.set_visible(controlled);
        let mut line = self.limited.1.root.first_child();
        while let Some(wrapper) = line {
            line = wrapper.next_sibling();
            self.limited.1.root.remove(&wrapper);
        }
        if controlled {
            for (icon, name, text) in limits_lines(&control) {
                let line = layout::line(Some(icon), &name, &text);
                self.limited.1.append(&line.root);
            }
        }
    }
}

/// What a controlled account is limited in, as a line each: icon, name and what it says.
fn limits_lines(control: &Control) -> Vec<(&'static str, String, String)> {
    let Control::Limits(limits) = control else {
        return vec![(
            "dialog-warning-symbolic",
            gettext("Limite mais forte"),
            unreadable_text(),
        )];
    };
    let mut lines = Vec::new();
    if let Some(age) = limits.age() {
        let shown = if limits.show_unrated {
            gettext("Aplicativos sem classificação aparecem.")
        } else {
            gettext("Aplicativos sem classificação ficam escondidos.")
        };
        lines.push((
            "system-users-symbolic",
            gettext("Idade máxima dos aplicativos"),
            format!("{}. {shown}", parental::age_name(age)),
        ));
    }
    lines.push((
        "system-software-install-symbolic",
        gettext("Instalar aplicativos"),
        if limits.may_install() {
            gettext("Pode.")
        } else {
            gettext("Não pode. Só usa o que já está instalado.")
        },
    ));
    let n = limits.list.len();
    if n > 0 {
        lines.push((
            "action-unavailable-symbolic",
            gettext("Aplicativos bloqueados"),
            ngettext(
                "{n} aplicativo ou programa não abre nesta conta.",
                "{n} aplicativos ou programas não abrem nesta conta.",
                n as u32,
            )
            .replace("{n}", &n.to_string()),
        ));
    }
    lines.push((
        "folder-download-symbolic",
        gettext("AppImage e AUR"),
        gettext("Desligados nesta conta."),
    ));
    lines.push((
        "dialog-warning-symbolic",
        gettext("Até onde isto vai"),
        limit_text(),
    ));
    lines
}

/// The section of one account.
struct Block {
    root: gtk::Box,
    source: parental::Source,
    on: (ServiceLine, gtk::Switch),
    age: (ServiceLine, gtk::DropDown),
    install: (ServiceLine, gtk::Switch),
    unrated: (ServiceLine, gtk::Switch),
    apps: ServiceLine,
    search: gtk::SearchEntry,
    rows: RefCell<Vec<(gio::AppInfo, gtk::Switch)>>,
    error: gtk::Label,
    /// The limits are in sight: something is limited, or was in this visit (the last limit taken away does not
    /// take the lines from under the hand).
    open: Cell<bool>,
    /// Set while the widgets are set from what is kept: they say nothing then.
    building: Cell<bool>,
}

impl Block {
    fn new(bus: Option<&gio::DBusConnection>, listed: &Listed) -> Rc<Self> {
        let name = shown_name(listed);
        let login = &listed.account.user_name;
        let (root, group) = layout::section(&gettext("Controle parental de {nome}").replace("{nome}", &name));
        let line = |icon: &str, title: String, about: String| {
            ServiceLine::new(icon, &title, &about.replace("{nome}", &name))
        };
        let on_line = line(
            "security-medium-symbolic",
            gettext("Controle parental"),
            gettext("A idade dos aplicativos, se {nome} pode instalar e o que fica bloqueado."),
        );
        let age_line = line(
            "system-users-symbolic",
            gettext("Idade máxima dos aplicativos"),
            gettext("Aplicativos de idade maior ficam escondidos e não podem ser instalados."),
        );
        let install_line = line(
            "system-software-install-symbolic",
            gettext("Pode instalar aplicativos"),
            gettext("Desligue para que {nome} só use o que já está instalado."),
        );
        let unrated_line = line(
            "dialog-question-symbolic",
            gettext("Mostrar aplicativos sem classificação"),
            gettext(
                "Alguns aplicativos não dizem para que idade servem. Por segurança ficam escondidos na Loja e, se forem Flatpaks, também no Menu Iniciar, a menos que você ligue isto. Os programas do próprio sistema, como os Arquivos, não dizem a idade e continuam aparecendo no Menu Iniciar.",
            ),
        );
        let apps = line(
            "action-unavailable-symbolic",
            gettext("Aplicativos bloqueados"),
            gettext("Marque os aplicativos que {nome} não pode abrir."),
        );
        let (on, install, unrated) = (gtk::Switch::new(), gtk::Switch::new(), gtk::Switch::new());
        let ages: Vec<String> = std::iter::once(gettext("Qualquer idade"))
            .chain(AGES.iter().map(|age| parental::age_name(*age)))
            .collect();
        let age = gtk::DropDown::from_strings(&ages.iter().map(String::as_str).collect::<Vec<_>>());
        age.set_valign(gtk::Align::Center);
        let named = |widget: &gtk::Widget, what: String| {
            widget.update_property(&[gtk::accessible::Property::Label(&format!("{what} ({login})"))]);
        };
        named(on.upcast_ref(), gettext("Controle parental"));
        named(install.upcast_ref(), gettext("Pode instalar aplicativos"));
        named(
            unrated.upcast_ref(),
            gettext("Mostrar aplicativos sem classificação"),
        );
        named(age.upcast_ref(), gettext("Idade máxima dos aplicativos"));
        for switch in [&on, &install, &unrated] {
            crate::view::switch_keys(switch);
        }
        on_line.switch(&on);
        age_line.line.end.append(&age);
        install_line.switch(&install);
        unrated_line.switch(&unrated);
        let search = gtk::SearchEntry::builder()
            .placeholder_text(gettext("Buscar aplicativos"))
            .hexpand(true)
            .build();
        named(search.upcast_ref(), gettext("Buscar aplicativos"));
        let list = gtk::ListBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .css_classes(["app-switches"])
            .build();
        let scroll = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .min_content_height(LIST_MIN)
            .max_content_height(LIST_HEIGHT)
            .child(&list)
            .build();
        let under = &apps.line.strip;
        under.set_visible(true);
        under.set_spacing(8);
        under.append(&search);
        under.append(&scroll);
        for line in [&on_line, &age_line, &install_line, &unrated_line, &apps] {
            group.append(line.root());
        }
        let error = wrapped();
        root.append(&error);

        let uid = u32::try_from(listed.uid).unwrap_or(u32::MAX);
        let block = Rc::new_cyclic(|weak: &std::rc::Weak<Block>| {
            let weak = weak.clone();
            Block {
                root,
                source: parental::Source::start(bus, uid, move |_| {
                    if let Some(block) = weak.upgrade() {
                        block.sync();
                    }
                }),
                on: (on_line, on),
                age: (age_line, age),
                install: (install_line, install),
                unrated: (unrated_line, unrated),
                apps,
                search,
                rows: RefCell::default(),
                error,
                open: Cell::default(),
                building: Cell::new(true),
            }
        });
        block.fill(&list);
        block.connect();
        block.dim();
        block.building.set(false);
        block
    }

    /// The installed apps, by name, each with a switch that blocks it, and the search over them.
    fn fill(self: &Rc<Self>, list: &gtk::ListBox) {
        let mut infos: Vec<gio::AppInfo> = gio::AppInfo::all()
            .into_iter()
            .filter(|info| info.should_show())
            .collect();
        infos.sort_by_key(|info| koema_config::fold(&info.display_name()));
        let mut names = Vec::new();
        for info in infos {
            let row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
            row.set_margin_top(6);
            row.set_margin_bottom(6);
            row.set_margin_start(12);
            row.set_margin_end(12);
            let icon = match info.icon() {
                Some(icon) => gtk::Image::from_gicon(&icon),
                None => gtk::Image::from_icon_name("application-x-executable"),
            };
            icon.set_pixel_size(24);
            let title = gtk::Label::builder()
                .label(info.display_name().as_str())
                .xalign(0.0)
                .hexpand(true)
                .wrap(true)
                .build();
            let switch = gtk::Switch::builder().valign(gtk::Align::Center).build();
            crate::view::switch_keys(&switch);
            switch.update_property(&[gtk::accessible::Property::Label(
                &gettext("Bloquear {app}").replace("{app}", &info.display_name()),
            )]);
            row.append(&icon);
            row.append(&title);
            row.append(&switch);
            list.append(&row);
            names.push(koema_config::fold(&info.display_name()));
            let (weak, target) = (Rc::downgrade(self), info.clone());
            switch.connect_active_notify(move |switch| {
                let Some(block) = weak.upgrade() else { return };
                if block.building.get() {
                    return;
                }
                let blocked = switch.is_active();
                block.edit(|limits| {
                    if blocked {
                        limits.block(&target);
                    } else {
                        limits.unblock(&target);
                    }
                });
            });
            self.rows.borrow_mut().push((info, switch));
        }
        let (search, names) = (self.search.clone(), names);
        list.set_filter_func(move |row| {
            let wanted = koema_config::fold(search.text().trim());
            names
                .get(row.index() as usize)
                .is_none_or(|name| name.contains(&wanted))
        });
        let list = list.clone();
        self.search
            .connect_search_changed(move |_| list.invalidate_filter());
    }

    fn connect(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        let on = move |switch: &gtk::Switch| {
            let Some(block) = weak.upgrade() else { return };
            if block.building.get() {
                return;
            }
            let wanted = switch.is_active();
            block.open.set(wanted);
            block.edit(|limits| {
                *limits = if wanted {
                    let mut on = limits.clone();
                    if !on.controlled() {
                        on.set_age(Some(FIRST_AGE));
                        // malcontent has two permissions and the page one switch
                        on.install_system = on.install;
                    }
                    on
                } else {
                    Limits::default()
                };
            });
        };
        self.on.1.connect_active_notify(on);
        let weak = Rc::downgrade(self);
        self.age.1.connect_selected_notify(move |dropdown| {
            let Some(block) = weak.upgrade() else { return };
            if block.building.get() {
                return;
            }
            let at = dropdown.selected() as usize;
            block.edit(|limits| limits.set_age(at.checked_sub(1).map(|i| AGES[i])));
        });
        for (which, switch) in [(false, &self.install.1), (true, &self.unrated.1)] {
            let weak = Rc::downgrade(self);
            switch.connect_active_notify(move |switch| {
                let Some(block) = weak.upgrade() else { return };
                if block.building.get() {
                    return;
                }
                let on = switch.is_active();
                block.edit(|limits| {
                    if which {
                        limits.show_unrated = on;
                    } else {
                        (limits.install, limits.install_system) = (on, on);
                    }
                });
            });
        }
    }

    /// Asks for what `change` makes of what is kept.
    fn edit(&self, change: impl FnOnce(&mut Limits)) {
        let mut limits = match self.source.control() {
            Control::Limits(limits) => limits,
            _ => return,
        };
        change(&mut limits);
        self.source.set(&limits);
    }

    /// Everything out of reach until the service has answered.
    fn dim(&self) {
        self.on.1.set_sensitive(false);
        self.show_limits(false);
    }

    fn show_limits(&self, shown: bool) {
        for line in [&self.age.0, &self.install.0, &self.unrated.0, &self.apps] {
            line.root().set_visible(shown);
        }
    }

    /// Sets the widgets from what is kept.
    fn sync(&self) {
        if !self.source.ready() {
            return;
        }
        self.building.set(true);
        let control = self.source.control();
        let (why, limits) = match &control {
            Control::Limits(limits) => (None, limits.clone()),
            Control::NoService => (Some(absent_text()), Limits::default()),
            Control::NoInterface => (Some(missing_text()), Limits::default()),
            Control::Unreadable => (Some(unreadable_text()), Limits::default()),
        };
        let controlled = limits.controlled();
        self.on.0.unavailable(why.as_deref());
        // an account with no control is one line
        self.open.set(controlled || self.open.get());
        self.show_limits(why.is_none() && self.open.get());
        self.unrated.1.set_sensitive(limits.age().is_some());
        self.on.1.set_active(controlled);
        self.age.1.set_selected(
            limits
                .age()
                .and_then(|age| AGES.iter().position(|a| *a == age))
                .map_or(0, |i| i as u32 + 1),
        );
        self.install.1.set_active(limits.may_install());
        self.unrated.1.set_active(limits.show_unrated);
        for (info, switch) in self.rows.borrow().iter() {
            switch.set_active(!limits.allows(info));
        }
        note(&self.error, self.source.error().as_deref());
        self.building.set(false);
    }
}
