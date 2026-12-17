//! The Atualizações page beyond the system: one section for each Fonte of the Loja that is on
//! (`store.toml`: Flatpak, and the AppImages when the Painel updates them), "Atualizar tudo" over
//! the three, and the one quiet line for what has nothing to show. The model is
//! [`koema_painel::atualizacoes`]; the system's section is `atualizacoes_view.rs`, as it was.
//!
//! Looking for updates is done when the page is shown and when the person asks ("Procurar agora"),
//! off the main loop, and leaving the page cancels it. Nothing is updated without a click. What
//! the libraries say is shown in their own words.

use std::{cell::{Cell, RefCell}, path::{Path, PathBuf}, rc::Rc, sync::mpsc};

use gettextrs::gettext;
use gtk4::{self as gtk, gio, glib, prelude::*};
use koema_config::store::Store;
use koema_painel::atualizacoes::{Fonte, Look, Sequence, quiet_text};

use crate::{
    atualizacoes_appimage::AppImages,
    atualizacoes_aur::Aurs,
    atualizacoes_flatpak::Flatpaks,
    atualizacoes_view::View as System,
    layout::{self, Group},
    network_view::{note, wrapped},
    service::ServiceLine,
};

/// Runs `job` off the main loop. What it sends is handled by `each` on the main loop as it comes,
/// and `done` gets what it returns (`None`: the worker died). Neither blocks the loop and nothing
/// polls: the loop waits for the worker's words in another worker.
pub(crate) fn work<E: Send + 'static, R: Send + 'static>(
    job: impl FnOnce(mpsc::Sender<E>) -> R + Send + 'static,
    each: impl Fn(E) + 'static,
    done: impl FnOnce(Option<R>) + 'static,
) {
    let (tx, mut rx) = mpsc::channel();
    let result = gio::spawn_blocking(move || job(tx));
    glib::spawn_future_local(async move {
        loop {
            let waited = gio::spawn_blocking(move || (rx.recv().ok(), rx)).await;
            let Ok((Some(event), back)) = waited else { break };
            each(event);
            rx = back;
        }
        done(result.await.ok());
    });
}

/// The pieces both sections are made of: the card with its first line (what is going on and the
/// button), the progress, and a line for each thing.
pub(crate) struct Block {
    pub root: gtk::Box,
    group: Group,
    head: ServiceLine,
    pub button: gtk::Button,
    note: gtk::Label,
    progress: ServiceLine,
    bar: gtk::ProgressBar,
    lines: RefCell<Vec<gtk::Box>>,
}

impl Block {
    pub fn new(title: &str, icon: &str, button: &str, bar_label: &str) -> Self {
        let (root, group) = layout::section(title);
        let head = ServiceLine::new(icon, "", "");
        let button = gtk::Button::with_label(button);
        button.add_css_class("suggested-action");
        button.set_valign(gtk::Align::Center);
        head.line.end.append(&button);
        let note = wrapped();
        head.line.text.append(&note);
        group.append(head.root());
        let progress = ServiceLine::new("emblem-system-symbolic", &gettext("Andamento"), "");
        let bar = gtk::ProgressBar::new();
        bar.set_hexpand(true);
        bar.update_property(&[gtk::accessible::Property::Label(bar_label)]);
        progress.line.strip.append(&bar);
        progress.line.strip.set_visible(true);
        bar.set_margin_start(36);
        group.append(progress.root());
        progress.root().set_visible(false);
        Self { root, group, head, button, note, progress, bar, lines: RefCell::default() }
    }

    /// What the section says of itself, and under it (the way the system's first line does) how
    /// the last update went.
    pub fn head(&self, text: &str, result: Option<Result<String, String>>) {
        self.head.line.name.set_label(text);
        // a first line with no title, no button and no note is an icon over nothing: it is not there
        self.head.root().set_visible(!text.is_empty() || result.is_some() || self.button.is_visible());
        note(&self.note, result.as_ref().map(|r| r.as_ref().unwrap_or_else(|e| e).as_str()));
        if matches!(result, Some(Err(_))) {
            self.note.add_css_class("error");
        } else {
            self.note.remove_css_class("error");
        }
    }

    /// "Baixando", and how far (`None` when it is not known): or nothing, when nothing runs.
    pub fn progress(&self, now: Option<(&str, Option<f64>)>) {
        self.progress.root().set_visible(now.is_some());
        if let Some((text, fraction)) = now {
            self.progress.describe(text);
            match fraction {
                Some(fraction) => self.bar.set_fraction(fraction.clamp(0.0, 1.0)),
                None => self.bar.pulse(),
            }
        }
    }

