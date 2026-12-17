//! ODRS: the ratings file, the reviews, a review sent and a vote, against a server of the test's
//! own. What the test checks above all is what is sent.

mod server;

use std::{
    path::PathBuf,
    time::{Duration, SystemTime},
};

use gio::prelude::*;
use koema_loja::{
    odrs::{self, Draft, Odrs, Ratings, Vote},
    web::Error,
};
use serde_json::json;
use server::{Reply, Server};

fn folder(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("loja-odrs-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn odrs(server: &Server) -> Odrs {
    Odrs::new(server.client(), "pt_BR").at(&server.address)
}

fn cancel() -> gio::Cancellable {
    gio::Cancellable::new()
}

fn review(id: u64, rating: u64, summary: &str, text: &str) -> serde_json::Value {
    json!({"review_id": id, "app_id": "org.x.App", "rating": rating, "summary": summary, "description": text,
        "karma_up": 1, "karma_down": 0, "reported": 0, "user_display": "Ana", "version": "1.0", "distro": "Arch",
        "locale": "pt_BR", "date_created": 1700000000.5, "user_hash": "d".repeat(40), "user_skey": "a".repeat(40)})
}

#[test]
fn the_ratings_give_the_average_and_the_count_and_ignore_what_is_absurd() {
    let file = json!({
        "org.gimp.GIMP": {"star0": 0, "star1": 1, "star2": 0, "star3": 1, "star4": 2, "star5": 4, "total": 8},
        "old.desktop": {"star0": 1, "star1": 0, "star2": 0, "star3": 0, "star4": 0, "star5": 1, "total": 2},
        "absurd": {"star5": 100000000000000u64},
        "negative": {"star5": -3},
        "text": {"star5": "many"},
        "none": {"star1": 0},
        "not an id/..": {"star5": 3},
        "": {"star5": 3},
        "missing.some": {"star5": 3}
    });
    let ratings = Ratings::parse(file.to_string().as_bytes()).unwrap();
    let gimp = ratings.of("org.gimp.GIMP").unwrap();
    assert_eq!(gimp.count, 8);
    assert_eq!(gimp.stars, [1, 0, 1, 2, 4]);
    assert!((gimp.average - 4.0).abs() < 1e-6, "{gimp:?}");
    // star0 is worth one star, and the id is found with or without `.desktop`
    let old = ratings.of("old").unwrap();
    assert_eq!((old.count, old.average), (2, 3.0));
    assert_eq!(old.stars, [1, 0, 0, 0, 1]);
    assert_eq!(ratings.of("old.desktop"), ratings.of("old"));
    assert_eq!(ratings.of("org.gimp.GIMP.desktop"), Some(gimp));
    assert_eq!(ratings.of("missing.some").unwrap().average, 5.0);
    for bad in ["absurd", "negative", "text", "none", "not an id/..", "", "nobody.at.all"] {
        assert_eq!(ratings.of(bad), None, "{bad}");
    }
    assert_eq!(ratings.len(), 3);
    // not an object, not JSON, too big
    assert!(Ratings::parse(b"[1,2]").is_err());
    assert!(Ratings::parse(b"{\"a\": ").is_err());
    assert!(Ratings::parse(&vec![b' '; odrs::MAX_RATINGS_BYTES + 1]).is_err());
}

#[test]
fn the_ratings_file_is_fetched_at_most_once_a_day_kept_and_read_offline() {
    let server = Server::start();
    let body = json!({"org.a.App": {"star5": 3, "total": 3}});
    server.set("GET /ratings", Reply::json(body));
    let cache = folder("ratings");
    assert!(Ratings::cached(&cache).is_none());
    assert!(Ratings::refresh(&odrs(&server), &cache, &cancel()).unwrap());
    assert!(!Ratings::refresh(&odrs(&server), &cache, &cancel()).unwrap());
    assert_eq!(server.count(), 1);
    let request = &server.requests()[0];
    assert_eq!((request.method.as_str(), request.path.as_str()), ("GET", "/ratings"));
    assert!(request.body.is_empty() && request.head.contains("koema-loja") && !request.head.contains("koema-loja/"), "{request:?}");
    assert!(!request.head.contains("cookie"));
    // read with no server at all
    drop(server);
    assert_eq!(Ratings::cached(&cache).unwrap().of("org.a.App").unwrap().count, 3);

    // a day later it is asked again; if the server then fails, the old file stays
    let file = cache.join("odrs-ratings.json");
    let old = SystemTime::now() - Duration::from_secs(25 * 3600);
    std::fs::File::options().write(true).open(&file).unwrap().set_modified(old).unwrap();
    let server = Server::start();
    server.set("GET /ratings", Reply::Body(500, b"no".to_vec()));
    assert!(Ratings::refresh(&odrs(&server), &cache, &cancel()).is_err());
    assert_eq!(Ratings::cached(&cache).unwrap().len(), 1);
    // garbage is not kept over the good file
    server.set("GET /ratings", Reply::Body(200, b"<html>captive portal</html>".to_vec()));
    assert!(Ratings::refresh(&odrs(&server), &cache, &cancel()).is_err());
    assert_eq!(Ratings::cached(&cache).unwrap().len(), 1);
    assert_eq!(server.count(), 2);
}

#[test]
fn the_reviews_are_asked_with_the_least_and_nothing_that_says_who_asks() {
    let server = Server::start();
    server.set("POST /fetch", Reply::json(json!([review(7, 100, "Ótimo", "Funciona bem")])));
    let reviews = odrs(&server).reviews("org.x.App.desktop", "1.2", &cancel()).unwrap();
    assert_eq!(reviews.len(), 1);
    let sent = &server.requests()[0];
    assert!(sent.head.contains("koema-loja") && !sent.head.contains("koema-loja/") && sent.head.contains("application/json"), "{:?}", sent.head);
    assert_eq!(sent.json(), json!({"app_id": "org.x.App", "locale": "pt_BR", "distro": "KoemaOS", "version": "1.2", "limit": 20}));
    // a version that says nothing is `unknown`, because the service refuses an empty one
    odrs(&server).reviews("org.x.App", "", &cancel()).unwrap();
    assert_eq!(server.requests()[1].json()["version"], "unknown");
    // an id that is not one is not sent
    for bad in ["", "a b", "../x", "x/y", "é"] {
        assert!(matches!(odrs(&server).reviews(bad, "1", &cancel()), Err(Error::BadId)), "{bad}");
    }
    assert_eq!(server.count(), 2);
    // a locale that is not one becomes `en`
    let odd = Odrs::new(server.client(), "pt_BR\"; drop").at(&server.address);
    odd.reviews("org.x.App", "1", &cancel()).unwrap();
    assert_eq!(server.requests()[2].json()["locale"], "en");
}

#[test]
fn a_stranger_s_reviews_are_plain_cut_and_the_bad_ones_are_hidden() {
    let long = "palavra ".repeat(1000);
    let items = vec![
        review(1, 80, "<b>Bom</b> <script>alert(1)</script>app", "Linha um\nLinha <i>dois</i>\n\n\nlinha&amp;três \u{202e}evil\u{200b}\u{0007}"),
        json!({"review_id": 2, "rating": 100, "summary": "Reportado", "description": "x", "reported": 2}),
        json!({"review_id": 3, "rating": 100, "summary": "Mal votado", "description": "x", "karma_up": 1, "karma_down": 2}),
        json!({"review_id": 4, "rating": 0, "summary": "Zero", "description": "x"}),
        json!({"review_id": 5, "rating": 101, "summary": "Cem e um", "description": "x"}),
        json!({"rating": 100, "summary": "Sem id", "description": "x"}),
        json!({"review_id": 6, "rating": "five", "summary": "Texto", "description": "x"}),
        json!({"review_id": 8, "rating": 60, "summary": "<>", "description": "<a href=x>"}),
        json!({"review_id": 9, "rating": 20, "summary": long, "description": long, "user_display": "Unknown", "date_created": -5, "version": "v\u{2066}1"}),
        // the placeholder an identified reader gets: no review, only a key
        json!({"app_id": "org.x.App", "score": 0, "user_hash": "a".repeat(40), "user_skey": "b".repeat(40)}),
        json!(5), json!(null), json!("x"),
    ];
    let fetched = odrs::parse_reviews(serde_json::to_vec(&items).unwrap().as_slice()).unwrap();
    let ids: Vec<u64> = fetched.reviews.iter().map(|r| r.id).collect();
    assert_eq!(ids, [1, 9]);
    let one = &fetched.reviews[0];
    assert_eq!(one.stars, 4);
    assert_eq!(one.summary, "Bom alert(1)app");
    assert!(!one.text.contains(['<', '>', '\u{202e}', '\u{200b}', '\u{7}']), "{:?}", one.text);
    assert_eq!(one.text, "Linha um\nLinha dois\nlinha&amp;três evil");
    assert_eq!(one.author.as_deref(), Some("Ana"));
    assert_eq!(one.distro, "Arch");
    assert_eq!(one.when, Some(1_700_000_000));
    let two = &fetched.reviews[1];
    assert_eq!((two.stars, two.author.clone(), two.when), (1, None, None));
    assert!(two.summary.chars().count() <= odrs::MAX_SUMMARY && two.summary.ends_with('…'));
    assert!(two.text.chars().count() <= odrs::MAX_DESCRIPTION);
    assert_eq!(two.version, "v1");
    // too many reviews: cut
    let many: Vec<_> = (1..=500).map(|n| review(n, 100, "ok", "ok")).collect();
    assert_eq!(odrs::parse_reviews(&serde_json::to_vec(&many).unwrap()).unwrap().reviews.len(), odrs::LIMIT);
    // not a list
    assert!(odrs::parse_reviews(b"{\"success\": false}").is_err());
    assert!(odrs::parse_reviews(b"[").is_err());
    assert!(odrs::parse_reviews(&vec![b' '; odrs::MAX_ANSWER_BYTES + 1]).is_err());
}

#[test]
fn a_five_megabyte_review_is_cut_and_an_answer_that_never_ends_is_refused() {
    let big = "a".repeat(5 * 1024 * 1024);
    let one = serde_json::to_vec(&json!([review(1, 100, "Título", &big)])).unwrap();
    // over the limit of an answer: refused, not read
    assert!(odrs::parse_reviews(&one).is_err());
    // inside it, 1 MB of text is cut to what is shown
    let text = "b ".repeat(500_000);
    let one = serde_json::to_vec(&json!([review(1, 100, "Título", &text)])).unwrap();
    let fetched = odrs::parse_reviews(&one).unwrap();
    assert!(fetched.reviews[0].text.chars().count() <= odrs::MAX_DESCRIPTION);

    let server = Server::start();
    server.set("POST /fetch", Reply::Endless);
    let started = std::time::Instant::now();
    assert!(matches!(odrs(&server).reviews("org.x.App", "1", &cancel()), Err(Error::Net(koema_appimage::Error::BadAnswer))));
    assert!(started.elapsed() < Duration::from_secs(20));
}

#[test]
fn a_slow_answer_gives_up_and_a_cancelled_one_stops() {
    let server = Server::start();
    server.set("POST /fetch", Reply::Dribble);
    let slow = Odrs::new(server.client().with_deadline(Duration::from_secs(1)), "en").at(&server.address);
    let started = std::time::Instant::now();
    assert!(matches!(slow.reviews("org.x.App", "1", &cancel()), Err(Error::Net(koema_appimage::Error::Offline))));
    assert!(started.elapsed() < Duration::from_secs(6));

    let stop = cancel();
    let from = stop.clone();
    let thread = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(400));
        from.cancel();
    });
    let started = std::time::Instant::now();
    let result = odrs(&server).reviews("org.x.App", "1", &stop);
    thread.join().unwrap();
    assert!(matches!(result, Err(Error::Net(koema_appimage::Error::Cancelled))), "{result:?}");
    assert!(started.elapsed() < Duration::from_secs(6));
}

