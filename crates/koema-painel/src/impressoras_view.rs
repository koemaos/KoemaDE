//! The Impressoras page over CUPS, as [`koema_shell::printers`] speaks to it: a line for each
//! printer (its state in words, make it the default, print a test page, remove it when it was
//! added by hand) with the jobs of its queue under it (each can be cancelled), and a line to add a
//! printer by its address. Without CUPS the page says so instead of an empty list. The calls block
//! on the socket, so they run off the main loop; the page asks when it is shown and every few
//! seconds while it is, since another program's jobs come and go.
//!
//! Adding and removing are CUPS' administration: CUPS lets a user of `wheel` do it on its socket;
//! for anyone else it refuses and the page asks `cups-pk-helper`, which has the session's polkit
//! authentication agent ask an administrator's password ([`View::admin`]). A queue `cups-browsed` keeps has no
//! Remover: it would be made again.

use std::{
    cell::{Cell, RefCell},
    path::PathBuf,
    rc::Rc,
};

use gettextrs::gettext;
use gtk4::{self as gtk, glib, prelude::*};
use koema_shell::printers::{Admin, Client, Error, Snapshot, TEST_PAGE};

use crate::{
    layout::{self, Group},
    network_view::{labelled, note, wrapped},
    service::{self, ServiceLine},
};

/// Seconds between two readings while the page is shown.
const REFRESH: u32 = 5;

struct View {
    socket: PathBuf,
    /// The system bus: where `cups-pk-helper` is, for what CUPS refuses. None without one.
    system_bus: Option<gtk::gio::DBusConnection>,
    /// None without a home folder.
    lpoptions: Option<PathBuf>,
    /// The section of the printers and its card: the line that says why there is no list (CUPS is
    /// not there, or has no printer), then a line for each printer and under it one for each job
    /// of its queue.
    printers: (gtk::Box, Group),
    status: ServiceLine,
    lines: RefCell<Vec<gtk::Box>>,
    /// The line that adds a printer, with its entry and its button.
    add_line: ServiceLine,
    address: gtk::Entry,
    add: gtk::Button,
    /// What the last action did, or why it did not.
    result: gtk::Label,
    /// What the page was last built from: the same again leaves it alone, so a click is not lost to
    /// a rebuild.
    last: RefCell<Option<Result<Snapshot, Error>>>,
    /// The reading asked last and how many are out: see [`View::refresh`].
    generation: Cell<u64>,
    in_flight: Cell<u32>,
    /// An add or remove is out (maybe at a password prompt): no second one is started meanwhile.
    asking: Cell<bool>,
}

/// Puts the sections on `column`.
pub fn attach(column: &gtk::Box, system_bus: Option<&gtk::gio::DBusConnection>) {
    let view = Rc::new(View {
        socket: koema_painel::impressoras::socket(),
        system_bus: system_bus.cloned(),
        lpoptions: koema_painel::impressoras::lpoptions(),
        printers: layout::section(&gettext("Suas impressoras")),
        status: ServiceLine::new("printer-symbolic", &gettext("Impressoras"), ""),
        lines: RefCell::default(),
        add_line: ServiceLine::new(
            "list-add-symbolic",
            &gettext("Adicionar impressora"),
            &gettext("Pelo endereço ipp://… ou pelo nome ou IP da impressora."),
        ),
        address: gtk::Entry::builder()
            .placeholder_text("ipp://192.168.0.20/ipp/print")
            .hexpand(true)
            .build(),
        add: gtk::Button::with_label(&gettext("Adicionar")),
        result: wrapped(),
        last: RefCell::default(),
        generation: Cell::new(0),
        in_flight: Cell::new(0),
        asking: Cell::new(false),
    });
    view.build(column);
    let weak = Rc::downgrade(&view);
    column.connect_map(move |_| {
        if let Some(view) = weak.upgrade() {
            view.refresh(false);
        }
    });
    let (weak, shown) = (Rc::downgrade(&view), column.downgrade());
    glib::timeout_add_seconds_local(REFRESH, move || match (weak.upgrade(), shown.upgrade()) {
        (Some(view), Some(column)) => {
            if column.is_mapped() {
                view.refresh(true);
            }
            glib::ControlFlow::Continue
        }
        _ => glib::ControlFlow::Break,
    });
    // the page lives as long as the window: its handlers hold it weakly
    column.connect_destroy(move |_| {
        let _ = &view;
    });
}

impl View {
    fn build(self: &Rc<Self>, column: &gtk::Box) {
        self.printers.1.append(self.status.root());
        column.append(&self.printers.0);

        let (add, group) = layout::section(&gettext("Adicionar uma impressora"));
        self.address
            .update_property(&[gtk::accessible::Property::Label(&gettext(
                "Endereço da impressora",
            ))]);
        self.address.connect_activate(glib::clone!(
            #[weak(rename_to = view)]
            self,
            move |_| view.add_printer()
        ));
        self.add.connect_clicked(glib::clone!(
            #[weak(rename_to = view)]
            self,
            move |_| view.add_printer()
        ));
        let fields = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        fields.append(&self.address);
        fields.append(&self.add);
        let under = labelled(&gettext("Endereço"), &fields);
        // under the name, not under the icon
        under.set_margin_start(36);
        self.add_line.line.strip.append(&under);
        self.add_line.line.strip.set_visible(true);
        self.add_line.line.text.append(&self.result);
        group.append(self.add_line.root());
        column.append(&add);
    }

