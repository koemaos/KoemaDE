//! The media Widget's cover by an `https` address, against a web server of the test's own on the
//! loopback (`stand_in`) and a fake player on a private bus. The Widget is pointed at the server
//! with `Net::to`: the address a player names is judged as written, then asked of the server.
//! Nothing here reaches the internet, and every address named is a literal one, so no name is
//! ever looked up.

mod fake_player;
#[allow(dead_code)]
mod private_bus;
mod stand_in;

use std::time::{Duration, Instant};

use fake_player::{FakePlayer, song};
use glib::variant::ToVariant;
use koema_config::media::Options;
use koema_shell::media::{dbus::Source, net::Net};
use private_bus::Bus;
use stand_in::{Reply, Server};

/// The header that names the client.
const UA: &str = concat!("user", "-ag", "ent");

fn in_own_context(test: impl FnOnce(&glib::MainContext)) {
    let context = glib::MainContext::new();
    context.with_thread_default(|| test(&context)).unwrap();
}

fn pump(context: &glib::MainContext, time: Duration) {
    let end = Instant::now() + time;
    while Instant::now() < end {
        while context.iteration(false) {}
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn until(context: &glib::MainContext, what: &str, mut done: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(8);
    loop {
        while context.iteration(false) {}
        if done() {
            return;
        }
        assert!(Instant::now() < end, "timed out waiting: {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn png(width: u32, height: u32) -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, width, height);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(&vec![120u8; (width * height * 3) as usize]).unwrap();
    writer.finish().unwrap();
    bytes
}

/// A player playing a song whose cover is at `url`, a source following it, and the pieces to wait.
struct Setup {
    _bus: Bus,
    player: FakePlayer,
    source: Source,
}

fn setup(server: &Server, options: Options, url: &str, tweak: impl FnOnce(&mut Net)) -> Setup {
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let bus = Bus::start(&format!("capa-{}", N.fetch_add(1, std::sync::atomic::Ordering::SeqCst)));
    let mut state = song("Faixa inventada", &["Ana"], "Playing");
    state.metadata.insert("mpris:artUrl".to_owned(), url.to_variant());
    let player = FakePlayer::start(&bus.address, "org.mpris.MediaPlayer2.fake", state);
    let mut net = Net::to(&server.target());
    tweak(&mut net);
    let connection = gio::DBusConnection::for_address_sync(
        &bus.address,
        gio::DBusConnectionFlags::AUTHENTICATION_CLIENT | gio::DBusConnectionFlags::MESSAGE_BUS_CONNECTION,
        None,
        None::<&gio::Cancellable>,
    )
    .unwrap();
    let source = Source::start_with(&connection, net, options, |_| {});
    Setup { _bus: bus, player, source }
}

fn shown_title(source: &Source) -> bool {
    source.shown().is_some_and(|shown| shown.title == "Faixa inventada")
}

fn fetched(source: &Source) -> bool {
    source.shown().is_some_and(|shown| shown.fetched.is_some())
}

#[test]
fn a_cover_named_by_an_https_address_is_fetched_with_nothing_but_the_request() {
    in_own_context(|context| {
        let body = png(40, 30);
        let server = Server::start(move |_, _| Reply::Body("image/png", body.clone()));
        let s = setup(&server, Options::default(), "https://203.0.113.7/capas/a%20b.png?x=1", |_| {});
        until(context, "the cover", || fetched(&s.source));
        let seen = server.seen();
        assert_eq!(seen.len(), 1, "once, however often it is shown");
        pump(context, Duration::from_millis(300));
        let _ = s.source.shown();
        assert_eq!(server.count(), 1);
        // the request line asks what the player named; the only headers are the ones of a GET
        assert_eq!(seen[0].target, "/capas/a%20b.png?x=1");
        let names: Vec<&str> = seen[0].headers.iter().map(|(n, _)| n.as_str()).collect();
        for name in &names {
            assert!(["host", UA, "accept", "connection"].contains(name), "{name}: {}", seen[0].raw);
        }
        assert_eq!(seen[0].header(UA), Some("koema-shell"));
        assert_eq!(seen[0].header("accept"), Some("image/*"));
    });
}

#[test]
fn what_is_not_an_acceptable_address_or_answer_is_no_cover() {
    in_own_context(|context| {
        // refused before a request leaves: nothing reaches the server
        for url in [
            "http://203.0.113.7/c.png",
            "https://192.168.1.5/c.png",
            "https://10.0.0.7/c.png",
            "https://127.0.0.1:9/c.png",
            "https://[::1]/c.png",
            "https://localhost/c.png",
            "https://ana:senha@203.0.113.7/c.png",
            "data:image/png;base64,AAAA",
        ] {
            let server = Server::start(|_, _| Reply::Body("image/png", png(8, 8)));
            let s = setup(&server, Options::default(), url, |_| {});
            until(context, "the song", || shown_title(&s.source));
            pump(context, Duration::from_millis(400));
            assert!(!fetched(&s.source), "{url}");
            assert_eq!(server.count(), 0, "{url}");
        }
    });
}

#[test]
fn a_redirect_is_judged_like_the_first_address() {
    in_own_context(|context| {
        for to in ["https://192.168.1.5/c.png", "https://10.1.2.3/c.png", "http://203.0.113.9/c.png", "https://[::1]/c.png"] {
            let to = to.to_owned();
            let server = Server::start(move |_, _| Reply::Redirect(to.clone()));
            let s = setup(&server, Options::default(), "https://203.0.113.7/c.png", |_| {});
            until(context, "the song", || shown_title(&s.source));
            pump(context, Duration::from_millis(600));
            assert!(!fetched(&s.source));
            assert_eq!(server.count(), 1, "only the first hop was asked");
        }
        // and one to a good address is followed
        let body = png(8, 8);
        let server = Server::start(move |seen, _| {
            if seen.path() == "/c.png" {
                Reply::Redirect("https://203.0.113.9/outra.png".into())
            } else {
                Reply::Body("image/png", body.clone())
            }
        });
        let s = setup(&server, Options::default(), "https://203.0.113.7/c.png", |_| {});
        until(context, "the cover after the redirect", || fetched(&s.source));
        assert_eq!(server.count(), 2);
    });
}

#[test]
fn an_answer_too_large_too_slow_or_not_an_image_is_no_cover() {
    in_own_context(|context| {
        let cases: Vec<(&str, Box<dyn Fn() -> Reply + Send + Sync>)> = vec![
            ("too large", Box::new(|| Reply::Huge(koema_shell::media::net::MAX_COVER_BYTES + 1))),
            ("a page", Box::new(|| Reply::Body("text/html", b"<html></html>".to_vec()))),
            ("garbage as an image", Box::new(|| Reply::Body("image/png", b"not a picture at all".to_vec()))),
            ("an error", Box::new(|| Reply::Status(404))),
            ("a huge declared size", Box::new(|| Reply::Body("image/png", png(9000, 9000)))),
        ];
        for (what, reply) in cases {
            let server = Server::start(move |_, _| reply());
            let s = setup(&server, Options::default(), "https://203.0.113.7/c.png", |_| {});
            until(context, "the request", || server.count() == 1);
            pump(context, Duration::from_millis(1500));
            assert!(!fetched(&s.source), "{what}");
        }
        // slow: the limit is the main loop's, which cancels the call; the answer would have been
        // good, and would have come in time to be shown before the pump ends
        let server = Server::start(|_, _| Reply::Slow(Duration::from_millis(1500), "image/png", png(8, 8)));
        let s = setup(&server, Options::default(), "https://203.0.113.7/c.png", |net| {
            net.cover_limit = Duration::from_millis(300)
        });
        until(context, "the request", || server.count() == 1);
        pump(context, Duration::from_millis(3000));
        assert!(!fetched(&s.source), "too slow");
    });
}

#[test]
fn with_the_switch_off_nothing_is_asked_whoever_looks_and_for_as_long() {
    in_own_context(|context| {
        let body = png(16, 16);
        let server = Server::start(move |_, _| Reply::Body("image/png", body.clone()));
        let off = Options { cover: false, ..Options::default() };
        let s = setup(&server, off.clone(), "https://203.0.113.7/c.png", |_| {});
        until(context, "the song", || shown_title(&s.source));
        // looked at again and again, a change of song and of state, for a good while
        for round in 0..6 {
            let _ = s.source.shown();
            s.player.set(|state| {
                state.metadata.insert("xesam:title".to_owned(), format!("Faixa inventada {round}").to_variant());
            });
            pump(context, Duration::from_millis(250));
            let _ = s.source.shown();
        }
        s.player.set(|state| state.status = "Paused");
        pump(context, Duration::from_millis(500));
        assert_eq!(server.count(), 0, "nothing left");
        assert!(!fetched(&s.source));
        // the same setup with the switch on does ask, so the proof above can fail
        s.source.set_options(Options { cover: true, ..off });
        until(context, "the cover once the switch is on", || fetched(&s.source));
        assert_eq!(server.count(), 1);
        // and turning it off again forgets the picture and asks no more
        s.source.set_options(Options { cover: false, ..Options::default() });
        assert!(!fetched(&s.source));
        pump(context, Duration::from_millis(300));
        assert_eq!(server.count(), 1);
    });
}