    /// The lines under the first, in place of the ones there were.
    pub fn rows(&self, rows: Vec<gtk::Box>) {
        for line in self.lines.borrow_mut().drain(..) {
            self.group.remove(&line);
        }
        for line in &rows {
            self.group.append(line);
        }
        *self.lines.borrow_mut() = rows;
    }
}

/// A line of a card with only a sentence, for what the page says and does not offer to do.
pub(crate) fn said(text: &str) -> gtk::Box {
    let line = layout::line(None, "", text);
    line.name.set_visible(false);
    line.root.add_css_class(layout::ITEM);
    line.root
}

pub struct Fontes {
    system: Rc<System>,
    dir: PathBuf,
    flatpak: Rc<Flatpaks>,
    appimage: Rc<AppImages>,
    /// The AUR's section: its own, outside "Atualizar tudo" and the quiet line (decision P6).
    aur: Rc<Aurs>,
    /// "Atualizar tudo" and what it said at the end.
    all: gtk::Box,
    all_line: ServiceLine,
    all_button: gtk::Button,
    all_note: gtk::Label,
    /// The Fontes with nothing to show but that they are up to date, in a line.
    quiet: gtk::Label,
    run: RefCell<Sequence>,
    /// The app of Flatpak whose new permissions the person accepted: only this one goes.
    only: RefCell<Option<String>>,
    /// Which Fontes of the Loja are on: Flatpak, and the AppImages that the Painel updates.
    on: Cell<(bool, bool)>,
    /// The AUR is switched on and this account may use it.
    aur_on: Cell<bool>,
    /// The Controle parental of the user of this window, followed on its own: the AUR is not asked
    /// before the service has answered once (until then the account may be a limited one).
    parental: RefCell<Option<koema_shell::accounts::parental::Source>>,
    mapped: Cell<bool>,
    monitors: RefCell<Vec<gio::FileMonitor>>,
}

/// Puts what the Fontes add on `column`, around the system's section (which is as it was).
pub fn attach(column: &gtk::Box, system: &Rc<System>, dir: &Path, system_bus: Option<&gio::DBusConnection>) {
    let (all, group) = layout::section(&gettext("Tudo de uma vez"));
    let all_line = ServiceLine::new("software-update-available-symbolic", &gettext("Atualizar tudo"), "");
    let all_button = gtk::Button::with_label(&gettext("Atualizar tudo"));
    all_button.add_css_class("suggested-action");
    all_button.set_valign(gtk::Align::Center);
    all_line.line.end.append(&all_button);
    let all_note = wrapped();
    all_line.line.text.append(&all_note);
    group.append(all_line.root());
    all.set_visible(false);
    let quiet = gtk::Label::builder().xalign(0.0).wrap(true).visible(false).build();
    quiet.add_css_class("card-description");
    let fontes = Rc::new_cyclic(|weak: &std::rc::Weak<Fontes>| {
        let changed = |weak: &std::rc::Weak<Fontes>| {
            let weak = weak.clone();
            move || {
                if let Some(fontes) = weak.upgrade() {
                    fontes.show();
                }
            }
        };
        Fontes {
            system: system.clone(),
            dir: dir.to_owned(),
            flatpak: Flatpaks::new(Box::new(changed(weak))),
            appimage: AppImages::new(Box::new(changed(weak))),
            aur: Aurs::new(),
            all,
            all_line,
            all_button,
            all_note,
            quiet,
            run: RefCell::default(),
            only: RefCell::default(),
            on: Cell::default(),
            aur_on: Cell::default(),
            parental: RefCell::default(),
            mapped: Cell::default(),
            monitors: RefCell::default(),
        }
    });
    // under the page's title, over the system's section; the quiet line right under that
    column.insert_child_after(&fontes.all, column.first_child().as_ref());
    column.insert_child_after(&fontes.quiet, system.section().as_ref());
    column.append(&fontes.flatpak.root());
    column.append(&fontes.appimage.root());
    column.append(&fontes.aur.root());
    fontes.connect(column);
    let weak = Rc::downgrade(&fontes);
    let own = koema_shell::accounts::parental::Source::start(system_bus, koema_shell::accounts::own_uid(), move |_| {
        if let Some(fontes) = weak.upgrade() {
            fontes.read_config();
        }
    });
    *fontes.parental.borrow_mut() = Some(own);
    fontes.read_config();
    fontes.watch();
    // the system's own changes and its "Procurar agora" go through here too
    let weak = Rc::downgrade(&fontes);
    system.on_change(Box::new(move || {
        if let Some(fontes) = weak.upgrade() {
            fontes.system_changed();
        }
    }));
    let weak = Rc::downgrade(&fontes);
    system.on_search(Box::new(move || {
        if let Some(fontes) = weak.upgrade() {
            fontes.check();
        }
    }));
    // the page lives as long as the window: its handlers hold it weakly
    column.connect_destroy(move |_| {
        let _ = &fontes;
    });
}

