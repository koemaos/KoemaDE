//! Helpers for the tests: recipes built from text, tarballs written byte by byte (so hostile ones
//! need no links on the disk), and the tests' own server. Nothing here touches the internet, the
//! real `$HOME` or the pacman database for writing.
#![allow(dead_code)]

#[path = "../../../koema-appimage/tests/common/server.rs"]
pub mod server;

use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

use koema_aur::{Aur, Client, File, Recipe};

pub use server::{Resp, Server};

pub fn scratch(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("koema-aur").join(name);
    let _ = std::process::Command::new("chmod").args(["-R", "u+rwx"]).arg(&dir).status();
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

pub fn cancel() -> gio::Cancellable {
    gio::Cancellable::new()
}

/// An `Aur` talking to the test server (`127.0.0.1:port`), with its own data and work folders.
pub fn aur(server: &Server, dir: &Path) -> Aur {
    let host = server.host(1);
    let client = Client::local([(host.as_str(), "http://127.0.0.1:1"); 3]);
    Aur::with(client, format!("http://{host}"), dir.join("data"), dir.join("work"))
}

pub fn file(name: &str, text: &str) -> File {
    File { name: name.into(), exec: false, data: text.as_bytes().to_vec() }
}

/// A `.SRCINFO` for one package of `any` architecture.
pub fn srcinfo(base: &str, version: &str, extra: &str) -> String {
    let (ver, rel) = version.rsplit_once('-').unwrap();
    format!("pkgbase = {base}\n\tpkgdesc = a test\n\tpkgver = {ver}\n\tpkgrel = {rel}\n\tarch = any\n{extra}\npkgname = {base}\n")
}

pub fn recipe(base: &str, files: &[(&str, &str)]) -> Recipe {
    Recipe::new(base, files.iter().map(|(n, t)| file(n, t)).collect()).unwrap()
}

/// A recipe with only a PKGBUILD and the `.SRCINFO` of one package.
pub fn simple(base: &str, pkgbuild: &str) -> Recipe {
    recipe(base, &[("PKGBUILD", pkgbuild), (".SRCINFO", &srcinfo(base, "1-1", ""))])
}

// --------------------------------------------------------------------------------- tarballs

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    File,
    Dir,
    Symlink,
    Hardlink,
}

/// One ustar header followed by the data, as bytes.
pub fn entry(name: &str, kind: Kind, data: &[u8], link: &str) -> Vec<u8> {
    let mut h = [0u8; 512];
    let put = |h: &mut [u8; 512], at: usize, text: &str| h[at..at + text.len()].copy_from_slice(text.as_bytes());
    put(&mut h, 0, name);
    put(&mut h, 100, &format!("{:07o}", if kind == Kind::Dir { 0o755 } else { 0o644 }));
    put(&mut h, 108, "0000000");
    put(&mut h, 116, "0000000");
    put(&mut h, 124, &format!("{:011o}", if kind == Kind::File { data.len() } else { 0 }));
    put(&mut h, 136, "00000000000");
    h[148..156].copy_from_slice(b"        ");
    h[156] = match kind {
        Kind::File => b'0',
        Kind::Dir => b'5',
        Kind::Symlink => b'2',
        Kind::Hardlink => b'1',
    };
    put(&mut h, 157, link);
    put(&mut h, 257, "ustar\0");
    put(&mut h, 263, "00");
    let sum: u32 = h.iter().map(|b| *b as u32).sum();
    put(&mut h, 148, &format!("{sum:06o}\0 "));
    let mut out = h.to_vec();
    if kind == Kind::File {
        out.extend_from_slice(data);
        out.resize(out.len().div_ceil(512) * 512, 0);
    }
    out
}

/// Gzip of what `fill` writes.
pub fn gzip(fill: impl FnOnce(&mut dyn Write)) -> Vec<u8> {
    let mut child = Command::new("/usr/bin/gzip").arg("-c").stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let reader = std::thread::spawn({
        let mut out = child.stdout.take().unwrap();
        move || {
            let mut v = Vec::new();
            std::io::Read::read_to_end(&mut out, &mut v).unwrap();
            v
        }
    });
    fill(&mut stdin);
    stdin.write_all(&[0u8; 1024]).unwrap();
    drop(stdin);
    let out = reader.join().unwrap();
    child.wait().unwrap();
    out
}

/// A snapshot with `files` under the folder `base/`.
pub fn snapshot(base: &str, files: &[(&str, &str)]) -> Vec<u8> {
    gzip(|w| {
        w.write_all(&entry(&format!("{base}/"), Kind::Dir, b"", "")).unwrap();
        for (n, t) in files {
            w.write_all(&entry(&format!("{base}/{n}"), Kind::File, t.as_bytes(), "")).unwrap();
        }
    })
}

/// A `Aur` plus the server that serves `snapshot` for `base`.
pub fn serve_snapshot(server: &Server, base: &str, bytes: Vec<u8>) {
    server.set(&format!("/cgit/aur.git/snapshot/{base}.tar.gz"), Resp::ok(bytes));
}

pub const TOY_PKGBUILD: &str = "pkgname=toy\npkgver=1\npkgrel=1\npkgdesc=\"a test\"\narch=(any)\nlicense=(MIT)\nbuild() { :; }\npackage() { install -Dm755 /dev/null \"$pkgdir/usr/bin/toy\"; }\n";
