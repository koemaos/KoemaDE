//! `org.freedesktop.ScreenSaver` on the session bus: what Firefox, Chromium-based browsers and
//! video players ask over D-Bus to keep the screen on (`Inhibit(app, reason) -> cookie`,
//! `UnInhibit(cookie)`, at `/org/freedesktop/ScreenSaver` and `/ScreenSaver`). While any
//! inhibition is held the `[idle]` times do not run (see [`crate::idle`]). An inhibition ends
//! with `UnInhibit` or when the bus name of its caller leaves the bus.
//!
//! Koema Comp owns the name, not the Koema Shell (as an earlier design had it): Koema Comp
//! counts the times, so no Protocolo Koema request, no version to negotiate and no Shell that
//! must be up; the GIO thread is the pattern of `logind.rs`.

use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use gettextrs::gettext;
use gio::{
    DBusSignalFlags,
    glib::{MainContext, variant::ToVariant},
};
use smithay::reexports::calloop::channel;

use koema_config::noop;

use crate::{State, logind::connect};

const NAME: &str = "org.freedesktop.ScreenSaver";
const PATHS: [&str; 2] = ["/org/freedesktop/ScreenSaver", "/ScreenSaver"];
const XML: &str = r#"<node>
  <interface name="org.freedesktop.ScreenSaver">
    <method name="Inhibit">
      <arg type="s" direction="in"/><arg type="s" direction="in"/><arg type="u" direction="out"/>
    </method>
    <method name="UnInhibit"><arg type="u" direction="in"/></method>
  </interface>
</node>"#;

/// Ends the thread when dropped.
pub(crate) struct Link {
    quit: Arc<AtomicBool>,
    context: MainContext,
}

impl Drop for Link {
    fn drop(&mut self) {
        self.quit.store(true, Ordering::SeqCst);
        self.context.wakeup();
    }
}

impl State {
    /// Offers the name on the session bus, or on the bus at `address`. Needs the event loop
    /// (see [`set_loop_handle`](Self::set_loop_handle)).
    pub fn start_screensaver(&mut self, address: Option<String>) {
        let Some(handle) = self.loop_handle.clone() else {
            return;
        };
        let (held, incoming) = channel::channel::<bool>();
        let source = handle.insert_source(incoming, |event, _, state| {
            if let (channel::Event::Msg(held), Some(idle)) = (event, &mut state.idle) {
                idle.dbus_inhibited = held;
            }
        });
        if source.is_err() {
            return;
        }
        let quit = Arc::new(AtomicBool::new(false));
        let context = MainContext::new();
        let (own, stop) = (context.clone(), quit.clone());
        thread::spawn(move || {
            let _ = own.with_thread_default(|| run(&own, address, held, &stop));
        });
        if let Some(idle) = &mut self.idle {
            idle.screensaver = Some(Link { quit, context });
        }
    }
}

/// Who holds the screen on: cookie to (bus name of the caller, app).
#[derive(Default)]
struct Holds {
    by_cookie: RefCell<HashMap<u32, (String, String)>>,
    last: Cell<u32>,
}

/// Serves the name on one connection after the other: when the bus goes away (restarted), connects
/// to the same address again, waiting from 1 s up to 8 s between tries, until Koema Comp quits.
fn run(context: &MainContext, address: Option<String>, held: channel::Sender<bool>, quit: &AtomicBool) {
    let (mut wait, mut said) = (1, false);
    while !quit.load(Ordering::SeqCst) {
        match connect(gio::BusType::Session, address.clone()) {
            Ok(connection) => {
                (wait, said) = (1, false);
                serve(context, &connection, held.clone(), quit);
                // the callers of the dead bus are gone with it
                let _ = held.send(false);
            }
            Err(error) if !std::mem::replace(&mut said, true) => crate::logind::say(
                noop(
                    "Koema Comp: sem o barramento da sessão: o pedido de tela ligada dos programas não funciona ({error}).",
                ),
                &error,
            ),
            Err(_) => {}
        }
        // between tries (a bus that closes at once is not spun on); the 100 ms steps are cheap
        let until = Instant::now() + Duration::from_secs(wait);
        while !quit.load(Ordering::SeqCst) && Instant::now() < until {
            thread::sleep(Duration::from_millis(100));
        }
        wait = (wait * 2).min(8);
    }
}

