//! The lyrics of what plays, against a web server of the test's own on the loopback and a fake
//! player on a private bus. Nothing here reaches the internet, and the songs and their words are
//! made up. The Widget is pointed at the server with `Net::to`.

mod fake_player;
#[allow(dead_code)]
mod private_bus;
mod stand_in;

use std::{
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

use fake_player::{FakePlayer, State, song};
use glib::variant::ToVariant;
use koema_config::media::Options;
use koema_shell::media::{
    LyricsState, Player,
    dbus::Source,
    lyrics::{self, Found, Request},
    net::Net,
};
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

fn on() -> Options {
    Options { lyrics: true, lyrics_search: true, ..Options::default() }
}

/// A song of the player: `length` seconds long.
fn playing(title: &str, artist: &str, length: i64) -> State {
    let mut state = song(title, &[artist], "Playing");
    state.metadata.insert("mpris:length".to_owned(), (length * 1_000_000).to_variant());
    state
}

struct Rig {
    _bus: Bus,
    player: FakePlayer,
    source: Source,
    apps: std::rc::Rc<std::cell::RefCell<Vec<String>>>,
}

fn rig(server: &Server, options: Options, state: State, tweak: impl FnOnce(&mut Net)) -> Rig {
    static N: AtomicUsize = AtomicUsize::new(0);
    let bus = Bus::start(&format!("letra-{}", N.fetch_add(1, Ordering::SeqCst)));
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
    let apps = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let seen = apps.clone();
    source.on_apps(move |list| *seen.borrow_mut() = list.to_vec());
    Rig { _bus: bus, player, source, apps }
}

fn state_of(source: &Source) -> Option<LyricsState> {
    source.shown().and_then(|shown| shown.lyrics).map(|l| l.state)
}

fn json(text: &str) -> Reply {
    Reply::Body("application/json", text.as_bytes().to_vec())
}

const GOT: &str = r#"{"trackName":"Canção Inventada","artistName":"Ana Inventada","duration":200,"instrumental":false,"plainLyrics":"um\ndois","syncedLyrics":"[00:01.00] um\n[00:03.50] dois"}"#;

// ---- the text, the rules ----

#[test]
fn synchronised_lyrics_are_read_with_every_time_of_a_line_sorted_and_cut_at_the_limits() {
    let lines = lyrics::parse_synced("[ar:Ana]\n[00:05.00]cinco\n[00:01.50][00:09.00]coro\n[00:03.00]\nsem tempo").unwrap();
    let times: Vec<(Option<f64>, &str)> = lines.iter().map(|l| (l.at, l.text.as_str())).collect();
    assert_eq!(
        times,
        [(Some(1.5), "coro"), (Some(3.0), ""), (Some(5.0), "cinco"), (Some(9.0), "coro")],
        "a pause stays, a line with two times is sung twice, the tags that are not times are no line"
    );
    // a time past 24 hours is no time
    assert!(lyrics::parse_synced("[2000:00.00]x").is_none());
    // 2000 lines, 500 letters a line
    let many: String = (0..2500).map(|n| format!("[{:02}:{:02}.00]{}\n", n / 60 % 99, n % 60, "x".repeat(700))).collect();
    let lines = lyrics::parse_synced(&many).unwrap();
    assert_eq!(lines.len(), lyrics::MAX_LINES);
    assert_eq!(lines[0].text.chars().count(), lyrics::MAX_LINE);
    // plain lyrics have no times, and none is current
    let plain = lyrics::parse("um\n\ndois").unwrap();
    assert!(!plain.synced && plain.line_at(100.0).is_none());
    // a text over 4 MiB is refused, a malformed or empty one is no lyrics, controls are dropped
    assert!(lyrics::parse(&"a\n".repeat(lyrics::MAX_BYTES)).is_none());
    assert!(lyrics::parse("  \n\t\n").is_none());
    assert_eq!(lyrics::parse("a\u{0}b\u{7}c").unwrap().lines[0].text, "abc");
    // markup stays text
    assert_eq!(lyrics::parse("<b>x</b> <a href=\"https://a.example\">y</a>").unwrap().lines[0].text, "<b>x</b> <a href=\"https://a.example\">y</a>");
}

#[test]
fn the_sung_line_is_the_last_that_has_begun() {
    let lyrics = lyrics::parse("[00:01.00]um\n[00:03.00]dois\n[00:05.00]três").unwrap();
    assert_eq!(lyrics.line_at(0.5), None);
    assert_eq!(lyrics.line_at(1.0), Some(0));
    assert_eq!(lyrics.line_at(2.99), Some(1));
    assert_eq!(lyrics.line_at(99.0), Some(2));
}

#[test]
fn the_position_follows_the_rate_and_stops_with_the_player() {
    let mut player = Player { playing: true, position_us: 10_000_000, read_at_us: 1_000_000, rate: 2.0, ..Player::default() };
    assert_eq!(player.position_secs(1_000_000), 10.0);
    assert_eq!(player.position_secs(3_000_000), 14.0, "two seconds at twice the speed");
    player.length_us = 12_000_000;
    assert_eq!(player.position_secs(9_000_000), 12.0, "never past the end");
    player.playing = false;
    assert_eq!(player.position_secs(9_000_000), 10.0, "paused stands still");
    player.playing = true;
    player.rate = 0.0;
    player.length_us = 0;
    assert_eq!(player.position_secs(2_000_000), 11.0, "no rate said is 1");
}

#[test]
fn what_looks_like_a_song_and_which_answer_is_it() {
    assert!(lyrics::looks_like_music("Canção", "Ana", "app", 200.0));
    assert!(lyrics::looks_like_music("Canção", "Ana", "app", 0.0), "no length said");
    assert!(!lyrics::looks_like_music("Canção", "", "app", 200.0));
    assert!(!lyrics::looks_like_music("Ana", "ana", "app", 200.0));
    assert!(!lyrics::looks_like_music("Player", "Ana", "player", 200.0));
    assert!(!lyrics::looks_like_music("Canção", "Ana", "app", 44.0));
    assert!(lyrics::looks_like_music("Canção", "Ana", "app", 45.0));
    assert!(!lyrics::looks_like_music("Canção", "Ana", "app", 1201.0));
    assert_eq!(lyrics::artist_of("Ana — Disco Inventado"), "Ana");
    assert_eq!(lyrics::artist_of("Ana • Disco"), "Ana");
    assert_eq!(lyrics::artist_of("Ana - Topic"), "Ana");
    let asked = Request { title: "Canção Inventada (ao vivo)".into(), artist: "Ana feat. Beto".into(), duration: 200.0 };
    let found = |title: &str, artist: &str, duration: f64| Found { title: title.into(), artist: artist.into(), duration, ..Found::default() };
    assert!(lyrics::matches(&found("canção inventada", "Ana", 205.0), &asked), "title without extras, one of the artists");
    assert!(lyrics::matches(&found("Canção Inventada (ao vivo)", "Beto", 190.0), &asked), "ten seconds of slack");
    assert!(lyrics::matches(&found("Canção Inventada", "", 0.0), &asked), "no artist, no duration");
    assert!(!lyrics::matches(&found("Canção Inventada", "Ana", 211.0), &asked), "too far in time");
    assert!(!lyrics::matches(&found("Outra Canção", "Ana", 200.0), &asked));
    assert!(!lyrics::matches(&found("Canção Inventada", "Carla", 200.0), &asked));
}

// ---- the requests ----

#[test]
fn the_request_has_the_title_the_artist_the_duration_and_the_clients_name_and_nothing_else() {
    in_own_context(|context| {
        let server = Server::start(|_, _| json(GOT));
        let state = playing("Canção Inventada", "Ana Inventada — Disco Inventado", 200);
        let r = rig(&server, on(), state, |_| {});
        until(context, "the lyrics", || state_of(&r.source) == Some(LyricsState::Found));
        let seen = server.seen();
        assert_eq!(seen.len(), 1, "the exact address answered");
        let request = &seen[0];
        assert_eq!(request.path(), "/api/get");
        let mut keys: Vec<(String, String)> = request.query();
        keys.sort();
        assert_eq!(
            keys,
            [
                ("artist_name".to_owned(), "Ana%20Inventada".to_owned()),
                ("duration".to_owned(), "200".to_owned()),
                ("track_name".to_owned(), "Can%C3%A7%C3%A3o%20Inventada".to_owned()),
            ],
            "the album the player put after the artist does not go"
        );
        let names: Vec<&str> = request.headers.iter().map(|(n, _)| n.as_str()).collect();
        for name in &names {
            assert!(["host", UA, "accept", "connection"].contains(name), "{name}: {}", request.raw);
        }
        let name = format!("koema-shell/{} (https://koemaos.com.br)", env!("CARGO_PKG_VERSION"));
        assert_eq!(request.header(UA), Some(name.as_str()));
        assert_eq!(request.header("accept"), Some("application/json"));
        // nothing of the person or of the machine
        let raw = request.raw.to_lowercase();
        for secret in [std::env::var("USER").unwrap_or_default(), std::env::var("HOME").unwrap_or_default()] {
            assert!(secret.is_empty() || !raw.contains(&secret.to_lowercase()), "{secret}");
        }
        assert!(!raw.contains("tocador") && !raw.contains("fake"), "not the player's name: {raw}");
    });
}

#[test]
fn the_sequence_asks_the_exact_then_the_search_then_the_loose_search_and_accepts_by_the_rules() {
    in_own_context(|context| {
        // the exact is 404; the search has only another song; the loose search has the right one
        let server = Server::start(|seen, _| match seen.path() {
            "/api/get" => Reply::Status(404),
            "/api/search" if seen.query().iter().any(|(k, _)| k == "q") => json(
                r#"[{"trackName":"Canção Inventada - Ao Vivo","artistName":"Ana Inventada & Beto","duration":205,"plainLyrics":"só\npalavras"}]"#,
            ),
            _ => json(r#"[{"trackName":"Outra Coisa","artistName":"Ana Inventada","duration":200,"plainLyrics":"x"}]"#),
        });
        let r = rig(&server, on(), playing("Canção Inventada", "Ana Inventada", 200), |_| {});
        until(context, "the lyrics", || state_of(&r.source) == Some(LyricsState::Found));
        let paths: Vec<String> = server.seen().iter().map(|s| s.target.clone()).collect();
        assert_eq!(paths.len(), 3, "{paths:?}");
        assert!(paths[0].starts_with("/api/get?"));
        assert!(paths[1].starts_with("/api/search?artist_name=") && paths[1].contains("track_name="), "{paths:?}");
        assert!(paths[2].starts_with("/api/search?q=Can%C3%A7%C3%A3o%20Inventada%20Ana%20Inventada"), "{paths:?}");
        let lyrics = r.source.shown().unwrap().lyrics.unwrap();
        assert!(!lyrics.lyrics.unwrap().synced, "plain lyrics have no times");
        assert!(lyrics.from_service);
    });
}

#[test]
fn a_song_the_service_does_not_have_is_said_so_and_kept_and_one_it_cannot_reach_is_asked_again_later() {
    in_own_context(|context| {
        let server = Server::start(|seen, _| match seen.path() {
            "/api/get" => Reply::Status(404),
            _ => json("[]"),
        });
        let r = rig(&server, on(), playing("Canção Inventada", "Ana Inventada", 200), |_| {});
        until(context, "nothing found", || state_of(&r.source) == Some(LyricsState::NotFound));
        let asked = server.count();
        assert_eq!(asked, 3);
        // another song and back: the answer is kept, in memory
        r.player.set(|s| {
            s.metadata.insert("xesam:title".to_owned(), "Outra Inventada".to_variant());
        });
        until(context, "the other song asked", || server.count() > asked);
        until(context, "the other song answered", || state_of(&r.source) == Some(LyricsState::NotFound));
        let asked = server.count();
        r.player.set(|s| {
            s.metadata.insert("xesam:title".to_owned(), "Canção Inventada".to_variant());
        });
        pump(context, Duration::from_millis(500));
        assert_eq!(state_of(&r.source), Some(LyricsState::NotFound));
        assert_eq!(server.count(), asked, "kept");

        // a service that does not answer: the failure is not kept, and the song is asked again
        let calls = Arc::new(AtomicUsize::new(0));
        let counted = calls.clone();
        let server = Server::start(move |seen, _| {
            if counted.fetch_add(1, Ordering::SeqCst) < 2 {
                return Reply::Status(500);
            }
            match seen.path() {
                "/api/get" => json(GOT),
                _ => json("[]"),
            }
        });
        let r = rig(&server, on(), playing("Canção Inventada", "Ana Inventada", 200), |net| {
            net.lyrics_retry = Duration::from_millis(300)
        });
        until(context, "no access", || state_of(&r.source) == Some(LyricsState::NoAccess));
        until(context, "the lyrics after the retry", || state_of(&r.source) == Some(LyricsState::Found));
    });
}

#[test]
fn one_request_at_a_time_and_the_one_in_flight_is_not_cancelled_by_a_new_song() {
    in_own_context(|context| {
        let (now, most) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
        let (n, m) = (now.clone(), most.clone());
        let server = Server::start(move |_, _| {
            let inside = n.fetch_add(1, Ordering::SeqCst) + 1;
            m.fetch_max(inside, Ordering::SeqCst);
            std::thread::sleep(Duration::from_millis(250));
            n.fetch_sub(1, Ordering::SeqCst);
            json(GOT)
        });
        let r = rig(&server, on(), playing("Primeira Inventada", "Ana Inventada", 200), |_| {});
        until(context, "the first asked", || server.count() == 1);
        r.player.set(|s| {
            s.metadata.insert("xesam:title".to_owned(), "Segunda Inventada".to_variant());
        });
        until(context, "both asked", || server.count() >= 2);
        until(context, "answered", || state_of(&r.source) == Some(LyricsState::Found));
        assert_eq!(most.load(Ordering::SeqCst), 1, "never two at once");
        assert_eq!(server.seen()[0].query().iter().find(|(k, _)| k == "track_name").unwrap().1, "Primeira%20Inventada");
    });
}

// ---- nothing leaves ----

#[test]
fn with_the_option_off_nothing_is_asked_whoever_looks_and_for_as_long() {
    in_own_context(|context| {
        let server = Server::start(|_, _| json(GOT));
        let r = rig(&server, Options::default(), playing("Canção Inventada", "Ana Inventada", 200), |_| {});
        until(context, "the song", || r.source.shown().is_some());
        r.source.set_watched(true);
        for round in 0..6 {
            let shown = r.source.shown().unwrap();
            assert!(shown.lyrics.is_none(), "no lyrics at all while it is off");
            r.player.set(|s| {
                s.metadata.insert("xesam:title".to_owned(), format!("Canção Inventada {round}").to_variant());
            });
            r.player.seek(5_000_000);
            pump(context, Duration::from_millis(200));
        }
        r.player.set(|s| s.status = "Paused");
        pump(context, Duration::from_millis(500));
        assert!(!r.source.ticking(), "no clock runs with the lyrics off");
        assert_eq!(server.count(), 0);
        assert!(r.apps.borrow().is_empty(), "no application is noted with the option off");
        // the same setup with the option on does ask
        r.source.set_options(on());
        until(context, "asked once it is on", || server.count() > 0);
        // and off again: no lyrics, no more questions
        until(context, "found", || state_of(&r.source) == Some(LyricsState::Found));
        r.source.set_options(Options::default());
        assert!(r.source.shown().unwrap().lyrics.is_none());
    });
}

#[test]
fn what_the_player_announces_comes_first_an_application_turned_off_and_what_is_no_song_ask_nothing() {
    in_own_context(|context| {
        // announced, even over a long and a malformed text, cut as the service's are
        let server = Server::start(|_, _| json(GOT));
        let mut state = playing("Canção Inventada", "Ana Inventada", 200);
        let long: String = (0..2500).map(|n| format!("[{:02}:{:02}.00]<i>{}</i>\n", n / 60 % 99, n % 60, "y".repeat(600))).collect();
        state.metadata.insert("xesam:asText".to_owned(), long.to_variant());
        let r = rig(&server, on(), state, |_| {});
        until(context, "announced", || state_of(&r.source) == Some(LyricsState::Found));
        pump(context, Duration::from_millis(400));
        assert_eq!(server.count(), 0, "announced: nothing goes to the network");
        let shown = r.source.shown().unwrap().lyrics.unwrap();
        assert!(!shown.from_service);
        let lyrics = shown.lyrics.unwrap();
        assert_eq!(lyrics.lines.len(), lyrics::MAX_LINES);
        assert!(lyrics.lines.iter().all(|l| l.text.chars().count() <= lyrics::MAX_LINE));
        assert!(lyrics.lines[0].text.starts_with("<i>"), "markup is only text");

        // an application turned off asks nothing, and the announced does not show either
        let server = Server::start(|_, _| json(GOT));
        let state = playing("Canção Inventada", "Ana Inventada", 200);
        let off = Options { apps: vec!["tocador-de-mentira".into()], apps_off: vec!["tocador-de-mentira".into()], ..on() };
        let r = rig(&server, off, state, |_| {});
        until(context, "turned off", || state_of(&r.source) == Some(LyricsState::AppOff));
        pump(context, Duration::from_millis(400));
        assert_eq!(server.count(), 0);

        // what is no song: no artist, too short, too long, a video's length
        for (title, artist, length) in [("Canção Inventada", "", 200), ("Vinheta Inventada", "Ana", 20), ("Palestra Inventada", "Ana", 3600)] {
            let server = Server::start(|_, _| json(GOT));
            let mut state = playing(title, artist, length);
            if artist.is_empty() {
                state.metadata.remove("xesam:artist");
            }
            let r = rig(&server, on(), state, |_| {});
            until(context, "not a song", || state_of(&r.source) == Some(LyricsState::NotMusic));
            pump(context, Duration::from_millis(300));
            assert_eq!(server.count(), 0, "{title}");
        }
    });
}

#[test]
fn each_new_application_that_plays_is_noted_on_and_the_clock_runs_only_while_it_is_needed() {
    in_own_context(|context| {
        let server = Server::start(|_, _| json(GOT));
        let r = rig(&server, on(), playing("Canção Inventada", "Ana Inventada", 200), |_| {});
        until(context, "found", || state_of(&r.source) == Some(LyricsState::Found));
        assert_eq!(*r.apps.borrow(), ["tocador-de-mentira"]);
        assert!(r.source.options().app_on("tocador-de-mentira"));
        // synchronised lyrics, a song that plays, but nothing on screen to show the line: no clock
        assert!(!r.source.ticking());
        r.source.set_watched(true);
        assert!(r.source.ticking());
        // it follows a jump
        r.player.seek(0);
        until(context, "the first line", || r.source.shown().and_then(|s| s.lyrics).and_then(|l| l.current).is_none());
        r.player.seek(4_000_000);
        until(context, "the second line", || r.source.shown().and_then(|s| s.lyrics).and_then(|l| l.current) == Some(1));
        r.player.seek(1_000_000);
        until(context, "back to the first", || r.source.shown().and_then(|s| s.lyrics).and_then(|l| l.current) == Some(0));
        // paused: the clock stops
        r.player.set(|s| s.status = "Paused");
        until(context, "the clock stops", || !r.source.ticking());
        r.player.set(|s| s.status = "Playing");
        until(context, "the clock runs", || r.source.ticking());
        r.source.set_watched(false);
        assert!(!r.source.ticking());
    });
}

#[test]
fn the_two_switches_show_what_the_player_announces_alone_and_ask_the_service_only_with_both() {
    in_own_context(|context| {
        let announced = "[00:01.00]primeira inventada\n[00:03.00]segunda inventada".to_variant();
        let with_text = |text: bool| {
            let mut state = playing("Canção Inventada", "Ana Inventada", 200);
            if text {
                state.metadata.insert("xesam:asText".to_owned(), announced.clone());
            }
            state
        };
        let first_only = Options { lyrics: true, lyrics_search: false, ..Options::default() };
        // the first on, the second off, a player that announces nothing: shown as such, nothing asked
        let server = Server::start(|_, _| json(GOT));
        let r = rig(&server, first_only.clone(), with_text(false), |_| {});
        r.source.set_watched(true);
        until(context, "unannounced", || state_of(&r.source) == Some(LyricsState::Unannounced));
        for _ in 0..4 {
            r.player.set(|s| s.status = "Paused");
            r.player.set(|s| s.status = "Playing");
            let _ = r.source.shown();
            pump(context, Duration::from_millis(250));
        }
        assert_eq!(server.count(), 0, "no request with only the first switch on");
        // the first on, the second off, a player that announces: shown, nothing asked
        let r = rig(&server, first_only, with_text(true), |_| {});
        until(context, "announced", || state_of(&r.source) == Some(LyricsState::Found));
        pump(context, Duration::from_millis(400));
        assert_eq!(server.count(), 0);
        // the first off, whatever the second holds: nothing shown, nothing asked
        let r = rig(&server, Options { lyrics: false, lyrics_search: true, ..Options::default() }, with_text(true), |_| {});
        until(context, "the song", || r.source.shown().is_some());
        pump(context, Duration::from_millis(400));
        assert!(r.source.shown().unwrap().lyrics.is_none());
        assert_eq!(server.count(), 0);
        // both on: the lookup happens for the player that announces none, and for it alone
        let r = rig(&server, on(), with_text(false), |_| {});
        until(context, "found by the service", || state_of(&r.source) == Some(LyricsState::Found));
        assert!(server.count() > 0);
    });
}
