//! The Loja do KoemaOS: the GTK interface over the models in the library. A plain GTK app of a
//! single instance, `org.koema.Loja`.
//!
//! What a test points it at (nothing else is an option of the program): `KOEMA_LOJA_CATALOGO`, the
//! folder of the AppStream catalogue (`/usr/share/swcatalog` without it), `KOEMA_LOJA_PACMAN_CONF`
//! (`/etc/pacman.conf`), `KOEMA_LOJA_MODULOS` (`/usr/lib/modules`, where the kernels are) and
//! `KOEMA_LOJA_APLICATIVOS` (the folder whose `applications/` has the browsers' menu entries; this
//! machine's data folders without it).
//!
//! The command line is what a double click and the Extensão da Loja hand over: `koema-loja:` addresses
//! and `.AppImage` and `.flatpakref` files. They are read as hostile text (`koema_loja::address`) and
//! can only make a card of confirmation appear (`appimages`). Our own programs add three options, which
//! a site can never pass: `--aplicativo <id>` and `--aur <name>` only open a page (`pagina_de_fora`),
//! and `--escrever-indice` writes the Menu Iniciar's index and ends, with no window (`indice`).

mod actions;
mod app_page;
mod appimages;
mod extensao;
mod aur_page;
mod aur_search;
mod aur_source;
mod fila;
mod flatpak_lists;
mod flatpak_page;
mod flatpak_settings;
mod flatpak_ui;
mod icons;
mod indice;
mod loja;
mod memory;
mod opening;
mod package_page;
mod pagina_de_fora;
mod reviews_page;
mod settings;
mod sheet;
mod shots;
mod views;

use std::{cell::RefCell, path::PathBuf, rc::Rc, time::Duration};

use gtk4::{self as gtk, gio, glib, prelude::*};
use koema_loja::queue::{Queue, State};

const TEXT_DOMAIN: &str = "koema-loja";
// shortcut: fixed system locale dir; take it from the install prefix once packaging exists
const LOCALE_DIR: &str = "/usr/share/locale";
const SYSTEM_CATALOG: &str = "/usr/share/swcatalog";

fn main() -> glib::ExitCode {
    // SAFETY: first thing in `main`, before any thread exists.
    unsafe { koema_config::language::init(TEXT_DOMAIN, LOCALE_DIR) };
    // the one option that is no request to a window: it writes the Menu Iniciar's index and ends,
    // before the application exists (a Loja that is open would take it as a second start); after
    // the language is set, since the index says for which languages it was made
    if std::env::args().nth(1).as_deref() == Some("--escrever-indice") && std::env::args().len() == 2 {
        return match indice::write(&koema_shell::loja_index::catalogue_dir(), &koema_shell::loja_index::path()) {
            Ok(_) => glib::ExitCode::SUCCESS,
            Err(why) => {
                eprintln!("koema-loja: --escrever-indice: {why}");
                glib::ExitCode::FAILURE
            }
        };
    }
    let app = gtk::Application::builder()
        .application_id(koema_loja::APP_ID)
        .flags(gio::ApplicationFlags::HANDLES_COMMAND_LINE)
        .build();
    // a second start hands its arguments to the Loja that is open: this runs there
    app.connect_command_line(|app, line| {
        let args: Vec<String> = line.arguments().iter().skip(1).map(|a| a.to_string_lossy().into_owned()).collect();
        // a relative path is relative to who called, also when this is the instance already open
        let args = koema_loja::address::with_folder_of_the_caller(&args, line.cwd().as_deref());
        // only an empty start, or a first one that has no window to answer in, opens a window here
        if args.is_empty() || app.active_window().is_none() {
            app.activate();
        }
        appimages::deliver(&args);
        glib::ExitCode::SUCCESS
    });
    // the Fila belongs to the application: it goes on with the window closed, and a window opened
    // again shows the same one
    let queue = Queue::default();
    keep_alive_while_busy(&app, &queue);
    let queue_of_windows = queue.clone();
    let client: Rc<std::cell::OnceCell<koema_loja::packagekit::Client>> = Rc::default();
    app.connect_activate(move |app| match app.active_window() {
        Some(window) => window.present(),
        None => {
            let env_path = |name: &str, default: &str| std::env::var_os(name).map(PathBuf::from).unwrap_or_else(|| default.into());
            let paths = loja::Paths {
                catalog: env_path("KOEMA_LOJA_CATALOGO", SYSTEM_CATALOG),
                pacman_conf: env_path("KOEMA_LOJA_PACMAN_CONF", "/etc/pacman.conf"),
                modules: env_path("KOEMA_LOJA_MODULOS", "/usr/lib/modules"),
            };
            // the system's services are read from its bus; a machine without one has none. One client for
            // the whole application, as one Fila: it knows which transactions are its own
            let pk = client.get_or_init(|| {
                let bus = gio::bus_get_sync(gio::BusType::System, gio::Cancellable::NONE).ok();
                if let Some(bus) = &bus {
                    bus.set_exit_on_close(false);
                }
                // the account's Controle parental, followed from the first moment: the window shows no
                // app until it has answered (`policy`)
                koema_shell::accounts::parental::start_session(bus.as_ref(), koema_shell::accounts::own_uid());
                koema_loja::packagekit::Client::new(bus)
            });
            loja::Loja::open(app, paths, pk.clone(), queue_of_windows.clone())
        }
    });
    app.run()
}

/// The application stays alive while something is running or waiting, window or not; with no
/// window it says how each ended (or that it needs the person) in a notification, and ends.
fn keep_alive_while_busy(app: &gtk::Application, queue: &Queue) {
    let hold: Rc<RefCell<Option<gio::ApplicationHoldGuard>>> = Rc::default();
    let called: Rc<RefCell<std::collections::HashSet<(u64, String)>>> = Rc::default();
    let notify = {
        let app = app.clone();
        move |task: &koema_loja::queue::Task| {
            if !app.windows().is_empty() {
                return;
            }
            if let Some((title, body)) = fila::notice_of(task) {
                let notification = gio::Notification::new(&title);
                notification.set_body(Some(&body));
                notification.set_priority(gio::NotificationPriority::Normal);
                app.send_notification(Some(&format!("fila-{}", task.id)), &notification);
            }
        }
    };
    let (watched, queue_watched) = (app.clone(), queue.clone());
    let (hold_watched, notify_watched) = (hold.clone(), notify.clone());
    queue.watch(move || {
        // a task that waits for the person, with nobody looking: said once
        for task in queue_watched.tasks() {
            let state = task.state();
            let key = (task.id, format!("{:?}", std::mem::discriminant(&state)));
            if matches!(state, State::Asking(_) | State::WaitingForUpdates(_)) && called.borrow_mut().insert(key) {
                notify_watched(&task);
            }
        }
        if queue_watched.active() > 0 && hold_watched.borrow().is_none() {
            *hold_watched.borrow_mut() = Some(watched.hold());
        }
    });
    let (queue_ended, hold_ended) = (queue.clone(), hold);
    queue.on_end(move |task| {
        notify(task);
        if queue_ended.active() == 0 {
            // the notification leaves before the application does
            let (queue, hold) = (queue_ended.clone(), hold_ended.clone());
            glib::timeout_add_local_once(Duration::from_secs(1), move || {
                if queue.active() == 0 {
                    hold.borrow_mut().take();
                }
            });
        }
    });
}
