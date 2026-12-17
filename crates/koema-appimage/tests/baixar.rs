//! Looking at a link and downloading, against a server the test starts (nothing leaves the machine).

mod common;

use std::{cell::Cell, fs, io::Write};

use common::{server::Resp, world::*, *};
use gio::prelude::*;
use koema_appimage::{Client, Error, Forge, Looked, Origin};
use serde_json::json;

fn look(w: &World, address: &str) -> Result<Looked, Error> {
    w.client.look(address, &w.cancel)
}

fn one(looked: Looked) -> koema_appimage::Offer {
    match looked {
        Looked::One(o) => o,
        Looked::Choose(l) => panic!("several: {l:?}"),
    }
}

#[test]
fn a_link_to_a_file_says_the_site_it_really_comes_from() {
    let w = World::new("look-file");
    let bytes = elfy("x");
    // the link is on one site, redirects to a second and then a third: the third is the site
    w.server.set(
        "/a/Tool-1.0-x86_64.AppImage",
        Resp::redirect(&w.server.url(5, "/b")),
    );
    w.server
        .set("/b", Resp::redirect(&w.server.url(6, "/files/real")));
    w.server.set(
        "/files/real",
        Resp::ok(bytes.clone()).header(
            "Content-Disposition",
            "attachment; filename=\"Real Tool.AppImage\"",
        ),
    );
    let offer = one(look(&w, &w.server.url(9, "/a/Tool-1.0-x86_64.AppImage")).unwrap());
    assert_eq!(offer.file_name, "Real Tool.AppImage");
    assert_eq!(offer.site, "127.0.0.6");
    assert_eq!(offer.size, Some(bytes.len() as u64));
    assert_eq!(offer.origin, None);
}

#[test]
fn a_project_page_gives_the_origem_and_the_file_for_this_processor() {
    let w = World::new("look-project");
    let (x64, arm, other) = (elfy("x64"), elfy("arm"), elfy("zs"));
    w.gh_release(
        "o/tool",
        "v1.2.3",
        T1,
        &[
            ("Tool-1.2.3-aarch64.AppImage", &arm),
            ("Tool-1.2.3-x86_64.AppImage", &x64),
            ("Tool-1.2.3-x86_64.AppImage.zsync", &other),
            ("notes.txt", b"x"),
        ],
        json!({}),
    );
    for address in [
        "/o/tool",
        "/o/tool/releases",
        "/o/tool/releases/latest",
        "/o/tool/releases/tag/v1.2.3",
    ] {
        let offer = one(look(&w, &w.server.url(1, address)).unwrap());
        assert_eq!(offer.file_name, "Tool-1.2.3-x86_64.AppImage", "{address}");
        assert_eq!(
            offer.origin,
            Some(Origin {
                forge: Forge::Github,
                project: "o/tool".into()
            })
        );
        assert_eq!(
            (offer.version.as_deref(), offer.tag.as_deref()),
            (Some("1.2.3"), Some("v1.2.3"))
        );
        assert_eq!(offer.digest.as_deref(), Some(sha256(&x64).as_str()));
        assert_eq!(offer.size, Some(x64.len() as u64));
        assert_eq!(offer.site, "127.0.0.4");
        assert_eq!(offer.published, Some(unix(T1)));
    }
    // a link to one file of a release is that file, whatever the processor in its name
    let offer = one(look(
        &w,
        &w.server
            .url(1, "/o/tool/releases/download/v1.2.3/Tool-1.2.3-aarch64.AppImage"),
    )
    .unwrap());
    assert_eq!(offer.file_name, "Tool-1.2.3-aarch64.AppImage");
    // nothing for this processor
    w.gh_release(
        "o/armonly",
        "v1",
        T1,
        &[
            ("A-aarch64.AppImage", &arm),
            ("A-armhf.AppImage", &arm),
            ("A-i386.AppImage", &arm),
        ],
        json!({}),
    );
    assert!(matches!(
        look(&w, &w.server.url(1, "/o/armonly")),
        Err(Error::NoFileForCpu)
    ));
    // no processor named is fine for x86-64
    w.gh_release(
        "o/plain",
        "v1",
        T1,
        &[("Plain.AppImage", &x64), ("Plain-arm64.AppImage", &arm)],
        json!({}),
    );
    assert_eq!(
        one(look(&w, &w.server.url(1, "/o/plain")).unwrap()).file_name,
        "Plain.AppImage"
    );
    // a release that is gone, and a project that is not there
    assert!(matches!(
        look(&w, &w.server.url(1, "/o/tool/releases/tag/v9")),
        Err(Error::ProjectGone)
    ));
    assert!(matches!(
        look(&w, &w.server.url(1, "/o/none")),
        Err(Error::ProjectGone)
    ));
}

