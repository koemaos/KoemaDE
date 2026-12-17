//! A machine with no user's systemd (or one that refuses the scope): the build does not start and
//! says so. The runtime folder is the tests' own, empty. In a file of its own because it sets the
//! environment of the whole process.
mod common;

use common::*;
use koema_aur::{Error, Options};

#[test]
fn without_a_scope_to_hold_the_memory_nothing_starts() {
    let (server, dir) = (Server::start(), scratch("sem-escopo"));
    // SAFETY: the only test of this process, set before anything runs
    unsafe { std::env::set_var("KOEMA_RUNTIME_DIR", dir.join("runtime")) };
    let aur = aur(&server, &dir);
    let info = srcinfo("toy", "1-1", "");
    let r = recipe("toy", &[("PKGBUILD", "pkgname=toy\npkgver=1\npkgrel=1\narch=(any)\nbuild() { touch /work/out/started; }\n"), (".SRCINFO", &info)]);
    let accepted = aur.accept(&r, None, 1).unwrap();
    let e = aur.build(&accepted, &Options::default(), &mut |_| {}, &cancel()).err().expect("nothing starts");
    assert!(matches!(e, Error::NoMemoryLimit), "{e:?}");
    assert_eq!(e.to_string(), "Não foi possível limitar a memória da montagem, e por isso ela não começou.");
    assert_eq!(std::fs::read_dir(dir.join("work")).map(|d| d.count()).unwrap_or(0), 0);
}
