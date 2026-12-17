//! The recipe by the snapshot: a good one, and the hostile ones (links, `..`, absolute paths, a
//! million files, a bomb). The recipe is never executed to be read.
mod common;


use common::*;
use koema_aur::Error;

const PKGBUILD: &str = "pkgname=toy\npkgver=1\npkgrel=1\narch=(any)\n";

fn good(extra: &[(&str, &str)]) -> Vec<u8> {
    let info = srcinfo("toy", "1-1", "");
    let mut files = vec![("PKGBUILD", PKGBUILD), (".SRCINFO", info.as_str())];
    files.extend_from_slice(extra);
    snapshot("toy", &files)
}

fn fetch(name: &str, bytes: Vec<u8>) -> (Result<koema_aur::Recipe, Error>, std::path::PathBuf) {
    let (server, dir) = (Server::start(), scratch(name));
    serve_snapshot(&server, "toy", bytes);
    (aur(&server, &dir).fetch("toy", &cancel()), dir)
}

#[test]
fn a_good_snapshot_gives_the_recipe() {
    let (r, dir) = fetch("archive-good", good(&[("toy.install", "post_install() { :; }\n")]));
    let r = r.unwrap();
    assert_eq!(r.files.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), [".SRCINFO", "PKGBUILD", "toy.install"]);
    assert_eq!(r.srcinfo.version, "1-1");
    assert_eq!(r.srcinfo.packages[0].name, "toy");
    assert_eq!(r.digest.len(), 64);
    // the same bytes, the same digest; one byte more, another
    let (again, _) = fetch("archive-good2", good(&[("toy.install", "post_install() { :; }\n")]));
    assert_eq!(again.unwrap().digest, r.digest);
    let (other, _) = fetch("archive-good3", good(&[("toy.install", "post_install() { :; } \n")]));
    assert_ne!(other.unwrap().digest, r.digest);
    // nothing is left in the work folder
    assert_eq!(std::fs::read_dir(dir.join("work")).unwrap().count(), 0);
}

#[test]
fn the_recipe_is_never_run_to_be_read() {
    let marker = scratch("archive-marker").join("ran");
    let evil = format!("pkgname=toy\npkgver=1\npkgrel=1\narch=(any)\ntouch {m}\n_x=$(touch {m})\n", m = marker.display());
    let (r, _) = fetch("archive-run", snapshot("toy", &[("PKGBUILD", &evil), (".SRCINFO", &srcinfo("toy", "1-1", ""))]));
    r.unwrap();
    assert!(!marker.exists());
}

fn raw(entries: Vec<Vec<u8>>) -> Vec<u8> {
    gzip(|w| entries.iter().for_each(|e| w.write_all(e).unwrap()))
}

#[test]
fn hostile_archives_are_refused() {
    let info = srcinfo("toy", "1-1", "");
    let ok = |name: &str| entry(&format!("toy/{name}"), Kind::File, if name == "PKGBUILD" { PKGBUILD.as_bytes() } else { info.as_bytes() }, "");
    let cases: Vec<(&str, Vec<Vec<u8>>)> = vec![
        ("symlink", vec![ok("PKGBUILD"), ok(".SRCINFO"), entry("toy/link", Kind::Symlink, b"", "/etc/passwd")]),
        ("hardlink", vec![ok("PKGBUILD"), ok(".SRCINFO"), entry("toy/hard", Kind::Hardlink, b"", "toy/PKGBUILD")]),
        ("dotdot", vec![ok("PKGBUILD"), ok(".SRCINFO"), entry("toy/../evil", Kind::File, b"x", "")]),
        ("absolute", vec![ok("PKGBUILD"), ok(".SRCINFO"), entry("/tmp/koema-aur-absolute", Kind::File, b"x", "")]),
        ("another top folder", vec![ok("PKGBUILD"), ok(".SRCINFO"), entry("other/x", Kind::File, b"x", "")]),
        ("deep", vec![ok("PKGBUILD"), ok(".SRCINFO"), entry("toy/a/b/c/d/e/f/g/h/i", Kind::File, b"x", "")]),
        ("too big a file", vec![ok("PKGBUILD"), ok(".SRCINFO"), entry("toy/big", Kind::File, &vec![b'x'; 3 * 1024 * 1024], "")]),
    ];
    for (what, entries) in cases {
        let (r, dir) = fetch(&format!("archive-{}", what.replace(' ', "-")), raw(entries));
        assert!(matches!(r, Err(Error::ArchiveRefused)), "{what}: {r:?}");
        assert!(!std::path::Path::new("/tmp/koema-aur-absolute").exists());
        assert!(!dir.join("evil").exists());
        assert_eq!(std::fs::read_dir(dir.join("work")).unwrap().count(), 0, "{what}: leftovers");
    }
}

