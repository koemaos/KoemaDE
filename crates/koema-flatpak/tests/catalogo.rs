//! The AppStream files of a remote, and what `koema_loja::catalog` makes of what Flathub gives. The
//! catalogue is the one `build-update-repo` makes from the app's own `app-info` (the shape Flathub's
//! has: `<bundle type="flatpak">`, the verified mark in `<custom>`), refreshed with the library into
//! the test's installation.
mod common;

use std::{fs, process::Command};

use common::*;

#[test]
fn the_remotes_catalogue_is_downloaded_and_the_loja_reads_what_it_can_of_it() {
    let env = Env::new("catalogo");
    env.publish_here(&App::default());
    env.add_test_remote();
    let flatpak = env.flatpak();
    // `flatpak remote-add` already fetched it; a new version of the app is a new catalogue
    flatpak.refresh_catalogue("tr", &cancel()).unwrap();
    env.publish_here(&App { version: "1.1", ..App::default() });
    let catalogue = flatpak.refresh_catalogue("tr", &cancel()).unwrap();
    assert!(catalogue.changed);
    assert_eq!(catalogue.dir, env.sys.join("appstream/tr/x86_64/active"));
    assert!(catalogue.xml().is_file(), "{:?}", catalogue.xml());
    assert!(!flatpak.refresh_catalogue("tr", &cancel()).unwrap().changed, "nothing new the second time");
    assert!(flatpak.refresh_catalogue("nowhere", &cancel()).is_err());

    // what is in the file: the id, the bundle, the verified mark
    let text = String::from_utf8(Command::new("gzip").arg("-dc").arg(catalogue.xml()).output().unwrap().stdout).unwrap();
    assert!(text.contains("<id>org.test.App</id>") && text.contains(r#"<bundle type="flatpak""#) && text.contains("flathub::verification::verified"), "{text}");

    // the Loja's reader wants `<dir>/xml/*.xml.gz`; flatpak keeps `appstream.xml.gz` in the remote's own folder
    let dir = env.dir.join("catalog");
    fs::create_dir_all(dir.join("xml")).unwrap();
    fs::copy(catalogue.xml(), dir.join("xml/tr.xml.gz")).unwrap();
    let read = koema_loja::catalog::read(&dir, &["en".to_string()]).unwrap();
    let app = read.apps.iter().find(|a| a.id == "org.test.App").expect("the app is in what the Loja read");
    assert_eq!(app.name, "Test App");
    assert_eq!(app.summary, "An app for the tests");
    assert_eq!(app.license.as_deref(), Some("MIT"));
    assert_eq!(app.homepage.as_deref(), Some("https://example.invalid/"));
    assert_eq!(app.developer.as_deref(), Some("The tests"));
    assert_eq!(app.categories, ["Utility"]);
    assert_eq!(app.releases[0].version, "1.1");
    // What the parser does not give, which the Loja needs for Flathub's apps and for the verified mark, and must add (this
    // test does not change the parser): the flatpak ref of `<bundle type="flatpak">` (`app.package` is only `<pkgname>`),
    // the `<custom>` values (`flathub::verification::verified`), the icon of `icons/<size>/` (it looks in
    // `icons/<origin>/<size>/`), and, for the installed version, the `<launchable>`.
}