    /// Runs `work` off the main loop, then `then` on it with what it returned.
    fn run<T: Send + 'static>(
        self: &Rc<Self>,
        work: impl FnOnce(Client) -> Result<T, Error> + Send + 'static,
        then: impl FnOnce(&Rc<Self>, Result<T, Error>) + 'static,
    ) {
        let client = Client::new(&self.socket, koema_shell::printers::user_name());
        let view = self.clone();
        glib::spawn_future_local(async move {
            // a worker that died is told to the page, not left as a page that never updates
            let done = gtk::gio::spawn_blocking(move || work(client))
                .await
                .unwrap_or_else(|_| Err(Error::Broken(gettext("o leitor das impressoras parou"))));
            then(&view, done);
        });
    }

    /// Reads CUPS again and shows it. `poll`: the timer's, skipped while another reading is still
    /// out (CUPS stalled). A reading that lands after a newer one was asked is dropped, so a printer
    /// removed meanwhile does not come back.
    fn refresh(self: &Rc<Self>, poll: bool) {
        if poll && self.in_flight.get() > 0 {
            return;
        }
        let mine = self.generation.get() + 1;
        self.generation.set(mine);
        self.in_flight.set(self.in_flight.get() + 1);
        let lpoptions = self.lpoptions.clone().unwrap_or_default();
        self.run(
            move |client| client.snapshot(&lpoptions),
            move |view, snapshot| {
                view.in_flight.set(view.in_flight.get() - 1);
                if view.generation.get() == mine {
                    view.show(snapshot);
                }
            },
        );
    }

    /// What an action did: its failure in words, or `done`; then the page is read again.
    fn after<T: Send + 'static>(
        self: &Rc<Self>,
        work: impl FnOnce(Client) -> Result<T, Error> + Send + 'static,
        done: impl FnOnce(T) -> String + 'static,
    ) {
        self.run(work, |view, outcome| {
            match outcome {
                Ok(value) => note(&view.result, Some(&done(value))),
                Err(error) => note(&view.result, Some(&error.text())),
            }
            view.refresh(false);
        });
    }

    fn add_printer(self: &Rc<Self>) {
        let address = self.address.text().to_string();
        if address.trim().is_empty() {
            return;
        }
        // the box is cleared when it worked: a refusal keeps what was typed
        let entry = self.address.clone();
        self.admin(
            move |client| client.plan_add(&address),
            move |action| {
                entry.set_text("");
                format!("{} {}", gettext("Impressora adicionada:"), action.name())
            },
        );
    }

    /// A change CUPS keeps for its administrators: asked of CUPS first, which lets a user of the
    /// `wheel` group do it; when it refuses, `cups-pk-helper` asks an administrator's password at the
    /// session's polkit agent. `done` says what it did, once it did.
    fn admin(
        self: &Rc<Self>,
        plan: impl FnOnce(&Client) -> Result<Admin, Error> + Send + 'static,
        done: impl FnOnce(&Admin) -> String + 'static,
    ) {
        if self.asking.replace(true) {
            return;
        }
        self.add.set_sensitive(false);
        self.run(
            move |client| {
                let action = plan(&client)?;
                match action.ipp(&client) {
                    Err(Error::NotAuthorized) => Ok((action, false)),
                    other => other.map(|()| (action, true)),
                }
            },
            move |view, outcome| {
                let view = view.clone();
                match outcome {
                    Ok((action, true)) => view.reported(Ok(()), done(&action)),
                    Ok((action, false)) => match view.system_bus.clone() {
                        Some(bus) => {
                            glib::spawn_future_local(async move {
                                let result = action.through_helper(&bus).await;
                                let text = if result.is_ok() {
                                    done(&action)
                                } else {
                                    String::new()
                                };
                                view.reported(result, text);
                            });
                        }
                        None => view.reported(Err(Error::NotAuthorized), String::new()),
                    },
                    Err(error) => view.reported(Err(error), String::new()),
                }
            },
        );
    }

    /// Says how an action ended and reads CUPS again.
    fn reported(self: &Rc<Self>, result: Result<(), Error>, done: String) {
        self.asking.set(false);
        self.add.set_sensitive(true);
        match result {
            Ok(()) => note(&self.result, Some(&done)),
            Err(error) => note(&self.result, Some(&error.text())),
        }
        self.refresh(false);
    }

    fn make_default(self: &Rc<Self>, name: &str) {
        let Some(file) = &self.lpoptions else {
            note(
                &self.result,
                Some(&gettext("Não foi possível achar a pasta pessoal.")),
            );
            return;
        };
        match koema_shell::printers::set_user_default(file, name) {
            Ok(()) => note(
                &self.result,
                Some(&format!("{} {name}", gettext("Impressora padrão:"))),
            ),
            Err(error) => note(
                &self.result,
                Some(&format!(
                    "{} {error}",
                    gettext("Não foi possível guardar a escolha:")
                )),
            ),
        }
        self.refresh(false);
    }

    fn show(self: &Rc<Self>, snapshot: Result<Snapshot, Error>) {
        if self.last.borrow().as_ref() == Some(&snapshot) {
            return;
        }
        *self.last.borrow_mut() = Some(snapshot.clone());
        for line in self.lines.borrow_mut().drain(..) {
            self.printers.1.remove(&line);
        }
        let snapshot = match snapshot {
            Ok(snapshot) => snapshot,
            Err(error) => {
                // CUPS is not there: the lines say so, and nothing can be added
                let absent = matches!(error, Error::Absent);
                self.status.root().set_visible(true);
                self.status.unavailable(Some(&error.text()));
                self.add_line.unavailable(absent.then(|| error.text()).as_deref());
                self.add.set_sensitive(!absent && !self.asking.get());
                return;
            }
        };
        self.add_line.unavailable(None);
        self.add.set_sensitive(!self.asking.get());
        self.status.unavailable(None);
        self.status.describe(&gettext(
            "Nenhuma impressora encontrada. Adicione uma pelo endereço.",
        ));
        self.status.root().set_visible(snapshot.printers.is_empty());
        for printer in &snapshot.printers {
            let is_default = snapshot.default.as_deref() == Some(printer.name.as_str());
            let title = if is_default {
                format!("{} ({})", printer.info, gettext("padrão"))
            } else {
                printer.info.clone()
            };
            let line = service::item(Some("printer-symbolic"), &title, &printer.status_text());
            let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 8);
            // under the name, not under the icon
            buttons.set_margin_start(36);
            let button = |label: &str, accessible: String| {
                let button = gtk::Button::with_label(label);
                button.update_property(&[gtk::accessible::Property::Description(&accessible)]);
                buttons.append(&button);
                button
            };
            let name = printer.name.clone();
            let make = button(
                &gettext("Tornar padrão"),
                format!("{}: {name}", gettext("Tornar padrão")),
            );
            make.set_sensitive(!is_default);
            make.connect_clicked(glib::clone!(
                #[weak(rename_to = view)]
                self,
                #[strong]
                name,
                move |_| view.make_default(&name)
            ));
            let test = button(
                &gettext("Página de teste"),
                format!("{}: {name}", gettext("Página de teste")),
            );
            test.connect_clicked(glib::clone!(
                #[weak(rename_to = view)]
                self,
                #[strong]
                name,
                move |_| {
                    let name = name.clone();
                    view.after(
                        move |client| client.test_page(&name, std::path::Path::new(TEST_PAGE)),
                        |id| format!("{} {id}", gettext("Página de teste enviada, trabalho")),
                    )
                }
            ));
            if printer.removable() {
                let remove = button(&gettext("Remover"), format!("{}: {name}", gettext("Remover")));
                remove.connect_clicked(glib::clone!(
                    #[weak(rename_to = view)]
                    self,
                    #[strong]
                    name,
                    move |_| {
                        let name = name.clone();
                        view.admin(
                            move |_| Ok(Admin::Remove { name }),
                            |action| format!("{} {}", gettext("Impressora removida:"), action.name()),
                        )
                    }
                ));
            }
            line.strip.append(&buttons);
            line.strip.set_visible(true);
            self.printers.1.append(&line.root);
            self.lines.borrow_mut().push(line.root);
            for (_, jobs) in snapshot.jobs.iter().filter(|(on, _)| *on == printer.name) {
                for job in jobs {
                    let state = format!("{} ({})", job.state.text(), job.user);
                    let line = service::item(Some("x-office-document-symbolic"), &job.name, &state);
                    line.name.set_ellipsize(gtk::pango::EllipsizeMode::End);
                    // a job is under its printer
                    if let Some(icon) = &line.icon {
                        icon.set_margin_start(36);
                    }
                    let cancel = gtk::Button::with_label(&gettext("Cancelar"));
                    cancel.set_valign(gtk::Align::Center);
                    let accessible = format!("{}: {} ({})", gettext("Cancelar"), job.name, job.id);
                    cancel.update_property(&[gtk::accessible::Property::Description(&accessible)]);
                    let (printer, id) = (printer.name.clone(), job.id);
                    cancel.connect_clicked(glib::clone!(
                        #[weak(rename_to = view)]
                        self,
                        move |_| {
                            let printer = printer.clone();
                            view.after(
                                move |client| client.cancel(&printer, id),
                                |_| gettext("Trabalho cancelado."),
                            )
                        }
                    ));
                    line.end.append(&cancel);
                    self.printers.1.append(&line.root);
                    self.lines.borrow_mut().push(line.root);
                }
            }
        }
    }
}
