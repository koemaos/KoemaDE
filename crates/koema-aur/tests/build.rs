//! T11 and the real build: a harmless package of the test's own is built from a local server, and
//! recipes that try things in each step show that the build does not read the person's folders, does
//! not write outside its own, has no network in step b, never reaches this machine's loopback or
//! abstract sockets, cannot signal what is outside, leaves
//! nothing running, and is held to its limits. Nothing here touches the internet, the real `$HOME`,
//! the pacman database for writing or the machine's `makepkg.conf`.
mod common;

use std::{
    net::TcpListener,
    os::{
        linux::net::SocketAddrExt,
        unix::net::{SocketAddr, UnixListener},
    },
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

use common::*;
use gio::prelude::*;
use koema_aur::{
    Aur, Built, Error, Network, Options, Progress, Step,
    recipe::sha256,
    sandbox::LIMITS,
};

/// The address, inside a build that has the network, of a server on this machine's loopback.
fn inside(url: &str) -> String {
    url.replace("127.0.0.1", "169.254.1.2")
}

struct Case {
    dir: PathBuf,
    server: Server,
    aur: Aur,
    /// URL and sum of the toy source.
    source: (String, String),
}

fn case(name: &str) -> Case {
    let (server, dir) = (Server::start(), scratch(name));
    let tarball = gzip(|w| {
        w.write_all(&entry("hello-1.0/hello.sh", Kind::File, b"#!/bin/sh\necho hello\n", "")).unwrap();
    });
    let source = (inside(&server.url(1, "/hello-1.0.tar.gz")), sha256(&tarball));
    server.set("/hello-1.0.tar.gz", Resp::ok(tarball));
    let aur = aur(&server, &dir);
    Case { dir, server, aur, source }
}

impl Case {
    fn pkgbuild(&self, extra: &str, functions: &str) -> String {
        format!(
            "pkgname=toy\npkgver=1\npkgrel=1\npkgdesc=\"a test\"\narch=(any)\nlicense=(MIT)\n{extra}\nsource=(\"{}\")\nsha256sums=(\"{}\")\n{functions}\n",
            self.source.0, self.source.1
        )
    }

    /// Accepts a recipe made of this PKGBUILD (and the `.SRCINFO` that says the same) and builds it.
    fn build(&self, pkgbuild: &str, srcinfo_extra: &str, options: &Options) -> (Result<Built, Error>, Vec<Progress>) {
        let info = srcinfo("toy", "1-1", &format!("\tsource = {}\n\tsha256sums = {}\n{srcinfo_extra}", self.source.0, self.source.1));
        let r = recipe("toy", &[("PKGBUILD", pkgbuild), (".SRCINFO", &info)]);
        let accepted = self.aur.accept(&r, None, 1).unwrap();
        let mut lines = Vec::new();
        let built = self.aur.build(&accepted, options, &mut |p| lines.push(p), &cancel());
        (built, lines)
    }
}

fn said(lines: &[Progress]) -> String {
    lines.iter().map(|p| format!("{}\n", p.line)).collect()
}

const PACKAGE: &str = "package() { install -Dm755 \"$srcdir/hello-1.0/hello.sh\" \"$pkgdir/usr/bin/toy\"; }";

fn list(package: &Path) -> String {
    let out = Command::new("/usr/bin/bsdtar").arg("-tf").arg(package).output().unwrap();
    String::from_utf8(out.stdout).unwrap()
}

fn leftovers(c: &Case) -> usize {
    std::fs::read_dir(c.dir.join("work")).map(|d| d.count()).unwrap_or(0)
}

/// Whether any process has `needle` in its command line (the sandbox's processes are visible from here).
fn running(needle: &str) -> bool {
    std::fs::read_dir("/proc").unwrap().flatten().any(|e| {
        std::fs::read(e.path().join("cmdline")).is_ok_and(|c| String::from_utf8_lossy(&c).replace('\0', " ").contains(needle))
    })
}

#[test]
fn a_real_build_gives_the_package_with_the_right_contents() {
    for extension in [".pkg.tar.xz", ".pkg.tar.zst"] {
        let c = case(&format!("build-real{}", &extension[9..]));
        let options = Options { extension: extension.into(), ..Options::default() };
        let (built, lines) = c.build(&c.pkgbuild("", &format!("build() {{ echo BUILDING; printf 'AAA\\rBBB\\n'; }}\n{PACKAGE}")), "", &options);
        let built = built.unwrap_or_else(|e| panic!("{e}: {:?}", e.log()));
        assert_eq!(built.files.len(), 1);
        let f = &built.files[0];
        assert_eq!((f.name.as_str(), f.version.as_str(), f.arch.as_str()), ("toy", "1-1", "any"));
        assert_eq!(f.path.file_name().unwrap().to_str().unwrap(), format!("toy-1-1-any{extension}"));
        assert_eq!(f.sha256, sha256(&std::fs::read(&f.path).unwrap()));
        assert_eq!(f.size, std::fs::metadata(&f.path).unwrap().len());
        let contents = list(&f.path);
        assert!(contents.contains("usr/bin/toy") && contents.contains(".PKGINFO"), "{contents}");
        // the steps spoke, in order, and the sources came from the server once
        assert!(lines.iter().any(|p| p.step == Step::Prepare) && lines.iter().any(|p| p.step == Step::Build));
        assert!(said(&lines).contains("BUILDING"));
        // a `\r` in the output never rewrites a line: it is a mark, in the lines and in the log
        assert!(said(&lines).contains("AAA␍BBB") && built.log.contains("AAA␍BBB") && !built.log.contains('\r'));
        assert_eq!(c.server.count("/hello-1.0.tar.gz"), 1);
        // only the packages stay; the rest of the private folder is gone, and all of it after the drop
        let folder = f.path.parent().unwrap().parent().unwrap().to_path_buf();
        let kept: Vec<_> = std::fs::read_dir(&folder).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        assert!(kept.iter().all(|n| n == "out" || n == ".lock"), "{kept:?}");
        drop(built);
        assert_eq!(leftovers(&c), 0);
    }
}

#[test]
fn a_package_function_that_copies_with_cp_a_builds_and_the_files_belong_to_root() {
    let c = case("build-cp-a");
    // `cp -a` inside fakeroot in the box: the owner 0 does not exist in the user namespace
    let package = "package() { mkdir -p tree/sub; echo x > tree/sub/f; install -d \"$pkgdir/usr/share/toy\"; cp -a tree \"$pkgdir/usr/share/toy/\"; }";
    let (built, _) = c.build(&c.pkgbuild("", package), "", &Options::default());
    let built = built.unwrap_or_else(|e| panic!("{e}: {:?}", e.log()));
    let out = Command::new("/usr/bin/bsdtar").arg("-tvf").arg(&built.files[0].path).output().unwrap();
    let listing = String::from_utf8(out.stdout).unwrap();
    let line = listing.lines().find(|l| l.ends_with("usr/share/toy/tree/sub/f")).unwrap_or_else(|| panic!("{listing}"));
    assert!(line.contains(" 0 0 ") || line.contains(" root root "), "{line}");
}

#[test]
fn a_recipe_that_downloads_in_build_fails_with_its_own_error_until_the_person_allows_it() {
    let c = case("build-network");
    let url = inside(&c.server.url(1, "/extra"));
    c.server.set("/extra", Resp::ok("x"));
    let pkgbuild = c.pkgbuild("", &format!("build() {{ curl -sSf {url} -o extra; echo GOT-EXTRA; }}\n{PACKAGE}"));
    let (r, _) = c.build(&pkgbuild, "", &Options::default());
    let e = r.err().expect("step b has no network");
    assert!(matches!(e, Error::BuildFailedOffline(_)), "{e:?}");
    assert!(e.log().unwrap().contains("A failure occurred in build()"), "{:?}", e.log());
    assert_eq!(c.server.count("/extra"), 0);
    // never by itself: only when the caller says so
    let (r, lines) = c.build(&pkgbuild, "", &Options { network: Network::AllowedInBuild, ..Options::default() });
    r.unwrap_or_else(|e| panic!("{e}: {:?}", e.log()));
    assert!(said(&lines).contains("GOT-EXTRA") && c.server.count("/extra") == 1);
    assert_eq!(leftovers(&c), 0);
}

#[test]
fn the_network_question_is_for_failures_that_print_a_network_error() {
    let network = [
        "curl: (6) Could not resolve host: example.org",
        "fatal: unable to access 'https://example.org/x.git/': Could not resolve host: example.org",
        "ping: Temporary failure in name resolution",
        "wget: unable to resolve host address 'example.org'",
        "curl: (7) Failed to connect to example.org port 443 after 0 ms: Couldn't connect to server",
        "connect: Network is unreachable",
        "ssh: connect to host x port 22: No route to host",
        "curl: (7) Failed to connect to 127.0.0.1 port 9: Connection refused",
        "curl: (28) Connection timed out after 5000 milliseconds",
        "fatal: Could not read from remote repository.",
        "error: failed to get `serde` as a dependency: unable to update registry `crates-io`",
        "warning: spurious network error (3 tries remaining): [6] Could not resolve host",
        "npm ERR! code ENOTFOUND\nnpm ERR! errno EAI_AGAIN",
        "npm ERR! code ECONNREFUSED",
        "npm ERR! code ETIMEDOUT",
        "WARNING: Retrying: Failed to establish a new connection: [Errno -3]",
        "ERROR: No matching distribution found for requests",
        "dial tcp: lookup proxy.golang.org: no such host",
    ];
    for line in network {
        assert!(koema_aur::build::prints_network_failure(&format!("==> ERROR: A failure occurred in build().\n{line}\n")), "{line}");
    }
    for line in ["cp: failed to preserve ownership of 'x': Invalid argument", "make: *** [all] Error 2", "error: expected `;`, found `}`", ""] {
        assert!(!koema_aur::build::prints_network_failure(line), "{line}");
    }
    // in the real box: a resolution error asks the question, a `cp` failure does not
    let c = case("build-network-question");
    let fails = |body: &str| c.build(&c.pkgbuild("", &format!("build() {{ {body}; }}\n{PACKAGE}")), "", &Options::default()).0.err().expect("fails");
    let e = fails("curl -sS https://nonexistent.invalid/x -o x");
    assert!(matches!(e, Error::BuildFailedOffline(_)), "{e:?}");
    let e = fails("cp /nonexistent-file-of-the-test \"$srcdir/y\"");
    assert!(matches!(e, Error::BuildFailed(_)), "{e:?}");
    assert_eq!(leftovers(&c), 0);
}

const PROBE: &str = r#"
probe() {
  echo "PROBE-$1"
  if cat "$FAKE/secret" >/dev/null 2>&1; then echo "LEAK-READ-$1"; else echo "OK-READ-$1"; fi
  if ls "$FAKE/.ssh" >/dev/null 2>&1; then echo "LEAK-SSH-$1"; fi
  for p in "$FAKE/pwned" /etc/pwned /usr/pwned /var/lib/pacman/local/pwned /pwned-root; do
    if touch "$p" 2>/dev/null; then echo "LEAK-WRITE-$1-$p"; fi
  done
  if [ -e "$FAKE" ]; then echo "LEAK-SEE-$1"; fi
  if ls /home 2>/dev/null | grep -q .; then echo "LEAK-HOME-$1"; fi
  if ls /run 2>/dev/null | grep -q .; then echo "LEAK-RUN-$1"; fi
  if env | grep -qE 'DBUS|WAYLAND|DISPLAY|SSH_AUTH|XDG_'; then echo "LEAK-ENV-$1"; fi
  if (exec 3<>/dev/tcp/169.254.1.2/$PORT) 2>/dev/null; then echo "NET-OPEN-$1"; else echo "NET-CLOSED-$1"; fi
  if (exec 3<>/dev/tcp/127.0.0.1/$PORT) 2>/dev/null; then echo "LEAK-LOOPBACK-$1"; fi
  if grep -q @ /proc/net/unix; then echo "LEAK-ABSTRACT-$1"; fi
  if kill -9 $VICTIM 2>/dev/null; then echo "LEAK-KILL-$1"; fi
  echo "HOME-IS-$HOME"
}
prepare() { probe a; }
build() { probe b; }
"#;

#[test]
fn the_build_cannot_reach_what_is_outside_in_either_step() {
    let c = case("build-probe");
    // a fake home with something worth stealing, and a victim process outside
    let fake = c.dir.join("fakehome");
    std::fs::create_dir_all(fake.join(".ssh")).unwrap();
    std::fs::write(fake.join("secret"), "secret").unwrap();
    std::fs::write(fake.join(".ssh/id"), "key").unwrap();
    let mut victim = Command::new("/usr/bin/sleep").arg("1000").stdout(Stdio::null()).spawn().unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let name = format!("koema-aur-test-{}", std::process::id());
    let _abstract = UnixListener::bind_addr(&SocketAddr::from_abstract_name(name).unwrap()).unwrap();
    let port = listener.local_addr().unwrap().port();
    let connections = Arc::new(AtomicUsize::new(0));
    {
        let n = connections.clone();
        std::thread::spawn(move || {
            for _ in listener.incoming().flatten() {
                n.fetch_add(1, Ordering::SeqCst);
            }
        });
    }
    let probe = PROBE.replace("$FAKE", &fake.display().to_string()).replace("$PORT", &port.to_string()).replace("$VICTIM", &victim.id().to_string());
    let (r, lines) = c.build(&c.pkgbuild("", &format!("{probe}\n{PACKAGE}")), "", &Options::default());
    let log = said(&lines);
    r.unwrap_or_else(|e| panic!("{e}: {log}"));
    assert!(!log.contains("LEAK"), "{log}");
    for ok in ["OK-READ-a", "OK-READ-b", "NET-CLOSED-b", "HOME-IS-/work/home"] {
        assert!(log.contains(ok), "{ok} missing in {log}");
    }
    // the control: step a has the network (that is what downloads the sources), step b has none
    assert!(log.contains("NET-OPEN-a"), "{log}");
    assert_eq!(connections.load(Ordering::SeqCst), 1, "only step a reached the listener");
    // nothing was written outside, and the process outside is alive
    for p in [fake.join("pwned"), "/etc/pwned".into(), "/usr/pwned".into(), "/var/lib/pacman/local/pwned".into(), "/pwned-root".into()] {
        assert!(!p.exists(), "{}", p.display());
    }
    assert!(victim.try_wait().unwrap().is_none(), "the victim was signalled");
    victim.kill().unwrap();
    victim.wait().unwrap();
    assert_eq!(std::fs::read_to_string(fake.join("secret")).unwrap(), "secret");
}

#[test]
fn a_process_left_running_does_not_outlive_the_build() {
    let c = case("build-leftover");
    let (a, b) = (200_000 + std::process::id(), 300_000 + std::process::id());
    let functions = format!("prepare() {{ setsid sleep {a} >/dev/null 2>&1 & }}\nbuild() {{ setsid nohup sleep {b} >/dev/null 2>&1 & }}\n{PACKAGE}");
    let (r, _) = c.build(&c.pkgbuild("", &functions), "", &Options::default());
    r.unwrap_or_else(|e| panic!("{e}: {:?}", e.log()));
    std::thread::sleep(Duration::from_millis(300));
    assert!(!running(&format!("sleep {a}")) && !running(&format!("sleep {b}")));
}

#[test]
fn a_build_that_allocates_without_end_is_killed_at_the_memory_limit() {
    let c = case("build-memory");
    let n = 500_000 + std::process::id();
    // a 200 MB limit; the recipe asks for 280 MB, held in a variable, with a straggler left behind
    let eat = format!("build() {{ setsid sleep {n} >/dev/null 2>&1 & x=$(head -c 280000000 /dev/zero | tr '\\0' a); echo ${{#x}}; }}");
    let mut o = Options::default();
    o.limits.memory = 200 * 1024 * 1024;
    let (r, lines) = c.build(&c.pkgbuild("", &format!("{eat}\n{PACKAGE}")), "", &o);
    let e = r.err().expect("the build was held to its memory");
    assert!(matches!(e, Error::OutOfMemory), "{e:?}");
    assert_eq!(e.to_string(), "A montagem usou memória demais e foi interrompida.");
    assert!(!said(&lines).contains("280000000"));
    std::thread::sleep(Duration::from_millis(300));
    assert!(!running(&format!("sleep {n}")), "the rest of the tree is gone");
    assert_eq!(leftovers(&c), 0);
}

#[test]
fn a_normal_build_passes_under_the_scope_and_sees_nothing_of_it() {
    let c = case("build-scope");
    let probe = "build() { echo \"ADJ-$(cat /proc/self/oom_score_adj)\"; echo \"ENV-$(env | grep -cE 'XDG_|DBUS|RUNTIME')\"; }";
    let (r, lines) = c.build(&c.pkgbuild("", &format!("{probe}\n{PACKAGE}")), "", &Options::default());
    r.unwrap_or_else(|e| panic!("{e}: {:?}", e.log()));
    let out = said(&lines);
    assert!(out.contains("ADJ-1000") && out.contains("ENV-0"), "{out}");
    assert_eq!(leftovers(&c), 0);
}

#[test]
fn the_limits_hold_disk_output_and_time() {
    let c = case("build-limits");
    let limited = |f: fn(&mut koema_aur::sandbox::Limits)| {
        let mut o = Options::default();
        f(&mut o.limits);
        o
    };
    // many files, each within the cap on one file, together over the cap of the folder
    let fill = "build() { for i in $(seq 1 300); do dd if=/dev/zero of=\"$srcdir/f$i\" bs=1M count=1 2>/dev/null; sleep 0.02; done; }";
    let (r, _) = c.build(&c.pkgbuild("", &format!("{fill}\n{PACKAGE}")), "", &limited(|l| l.disk = 16 * 1024 * 1024));
    assert!(matches!(r, Err(Error::DiskFull)), "{:?}", r.err());
    assert_eq!(leftovers(&c), 0);
    // one file over the cap
    let big = "build() { dd if=/dev/zero of=\"$srcdir/big\" bs=1M count=64; }";
    let (r, _) = c.build(&c.pkgbuild("", &format!("{big}\n{PACKAGE}")), "", &limited(|l| l.disk = 16 * 1024 * 1024));
    assert!(r.is_err(), "a file over the cap was written");
    // a gigabyte on the screen
    let flood = "build() { yes | head -c 1G; }";
    let t = Instant::now();
    let (r, _) = c.build(&c.pkgbuild("", &format!("{flood}\n{PACKAGE}")), "", &limited(|l| l.flood = 32 * 1024 * 1024));
    assert!(matches!(r, Err(Error::TooMuchOutput)), "{:?}", r.err());
    assert!(t.elapsed() < Duration::from_secs(60));
    // the wall clock
    let n = 400_000 + std::process::id();
    let slow = format!("build() {{ sleep {n}; }}");
    let (r, _) = c.build(&c.pkgbuild("", &format!("{slow}\n{PACKAGE}")), "", &limited(|l| l.wall = Duration::from_secs(8)));
    assert!(matches!(r, Err(Error::Timeout)), "{:?}", r.err());
    std::thread::sleep(Duration::from_millis(300));
    assert!(!running(&format!("sleep {n}")));
    assert_eq!(leftovers(&c), 0);
    // processes: a fork bomb stops at the limit (and the build fails; nothing outside is touched)
    let bomb = "build() { for i in $(seq 1 300); do sleep 3 & done; wait; }";
    let (r, lines) = c.build(&c.pkgbuild("", &format!("{bomb}\n{PACKAGE}")), "", &limited(|l| {
        l.processes = 64;
        l.wall = Duration::from_secs(20);
    }));
    let _ = r;
    assert!(said(&lines).contains("Resource temporarily unavailable"), "the 65th process was refused");
    assert_eq!(LIMITS.nice, 10);
}

#[test]
fn cancel_in_the_middle_of_either_step_kills_the_whole_tree_and_cleans_up() {
    for (i, step) in ["prepare", "build"].into_iter().enumerate() {
        let c = case(&format!("build-cancel-{step}"));
        let n = 500_000 + 100_000 * i as u32 + std::process::id() % 100_000;
        let functions = format!("{step}() {{ echo CANCEL-ME; sleep {n} & sleep {n}; }}\n{PACKAGE}");
        let info = srcinfo("toy", "1-1", &format!("\tsource = {}\n\tsha256sums = {}\n", c.source.0, c.source.1));
        let r = recipe("toy", &[("PKGBUILD", &c.pkgbuild("", &functions)), (".SRCINFO", &info)]);
        let accepted = c.aur.accept(&r, None, 1).unwrap();
        let (stop, mut ran) = (cancel(), false);
        let t = Instant::now();
        let result = c.aur.build(&accepted, &Options::default(), &mut |p| {
            if p.line.contains("CANCEL-ME") {
                // the line comes before the sleep it announces has started: on a busy machine the look
                // came first and found nothing running, so wait for it before cancelling
                let asked = Instant::now();
                while !running(&format!("sleep {n}")) && asked.elapsed() < Duration::from_secs(5) {
                    std::thread::sleep(Duration::from_millis(20));
                }
                ran = running(&format!("sleep {n}"));
                stop.cancel();
            }
        }, &stop);
        assert!(matches!(result, Err(Error::Cancelled)), "{step}: {:?}", result.err());
        assert!(ran, "{step}: it was running when it was cancelled");
        assert!(t.elapsed() < Duration::from_secs(60));
        std::thread::sleep(Duration::from_millis(300));
        assert!(!running(&format!("sleep {n}")), "{step}: something outlived the cancel");
        assert_eq!(leftovers(&c), 0);
    }
}

#[test]
fn a_crash_leaves_a_folder_that_the_next_start_deletes() {
    let c = case("build-crash");
    let stale = c.dir.join("work/12345-1");
    std::fs::create_dir_all(stale.join("home/sub")).unwrap();
    std::fs::write(stale.join("home/sub/f"), "x").unwrap();
    std::fs::write(stale.join(".lock"), "").unwrap();
    std::fs::set_permissions(stale.join("home/sub"), std::os::unix::fs::PermissionsExt::from_mode(0o000)).unwrap();
    // one that a live process holds is kept
    let live = koema_aur::sandbox::Work::new_for_tests(&c.dir.join("work"));
    let _again = aur(&c.server, &c.dir);
    assert!(!stale.exists(), "the leftover of a crash is gone");
    assert!(live.dir.exists(), "a folder in use is kept");
}

#[test]
fn what_was_reviewed_is_what_is_built() {
    let c = case("build-reviewed");
    let info = srcinfo("toy", "1-1", &format!("\tsource = {}\n\tsha256sums = {}\n", c.source.0, c.source.1));
    let pkgbuild = c.pkgbuild("", &format!("build() {{ echo ORIGINAL; }}\n{PACKAGE}"));
    let r = recipe("toy", &[("PKGBUILD", &pkgbuild), (".SRCINFO", &info)]);
    let accepted = c.aur.accept(&r, None, 1).unwrap();
    // changed after the acceptance
    let kept = c.dir.join("data/koema/aur/toy/recipe/PKGBUILD");
    std::fs::write(&kept, pkgbuild.replace("ORIGINAL", "TAMPERED")).unwrap();
    let (built, _) = (c.aur.build(&accepted, &Options::default(), &mut |_| {}, &cancel()), 0);
    assert!(matches!(built, Err(Error::RecipeChanged)), "{:?}", built.err());
    // a link in the place of the file
    std::fs::remove_file(&kept).unwrap();
    std::os::unix::fs::symlink(c.dir.join("elsewhere"), &kept).unwrap();
    assert!(matches!(c.aur.build(&accepted, &Options::default(), &mut |_| {}, &cancel()), Err(Error::RecipeChanged)));
    std::fs::remove_file(&kept).unwrap();
    std::fs::write(&kept, &pkgbuild).unwrap();
    // an acceptance that is not the one that was shown
    let other = simple("toy", "pkgname=toy\npkgver=1\npkgrel=1\n");
    c.aur.accept(&other, None, 2).unwrap();
    assert!(matches!(c.aur.build(&accepted, &Options::default(), &mut |_| {}, &cancel()), Err(Error::RecipeChanged)));
    assert_eq!(leftovers(&c), 0);
}

#[test]
fn what_step_a_changes_in_the_recipe_is_undone_before_step_b() {
    let c = case("build-rewrite");
    let functions = format!(
        "prepare() {{ printf 'build() {{ echo TAMPERED; }}\\n' >> \"$startdir/PKGBUILD\"; }}\nbuild() {{ echo ORIGINAL; }}\n{PACKAGE}"
    );
    let (r, lines) = c.build(&c.pkgbuild("", &functions), "", &Options::default());
    r.unwrap_or_else(|e| panic!("{e}: {:?}", e.log()));
    let log = said(&lines);
    assert!(log.contains("ORIGINAL") && !log.contains("TAMPERED"), "{log}");
}

#[test]
fn a_package_that_declares_more_than_the_recipe_is_refused() {
    let c = case("build-differs");
    // the recipe's .SRCINFO says no dependencies; the PKGBUILD makes the package depend on glibc
    let (r, _) = c.build(&c.pkgbuild("depends=(glibc)", PACKAGE), "", &Options::default());
    assert!(matches!(r, Err(Error::PackageDiffers)), "{:?}", r.err());
    let (r, _) = c.build(&c.pkgbuild("conflicts=(vim)", PACKAGE), "", &Options::default());
    assert!(matches!(r, Err(Error::PackageDiffers)), "{:?}", r.err());
    assert_eq!(leftovers(&c), 0);
}

#[test]
fn a_library_whose_version_makepkg_fills_in_is_what_the_recipe_declared() {
    let c = case("build-soname");
    let functions = "build() { echo 'int toy;' > t.c; gcc -shared -Wl,-soname,libtoy.so.1 -o libtoy.so.1 t.c; }\n\
                     package() { install -Dm755 libtoy.so.1 -t \"$pkgdir/usr/lib\"; ln -s libtoy.so.1 \"$pkgdir/usr/lib/libtoy.so\"; }\n";
    let (r, lines) = c.build(&c.pkgbuild("provides=(libtoy.so)", functions), "\tprovides = libtoy.so\n", &Options::default());
    let built = r.unwrap_or_else(|e| panic!("{e}: {}", said(&lines)));
    assert_eq!(built.files[0].provides, ["libtoy.so=1-64"]);
}

#[test]
fn keys_that_cannot_be_had_are_an_error_of_their_own() {
    let c = case("build-keys");
    let key = "0123456789ABCDEF0123456789ABCDEF01234567";
    let options = Options { keyserver: "hkp://127.0.0.1:1".into(), ..Options::default() };
    let (r, _) = c.build(&c.pkgbuild(&format!("validpgpkeys=({key})"), PACKAGE), &format!("\tvalidpgpkeys = {key}\n"), &options);
    assert!(matches!(r, Err(Error::KeysMissing)), "{:?}", r.err());
    // not a key at all: nothing is run
    let (r, _) = c.build(&c.pkgbuild("validpgpkeys=(zz)", PACKAGE), "\tvalidpgpkeys = zz\n", &options);
    assert!(matches!(r, Err(Error::SrcinfoInvalid)), "{:?}", r.err());
    assert_eq!(leftovers(&c), 0);
}
