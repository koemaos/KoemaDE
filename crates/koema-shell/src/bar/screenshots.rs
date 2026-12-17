//! The aviso of a screenshot: Koema Comp takes it, saves it and puts it on the
//! clipboard, then tells the Shell where the file is. The Shell posts one Notificação of its
//! own, "Captura salva", as any app does, with `Notify` on the session bus, so the server's
//! rules hold for it (the Não perturbe sends it to the Histórico) and it is the server that is
//! asked; the click on it comes back as `ActionInvoked` and opens the picture in the program the
//! system has for PNG pictures. A later screenshot takes the place of the aviso of the one
//! before.

use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    rc::Rc,
};

use gettextrs::gettext;
use gtk4::{gio, glib, prelude::*};
use koema_shell::notifications::dbus::{NAME, PATH};

use crate::koema_comp::KoemaComp;

/// How long `Notify` is waited for.
const TIMEOUT_MS: i32 = 2000;
const ICON: &str = "camera-photo-symbolic";

#[derive(Default)]
struct Shown {
    /// The id the server gave the aviso on screen or in the Histórico, 0 for none.
    id: Cell<u32>,
    /// The picture the click opens; empty when it was not saved.
    path: RefCell<String>,
}

/// Tells of each screenshot Koema Comp tells of, now and from now on, on `session`.
pub fn follow(koema_comp: &Rc<KoemaComp>, session: &gio::DBusConnection) {
    let shown: Rc<Shown> = Rc::default();
    let subscription = session.subscribe_to_signal(
        None,
        Some(NAME),
        Some("ActionInvoked"),
        Some(PATH),
        None,
        gio::DBusSignalFlags::NONE,
        {
            let shown = shown.clone();
            move |signal| {
                let Some((id, key)) = signal.parameters.get::<(u32, String)>() else {
                    return;
                };
                if id == shown.id.get() && key == "default" {
                    open(&shown.path.borrow());
                }
            }
        },
    );
    let (weak, session) = (Rc::downgrade(koema_comp), session.clone());
    // kept as long as the Shell runs
    let subscription = RefCell::new(Some(subscription));
    koema_comp.on_dispatch(move |_| {
        let Some(koema_comp) = weak.upgrade() else {
            // the Shell is going away
            subscription.take();
            return;
        };
        for path in std::mem::take(&mut koema_comp.received.borrow_mut().screenshots) {
            post(&session, &shown, path);
        }
    });
}

/// Opens `path` in the program of the system for it; nothing for none.
fn open(path: &str) {
    if path.is_empty() {
        return;
    }
    let uri = gio::File::for_path(path).uri();
    // the program for the picture is the default one: it is not opened if it is blocked
    let viewer = gio::AppInfo::default_for_type("image/png", false);
    if viewer.is_some_and(|app| !koema_shell::accounts::parental::current().allows(&app)) {
        return;
    }
    if let Err(error) = gio::AppInfo::launch_default_for_uri(&uri, None::<&gio::AppLaunchContext>) {
        eprintln!("{} {error}", gettext("Koema Shell: captura de tela:"));
    }
}

/// Posts the aviso for the picture at `path`, in the place of the one before if it is there.
fn post(session: &gio::DBusConnection, shown: &Rc<Shown>, path: String) {
    let (summary, body) = if path.is_empty() {
        (
            gettext("Captura copiada"),
            gettext("Não foi possível salvar o arquivo; a imagem está na área de transferência."),
        )
    } else {
        let name = std::path::Path::new(&path)
            .file_name()
            .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
        (gettext("Captura salva"), name)
    };
    let mut hints: HashMap<String, glib::Variant> = HashMap::new();
    if !path.is_empty() {
        hints.insert("image-path".to_owned(), path.to_variant());
    }
    let actions = if path.is_empty() {
        Vec::new()
    } else {
        vec!["default".to_owned(), gettext("Abrir a captura")]
    };
    *shown.path.borrow_mut() = path;
    let args = (
        "Koema Shell",
        shown.id.get(),
        ICON,
        summary,
        body,
        actions,
        hints,
        -1i32,
    )
        .to_variant();
    let (session, shown) = (session.clone(), shown.clone());
    glib::spawn_future_local(async move {
        let told = session
            .call_future(
                Some(NAME),
                PATH,
                NAME,
                "Notify",
                Some(&args),
                None,
                gio::DBusCallFlags::NO_AUTO_START,
                TIMEOUT_MS,
            )
            .await
            .map(|reply| reply.get::<(u32,)>());
        match told {
            Ok(Some((id,))) => shown.id.set(id),
            Ok(None) => {}
            Err(error) => eprintln!("{} {error}", gettext("Koema Shell: captura de tela:")),
        }
    });
}
