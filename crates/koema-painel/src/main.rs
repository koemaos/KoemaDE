//! Painel de Configurações: the KoemaOS settings app, a plain GTK app of a single instance. Its
//! models are in the library (`lib.rs`); this is the GTK interface over them.

mod animations_view;
mod aplicativos_view;
mod atualizacoes_appimage;
mod atualizacoes_aur;
mod atualizacoes_doors;
mod atualizacoes_flatpak;
mod atualizacoes_fontes;
mod atualizacoes_view;
mod bluetooth_view;
mod contas_view;
mod datahora_view;
mod energia_view;
mod escolher_tela_view;
mod idioma_view;
mod impressoras_view;
mod monitors_view;
mod network_view;
mod opening;
mod service;
mod sobre_view;
mod som_view;
mod tiling_state_view;
mod parental_view;
mod usuarios_view;
mod view;

use std::{cell::RefCell, path::PathBuf, rc::Rc};

use gettextrs::gettext;
use gtk4::{self as gtk, gio, glib, prelude::*};
// the pages name it `crate::layout`; it is in the library for the Loja to draw with it too
use koema_painel::layout;

const TEXT_DOMAIN: &str = "koema-painel";
// shortcut: fixed system locale dir; take it from the install prefix once packaging exists
const LOCALE_DIR: &str = "/usr/share/locale";

fn main() -> glib::ExitCode {
    // GTK calls setlocale itself during init; the domain only has to be bound before any text.
    // SAFETY: first thing in `main`, before any thread exists.
    unsafe { koema_config::language::init(TEXT_DOMAIN, LOCALE_DIR) };

    // the screen chooser of xdg-desktop-portal-wlr: before the single instance, which would hand
    // it to an open Painel and end with nothing printed
    if std::env::args().nth(1).as_deref() == Some("--escolher-tela") {
        return escolher_tela_view::run();
    }
    // a second start brings the window there is: two would fight over the same files
    let app = gtk::Application::builder()
        .application_id(koema_painel::APP_ID)
        // `--pagina`, which the first instance reads whoever was asked
        .flags(gio::ApplicationFlags::HANDLES_COMMAND_LINE)
        .build();
    app.add_main_option(
        "pagina",
        glib::Char::from(b'p'),
        glib::OptionFlags::NONE,
        glib::OptionArg::String,
        &gettext("A página em que abrir, como atualizacoes, nem que o Painel já esteja aberto"),
        Some(&gettext("PÁGINA")),
    );
    app.add_main_option(
        "config-dir",
        glib::Char::from(b'c'),
        glib::OptionFlags::NONE,
        glib::OptionArg::Filename,
        &gettext("A pasta de configuração a usar no lugar de ~/.config/koema, para desenvolvimento e testes"),
        Some(&gettext("PASTA")),
    );
    let dir = Rc::new(RefCell::new(koema_config::dir()));
    app.connect_handle_local_options(glib::clone!(
        #[strong]
        dir,
        move |app, options| {
            if let Ok(Some(chosen)) = options.lookup::<PathBuf>("config-dir") {
                *dir.borrow_mut() = std::path::absolute(&chosen).unwrap_or(chosen);
                // its own instance per folder: never handed to a Painel open on the real
                // configuration, but a second start on the same folder is handed to the first
                let mut hasher = std::hash::DefaultHasher::new();
                std::hash::Hash::hash(&*dir.borrow(), &mut hasher);
                app.set_application_id(Some(&format!(
                    "{}.d{:x}",
                    koema_painel::APP_ID,
                    std::hash::Hasher::finish(&hasher)
                )));
            }
            std::ops::ControlFlow::Continue(())
        }
    ));
    app.connect_command_line(|app, line| {
        app.activate();
        if let Ok(Some(page)) = line.options_dict().lookup::<String>("pagina") {
            app.activate_action("show-page", Some(&page.to_variant()));
        }
        glib::ExitCode::SUCCESS
    });
    app.connect_activate(move |app| match app.active_window() {
        Some(window) => window.present(),
        None => {
            // the system's services (NetworkManager) are read from its bus; a machine without
            // one has none
            let system_bus = gio::bus_get_sync(gio::BusType::System, gio::Cancellable::NONE).ok();
            if let Some(bus) = &system_bus {
                // GLib would end the Painel when this bus closes, as when its daemon is restarted
                // shortcut: its services then stay absent until the Painel is opened again
                bus.set_exit_on_close(false);
            }
            view::Painel::open(app, dir.borrow().clone(), system_bus)
        }
    });
    app.run()
}