impl Fontes {
    fn connect(self: &Rc<Self>, column: &gtk::Box) {
        let weak = Rc::downgrade(self);
        column.connect_map({
            let weak = weak.clone();
            move |_| {
                if let Some(fontes) = weak.upgrade() {
                    fontes.mapped.set(true);
                    fontes.check();
                }
            }
        });
        // leaving the page cancels the looking
        column.connect_unmap({
            let weak = weak.clone();
            move |_| {
                if let Some(fontes) = weak.upgrade() {
                    fontes.mapped.set(false);
                    fontes.flatpak.cancel_look();
                    fontes.appimage.cancel_look();
                    fontes.aur.cancel_look();
                }
            }
        });
        column.connect_destroy({
            let weak = weak.clone();
            move |_| {
                if let Some(fontes) = weak.upgrade() {
                    fontes.run.borrow_mut().cancel();
                    fontes.flatpak.cancel_all();
                    fontes.appimage.cancel_all();
                    fontes.aur.cancel_look();
                }
            }
        });
        self.all_button.connect_clicked({
            let weak = weak.clone();
            move |_| {
                if let Some(fontes) = weak.upgrade() {
                    fontes.start(fontes.with_updates(), None);
                }
            }
        });
        self.flatpak.connect(Box::new({
            let weak = weak.clone();
            move |only| {
                if let Some(fontes) = weak.upgrade() {
                    fontes.start(vec![Fonte::Flatpak], only);
                }
            }
        }));
        self.appimage.connect(Box::new(move || {
            if let Some(fontes) = weak.upgrade() {
                fontes.start(vec![Fonte::AppImage], None);
            }
        }));
    }

    /// What `store.toml` says now, and the sections that follow it.
    fn read_config(self: &Rc<Self>) {
        let store = koema_config::load(&self.dir, &Store::default()).config;
        // AppImage and the AUR: switched on, and allowed (an account that a Controle parental limits
        // has neither, and those it had do not open)
        let allowed = self.parental.borrow().as_ref().is_some_and(|own| own.ready() && own.control().allows_outside_sources());
        let on = (store.flatpak, store.appimage && store.appimages_update_in_painel && allowed);
        let before = self.on.replace(on);
        let aur_on = store.aur && allowed;
        let aur_before = self.aur_on.replace(aur_on);
        self.aur.set_on(aur_on);
        self.system.set_others(on.0 || on.1);
        self.flatpak.set_on(on.0);
        self.appimage.set_on(on.1);
        self.all_line.describe(&all_text(on));
        if (on != before || aur_on != aur_before) && self.mapped.get() {
            self.check();
        }
        self.show();
    }

    /// Reads `store.toml` again when it is saved, as the Painel does with its other files.
    fn watch(self: &Rc<Self>) {
        let monitors = koema_config::watched(self.dir.join(Store::FILE_NAME))
            .into_iter()
            .filter_map(|file| {
                let monitor = gio::File::for_path(file)
                    .monitor(gio::FileMonitorFlags::NONE, None::<&gio::Cancellable>)
                    .ok()?;
                let weak = Rc::downgrade(self);
                let pending = Rc::new(Cell::new(false));
                monitor.connect_changed(move |_, _, _, _| {
                    if pending.replace(true) {
                        return;
                    }
                    let (weak, pending) = (weak.clone(), pending.clone());
                    glib::timeout_add_local_once(koema_config::SAVE_SETTLE, move || {
                        pending.set(false);
                        if let Some(fontes) = weak.upgrade() {
                            fontes.read_config();
                        }
                    });
                });
                Some(monitor)
            })
            .collect();
        *self.monitors.borrow_mut() = monitors;
    }

    /// Looks for the updates of the Fontes that are on (the system's own search is its model's).
    fn check(self: &Rc<Self>) {
        let (flatpak, appimage) = self.on.get();
        if flatpak {
            self.flatpak.check();
        }
        if appimage {
            self.appimage.check();
        }
        if self.aur_on.get() {
            self.aur.check();
        }
    }