#[test]
fn several_equal_candidates_are_returned_for_the_person_to_pick() {
    let w = World::new("look-several");
    let a = elfy("a");
    w.gh_release(
        "o/two",
        "v1",
        T1,
        &[("Two-x86_64.AppImage", &a), ("Two-amd64-lite.AppImage", &a)],
        json!({}),
    );
    let Looked::Choose(list) = look(&w, &w.server.url(1, "/o/two")).unwrap() else {
        panic!("a list expected")
    };
    let mut names: Vec<_> = list.iter().map(|o| o.file_name.as_str()).collect();
    names.sort();
    assert_eq!(names, ["Two-amd64-lite.AppImage", "Two-x86_64.AppImage"]);
}

#[test]
fn gitlab_and_codeberg_are_read_too() {
    let w = World::new("look-others");
    let a = elfy("a");
    let url = w.serve("G-x86_64.AppImage", &a);
    let release = |tag: &str, upcoming: bool| {
        json!({"tag_name": tag, "released_at": T1, "upcoming_release": upcoming,
        "assets": {"links": [{"name": "G-x86_64.AppImage", "url": url, "direct_asset_url": url}, {"name": "G-arm64.AppImage", "url": url}]}})
    };
    w.server.set(
        "/api/gl/projects/grp%2Fsub%2Fproj/releases?per_page=10",
        Resp::json(json!([release("v9", true), release("v8", false)])),
    );
    let looked = look(&w, &w.server.url(2, "/grp/sub/proj/-/releases"));
    let offer = one(looked.unwrap());
    assert_eq!(offer.tag.as_deref(), Some("v8"), "an upcoming release is skipped");
    assert_eq!(
        offer.origin,
        Some(Origin {
            forge: Forge::Gitlab,
            project: "grp/sub/proj".into()
        })
    );
    assert_eq!(
        offer.size,
        Some(a.len() as u64),
        "the size comes from the file's own answer"
    );

    let cb = json!({"tag_name": "v3", "published_at": "2026-01-01T03:00:00+01:00", "draft": false, "prerelease": false,
        "assets": [{"name": "C-amd64.AppImage", "size": a.len(), "browser_download_url": url}]});
    w.server.set("/api/cb/repos/o/c/releases/tags/v3", Resp::json(cb));
    let offer = one(look(&w, &w.server.url(3, "/o/c/releases/download/v3/C-amd64.AppImage")).unwrap());
    assert_eq!(offer.origin.unwrap().forge, Forge::Codeberg);
    assert_eq!(offer.published, Some(unix("2026-01-01T02:00:00Z")));
}

