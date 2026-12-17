//! Flathub's statistics against a server of the test's own.

mod server;

use std::{path::PathBuf, time::{Duration, SystemTime}};

use koema_loja::{
    stats::{self, Stats},
    web::Error,
};
use serde_json::json;
use server::{Reply, Server};

fn folder(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("loja-stats-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn stats(server: &Server) -> Stats {
    Stats::new(server.client()).at(&server.address)
}

fn cancel() -> gio::Cancellable {
    gio::Cancellable::new()
}

#[test]
fn the_downloads_of_an_app_ask_for_its_id_and_nothing_else() {
    let server = Server::start();
    server.set(
        "GET /stats/org.gimp.GIMP?days=1",
        Reply::json(json!({"installs_total": 4003023, "installs_last_month": 52679, "installs_last_7_days": 11212,
            "installs_per_country": {"BR": 150836}, "id": "org.gimp.GIMP"})),
    );
    let got = stats(&server).downloads("org.gimp.GIMP.desktop", &cancel()).unwrap();
    assert_eq!((got.total, got.last_month, got.last_week), (4_003_023, 52_679, 11_212));
    let sent = &server.requests()[0];
    assert_eq!((sent.method.as_str(), sent.path.as_str()), ("GET", "/stats/org.gimp.GIMP?days=1"));
    assert!(sent.body.is_empty() && sent.head.contains("koema-loja") && !sent.head.contains("koema-loja/") && !sent.head.contains("cookie"), "{:?}", sent.head);
    // ids that are not ids are not asked
    for bad in ["", "../x", "a/b", "a?b", "a b", "é"] {
        assert!(matches!(stats(&server).downloads(bad, &cancel()), Err(Error::BadId)), "{bad}");
    }
    assert_eq!(server.count(), 1);
}

#[test]
fn what_the_answer_gets_wrong_is_not_believed() {
    let server = Server::start();
    let ask = |body: serde_json::Value| {
        server.set("GET /stats/a.b.C?days=1", Reply::json(body));
        stats(&server).downloads("a.b.C", &cancel())
    };
    assert!(matches!(ask(json!({"installs_last_month": 3})), Err(Error::BadAnswer)));
    assert!(matches!(ask(json!({"installs_total": -1})), Err(Error::BadAnswer)));
    assert!(matches!(ask(json!({"installs_total": "many"})), Err(Error::BadAnswer)));
    assert!(matches!(ask(json!({"installs_total": 1e30})), Err(Error::BadAnswer)));
    assert!(matches!(ask(json!([1])), Err(Error::BadAnswer)));
    let odd = ask(json!({"installs_total": 5, "installs_last_month": -4, "installs_last_7_days": 1e30})).unwrap();
    assert_eq!((odd.total, odd.last_month, odd.last_week), (5, 0, 0));
    server.set("GET /stats/a.b.C?days=1", Reply::Body(404, Vec::new()));
    assert!(stats(&server).downloads("a.b.C", &cancel()).is_err());
    server.set("GET /stats/a.b.C?days=1", Reply::Endless);
    assert!(matches!(stats(&server).downloads("a.b.C", &cancel()), Err(Error::Net(koema_appimage::Error::BadAnswer))));
}

#[test]
fn the_most_used_are_asked_once_a_day_and_kept() {
    let server = Server::start();
    let hit = |id: &str| json!({"app_id": id, "installs_last_month": 5, "description": "texto"});
    server.set(
        "GET /collection/popular?page=1&per_page=5",
        Reply::json(json!({"hits": [hit("org.mozilla.firefox"), hit("../x"), hit("org.mozilla.firefox"), hit("com.valvesoftware.Steam"), {"name": "no id"}, hit("")]})),
    );
    let cache = folder("popular");
    assert!(stats::popular_cached(&cache).is_none());
    let ids = stats(&server).popular(&cache, 5, &cancel()).unwrap();
    assert_eq!(ids, ["org.mozilla.firefox", "com.valvesoftware.Steam"]);
    // a second call the same day does not ask; and it is read with no server
    assert_eq!(stats(&server).popular(&cache, 5, &cancel()).unwrap(), ids);
    assert_eq!(server.count(), 1);
    assert_eq!(server.requests()[0].path, "/collection/popular?page=1&per_page=5");
    drop(server);
    assert_eq!(stats::popular_cached(&cache).unwrap(), ids);

    // a day later it is asked again, and if that fails the old list stays
    let file = cache.join("flathub-popular.json");
    let old = SystemTime::now() - Duration::from_secs(25 * 3600);
    std::fs::File::options().write(true).open(&file).unwrap().set_modified(old).unwrap();
    let server = Server::start();
    server.set("GET /collection/popular?page=1&per_page=5", Reply::Body(500, Vec::new()));
    assert!(stats(&server).popular(&cache, 5, &cancel()).is_err());
    assert_eq!(stats::popular_cached(&cache).unwrap(), ids);
    // the number asked is bounded
    server.set("GET /collection/popular?page=1&per_page=100", Reply::json(json!({"hits": []})));
    assert!(stats(&server).popular(&cache, 5000, &cancel()).unwrap().is_empty());
    server.set("GET /collection/popular?page=1&per_page=1", Reply::json(json!({"detail": "Bad Request"})));
    let other = folder("popular-bad");
    assert!(matches!(stats(&server).popular(&other, 0, &cancel()), Err(Error::BadAnswer)));
    assert!(stats::popular_cached(&other).is_none());
}

#[test]
fn the_flathub_address_is_the_real_one_and_https() {
    assert_eq!(stats::BASE, "https://flathub.org/api/v2");
}
