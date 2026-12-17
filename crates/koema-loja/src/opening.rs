//! "Abrir": starts a menu entry the way `AppInfo::launch` does and, when the program ends with an
//! error in its first seconds (a Flatpak whose runtime is missing, an AppImage that is refused), says
//! so with what it wrote.
//!
//! The program's error output goes to a small forwarder (`sh`) instead of straight to ours. The
//! forwarder copies it to our own error output as before, whole and for as long as the program
//! lives, and keeps a copy of the first [`KEPT`] bytes for us to read. It never ends before the
//! program, so the program never meets a closed pipe, and it lives on when the Loja is closed.

use std::{
    cell::{Cell, RefCell},
    os::fd::OwnedFd,
    process::{Command, Stdio},
    rc::Rc,
    time::{Duration, Instant},
};

use gettextrs::gettext;
use gio_unix::prelude::*;
use gtk4::{self as gtk, gio, glib, prelude::*};

/// How long after the start an error end still means "it did not open".
const WATCH: Duration = Duration::from_secs(10);
/// How much of what the program wrote is kept to be shown.
const KEPT: usize = 16 * 1024;
/// How long to wait for the forwarder's copy once the program ended.
const COPY_WAIT: Duration = Duration::from_secs(1);
/// What the page shows of it, at most.
const SHOWN: usize = 3000;

/// The forwarder: the copy of the first `KEPT` bytes goes to fd 3 (our pipe), all of it to the
/// error output we gave.
const FORWARDER: &str = "exec 3>&1 1>&2; head -c 16384 | tee /dev/fd/3; exec 3>&-; exec cat";

/// What the program wrote, as plain text: no control characters or colour codes, at most [`SHOWN`]
/// characters, blank edges gone.
pub fn clean(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    let mut out = String::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            // a colour or cursor code: `ESC [ ... letter`
            '\u{1b}' => {
                if chars.peek() == Some(&'[') {
                    chars.next();
                    for next in chars.by_ref() {
                        if ('@'..='~').contains(&next) {
                            break;
                        }
                    }
                }
            }
            '\n' | '\t' => out.push(c),
            '\r' => {}
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out.trim().chars().take(SHOWN).collect()
}

/// Starts `info`. `failed` is told, once and on the main loop, what the program wrote (maybe
/// nothing) when it ends with an error within [`WATCH`] of the start. A program that ends well, or
/// later, says nothing. The way it is started is `launch`'s own: no launch context, GLib's own
/// scope and environment.
pub fn launch(info: &gio::AppInfo, failed: impl Fn(String) + 'static) -> Result<(), glib::Error> {
    let Some(desktop) = info.downcast_ref::<gio_unix::DesktopAppInfo>() else {
        return info.launch(&[], None::<&gio::AppLaunchContext>);
    };
    let (Ok((wrote, program_stderr)), Ok((copy_read, copy_write))) = (std::io::pipe(), std::io::pipe()) else {
        return info.launch(&[], None::<&gio::AppLaunchContext>);
    };
    let Ok(forwarder) = Command::new("sh")
        .args(["-c", FORWARDER])
        .stdin(Stdio::from(OwnedFd::from(wrote)))
        .stdout(Stdio::from(OwnedFd::from(copy_write)))
        .spawn()
    else {
        return info.launch(&[], None::<&gio::AppLaunchContext>);
    };
    // whoever ends reaps it: the forwarder ends when the program (and what it started) lets go
    glib::child_watch_add_local(glib::Pid(forwarder.id() as i32), |_, _| {});
    let pid = Cell::new(None);
    let started = Instant::now();
    desktop.launch_uris_as_manager_with_fds(
        &[],
        None::<&gio::AppLaunchContext>,
        glib::SpawnFlags::SEARCH_PATH | glib::SpawnFlags::DO_NOT_REAP_CHILD,
        None,
        Some(&mut |_, started_pid| pid.set(Some(started_pid))),
        None::<&OwnedFd>,
        None::<&OwnedFd>,
        // by reference: the binding drops (closes) an fd it is given by value before the call
        Some(&program_stderr),
    )?;
    drop(program_stderr);
    let Some(pid) = pid.get() else { return Ok(()) };
    let (copy, failed) = (RefCell::new(Some(copy_read)), Rc::new(failed));
    glib::child_watch_add_local(pid, move |_, status| {
        let Some(copy) = copy.borrow_mut().take() else { return };
        if glib::spawn_check_wait_status(status).is_ok() || started.elapsed() > WATCH {
            return;
        }
        let (stream, failed) = (gio_unix::InputStream::take_fd(OwnedFd::from(copy)), failed.clone());
        glib::spawn_future_local(async move {
            let bytes = RefCell::new(Vec::new());
            let read = async {
                while bytes.borrow().len() < KEPT {
                    match stream.read_bytes_future(4096, glib::Priority::DEFAULT).await {
                        Ok(chunk) if !chunk.is_empty() => bytes.borrow_mut().extend_from_slice(&chunk),
                        _ => break,
                    }
                }
            };
            // the forwarder may not have ended (the program left something running): what is there is enough
            let _ = glib::future_with_timeout(COPY_WAIT, read).await;
            failed(clean(&bytes.borrow()));
        });
    });
    Ok(())
}

