//! The AppImages: what is asked of the Loja from outside (an address, a file), the confirmation,
//! the download and the reading in the Fila, and the page "AppImages" with the installed ones.
//!
//! Where the person says yes, in order: (1) the card of the confirmation (the site, the file, the
//! size, whether it can be updated): "Instalar" or "Só baixar", nothing is downloaded before; (2)
//! after the download and the reading in the closed sandbox, the Fila asks "Guardar" with what the
//! file says it is; (3) the Origem the file proposes itself is never taken: it is offered on the
//! page, as a choice of its own. Whoever opens an address can only make (1) appear.

use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    path::{Path, PathBuf},
    rc::{Rc, Weak},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

use gettextrs::gettext;
use gtk4::{self as gtk, gdk, gio, glib, prelude::*};
use koema_appimage::{
    Client, Error, Forge, Info, Looked, Offer, Origin, Placement, Provenance, Record, Store, desktop,
    forge::propose_origin, own_site,
};
use koema_config::store::Store as Settings;
use koema_loja::{
    address::{self, Request, Site},
    policy,
    queue::{Ask, End, Handle, Icon, Spec, Task},
};
use koema_painel::layout;

use crate::{
    loja::{Loja, Route},
    sheet::Choice,
    views::{column, scrolled, text},
};

/// What the Fila shows of a task of ours: its key starts with this (no package has a `:` in its name).
pub const KEY: &str = "appimage:";

thread_local! {
    static CURRENT: RefCell<Weak<Loja>> = RefCell::default();
    /// The app a finished task kept, by the task's key: what "Abrir" starts.
    static KEPT: RefCell<HashMap<String, String>> = RefCell::default();
    static COUNTER: Cell<u64> = const { Cell::new(0) };
}

pub fn register(loja: &Rc<Loja>) {
    CURRENT.with(|current| *current.borrow_mut() = Rc::downgrade(loja));
}

/// What the command line of a start (the first or a second one handed over) asks of the open Loja.
pub fn deliver(args: &[String]) {
    if let Some(loja) = CURRENT.with(|current| current.borrow().upgrade()) {
        loja.deliver(args);
    }
}

/// The app that the finished task `key` kept, if it kept one.
pub fn kept(key: &str) -> Option<String> {
    KEPT.with(|kept| kept.borrow().get(key).cloned())
}

/// Starts the menu entry of the app `id` (which starts `koema-appimage-abrir`).
pub fn open_app(id: &str) {
    open_app_saying(id, |_| {});
}

/// [`open_app`], and `failed` is told what the program wrote when it refuses or ends with an error
/// in its first seconds.
pub fn open_app_saying(id: &str, failed: impl Fn(String) + 'static) {
    // what the menu entry's `Exec=` says; the id is ours (`a-z`, `0-9`, `-`), never the file's
    if !desktop::valid_id(id) {
        return;
    }
    let started = gio::AppInfo::create_from_commandline(format!("koema-appimage-abrir {id}"), None, gio::AppInfoCreateFlags::NONE)
        .and_then(|info| crate::opening::launch(&info, failed));
    if let Err(error) = started {
        eprintln!("koema-loja: {} {error}", gettext("não abriu o aplicativo:"));
    }
}

pub fn forge_name(forge: Forge) -> &'static str {
    match forge {
        Forge::Github => "GitHub",
        Forge::Gitlab => "GitLab",
        Forge::Codeberg => "Codeberg",
    }
}

fn origin_text(origin: &Origin) -> String {
    format!("{} {}", forge_name(origin.forge), origin.project)
}

/// The client for `address`: the real one; in a build for tests, only the test's own server.
fn client_for(address: &str) -> Result<Client, Error> {
    #[cfg(feature = "test-server")]
    {
        let door = address::door().ok_or(Error::Offline)?;
        if !address.starts_with(&format!("http://{door}/")) {
            // a test never reaches another machine, whatever the address says
            return Err(Error::Offline);
        }
        let api = format!("http://{door}");
        // the test's server is a plain site: none of the forges' names is this address
        return Ok(Client::local([("github.invalid:1", api.as_str()), ("gitlab.invalid:1", api.as_str()), ("codeberg.invalid:1", api.as_str())]));
    }
    #[cfg(not(feature = "test-server"))]
    {
        let _ = address;
        Ok(Client::new())
    }
}

fn size_text(bytes: Option<u64>) -> String {
    match bytes {
        Some(bytes) => glib::format_size(bytes).to_string(),
        None => gettext("tamanho que o site não diz"),
    }
}

/// The name of the program in the file's name: `App-1.2-x86_64.AppImage` is `App-1.2-x86_64`.
fn stem(name: &str) -> String {
    let name = Path::new(name).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let cut = name.len().checked_sub(".appimage".len()).filter(|at| name.is_char_boundary(*at));
    let stem = match cut {
        Some(at) if name[at..].eq_ignore_ascii_case(".appimage") => &name[..at],
        _ => &name,
    };
    desktop::clean_text(stem, 80)
}

/// The machine of an ELF file from its header (bytes 18 and 19), without running anything.
fn machine_of(path: &Path) -> Option<u16> {
    use std::io::Read;
    let mut head = [0u8; 20];
    std::fs::File::open(path).ok()?.read_exact(&mut head).ok()?;
    Some(u16::from_le_bytes([head[18], head[19]]))
}

fn machine_name(machine: Option<u16>) -> String {
    match machine {
        Some(0x3e) => "x86-64".to_owned(),
        Some(0xb7) => "ARM 64 bits".to_owned(),
        Some(0x28) => "ARM 32 bits".to_owned(),
        Some(0x03) => "x86 32 bits".to_owned(),
        Some(other) => format!("{} {other:#x}", gettext("outro processador,")),
        None => gettext("não deu para ler"),
    }
}

fn downloads_dir() -> PathBuf {
    glib::user_special_dir(glib::UserDirectory::Downloads)
        .unwrap_or_else(|| glib::home_dir().join("Downloads"))
}

