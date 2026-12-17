//! Search and info over the AUR's interface, against the tests' own server.
mod common;

use common::*;
use koema_aur::Error;
use serde_json::json;

fn pkg(name: &str, base: &str, version: &str, maintainer: serde_json::Value) -> serde_json::Value {
    json!({"Name": name, "PackageBase": base, "Version": version, "Description": "desc\u{202E}x", "NumVotes": 12, "Popularity": 1.5,
        "Maintainer": maintainer, "OutOfDate": null, "FirstSubmitted": 1000, "LastModified": 2000, "URLPath": "/x"})
}

#[test]
fn search_and_info_are_parsed_and_bounded() {
    let (server, dir) = (Server::start(), scratch("rpc"));
    let aur = aur(&server, &dir);
    server.set(
        "/rpc/v5/search/libc%2B%2B?by=name-desc",
        Resp::json(json!({"version": 5, "type": "search", "resultcount": 3, "results": [
            pkg("libc++", "libc++", "1.0-1", json!("someone")),
            pkg("orphan", "orphan", "2:3.0-1", json!(null)),
            pkg("-evil", "x", "1-1", json!("a")),
        ]})),
    );
    let found = aur.search("libc++", &cancel()).unwrap();
    assert_eq!(found.len(), 2, "a name that could be an option is dropped");
    assert_eq!(found[0].maintainer.as_deref(), Some("someone"));
    assert_eq!(found[1].maintainer, None);
    assert_eq!(found[1].version, "2:3.0-1");
    assert_eq!((found[0].votes, found[0].first_submitted, found[0].last_modified), (12, 1000, 2000));
    assert!(found[0].description.contains("⟨U+202E⟩"), "texts are shown with marks");
    assert!(aur.search("a", &cancel()).unwrap().is_empty(), "one letter asks nothing");
    assert_eq!(server.hits().len(), 1);

    let many = (0..250).map(|i| format!("pkg{i}")).collect::<Vec<_>>();
    let names: Vec<&str> = many.iter().map(String::as_str).collect();
    let page = |from: usize, to: usize| {
        let query: Vec<String> = (from..to).map(|i| format!("arg%5B%5D=pkg{i}")).collect();
        format!("/rpc/v5/info?{}", query.join("&"))
    };
    for (a, b) in [(0, 100), (100, 200), (200, 250)] {
        server.set(&page(a, b), Resp::json(json!({"version": 5, "type": "multiinfo", "resultcount": 1, "results": [pkg(&format!("pkg{a}"), "b", "1-1", json!("m"))]})));
    }
    let info = aur.info(&names, &cancel()).unwrap();
    assert_eq!(info.len(), 3);
    assert_eq!(server.hits().len(), 4, "100 names to a request, and many in one");
    assert!(matches!(aur.info(&["ok", "--bad"], &cancel()), Err(Error::BadName)));
    assert!(matches!(aur.info(&["a/b"], &cancel()), Err(Error::BadName)));
}

#[test]
fn a_wrong_answer_is_an_error_and_a_flood_is_cut() {
    let (server, dir) = (Server::start(), scratch("rpc-bad"));
    let aur = aur(&server, &dir);
    server.set("/rpc/v5/info?arg%5B%5D=a", Resp::json(json!({"version": 5, "type": "error", "error": "Too many", "results": []})));
    assert!(matches!(aur.info(&["a"], &cancel()), Err(Error::BadAnswer)));
    server.set("/rpc/v5/info?arg%5B%5D=b", Resp::ok("not json"));
    assert!(matches!(aur.info(&["b"], &cancel()), Err(Error::BadAnswer)));
    server.set("/rpc/v5/info?arg%5B%5D=c", Resp::ok(vec![b' '; 5 * 1024 * 1024]));
    assert!(matches!(aur.info(&["c"], &cancel()), Err(Error::BadAnswer)));
    let many: Vec<_> = (0..500).map(|i| pkg(&format!("p{i}"), "b", "1-1", json!("m"))).collect();
    server.set("/rpc/v5/info?arg%5B%5D=d", Resp::json(json!({"version": 5, "type": "multiinfo", "results": many})));
    assert_eq!(aur.info(&["d"], &cancel()).unwrap().len(), 200);
    server.set("/rpc/v5/info?arg%5B%5D=e", Resp::status(503));
    assert!(matches!(aur.info(&["e"], &cancel()), Err(Error::HttpStatus(503))));
}