fn serve(
    context: &MainContext,
    connection: &gio::DBusConnection,
    held: channel::Sender<bool>,
    quit: &AtomicBool,
) {
    let holds = Rc::new(Holds::default());
    // tells the loop only when "any hold" changes
    let tell = {
        let (holds, was) = (holds.clone(), Cell::new(false));
        Rc::new(move || {
            let now = !holds.by_cookie.borrow().is_empty();
            if was.replace(now) != now {
                let _ = held.send(now);
            }
        })
    };
    let info = gio::DBusNodeInfo::for_xml(XML)
        .expect("the interface is valid")
        .lookup_interface(NAME)
        .expect("the interface is there");
    // the objects before the name: a call that comes with the name finds them
    let mut registrations = Vec::new();
    for path in PATHS {
        let (holds, tell) = (holds.clone(), tell.clone());
        let registered = connection
            .register_object(path, &info)
            .method_call(move |_, sender, _, _, method, args, invocation| {
                let sender = sender.unwrap_or_default().to_owned();
                match method {
                    "Inhibit" => {
                        let (app, reason) = args.get::<(String, String)>().unwrap_or_default();
                        // not 0: callers take it for a failure
                        let cookie = holds.last.get().wrapping_add(1).max(1);
                        holds.last.set(cookie);
                        eprintln!(
                            "{}",
                            gettext("Koema Comp: {app} mantém a tela ligada: {reason}")
                                .replace("{app}", &app)
                                .replace("{reason}", &reason)
                        );
                        holds.by_cookie.borrow_mut().insert(cookie, (sender, app));
                        tell();
                        invocation.return_value(Some(&(cookie,).to_variant()));
                    }
                    "UnInhibit" => {
                        let (cookie,) = args.get::<(u32,)>().unwrap_or_default();
                        if holds.by_cookie.borrow_mut().remove(&cookie).is_some() {
                            tell();
                            invocation.return_value(None);
                        } else {
                            invocation.return_dbus_error(
                                "org.freedesktop.DBus.Error.InvalidArgs",
                                "no such cookie",
                            );
                        }
                    }
                    _ => invocation
                        .return_dbus_error("org.freedesktop.DBus.Error.UnknownMethod", "no such method"),
                }
            })
            .build();
        match registered {
            Ok(registration) => registrations.push(registration),
            Err(error) => crate::logind::say(noop("Koema Comp: {error}"), &error),
        }
    }
    // a caller that leaves the bus (a browser that crashed) holds nothing any more
    let _watch = {
        let (holds, tell) = (holds.clone(), tell.clone());
        connection.subscribe_to_signal(
            Some("org.freedesktop.DBus"),
            Some("org.freedesktop.DBus"),
            Some("NameOwnerChanged"),
            Some("/org/freedesktop/DBus"),
            None,
            DBusSignalFlags::NONE,
            move |signal| {
                let Some((name, _, owner)) = signal.parameters.get::<(String, String, String)>() else {
                    return;
                };
                if owner.is_empty() {
                    holds
                        .by_cookie
                        .borrow_mut()
                        .retain(|_, (sender, _)| *sender != name);
                    tell();
                }
            },
        )
    };
    // not replacing another owner, and waiting in the queue for it to go. Asked of the bus by
    // hand: gio's own way calls back with no connection when the bus goes away, and its Rust
    // wrapper panics on that inside a C callback, which would abort Koema Comp with the session in it
    let owned = connection
        .call_sync(
            Some("org.freedesktop.DBus"),
            "/org/freedesktop/DBus",
            "org.freedesktop.DBus",
            "RequestName",
            Some(&(NAME, 0u32).to_variant()),
            None,
            gio::DBusCallFlags::NONE,
            5000,
            gio::Cancellable::NONE,
        )
        .ok()
        .and_then(|reply| reply.get::<(u32,)>());
    // 1: the owner now; 2: in the queue behind another
    if owned != Some((1,)) {
        eprintln!(
            "{}",
            gettext(
                "Koema Comp: outro programa responde por org.freedesktop.ScreenSaver; os pedidos de tela ligada vão a ele."
            )
        );
    }
    while !quit.load(Ordering::SeqCst) && !connection.is_closed() {
        context.iteration(true);
    }
    drop(registrations);
}