#[test]
fn addresses_that_must_not_be_followed_are_refused_before_any_request() {
    let c = Client::new();
    let cancel = gio::Cancellable::new();
    for (address, expected) in [
        ("http://example.org/a.AppImage", "NotHttps"),
        ("ftp://example.org/a.AppImage", "NotHttps"),
        ("file:///etc/passwd", "NotHttps"),
        ("https://user:secret\u{40}example.org/a.AppImage", "BadAddress"),
        ("https://user\u{40}example.org/a.AppImage", "BadAddress"),
        ("https://localhost/a.AppImage", "PrivateAddress"),
        ("https://127.0.0.1/a.AppImage", "PrivateAddress"),
        ("https://[::1]/a.AppImage", "PrivateAddress"),
        ("https://192.168.1.1/a.AppImage", "PrivateAddress"),
        ("https://10.0.0.5/a.AppImage", "PrivateAddress"),
        ("https://172.16.0.1/a.AppImage", "PrivateAddress"),
        ("https://169.254.169.254/a.AppImage", "PrivateAddress"),
        ("https://[::ffff:127.0.0.1]/a.AppImage", "PrivateAddress"),
        ("https://0.0.0.0/a", "PrivateAddress"),
        ("not an address", "BadAddress"),
    ] {
        let why = c.look(address, &cancel).expect_err(address);
        assert_eq!(
            format!("{why:?}").split(['(', ' ']).next().unwrap(),
            expected,
            "{address}: {why:?}"
        );
    }
}

#[test]
fn a_redirect_is_judged_like_the_first_address() {
    let w = World::new("look-redirects");
    for (to, expected) in [
        ("http://example.org/x", "NotHttps"),
        ("http://localhost:1/x", "NotHttps"),
        ("https://localhost/x", "PrivateAddress"),
        ("https://192.168.0.1/x", "PrivateAddress"),
        ("https://user:pw\u{40}example.org/x", "BadAddress"),
    ] {
        w.server.set("/r", Resp::redirect(to));
        let why = look(&w, &w.server.url(9, "/r")).expect_err(to);
        assert_eq!(
            format!("{why:?}").split(['(', ' ']).next().unwrap(),
            expected,
            "{to}: {why:?}"
        );
    }
    // five hops are fine, a sixth is not
    for i in 0..8 {
        w.server.set(
            &format!("/h{i}"),
            Resp::redirect(&w.server.url(9, &format!("/h{}", i + 1))),
        );
    }
    w.server.set("/h8", Resp::ok(elfy("x")));
    assert!(matches!(
        look(&w, &w.server.url(9, "/h0")),
        Err(Error::TooManyRedirects)
    ));
    w.server.set("/h5", Resp::ok(elfy("x")));
    assert!(look(&w, &w.server.url(9, "/h0")).is_ok());
}

#[test]
fn a_rate_limit_says_when_it_ends() {
    let w = World::new("limit");
    let at = glib::real_time() / 1_000_000 + 1800;
    w.server.set(
        "/api/gh/repos/o/lim/releases/latest",
        Resp::status(403)
            .header("X-RateLimit-Remaining", "0")
            .header("X-RateLimit-Reset", &at.to_string()),
    );
    let why = look(&w, &w.server.url(1, "/o/lim")).unwrap_err();
    assert!(matches!(why, Error::RateLimited(Some(t)) if t == at), "{why:?}");
    assert!(
        why.to_string().contains(':'),
        "the hour is in the sentence: {why}"
    );
}

fn offer_for(
    w: &World,
    name: &str,
    bytes: &[u8],
    size: Option<u64>,
    digest: Option<String>,
) -> koema_appimage::Offer {
    let url = w.serve(name, bytes);
    koema_appimage::Offer {
        file_name: name.into(),
        url,
        site: String::new(),
        size,
        version: None,
        origin: None,
        digest,
        tag: None,
        published: None,
    }
}