#[test]
fn a_million_files_and_a_bomb_are_refused_quickly() {
    let t = std::time::Instant::now();
    let many = gzip(|w| {
        for i in 0..1_000_000u32 {
            w.write_all(&entry(&format!("toy/{i:09}"), Kind::File, b"", "")).unwrap();
        }
    });
    let (server, dir) = (Server::start(), scratch("archive-million"));
    let r = aur(&server, &dir).unpack("toy", &many, &cancel());
    assert!(matches!(r, Err(Error::ArchiveRefused)), "{r:?}");
    // 600 MB of zeros in one file: a small download, a large file
    let bomb = gzip(|w| {
        w.write_all(&entry("toy/PKGBUILD", Kind::File, b"", "")).unwrap();
        let mut h = entry("toy/bomb", Kind::File, b"", "");
        let size = 600u64 * 1024 * 1024;
        h[124..135].copy_from_slice(format!("{size:011o}").as_bytes());
        h[148..156].copy_from_slice(b"        ");
        let sum: u32 = h[..512].iter().map(|b| *b as u32).sum();
        h[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
        w.write_all(&h).unwrap();
        let zeros = vec![0u8; 1 << 20];
        for _ in 0..600 {
            w.write_all(&zeros).unwrap();
        }
    });
    assert!(bomb.len() < 4 * 1024 * 1024, "the bomb is small to download");
    let (r, dir) = fetch("archive-bomb", bomb);
    assert!(matches!(r, Err(Error::ArchiveRefused)), "{r:?}");
    assert_eq!(std::fs::read_dir(dir.join("work")).unwrap().count(), 0);
    assert!(t.elapsed().as_secs() < 120);
}

#[test]
fn a_recipe_without_its_files_or_for_another_base_is_refused() {
    let (r, _) = fetch("archive-nopkg", snapshot("toy", &[(".SRCINFO", &srcinfo("toy", "1-1", ""))]));
    assert!(matches!(r, Err(Error::NoPkgbuild)), "{r:?}");
    let (r, _) = fetch("archive-nosrc", snapshot("toy", &[("PKGBUILD", PKGBUILD)]));
    assert!(matches!(r, Err(Error::NoSrcinfo)), "{r:?}");
    let (r, _) = fetch("archive-otherbase", snapshot("toy", &[("PKGBUILD", PKGBUILD), (".SRCINFO", &srcinfo("other", "1-1", ""))]));
    assert!(matches!(r, Err(Error::SrcinfoInvalid)), "{r:?}");
    let (r, _) = fetch("archive-badsrc", snapshot("toy", &[("PKGBUILD", PKGBUILD), (".SRCINFO", "pkgbase = toy\nnonsense\n")]));
    assert!(matches!(r, Err(Error::SrcinfoInvalid)), "{r:?}");
    let (server, dir) = (Server::start(), scratch("archive-names"));
    for bad in ["../x", "a/b", "-x", ""] {
        assert!(matches!(aur(&server, &dir).fetch(bad, &cancel()), Err(Error::BadName)), "{bad}");
    }
    assert!(server.hits().is_empty());
    // an empty answer is a bad connection, not a hostile recipe
    serve_snapshot(&server, "toy", Vec::new());
    assert!(matches!(aur(&server, &dir).fetch("toy", &cancel()), Err(Error::ArchiveUnreadable)));
    server.set("/cgit/aur.git/snapshot/toy.tar.gz", Resp::status(404));
    assert!(matches!(aur(&server, &dir).fetch("toy", &cancel()), Err(Error::NotFound)));
}