/// What the card says of where the bytes of `offer` come from when that is not the site of the
/// address, and whom the person has to trust. A project's file kept by its own forge (GitHub's
/// releases are in another name of GitHub's) is that project's, not another site's.
fn who(asked: &Site, offer: &Offer) -> (Option<String>, String) {
    let site = offer.site.to_ascii_lowercase();
    if let Some(origin) = offer.origin.as_ref().filter(|origin| site.is_empty() || own_site(origin.forge, &site)) {
        let warning = gettext(
            "Um AppImage é um arquivo de um site que ninguém do KoemaOS conferiu. Ele roda com o seu acesso: \
             pode ler e mudar tudo o que é seu. Qualquer pessoa publica no {site}: só instale se confiar em quem faz o projeto {projeto}.",
        );
        return (None, warning.replacen("{site}", forge_name(origin.forge), 1).replacen("{projeto}", &origin.project, 1));
    }
    if site.is_empty() || site == asked.host {
        return (None, Loja::warning_text(&asked.shown()));
    }
    let said = gettext("O endereço leva a outro site: o arquivo vem de {}.").replacen("{}", &site, 1);
    (Some(said), Loja::warning_text(&site))
}

/// Where the downloaded bytes came from, for the question before keeping them: the redirects are
/// followed again, so the site may be another than the card's.
fn came_from(offer: &Offer, site: &str) -> String {
    let asked = address::site(&offer.url).map(|s| s.shown()).unwrap_or_default();
    let same = address::site(&offer.url).is_some_and(|s| s.host.eq_ignore_ascii_case(site));
    if same || offer.origin.as_ref().is_some_and(|origin| own_site(origin.forge, site)) {
        return asked;
    }
    gettext("{primeiro}, que mandou buscar o arquivo em {site}").replacen("{primeiro}", &asked, 1).replacen("{site}", site, 1)
}

/// Moves a file over the empty one that claimed the name, also from another disk: the downloads
/// folder may be on one.
fn move_over(from: &Path, claimed: &mut std::fs::File, to: &Path) -> std::io::Result<()> {
    std::fs::rename(from, to).or_else(|_| {
        std::io::copy(&mut std::fs::File::open(from)?, claimed)?;
        claimed.sync_all()?;
        std::fs::remove_file(from)
    })
}

/// Moves `from` to the downloads folder under `name` (a plain file name, never over another file),
/// and says where. It is not made executable.
fn save_downloaded(from: &Path, name: &str) -> Result<PathBuf, Error> {
    use std::os::unix::fs::PermissionsExt;
    let dir = downloads_dir();
    std::fs::create_dir_all(&dir).map_err(|e| Error::io(gettext("criar a pasta de downloads"), e))?;
    let base = Path::new(name).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let base = desktop::clean_text(base.trim_start_matches('.'), 120);
    let base = if base.is_empty() { "AppImage".to_owned() } else { base };
    let (stem_part, ext) = match base.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() => (stem.to_owned(), format!(".{ext}")),
        _ => (base.clone(), String::new()),
    };
    for n in 1.. {
        let candidate = match n {
            1 => dir.join(&base),
            n => dir.join(format!("{stem_part} ({n}){ext}")),
        };
        // the name is claimed before it is used: an existing file is never overwritten
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&candidate) {
            Ok(mut claimed) => {
                if let Err(e) = move_over(from, &mut claimed, &candidate) {
                    let _ = std::fs::remove_file(&candidate);
                    return Err(Error::io(gettext("guardar o arquivo"), e));
                }
                let _ = std::fs::set_permissions(&candidate, std::fs::Permissions::from_mode(0o644));
                return Ok(candidate);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(Error::io(gettext("guardar o arquivo"), e)),
        }
    }
    unreachable!()
}

fn failed(error: &Error) -> End {
    End::Failed { what: error.to_string(), todo: gettext("Nada foi guardado no computador.") }
}

fn label_block(caption: &str, big: &gtk::Label) -> gtk::Box {
    let block = gtk::Box::new(gtk::Orientation::Vertical, 2);
    block.append(&text(caption, &["card-description"]));
    block.append(big);
    block
}

/// The name of the site, large: what anybody can write before it plain, what says who owns it bold.
fn host_label(site: &Site) -> gtk::Label {
    let (before, owner) = site.owner_split();
    let port = match site.port {
        Some(port) if port != 443 => format!(":{port}"),
        _ => String::new(),
    };
    let markup = format!(
        "{}<b>{}</b>{}",
        glib::markup_escape_text(&before),
        glib::markup_escape_text(&owner),
        glib::markup_escape_text(&port)
    );
    let label = gtk::Label::builder().use_markup(true).label(markup).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::Char).selectable(false).build();
    label.add_css_class("host-big");
    label
}

impl Loja {
    // from outside -----------------------------------------------------------------------

    /// What a start with `args` asks. Whoever asks can only make a card appear, and only when none
    /// is up and none was just answered; the rest is dropped without a word.
    pub fn deliver(self: &Rc<Self>, args: &[String]) {
        let Some(parsed) = address::parse_args(args) else { return };
        // the account's limits are not known yet: it waits for them (`parental_changed`), and a
        // limited account is never asked what it may not do
        if !policy::ready() {
            self.held_args.borrow_mut().push(args.to_vec());
            return;
        }
        if !self.may_ask_from_outside() {
            return;
        }
        self.window.present();
        let request = match parsed {
            Ok(request) => request,
            Err(refusal) => {
                self.say(&gettext("Não deu para abrir"), &refusal.text(), None);
                return;
            }
        };
        let of_the_aur = matches!(request, Request::OpenAur(_));
        match request {
            Request::Flatpakref(path) => self.open_flatpakref(path),
            Request::OpenApp(id) => self.open_app_page(id),
            _ if !policy::outside_sources_allowed() => {
                self.say(
                    &if of_the_aur { gettext("AUR não liberado") } else { gettext("AppImages não liberados") },
                    &gettext("Quem administra o computador escolheu que esta conta não usa AppImage nem AUR. Nada foi baixado nem instalado."),
                    None,
                );
            }
            Request::OpenAur(name) => self.open_aur_page(name),
            _ if !self.appimages_on() => self.say_appimages_off(),
            Request::Link(url) => self.confirm_link(url),
            Request::File(path) => self.confirm_file(path),
        }
    }

    /// Whether the AppImages are on: the account may, and its `store.toml` says so (a file with
    /// them on does not turn them on for an account that may not).
    pub fn appimages_on(&self) -> bool {
        policy::appimages_allowed() && koema_config::load(&self.config_dir, &Settings::default()).config.appimage
    }