#[test]
fn the_hash_is_random_made_once_private_and_not_of_the_person() {
    let one = folder("hash-one");
    let two = folder("hash-two");
    let hash = odrs::user_hash(&one).unwrap();
    assert_eq!(hash.len(), 40);
    assert!(hash.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')));
    assert_eq!(odrs::user_hash(&one).unwrap(), hash);
    assert_ne!(odrs::user_hash(&two).unwrap(), hash);
    let mode = std::os::unix::fs::MetadataExt::mode(&std::fs::metadata(one.join("odrs-user")).unwrap());
    assert_eq!(mode & 0o777, 0o600);
    // a damaged file is made again, never used
    std::fs::write(one.join("odrs-user"), "not a hash").unwrap();
    let again = odrs::user_hash(&one).unwrap();
    assert_eq!(again.len(), 40);
    assert_ne!(again, hash);
    // nothing of the user or the machine is in it
    let name = std::env::var("USER").unwrap_or_default();
    assert!(name.is_empty() || !std::fs::read_to_string(one.join("odrs-user")).unwrap().contains(&name));
}

#[test]
fn a_review_is_sent_with_what_the_service_asks_and_the_name_typed_if_any() {
    let server = Server::start();
    server.set("POST /submit", Reply::json(json!({"success": true, "review_id": 42})));
    let state = folder("submit");
    let draft = Draft { stars: 5, summary: "  Muito <b>bom</b>  ".into(), text: "Gostei\u{202e} muito <3.\nVolto a usar".into(), name: String::new() };
    let id = odrs(&server).submit("org.x.App.desktop", "2.0+git", &draft, &state, &cancel()).unwrap();
    assert_eq!(id, 42);
    let sent = server.requests()[0].json();
    let hash = odrs::user_hash(&state).unwrap();
    assert_eq!(
        sent,
        json!({"app_id": "org.x.App", "locale": "pt_BR", "distro": "KoemaOS", "version": "2.0+git", "rating": 100,
            "summary": "Muito bom", "description": "Gostei muito 3.\nVolto a usar", "user_hash": hash, "user_display": "Unknown"})
    );
    let fields = sent.as_object().unwrap().len();
    assert_eq!(fields, 9);

    // a name typed goes as it is, cleaned and cut; none goes as the service's own "no name"
    let named = Draft { name: "  Ana <b>Maria</b>\u{202e} ".into(), ..draft.clone() };
    odrs(&server).submit("org.x.App", "2.0", &named, &state, &cancel()).unwrap();
    assert_eq!(server.requests().last().unwrap().json()["user_display"], "Ana Maria");
    let long = Draft { name: "n".repeat(100), ..draft.clone() };
    odrs(&server).submit("org.x.App", "2.0", &long, &state, &cancel()).unwrap();
    assert_eq!(server.requests().last().unwrap().json()["user_display"].as_str().unwrap().chars().count(), odrs::MAX_NAME);

    // refused before it is sent: nothing leaves
    let before = server.count();
    let draft = |stars, summary: &str, text: &str| Draft { stars, summary: summary.into(), text: text.into(), name: String::new() };
    let send = |d: &Draft| odrs(&server).submit("org.x.App", "1", d, &state, &cancel());
    assert!(matches!(send(&draft(0, "ok", "ok ok")), Err(Error::BadRating)));
    assert!(matches!(send(&draft(6, "ok", "ok ok")), Err(Error::BadRating)));
    assert!(matches!(send(&draft(3, "a", "ok ok")), Err(Error::BadSummary)));
    assert!(matches!(send(&draft(3, &"x".repeat(71), "ok ok")), Err(Error::BadSummary)));
    assert!(matches!(send(&draft(3, "<>", "ok ok")), Err(Error::BadSummary)));
    assert!(matches!(send(&draft(3, "ok", "")), Err(Error::BadDescription)));
    assert!(matches!(send(&draft(3, "ok", &"x".repeat(3001))), Err(Error::BadDescription)));
    assert!(matches!(odrs(&server).submit("a b", "1", &draft(3, "ok", "ok ok"), &state, &cancel()), Err(Error::BadId)));
    assert_eq!(server.count(), before);
    // 70 and 3000 are fine
    send(&draft(1, &"x".repeat(70), &"y".repeat(3000))).unwrap();
    assert_eq!(server.requests().last().unwrap().json()["rating"], 20);

    // the service says no: its words, cleaned
    server.set("POST /submit", Reply::Body(400, serde_json::to_vec(&json!({"success": false, "msg": "already reviewed this app <b>\u{202e}"})).unwrap()));
    match send(&draft(3, "ok", "ok ok")) {
        Err(Error::Refused(why)) => assert_eq!(why, "already reviewed this app"),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_vote_first_gets_the_key_the_service_gives_the_hash_and_then_votes() {
    let server = Server::start();
    let skey = "c".repeat(40);
    let mut item = review(7, 100, "Ótimo", "ok ok");
    item["user_skey"] = skey.clone().into();
    server.set("POST /fetch", Reply::json(json!([item])));
    for path in ["upvote", "downvote", "report"] {
        server.set(&format!("POST /{path}"), Reply::json(json!({"success": true, "msg": "voted"})));
    }
    let state = folder("vote");
    let hash = odrs::user_hash(&state).unwrap();
    for (vote, path) in [(Vote::Useful, "upvote"), (Vote::NotUseful, "downvote"), (Vote::Report, "report")] {
        odrs(&server).vote("org.x.App", "1.0", 7, vote, &state, &cancel()).unwrap();
        let requests = server.requests();
        let (fetch, voted) = (&requests[requests.len() - 2], &requests[requests.len() - 1]);
        assert_eq!(fetch.path, "/fetch");
        assert_eq!(fetch.json()["user_hash"], hash.as_str());
        assert_eq!(fetch.json()["limit"], 1);
        assert_eq!(voted.path, format!("/{path}"));
        assert_eq!(voted.json(), json!({"review_id": 7, "app_id": "org.x.App", "user_hash": hash, "user_skey": skey}));
    }
    // no key in the answer: nothing is voted
    server.set("POST /fetch", Reply::json(json!([review(7, 100, "a", "b")])));
    let mut no_key = review(7, 100, "a", "b");
    no_key.as_object_mut().unwrap().remove("user_skey");
    server.set("POST /fetch", Reply::json(json!([no_key])));
    let before = server.count();
    assert!(odrs(&server).vote("org.x.App", "1.0", 7, Vote::Useful, &state, &cancel()).is_err());
    assert_eq!(server.count(), before + 1);
    // a key that is not a key is not used
    let mut odd = review(7, 100, "a", "b");
    odd["user_skey"] = "x\"; drop".into();
    server.set("POST /fetch", Reply::json(json!([odd])));
    assert!(odrs(&server).vote("org.x.App", "1.0", 7, Vote::Useful, &state, &cancel()).is_err());
    // the service says no
    let mut item = review(7, 100, "a", "b");
    item["user_skey"] = skey.into();
    server.set("POST /fetch", Reply::json(json!([item])));
    server.set("POST /upvote", Reply::Body(400, serde_json::to_vec(&json!({"success": false, "msg": "already voted on this app"})).unwrap()));
    assert!(matches!(odrs(&server).vote("org.x.App", "1.0", 7, Vote::Useful, &state, &cancel()), Err(Error::Refused(_))));
}

#[test]
fn the_program_never_points_at_a_real_server_in_a_test() {
    // `Odrs::new` alone is the real service; the tests only ever make it through `odrs()` above
    assert_eq!(odrs::BASE, "https://odrs.gnome.org/1.0/reviews/api");
    assert!(odrs::BASE.starts_with("https://"));
}
