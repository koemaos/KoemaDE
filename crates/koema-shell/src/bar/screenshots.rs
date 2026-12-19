//! The aviso of a screenshot: Koema Comp takes it, saves it and puts it on the
//! clipboard, then tells the Shell where the file is. The Shell posts one Notificação of its
//! own, "Captura salva", as any app does, with `Notify` on the session bus, so the server's
//! rules hold for it (the Não perturbe sends it to the Histórico) and it is the server that is
//! asked; the click on it comes back as `ActionInvoked` and opens the picture in the program the
//! system has for PNG pictures. A later screenshot takes the place of the aviso of the one
//! before.
//!
//! The recordings of the screen are told the same way: "Gravação salva", whose click opens the
//! video, or what went wrong; a later recording takes the place of the aviso of the one before.
//! Nothing is said while the session is locked: what ended then is told once it is unlocked.

use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    rc::Rc,
};

use gettextrs::gettext;
use gtk4::{gio, glib, prelude::*};
use koema_shell::notifications::dbus::{NAME, PATH};

use crate::koema_comp::{KoemaComp, RecordingEnd};

/// How long `Notify` is waited for.
const TIMEOUT_MS: i32 = 2000;
const ICON: &str = "camera-photo-symbolic";
const RECORDING_ICON: &str = "video-x-generic-symbolic";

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
    let shown_video: Rc<Shown> = Rc::default();
    let subscription = session.subscribe_to_signal(
        None,
        Some(NAME),
        Some("ActionInvoked"),
        Some(PATH),
        None,
        gio::DBusSignalFlags::NONE,
        {
            let (shown, shown_video) = (shown.clone(), shown_video.clone());
            move |signal| {
                let Some((id, key)) = signal.parameters.get::<(u32, String)>() else {
                    return;
                };
                for shown in [&shown, &shown_video] {
                    if id == shown.id.get() && key == "default" {
                        open(&shown.path.borrow(), "image/png");
                    }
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
            post(&session, &shown, screenshot_notice(path));
        }
        // nothing is said while the session is locked: the recording the lock ended is told of
        // once the session is unlocked
        if koema_comp.received.borrow().session_locked {
            return;
        }
        for (path, reason) in std::mem::take(&mut koema_comp.received.borrow_mut().recordings_stopped) {
            post(&session, &shown_video, recording_notice(path, reason));
        }
    });
}

/// Opens `path`, a file of the type `kind` unless the system knows it better, in the program of the
/// system for it; nothing for none.
fn open(path: &str, kind: &str) {
    if path.is_empty() {
        return;
    }
    let uri = gio::File::for_path(path).uri();
    // the program for the picture is the default one: it is not opened if it is blocked
    let (guessed, _) = gio::content_type_guess(Some(path), None);
    let kind = if guessed.starts_with("video/") {
        guessed.to_string()
    } else {
        kind.to_owned()
    };
    let viewer = gio::AppInfo::default_for_type(&kind, false);
    if viewer.is_some_and(|app| !koema_shell::accounts::parental::current().allows(&app)) {
        return;
    }
    if let Err(error) = gio::AppInfo::launch_default_for_uri(&uri, None::<&gio::AppLaunchContext>) {
        eprintln!("{} {error}", gettext("Koema Shell: captura de tela:"));
    }
}

/// What an aviso says and does.
struct Notice {
    icon: &'static str,
    summary: String,
    body: String,
    /// The file the click opens, and the words of that action; empty for none.
    path: String,
    action: String,
}

fn screenshot_notice(path: String) -> Notice {
    let (summary, body) = if path.is_empty() {
        (
            gettext("Captura copiada"),
            gettext("Não foi possível salvar o arquivo; a imagem está na área de transferência."),
        )
    } else {
        (gettext("Captura salva"), file_name(&path))
    };
    Notice {
        icon: ICON,
        summary,
        body,
        action: gettext("Abrir a captura"),
        path,
    }
}

fn recording_notice(path: String, reason: RecordingEnd) -> Notice {
    let (summary, body) = match reason {
        _ if path.is_empty() || reason == RecordingEnd::Failed => (
            gettext("Gravação não salva"),
            gettext("Não foi possível gravar a tela."),
        ),
        RecordingEnd::DiskFull => (
            gettext("Gravação salva"),
            gettext("A gravação parou porque o disco está quase cheio."),
        ),
        _ => (gettext("Gravação salva"), file_name(&path)),
    };
    let path = if reason == RecordingEnd::Failed {
        String::new()
    } else {
        path
    };
    Notice {
        icon: RECORDING_ICON,
        summary,
        body,
        action: gettext("Abrir o vídeo"),
        path,
    }
}

fn file_name(path: &str) -> String {
    std::path::Path::new(path)
        .file_name()
        .map_or_else(String::new, |name| name.to_string_lossy().into_owned())
}

/// Posts the aviso, in the place of the one before if it is there.
fn post(session: &gio::DBusConnection, shown: &Rc<Shown>, notice: Notice) {
    let Notice {
        icon,
        summary,
        body,
        path,
        action,
    } = notice;
    let mut hints: HashMap<String, glib::Variant> = HashMap::new();
    // a video is no picture for the card to show
    if !path.is_empty() && icon == ICON {
        hints.insert("image-path".to_owned(), path.to_variant());
    }
    let actions = if path.is_empty() {
        Vec::new()
    } else {
        vec!["default".to_owned(), action]
    };
    *shown.path.borrow_mut() = path;
    let args = (
        "Koema Shell",
        shown.id.get(),
        icon,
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