    /// An address or a file arrived with the AppImages off: it says so and offers to turn them on.
    /// Nothing goes on by itself: the request is not kept.
    fn say_appimages_off(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        let turn_on = Choice::new(&gettext("Ver as configurações"), move || {
            if let Some(loja) = weak.upgrade() {
                loja.go_top(Route::Settings);
            }
        });
        self.say(
            &gettext("Os AppImages estão desligados"),
            &gettext(
                "Chegou um pedido para instalar um AppImage, mas esta opção está desligada. Nada foi baixado nem instalado. \
                 Se quiser, ligue \"AppImage\" nas configurações da Loja e peça de novo.",
            ),
            Some(turn_on),
        );
    }

    fn open_flatpakref(self: &Rc<Self>, path: PathBuf) {
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let read = gio::spawn_blocking(move || -> Result<koema_flatpak::flatpakref::FlatpakRef, String> {
                use std::io::Read;
                let mut text = String::new();
                std::fs::File::open(&path)
                    .and_then(|file| file.take(70_000).read_to_string(&mut text))
                    .map_err(|_| gettext("Não consegui ler o arquivo."))?;
                koema_flatpak::flatpakref::read(&text).map_err(|why| why.to_string())
            })
            .await;
            let Some(loja) = weak.upgrade() else { return };
            // a first start with the file: the catalogue is still being read; wait for it, not for ever
            for _ in 0..40 {
                let reading = matches!(*loja.catalog.borrow(), crate::loja::Catalog::Loading)
                    || matches!(*loja.flatpak.state.borrow(), crate::flatpak_ui::Flat::Loading);
                if !reading {
                    break;
                }
                glib::timeout_future(Duration::from_millis(250)).await;
            }
            let title = gettext("Aplicativo do Flathub");
            match read {
                Ok(Ok(reference)) => loja.show_flatpakref(&title, &reference.id),
                Ok(Err(why)) => {
                    loja.say(&gettext("Não deu para abrir o arquivo"), &why, None);
                }
                Err(_) => {
                    loja.say(&gettext("Não deu para abrir o arquivo"), &gettext("Não consegui ler o arquivo."), None);
                }
            }
        });
    }

    fn show_flatpakref(self: &Rc<Self>, title: &str, id: &str) {
        let on = koema_config::load(&self.config_dir, &Settings::default()).config.flatpak;
        let found = self.loaded().and_then(|loaded| {
            loaded.apps.iter().find_map(|app| {
                let at = app.sources.iter().position(|s| s.bundle.as_ref().is_some_and(|bundle| bundle.id == id))?;
                Some((app.id.clone(), at))
            })
        });
        // an app of the catalogue that this account may not see is not told apart by its name
        let hidden = self.loaded_all().is_some_and(|all| {
            all.apps.iter().any(|app| app.sources.iter().filter_map(|s| s.bundle.as_ref()).any(|bundle| bundle.id == id))
        });
        match (on, found) {
            (true, None) if hidden => {
                self.say(title, &gettext("Esta conta não pode ver este aplicativo."), None);
            }
            (true, Some((app, at))) => {
                // the file is of the Flatpak: that is the source chosen on the page
                self.flatpak.chosen.borrow_mut().insert(app.clone(), at);
                self.go(Route::App(app));
            }
            (false, _) => {
                let weak = Rc::downgrade(self);
                let settings = Choice::new(&gettext("Ver as configurações"), move || {
                    if let Some(loja) = weak.upgrade() {
                        loja.go_top(Route::Settings);
                    }
                });
                self.say(
                    title,
                    &gettext("Este arquivo é de um aplicativo do Flathub. Para instalar, ligue \"Flatpak\" nas configurações da Loja e abra o arquivo de novo."),
                    Some(settings),
                );
            }
            (true, None) => {
                let said = match self.loaded() {
                    Some(_) => gettext("A Loja não achou este aplicativo no catálogo do Flathub."),
                    None => gettext("A Loja ainda está lendo o catálogo. Abra o arquivo de novo daqui a pouco."),
                };
                self.say(title, &said, None);
            }
        }
    }

    // the confirmation ---------------------------------------------------------------------

    fn warning_text(host: &str) -> String {
        gettext(
            "Um AppImage é um arquivo de um site que ninguém do KoemaOS conferiu. Ele roda com o seu acesso: \
             pode ler e mudar tudo o que é seu. Só instale se confiar em {}.",
        )
        .replacen("{}", host, 1)
    }

    /// The card for an address: the site first and large, before anything is known; the rest when
    /// the library has asked the site (only the first bytes, none is kept) and said what it found.
    fn confirm_link(self: &Rc<Self>, url: String) {
        let Some(site) = address::site(&url) else { return };
        let body = gtk::Box::new(gtk::Orientation::Vertical, 12);
        let host = host_label(&site);
        body.append(&label_block(&gettext("Baixa do site"), &host));
        if let Some(unicode) = &site.unicode {
            body.append(&text(
                &gettext("Este nome usa letras que imitam outras: escrito como as imita, parece \"{}\". Confira se é o site que você espera.")
                    .replacen("{}", unicode, 1),
                &["warning"],
            ));
        }
        let real_site = text("", &["warning"]);
        real_site.set_visible(false);
        body.append(&real_site);
        let name = text(&stem(&percent_decoded_name(&url)), &["card-name"]);
        let facts = text(&gettext("Conferindo o arquivo no site…"), &["card-description"]);
        body.append(&name);
        body.append(&facts);
        let list = gtk::Box::new(gtk::Orientation::Vertical, 4);
        list.set_visible(false);
        body.append(&list);
        let update = text("", &["card-description"]);
        update.set_visible(false);
        body.append(&update);
        let warning = text(&Self::warning_text(&site.shown()), &["warning"]);
        body.append(&warning);

        let cancel = gio::Cancellable::new();
        let picked: Rc<RefCell<Vec<Offer>>> = Rc::default();
        let chosen: Rc<Cell<usize>> = Rc::default();
        let act = |only_save: bool| {
            let (weak, picked, chosen) = (Rc::downgrade(self), picked.clone(), chosen.clone());
            move || {
                let (Some(loja), Some(offer)) = (weak.upgrade(), picked.borrow().get(chosen.get()).cloned()) else { return };
                loja.start_download(offer, only_save);
            }
        };
        let stop = cancel.clone();
        let Some(card) = self.open_card(
            &gettext("Instalar um AppImage?"),
            &body,
            vec![
                Choice::yes(&gettext("Instalar"), act(false)),
                Choice { guarded: true, ..Choice::new(&gettext("Só baixar"), act(true)) },
                Choice::new(&gettext("Cancelar"), move || stop.cancel()),
            ],
        ) else {
            return;
        };
        let (weak, list, picked_in, chosen_in) = (Rc::downgrade(self), list.clone(), picked.clone(), chosen.clone());
        let site_known = site.clone();
        glib::spawn_future_local(async move {
            let asked = url.clone();
            let found = gio::spawn_blocking(move || client_for(&asked).and_then(|client| client.look(&asked, &cancel))).await;
            let Some(loja) = weak.upgrade() else { return };
            // the card was answered (or closed) while the site was asked
            if !loja.card_is_up() {
                return;
            }
            let offers = match found {
                Ok(Ok(Looked::One(offer))) => vec![offer],
                Ok(Ok(Looked::Choose(offers))) => offers,
                Ok(Err(why)) => {
                    facts.set_label(&why.to_string());
                    facts.add_css_class("warning");
                    return;
                }
                Err(_) => {
                    facts.set_label(&Error::Offline.to_string());
                    return;
                }
            };
            let first = &offers[0];
            // the site the bytes really come from, after the redirects; of several files, any other site
            let odd = offers.iter().find(|offer| who(&site_known, offer).0.is_some()).unwrap_or(first);
            let (elsewhere, trust) = who(&site_known, odd);
            if let Some(said) = elsewhere {
                real_site.set_label(&said);
                real_site.set_visible(true);
            }
            warning.set_label(&trust);
            facts.set_label(&format!("{} · {}", size_text(first.size), gettext("o site diz que é um AppImage")));
            name.set_label(&desktop::clean_text(&first.file_name, 120));
            if offers.len() > 1 {
                facts.set_label(&gettext("O projeto tem mais de um arquivo para este computador. Escolha um:"));
                let mut group: Option<gtk::CheckButton> = None;
                for (at, offer) in offers.iter().enumerate() {
                    let button = gtk::CheckButton::with_label(&format!("{} · {}", offer.file_name, size_text(offer.size)));
                    button.set_group(group.as_ref());
                    let chosen = chosen_in.clone();
                    button.connect_toggled(move |b| {
                        if b.is_active() {
                            chosen.set(at);
                        }
                    });
                    list.append(&button);
                    group.get_or_insert(button);
                }
                list.set_visible(true);
            }
            let kind = match &first.origin {
                Some(origin) => gettext("Dá para atualizar pelo Painel de Configurações: as versões novas saem de {}.")
                    .replacen("{}", &origin_text(origin), 1),
                None => gettext("Não vai se atualizar sozinho: o site não diz de onde saem as versões novas."),
            };
            update.set_label(&kind);
            update.set_visible(true);
            if loja.installed_with_name(&stem(&first.file_name)) {
                update.set_label(&format!(
                    "{kind} {}",
                    gettext("Já há um aplicativo com este nome instalado: este vira outro, ao lado.")
                ));
            }
            *picked_in.borrow_mut() = offers;
            card.ready();
        });
    }

    /// Whether an app of the same name is installed (read from the record: a quick look).
    fn installed_with_name(&self, name: &str) -> bool {
        let id = desktop::make_id(name);
        Store::user().record(&id).is_ok()
    }

    /// The card for a file of the disk: nothing is asked of any network.
    fn confirm_file(self: &Rc<Self>, path: PathBuf) {
        let Ok(meta) = std::fs::metadata(&path) else {
            self.say(&gettext("Não deu para abrir"), &gettext("Não consegui ler o arquivo."), None);
            return;
        };
        if !meta.is_file() {
            self.say(&gettext("Não deu para abrir"), &gettext("Isto não é um arquivo comum."), None);
            return;
        }
        let name = stem(&path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
        let body = gtk::Box::new(gtk::Orientation::Vertical, 12);
        let place = gtk::Label::builder().label(gettext("Do seu computador")).xalign(0.0).build();
        place.add_css_class("host-big");
        body.append(&label_block(&gettext("De onde vem"), &place));
        body.append(&text(&name, &["card-name"]));
        body.append(&text(&size_text(Some(meta.len())), &["card-description"]));
        body.append(&text(
            &gettext("Não vai se atualizar sozinho, a menos que o próprio arquivo diga de onde saem as versões novas e você aceite depois."),
            &["card-description"],
        ));
        let warning = gettext(
            "Um AppImage é um arquivo que ninguém do KoemaOS conferiu. Ele roda com o seu acesso: \
             pode ler e mudar tudo o que é seu. Só instale se confiar em quem o fez.",
        );
        body.append(&text(&warning, &["warning"]));
        let weak = Rc::downgrade(self);
        let on_path = path.clone();
        let Some(card) = self.open_card(
            &gettext("Instalar um AppImage?"),
            &body,
            vec![
                Choice::yes(&gettext("Instalar"), move || {
                    if let Some(loja) = weak.upgrade() {
                        loja.start_file(on_path.clone());
                    }
                }),
                Choice::new(&gettext("Cancelar"), || {}),
            ],
        ) else {
            return;
        };
        card.ready();
    }

    // the Fila --------------------------------------------------------------------------

    fn next_key() -> String {
        COUNTER.with(|c| {
            c.set(c.get() + 1);
            format!("{KEY}{}", c.get())
        })
    }

    fn add_task(self: &Rc<Self>, title: String, key: String, run: impl FnOnce(Handle) -> std::pin::Pin<Box<dyn std::future::Future<Output = End>>> + 'static) {
        self.queue.add(Spec {
            title,
            icon: Icon { file: None, name: Some("application-x-executable".to_owned()) },
            source: gettext("AppImage"),
            key,
            removing: false,
            from: koema_loja::queue::Origin::Outside,
            run: Box::new(run),
        });
        // the person sees it where it goes: the page of the AppImages
        self.go_top(Route::AppImages);
    }

    /// What the person is asked after the reading, in lines.
    fn facts(info: &Info, machine: Option<u16>, from: &str, origin: Option<&Origin>, same_name: bool) -> Ask {
        let mut goes = vec![
            format!("{} {}", gettext("Nome:"), info.name),
            format!("{} {}", gettext("Versão:"), info.version.clone().unwrap_or_else(|| gettext("o arquivo não diz"))),
            format!("{} {}", gettext("Feito para:"), machine_name(machine)),
            format!("{} {}", gettext("Veio de:"), from),
            match origin {
                Some(origin) => format!("{} {}", gettext("Vai se atualizar por:"), origin_text(origin)),
                None => gettext("Não vai se atualizar sozinho."),
            },
        ];
        if let Some((proposed, _)) = info.update_info.as_deref().and_then(propose_origin)
            && origin != Some(&proposed)
        {
            goes.push(
                gettext("O arquivo diz que as versões novas saem de {}. Isso só vale se você aceitar, na página AppImages, depois de guardar.")
                    .replacen("{}", &origin_text(&proposed), 1),
            );
        }
        if let Some(why) = &info.icon_note {
            goes.push(why.to_string());
        }
        if same_name {
            goes.push(gettext("Já há um aplicativo com este nome instalado: este vira outro, ao lado."));
        }
        Ask {
            text: gettext("O arquivo foi lido sem ser aberto. Ele diz que é:"),
            goes,
            yes: gettext("Guardar"),
        }
    }

    fn start_download(self: &Rc<Self>, offer: Offer, only_save: bool) {
        let key = Self::next_key();
        let (title, task_key) = (stem(&offer.file_name), key.clone());
        self.add_task(title, key, move |handle| {
            Box::pin(async move {
                let client = match client_for(&offer.url) {
                    Ok(client) => client,
                    Err(why) => return failed(&why),
                };
                let downloaded = match fetch(&handle, client, offer.clone()).await {
                    Ok(downloaded) => downloaded,
                    Err(end) => return end,
                };
                if only_save {
                    let name = offer.file_name.clone();
                    let path = downloaded.path.clone();
                    return match gio::spawn_blocking(move || save_downloaded(&path, &name)).await {
                        Ok(Ok(saved)) => End::Done(
                            gettext("Salvo em {pasta}. Não foi aberto nem instalado. Veio de {site}.")
                                .replacen("{pasta}", &saved.display().to_string(), 1)
                                .replacen("{site}", &came_from(&offer, &downloaded.site), 1),
                        ),
                        Ok(Err(why)) => {
                            let _ = std::fs::remove_file(&downloaded.path);
                            failed(&why)
                        }
                        Err(_) => End::Cancelled,
                    };
                }
                let site = came_from(&offer, &downloaded.site);
                let provenance = Provenance {
                    came_from: offer.url.clone(),
                    origin: offer.origin.clone(),
                    tag: offer.tag.clone(),
                    published: offer.published,
                    asset: Some(offer.file_name.clone()),
                };
                let end = review_and_keep(&handle, downloaded.path.clone(), Placement::Move, provenance, &site, &task_key).await;
                let _ = std::fs::remove_file(&downloaded.path);
                end
            })
        });
    }

    fn start_file(self: &Rc<Self>, path: PathBuf) {
        let key = Self::next_key();
        let title = stem(&path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
        let task_key = key.clone();
        self.add_task(title, key, move |handle| {
            Box::pin(async move {
                let provenance = Provenance { came_from: path.display().to_string(), ..Default::default() };
                review_and_keep(&handle, path, Placement::Copy, provenance, &gettext("o seu computador"), &task_key).await
            })
        });
    }
}

/// The download of `offer` into the private folder, with progress and "Cancelar".
async fn fetch(handle: &Handle, client: Client, offer: Offer) -> Result<koema_appimage::Downloaded, End> {
    let cancel = gio::Cancellable::new();
    let on_cancel = cancel.clone();
    handle.on_cancel(move || on_cancel.cancel());
    handle.running(None, Some(gettext("Baixando…")), true);
    let seen = Arc::new((AtomicU64::new(0), AtomicU64::new(0)));
    let finished = Rc::new(Cell::new(false));
    // the number moves only while the bytes do: the timer is on for the length of the download
    glib::spawn_future_local({
        let (handle, seen, finished) = (handle.clone(), seen.clone(), finished.clone());
        async move {
            while !finished.get() {
                glib::timeout_future(Duration::from_millis(200)).await;
                let (done, total) = (seen.0.load(Ordering::Relaxed), seen.1.load(Ordering::Relaxed));
                if !finished.get() {
                    let percentage = (total > 0).then(|| ((done as f64 / total as f64) * 100.0).min(100.0) as u32);
                    let note = format!("{} {}", gettext("Baixando…"), glib::format_size(done));
                    handle.running(percentage, Some(note), true);
                }
            }
        }
    });
    let progress = seen.clone();
    let job = gio::spawn_blocking(move || {
        client.download(
            &Store::user(),
            &offer,
            &|done, total| {
                progress.0.store(done, Ordering::Relaxed);
                progress.1.store(total.unwrap_or(0), Ordering::Relaxed);
            },
            &cancel,
        )
    })
    .await;
    finished.set(true);
    match job {
        Ok(Ok(downloaded)) => Ok(downloaded),
        Ok(Err(Error::Cancelled)) | Err(_) => Err(End::Cancelled),
        Ok(Err(why)) => Err(failed(&why)),
    }
}

/// Reads the file closed in the sandbox, says what it found and asks "Guardar"; then keeps it.
async fn review_and_keep(
    handle: &Handle,
    path: PathBuf,
    placement: Placement,
    provenance: Provenance,
    from: &str,
    key: &str,
) -> End {
    handle.running(None, Some(gettext("Lendo o arquivo sem abrir…")), false);
    let read_path = path.clone();
    let read = gio::spawn_blocking(move || (koema_appimage::read(&read_path), machine_of(&read_path))).await;
    let Ok((info, machine)) = read else { return End::Cancelled };
    if let Some(why) = &info.unread {
        return failed(why);
    }
    if machine.is_some_and(|m| m != 0x3e) {
        return End::Failed {
            what: gettext("Este arquivo é para outro tipo de processador ({}) e não roda neste computador.").replacen("{}", &machine_name(machine), 1),
            todo: gettext("Nada foi guardado no computador."),
        };
    }
    let same_name = Store::user().record(&desktop::make_id(&info.name)).is_ok();
    let ask = Loja::facts(&info, machine, from, provenance.origin.as_ref(), same_name);
    if !handle.ask(ask).await {
        return End::Cancelled;
    }
    handle.running(None, Some(gettext("Guardando…")), false);
    let kept = gio::spawn_blocking(move || {
        let store = Store::user();
        let record = store.keep_with(&path, placement, &info, provenance)?;
        // the person said yes to this exact file: it may run now, from the menu
        store.confirm_executable(&record.id)?;
        Ok::<Record, Error>(record)
    })
    .await;
    match kept {
        Ok(Ok(record)) => {
            KEPT.with(|kept| kept.borrow_mut().insert(key.to_owned(), record.id.clone()));
            End::Done(gettext("Instalado. Está no menu de aplicativos."))
        }
        Ok(Err(why)) => failed(&why),
        Err(_) => End::Cancelled,
    }
}

/// The name a link's path ends in, decoded and cleaned (the library says the real one later).
fn percent_decoded_name(url: &str) -> String {
    let path = url.split(['?', '#']).next().unwrap_or_default();
    let last = path.rsplit('/').next().unwrap_or_default();
    glib::Uri::unescape_string(last, None).map(|s| s.to_string()).unwrap_or_else(|| last.to_owned())
}

// the page ------------------------------------------------------------------------------

impl Loja {
    pub fn appimages_page(self: &Rc<Self>) -> gtk::Widget {
        let column = column();
        column.append(&layout::page_head(
            &gettext("AppImages"),
            &gettext("Programas que vêm num único arquivo, baixados do site de quem os faz. Ninguém do KoemaOS os conferiu."),
        ));
        let notice = layout::notice();
        column.append(&notice);

        // what the Fila has of ours, with its buttons and its question
        let mine: Vec<Rc<Task>> = self.queue.tasks().into_iter().filter(|task| task.key.starts_with(KEY)).collect();
        if !mine.is_empty() {
            let (section, group) = layout::section(&gettext("Em andamento"));
            for task in &mine {
                group.append(&self.task_line(task, false));
            }
            column.append(&section);
        }

        let (section, group) = layout::section(&gettext("Adicionar"));
        let link = layout::line(
            Some("insert-link-symbolic"),
            &gettext("Colar um link"),
            &gettext("O endereço do arquivo, ou da página do projeto no GitHub, GitLab ou Codeberg. A Loja pergunta antes de baixar."),
        );
        let entry = gtk::Entry::builder().hexpand(true).placeholder_text(gettext("Cole aqui o link do AppImage")).build();
        entry.update_property(&[gtk::accessible::Property::Label(&gettext("Link do AppImage"))]);
        let check = gtk::Button::with_label(&gettext("Conferir"));
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        row.append(&entry);
        row.append(&check);
        link.strip.append(&row);
        link.strip.set_visible(true);
        let submit = {
            let (weak, entry, notice) = (Rc::downgrade(self), entry.clone(), notice.clone());
            move || {
                let Some(loja) = weak.upgrade() else { return };
                match address::parse_pasted(&entry.text()) {
                    Ok(url) => {
                        notice.set_visible(false);
                        loja.confirm_link(url);
                    }
                    Err(refusal) => {
                        notice.set_label(&refusal.text());
                        notice.set_visible(true);
                    }
                }
            }
        };
        let again = submit.clone();
        check.connect_clicked(move |_| submit());
        entry.connect_activate(move |_| again());
        group.append(&link.root);

        let file = layout::line(
            Some("document-open-symbolic"),
            &gettext("Escolher um arquivo"),
            &gettext("Um AppImage que já está no seu computador. Você também pode soltar o arquivo nesta página."),
        );
        let choose = gtk::Button::with_label(&gettext("Escolher um arquivo"));
        let weak = Rc::downgrade(self);
        choose.connect_clicked(move |_| {
            let Some(loja) = weak.upgrade() else { return };
            let filter = gtk::FileFilter::new();
            filter.add_suffix("AppImage");
            filter.add_suffix("appimage");
            filter.set_name(Some("AppImage"));
            let filters = gio::ListStore::new::<gtk::FileFilter>();
            filters.append(&filter);
            let dialog = gtk::FileDialog::builder().title(gettext("Escolher um AppImage")).filters(&filters).build();
            let weak = Rc::downgrade(&loja);
            dialog.open(Some(&loja.window), gio::Cancellable::NONE, move |chosen| {
                if let (Some(loja), Ok(file)) = (weak.upgrade(), chosen)
                    && let Some(path) = file.path()
                {
                    loja.confirm_file(path);
                }
            });
        });
        file.end.append(&choose);
        group.append(&file.root);
        // dropping a file on the page asks the same as choosing it
        let drop = gtk::DropTarget::new(gio::File::static_type(), gdk::DragAction::COPY);
        let weak = Rc::downgrade(self);
        drop.connect_drop(move |_, value, _, _| {
            let (Some(loja), Ok(file)) = (weak.upgrade(), value.get::<gio::File>()) else { return false };
            let Some(path) = file.path() else { return false };
            loja.deliver_drop(path);
            true
        });
        column.add_controller(drop);

        let on = koema_config::load(&self.config_dir, &Settings::default()).config.appimages_update_in_painel;
        let updates = layout::line(
            Some("view-refresh-symbolic"),
            &gettext("As atualizações são no Painel"),
            &match on {
                true => gettext("A Loja não atualiza nada. A página Atualizações do Painel de Configurações mostra as versões novas dos AppImages que têm Origem e atualiza."),
                false => gettext("A Loja não atualiza nada. Para os AppImages se atualizarem, ligue \"Atualizar os AppImages pelo Painel de Configurações\" nas configurações da Loja: a atualização é feita no Painel."),
            },
        );
        let open = gtk::Button::with_label(&gettext("Abrir Atualizações"));
        open.connect_clicked(|_| crate::fila::open_updates());
        updates.end.append(&open);
        group.append(&updates.root);
        column.append(&section);

        // the installed ones: read away from the window, with the file checked
        let (installed, list) = layout::section(&gettext("Instalados"));
        let reading = layout::line(None, &gettext("Lendo os AppImages instalados…"), "").root;
        list.append(&reading);
        column.append(&installed);
        let (weak, list_weak) = (Rc::downgrade(self), list.root.downgrade());
        glib::spawn_future_local(async move {
            let listed = gio::spawn_blocking(|| {
                let store = Store::user();
                store.list().map(|all| {
                    all.into_iter()
                        .map(|listed| {
                            let checked = listed.record.as_ref().ok().map(|_| store.check(&listed.id).err());
                            (listed, checked.flatten())
                        })
                        .collect::<Vec<_>>()
                })
            })
            .await;
            let (Some(loja), Some(_)) = (weak.upgrade(), list_weak.upgrade()) else { return };
            list.remove(&reading);
            match listed {
                Ok(Ok(all)) if !all.is_empty() => {
                    for (listed, problem) in all {
                        list.append(&loja.installed_line(listed, problem));
                    }
                }
                Ok(Ok(_)) => list.append(&layout::line(None, &gettext("Nenhum AppImage instalado ainda."), "").root),
                Ok(Err(why)) => list.append(&layout::line(None, &why.to_string(), "").root),
                Err(_) => list.append(&layout::line(None, &gettext("Não consegui ler os AppImages instalados."), "").root),
            }
        });

        // a task of ours that came or went changes the page
        let shown: Vec<(u64, bool)> = mine.iter().map(|task| (task.id, task.state().active())).collect();
        let (weak, marker) = (Rc::downgrade(self), column.downgrade());
        self.watch_page(move || {
            let (Some(loja), Some(_)) = (weak.upgrade(), marker.upgrade()) else { return false };
            let now: Vec<(u64, bool)> = loja.queue.tasks().iter().filter(|t| t.key.starts_with(KEY)).map(|t| (t.id, t.state().active())).collect();
            if now != shown {
                let weak = Rc::downgrade(&loja);
                glib::idle_add_local_once(move || {
                    if let Some(loja) = weak.upgrade()
                        && *loja.route.borrow() == Route::AppImages
                    {
                        loja.refresh();
                    }
                });
                return false;
            }
            true
        });
        scrolled(&column, crate::views::WIDE).upcast()
    }

    fn deliver_drop(self: &Rc<Self>, path: PathBuf) {
        // a file dropped is the person's own act, but it passes the same gates as any file
        if !policy::appimages_allowed() || !self.appimages_on() {
            return;
        }
        match address::parse_arg(&path.display().to_string()) {
            Ok(Request::File(path)) => self.confirm_file(path),
            _ => {
                self.say(&gettext("Não deu para abrir"), &gettext("Solte um arquivo que termina em .AppImage."), None);
            }
        }
    }

    /// One installed AppImage: icon, name, version, Origem or why it does not update, size and what
    /// can be done with it.
    fn installed_line(self: &Rc<Self>, listed: koema_appimage::Listed, problem: Option<Error>) -> gtk::Widget {
        let id = listed.id.clone();
        let record = match listed.record {
            Ok(record) => record,
            Err(why) => {
                let line = layout::line(Some("dialog-warning-symbolic"), &id, &gettext("Este aplicativo está com o registro quebrado: {}").replacen("{}", &why.to_string(), 1));
                let remove = self.remove_button(&id, &id);
                line.end.append(&remove);
                return line.root.upcast();
            }
        };
        let folder = Store::user().folder(&id);
        let origin = match (&record.origin, &record.update_info) {
            (Some(origin), _) => format!("{} {}", gettext("Origem:"), origin_text(origin)),
            (None, _) => gettext("não se atualiza: o arquivo não tem uma Origem aceita"),
        };
        let mut parts = vec![
            record.version.clone().map(|v| format!("{} {v}", gettext("versão"))).unwrap_or_else(|| gettext("versão que o arquivo não diz")),
            origin,
            glib::format_size(record.size).to_string(),
        ];
        if record.previous.is_some() {
            parts.push(gettext("a versão anterior está guardada"));
        }
        let line = layout::line(None, &record.name, &parts.join(" · "));
        if let Some(main) = line.root.first_child().and_downcast::<gtk::Box>() {
            let file = record.icon.as_ref().map(|icon| folder.join(icon));
            main.prepend(&crate::icons::icon_of(&self.textures, file, None, 40));
        }
        if let Some(problem) = &problem {
            let said = match problem {
                Error::HashDiffers | Error::SizeDiffers => gettext("O arquivo mudou desde que foi guardado. Não abra: remova e instale de novo."),
                _ => gettext("O arquivo sumiu ou está quebrado: {}").replacen("{}", &problem.to_string(), 1),
            };
            line.strip.append(&text(&said, &["warning"]));
            line.strip.set_visible(true);
        } else {
            let open = gtk::Button::with_label(&gettext("Abrir"));
            open.add_css_class("primary");
            let (open_id, name, strip) = (id.clone(), record.name.clone(), line.strip.downgrade());
            open.connect_clicked(move |_| {
                let (name, strip) = (name.clone(), strip.clone());
                open_app_saying(&open_id, move |said| {
                    if let Some(strip) = strip.upgrade() {
                        crate::opening::show_note(&strip, &name, &said);
                        strip.set_visible(true);
                    }
                });
            });
            line.end.append(&open);
        }
        if let Some((proposed, _)) = record.update_info.as_deref().and_then(propose_origin).filter(|(o, _)| record.origin.as_ref() != Some(o)) {
            let accept = gtk::Button::with_label(&gettext("Atualizar por {}").replacen("{}", &origin_text(&proposed), 1));
            let (weak, id, name) = (Rc::downgrade(self), id.clone(), record.name.clone());
            accept.connect_clicked(move |_| {
                if let Some(loja) = weak.upgrade() {
                    loja.offer_origin(&id, &name, proposed.clone());
                }
            });
            line.strip.append(&accept);
            line.strip.set_visible(true);
        }
        if record.previous.is_some() {
            let back = gtk::Button::with_label(&gettext("Voltar à versão anterior"));
            let (weak, id, name) = (Rc::downgrade(self), id.clone(), record.name.clone());
            back.connect_clicked(move |_| {
                if let Some(loja) = weak.upgrade() {
                    loja.confirm_revert(&id, &name);
                }
            });
            line.end.append(&back);
        }
        line.end.append(&self.remove_button(&id, &record.name));
        line.root.upcast()
    }

    fn remove_button(self: &Rc<Self>, id: &str, name: &str) -> gtk::Button {
        let button = gtk::Button::with_label(&gettext("Remover"));
        let (weak, id, name) = (Rc::downgrade(self), id.to_owned(), name.to_owned());
        button.update_property(&[gtk::accessible::Property::Label(&gettext("Remover {}").replacen("{}", &name, 1))]);
        button.connect_clicked(move |_| {
            let Some(loja) = weak.upgrade() else { return };
            let body = gtk::Box::new(gtk::Orientation::Vertical, 8);
            body.append(&text(
                &gettext(
                    "Sai do menu e o arquivo é apagado. O que o aplicativo guardou por conta própria (as suas configurações e arquivos dele) fica onde está: a Loja não sabe onde é e não mexe.",
                ),
                &["description-text"],
            ));
            let (weak, id) = (Rc::downgrade(&loja), id.clone());
            let card = loja.open_card(
                &gettext("Remover {}?").replacen("{}", &name, 1),
                &body,
                vec![
                    Choice::yes(&gettext("Remover"), move || {
                        let (weak, id) = (weak.clone(), id.clone());
                        glib::spawn_future_local(async move {
                            let result = gio::spawn_blocking(move || Store::user().remove(&id, koema_appimage::Data::Keep)).await;
                            if let Some(loja) = weak.upgrade() {
                                if let Ok(Err(why)) = result {
                                    loja.say(&gettext("Não deu para remover"), &why.to_string(), None);
                                }
                                loja.refresh();
                            }
                        });
                    }),
                    Choice::new(&gettext("Cancelar"), || {}),
                ],
            );
            if let Some(card) = card {
                card.ready();
            }
        });
        button
    }

    fn confirm_revert(self: &Rc<Self>, id: &str, name: &str) {
        let body = gtk::Box::new(gtk::Orientation::Vertical, 8);
        body.append(&text(&gettext("O aplicativo volta a ser o arquivo de antes da última atualização."), &["description-text"]));
        let (weak, id) = (Rc::downgrade(self), id.to_owned());
        if let Some(card) = self.open_card(
            &gettext("Voltar {} à versão anterior?").replacen("{}", name, 1),
            &body,
            vec![
                Choice::yes(&gettext("Voltar"), move || {
                    let (weak, id) = (weak.clone(), id.clone());
                    glib::spawn_future_local(async move {
                        let result = gio::spawn_blocking(move || Store::user().revert(&id)).await;
                        if let Some(loja) = weak.upgrade() {
                            if let Ok(Err(why)) = result {
                                loja.say(&gettext("Não deu para voltar"), &why.to_string(), None);
                            }
                            loja.refresh();
                        }
                    });
                }),
                Choice::new(&gettext("Cancelar"), || {}),
            ],
        ) {
            card.ready();
        }
    }

    /// The Origem a file proposes for itself: the person accepts it here, on its own, never by default.
    fn offer_origin(self: &Rc<Self>, id: &str, name: &str, origin: Origin) {
        let body = gtk::Box::new(gtk::Orientation::Vertical, 8);
        body.append(&text(
            &gettext(
                "O próprio arquivo diz que as versões novas saem de {}. Ninguém conferiu isso: aceite só se confiar nele. \
                 Aceitando, o Painel de Configurações passa a procurar versões novas lá.",
            )
            .replacen("{}", &origin_text(&origin), 1),
            &["description-text"],
        ));
        let (weak, id) = (Rc::downgrade(self), id.to_owned());
        if let Some(card) = self.open_card(
            &gettext("Atualizar {} por esse projeto?").replacen("{}", name, 1),
            &body,
            vec![
                Choice::yes(&gettext("Aceitar"), move || {
                    let (weak, id, origin) = (weak.clone(), id.clone(), origin.clone());
                    glib::spawn_future_local(async move {
                        let result = gio::spawn_blocking(move || Store::user().set_origin(&id, origin)).await;
                        if let Some(loja) = weak.upgrade() {
                            if let Ok(Err(why)) = result {
                                loja.say(&gettext("Não deu para guardar a escolha"), &why.to_string(), None);
                            }
                            loja.refresh();
                        }
                    });
                }),
                Choice::new(&gettext("Agora não"), || {}),
            ],
        ) {
            card.ready();
        }
    }

}

#[cfg(test)]
mod tests {
    use super::*;

    fn offer(url: &str, site: &str, origin: Option<(Forge, &str)>) -> Offer {
        Offer {
            file_name: "App.AppImage".into(),
            url: url.into(),
            site: site.into(),
            size: None,
            version: None,
            origin: origin.map(|(forge, project)| Origin { forge, project: project.into() }),
            digest: None,
            tag: None,
            published: None,
        }
    }

    #[test]
    fn a_project_s_own_storage_is_not_another_site_and_anything_else_is() {
        let url = "https://github.com/o/r/releases/download/v1/App.AppImage";
        let github = address::site(url).unwrap();
        // GitHub keeps the releases under another name: no alarm, and the project is whom to trust
        let own = offer(url, "release-assets.githubusercontent.com", Some((Forge::Github, "o/r")));
        let (elsewhere, trust) = who(&github, &own);
        assert!(elsewhere.is_none() && trust.contains("o/r") && !trust.contains("githubusercontent"), "{trust}");
        assert_eq!(came_from(&own, "release-assets.githubusercontent.com"), "github.com");
        // a release that points at a file of any other site says so, project or not
        let gitlab = address::site("https://gitlab.com/o/r").unwrap();
        let (elsewhere, trust) = who(&gitlab, &offer("https://evil.example/App.AppImage", "evil.example", Some((Forge::Gitlab, "o/r"))));
        assert!(elsewhere.unwrap().contains("evil.example") && trust.contains("evil.example"), "{trust}");
        // a plain site, and one that leads to another
        let plain = address::site("https://example.org/App.AppImage").unwrap();
        let (elsewhere, trust) = who(&plain, &offer("https://example.org/App.AppImage", "example.org", None));
        assert!(elsewhere.is_none() && trust.contains("example.org"));
        let (elsewhere, trust) = who(&plain, &offer("https://example.org/App.AppImage", "mirror.example", None));
        assert!(elsewhere.unwrap().contains("mirror.example") && trust.contains("mirror.example"));
        // the redirect changed between the card and the download: the last question says it
        let moved = came_from(&offer("https://example.org/App.AppImage", "example.org", None), "evil.example");
        assert!(moved.contains("example.org") && moved.contains("evil.example"), "{moved}");
    }

    #[test]
    fn a_download_is_saved_from_another_disk_too() {
        use std::os::unix::fs::MetadataExt;
        let here = std::env::temp_dir().join(format!("koema-loja-mover-{}", std::process::id()));
        std::fs::create_dir_all(&here).unwrap();
        let from = Path::new("/dev/shm").join(format!("koema-loja-mover-{}", std::process::id()));
        std::fs::write(&from, b"bytes").unwrap();
        assert_ne!(std::fs::metadata("/dev/shm").unwrap().dev(), std::fs::metadata(&here).unwrap().dev(), "the test needs two disks");
        let to = here.join("App.AppImage");
        let mut claimed = std::fs::OpenOptions::new().write(true).create_new(true).open(&to).unwrap();
        move_over(&from, &mut claimed, &to).unwrap();
        assert_eq!(std::fs::read(&to).unwrap(), b"bytes");
        assert!(!from.exists());
        std::fs::remove_dir_all(here).unwrap();
    }
}