#[test]
fn a_download_goes_to_a_private_folder_with_progress_and_checks() {
    let w = World::new("download");
    let bytes = vec![7u8; 3 << 20];
    let seen = Cell::new(0u64);
    let offer = offer_for(
        &w,
        "Big.AppImage",
        &bytes,
        Some(bytes.len() as u64),
        Some(sha256(&bytes)),
    );
    let down = w
        .client
        .download(
            &w.store,
            &offer,
            &|got, total| {
                assert_eq!(total, Some(bytes.len() as u64));
                seen.set(got);
            },
            &w.cancel,
        )
        .unwrap();
    assert_eq!(seen.get(), bytes.len() as u64);
    assert_eq!(fs::read(&down.path).unwrap(), bytes);
    assert_eq!(down.sha256, sha256(&bytes));
    let mode =
        std::os::unix::fs::PermissionsExt::mode(&fs::metadata(w.store.incoming()).unwrap().permissions());
    assert_eq!(mode & 0o777, 0o700);

    // announced bigger than what comes, smaller than what comes, and a wrong sum
    let n = bytes.len() as u64;
    for (name, size, digest, expected) in [
        ("Short.AppImage", Some(n + 10), None, "BodyTooShort"),
        ("Long.AppImage", Some(n - 10), None, "BodyTooLong"),
        ("Sum.AppImage", Some(n), Some("0".repeat(64)), "DigestDiffers"),
        ("Huge.AppImage", Some(u64::MAX / 2), None, "TooLarge"),
    ] {
        let offer = offer_for(&w, name, &bytes, size, digest);
        let why = w
            .client
            .download(&w.store, &offer, &|_, _| {}, &w.cancel)
            .unwrap_err();
        assert_eq!(format!("{why:?}"), expected, "{name}");
    }
    let left: Vec<_> = fs::read_dir(w.store.incoming())
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(left.len(), 1, "only the good one stays: {left:?}");
}

#[test]
fn a_download_with_no_announced_size_stops_at_what_comes_and_can_be_cancelled() {
    let w = World::new("download-cancel");
    let bytes = vec![1u8; 2 << 20];
    let mut offer = offer_for(&w, "NoSize.AppImage", &bytes, None, None);
    // no size in the offer: the answer's own length is the announcement
    assert_eq!(
        w.client
            .download(&w.store, &offer, &|_, _| {}, &w.cancel)
            .unwrap()
            .size,
        bytes.len() as u64
    );
    offer = offer_for(&w, "Cancel.AppImage", &bytes, Some(bytes.len() as u64), None);
    let cancel = gio::Cancellable::new();
    let why = w
        .client
        .download(&w.store, &offer, &|_, _| cancel.cancel(), &cancel)
        .unwrap_err();
    assert!(matches!(why, Error::Cancelled), "{why:?}");
    let parts = fs::read_dir(w.store.incoming())
        .unwrap()
        .filter(|e| {
            e.as_ref()
                .unwrap()
                .path()
                .extension()
                .is_some_and(|x| x == "part")
        })
        .count();
    assert_eq!(parts, 0);
}

#[test]
fn the_leftovers_of_a_crash_are_cleaned_but_a_running_download_is_not() {
    let w = World::new("download-clean");
    let incoming = w.store.incoming();
    fs::create_dir_all(&incoming).unwrap();
    let crashed = incoming.join("old-1-2.part");
    fs::File::create(&crashed).unwrap().write_all(b"half").unwrap();
    let running = incoming.join("live-3-4.part");
    let held = fs::File::create(&running).unwrap();
    held.lock().unwrap();
    w.store.clean_incoming();
    assert!(!crashed.exists());
    assert!(running.exists(), "a download that holds its lock is left alone");
}

#[test]
fn a_signed_address_arrives_byte_for_byte_after_a_redirect() {
    let w = World::new("look-signed");
    let query = "X-Sig=a%2Bb%2Fc%3Dd%20e&plus=%2B&n=1";
    w.server.set(
        "/start",
        Resp::redirect(&w.server.url(7, &format!("/signed/Tool-x86_64.AppImage?{query}"))),
    );
    // the server knows only the raw address: a decoded and encoded again one is a 404
    w.server.set(
        &format!("/signed/Tool-x86_64.AppImage?{query}"),
        Resp::ok(elfy("signed")),
    );
    let offer = one(look(&w, &w.server.url(9, "/start")).unwrap());
    assert_eq!(offer.file_name, "Tool-x86_64.AppImage");
    assert_eq!(offer.site, "127.0.0.7");
    // and the download of it
    let again = w.client.download(&w.store, &offer, &|_, _| {}, &w.cancel);
    assert!(again.is_ok(), "{again:?}");
}

