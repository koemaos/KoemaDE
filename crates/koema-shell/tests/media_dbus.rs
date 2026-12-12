//! The media Widget's D-Bus source, against fake MPRIS players on a private D-Bus bus that each
//! test starts and stops (`private_bus`). Nothing here reads `DBUS_SESSION_BUS_ADDRESS`: the
//! session bus of whoever runs the tests, and its real players, are never touched.

mod fake_player;
#[allow(dead_code)]
mod private_bus;

use std::{
    cell::Cell,
    rc::Rc,
    time::{Duration, Instant},
};

use fake_player::{FakePlayer, idle_browser, song};
use glib::variant::ToVariant;
use koema_shell::media::{Button, dbus::Source};
use private_bus::Bus;

/// Runs `test` with its own GLib main context, so tests on parallel threads never share one.
fn in_own_context(test: impl FnOnce(&glib::MainContext)) {
    let context = glib::MainContext::new();
    context.with_thread_default(|| test(&context)).unwrap();
}

/// Runs the main context until `done` holds; fails after a few seconds.
fn until(context: &glib::MainContext, what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        while context.iteration(false) {}
        if done() {
            return;
        }
        assert!(Instant::now() < deadline, "timed out waiting: {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn text(source: &Source) -> Option<String> {
    source.shown().map(|shown| shown.text.whole)
}

#[test]
fn players_show_follow_their_changes_get_the_buttons_and_leave_when_they_close() {
    in_own_context(|context| {
        let bus = Bus::start("media");
        let before = FakePlayer::start(
            &bus.address,
            "org.mpris.MediaPlayer2.before",
            song("Antes", &["Ana"], "Paused"),
        );
        let notified = Rc::new(Cell::new(0));
        let source = Source::start(&bus.connect(), {
            let notified = notified.clone();
            move |_| notified.set(notified.get() + 1)
        });
        until(context, "the player there before shows, paused", || {
            text(&source).as_deref() == Some("Antes – Ana")
        });
        assert!(notified.get() > 0);
        assert!(!source.shown().unwrap().playing);

        // one that starts later, playing, is shown
        let later = FakePlayer::start(
            &bus.address,
            "org.mpris.MediaPlayer2.later.instance7",
            song("Depois", &["Bia", "Caio"], "Playing"),
        );
        until(context, "the one playing shows", || {
            text(&source).as_deref() == Some("Depois – Bia, Caio")
        });

        source.press(Button::PlayPause);
        until(context, "the player is asked to pause", || {
            later.calls() == ["Pause"]
        });
        later.set(|state| state.status = "Paused");
        until(context, "paused, it stays", || {
            source.shown().is_some_and(|shown| !shown.playing)
        });
        assert_eq!(text(&source).as_deref(), Some("Depois – Bia, Caio"));
        source.press(Button::PlayPause);
        source.press(Button::Previous);
        source.press(Button::Next);
        until(context, "it is asked to play, go back and go on", || {
            later.calls() == ["Pause", "Play", "Previous", "Next"]
        });
        assert_eq!(before.calls(), Vec::<String>::new());

        // the signal comes from its unique name; it is followed by its well-known one
        later.set(|state| {
            state
                .metadata
                .insert("xesam:title".into(), "A seguinte".to_variant());
            state.can_go_next = false;
        });
        until(context, "the change shows, Next dimmed", || {
            source
                .shown()
                .is_some_and(|shown| shown.text.whole == "A seguinte – Bia, Caio" && !shown.next)
        });
        source.press(Button::Next);

        later.quit();
        until(context, "the one that closed leaves", || {
            text(&source).as_deref() == Some("Antes – Ana")
        });
        before.quit();
        until(context, "none left: gone", || source.shown().is_none());
    });
}

#[test]
fn a_stopped_player_with_nothing_loaded_shows_nothing_until_it_loads_something() {
    in_own_context(|context| {
        let bus = Bus::start("media-idle");
        let browser = FakePlayer::start(
            &bus.address,
            "org.mpris.MediaPlayer2.chromium.instance42",
            idle_browser(),
        );
        let source = Source::start(&bus.connect(), |_| {});
        // read by now: a player that comes later, in the same order, shows
        let marker = FakePlayer::start(
            &bus.address,
            "org.mpris.MediaPlayer2.marker",
            song("Marcador", &[], "Paused"),
        );
        until(context, "the other player shows", || text(&source).is_some());
        marker.quit();
        until(context, "the idle browser's does not", || {
            source.shown().is_none()
        });

        browser.set(|state| *state = song("Vídeo", &[], "Playing"));
        until(context, "a page plays: it shows", || {
            text(&source).as_deref() == Some("Vídeo")
        });
        browser.set(|state| *state = idle_browser());
        until(context, "the page closed: gone", || source.shown().is_none());
    });
}

#[test]
fn a_player_that_does_not_answer_holds_up_nothing_and_leaves_once_its_read_gives_up() {
    in_own_context(|context| {
        let bus = Bus::start("media-hung");
        let other = FakePlayer::start(
            &bus.address,
            "org.mpris.MediaPlayer2.other",
            song("Outro", &[], "Paused"),
        );
        let source = Source::start(&bus.connect(), |_| {});
        until(context, "the other shows", || {
            text(&source).as_deref() == Some("Outro")
        });
        let hung = FakePlayer::start(
            &bus.address,
            "org.mpris.MediaPlayer2.hung",
            song("Travado", &[], "Playing"),
        );
        until(context, "the one playing shows", || {
            text(&source).as_deref() == Some("Travado")
        });

        // it changes, then answers neither the read that follows nor a button
        hung.hang(true);
        hung.set(|state| state.status = "Paused");
        let asked = Instant::now();
        source.press(Button::PlayPause);
        other.set(|state| state.status = "Playing");
        until(
            context,
            "the Widget goes on: the other one starts and shows",
            || text(&source).as_deref() == Some("Outro"),
        );
        assert!(
            asked.elapsed() < Duration::from_millis(1500),
            "before the hung one gave up"
        );
        other.quit();
        until(context, "the hung one, as it was last read", || {
            text(&source).as_deref() == Some("Travado")
        });
        until(context, "its read gives up: it leaves", || {
            source.shown().is_none()
        });
        let waited = asked.elapsed();
        assert!(
            Duration::from_millis(1500) < waited && waited < Duration::from_secs(3),
            "after about 2 s: {waited:?}"
        );

        // answering again, it comes back at its next change
        hung.hang(false);
        hung.set(|state| state.status = "Playing");
        until(context, "it is back", || {
            text(&source).as_deref() == Some("Travado")
        });
    });
}

#[test]
fn after_a_malformed_signal_from_one_player_the_others_are_still_followed() {
    in_own_context(|context| {
        let bus = Bus::start("media-malformed");
        let faulty = FakePlayer::start(
            &bus.address,
            "org.mpris.MediaPlayer2.faulty",
            song("Com defeito", &[], "Paused"),
        );
        let source = Source::start(&bus.connect(), |_| {});
        until(context, "the first shows", || {
            text(&source).as_deref() == Some("Com defeito")
        });
        let good = FakePlayer::start(
            &bus.address,
            "org.mpris.MediaPlayer2.good",
            song("Boa", &[], "Paused"),
        );

        faulty.emit_malformed();
        // and metadata of the wrong types: a title that is a number, an artist that is no list
        faulty.set(|state| {
            state.metadata.insert("xesam:title".into(), 7i32.to_variant());
            state.metadata.insert("xesam:artist".into(), "Ana".to_variant());
        });
        good.set(|state| state.status = "Playing");
        until(context, "the good one, playing, shows", || {
            text(&source).as_deref() == Some("Boa")
        });
        good.set(|state| {
            state
                .metadata
                .insert("xesam:title".into(), "Boa, a seguinte".to_variant());
        });
        until(context, "and its change", || {
            text(&source).as_deref() == Some("Boa, a seguinte")
        });

        // the faulty one is still read, with what it got right
        good.quit();
        until(
            context,
            "the faulty one, its fields of the wrong types empty",
            || {
                source
                    .shown()
                    .is_some_and(|shown| shown.text.whole.is_empty() && shown.play_pause)
            },
        );
    });
}

/// A player that quits right after it says it changed is gone, as players go: the read that
/// finds no one is no error, and nothing is written to the log.
#[test]
fn a_player_that_quits_while_it_is_read_leaves_without_an_error_in_the_log() {
    let run = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--ignored",
            "--exact",
            "player_quitting_while_read",
            "--nocapture",
        ])
        .env("KOEMA_MEDIA_QUIT", "1")
        .output()
        .unwrap();
    let log = String::from_utf8_lossy(&run.stderr);
    assert!(run.status.success(), "{log}");
    assert!(!log.contains("mídia"), "{log}");
}