/// The widget's name of the note, so that a second try takes the first one's place.
const NOTE: &str = "abrir-falhou";

/// "Não deu para abrir X." with what the program wrote folded under it, as the Fila folds what a
/// build wrote. Plain labels: what the program wrote is a stranger's text.
pub fn note(name: &str, said: &str) -> gtk::Box {
    let note = gtk::Box::new(gtk::Orientation::Vertical, 6);
    note.set_widget_name(NOTE);
    note.set_margin_top(8);
    let sentence = crate::views::text(&gettext("Não deu para abrir {}.").replacen("{}", name, 1), &["warning"]);
    note.append(&sentence);
    if !said.is_empty() {
        let log = gtk::Label::builder().label(said).xalign(0.0).selectable(true).wrap(true).wrap_mode(gtk::pango::WrapMode::Char).build();
        log.add_css_class("monospace");
        let folded = gtk::Expander::new(Some(&gettext("Ver o que o programa escreveu")));
        folded.set_child(Some(&log));
        note.append(&folded);
    }
    note
}

/// Puts [`note`] in `place`, in place of the one a try before left there.
pub fn show_note(place: &gtk::Box, name: &str, said: &str) {
    let mut child = place.first_child();
    while let Some(current) = child {
        child = current.next_sibling();
        if current.widget_name() == NOTE {
            place.remove(&current);
        }
    }
    place.append(&note(name, said));
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Launches `script` as a program and gives what `failed` was told within `seconds`.
    fn run(script: &str, seconds: u64) -> Vec<String> {
        let told = Rc::new(RefCell::new(Vec::new()));
        let info = gio::AppInfo::create_from_commandline(format!("sh -c '{script}'"), None, gio::AppInfoCreateFlags::NONE).unwrap();
        let sink = told.clone();
        launch(&info, move |said| sink.borrow_mut().push(said)).unwrap();
        let end = Instant::now() + Duration::from_secs(seconds);
        let context = glib::MainContext::default();
        while Instant::now() < end {
            context.iteration(false);
            std::thread::sleep(Duration::from_millis(5));
        }
        let told = told.borrow().clone();
        told
    }

    #[test]
    fn an_error_end_in_the_first_seconds_is_told_with_what_it_wrote_and_a_good_end_is_not() {
        let _turn = crate::memory::CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        assert_eq!(run("echo oops >&2; echo more >&2; exit 3", 3), ["oops\nmore"]);
        // an error end with nothing written is told too, with nothing
        assert_eq!(run("exit 1", 2), [""]);
        // ends well, with or without writing
        assert!(run("echo fine >&2", 2).is_empty());
        assert!(run("exit 0", 2).is_empty());
    }

    #[test]
    fn what_a_program_wrote_is_plain_text_and_short() {
        assert_eq!(clean(b"\x1b[1;31merror\x1b[0m: runtime/org.x.Platform not installed\r\n\x07"), "error: runtime/org.x.Platform not installed");
        assert_eq!(clean(b"  \n\n"), "");
        assert_eq!(clean(&[0xff, b'a']), "\u{fffd}a");
        assert_eq!(clean(&vec![b'x'; 10_000]).chars().count(), SHOWN);
        assert_eq!(clean(b"a\nb\tc"), "a\nb\tc");
    }
}