#[test]
fn what_is_not_an_appimage_is_not_offered() {
    let w = World::new("look-magic");
    let mut zip = b"PK\x03\x04".to_vec();
    zip.resize(200, 0);
    for (name, body) in [
        ("page", b"<!doctype html><html><body>hello</body></html>".to_vec()),
        ("empty", vec![]),
        ("zip", zip),
        ("short", b"\x7fELF".to_vec()),
        ("elf", {
            let mut b = elfy("x");
            b[8..11].copy_from_slice(b"XYZ");
            b
        }),
    ] {
        w.server.set(&format!("/files/{name}"), Resp::ok(body.clone()));
        assert!(
            matches!(
                look(&w, &w.server.url(9, &format!("/files/{name}"))),
                Err(Error::NotAppImage)
            ),
            "{name}"
        );
        // the file of a forge as well
        w.server.set(&format!("/dl/{name}.AppImage"), Resp::ok(body));
        let release = json!({"tag_name": "v1", "published_at": T1, "assets": [{"name": format!("{name}.AppImage"), "size": 5, "browser_download_url": w.server.url(4, &format!("/dl/{name}.AppImage"))}]});
        w.server.set(
            &format!("/api/gh/repos/o/{name}/releases/latest"),
            Resp::json(release),
        );
        assert!(
            matches!(
                look(&w, &w.server.url(1, &format!("/o/{name}"))),
                Err(Error::NotAppImage)
            ),
            "forge {name}"
        );
    }
    // type 1 is an AppImage too
    let mut one_ = elfy("x");
    one_[10] = 1;
    w.server.set("/files/type1", Resp::ok(one_));
    assert!(look(&w, &w.server.url(9, "/files/type1")).is_ok());
}

/// Firefox gives the Extensão da Loja only the storage address a GitHub download ends in.
#[test]
fn githubs_storage_address_leads_back_to_the_project() {
    let w = World::new("look-storage");
    let (old, new) = (elfy("the old one"), elfy("new"));
    // every version's file has the same name: the size tells them apart
    let release = |tag: &str, bytes: &[u8]| {
        json!({"tag_name": tag, "published_at": T1, "prerelease": false,
               "assets": [{"name": "Tool x86_64.AppImage", "size": bytes.len(),
                           "browser_download_url": w.server.url(4, &format!("/dl/{tag}"))}]})
    };
    // a rolling pre-release with the same file as v1, listed first
    let mut rolling = release("continuous", &old);
    rolling["prerelease"] = json!(true);
    w.server.set("/dl/v2", Resp::ok(new.clone()));
    w.server.set("/dl/v1", Resp::ok(old.clone()));
    w.server.set(
        "/api/gh/repositories/77",
        Resp::json(json!({"id": 77, "full_name": "o/tool"})),
    );
    w.server.set(
        "/api/gh/repos/o/tool/releases?per_page=30",
        Resp::json(json!([rolling, release("v2", &new), release("v1", &old)])),
    );
    let signed = |number: &str, bytes: &[u8]| {
        let path = format!(
            "/github-production-release-asset/{number}/4a4b?sig=a%2Bb&rscd=attachment%3B+filename%3DTool%20x86_64.AppImage&rsct=x"
        );
        w.server.set(&path, Resp::ok(bytes.to_vec()));
        w.server.url(7, &path)
    };
    let offer = one(look(&w, &signed("77", &old)).unwrap());
    assert_eq!(offer.tag.as_deref(), Some("v1"), "the one with the same size");
    assert_eq!(offer.url, w.server.url(4, "/dl/v1"), "the project's own address");
    assert_eq!(offer.origin.unwrap().project, "o/tool");

    // a file of no release, a project the forge does not know: a file with no Origem, not an error
    let odd = elfy("of no release at all");
    for address in [signed("77", &odd), signed("78", &old)] {
        let offer = one(look(&w, &address).unwrap());
        assert_eq!((offer.origin, offer.url), (None, address));
    }
    // the same path on a host that is not GitHub's storage means nothing
    let address = signed("77", &old).replace("127.0.0.7", "127.0.0.9");
    assert_eq!(one(look(&w, &address).unwrap()).origin, None);
}