/// Not a test: what [`a_player_that_quits_while_it_is_read_leaves_without_an_error_in_the_log`]
/// starts, its stderr read.
#[test]
#[ignore]
fn player_quitting_while_read() {
    if std::env::var_os("KOEMA_MEDIA_QUIT").is_none() {
        return;
    }
    in_own_context(|context| {
        let bus = Bus::start("media-quit");
        let name = "org.mpris.MediaPlayer2.leaving";
        let player = FakePlayer::start(&bus.address, name, song("Saindo", &[], "Playing"));
        let source = Source::start(&bus.connect(), |_| {});
        until(context, "it shows", || text(&source).as_deref() == Some("Saindo"));
        // its change is read only once its name is gone, as mpv's last one is when it quits
        player.set(|state| state.status = "Stopped");
        // the signal sent before the connection closes, which would drop it
        std::thread::sleep(Duration::from_millis(100));
        player.quit();
        let probe = bus.connect();
        let deadline = Instant::now() + Duration::from_secs(5);
        while private_bus::owner(&probe, name).is_some() {
            assert!(Instant::now() < deadline, "its name never went");
            std::thread::sleep(Duration::from_millis(5));
        }
        until(context, "it leaves", || source.shown().is_none());
        for _ in 0..20 {
            while context.iteration(false) {}
            std::thread::sleep(Duration::from_millis(5));
        }
    });
}