    /// The Fontes that have something to update now.
    fn with_updates(&self) -> Vec<Fonte> {
        let (flatpak, appimage) = self.on.get();
        let mut fontes = Vec::new();
        if self.system.can_update() {
            fontes.push(Fonte::Sistema);
        }
        if flatpak && self.flatpak.ready() {
            fontes.push(Fonte::Flatpak);
        }
        if appimage && self.appimage.has_updates() {
            fontes.push(Fonte::AppImage);
        }
        fontes
    }

    fn busy(&self) -> bool {
        self.run.borrow().is_running() || self.system.running() || self.flatpak.busy() || self.appimage.busy()
    }

    /// A run over `fontes`, one at a time, the system first; of Flatpak, `only` one app if it says one.
    fn start(self: &Rc<Self>, fontes: Vec<Fonte>, only: Option<String>) {
        if self.busy() {
            return;
        }
        note(&self.all_note, None);
        *self.only.borrow_mut() = only;
        *self.run.borrow_mut() = Sequence::new(fontes);
        self.advance();
    }

    fn advance(self: &Rc<Self>) {
        loop {
            let next = self.run.borrow_mut().next();
            match next {
                None => break,
                Some(Fonte::Sistema) => {
                    if self.system.begin_update() {
                        break;
                    }
                    let why = gettext("o serviço de atualizações não começou o trabalho");
                    self.run.borrow_mut().finish(Fonte::Sistema, Err(why));
                }
                Some(Fonte::Flatpak) => {
                    let weak = Rc::downgrade(self);
                    let only = self.only.borrow_mut().take();
                    self.flatpak.update(only, Box::new(move |result| {
                        if let Some(fontes) = weak.upgrade() {
                            fontes.finished(Fonte::Flatpak, result);
                        }
                    }));
                    break;
                }
                Some(Fonte::AppImage) => {
                    let weak = Rc::downgrade(self);
                    self.appimage.update(Box::new(move |result| {
                        if let Some(fontes) = weak.upgrade() {
                            fontes.finished(Fonte::AppImage, result);
                        }
                    }));
                    break;
                }
            }
        }
        self.after_step();
    }

    fn finished(self: &Rc<Self>, fonte: Fonte, result: Result<(), String>) {
        self.run.borrow_mut().finish(fonte, result);
        self.advance();
    }

    /// The system's update ended: its turn is over, well or not.
    fn system_changed(self: &Rc<Self>) {
        let turn = (self.run.borrow().steps().iter()).any(|(f, step)| *f == Fonte::Sistema && *step == koema_painel::atualizacoes::Step::Running);
        if turn && !self.system.running() {
            if let Some(result) = self.system.result() {
                self.finished(Fonte::Sistema, result);
                return;
            }
        }
        self.show();
    }

    /// When a run over several Fontes ends, what went and what did not.
    fn after_step(&self) {
        let run = self.run.borrow();
        if run.is_over() && run.steps().len() > 1 {
            note(&self.all_note, Some(&run.summary().join("\n")));
        }
        drop(run);
        self.show();
    }

    fn show(&self) {
        let (flatpak, appimage) = self.on.get();
        let busy = self.busy();
        self.flatpak.show(busy);
        self.appimage.show(busy);
        // "Atualizar tudo" is for when there are two things to update, or a run is being told
        let many = self.with_updates().len() > 1;
        let said = self.all_note.is_visible();
        let all_running = self.run.borrow().is_running() && self.run.borrow().steps().len() > 1;
        self.all.set_visible((flatpak || appimage) && (many || said || all_running));
        self.all_button.set_sensitive(!busy && many);
        // what has nothing to show is one line
        let looks: Vec<(Fonte, Look)> = [(flatpak, Fonte::Flatpak, self.flatpak.look()), (appimage, Fonte::AppImage, self.appimage.look())]
            .into_iter()
            .filter(|(on, _, _)| *on)
            .map(|(_, fonte, look)| (fonte, look))
            .collect();
        note(&self.quiet, Some(&quiet_text(&looks)));
    }
}

/// What "Atualizar tudo" does, by the Fontes that are on.
fn all_text(on: (bool, bool)) -> String {
    let which = match on {
        (true, true) => gettext("o sistema, o Flatpak e os AppImages"),
        (true, false) => gettext("o sistema e o Flatpak"),
        (false, true) => gettext("o sistema e os AppImages"),
        (false, false) => String::new(),
    };
    gettext("Atualiza {}, um depois do outro, e diz no fim o que deu certo e o que não. Nada se atualiza sem o seu clique.")
        .replacen("{}", &which, 1)
}
